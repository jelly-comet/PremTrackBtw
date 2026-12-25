//! The review itself: its shape, the prompts that ask for it, and a check
//! that the model only quoted numbers it was given.

use anyhow::Result;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Bump when a prompt or the answer's shape changes, so cached reviews are redone.
pub const PROMPT_VERSION: u32 = 6;

/// How much a review covers, which follows from the model writing it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Depth {
    /// From the match's numbers alone: what a small local model can handle.
    Brief,
    /// Also from every round and death: patterns across the match, rounds
    /// worth rewatching and a plan. Needs a capable model: Gemma 4 E2B or bigger.
    Full,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Review {
    /// How the match went, in a few sentences.
    pub summary: String,
    /// What to work on, most important first.
    pub focus: Vec<Focus>,
    pub strengths: Vec<String>,
    /// Rounds worth watching again in the demo ([`Depth::Full`] only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rewatch: Vec<Rewatch>,
    /// Two or three things to do next match ([`Depth::Full`] only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plan: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Focus {
    /// aim, movement, utility, positioning or impact.
    pub area: String,
    pub title: String,
    /// The facts behind it, with their numbers.
    pub evidence: String,
    /// What to practise or do differently.
    pub advice: String,
    /// The rounds it showed in ([`Depth::Full`] only).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rounds: Vec<i32>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rewatch {
    pub round: i32,
    /// Time into the round, as `m:ss`.
    pub time: String,
    /// What to look for.
    pub why: String,
}

const AREAS: [&str; 5] = ["aim", "movement", "utility", "positioning", "impact"];

/// The JSON schema a review must follow.
///
/// The brief one carries its length limits, because a grammar enforces it
/// token by token. The full one leaves them to the instructions: hosted
/// models accept only a plain subset of JSON schema.
pub fn schema(depth: Depth) -> Value {
    match depth {
        Depth::Brief => {
            let text = |max: u32| json!({ "type": "string", "minLength": 10, "maxLength": max });
            json!({
                "type": "object",
                "properties": {
                    "summary": text(400),
                    "focus": {
                        "type": "array",
                        "minItems": 1,
                        "maxItems": 3,
                        "items": {
                            "type": "object",
                            "properties": {
                                "area": { "enum": AREAS },
                                "title": { "type": "string", "minLength": 3, "maxLength": 60 },
                                "evidence": text(500),
                                "advice": text(300),
                            },
                            "required": ["area", "title", "evidence", "advice"],
                            "additionalProperties": false,
                        },
                    },
                    "strengths": { "type": "array", "minItems": 0, "maxItems": 2, "items": text(200) },
                },
                "required": ["summary", "focus", "strengths"],
                "additionalProperties": false,
            })
        }
        Depth::Full => {
            let text = json!({ "type": "string" });
            json!({
                "type": "object",
                "properties": {
                    "summary": text,
                    "focus": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": {
                                "area": { "type": "string", "enum": AREAS },
                                "title": text,
                                "rounds": { "type": "array", "items": { "type": "integer" } },
                                "evidence": text,
                                "advice": text,
                            },
                            "required": ["area", "title", "rounds", "evidence", "advice"],
                            "additionalProperties": false,
                        },
                    },
                    "strengths": { "type": "array", "items": text },
                    "rewatch": {
                        "type": "array",
                        "items": {
                            "type": "object",
                            "properties": { "round": { "type": "integer" }, "time": text, "why": text },
                            "required": ["round", "time", "why"],
                            "additionalProperties": false,
                        },
                    },
                    "plan": { "type": "array", "items": text },
                },
                "required": ["summary", "focus", "strengths", "rewatch", "plan"],
                "additionalProperties": false,
            })
        }
    }
}

const BRIEF: &str = "\
You are a Counter-Strike 2 coach reviewing one match for the player. Below are facts \
computed from the match demo. Each skill has the player's value in this match, their \
average over their earlier matches, and `rank`: the share of comparable players they \
beat in that skill (better than 5% is very weak, better than 95% is very strong). A rank \
is not a value: \"better than 98% of players\" does not mean 98% of anything else.

Write the review as JSON:
- summary: two or three sentences on how the match went for the player.
- focus: the one to three things that would help most, most important first. Prefer \
skills with a low rank that were also worse than the player's own average. \
`evidence` quotes the one or two facts behind it; `advice` is one concrete thing to practise or do \
differently next match.
- strengths: up to two things that went well.

When the facts have them: `how_you_died` counts the ways of dying that fixed rules \
found in several of the player's deaths. `where_you_died` lists the places the player \
died most, with their side, the rounds, where the killers stood, what those deaths had \
in common, and a coach's notes on the place (`about`, `advice`, `angle`). A positioning \
focus should come from these, with its advice taken from the place's notes. \
`spray_guides` says how the guns the player sprayed with most kick and how to control \
them: a spray control focus should take its advice from these. Give that \
advice as your own, without mentioning notes or rules.

Rules: use only numbers that appear in the facts, copied exactly. Never invent rounds, \
places, weapons or events that are not in the facts, and say nothing about the map \
beyond the notes given. A single match is a small sample, so do not build a focus on \
a skill that only happened once or twice. Address \
the player as \"you\". Plain English, no markdown.";

const FULL: &str = "\
You are an experienced Counter-Strike 2 coach reviewing one match for a player who \
wants to improve. You are given facts computed from the match demo, as JSON. You \
cannot watch the demo: everything you say must follow from these facts.

What the facts hold:
- `match`: the result and the player's totals.
- `skills`: for each skill, the player's value in this match, their average over their \
earlier matches, whether that is better or worse, and `rank`: the share of comparable \
players they beat in that skill (better than 5% is very weak, better than 95% is very \
strong). A rank is not a value.
- `problems_found` and `strengths_found`: notes from fixed rules. Treat them as hints; \
where they disagree with a skill's rank, trust the rank.
- `rounds`: every round the player played, with their side, the result, both teams' \
equipment value and what that buy is called (`team_buy`, `enemy_buy`: pistol round, \
eco, semi-eco, force buy or full buy), the player's kills and damage, whether they died, \
and `your_swing`: by how many percentage points their kills, deaths and plants moved the \
team's chance of winning the round. `buy_mistakes` names what was wrong with their buy.
- `deaths`: every death of the player, with the round and time, where they stood, how \
many were alive on each side just before (their team first, themselves included), \
who killed them from where and how, and notes: whether a teammate traded the death \
and after how long, how far the nearest teammate was, who had whom in view first, \
the health they went into the fight with, whether they were flashed, reloading or \
running, and the grenades they died holding. `win_chance` is the team's chance of winning \
the round just before and just after the death, and how much that mattered. Other players are called Enemy 1, \
Teammate 2 and so on. `lessons` says what fixed rules make of the death (seen first, \
no teammate close enough to trade, two players down, utility unused…), and `angle`, \
when there is one, is a coach's note on the line of fire it came from.
- `best_moments`: the player's kills and plants that raised the team's chance of winning \
a round the most.
- `clutches`: each round the player was left alone against one or more, and how it ended.
- `goals` (when the player set any): what they are working on, how it is measured, and \
whether this match was better or worse than when they set the goal. That judgement is \
worked out for you: repeat it, don't make your own.
- `map_guide` (on maps that have one): what each place in these deaths is, and how to \
play it on the side the player died there on (`as_T`, `as_CT`). It is written for the \
map, not this match. Use it to explain the deaths and for advice on where to stand, \
and where it differs from what you remember of the map, follow the guide. Give its \
advice, the lessons and the angle notes as your own: never mention a guide, notes, \
lessons or rules to the player.
- `spray_guides` (when the player sprayed enough): for the guns they sprayed with most \
in this match, how many sprays, how the gun's spray moves and how to control it. Use \
it for advice on spray control and recoil, as your own.

How to review:
- Look for patterns across the deaths before looking at totals: the same place or the \
same enemy several times, dying far from teammates and untraded, being seen first, \
taking fights on low health, dying early in rounds or first on a side, dying with \
grenades unused, dying while running or reloading, losing rounds with a player \
advantage. A pattern needs at least two rounds; one death is an incident.
- Tie the skills to the deaths where they explain each other (for example slow time to \
damage and being seen first).
- Weigh context by `win_chance`: put the deaths that mattered a lot first. Never say that a \
death that hardly mattered cost the round, and don't build a focus on such deaths. Look at the buys: rounds lost on a full buy \
against an eco, buy mistakes, and how the player played on ecos and force buys.
- When there are `goals`, say in the summary or a focus how this match went for them.
- Say what the player should do differently, concretely: where to stand or not stand, \
when to use which grenade, when to wait for a teammate, what to drill and for how long. \
No generic advice that would fit any match.

Write the review as JSON:
- summary: three to five sentences. How the match went, and the one thing that most \
decided the player's result.
- focus: two to four things to work on, most important first. `title` names the \
pattern in a few words. `rounds` lists the rounds it showed in (empty if it comes \
from the skills alone). `evidence` gives the facts behind it, with rounds, places and \
numbers. `advice` is what to do about it, in two to four sentences.
- strengths: one to three things that went well, each with the fact that shows it.
- rewatch: up to four rounds worth watching again in the demo, the ones that cost or won \
the most first, each with the time into \
the round (`m:ss`, a few seconds before the moment) and what to look for.
- plan: two or three short instructions for the next match, the kind a player can \
keep in their head.

Rules: use only numbers, rounds, places and weapons that appear in the facts, copied \
exactly; you may count deaths yourself. Never invent what you cannot know: what the \
player was thinking, what was said, what teammates should have done. Address the \
player as \"you\". Be direct and specific, not harsh. Plain English, no markdown.";

/// What the model is told to do, before the facts.
pub fn instructions(depth: Depth) -> &'static str {
    match depth {
        Depth::Brief => BRIEF,
        Depth::Full => FULL,
    }
}

/// The longest review, in tokens: a full one has patterns, rounds to rewatch and a plan.
pub fn max_tokens(depth: Depth) -> u32 {
    match depth {
        Depth::Brief => 900,
        Depth::Full => 4000,
    }
}

/// What goes before the reference knowledge, which comes ahead of the facts.
const KNOWLEDGE_INTRO: &str = "Reference knowledge about the game. Use it to explain what you see and to \
choose advice; it does not change the facts.";
/// Ends knowledge that was cut short to fit the model's context.
#[cfg(any(feature = "local", test))]
const KNOWLEDGE_CUT: &str = "\n\n(The rest of the reference knowledge was cut off for length.)";

/// Instructions, reference knowledge (if any) and facts as one prompt.
pub fn prompt(instructions: &str, facts: &Value, knowledge: Option<&str>) -> Result<String> {
    let knowledge = knowledge
        .filter(|k| !k.trim().is_empty())
        .map(|k| format!("{KNOWLEDGE_INTRO}\n\n{}\n\n", k.trim()))
        .unwrap_or_default();
    Ok(format!("{instructions}\n\n{knowledge}Facts:\n{}", serde_json::to_string_pretty(facts)?))
}

/// The first `bytes` of `text`, at a character boundary, marked as cut.
#[cfg(any(feature = "local", test))]
fn cut(text: &str, bytes: usize) -> String {
    format!("{}{KNOWLEDGE_CUT}", &text[..text.floor_char_boundary(bytes)])
}

/// Room left in the context for the chat template's own tokens and the
/// knowledge's heading.
#[cfg(feature = "local")]
const SLACK: usize = 300;

#[cfg(feature = "local")]
impl crate::Coach {
    /// Whether `instructions` and `facts` fit the context together with a
    /// `max_tokens` answer, before any knowledge is added.
    pub fn fits(&self, instructions: &str, facts: &Value, max_tokens: u32) -> Result<bool> {
        let tokens = self.count_tokens(&prompt(instructions, facts, None)?);
        Ok(tokens + max_tokens as usize + SLACK <= self.context() as usize)
    }

    /// An answer in the shape `T`, which `schema` describes, to
    /// `instructions` about `facts`, in at most `max_tokens`. `knowledge` is
    /// cut short if the whole of it doesn't fit the context next to the
    /// facts. `on_text` gets the raw JSON answer as it is written.
    pub fn answer<T: serde::de::DeserializeOwned>(
        &self,
        instructions: &str,
        facts: &Value,
        knowledge: Option<&str>,
        schema: &Value,
        max_tokens: u32,
        on_text: impl FnMut(&str),
    ) -> Result<T> {
        use anyhow::Context;
        let knowledge = match knowledge {
            Some(k) => self.fit_knowledge(&prompt(instructions, facts, None)?, k, max_tokens)?,
            None => None,
        };
        let prompt = prompt(instructions, facts, knowledge.as_deref())?;
        let answer = self.generate_json(&prompt, schema, max_tokens, on_text)?;
        serde_json::from_str(&answer).context("the model's answer didn't have the shape it was asked for")
    }

    /// As much of `knowledge` as fits the context next to the prompt
    /// `without` it and a `max_tokens` answer: all of it, the start of it,
    /// or none.
    fn fit_knowledge(&self, without: &str, knowledge: &str, max_tokens: u32) -> Result<Option<String>> {
        let without = self.count_tokens(without);
        let room = (self.context() as usize).saturating_sub(without + max_tokens as usize + SLACK);
        // Tokens take about 4 bytes of text, so this many bytes a token is
        // more than can fit: cut there before counting, rather than count a
        // megabyte of notes.
        const MAX_TOKEN_BYTES: usize = 16;
        let knowledge = knowledge.trim();
        let mut text = match knowledge.len() > room * MAX_TOKEN_BYTES {
            true => cut(knowledge, room * MAX_TOKEN_BYTES),
            false => knowledge.to_string(),
        };
        // Cut by the share of tokens that fit, a few times: tokens per byte
        // differ through the text.
        for _ in 0..4 {
            let tokens = self.count_tokens(&text);
            if tokens <= room {
                return Ok((!text.is_empty()).then_some(text));
            }
            let bytes = (text.len() as f64 * room as f64 / tokens as f64 * 0.95) as usize;
            if bytes < 200 {
                return Ok(None);
            }
            text = cut(knowledge, bytes);
        }
        Ok(None)
    }
}

/// Numbers in `texts` that are nowhere in the facts they were written from:
/// a sign the model made something up. A number matches if it equals a fact
/// rounded to the precision the model wrote it with.
pub fn unsupported<'a>(texts: impl IntoIterator<Item = &'a str>, facts: &Value) -> Vec<String> {
    let mut known = Vec::new();
    known_numbers(facts, &mut known);
    let mut out = Vec::new();
    for text in texts {
        // The game's own number is not a claim about a match.
        for (n, decimals) in numbers(&text.replace("Counter-Strike 2", "Counter-Strike")) {
            let slack = 0.5 * 10f64.powi(-(decimals as i32)) + 1e-9;
            let text = format!("{n:.*}", decimals);
            if !known.iter().any(|k| (k - n).abs() <= slack) && !out.contains(&text) {
                out.push(text);
            }
        }
    }
    out
}

/// Every number in the facts: values, and those in texts and names.
fn known_numbers(facts: &Value, out: &mut Vec<f64>) {
    match facts {
        // Without its sign, as texts are read.
        Value::Number(n) => out.extend(n.as_f64().map(f64::abs)),
        Value::String(s) => out.extend(numbers(s).into_iter().map(|(n, _)| n)),
        Value::Array(items) => items.iter().for_each(|v| known_numbers(v, out)),
        Value::Object(entries) => {
            for (name, v) in entries {
                out.extend(numbers(name).into_iter().map(|(n, _)| n));
                known_numbers(v, out);
            }
        }
        Value::Null | Value::Bool(_) => {}
    }
}

/// Every number in `text`, with how many decimals it was written with.
/// "4,750" is one number.
fn numbers(text: &str) -> Vec<(f64, usize)> {
    let mut out = Vec::new();
    let mut current = String::new();
    let chars: Vec<char> = text.chars().chain([' ']).collect();
    let digit = |i: usize| chars.get(i).is_some_and(char::is_ascii_digit);
    for (i, &c) in chars.iter().enumerate() {
        let thousands = c == ',' && !current.is_empty() && !current.contains('.') && (1..=3).all(|k| digit(i + k)) && !digit(i + 4);
        if thousands {
            continue;
        }
        let continues = c.is_ascii_digit() || (c == '.' && !current.is_empty() && !current.contains('.'));
        if continues {
            current.push(c);
            continue;
        }
        let number = current.trim_end_matches('.');
        if let Ok(n) = number.parse::<f64>() {
            out.push((n, number.split_once('.').map_or(0, |(_, d)| d.len())));
        }
        current.clear();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_numbers_with_their_precision() {
        assert_eq!(numbers("31.5% of 12 shots, then 7."), vec![(31.5, 1), (12.0, 0), (7.0, 0)]);
        assert_eq!(numbers("kept $4,750, rounds 3, 12"), vec![(4750.0, 0), (3.0, 0), (12.0, 0)]);
    }

    #[test]
    fn flags_numbers_missing_from_the_facts() {
        let facts = json!({ "skills": [{ "this_match": "31.4%", "percentile": 22 }] });
        assert!(unsupported(["31% accuracy, percentile 22"], &facts).is_empty());
        assert_eq!(unsupported(["45% accuracy over 9 rounds"], &facts), ["45", "9"]);
        assert_eq!(unsupported(["31% accuracy", "69% of your shots missed"], &facts), ["69"]);
    }

    #[test]
    fn knowledge_goes_before_the_facts_and_is_cut_at_a_character() {
        let facts = json!({ "match": { "map": "Mirage" } });
        let ask = |knowledge| prompt("Review this.", &facts, knowledge).expect("prompt");
        let with = ask(Some("Trade your teammates.\n"));
        assert!(with.find("Trade your teammates.").unwrap() < with.find("Facts:").unwrap());
        assert_eq!(ask(Some("  ")), ask(None));
        assert_eq!(cut("äb", 1), KNOWLEDGE_CUT, "never inside a character");
        assert!(cut("abc", 2).starts_with("ab") && cut("abc", 2).ends_with("for length.)"));
    }

    #[test]
    fn brief_reviews_read_as_full_ones_and_stay_brief_when_saved() {
        let brief = r#"{"summary":"s","focus":[{"area":"aim","title":"t","evidence":"e","advice":"a"}],"strengths":[]}"#;
        let review: Review = serde_json::from_str(brief).expect("a brief review");
        assert!(review.rewatch.is_empty() && review.plan.is_empty() && review.focus[0].rounds.is_empty());
        assert_eq!(serde_json::to_string(&review).expect("json"), brief);
        for depth in [Depth::Brief, Depth::Full] {
            assert_eq!(schema(depth)["type"], "object");
        }
    }
}
