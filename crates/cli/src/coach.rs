//! The coach report: what to work on, from your last matches together.
//!
//! A review looks at one match; this looks for what repeats. The model gets
//! the habits counted in [`crate::habits`] and picks up to three priorities,
//! each with rounds that show it and a measure to track it by
//! ([`crate::goals`]).

use anyhow::{Result, bail};
use cs2_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::goals::Measure;
use crate::habits::{self, Filter, Moment, Played};
use crate::history::date;
use crate::review::{Engine, skill_facts};
use crate::texts::{self, Answer, Request, Topic, Written};
use crate::{goals, skills};

/// Bump when the prompt, the facts or the report's shape change.
const VERSION: u32 = 2;
/// Fewer matches than this are no basis for a report.
pub const MIN_MATCHES: usize = 3;
/// Matches a report covers unless asked otherwise.
pub const DEFAULT_MATCHES: usize = 10;
const MAX_TOKENS: u32 = 4000;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Report {
    /// How the player is doing, in a few sentences.
    pub summary: String,
    /// On each goal they set: how it is going and what to change.
    pub follow_up: Vec<String>,
    /// What to work on, most important first.
    pub priorities: Vec<Priority>,
    pub strengths: Vec<String>,
    /// Short instructions for the next matches.
    pub plan: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Priority {
    pub title: String,
    /// What it is tracked by, as [`Measure::parse`] reads it.
    pub measure: String,
    pub evidence: String,
    pub advice: String,
    /// Rounds that show it.
    pub examples: Vec<Moment>,
}

impl Answer for Report {
    fn texts(&self) -> Vec<&str> {
        let priorities = self.priorities.iter().flat_map(|p| {
            [&p.title, &p.evidence, &p.advice].into_iter().chain(p.examples.iter().map(|m| &m.why))
        });
        let lists = self.follow_up.iter().chain(&self.strengths).chain(&self.plan);
        [&self.summary].into_iter().chain(priorities).chain(lists).map(String::as_str).collect()
    }

    fn moments(&mut self) -> Vec<&mut Moment> {
        self.priorities.iter_mut().flat_map(|p| &mut p.examples).collect()
    }
}

const INSTRUCTIONS: &str = "\
You are an experienced Counter-Strike 2 coach. A player wants to know what to work on. \
You are given facts computed from the demos of their last matches together, as JSON. You \
cannot watch the demos: everything you say must follow from these facts.

What the facts hold:
- `matches`: the matches, numbered; 1 is the newest. `record`: how they went, per side.
- `skills`: for each skill, the player's value over these matches (`now`), their value \
`before`, whether that is better or worse, and `rank`: the share of comparable players they \
beat in it (better than 5% is very weak, better than 95% very strong). A rank is not a value.
- `how_you_die`: known ways of dying, how many of the player's deaths showed each, and \
examples. One death can show several.
- `where_you_die`: the places the player died most on one side of a map, where the killers \
stood, what those deaths had in common, and a coach's notes on the place (`about`, `advice`, \
`angle`). Give that advice as your own.
- `costliest_deaths`: the deaths that lowered the team's chance of winning the round the most.
- `economy`: rounds won by the team's buy, and the player's buy mistakes.
- `duels`: opening duels (the round's first kill) and clutches.
- `goals` (when the player set any): what they work on, and whether it got better. That \
judgement is worked out for you: repeat it, don't make your own.
- `last_report` (when there was one): what you told them to work on before.

How to think:
- Look for what repeats across matches, not for single bad rounds or matches.
- Prefer what loses rounds: habits behind the costliest deaths, places they keep dying in, \
weak skills. A weak skill that explains a way of dying is one priority, not two.
- Leave out what is already good, and what rests on a few events.

Write the report as JSON:
- summary: three to five sentences. How the player is doing, and the one habit that costs \
them the most.
- follow_up: one sentence for each of the `goals`, on how it is going and whether to keep \
at it or change something. Empty when the facts have no `goals`: what the player's own \
notes say they work on isn't one.
- priorities: one to three things to work on, most important first. `title` names the habit \
in a few words. `measure` is the one measure from the facts that would show it getting \
better: the one of the skill or way of dying that `evidence` is about, copied exactly. \
`evidence` gives the facts behind it, with places and numbers, but names no match or round: \
those go in `examples`. \
`advice` says in two to four sentences what to do differently in a match and what to \
practise. `examples` lists up to four rounds from the facts that show it, with their match, \
round and time copied exactly, and in `why` what to look for when rewatching.
- strengths: one to three things to keep doing, each with the fact that shows it.
- plan: two or three short instructions for the next matches, the kind a player can keep \
in their head.

Rules: use only numbers, rounds, places and weapons that appear in the facts, copied \
exactly. Say nothing about the maps beyond the notes given. Never invent what you cannot \
know: what the player was thinking, what was said, what teammates should have done. Never \
mention the facts, notes, rules or JSON. Address the player as \"you\". Be direct and \
specific, not harsh. Plain English, no markdown.";

/// The JSON schema of a report whose priorities are measured by one of
/// `measures`, for a player with this many `goals`.
fn schema(measures: &[String], goals: usize) -> Value {
    let text = json!({ "type": "string" });
    let texts = |most: usize| json!({ "type": "array", "maxItems": most, "items": text });
    json!({
        "type": "object",
        "properties": {
            "summary": text,
            "follow_up": { "type": "array", "minItems": goals, "maxItems": goals, "items": text },
            "priorities": {
                "type": "array",
                "minItems": 1,
                "maxItems": 3,
                "items": {
                    "type": "object",
                    "properties": {
                        "title": text,
                        "measure": { "type": "string", "enum": measures },
                        "evidence": text,
                        "advice": text,
                        "examples": Moment::schema(4),
                    },
                    "required": ["title", "measure", "evidence", "advice", "examples"],
                    "additionalProperties": false,
                },
            },
            "strengths": texts(3),
            "plan": texts(3),
        },
        "required": ["summary", "follow_up", "priorities", "strengths", "plan"],
        "additionalProperties": false,
    })
}

/// The report over `steamid`'s last `last` matches, as this store has them.
fn topic(store: &Store, steamid: u64, last: usize) -> Result<Topic> {
    let subject = texts::scoped(store, steamid, &format!("last/{last}"))?;
    Ok(Topic { kind: "report", version: VERSION, steamid, subject, match_id: None, known_until: habits::newest(store, steamid)? })
}

/// What the report is written from.
pub fn facts(store: &Store, steamid: u64, last: usize) -> Result<Value> {
    facts_of(store, steamid, last, &load(store, steamid, last)?)
}

fn load(store: &Store, steamid: u64, last: usize) -> Result<Vec<Played>> {
    let played = habits::load(store, steamid, &Filter { map: None, last: Some(last) })?;
    if played.len() < MIN_MATCHES {
        bail!("a report needs at least {MIN_MATCHES} saved matches; you have {}", played.len());
    }
    Ok(played)
}

fn facts_of(store: &Store, steamid: u64, last: usize, played: &[Played]) -> Result<Value> {
    let ranked = skills::report(store, steamid, last)?;
    let mut json = json!({
        "matches": habits::matches(played),
        "record": habits::record(played),
        "compared_with": {
            "before": ranked.baseline.map(|b| b.describe()),
            "rank": format!("{} ({} matches)", skills::GROUP, ranked.group_matches),
        },
        "skills": skill_facts(&ranked.scores),
        "how_you_die": habits::how_you_die(played, None),
        "where_you_die": habits::where_you_die(played, None),
        "costliest_deaths": habits::costliest_deaths(played, None),
        "economy": habits::economy(played, None),
        "duels": habits::duels(played),
    });
    let goals = goals::facts(&goals::progress(store, steamid)?);
    if !goals.is_empty() {
        json["goals"] = goals.into();
    }
    Ok(json)
}

/// Every `measure` in the facts: what a priority can be tracked by.
fn measures(facts: &Value) -> Vec<String> {
    fn gather(v: &Value, out: &mut Vec<String>) {
        match v {
            Value::Object(entries) => {
                for (name, v) in entries {
                    match v.as_str() {
                        Some(key) if name == "measure" && !out.iter().any(|m| m == key) => out.push(key.into()),
                        _ => gather(v, out),
                    }
                }
            }
            Value::Array(items) => items.iter().for_each(|v| gather(v, out)),
            _ => {}
        }
    }
    let mut out = Vec::new();
    gather(facts, &mut out);
    out
}

/// The report `engine` already wrote, if it is saved.
pub fn saved(store: &Store, steamid: u64, last: usize, engine: &Engine) -> Result<Option<Written<Report>>> {
    texts::saved(store, &topic(store, steamid, last)?, engine)
}

/// Have `engine` write a report, and save it in place of the one before.
pub fn write(store: &Store, steamid: u64, last: usize, engine: &Engine, on_text: impl FnMut(&str)) -> Result<Written<Report>> {
    let topic = topic(store, steamid, last)?;
    let played = load(store, steamid, last)?;
    let mut facts = facts_of(store, steamid, last, &played)?;
    if let Some(before) = texts::saved::<Report>(store, &topic, engine)? {
        facts["last_report"] = json!({
            "written": date(before.created_at),
            "priorities": before.answer.priorities.iter().map(|p| &p.title).collect::<Vec<_>>(),
        });
    }
    let schema = schema(&measures(&facts), facts["goals"].as_array().map_or(0, Vec::len));
    let request = Request { instructions: INSTRUCTIONS, facts: &facts, schema, max_tokens: MAX_TOKENS, knowledge: true };
    let finish = |r: &mut Report| r.priorities.iter_mut().for_each(|p| Moment::settle(&mut p.examples, &played));
    texts::write(store, &topic, engine, &request, finish, on_text)
}

pub fn print(report: &Report) {
    println!("{}", report.summary);
    if !report.follow_up.is_empty() {
        println!("\nYour goals");
        for line in &report.follow_up {
            println!("  • {line}");
        }
    }
    println!("\nWork on");
    for (i, p) in report.priorities.iter().enumerate() {
        println!("  {}. {}", i + 1, p.title);
        println!("     {}", p.evidence);
        println!("     → {}", p.advice);
        for m in &p.examples {
            println!("     ▸ {m}");
        }
        if let Some(measure) = Measure::parse(&p.measure) {
            println!("     tracked by: {}", measure.label());
        }
    }
    for (title, mark, lines) in [("Keep doing", "+", &report.strengths), ("Next matches", "-", &report.plan)] {
        if !lines.is_empty() {
            println!("\n{title}");
            lines.iter().for_each(|line| println!("  {mark} {line}"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_priority_can_only_be_tracked_by_what_the_facts_measure() {
        let facts = json!({
            "skills": [{ "skill": "ADR", "measure": "metric:adr" }, { "skill": "Win rate" }],
            "how_you_die": { "ways": [{ "measure": "lesson:no_trade" }, { "measure": "metric:adr" }] },
        });
        let measures = measures(&facts);
        assert_eq!(measures, ["metric:adr", "lesson:no_trade"]);
        let schema = schema(&measures, 0);
        assert_eq!(schema["properties"]["follow_up"]["maxItems"], 0, "nothing to follow up");
        assert_eq!(schema["properties"]["priorities"]["items"]["properties"]["measure"]["enum"], json!(measures));
        assert!(measures.iter().all(|m| Measure::parse(m).is_some()));
    }

    #[test]
    fn too_few_matches_make_no_report() -> Result<()> {
        assert!(facts(&Store::open_in_memory()?, 1, 10).is_err());
        Ok(())
    }
}
