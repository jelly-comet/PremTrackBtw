//! The facts an AI review is written from: one match of yours, set against
//! your earlier matches and a group of players.
//!
//! Everything the model may say has to be in here, already worked out. It is
//! bad at arithmetic, so comparisons ("worse than your average") are spelled
//! out rather than left for it to compute.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use cs2_analysis::timeline::Timeline;
use cs2_analysis::trends::Better;
use cs2_analysis::{MatchResult, PlayerReport, Verdict};
use cs2_coach::{Depth, Review};
use cs2_store::{PlayerMatch, Store};
use serde_json::{Value, json};

use crate::history::{area_name, date, fmt};
use crate::skills::{self, GroupChoice, Score};
use crate::{claude, deaths, models};

/// A skill resting on fewer events than this in one match (say, two opening
/// duels) is left out: it is noise, and the model would read it as a weakness.
const MIN_EVENTS: f64 = 5.0;
/// A change smaller than this share of your average counts as "about the same".
const SAME_WITHIN: f64 = 0.05;

/// Bump when the facts change shape or meaning, so saved reviews are redone.
pub const FACTS_VERSION: u32 = 3;

pub struct Facts {
    pub player: String,
    /// What the match was compared with: the group and the number of earlier matches.
    pub compared: String,
    pub played: PlayerMatch,
    pub json: Value,
}

/// Which of a player's matches.
#[derive(Debug, Clone, Copy)]
pub enum Which {
    /// Counting from their newest, which is 1.
    Nth(usize),
    /// By its ID in the match database.
    Id(i64),
}

/// Facts for one of a player's matches, compared with the `last` matches
/// before it and ranked against `group`. A full review also gets every round
/// and death.
pub fn facts(
    store: &Store,
    steamid: u64,
    which: Which,
    group: &GroupChoice,
    last: usize,
    depth: Depth,
) -> Result<Facts> {
    let mine = store.player_matches(steamid, None)?;
    if mine.is_empty() {
        bail!("no saved matches for {steamid}; run `cs2a fetch` or `cs2a import` first");
    }
    let index = match which {
        Which::Nth(nth) => nth.checked_sub(1).context("matches are numbered from 1 (your newest)")?,
        Which::Id(id) => mine.iter().position(|m| m.match_id == id).context("that player isn't in this match")?,
    };
    let played = mine.get(index).with_context(|| format!("you only have {} saved matches", mine.len()))?;
    let earlier: Vec<&PlayerReport> = mine[index + 1..].iter().take(last).map(|m| &m.report).collect();
    let others = store.group_reports(group.group, Some(steamid))?;
    let scores = skills::scores(&[&played.report], &earlier, &others.reports);

    let (r, s, m) = (&played.report, &played.report.stats, &played.report.metrics);
    let util = &m.utility;
    let mut json = json!({
        "match": {
            "map": map_name(&played.map),
            "date": date(played.played_at),
            "result": match r.result {
                MatchResult::Win => "win",
                MatchResult::Loss => "loss",
                MatchResult::Tie => "tie",
            },
            "score": format!("{}-{}", r.rounds_won, r.rounds_lost),
            "rounds_played": s.rounds_played,
            "kills": s.kills,
            "deaths": s.deaths,
            "assists": s.assists,
            "opening_kills": s.opening_kills,
            "opening_deaths": s.opening_deaths,
            "multikill_rounds": s.multikill_2k + s.multikill_3k + s.multikill_4k + s.multikill_5k,
            "clutches": format!("{} won of {} played", s.clutches_won, s.clutches_played),
            "kills_by_weapon": m.aim.kills_by_weapon.iter().take(4)
                .map(|(w, n)| format!("{w} {n}")).collect::<Vec<_>>(),
            "deaths_traded_by_teammates": m.deaths.traded,
            "deaths_while_flashed": m.deaths.while_blind,
            "deaths_while_reloading": m.deaths.while_reloading,
            "grenades_thrown": util.flashes_thrown + util.smokes_thrown + util.he_thrown + util.fire_thrown,
            "enemies_flashed": util.enemies_flashed,
            "teammates_flashed": util.teammates_flashed,
        },
        "compared_with": {
            "your_average": format!("your {} matches before this one", earlier.len()),
            "rank": format!("{} ({} matches)", group.label, others.matches),
        },
        "skills": scores.iter()
            .filter(|s| s.metric.volume([&played.report]) >= MIN_EVENTS)
            .filter_map(|s| skill(s, &group.label))
            .collect::<Vec<_>>(),
        "problems_found": notes(r, Verdict::Improve),
        "strengths_found": notes(r, Verdict::Strength),
    });
    if depth == Depth::Full {
        let timeline = store.timeline(played.match_id)?.with_context(|| {
            "this match was analyzed before rounds and deaths were recorded; run `cs2a import` \
             (or `cs2a faceit import` for FACEIT demos) to analyze your demos again"
        })?;
        let (rounds, deaths) = timeline_facts(&timeline, steamid);
        json["rounds"] = rounds;
        json["deaths"] = deaths;
    }
    Ok(Facts { player: r.name.clone(), compared: format!("{}/{last}", group.id), played: played.clone(), json })
}

/// "Mirage" for `de_mirage`: the model repeats the name as it is given.
fn map_name(map: &str) -> String {
    let name = map.strip_prefix("de_").or_else(|| map.strip_prefix("cs_")).unwrap_or(map);
    let mut chars = name.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

fn skill(score: &Score, group: &str) -> Option<Value> {
    let metric = score.metric;
    let you = score.you?;
    let mut out = json!({
        "skill": metric.label,
        "area": area_name(metric.area).to_lowercase(),
        "this_match": fmt(metric, you),
        "better_is": match metric.better {
            Better::Higher => "higher",
            Better::Lower => "lower",
        },
    });
    if let Some(before) = score.previous {
        out["your_average"] = fmt(metric, before).into();
        out["vs_your_average"] = if (you - before).abs() <= SAME_WITHIN * before.abs() {
            "about the same"
        } else if metric.improved(before, you) {
            "better"
        } else {
            "worse"
        }
        .into();
    }
    // In words: a bare "percentile: 98" gets quoted back as "98% of your shots".
    if let Some(p) = score.percentile {
        out["rank"] = format!("{}: better than {:.0}% of {group}", skills::verdict(p).to_lowercase(), p).into();
    }
    Some(out)
}

fn notes(report: &PlayerReport, verdict: Verdict) -> Vec<&str> {
    report.insights.iter().filter(|i| i.verdict == verdict).map(|i| i.message.as_str()).collect()
}

/// The player's rounds and deaths, with everyone else called "Enemy 1" or
/// "Teammate 2": names are of no use to a review, and need not leave this
/// computer.
fn timeline_facts(timeline: &Timeline, me: u64) -> (Value, Value) {
    let mut labels: HashMap<u64, String> = HashMap::new();
    let (mut teammates, mut enemies) = (0, 0);
    let mut rounds = Vec::new();
    for round in &timeline.rounds {
        let Some(mine) = round.players.iter().find(|p| p.steamid == me) else {
            continue;
        };
        let equipment = |same_side: bool| {
            round.players.iter().filter(|p| (p.side == mine.side) == same_side).map(|p| p.equipment).sum::<i32>()
        };
        for p in round.players.iter().filter(|p| p.steamid != me) {
            labels.entry(p.steamid).or_insert_with(|| {
                let (word, n) = if p.side == mine.side { ("Teammate", &mut teammates) } else { ("Enemy", &mut enemies) };
                *n += 1;
                format!("{word} {n}")
            });
        }
        let mut entry = json!({
            "round": round.number,
            "side": mine.side,
            "result": if round.winner == mine.side { "won" } else { "lost" },
            "ended_by": round.reason,
            "your_equipment": mine.equipment,
            "team_equipment": equipment(true),
            "enemy_equipment": equipment(false),
            "kills": mine.kills,
            "damage": mine.damage,
            "died": mine.died,
        });
        if let Some(seconds) = round.bomb_planted {
            entry["bomb_planted_at"] = deaths::clock(seconds).into();
        }
        rounds.push(entry);
    }
    let deaths: Vec<Value> = timeline
        .deaths
        .iter()
        .filter(|d| d.victim == me)
        .map(|d| {
            let mut entry = json!({
                "round": d.round,
                "time": deaths::clock(d.seconds),
                "side": d.victim_side,
                "place": d.place.as_deref().unwrap_or("unknown"),
                "alive": deaths::situation(d),
            });
            match d.killer {
                Some(killer) => {
                    entry["killed_by"] = labels.get(&killer).map_or("someone", String::as_str).into();
                    if let Some(place) = &d.killer_place {
                        entry["killer_was_at"] = place.as_str().into();
                    }
                    entry["how"] = deaths::how(d).into();
                }
                None => entry["killed_by"] = d.weapon.as_str().into(),
            }
            entry["notes"] = deaths::notes(d).into();
            entry
        })
        .collect();
    (rounds.into(), deaths.into())
}

/// What writes a review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Engine {
    /// Claude, through the Claude Code command, by model name (`sonnet`, `opus`…).
    Claude(String),
    /// A model file run on this computer (needs a build with the `ai` feature).
    Local(PathBuf),
}

impl Engine {
    /// The engine for `--model`: a Claude model name, a local model's name
    /// from `cs2a model list`, or a `.gguf` file. Without one: Claude if its
    /// command is installed, else the best local model.
    pub fn resolve(model: Option<&str>) -> Result<Engine> {
        let dir = crate::local::models_dir()?;
        match model {
            Some(m) if claude::is_model(m) => Ok(Engine::Claude(m.to_ascii_lowercase())),
            Some(m) => Ok(Engine::Local(models::resolve(&dir, m)?)),
            None if claude::program().is_some() => Ok(Engine::Claude(claude::DEFAULT_MODEL.into())),
            None => models::default_model(&dir).map(Engine::Local).map_err(|_| {
                anyhow::anyhow!(
                    "nothing to write a review with: install Claude Code (https://claude.com/claude-code) \
                     and sign in, or get a local model with `cs2a model pull`"
                )
            }),
        }
    }

    /// How much the engine can be trusted with.
    pub fn depth(&self) -> Depth {
        match self {
            Engine::Claude(_) => Depth::Full,
            Engine::Local(_) => Depth::Brief,
        }
    }

    /// The name reviews are saved under.
    pub fn key(&self) -> String {
        match self {
            Engine::Claude(model) => format!("claude:{model}"),
            Engine::Local(path) => path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
        }
    }

    /// The name to show people.
    pub fn title(&self) -> String {
        model_title(&self.key())
    }
}

/// "Claude Sonnet" or "Gemma 4 12B (4-bit)" for the name a review is saved under.
pub fn model_title(key: &str) -> String {
    if let Some(model) = key.strip_prefix("claude:") {
        let mut chars = model.chars();
        let name: String = chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default();
        return format!("Claude {name}");
    }
    models::MODELS.iter().find(|m| m.file == key).map_or(key, |m| m.title).to_string()
}

/// A review and where it came from.
pub struct Written {
    pub review: Review,
    /// The name it is saved under; see [`model_title`].
    pub model: String,
    /// Unix seconds.
    pub created_at: i64,
    /// Numbers in the review that aren't in the facts it was written from.
    pub unsupported: Vec<String>,
}

fn key<'a>(facts: &'a Facts, model: &'a str, version: &'a str) -> cs2_store::ReviewKey<'a> {
    cs2_store::ReviewKey {
        match_id: facts.played.match_id,
        steamid: facts.played.report.steamid,
        model,
        compared: &facts.compared,
        version,
    }
}

fn version() -> String {
    format!("{}.{FACTS_VERSION}", cs2_coach::PROMPT_VERSION)
}

/// The review `engine` already wrote for these facts, if it is saved.
pub fn saved(store: &Store, facts: &Facts, engine: &Engine) -> Result<Option<Written>> {
    let name = engine.key();
    let Some(saved) = store.review(key(facts, &name, &version()))? else {
        return Ok(None);
    };
    let review: Review = serde_json::from_str(&saved.review).context("reading the saved review")?;
    // Check against the facts it was written from: ranks shift as matches are added.
    let written_from: Value = serde_json::from_str(&saved.facts).context("reading the saved review's facts")?;
    let unsupported = cs2_coach::unsupported_numbers(&review, &written_from);
    Ok(Some(Written { review, model: name, created_at: saved.created_at, unsupported }))
}

/// Have `engine` write a review of these facts, and save it. `facts` must be
/// of the engine's [`Engine::depth`]. `on_text` is called with each piece of
/// the answer as a local model writes it; Claude answers all at once.
pub fn write(store: &Store, facts: &Facts, engine: &Engine, on_text: impl FnMut(&str)) -> Result<Written> {
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
    let review = match engine {
        Engine::Claude(model) => {
            let knowledge = claude::knowledge(&crate::local::knowledge_dir()?);
            claude::review(model, &facts.json, knowledge.as_deref())?
        }
        Engine::Local(model) => local_review(model, facts, now.subsec_nanos(), on_text)?,
    };
    let name = engine.key();
    store.save_review(key(facts, &name, &version()), &serde_json::to_string(&review)?, &facts.json.to_string())?;
    let unsupported = cs2_coach::unsupported_numbers(&review, &facts.json);
    Ok(Written { review, model: name, created_at: now.as_secs() as i64, unsupported })
}

/// The model is loaded for this one review and unloaded again, which frees
/// its memory. A new `seed` each time gives a different review of the same facts.
#[cfg(feature = "ai")]
fn local_review(model: &std::path::Path, facts: &Facts, seed: u32, on_text: impl FnMut(&str)) -> Result<Review> {
    let options = cs2_coach::Options { seed, ..Default::default() };
    cs2_coach::Coach::load(model, options)?.review(&facts.json, on_text)
}

#[cfg(not(feature = "ai"))]
fn local_review(_: &std::path::Path, _: &Facts, _: u32, _: impl FnMut(&str)) -> Result<Review> {
    bail!(
        "this cs2a was built without local models; use Claude (`--model sonnet`), or rebuild with \
         `--features cuda` (NVIDIA), `--features vulkan` (any GPU) or `--features ai` (CPU only)"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::timeline::{Death, RoundInfo, RoundPlayer};

    #[test]
    fn timeline_facts_leave_names_out_and_follow_the_player() {
        let player = |steamid, side: &str, equipment| RoundPlayer { steamid, side: side.into(), equipment, ..Default::default() };
        let timeline = Timeline {
            rounds: vec![
                RoundInfo {
                    number: 1,
                    winner: "CT".into(),
                    reason: "ct_win".into(),
                    bomb_planted: Some(75.0),
                    players: vec![player(1, "T", 800), player(2, "T", 700), player(3, "CT", 4000)],
                    ..Default::default()
                },
                // The player wasn't in this round.
                RoundInfo { number: 2, players: vec![player(2, "T", 700), player(3, "CT", 4000)], ..Default::default() },
            ],
            deaths: vec![
                Death { round: 1, seconds: 42.4, victim: 1, victim_side: "T".into(), killer: Some(3), weapon: "ak47".into(), place: Some("Ramp".into()), alive_team: 2, alive_enemies: 1, ..Default::default() },
                Death { round: 1, victim: 2, killer: Some(3), ..Default::default() },
            ],
        };
        let (rounds, deaths) = timeline_facts(&timeline, 1);
        assert_eq!(rounds.as_array().map(Vec::len), Some(1));
        assert_eq!(rounds[0]["result"], "lost");
        assert_eq!((rounds[0]["team_equipment"].as_i64(), rounds[0]["enemy_equipment"].as_i64()), (Some(1500), Some(4000)));
        assert_eq!(rounds[0]["bomb_planted_at"], "1:15");
        assert_eq!(deaths.as_array().map(Vec::len), Some(1), "only the player's own deaths");
        assert_eq!((deaths[0]["killed_by"].as_str(), deaths[0]["time"].as_str()), (Some("Enemy 1"), Some("0:42")));
        assert_eq!(deaths[0]["alive"], "2v1");
        assert!(deaths[0]["notes"].as_array().is_some_and(|n| n.iter().any(|x| x == "not traded")));
    }

    #[test]
    fn engines_have_names_for_saving_and_for_people() {
        let claude = Engine::Claude("opus".into());
        assert_eq!((claude.key().as_str(), claude.title().as_str()), ("claude:opus", "Claude Opus"));
        assert_eq!(claude.depth(), Depth::Full);
        let local = Engine::Local(format!("/models/{}", models::MODELS[0].file).into());
        assert_eq!((local.key().as_str(), local.title()), (models::MODELS[0].file, models::MODELS[0].title.to_string()));
        assert_eq!(local.depth(), Depth::Brief);
        assert_eq!(model_title("mine.gguf"), "mine.gguf");
        assert_eq!(Engine::resolve(Some("Sonnet")).ok(), Some(Engine::Claude("sonnet".into())));
    }
}
