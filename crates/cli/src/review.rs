//! The facts an AI review is written from: one match of yours, set against
//! your earlier matches and a group of players.
//!
//! Everything the model may say has to be in here, already worked out. It is
//! bad at arithmetic, so comparisons ("worse than your average") are spelled
//! out rather than left for it to compute.

use anyhow::{Context, Result, bail};
use cs2_analysis::trends::Better;
use cs2_analysis::{MatchResult, PlayerReport, Verdict};
use cs2_store::{PlayerMatch, Store};
use serde_json::{Value, json};

use crate::history::{area_name, date, fmt};
use crate::skills::{self, GroupChoice, Score};

/// A skill resting on fewer events than this in one match (say, two opening
/// duels) is left out: it is noise, and the model would read it as a weakness.
const MIN_EVENTS: f64 = 5.0;
/// A change smaller than this share of your average counts as "about the same".
const SAME_WITHIN: f64 = 0.05;

/// Bump when the facts change shape or meaning, so saved reviews are redone.
pub const FACTS_VERSION: u32 = 2;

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
/// before it and ranked against `group`.
pub fn facts(store: &Store, steamid: u64, which: Which, group: &GroupChoice, last: usize) -> Result<Facts> {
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
    let json = json!({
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

/// A review and where it came from.
#[cfg(feature = "ai")]
pub struct Written {
    pub review: cs2_coach::Review,
    /// The model's file name.
    pub model: String,
    /// Unix seconds.
    pub created_at: i64,
    /// Numbers in the review that aren't in the facts it was written from.
    pub unsupported: Vec<String>,
}

#[cfg(feature = "ai")]
fn key<'a>(facts: &'a Facts, model: &'a str, version: &'a str) -> cs2_store::ReviewKey<'a> {
    cs2_store::ReviewKey {
        match_id: facts.played.match_id,
        steamid: facts.played.report.steamid,
        model,
        compared: &facts.compared,
        version,
    }
}

#[cfg(feature = "ai")]
fn version() -> String {
    format!("{}.{FACTS_VERSION}", cs2_coach::PROMPT_VERSION)
}

#[cfg(feature = "ai")]
fn file_name(model: &std::path::Path) -> String {
    model.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// The review `model` already wrote for these facts, if it is saved.
#[cfg(feature = "ai")]
pub fn saved(store: &Store, facts: &Facts, model: &std::path::Path) -> Result<Option<Written>> {
    let name = file_name(model);
    let Some(saved) = store.review(key(facts, &name, &version()))? else {
        return Ok(None);
    };
    let review: cs2_coach::Review = serde_json::from_str(&saved.review).context("reading the saved review")?;
    // Check against the facts it was written from: ranks shift as matches are added.
    let written_from: Value = serde_json::from_str(&saved.facts).context("reading the saved review's facts")?;
    let unsupported = cs2_coach::unsupported_numbers(&review, &written_from);
    Ok(Some(Written { review, model: name, created_at: saved.created_at, unsupported }))
}

/// Have `model` write a review of these facts, and save it. The model is
/// loaded for this one review and unloaded again, which frees its memory.
/// `on_text` is called with each piece of the answer as it is written.
#[cfg(feature = "ai")]
pub fn write(
    store: &Store,
    facts: &Facts,
    model: &std::path::Path,
    on_text: impl FnMut(&str),
) -> Result<Written> {
    use std::time::{SystemTime, UNIX_EPOCH};

    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default();
    // A new seed each time, so writing again gives a different review of the same facts.
    let options = cs2_coach::Options { seed: now.subsec_nanos(), ..Default::default() };
    let review = cs2_coach::Coach::load(model, options)?.review(&facts.json, on_text)?;
    let name = file_name(model);
    store.save_review(key(facts, &name, &version()), &serde_json::to_string(&review)?, &facts.json.to_string())?;
    let unsupported = cs2_coach::unsupported_numbers(&review, &facts.json);
    Ok(Written { review, model: name, created_at: now.as_secs() as i64, unsupported })
}
