//! A map briefing: how to play your next match on a map, from how your
//! matches there went, the spots you named in your profile and the map
//! guide. Written ahead and saved, so that it is there when a match starts.

use anyhow::{Result, bail};
use cs2_analysis::replay::Side;
use cs2_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::habits::{self, Filter, Moment, Played};
use crate::knowledge;
use crate::profile::Profile;
use crate::review::{Engine, map_name};
use crate::texts::{self, Answer, Request, Topic, Written};

/// Bump when the prompt, the facts or the briefing's shape change.
const VERSION: u32 = 2;
const MAX_TOKENS: u32 = 1800;
/// Older matches on the map than this many say little about how you play now.
const LAST: usize = 15;
/// Places of the map guide given for each side, those you are in most first.
const PLACES: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Briefing {
    /// How the map goes for you, in a sentence or two.
    pub summary: String,
    pub t: Plan,
    pub ct: Plan,
}

/// How to play one side.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Plan {
    /// The one thing to keep in mind.
    pub focus: String,
    #[serde(rename = "do")]
    pub dos: Vec<String>,
    pub avoid: Vec<String>,
    /// Rounds that show what to avoid.
    pub rewatch: Vec<Moment>,
}

impl Briefing {
    pub fn sides(&self) -> [(Side, &Plan); 2] {
        [(Side::T, &self.t), (Side::Ct, &self.ct)]
    }
}

impl Answer for Briefing {
    fn texts(&self) -> Vec<&str> {
        let plans = [&self.t, &self.ct].into_iter().flat_map(|p| {
            [&p.focus].into_iter().chain(&p.dos).chain(&p.avoid).chain(p.rewatch.iter().map(|m| &m.why))
        });
        [&self.summary].into_iter().chain(plans).map(String::as_str).collect()
    }

    fn moments(&mut self) -> Vec<&mut Moment> {
        self.t.rewatch.iter_mut().chain(&mut self.ct.rewatch).collect()
    }
}

const INSTRUCTIONS: &str = "\
You are an experienced Counter-Strike 2 coach. A player is about to play a match on one map \
and reads your briefing while it loads. You are given facts as JSON: how their matches on \
this map went, and what a map guide says. Everything you say must follow from them.

What the facts hold:
- `record`: their matches and rounds won per side on this map.
- `t` and `ct`: for each side, how and where they die and what those deaths have in common, \
where they get kills, the deaths that cost the most, and `places`: what the map guide says \
about the places they play. Give its advice as your own.
- `their_spots`: where the player says they usually play.

Write the briefing as JSON:
- summary: one or two sentences: which side goes better for them here and what decides it.
- t and ct, each with
  - focus: the one thing to keep in mind on this side, in one sentence.
  - do: two or three short instructions, each naming a place on this map.
  - avoid: one or two things that keep getting them killed here, with the place.
  - rewatch: up to two rounds from this side's facts that show what to avoid, with match, \
round and time copied exactly, and in `why` a sentence on what to look for. Empty if there are none.

Rules: short sentences that can be read in a minute. Use only places, weapons and numbers \
from the facts, copied exactly; at most one number per line. With few or no matches here, \
rely on the map guide and don't call anything a habit. Never mention the facts, the guide \
or JSON. Address the player as \"you\". Plain English, no markdown.";

fn schema() -> Value {
    let text = json!({ "type": "string" });
    let plan = json!({
        "type": "object",
        "properties": {
            "focus": text,
            "do": { "type": "array", "minItems": 1, "maxItems": 3, "items": text },
            "avoid": { "type": "array", "maxItems": 2, "items": text },
            "rewatch": Moment::schema(2),
        },
        "required": ["focus", "do", "avoid", "rewatch"],
        "additionalProperties": false,
    });
    json!({
        "type": "object",
        "properties": { "summary": text, "t": plan, "ct": plan },
        "required": ["summary", "t", "ct"],
        "additionalProperties": false,
    })
}

fn topic(store: &Store, steamid: u64, map: &str) -> Result<Topic> {
    let subject = texts::scoped(store, steamid, map)?;
    Ok(Topic { kind: "map", version: VERSION, steamid, subject, match_id: None, known_until: habits::newest(store, steamid)? })
}

/// The map's name as demos have it, from what someone types: "Mirage", "de_mirage".
pub fn find_map(store: &Store, steamid: u64, typed: &str) -> Result<String> {
    let name = typed.trim().to_lowercase().replace([' ', '-'], "");
    let known = habits::known_maps(store, steamid)?;
    if let Some(map) = known.iter().find(|map| **map == name || map_name(map).to_lowercase() == name) {
        return Ok(map.clone());
    }
    bail!("no map called {typed:?}; there are {}", known.iter().map(|m| map_name(m)).collect::<Vec<_>>().join(", "))
}

/// What the map guide says about the places you are in most on `side`:
/// where you kill and die, else the guide's first few.
fn places(guide: &knowledge::MapGuide, played: &[Played], side: Side) -> Vec<Value> {
    let mut count: Vec<(&str, usize)> = guide.places.keys().map(|p| (p.as_str(), 0)).collect();
    for p in played {
        for own in p.timeline.iter().flat_map(|t| t.own(p.m.report.steamid)).filter(|o| o.side == side) {
            if let Some((_, n)) = count.iter_mut().find(|(name, _)| Some(*name) == own.place()) {
                *n += 1;
            }
        }
    }
    count.sort_by_key(|(_, n)| std::cmp::Reverse(*n));
    count
        .into_iter()
        .filter_map(|(place, _)| {
            let advice = guide.advice(place, side.short())?;
            let mut entry = json!({ "place": place, "what": guide.places[place].what, "how_to_play_it": advice });
            let holds: Vec<Value> = guide.holds(place, side.short()).map(|(onto, how)| json!({ "onto": onto, "how": how })).collect();
            if !holds.is_empty() {
                entry["angles_to_hold_from_it"] = holds.into();
            }
            Some(entry)
        })
        .take(PLACES)
        .collect()
}

/// What the briefing on `map` is written from.
pub fn facts(store: &Store, steamid: u64, map: &str) -> Result<Value> {
    facts_of(map, &load(store, steamid, map)?)
}

fn load(store: &Store, steamid: u64, map: &str) -> Result<Vec<Played>> {
    habits::load(store, steamid, &Filter { map: Some(map), last: Some(LAST) })
}

fn facts_of(map: &str, played: &[Played]) -> Result<Value> {
    let guide = knowledge::guide(map);
    if played.is_empty() && guide.is_none() {
        bail!("you have no matches on {}, and there is no guide for it", map_name(map));
    }
    let side = |side: Side| {
        let mut json = json!({ "places": guide.as_ref().map(|g| places(g, played, side)) });
        if !played.is_empty() {
            json["how_you_die"] = habits::how_you_die(played, Some(side));
            json["where_you_die"] = habits::where_you_die(played, Some(side));
            json["where_you_kill"] = habits::where_you_kill(played, Some(side));
            json["costliest_deaths"] = habits::costliest_deaths(played, Some(side));
        }
        json
    };
    let mut json = json!({
        "map": map_name(map),
        "about": guide.as_ref().map(|g| &g.summary),
        "record": habits::record(played),
        "t": side(Side::T),
        "ct": side(Side::Ct),
    });
    // The briefing does without the spots if the profile can't be read.
    let profile = Profile::load().ok().flatten().unwrap_or_default();
    if let Some(notes) = profile.maps.iter().find(|m| m.map == map) {
        let spots: serde_json::Map<String, Value> = notes.sides().map(|(side, text)| (side.into(), text.into())).collect();
        if !spots.is_empty() {
            json["their_spots"] = spots.into();
        }
    }
    Ok(json)
}

/// The briefing `engine` already wrote on `map`, if it is saved.
pub fn saved(store: &Store, steamid: u64, map: &str, engine: &Engine) -> Result<Option<Written<Briefing>>> {
    texts::saved(store, &topic(store, steamid, map)?, engine)
}

/// Have `engine` write a briefing on `map`, and save it in place of the one before.
pub fn write(store: &Store, steamid: u64, map: &str, engine: &Engine, on_text: impl FnMut(&str)) -> Result<Written<Briefing>> {
    let played = load(store, steamid, map)?;
    let facts = facts_of(map, &played)?;
    let request = Request { instructions: INSTRUCTIONS, facts: &facts, schema: schema(), max_tokens: MAX_TOKENS, knowledge: false };
    let finish = |b: &mut Briefing| {
        Moment::settle(&mut b.t.rewatch, &played);
        Moment::settle(&mut b.ct.rewatch, &played);
    };
    texts::write(store, &topic(store, steamid, map)?, engine, &request, finish, on_text)
}

pub fn print(briefing: &Briefing) {
    println!("{}", briefing.summary);
    for (side, plan) in briefing.sides() {
        println!("\n{} side: {}", side.short(), plan.focus);
        plan.dos.iter().for_each(|line| println!("  + {line}"));
        plan.avoid.iter().for_each(|line| println!("  - {line}"));
        for m in &plan.rewatch {
            println!("  ▸ {m}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habits::tests::{death, played};

    #[test]
    fn maps_are_found_by_either_name() -> Result<()> {
        let store = Store::open_in_memory()?;
        assert_eq!(find_map(&store, 1, "Mirage")?, "de_mirage");
        assert_eq!(find_map(&store, 1, "de_dust2")?, "de_dust2");
        assert!(find_map(&store, 1, "aztec").unwrap_err().to_string().contains("Mirage"));
        Ok(())
    }

    #[test]
    fn a_map_never_played_is_briefed_from_the_guide() -> Result<()> {
        let store = Store::open_in_memory()?;
        let facts = facts(&store, 1, "de_mirage")?;
        assert_eq!(facts["record"]["matches"], 0);
        assert_eq!(facts["ct"]["places"].as_array().map(Vec::len), Some(PLACES));
        assert!(facts["ct"].get("where_you_die").is_none());
        assert!(super::facts(&store, 1, "de_unknown").is_err());
        Ok(())
    }

    #[test]
    fn the_places_you_die_in_come_first() {
        let guide = knowledge::guide("de_mirage").unwrap();
        let played = [played(1, "de_mirage", vec![death(1, "Jungle"), death(2, "Jungle"), death(3, "Connector")])];
        let side = Side::from_short(&played[0].deaths().next().unwrap().victim_side).unwrap();
        let places = places(&guide, &played, side);
        assert_eq!((&places[0]["place"], &places[1]["place"]), (&json!("Jungle"), &json!("Connector")));
    }
}
