//! The review itself: the prompt, the shape of the answer, and a check that
//! the model only quoted numbers it was given.

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Coach;

/// Bump when the prompt or the answer's shape changes, so cached reviews are redone.
pub const PROMPT_VERSION: u32 = 1;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Review {
    /// Two or three sentences on how the match went.
    pub summary: String,
    /// What to work on, most important first.
    pub focus: Vec<Focus>,
    pub strengths: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Focus {
    /// aim, movement, utility, positioning or impact.
    pub area: String,
    pub title: String,
    /// The facts behind it, with their numbers.
    pub evidence: String,
    /// One concrete thing to practise or do differently.
    pub advice: String,
}

/// The JSON schema a review must follow.
pub fn schema() -> Value {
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
                        "area": { "enum": ["aim", "movement", "utility", "positioning", "impact"] },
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

const INSTRUCTIONS: &str = "\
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

Rules: use only numbers that appear in the facts, copied exactly. Never invent rounds, \
positions, weapons or events that are not in the facts. A single match is a small \
sample, so do not build a focus on a skill that only happened once or twice. Address \
the player as \"you\". Plain English, no markdown.";

/// The whole prompt for a review of `facts`.
pub fn prompt(facts: &Value) -> Result<String> {
    Ok(format!("{INSTRUCTIONS}\n\nFacts:\n{}", serde_json::to_string_pretty(facts)?))
}

impl Coach {
    /// Review a match from `facts` (as built by `cs2a review --facts`).
    /// `on_text` gets the raw JSON answer as it is written.
    pub fn review(&self, facts: &Value, on_text: impl FnMut(&str)) -> Result<Review> {
        let answer = self.generate_json(&prompt(facts)?, &schema(), on_text)?;
        serde_json::from_str(&answer).context("the model's answer wasn't a valid review")
    }
}

/// Numbers in the review that are nowhere in the facts: a sign the
/// model made something up. A number matches if it equals a fact rounded to
/// the precision the model wrote it with.
pub fn unsupported_numbers(review: &Review, facts: &Value) -> Vec<String> {
    let known: Vec<f64> = numbers(&facts.to_string()).into_iter().map(|(n, _)| n).collect();
    let mut out = Vec::new();
    let focus = review.focus.iter().flat_map(|f| [&f.title, &f.evidence, &f.advice]);
    for text in [&review.summary].into_iter().chain(focus).chain(&review.strengths) {
        for (n, decimals) in numbers(text) {
            let slack = 0.5 * 10f64.powi(-(decimals as i32)) + 1e-9;
            let text = format!("{n:.*}", decimals);
            if !known.iter().any(|k| (k - n).abs() <= slack) && !out.contains(&text) {
                out.push(text);
            }
        }
    }
    out
}

/// Every number in `text`, with how many decimals it was written with.
fn numbers(text: &str) -> Vec<(f64, usize)> {
    let mut out = Vec::new();
    let mut current = String::new();
    for c in text.chars().chain([' ']) {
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
    }

    #[test]
    fn flags_numbers_missing_from_the_facts() {
        let facts = json!({ "skills": [{ "this_match": "31.4%", "percentile": 22 }] });
        let review = |evidence: &str| Review {
            summary: String::new(),
            focus: vec![Focus {
                area: "aim".into(),
                title: String::new(),
                evidence: evidence.into(),
                advice: String::new(),
            }],
            strengths: vec![],
        };
        assert!(unsupported_numbers(&review("31% accuracy, percentile 22"), &facts).is_empty());
        assert_eq!(unsupported_numbers(&review("45% accuracy over 9 rounds"), &facts), ["45", "9"]);
        let mut inverted = review("31% accuracy");
        inverted.strengths.push("69% of your shots missed".into());
        assert_eq!(unsupported_numbers(&inverted, &facts), ["69"]);
    }
}
