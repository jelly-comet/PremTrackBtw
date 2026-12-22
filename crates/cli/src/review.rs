//! The facts an AI review is written from: one match of yours, set against
//! your earlier matches and a group of players.
//!
//! Everything the model may say has to be in here, already worked out. It is
//! bad at arithmetic, so comparisons ("worse than your average") are spelled
//! out rather than left for it to compute.

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use cs2_analysis::impact::{SwingEvent, SwingKind, t_win_probability};
use cs2_analysis::{duels, economy};
use cs2_analysis::timeline::{Death, Timeline};
use cs2_analysis::replay::Side;
use cs2_analysis::trends::Better;
use cs2_analysis::{PlayerReport, Verdict};
use cs2_coach::{Depth, Review};
use cs2_store::{PlayerMatch, Store};
use serde_json::{Value, json};

use crate::history::{area_name, date, fmt};
use crate::skills::{self, Score};
use crate::deaths::Lesson;
use crate::knowledge::{self, MapGuide};
use crate::goals::Measure;
use crate::texts::{self, Answer, Request};
use crate::{ai, deaths, habits, models};

/// A skill resting on fewer events than this in one match (say, two opening
/// duels) is left out: it is noise, and the model would read it as a weakness.
const MIN_EVENTS: f64 = 5.0;
/// A change smaller than this share of your average counts as "about the same".
const SAME_WITHIN: f64 = 0.05;

/// Bump when the facts change shape or meaning, so saved reviews are redone.
pub const FACTS_VERSION: u32 = 9;

pub struct Facts {
    pub player: String,
    /// What the match was compared with: the group and the number of earlier
    /// matches, after `premier/` when the player's matches of other modes
    /// were left out.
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

impl Which {
    /// The player's matches, newest first, and where this one is among them.
    pub fn find(self, store: &Store, steamid: u64) -> Result<(Vec<PlayerMatch>, usize)> {
        let mine = store.player_matches(steamid, None)?;
        if mine.is_empty() {
            bail!("no saved matches for {steamid}; run `prem-track-btw fetch` or `prem-track-btw import` first");
        }
        let index = match self {
            Which::Nth(nth) => nth.checked_sub(1).context("matches are numbered from 1 (your newest)")?,
            Which::Id(id) => mine.iter().position(|m| m.match_id == id).context("that player isn't in this match")?,
        };
        if index >= mine.len() {
            bail!("there is no match {}; you have {} saved", index + 1, mine.len());
        }
        Ok((mine, index))
    }
}

/// Facts for one of a player's matches, compared with the `last` matches
/// before it and ranked against the other players in their matches. A full
/// review also gets every round
/// and death.
pub fn facts(
    store: &Store,
    steamid: u64,
    which: Which,
    last: usize,
    depth: Depth,
) -> Result<Facts> {
    let (mine, index) = which.find(store, steamid)?;
    let played = &mine[index];
    let earlier: Vec<&PlayerReport> = mine[index + 1..].iter().take(last).map(|m| &m.report).collect();
    let others = store.lobby_reports(steamid)?;
    let scores = skills::scores(&[&played.report], &earlier, &others.reports);

    let (r, s, m) = (&played.report, &played.report.stats, &played.report.metrics);
    let util = &m.utility;
    let mut json = json!({
        "match": {
            "map": map_name(&played.map),
            "date": date(played.played_at),
            "result": habits::result(r),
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
            "rank": format!("{} ({} matches)", skills::GROUP, others.matches),
        },
        "skills": scores.iter()
            .filter(|s| s.metric.volume([&played.report]) >= MIN_EVENTS)
            .filter_map(|s| skill(s, "this_match", "your_average"))
            .collect::<Vec<_>>(),
        "problems_found": notes(r, Verdict::Improve),
        "strengths_found": notes(r, Verdict::Strength),
    });
    let sprays = spray_facts(&m.aim.spray_traces);
    if !sprays.is_empty() {
        json["spray_guides"] = Value::Array(sprays);
    }
    let goals = crate::goals::in_match(store, &mine, index)?;
    if !goals.is_empty() {
        json["goals"] = goals.into();
    }
    let guide = knowledge::guide(&played.map);
    let timeline = store.timeline(played.match_id)?;
    match (depth, timeline) {
        (Depth::Full, None) => bail!(
            "this match was analyzed before rounds and deaths were recorded; run `prem-track-btw import` to analyze your demos again"
        ),
        (Depth::Full, Some(timeline)) => {
            let mut swing = store.swing(played.match_id)?.unwrap_or_default();
            swing.retain(|e| e.player == steamid);
            let (rounds, deaths) = timeline_facts(&timeline, steamid, guide.as_ref(), &swing);
            json["rounds"] = rounds;
            json["deaths"] = deaths;
            let best = best_moments(&swing);
            if !best.is_empty() {
                json["best_moments"] = best.into();
            }
            let clutches = duels::clutches(&timeline, steamid);
            if !clutches.is_empty() {
                json["clutches"] = clutches.iter().map(clutch).collect();
            }
            if let Some(guide) = &guide {
                json["map_guide"] = guide_facts(guide, timeline.deaths.iter().filter(|d| d.victim == steamid));
            }
        }
        // A brief review (a small local model) gets the deaths summed up:
        // all of them would not fit its context.
        (Depth::Brief, Some(timeline)) => {
            let mine: Vec<&Death> = timeline.deaths.iter().filter(|d| d.victim == steamid).collect();
            json["how_you_died"] = how_you_died(&mine);
            json["where_you_died"] = where_you_died(&mine, guide.as_ref());
        }
        (Depth::Brief, None) => {}
    }
    // A store that leaves out some of the player's matches (the app's)
    // compares with other ones than `prem-track-btw review` does: that review is kept
    // apart. When it leaves out none, the facts are the same and so is the key.
    let compared = texts::scoped(store, steamid, &format!("lobbies/{last}"))?;
    Ok(Facts { player: r.name.clone(), compared, played: played.clone(), json })
}

/// Sprays with a gun in a match before its guide is given.
const MIN_SPRAYS_FOR_GUIDE: u32 = 3;
/// Spray guides given, for the guns sprayed with most.
const SPRAY_GUIDES: usize = 2;

/// How the guns the player sprayed with most in the match kick, and how to
/// control them, from the built-in spray guides.
fn spray_facts(traces: &[cs2_analysis::guns::Trace]) -> Vec<Value> {
    let mut used: Vec<_> = traces.iter().filter(|t| t.sprays() >= MIN_SPRAYS_FOR_GUIDE).collect();
    used.sort_by(|a, b| b.sprays().cmp(&a.sprays()).then_with(|| a.weapon.cmp(&b.weapon)));
    used.into_iter()
        .filter_map(|t| {
            let guide = knowledge::spray(&t.weapon)?;
            Some(json!({
                "gun": cs2_analysis::weapons::display_name(&t.weapon),
                "sprays_this_match": t.sprays(),
                "how_it_sprays": guide.pattern,
                "how_to_control_it": guide.control,
            }))
        })
        .take(SPRAY_GUIDES)
        .collect()
}

/// "Mirage" for `de_mirage`: the model repeats the name as it is given.
pub fn map_name(map: &str) -> String {
    let name = map.strip_prefix("de_").or_else(|| map.strip_prefix("cs_")).unwrap_or(map);
    let mut chars = name.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// Every skill over several matches, for a report on them: `now` against
/// `before`, and what tracks it when it is one to work on.
pub fn skill_facts(scores: &[Score]) -> Vec<Value> {
    scores
        .iter()
        .filter_map(|s| {
            let mut out = skill(s, "now", "before")?;
            if skills::FAMILIES.iter().any(|f| f.metrics.contains(&s.metric.key)) {
                out["measure"] = Measure::Metric(s.metric).key().into();
            }
            Some(out)
        })
        .collect()
}

/// A skill's value under the name `now`, against the one before it under `before`.
fn skill(score: &Score, now: &str, before: &str) -> Option<Value> {
    let metric = score.metric;
    let you = score.you?;
    let mut out = json!({
        "skill": metric.label,
        "area": area_name(metric.area).to_lowercase(),
        now: fmt(metric, you),
        "better_is": match metric.better {
            Better::Higher => "higher",
            Better::Lower => "lower",
        },
    });
    if let Some(previous) = score.previous {
        out[before] = fmt(metric, previous).into();
        out[format!("vs_{before}")] = if (you - previous).abs() <= SAME_WITHIN * previous.abs() {
            "about the same"
        } else if metric.improved(previous, you) {
            "better"
        } else {
            "worse"
        }
        .into();
    }
    // In words: a bare "percentile: 98" gets quoted back as "98% of your shots".
    if let Some(p) = score.percentile {
        out["rank"] = format!("{}: better than {:.0}% of {}", skills::verdict(p).to_lowercase(), p, skills::GROUP).into();
    }
    Some(out)
}

fn notes(report: &PlayerReport, verdict: Verdict) -> Vec<&str> {
    report.insights.iter().filter(|i| i.verdict == verdict).map(|i| i.message.as_str()).collect()
}

/// Kills and plants worth naming, and from how many points of win
/// probability on.
const BEST_MOMENTS: usize = 4;
const BEST_MOMENT_POINTS: f32 = 0.15;

/// A death that takes this much win probability cost the team a lot; one
/// that takes less than the other hardly mattered.
const COSTLY: f64 = 0.18;
const CHEAP: f64 = 0.08;

/// A change to the team's chance of winning the round, before and after it,
/// and in words how much that is: the model misjudges the bare numbers.
/// A kill counts as a whole here, however the damage was shared.
pub fn win_chance(e: &SwingEvent, side: Option<Side>) -> Option<String> {
    let before = side_win_probability(side?, e.alive, e.planted);
    let whole = if e.share > 0.0 { e.change / e.share } else { e.change };
    let after = (before + f64::from(whole)).clamp(0.0, 1.0);
    let size = match (after - before).abs() {
        x if x >= COSTLY => "mattered a lot",
        x if x < CHEAP => "hardly mattered",
        _ => "mattered",
    };
    Some(format!("{:.0}% before, {:.0}% after: {size}", 100.0 * before, 100.0 * after))
}

/// The chance that `side` wins a round with `alive` players of its own and
/// of the enemy's left.
pub fn side_win_probability(side: Side, alive: (u32, u32), planted: bool) -> f64 {
    match side {
        Side::T => t_win_probability(alive.0, alive.1, planted),
        Side::Ct => 1.0 - t_win_probability(alive.1, alive.0, planted),
    }
}

/// The player's kills and plants that helped win a round the most.
fn best_moments(swing: &[SwingEvent]) -> Vec<Value> {
    let mut best: Vec<&SwingEvent> = swing
        .iter()
        .filter(|e| e.change >= BEST_MOMENT_POINTS && (e.kind == SwingKind::Plant || (e.kind == SwingKind::Kill && e.killed)))
        .collect();
    best.sort_by(|a, b| b.change.total_cmp(&a.change));
    best.into_iter()
        .take(BEST_MOMENTS)
        .map(|e| {
            json!({
                "round": e.round,
                "time": deaths::clock(e.seconds),
                "what": if e.kind == SwingKind::Plant { "planted the bomb" } else { "got a kill" },
                "alive": format!("{}v{}", e.alive.0, e.alive.1),
                "raised_win_chance_by": format!("{:.0} points", 100.0 * e.change),
            })
        })
        .collect()
}

fn clutch(c: &duels::Clutch) -> Value {
    json!({
        "round": c.round,
        "situation": format!("1v{}", c.opponents),
        "result": if c.won { "won" } else if c.saved { "lost, but saved the weapons" } else { "lost" },
        "kills": c.kills,
    })
}

/// The player's own death among `swing` that `d` is.
pub fn swing_of<'a>(d: &Death, swing: &'a [SwingEvent]) -> Option<&'a SwingEvent> {
    // Both times come from the same tick of the demo.
    swing.iter().find(|e| e.kind == SwingKind::Death && e.round == d.round && (e.seconds - d.seconds).abs() < 0.05)
}

/// The player's rounds and deaths, with everyone else called "Enemy 1" or
/// "Teammate 2": names are of no use to a review, and need not leave this
/// computer.
fn timeline_facts(timeline: &Timeline, me: u64, guide: Option<&MapGuide>, swing: &[SwingEvent]) -> (Value, Value) {
    let mut labels: HashMap<u64, String> = HashMap::new();
    let (mut teammates, mut enemies) = (0, 0);
    let mut rounds = Vec::new();
    let format = economy::Format::of(timeline);
    let buys = economy::rounds(timeline, me).unwrap_or_default();
    for round in &timeline.rounds {
        let Some(mine) = round.players.iter().find(|p| p.steamid == me) else {
            continue;
        };
        // Each team's equipment, all told, and its buy, as the Economy page names it.
        let equipment = |ours: bool| round.players.iter().filter(|p| (p.side == mine.side) == ours).map(|p| p.equipment).sum::<i32>();
        let (team_buy, enemy_buy) = economy::team_buys(round, &mine.side, format);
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
            "team_buy": team_buy.name(),
            "enemy_buy": enemy_buy.name(),
            "kills": mine.kills,
            "damage": mine.damage,
            "died": mine.died,
        });
        if let Some(seconds) = round.bomb_planted {
            entry["bomb_planted_at"] = deaths::clock(seconds).into();
        }
        if !swing.is_empty() {
            let points: f32 = swing.iter().filter(|e| e.round == round.number).map(|e| 100.0 * e.change).sum();
            entry["your_swing"] = (points.round() as i32).into();
        }
        let mistakes = buys.iter().filter(|b| b.number == round.number).flat_map(|b| &b.mistakes);
        let mistakes: Vec<&str> = mistakes.map(|m| m.detail.as_str()).collect();
        if !mistakes.is_empty() {
            entry["buy_mistakes"] = mistakes.into();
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
            if let Some(chance) = swing_of(d, swing).and_then(|e| win_chance(e, Side::from_short(&d.victim_side))) {
                entry["win_chance"] = chance.into();
            }
            entry["notes"] = deaths::notes(d).into();
            let lessons: Vec<&str> = deaths::lessons(d).into_iter().map(Lesson::label).collect();
            if !lessons.is_empty() {
                entry["lessons"] = lessons.into();
            }
            if let Some(angle) = angle(d, guide) {
                entry["angle"] = angle.into();
            }
            entry
        })
        .collect();
    (rounds.into(), deaths.into())
}

/// The guide's note on the line of fire a death came from.
pub fn angle<'a>(d: &Death, guide: Option<&'a MapGuide>) -> Option<&'a str> {
    guide?.angle(d.killer_place.as_deref()?, d.place.as_deref()?)
}

/// The map guide's entries for the places in these deaths: what each place
/// is, and how to play it on the side the player died there on.
fn guide_facts<'a>(guide: &MapGuide, deaths: impl Iterator<Item = &'a Death>) -> Value {
    // Place -> the sides the player died there on, in the order first met.
    let mut places: Vec<(&str, Vec<&str>)> = Vec::new();
    let mut add = |place: Option<&'a str>, side: Option<&'a str>| {
        let Some(place) = place.filter(|p| guide.places.contains_key(*p)) else { return };
        let i = places.iter().position(|(p, _)| *p == place).unwrap_or_else(|| {
            places.push((place, Vec::new()));
            places.len() - 1
        });
        if let Some(side) = side.filter(|s| !places[i].1.contains(s)) {
            places[i].1.push(side);
        }
    };
    for d in deaths.filter(|d| !d.after_round_end) {
        add(d.place.as_deref(), Some(d.victim_side.as_str()));
        add(d.killer_place.as_deref(), None);
    }
    let places: Vec<Value> = places
        .into_iter()
        .map(|(place, sides)| {
            let mut entry = json!({ "place": place, "what": guide.places[place].what });
            for side in sides {
                if let Some(advice) = guide.advice(place, side) {
                    entry[format!("as_{side}")] = advice.into();
                }
            }
            entry
        })
        .collect();
    json!({ "summary": guide.summary, "places": places })
}

/// Deaths that cost the round something: not after it was decided.
fn counted<'a>(deaths: &[&'a Death]) -> impl Iterator<Item = &'a Death> {
    deaths.iter().copied().filter(|d| !d.after_round_end)
}

/// `(item, count)`, most common first, ties in the order first met.
pub(crate) fn tally<T: PartialEq>(items: impl Iterator<Item = T>) -> Vec<(T, usize)> {
    let mut out: Vec<(T, usize)> = Vec::new();
    for item in items {
        match out.iter_mut().find(|(t, _)| *t == item) {
            Some((_, n)) => *n += 1,
            None => out.push((item, 1)),
        }
    }
    out.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    out
}

/// A lesson needs this many deaths in a match before it is a pattern.
const PATTERN_DEATHS: usize = 2;
/// At most this many places, for a small model's context.
const BRIEF_PLACES: usize = 3;

/// How often each lesson showed in the player's deaths, for a brief review.
fn how_you_died(deaths: &[&Death]) -> Value {
    let lessons = tally(counted(deaths).flat_map(deaths::lessons));
    json!({
        "deaths_counted": counted(deaths).count(),
        "patterns": lessons.into_iter()
            .filter(|(_, n)| *n >= PATTERN_DEATHS)
            .map(|(lesson, n)| format!("{}: {n} deaths", lesson.label()))
            .collect::<Vec<_>>(),
    })
}

/// The places the player died most, with what the deaths there had in
/// common and the map guide's advice, for a brief review.
fn where_you_died(deaths: &[&Death], guide: Option<&MapGuide>) -> Value {
    let spots = tally(counted(deaths).filter_map(|d| Some((d.place.as_deref()?, d.victim_side.as_str()))));
    let spots = spots.into_iter().filter(|(_, n)| *n >= PATTERN_DEATHS).take(BRIEF_PLACES).map(|((place, side), n)| {
        let here: Vec<&Death> =
            counted(deaths).filter(|d| d.place.as_deref() == Some(place) && d.victim_side == side).collect();
        let from = tally(here.iter().filter_map(|d| d.killer_place.as_deref()));
        let common = tally(here.iter().flat_map(|d| deaths::lessons(d)));
        let mut entry = json!({
            "place": place,
            "side": side,
            "deaths": n,
            "rounds": here.iter().map(|d| d.round).collect::<Vec<_>>(),
            "killed_from": from.iter().map(|(p, n)| format!("{n} from {p}")).collect::<Vec<_>>(),
            "common": common.iter()
                .filter(|(_, n)| *n >= PATTERN_DEATHS)
                .map(|(lesson, n)| format!("{}: {n} of these deaths", lesson.label()))
                .collect::<Vec<_>>(),
        });
        if let Some(guide) = guide {
            add_guide_notes(&mut entry, guide, place, side, &from);
        }
        entry
    });
    spots.collect::<Vec<_>>().into()
}

/// Add what the map guide says about `place` to an entry on the deaths
/// there: what it is, how to play it on `side`, and the line of fire most of
/// them came through (`from`: where the killers stood, most first).
pub fn add_guide_notes(entry: &mut Value, guide: &MapGuide, place: &str, side: &str, from: &[(&str, usize)]) {
    if let Some(about) = guide.places.get(place) {
        entry["about"] = about.what.as_str().into();
    }
    if let Some(advice) = guide.advice(place, side) {
        entry["advice"] = advice.into();
    }
    let usual = from.first().filter(|(_, n)| *n >= PATTERN_DEATHS);
    if let Some(angle) = usual.and_then(|(from, _)| guide.angle(from, place)) {
        entry["angle"] = angle.into();
    }
}

/// What writes a review: a model file run on this computer with llama.cpp
/// (in a build with the `ai` feature).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Engine {
    pub path: PathBuf,
    /// How much it can be trusted with: a known model's depth, else whether
    /// the settings say the model file gets the full review.
    pub depth: Depth,
    /// The longest prompt and answer together, in tokens, from the settings.
    pub context: u32,
}

/// Whether this build can run models: built with the `ai` feature.
pub const CAN_RUN_MODELS: bool = cfg!(feature = "ai");

/// Why a build without the `ai` feature can't write reviews.
pub const NO_LLAMA: &str = "this prem-track-btw was built without llama.cpp, so it can't run models; rebuild \
                            with the `vulkan` feature (the default) or `--features ai` (CPU only)";

impl Engine {
    /// The engine for `--model` (a known model's name from `prem-track-btw model
    /// list` or a `.gguf` file), else the default from the AI settings, else
    /// the best installed model.
    pub fn resolve(model: Option<&str>) -> Result<Engine> {
        let config = ai::Config::load()?;
        Self::resolve_with(&config, &config.models_dir()?, model)
    }

    pub fn resolve_with(config: &ai::Config, dir: &std::path::Path, model: Option<&str>) -> Result<Engine> {
        if let Some(m) = model {
            return Ok(Self::for_path(config, models::resolve(dir, m)?));
        }
        // A default that is gone (deleted, or its file moved) doesn't stand
        // in the way of the models that are there.
        let default = config.default_model.as_deref().and_then(|m| models::resolve(dir, m).ok());
        match default.filter(|p| p.is_file()) {
            Some(path) => Ok(Self::for_path(config, path)),
            None => Self::best(config, dir),
        }
    }

    /// The engine used when none is named or set as the default: the best
    /// installed model.
    pub fn best(config: &ai::Config, dir: &std::path::Path) -> Result<Engine> {
        Ok(Self::for_path(config, models::default_model(dir, config)?))
    }

    fn for_path(config: &ai::Config, path: PathBuf) -> Engine {
        let file = path.file_name().unwrap_or_default().to_string_lossy();
        let depth = match models::by_file(&file) {
            Some(known) => known.depth,
            None if config.custom(&path).is_some_and(|m| m.full) => Depth::Full,
            None => Depth::Brief,
        };
        Engine { path, depth, context: config.context() }
    }

    /// Every engine that could write a review here, best first: the known
    /// models that are installed, then other model files in the models
    /// folder and those added in the settings. None if this build can't run
    /// models.
    pub fn choices() -> Vec<Engine> {
        if !CAN_RUN_MODELS {
            return Vec::new();
        }
        let Ok(config) = ai::Config::load() else { return Vec::new() };
        let Ok(dir) = config.models_dir() else { return Vec::new() };
        Self::choices_with(&config, &dir)
    }

    pub fn choices_with(config: &ai::Config, dir: &std::path::Path) -> Vec<Engine> {
        let known = models::MODELS.iter().filter(|m| m.installed(dir)).map(|m| m.path(dir));
        let own = models::own(dir, config).into_iter().filter(|p| p.is_file());
        known.chain(own).map(|p| Self::for_path(config, p)).collect()
    }

    /// What [`Engine::resolve`] turns back into this engine: for remembering
    /// a choice. A known model's name only for its file in the models
    /// folder: a copy of that file elsewhere goes by its path.
    pub fn id(&self) -> String {
        match (self.known(), crate::local::models_dir()) {
            (Some(known), Ok(dir)) if known.path(&dir) == self.path => known.name.into(),
            _ => self.path.to_string_lossy().into_owned(),
        }
    }

    /// The known model this engine runs, if it is one.
    fn known(&self) -> Option<&'static models::Model> {
        models::by_file(&self.key())
    }

    /// The name reviews are saved under.
    pub fn key(&self) -> String {
        self.path.file_name().unwrap_or_default().to_string_lossy().into_owned()
    }

    /// The name to show people.
    pub fn title(&self) -> String {
        model_title(&self.key())
    }
}

/// "Gemma 4 12B (4-bit)" for the name a review is saved under.
pub fn model_title(key: &str) -> String {
    models::by_file(key).map_or(key, |m| m.title).to_string()
}

/// A review and where it came from.
pub type Written = texts::Written<Review>;

impl Answer for Review {
    fn texts(&self) -> Vec<&str> {
        let focus = self.focus.iter().flat_map(|f| [&f.title, &f.evidence, &f.advice]);
        let rewatch = self.rewatch.iter().map(|r| &r.why);
        let all = [&self.summary].into_iter().chain(focus).chain(&self.strengths).chain(rewatch).chain(&self.plan);
        all.map(String::as_str).collect()
    }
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

/// The version a review is saved under. Full reviews get their own: local
/// models once wrote only brief reviews under the plain version, and one
/// that now writes full ones must not show those.
fn version(engine: &Engine) -> String {
    let plain = format!("{}.{FACTS_VERSION}", cs2_coach::PROMPT_VERSION);
    match engine.depth {
        Depth::Full => format!("{plain}.full"),
        Depth::Brief => plain,
    }
}

/// The review `engine` already wrote for these facts, if it is saved.
pub fn saved(store: &Store, facts: &Facts, engine: &Engine) -> Result<Option<Written>> {
    let name = engine.key();
    let saved = store.review(key(facts, &name, &version(engine)))?;
    saved.map(|s| Written::read(&s, name, "review")).transpose()
}

/// Have `engine` write a review of these facts, and save it. `facts` must be
/// of the engine's [`Engine::depth`]. `on_text` is called with each piece of
/// the answer as the model writes it.
pub fn write(store: &Store, facts: &Facts, engine: &Engine, on_text: impl FnMut(&str)) -> Result<Written> {
    let request = Request {
        instructions: cs2_coach::instructions(engine.depth),
        facts: &facts.json,
        schema: cs2_coach::schema(engine.depth),
        max_tokens: cs2_coach::max_tokens(engine.depth),
        knowledge: true,
    };
    let review: Review = texts::ask(engine, &request, on_text)?;
    let name = engine.key();
    store.save_review(key(facts, &name, &version(engine)), &serde_json::to_string(&review)?, &facts.json.to_string())?;
    Ok(Written::new(review, name, &facts.json))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::timeline::{Death, RoundInfo, RoundPlayer};
    use std::fs::File;

    fn player(steamid: u64, side: &str, equipment: i32) -> RoundPlayer {
        RoundPlayer { steamid, side: side.into(), equipment, ..Default::default() }
    }

    #[test]
    fn timeline_facts_leave_names_out_and_follow_the_player() {
        let timeline = Timeline {
            rounds: vec![
                RoundInfo {
                    number: 2,
                    winner: "CT".into(),
                    reason: "ct_win".into(),
                    bomb_planted: Some(75.0),
                    players: vec![player(1, "T", 800), player(2, "T", 700), player(3, "CT", 4000)],
                    ..Default::default()
                },
                // The player wasn't in this round.
                RoundInfo { number: 3, players: vec![player(2, "T", 700), player(3, "CT", 4000)], ..Default::default() },
            ],
            deaths: vec![
                Death { round: 2, seconds: 42.4, victim: 1, victim_side: "T".into(), killer: Some(3), weapon: "ak47".into(), place: Some("Ramp".into()), alive_team: 2, alive_enemies: 1, ..Default::default() },
                Death { round: 2, victim: 2, killer: Some(3), ..Default::default() },
            ],
            ..Default::default()
        };
        let (rounds, deaths) = timeline_facts(&timeline, 1, None, &[]);
        assert_eq!(rounds.as_array().map(Vec::len), Some(1));
        assert_eq!(rounds[0]["result"], "lost");
        assert_eq!((rounds[0]["team_equipment"].as_i64(), rounds[0]["enemy_equipment"].as_i64()), (Some(1500), Some(4000)));
        assert_eq!(rounds[0]["bomb_planted_at"], "1:15");
        assert_eq!((rounds[0]["team_buy"].as_str(), rounds[0]["enemy_buy"].as_str()), (Some("Eco"), Some("Full buy")));
        assert_eq!(deaths.as_array().map(Vec::len), Some(1), "only the player's own deaths");
        assert_eq!((deaths[0]["killed_by"].as_str(), deaths[0]["time"].as_str()), (Some("Enemy 1"), Some("0:42")));
        assert_eq!(deaths[0]["alive"], "2v1");
        assert!(deaths[0]["notes"].as_array().is_some_and(|n| n.iter().any(|x| x == "not traded")));
    }

    #[test]
    fn deaths_say_what_they_cost() {
        let death = Death { round: 2, seconds: 42.4, victim: 1, victim_side: "CT".into(), killer: Some(3), ..Default::default() };
        let timeline = Timeline {
            rounds: vec![RoundInfo { number: 2, players: vec![player(1, "CT", 800), player(3, "T", 800)], ..Default::default() }],
            deaths: vec![death.clone()],
            ..Default::default()
        };
        let change = |kind, seconds, change| SwingEvent { player: 1, round: 2, seconds, kind, alive: (2, 2), change, killed: true, ..Default::default() };
        let swing = [change(SwingKind::Kill, 10.0, 0.25), change(SwingKind::Death, 42.4, -0.30), change(SwingKind::Kill, 50.0, 0.05)];
        let (rounds, deaths) = timeline_facts(&timeline, 1, None, &swing);
        assert_eq!(rounds[0]["your_swing"], 0);
        // An even 2v2 is a little better than even for CT.
        assert_eq!(deaths[0]["win_chance"], "51% before, 21% after: mattered a lot");
        assert!(swing_of(&Death { seconds: 41.0, ..death }, &swing).is_none(), "another death");
        let best = best_moments(&swing);
        assert_eq!(best.len(), 1, "small ones aren't worth naming");
        assert_eq!((best[0]["time"].as_str(), best[0]["raised_win_chance_by"].as_str()), (Some("0:10"), Some("25 points")));
    }

    #[test]
    fn rounds_name_each_teams_buy() {
        let round = |number, side: &str, mine, enemy| RoundInfo {
            number,
            players: vec![player(1, side, mine), player(2, if side == "T" { "CT" } else { "T" }, enemy)],
            ..Default::default()
        };
        let timeline = Timeline {
            rounds: vec![
                round(1, "T", 1000, 850),
                round(2, "T", 900, 700),
                round(3, "T", 3000, 4500),
                round(4, "T", 1500, 3700),
                // After the switch, and in overtime: first on a side, but rich.
                round(13, "CT", 1000, 1000),
                round(25, "T", 5000, 5000),
            ],
            ..Default::default()
        };
        let (rounds, _) = timeline_facts(&timeline, 1, None, &[]);
        let buys: Vec<(&str, &str)> =
            rounds.as_array().unwrap().iter().map(|r| (r["team_buy"].as_str().unwrap(), r["enemy_buy"].as_str().unwrap())).collect();
        assert_eq!(
            buys,
            [
                ("Pistol round", "Pistol round"),
                ("Eco", "Eco"),
                ("Force buy", "Full buy"),
                ("Semi-eco", "Full buy"),
                ("Pistol round", "Pistol round"),
                ("Full buy", "Full buy"),
            ]
        );
    }

    /// A CT on Mirage's A site, shot from Palace with nobody near to trade.
    fn on_a(round: i32) -> Death {
        Death {
            round,
            victim: 1,
            victim_side: "CT".into(),
            place: Some("Bombsite A".into()),
            killer: Some(3),
            killer_place: Some("Palace Interior".into()),
            alive_team: 5,
            alive_enemies: 5,
            nearest_teammate: Some(30.0 * 52.5),
            health: 100,
            ..Default::default()
        }
    }

    #[test]
    fn spray_guides_follow_the_guns_sprayed_with_most() {
        use cs2_analysis::guns::{Trace, TracePoint};
        let trace = |weapon: &str, sprays| Trace { weapon: weapon.into(), bullets: vec![TracePoint { n: sprays, ..Default::default() }] };
        let facts = spray_facts(&[trace("mp9", 3), trace("ak47", 9), trace("m4a1", 2), trace("famas", 4)]);
        let guns: Vec<&str> = facts.iter().map(|f| f["gun"].as_str().unwrap()).collect();
        assert_eq!(guns, ["AK-47", "FAMAS"], "most sprays first; too few for the M4A4");
        assert_eq!(facts[0]["sprays_this_match"], 9);
        assert!(facts[0]["how_to_control_it"].as_str().is_some_and(|t| !t.is_empty()));
    }

    #[test]
    fn deaths_get_lessons_and_the_guides_angle() {
        let mirage = knowledge::guide("de_mirage").unwrap();
        let timeline = Timeline { deaths: vec![on_a(3)], ..Default::default() };
        let (_, deaths) = timeline_facts(&timeline, 1, Some(&mirage), &[]);
        assert_eq!(deaths[0]["lessons"], json!(["no teammate close enough to trade you"]));
        assert_eq!(deaths[0]["angle"].as_str(), mirage.angle("Palace Interior", "Bombsite A"));
        let guide = guide_facts(&mirage, timeline.deaths.iter());
        let places = guide["places"].as_array().unwrap();
        assert_eq!(places.len(), 2);
        assert!(places[0]["as_CT"].is_string() && places[0]["as_T"].is_null(), "advice for the side died on");
        assert!(places[1]["as_CT"].is_null() && places[1]["as_T"].is_null(), "where the killer stood: what it is only");
    }

    #[test]
    fn brief_facts_sum_up_where_deaths_repeat() {
        let mirage = knowledge::guide("de_mirage").unwrap();
        let late = Death { after_round_end: true, ..on_a(9) };
        let mid = Death { place: Some("Middle".into()), ..on_a(5) };
        let deaths = [on_a(3), mid, on_a(7), late];
        let mine: Vec<&Death> = deaths.iter().collect();

        let how = how_you_died(&mine);
        assert_eq!(how["deaths_counted"], 3, "deaths after the round was decided cost nothing");
        assert_eq!(how["patterns"], json!(["no teammate close enough to trade you: 3 deaths"]));

        let spots = where_you_died(&mine, Some(&mirage));
        assert_eq!(spots.as_array().map(Vec::len), Some(1), "one death in mid is not a pattern");
        assert_eq!(spots[0]["rounds"], json!([3, 7]));
        assert_eq!(spots[0]["killed_from"], json!(["2 from Palace Interior"]));
        assert_eq!(spots[0]["common"], json!(["no teammate close enough to trade you: 2 of these deaths"]));
        assert_eq!(spots[0]["advice"].as_str(), mirage.advice("Bombsite A", "CT"));
        assert!(spots[0]["angle"].is_string());
        assert!(where_you_died(&mine, None)[0]["advice"].is_null(), "no guide, no notes");
    }

    #[test]
    fn every_text_of_a_review_is_checked() -> Result<()> {
        let review: Review = serde_json::from_value(json!({
            "summary": "1", "strengths": ["5"], "plan": ["7"],
            "focus": [{ "area": "aim", "title": "2", "evidence": "3", "advice": "4" }],
            "rewatch": [{ "round": 8, "time": "0:09", "why": "6" }],
        }))?;
        assert_eq!(review.texts(), ["1", "2", "3", "4", "5", "6", "7"]);
        Ok(())
    }

    #[test]
    fn engines_have_names_for_saving_and_for_people() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-engines-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let mut config = ai::Config::default();
        let gemma = Engine::for_path(&config, models::MODELS[0].path(&dir));
        assert_eq!((gemma.key().as_str(), gemma.title()), (models::MODELS[0].file, models::MODELS[0].title.to_string()));
        assert_eq!(gemma.depth, Depth::Full, "Gemma 4 12B writes full reviews");
        assert_eq!(gemma.id(), gemma.path.to_string_lossy(), "a copy outside the models folder goes by its path");
        let installed = Engine::for_path(&config, models::MODELS[0].path(&crate::local::models_dir()?));
        assert_eq!(installed.id(), models::MODELS[0].name);

        let mine = dir.join("mine.gguf");
        std::fs::write(&mine, b"x")?;
        assert_eq!(Engine::for_path(&config, mine.clone()).depth, Depth::Brief, "unknown models get the brief review");
        config.add_model(mine.clone(), true);
        let full = Engine::for_path(&config, mine.clone());
        assert_eq!(full.depth, Depth::Full, "unless the settings say otherwise");
        assert_eq!((full.id(), model_title("mine.gguf")), (mine.to_string_lossy().into_owned(), "mine.gguf".into()));
        assert!(version(&gemma) != version(&Engine::for_path(&ai::Config::default(), mine.clone())), "saved apart");

        // The default from the settings wins over the best installed model.
        File::create(models::MODELS[0].path(&dir))?.set_len(models::MODELS[0].size)?;
        assert_eq!(Engine::resolve_with(&config, &dir, None)?.path, models::MODELS[0].path(&dir));
        config.default_model = Some(mine.to_string_lossy().into_owned());
        assert_eq!(Engine::resolve_with(&config, &dir, None)?, full);
        assert_eq!(Engine::resolve_with(&config, &dir, Some("gemma-12b"))?.path, models::MODELS[0].path(&dir));
        // A default that is gone gives way to the best installed model.
        let gone = ai::Config { default_model: Some("gemma-12b-q3".into()), ..Default::default() };
        assert_eq!(Engine::resolve_with(&gone, &dir, None)?.path, models::MODELS[0].path(&dir));
        // A path is looked up as the settings keep it: absolute.
        let relative = Engine::resolve_with(&config, &dir, Some("some/mine.gguf"))?;
        assert!(relative.path.is_absolute());

        let choices = Engine::choices_with(&config, &dir);
        assert_eq!(choices.len(), 2, "the file in the folder and the one added are the same file");
        for engine in choices {
            assert_eq!(Engine::resolve_with(&config, &dir, Some(&engine.id()))?, engine, "a choice can be remembered");
        }
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
