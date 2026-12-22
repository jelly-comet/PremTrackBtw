//! Questions to the coach: "why do I lose my T sides on Mirage?"
//!
//! The model can't search the matches itself. It first picks from a fixed
//! list of lookups; the app runs those, all of them counts it also makes
//! elsewhere; then the model answers from what they gave.

use anyhow::{Result, bail};
use cs2_analysis::replay::Side;
use cs2_coach::{Depth, unsupported};
use cs2_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::habits::{self, Filter, Moment};
use crate::review::{self, Engine, Which, map_name, skill_facts};
use crate::texts::{Request, Session};
use crate::{explain, goals, knowledge, skills};

const PICK_TOKENS: u32 = 400;
const ANSWER_TOKENS: u32 = 1200;
/// Lookups for one question.
const LOOKUPS: usize = 3;
/// Matches looked at when the model doesn't say, and at most.
const DEFAULT_LAST: usize = 10;
const MOST_LAST: usize = 50;
/// Earlier questions a new one can refer to.
const REMEMBERED: usize = 3;

/// A question already answered.
#[derive(Debug, Clone, Serialize)]
pub struct Exchange {
    pub question: String,
    pub answer: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct Reply {
    pub answer: String,
    /// Rounds to look at.
    pub rewatch: Vec<Moment>,
    /// What was looked up for it, in words.
    pub looked_at: Vec<String>,
    /// Numbers in it that aren't in what was looked up.
    pub unsupported: Vec<String>,
}

/// What the coach is doing, for the progress line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stage {
    Choosing,
    LookingUp,
    Answering,
}

impl Stage {
    pub fn text(self) -> &'static str {
        match self {
            Stage::Choosing => "Choosing what to look up…",
            Stage::LookingUp => "Looking it up…",
            Stage::Answering => "Answering…",
        }
    }
}

/// What can be looked up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum What {
    Matches,
    Skills,
    HowYouDie,
    WhereYouDie,
    WhereYouKill,
    CostliestDeaths,
    Economy,
    Duels,
    Weapons,
    Maps,
    MapGuide,
    Goals,
    OneMatch,
    OneRound,
}

impl What {
    const ALL: [What; 14] = [
        What::Matches,
        What::Skills,
        What::HowYouDie,
        What::WhereYouDie,
        What::WhereYouKill,
        What::CostliestDeaths,
        What::Economy,
        What::Duels,
        What::Weapons,
        What::Maps,
        What::MapGuide,
        What::Goals,
        What::OneMatch,
        What::OneRound,
    ];

    /// For the model: what it gives.
    fn gives(self) -> &'static str {
        match self {
            What::Matches => "the list of matches with results, score, kills, ADR and rating, and rounds won per side",
            What::Skills => "every skill (aim, movement, utility, trading, …) with its value, the value before and a rank",
            What::HowYouDie => "the ways the player dies, with counts and example rounds",
            What::WhereYouDie => "the places the player dies most, with who from where, and advice on the place",
            What::WhereYouKill => "the places the player gets most kills",
            What::CostliestDeaths => "the deaths that lowered the chance of winning the round most",
            What::Economy => "rounds won by the team's buy, and the player's buy mistakes",
            What::Duels => "opening duels and clutches",
            What::Weapons => "kills with each weapon (AWP, rifles, pistols, …), now and before, and the weapons that kill the player",
            What::Maps => "the record on every map, over many matches; ignores `map` and `last`",
            What::MapGuide => "what a map guide says about a map's places and how to play them; needs `map`",
            What::Goals => "the goals the player set, and whether they are getting better",
            What::OneMatch => "everything about one match; needs `match`",
            What::OneRound => "what happened in one round, event by event; needs `match` and `round`",
        }
    }

    /// For the player: "where you die".
    fn label(self) -> &'static str {
        match self {
            What::Matches => "your results",
            What::Skills => "your skills",
            What::HowYouDie => "how you die",
            What::WhereYouDie => "where you die",
            What::WhereYouKill => "where you get kills",
            What::CostliestDeaths => "your costliest deaths",
            What::Economy => "your buys",
            What::Duels => "your opening duels and clutches",
            What::Weapons => "weapons",
            What::Maps => "your maps",
            What::MapGuide => "the map guide",
            What::Goals => "your goals",
            What::OneMatch => "one match",
            What::OneRound => "one round",
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
struct Lookup {
    what: What,
    /// As demos name it, or "any".
    map: String,
    /// "T", "CT" or "both".
    side: String,
    last: i64,
    #[serde(rename = "match")]
    number: i64,
    round: i64,
}

impl Lookup {
    fn map(&self) -> Option<&str> {
        (self.map != "any").then_some(self.map.as_str())
    }

    fn side(&self) -> Option<Side> {
        Side::from_short(&self.side)
    }

    /// How many matches, 0 meaning the model didn't care.
    fn last(&self) -> usize {
        match usize::try_from(self.last) {
            Ok(n) if n > 0 => n.min(MOST_LAST),
            _ => DEFAULT_LAST,
        }
    }

    fn number(&self) -> usize {
        usize::try_from(self.number).unwrap_or(1).max(1)
    }

    /// "where you die · Mirage · T side · last 10 matches".
    fn describe(&self) -> String {
        let mut parts = vec![self.what.label().to_string()];
        match self.what {
            What::Goals => {}
            What::OneMatch => parts.push(format!("match {}", self.number())),
            What::OneRound => parts.push(format!("match {}, round {}", self.number(), self.round)),
            What::MapGuide => parts.extend(self.map().map(map_name)),
            What::Maps => parts.push(format!("last {MOST_LAST} matches")),
            // Both are over whole matches on every map.
            What::Skills => parts.push(format!("last {} matches", self.last())),
            _ => {
                parts.extend(self.map().map(map_name));
                if !matches!(self.what, What::Matches | What::Duels) {
                    parts.extend(self.side().map(|s| format!("{} side", s.short())));
                }
                parts.push(format!("last {} matches", self.last()));
            }
        }
        parts.join(" · ")
    }

    /// `depth`: how much of one match the model that answers can take.
    fn run(&self, store: &Store, steamid: u64, depth: Depth) -> Result<Value> {
        let load = || habits::load(store, steamid, &Filter { map: self.map(), last: Some(self.last()) });
        Ok(match self.what {
            What::Matches => {
                let played = load()?;
                json!({ "record": habits::record(&played), "matches": habits::matches(&played) })
            }
            What::Skills => {
                let report = skills::report(store, steamid, self.last())?;
                json!({
                    "before_is": report.baseline.map(|b| b.describe()),
                    "rank_is_among": skills::GROUP,
                    "skills": skill_facts(&report.scores),
                })
            }
            What::HowYouDie => habits::how_you_die(&load()?, self.side()),
            What::WhereYouDie => habits::where_you_die(&load()?, self.side()),
            What::WhereYouKill => habits::where_you_kill(&load()?, self.side()),
            What::CostliestDeaths => habits::costliest_deaths(&load()?, self.side()),
            What::Economy => habits::economy(&load()?, self.side()).unwrap_or_else(|| "no buys are recorded".into()),
            What::Duels => habits::duels(&load()?),
            What::Weapons => {
                let last = self.last();
                let mut recent = habits::load(store, steamid, &Filter { map: self.map(), last: Some(2 * last) })?;
                let earlier = recent.split_off(last.min(recent.len()));
                json!({
                    "matches": recent.len(),
                    "now": habits::weapons(&recent, self.side()),
                    "matches_before": earlier.len(),
                    "before": (!earlier.is_empty()).then(|| habits::weapons(&earlier, self.side())),
                })
            }
            // A few matches spread over the maps would say nothing about any of them.
            What::Maps => habits::maps(&habits::load(store, steamid, &Filter { map: None, last: Some(MOST_LAST) })?),
            What::MapGuide => match self.map().and_then(knowledge::guide) {
                Some(guide) => {
                    let places: Vec<Value> = guide
                        .places
                        .iter()
                        .map(|(name, p)| json!({ "place": name, "what": p.what, "as_t": p.t, "as_ct": p.ct }))
                        .collect();
                    let angles: Vec<Value> = guide
                        .angles
                        .iter()
                        .map(|a| {
                            let mut entry = json!({ "shot_from": a.from, "shot_in": a.to, "what_it_means": a.note });
                            // Most lines are held by one side: no nulls for the model to read.
                            for (key, how) in [("holding_it_as_t", &a.t), ("holding_it_as_ct", &a.ct)] {
                                if let Some(how) = how {
                                    entry[key] = how.as_str().into();
                                }
                            }
                            entry
                        })
                        .collect();
                    json!({ "about": guide.summary, "places": places, "angles": angles })
                }
                None => "there is no guide for this map".into(),
            },
            What::Goals => goals::facts(&goals::progress(store, steamid)?).into(),
            What::OneMatch => review::facts(store, steamid, Which::Nth(self.number()), DEFAULT_LAST, depth)?.json,
            What::OneRound => {
                let (matches, i) = Which::Nth(self.number()).find(store, steamid)?;
                explain::facts(store, steamid, matches[i].match_id, i32::try_from(self.round)?)?
            }
        })
    }
}

#[derive(Deserialize)]
struct Picks {
    lookups: Vec<Lookup>,
}

/// The map a question names, if it names one of `maps` and no other. "Train"
/// is also something to do, so it counts only as "on train".
fn named_map<'a>(question: &str, maps: &'a [String]) -> Option<&'a str> {
    let text = question.to_lowercase();
    let words: Vec<&str> = text.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| !w.is_empty()).collect();
    let named = |map: &str| {
        let name = map_name(map).to_lowercase();
        words.iter().enumerate().any(|(i, w)| {
            *w == map || (*w == name && (name != "train" || (i > 0 && words[i - 1] == "on")))
        })
    };
    let mut found = maps.iter().filter(|m| *m != "any" && named(m));
    match (found.next(), found.next()) {
        (Some(map), None) => Some(map),
        _ => None,
    }
}

fn pick_instructions() -> String {
    let list: String = What::ALL
        .iter()
        .map(|w| format!("- {}: {}\n", serde_json::to_value(w).expect("a name").as_str().expect("a string"), w.gives()))
        .collect();
    format!(
        "\
You help a Counter-Strike 2 coach answer a player's question. You don't answer it: you \
choose what to look up in the player's saved matches. You are given the question as JSON, \
with the player's newest matches and what was said before.

What can be looked up:
{list}
Choose one to {LOOKUPS} lookups that together answer the question, the most useful first. \
For each give:
- map: the map the question is about, or \"any\".
- side: \"T\", \"CT\" or \"both\".
- last: how many of the newest matches to look at (on that map, if one is given); 0 for the \
usual {DEFAULT_LAST}. More when the question is about a long time or about one map.
- match: the match's number in `newest_matches` for a question about one match, where 1 is \
the newest; else 0.
- round: the round for a question about one round; else 0.
Choose no lookups for a question that has nothing to do with the player's matches."
    )
}

const ANSWER_INSTRUCTIONS: &str = "\
You are an experienced Counter-Strike 2 coach answering a player's question. You are given \
the question as JSON, what was said `before`, and `looked_up`: what was found in the \
player's saved matches for it. Matches are numbered; 1 is the newest. You cannot watch the \
matches: what you say about the player must follow from what was looked up.

Write the answer as JSON:
- answer: answer the question first, in one sentence, then say what shows it and what to do \
about it. Two to eight sentences in all; separate paragraphs with a blank line.
- rewatch: up to three rounds from what was looked up that show it, with match, round and \
time copied exactly, and in `why` what to look for. Empty if none fits.

Rules: use only numbers, rounds, places and weapons that were looked up, copied exactly. \
If what was looked up doesn't answer the question, say what is missing instead of \
guessing. A few rounds or matches prove little: say so when there are only a few. In \
`answer`, name a match by its map, not by its number. A \
question about the game in general you may answer from what you know, without numbers. If \
the question has nothing to do with Counter-Strike, say that you only help with that. \
Never invent what the player was thinking or what was said. Never mention the data, JSON, \
lookups or these rules. Address the player as \"you\". Plain English, no markdown.";

fn pick_schema(maps: &[String]) -> Value {
    json!({
        "type": "object",
        "properties": {
            "lookups": {
                "type": "array",
                "maxItems": LOOKUPS,
                "items": {
                    "type": "object",
                    "properties": {
                        "what": { "type": "string", "enum": What::ALL },
                        "map": { "type": "string", "enum": maps },
                        "side": { "type": "string", "enum": ["both", "T", "CT"] },
                        "last": { "type": "integer" },
                        "match": { "type": "integer" },
                        "round": { "type": "integer" },
                    },
                    "required": ["what", "map", "side", "last", "match", "round"],
                    "additionalProperties": false,
                },
            },
        },
        "required": ["lookups"],
        "additionalProperties": false,
    })
}

/// What the model is told in place of a lookup it has no room for.
const LEFT_OUT: &str = "left out: too much to read together with the rest";

fn answer_request(facts: &Value) -> Request<'_> {
    Request { instructions: ANSWER_INSTRUCTIONS, facts, schema: answer_schema(), max_tokens: ANSWER_TOKENS, knowledge: true }
}

fn answer_schema() -> Value {
    json!({
        "type": "object",
        "properties": { "answer": { "type": "string" }, "rewatch": Moment::schema(3) },
        "required": ["answer", "rewatch"],
        "additionalProperties": false,
    })
}

/// Have `engine` answer `question`; `before` are the questions already
/// asked, oldest first. Nothing is saved.
pub fn ask(
    store: &Store,
    steamid: u64,
    engine: &Engine,
    question: &str,
    before: &[Exchange],
    mut on_stage: impl FnMut(Stage),
) -> Result<Reply> {
    #[derive(Deserialize)]
    struct Answer {
        answer: String,
        rewatch: Vec<Moment>,
    }

    let question = question.trim();
    if question.is_empty() {
        bail!("ask something");
    }
    let newest = habits::load(store, steamid, &Filter { map: None, last: Some(DEFAULT_LAST) })?;
    if newest.is_empty() {
        bail!("there are no saved matches to answer from");
    }
    let before = &before[before.len().saturating_sub(REMEMBERED)..];
    let mut maps = habits::known_maps(store, steamid)?;
    maps.insert(0, "any".into());

    on_stage(Stage::Choosing);
    let session = Session::load(engine)?;
    let instructions = pick_instructions();
    let mut picks: Picks = session.ask(
        &Request {
            instructions: &instructions,
            facts: &json!({ "question": question, "before": before, "newest_matches": habits::matches(&newest) }),
            schema: pick_schema(&maps),
            max_tokens: PICK_TOKENS,
            knowledge: false,
        },
        |_| {},
    )?;

    // Small models often leave the map out. One that gave it for some
    // lookup left it out of the others on purpose: to compare with the rest.
    if let Some(map) = named_map(question, &maps)
        && picks.lookups.iter().all(|l| l.map().is_none())
    {
        picks.lookups.iter_mut().for_each(|l| l.map = map.into());
    }

    on_stage(Stage::LookingUp);
    let (mut found, mut looked_at) = look_up(store, steamid, &picks.lookups, engine.depth);

    on_stage(Stage::Answering);
    let facts = |found: &[Value]| json!({ "question": question, "before": before, "looked_up": found });
    leave_out(&mut found, &mut looked_at, |found| session.fits(&answer_request(&facts(found))))?;
    let facts = facts(&found);
    let Answer { answer, mut rewatch } = session.ask(&answer_request(&facts), |_| {})?;
    // A moment can be in any match, not only the newest.
    if !rewatch.is_empty() {
        let all = store.player_matches(steamid, None)?;
        let named = habits::read(store, &all, |i, _| rewatch.iter().any(|m| m.number == i + 1))?;
        Moment::settle(&mut rewatch, &named);
    }
    let texts = [answer.as_str()].into_iter().chain(rewatch.iter().map(|m| m.why.as_str()));
    let unsupported = unsupported(texts, &facts);
    Ok(Reply { answer, rewatch, looked_at, unsupported })
}

/// Several whole matches are more than the model reads at once. Leave out
/// the last, least useful lookups, telling the model so in their place,
/// until `fits` says it can read the rest; the first always stays.
fn leave_out(found: &mut [Value], looked_at: &mut Vec<String>, mut fits: impl FnMut(&[Value]) -> Result<bool>) -> Result<()> {
    while looked_at.len() > 1 && !fits(found)? {
        let what = looked_at.pop();
        found[looked_at.len()] = json!({ "what": what, "failed": LEFT_OUT });
    }
    Ok(())
}

/// Run the lookups: what they found for the model, and what they were for
/// the player. One that fails tells the model why instead.
fn look_up(store: &Store, steamid: u64, lookups: &[Lookup], depth: Depth) -> (Vec<Value>, Vec<String>) {
    let mut looked_at: Vec<String> = Vec::new();
    let mut found = Vec::new();
    for lookup in lookups.iter().take(LOOKUPS) {
        let what = lookup.describe();
        if looked_at.contains(&what) {
            continue;
        }
        found.push(match lookup.run(store, steamid, depth) {
            Ok(result) => json!({ "what": what, "found": result }),
            Err(e) => json!({ "what": what, "failed": format!("{e:#}") }),
        });
        looked_at.push(what);
    }
    (found, looked_at)
}

pub fn print(reply: &Reply) {
    println!("{}", reply.answer);
    if !reply.rewatch.is_empty() {
        println!();
    }
    for m in &reply.rewatch {
        println!("  ▸ {m}");
    }
    if !reply.unsupported.is_empty() {
        println!("\nnote: it has numbers that weren't looked up, so check them: {}", reply.unsupported.join(", "));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup(json: Value) -> Lookup {
        let mut all = json!({ "map": "any", "side": "both", "last": 0, "match": 0, "round": 0 });
        all.as_object_mut().unwrap().extend(json.as_object().unwrap().clone());
        serde_json::from_value(all).expect("a lookup")
    }

    #[test]
    fn every_lookup_is_offered_and_reads_back() {
        let instructions = pick_instructions();
        for what in What::ALL {
            let name = serde_json::to_value(what).unwrap();
            assert!(instructions.contains(&format!("- {}: ", name.as_str().unwrap())));
            assert_eq!(serde_json::from_value::<What>(name).unwrap(), what);
        }
    }

    #[test]
    fn lookups_are_described_for_the_player() {
        let l = lookup(json!({ "what": "where_you_die", "map": "de_mirage", "side": "T", "last": 20 }));
        assert_eq!(l.describe(), "where you die · Mirage · T side · last 20 matches");
        assert_eq!(lookup(json!({ "what": "one_round", "match": 2, "round": 7 })).describe(), "one round · match 2, round 7");
        assert_eq!(lookup(json!({ "what": "skills" })).describe(), "your skills · last 10 matches");
    }

    #[test]
    fn a_map_named_in_the_question_is_found() {
        let maps = ["any", "de_ancient", "de_mirage", "de_train"].map(String::from);
        assert_eq!(named_map("Why do I lose on Mirage?", &maps), Some("de_mirage"));
        assert_eq!(named_map("how is de_ancient going", &maps), Some("de_ancient"));
        assert_eq!(named_map("How should I train my aim in any map?", &maps), None);
        assert_eq!(named_map("how do I hold B on Train", &maps), Some("de_train"));
        assert_eq!(named_map("Mirage or Ancient?", &maps), None);
    }

    #[test]
    fn lookups_that_do_not_fit_are_left_out_from_the_last() -> Result<()> {
        let mut found = vec![json!({ "what": "a", "found": "x".repeat(50) }), json!({ "what": "b", "found": "x".repeat(50) })];
        let mut looked_at = vec!["a".to_string(), "b".to_string()];
        let size = |found: &[Value]| json!(found).to_string().len();
        leave_out(&mut found, &mut looked_at, |found| Ok(size(found) < 200))?;
        assert_eq!((looked_at.len(), found.len()), (2, 2), "both fit");
        leave_out(&mut found, &mut looked_at, |found| Ok(size(found) < 100))?;
        assert_eq!(looked_at, ["a"]);
        assert_eq!(found[1], json!({ "what": "b", "failed": LEFT_OUT }));
        // The first stays, whatever its size: the model's own error says why it can't be read.
        leave_out(&mut found, &mut looked_at, |_| Ok(false))?;
        assert_eq!(looked_at, ["a"]);
        Ok(())
    }

    #[test]
    fn odd_numbers_from_the_model_are_brought_in_range() {
        let l = lookup(json!({ "what": "matches", "last": -5, "match": -1 }));
        assert_eq!((l.last(), l.number()), (DEFAULT_LAST, 1));
        assert_eq!(lookup(json!({ "what": "matches", "last": 100000 })).last(), MOST_LAST);
    }

    #[test]
    fn a_lookup_that_fails_says_why_and_the_rest_still_run() -> Result<()> {
        let store = Store::open_in_memory()?;
        let picks = [
            lookup(json!({ "what": "one_round", "match": 3, "round": 1 })),
            lookup(json!({ "what": "map_guide", "map": "de_mirage" })),
            lookup(json!({ "what": "map_guide", "map": "de_mirage" })),
        ];
        let (found, looked_at) = look_up(&store, 1, &picks, Depth::Full);
        assert_eq!(looked_at, ["one round · match 3, round 1", "the map guide · Mirage"]);
        assert!(found[0]["failed"].as_str().is_some_and(|why| why.starts_with("no saved matches")));
        assert!(found[1]["found"]["places"].as_array().is_some_and(|p| !p.is_empty()));
        Ok(())
    }
}
