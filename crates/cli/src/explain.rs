//! One round explained: what happened, what decided it and what you could
//! have done, for the replay's Explain button.
//!
//! The model can't read positions off a map, so the round is told to it as a
//! list of events with places and times. The moment that decided the round
//! is worked out from the win probability, not chosen by the model.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use cs2_analysis::economy;
use cs2_analysis::replay::{Demo, GrenadeKind, Side};
use cs2_analysis::story::{self, Story};
use cs2_analysis::timeline::{Death, RoundInfo, Timeline};
use cs2_store::Store;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::deaths::{self, Lesson, clock, metres};
use crate::knowledge;
use crate::review::{Engine, angle, map_name, side_win_probability};
use crate::texts::{self, Answer, Request, Topic, Written};

/// Bump when the prompt, the facts or the explanation's shape change.
const VERSION: u32 = 2;
const MAX_TOKENS: u32 = 1500;
/// A flash shorter than this blinds nobody worth telling about.
const BLIND_SECONDS: f32 = 0.7;
/// Less damage than this is a scratch.
const SCRATCH: i32 = 15;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Explanation {
    pub what_happened: String,
    /// Why the moment that decided the round went as it did.
    pub turning_point: String,
    /// What you could have done differently, each at its time in the round.
    pub better: Vec<Better>,
    pub done_well: Vec<String>,
    /// When the round was decided, as `m:ss`: from the facts, not the model.
    #[serde(default)]
    pub turning_time: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Better {
    /// Time into the round, as `m:ss`.
    pub time: String,
    pub advice: String,
}

impl Answer for Explanation {
    fn texts(&self) -> Vec<&str> {
        let better = self.better.iter().map(|b| &b.advice);
        [&self.what_happened, &self.turning_point].into_iter().chain(better).chain(&self.done_well).map(String::as_str).collect()
    }
}

const INSTRUCTIONS: &str = "\
You are an experienced Counter-Strike 2 coach explaining one round to a player who is \
watching its replay. You are given what happened as JSON, worked out from the demo. You \
cannot watch it: everything you say must follow from these facts.

What the facts hold:
- `round`: the player's side, the result and both teams' buys.
- `your_path`: where the player was over the round, and how far their nearest teammate was.
- `events`: what happened, in order, with times into the round. `win_chance` is the \
chance that the player's team wins the round, before and after a kill or the bomb plant. \
Other players are Teammate 1, Enemy 2 and so on.
- `turning_point`: the one event that changed the round most, already worked out.
- `your_death` (when the player died): the situation, and `lessons`: what fixed rules make \
of it. `positions` says where everyone alive was at that moment.
- `map_guide`: what the places are and how to play them. Give its advice as your own.

Write the explanation as JSON:
- what_happened: two to four sentences telling the round from the player's side: what \
they did, how the fights went, and how it ended.
- turning_point: one or two sentences on the event in `turning_point`: what led to it and \
why it mattered.
- better: one to three things the player could have done differently, each with the `time` \
into the round (`m:ss`, from the events) it applies to, and `advice` in one or two \
sentences. In a round played well, one is enough.
- done_well: up to two things the player did well in this round, each with the fact that \
shows it. Empty if there is nothing to name.

Rules: the player did not know where unseen enemies were, or what was about to happen: \
advice must make sense with what they could know at that time. Use only places, weapons \
and numbers from the facts, copied exactly. Write no times like 0:47 in the sentences, only \
in `time`: the replay's clock counts down, and the player would look for the wrong moment. \
Say \"after the plant\" or \"when your teammate fell\" instead. Never invent what was said or \
thought, and don't blame teammates. Don't mention facts, notes, lessons or rules. Address \
the player as \"you\", and refer to others as \"a teammate\" or \"an enemy\" where their number \
doesn't matter. Plain English, no markdown.";

fn schema() -> Value {
    let text = json!({ "type": "string" });
    json!({
        "type": "object",
        "properties": {
            "what_happened": text,
            "turning_point": text,
            "better": {
                "type": "array",
                "minItems": 1,
                "maxItems": 3,
                "items": {
                    "type": "object",
                    "properties": { "time": { "type": "string", "maxLength": 5 }, "advice": text },
                    "required": ["time", "advice"],
                    "additionalProperties": false,
                },
            },
            "done_well": { "type": "array", "maxItems": 2, "items": text },
        },
        "required": ["what_happened", "turning_point", "better", "done_well"],
        "additionalProperties": false,
    })
}

fn topic(steamid: u64, match_id: i64, round: i32) -> Topic {
    // New matches don't change what happened in a round.
    Topic { kind: "round", version: VERSION, steamid, subject: format!("{match_id}/{round}"), match_id: Some(match_id), known_until: None }
}

/// "a smoke".
fn grenade(kind: GrenadeKind) -> &'static str {
    match kind {
        GrenadeKind::Flash => "a flash",
        GrenadeKind::Smoke => "a smoke",
        GrenadeKind::He => "an HE",
        GrenadeKind::Fire => "a molotov",
        GrenadeKind::Decoy => "a decoy",
    }
}

/// What everyone in the round is called: "You", "Teammate 1", "Enemy 2".
fn labels(round: &RoundInfo, me: u64, side: &str) -> HashMap<u64, String> {
    let (mut teammates, mut enemies) = (0, 0);
    round
        .players
        .iter()
        .map(|p| {
            let label = if p.steamid == me {
                "You".into()
            } else {
                let (word, n) = if p.side == side { ("Teammate", &mut teammates) } else { ("Enemy", &mut enemies) };
                *n += 1;
                format!("{word} {n}")
            };
            (p.steamid, label)
        })
        .collect()
}

/// How a round ended, with which side did it: "the CTs defused the bomb".
fn ended_by(round: &RoundInfo) -> String {
    match round.reason.as_str() {
        "bomb_defused" => "the CTs defused the bomb".into(),
        "target_bombed" => "the Ts' bomb exploded".into(),
        "ct_win" => "the CTs killed all Ts".into(),
        "terrorists_win" => "the Ts killed all CTs".into(),
        "target_saved" => "the time ran out before a plant, which wins it for the CTs".into(),
        other => other.replace('_', " "),
    }
}

/// One thing that happened, and by how much it moved the round.
struct Event {
    seconds: f32,
    json: Value,
    /// The change to the team's chance of winning, −1 to 1.
    change: f64,
}

/// The kills and the plant, with the win chance before and after each.
fn decisive_events(round: &RoundInfo, deaths: &[&Death], side: Side, label: &impl Fn(u64) -> String) -> Vec<Event> {
    let count = |s: Side| round.players.iter().filter(|p| p.side == s.short()).count() as u32;
    let (mut ours, mut theirs, mut planted) = (count(side), count(side.other()), false);
    enum What<'a> {
        Death(&'a Death),
        Plant,
    }
    let mut all: Vec<(f32, What)> = deaths.iter().filter(|d| !d.after_round_end).map(|d| (d.seconds, What::Death(d))).collect();
    all.extend(round.bomb_planted.map(|s| (s, What::Plant)));
    all.sort_by(|a, b| a.0.total_cmp(&b.0));
    all.into_iter()
        .map(|(seconds, what)| {
            let before = side_win_probability(side, (ours, theirs), planted);
            let mut json = json!({ "time": clock(seconds) });
            match what {
                What::Plant => {
                    planted = true;
                    json["what"] = match side {
                        Side::T => "your team planted the bomb",
                        Side::Ct => "the enemy team planted the bomb",
                    }
                    .into();
                }
                What::Death(d) => {
                    let alive = if d.victim_side == side.short() { &mut ours } else { &mut theirs };
                    *alive = alive.saturating_sub(1);
                    let at = |place: &Option<String>| place.as_ref().map(|p| format!(" at {p}")).unwrap_or_default();
                    json["what"] = match d.killer {
                        Some(k) => format!("{}{} killed {}{}", label(k), at(&d.killer_place), label(d.victim), at(&d.place)),
                        None => format!("{} died{}", label(d.victim), at(&d.place)),
                    }
                    .into();
                    json["how"] = deaths::how(d).into();
                    if d.traded {
                        json["traded"] = d.trade_seconds.map_or("yes".into(), |s| format!("after {s:.1} s")).into();
                    }
                    json["alive_after"] = format!("{ours}v{theirs}").into();
                }
            }
            let after = side_win_probability(side, (ours, theirs), planted);
            json["win_chance"] = format!("{:.0}% before, {:.0}% after", 100.0 * before, 100.0 * after).into();
            Event { seconds, json, change: after - before }
        })
        .collect()
}

/// Grenades, flashes that hit and damage that didn't kill, where the player
/// had a part in them; of the others' only the grenades.
fn small_events(story: &Story, me: u64, deaths: &[&Death], label: &impl Fn(u64) -> String) -> Vec<Event> {
    let event = |seconds: f32, what: String| Event { seconds, json: json!({ "time": clock(seconds), "what": what }), change: 0.0 };
    let mut out = Vec::new();
    for t in &story.throws {
        let place = |word: &str, place: &Option<String>| place.as_ref().map(|p| format!(" {word} {p}")).unwrap_or_default();
        out.push(event(t.seconds, format!("{} threw {}{}{}", label(t.thrower), grenade(t.kind), place("from", &t.from), place("to", &t.to))));
    }
    // One flash often blinds several: tell of it once.
    let mut flashes: Vec<(f32, u64, Vec<String>)> = Vec::new();
    for f in story.flashed.iter().filter(|f| f.duration >= BLIND_SECONDS && (f.by == me || f.who == me)) {
        let who = format!("{} for {:.1} s", label(f.who), f.duration);
        match flashes.iter_mut().find(|(s, by, _)| *by == f.by && (f.seconds - s).abs() < 0.2) {
            Some((_, _, all)) => all.push(who),
            None => flashes.push((f.seconds, f.by, vec![who])),
        }
    }
    out.extend(flashes.into_iter().map(|(s, by, who)| event(s, format!("a flash by {} blinded {}", label(by), who.join(", ")))));
    for h in story.hurt.iter().filter(|h| (h.by == me) != (h.who == me) && h.damage >= SCRATCH) {
        // The kill itself is already told: a fight that ended in it, however long it took.
        if deaths.iter().any(|d| d.victim == h.who && d.killer == Some(h.by) && (d.seconds - h.last).abs() < 1.0) {
            continue;
        }
        out.push(event(h.seconds, format!("{} did {} damage to {} ({})", label(h.by), h.damage, label(h.who), h.weapon)));
    }
    out
}

fn distance(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f32>().sqrt()
}

/// "8 m away", "none alive".
fn nearest_teammate(story: &Story, me: u64, seconds: f32) -> Option<String> {
    let all = story.everyone_at(seconds);
    let you = all.iter().find(|p| p.steamid == me)?;
    let nearest = all.iter().filter(|p| p.steamid != me && p.team == you.team).map(|p| distance(p.position, you.position));
    Some(nearest.min_by(f32::total_cmp).map_or("none alive".into(), |d| format!("{:.0} m away", metres(d))))
}

/// What the model is told about a round.
fn facts_of(map: &str, timeline: &Timeline, story: &Story, me: u64, number: i32) -> Result<Value> {
    let round = timeline.rounds.iter().find(|r| r.number == number).with_context(|| format!("no round {number} is saved"))?;
    let Some(mine) = round.players.iter().find(|p| p.steamid == me) else { bail!("you weren't in round {number}") };
    let side = Side::from_short(&mine.side).context("a player without a side")?;
    let labels = labels(round, me, &mine.side);
    let label = |id: u64| labels.get(&id).cloned().unwrap_or_else(|| "someone".into());
    let deaths: Vec<&Death> = timeline.deaths.iter().filter(|d| d.round == number).collect();

    let decisive = decisive_events(round, &deaths, side, &label);
    let turning = decisive.iter().max_by(|a, b| a.change.abs().total_cmp(&b.change.abs())).map(|e| e.json.clone());
    let mut events = decisive;
    events.extend(small_events(story, me, &deaths, &label));
    events.sort_by(|a, b| a.seconds.total_cmp(&b.seconds));

    let (team_buy, enemy_buy) = economy::team_buys(round, &mine.side, economy::Format::of(timeline));
    let buys = economy::rounds(timeline, me).unwrap_or_default();
    let mistakes: Vec<&str> =
        buys.iter().filter(|b| b.number == number).flat_map(|b| &b.mistakes).map(|m| m.detail.as_str()).collect();
    let path: Vec<Value> = story
        .path(me)
        .into_iter()
        .map(|s| json!({ "from": clock(s.seconds), "place": s.place, "nearest_teammate": nearest_teammate(story, me, s.seconds) }))
        .collect();
    let mut json = json!({
        "round": {
            "number": number,
            "map": map_name(map),
            "your_side": mine.side,
            "result": if round.winner == mine.side { "won" } else { "lost" },
            "ended_by": ended_by(round),
            "length": clock(round.seconds),
            "team_buy": team_buy.name(),
            "enemy_buy": enemy_buy.name(),
            "your_kills": mine.kills,
            "your_damage": mine.damage,
            "you_died": mine.died,
        },
        "your_path": path,
        "events": events.iter().map(|e| &e.json).collect::<Vec<_>>(),
        "turning_point": turning,
    });
    if !mistakes.is_empty() {
        json["round"]["your_buy_mistakes"] = mistakes.into();
    }
    let guide = knowledge::guide(map);
    if let Some(d) = deaths.iter().find(|d| d.victim == me) {
        let mut death = json!({
            "time": clock(d.seconds),
            "place": d.place,
            "situation": deaths::situation(d),
            "notes": deaths::notes(d),
            "lessons": deaths::lessons(d).into_iter().map(Lesson::label).collect::<Vec<_>>(),
        });
        // Just before: the dead are on no map.
        let around = story.everyone_at(d.seconds - 0.1);
        let of = |ours: bool| -> Vec<String> {
            let on_team = |id: u64| round.players.iter().any(|p| p.steamid == id && (p.side == mine.side) == ours);
            around
                .iter()
                .filter(|p| p.steamid != me && on_team(p.steamid))
                .map(|p| format!("{} at {}", label(p.steamid), p.place))
                .collect()
        };
        death["positions"] = json!({ "teammates": of(true), "enemies_you_may_not_have_known_of": of(false) });
        if let Some(angle) = angle(d, guide.as_ref()) {
            death["angle"] = angle.into();
        }
        json["your_death"] = death;
    }
    if let Some(guide) = &guide {
        let mut names: Vec<String> = story.path(me).into_iter().map(|s| s.place).collect();
        names.sort();
        names.dedup();
        let places: Vec<Value> = names
            .iter()
            .filter_map(|name| {
                let place = guide.places.get(name)?;
                Some(json!({ "place": name, "what": place.what, "how_to_play_it": guide.advice(name, &mine.side) }))
            })
            .collect();
        json["map_guide"] = places.into();
    }
    Ok(json)
}

/// What an explanation is written from. Opens the match's demo, which takes
/// a second; [`facts_from`] does without when it is open already.
pub fn facts(store: &Store, steamid: u64, match_id: i64, round: i32) -> Result<Value> {
    let demo = store.demo_path(match_id)?.context("this match is no longer saved")?;
    if !Path::new(&demo).exists() {
        bail!("the demo file is gone: {demo}");
    }
    facts_from(&Demo::open(Path::new(&demo))?, store, steamid, match_id, round)
}

/// [`facts`] from the match's `demo`.
pub fn facts_from(demo: &Demo, store: &Store, steamid: u64, match_id: i64, round: i32) -> Result<Value> {
    let timeline = store.timeline(match_id)?.context("this match was saved before rounds were recorded: sync to read it again")?;
    let map = store.stored_match(match_id)?.context("this match is no longer saved")?.map;
    facts_of(&map, &timeline, &story::read(demo, round)?, steamid, round)
}

/// The explanation `engine` already wrote of a round, if it is saved.
pub fn saved(store: &Store, steamid: u64, match_id: i64, round: i32, engine: &Engine) -> Result<Option<Written<Explanation>>> {
    texts::saved(store, &topic(steamid, match_id, round), engine)
}

/// Have `engine` explain a round from its `facts`, and save it.
pub fn write(
    store: &Store,
    steamid: u64,
    match_id: i64,
    round: i32,
    facts: &Value,
    engine: &Engine,
    on_text: impl FnMut(&str),
) -> Result<Written<Explanation>> {
    let request = Request { instructions: INSTRUCTIONS, facts, schema: schema(), max_tokens: MAX_TOKENS, knowledge: false };
    let finish = |e: &mut Explanation| e.turning_time = facts["turning_point"]["time"].as_str().map(String::from);
    texts::write(store, &topic(steamid, match_id, round), engine, &request, finish, on_text)
}

pub fn print(e: &Explanation) {
    println!("{}\n", e.what_happened);
    println!("Turning point{}\n  {}", e.turning_time.as_ref().map(|t| format!(" at {t}")).unwrap_or_default(), e.turning_point);
    println!("\nYou could have");
    for b in &e.better {
        println!("  {}  {}", b.time, b.advice);
    }
    if !e.done_well.is_empty() {
        println!("\nWent well");
        e.done_well.iter().for_each(|s| println!("  + {s}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::timeline::RoundPlayer;

    fn round(planted: Option<f32>) -> RoundInfo {
        let player = |steamid, side: &str| RoundPlayer { steamid, side: side.into(), ..Default::default() };
        RoundInfo {
            number: 1,
            bomb_planted: planted,
            players: vec![player(1, "T"), player(2, "T"), player(3, "CT"), player(4, "CT")],
            ..Default::default()
        }
    }

    fn death(seconds: f32, victim: u64, side: &str, killer: u64) -> Death {
        Death { round: 1, seconds, victim, victim_side: side.into(), killer: Some(killer), weapon: "ak47".into(), ..Default::default() }
    }

    #[test]
    fn a_round_says_which_side_ended_it() {
        let by = |reason: &str| ended_by(&RoundInfo { reason: reason.into(), ..Default::default() });
        assert_eq!(by("ct_win"), "the CTs killed all Ts");
        assert_eq!(by("ct_surrender"), "ct surrender");
    }

    #[test]
    fn everyone_is_named_from_the_players_side() {
        let l = labels(&round(None), 2, "T");
        assert_eq!([1, 2, 3, 4].map(|id| l[&id].as_str()), ["Teammate 1", "You", "Enemy 1", "Enemy 2"]);
    }

    #[test]
    fn win_chances_follow_the_kills_and_the_plant() {
        let r = round(Some(40.0));
        let deaths = [death(50.0, 1, "T", 3), death(20.0, 3, "CT", 1), death(90.0, 4, "CT", 2)];
        let late = Death { after_round_end: true, ..death(95.0, 2, "T", 4) };
        let all: Vec<&Death> = deaths.iter().chain([&late]).collect();
        let l = labels(&r, 1, "T");
        let events = decisive_events(&r, &all, Side::T, &|id| l[&id].clone());
        let what: Vec<&str> = events.iter().map(|e| e.json["what"].as_str().unwrap()).collect();
        assert_eq!(what, ["You killed Enemy 1", "your team planted the bomb", "Enemy 1 killed You", "Teammate 1 killed Enemy 2"]);
        assert_eq!(events[0].json["alive_after"], "2v1");
        assert!(events[0].change > 0.2 && events[1].change > 0.0 && events[2].change < 0.0);
        assert!(events[3].json["win_chance"].as_str().unwrap().ends_with("100% after"));
        // From the other side the same kill counts the other way.
        let theirs = decisive_events(&r, &all, Side::Ct, &|id| l[&id].clone());
        assert!((theirs[0].change + events[0].change).abs() < 1e-9);
        assert_eq!(theirs[1].json["what"], "the enemy team planted the bomb");
    }
}
