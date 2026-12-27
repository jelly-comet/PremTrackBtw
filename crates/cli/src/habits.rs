//! What several of your matches have in common: how your sides go, how and
//! where you die, which deaths cost the most, your buys and your duels.
//!
//! One match is a small sample; a habit is what shows again and again. This
//! is what the coach report, the map briefing and your questions to the
//! coach are answered from. As in a review's facts, everything is counted
//! here and spelled out, and other players have no names.

use anyhow::Result;
use cs2_analysis::duels::Duels;
use cs2_analysis::economy::{self, Buy, BuyStats, MistakeKind};
use cs2_analysis::impact::SwingEvent;
use cs2_analysis::replay::Side;
use cs2_analysis::timeline::{Death, SideRounds, Timeline};
use cs2_analysis::{MatchResult, PlayerReport};
use cs2_store::{PlayerMatch, Store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::deaths::{self, Lesson};
use crate::history::date;
use crate::goals::Measure;
use crate::knowledge::{self, MapGuide};
use crate::review::{add_guide_notes, map_name, swing_of, tally, win_chance};

/// One of your matches with what habits are read from.
pub struct Played {
    /// Counting from your newest, which is 1, over all your saved matches:
    /// what the model calls it, and what `prem-track-btw history` lists it as.
    pub number: usize,
    pub m: PlayerMatch,
    /// `None` for matches analyzed before rounds and deaths were recorded.
    pub timeline: Option<Timeline>,
    /// Your own swing events.
    pub swing: Vec<SwingEvent>,
}

impl Played {
    fn me(&self) -> u64 {
        self.m.report.steamid
    }

    /// Your deaths that cost the round something: not after it was decided.
    pub fn deaths(&self) -> impl Iterator<Item = &Death> {
        let me = self.me();
        self.timeline.iter().flat_map(|t| &t.deaths).filter(move |d| d.victim == me && !d.after_round_end)
    }

    /// Whether how players stood as lines opened was recorded
    /// ([`Death::angle`]): not in matches analyzed before it was, nor
    /// without the map's mesh.
    pub fn has_angles(&self) -> bool {
        self.timeline.iter().flat_map(|t| &t.deaths).any(|d| d.angle.is_some())
    }

    fn side_rounds(&self) -> (SideRounds, SideRounds) {
        self.timeline.as_ref().map(|t| t.side_rounds(self.me())).unwrap_or_default()
    }
}

/// Which matches to read.
#[derive(Debug, Clone, Default)]
pub struct Filter<'a> {
    /// Only this map, as demos name it.
    pub map: Option<&'a str>,
    /// Only the newest this many of them.
    pub last: Option<usize>,
}

/// Your matches that `filter` lets through, newest first.
pub fn load(store: &Store, steamid: u64, filter: &Filter) -> Result<Vec<Played>> {
    let all = store.player_matches(steamid, None)?;
    let on_map = |m: &PlayerMatch| filter.map.is_none_or(|map| m.map == map);
    let mut left = filter.last.unwrap_or(usize::MAX);
    read(store, &all, |_, m| {
        let take = left > 0 && on_map(m);
        left -= usize::from(take);
        take
    })
}

/// Those of `all`, a player's matches from the newest on, that `wanted`
/// picks by where they are in it. Only these have their rounds read, which
/// is the slow part.
pub fn read(store: &Store, all: &[PlayerMatch], mut wanted: impl FnMut(usize, &PlayerMatch) -> bool) -> Result<Vec<Played>> {
    all.iter()
        .enumerate()
        .filter(|(i, m)| wanted(*i, m))
        .map(|(i, m)| {
            let mut swing = store.swing(m.match_id)?.unwrap_or_default();
            swing.retain(|e| e.player == m.report.steamid);
            Ok(Played { number: i + 1, timeline: store.timeline(m.match_id)?, swing, m: m.clone() })
        })
        .collect()
}

/// How many matches, on `map` if given, a text doesn't know of: those played
/// after `known_until`, when the newest match it was written from was played
/// ([`newest`]). Not after when it was written: a match played before that
/// and saved later is new to it too.
pub fn matches_since(store: &Store, steamid: u64, map: Option<&str>, known_until: i64) -> Result<usize> {
    let matches = store.player_matches(steamid, None)?;
    Ok(matches.iter().filter(|m| m.played_at > known_until && map.is_none_or(|map| m.map == map)).count())
}

/// When the newest of a player's saved matches was played.
pub fn newest(store: &Store, steamid: u64) -> Result<Option<i64>> {
    Ok(store.player_matches(steamid, Some(1))?.first().map(|m| m.played_at))
}

/// The maps there is something to say about, as demos name them: those with
/// a guide and those you played.
pub fn known_maps(store: &Store, steamid: u64) -> Result<Vec<String>> {
    let mut maps: Vec<String> = knowledge::guide_maps().map(String::from).collect();
    maps.extend(store.player_matches(steamid, None)?.into_iter().map(|m| m.map));
    maps.sort();
    maps.dedup();
    Ok(maps)
}

/// A moment the model points at: a round of one of the matches it was given.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Moment {
    /// [`Played::number`]: as the model wrote it, and for a saved text as
    /// the match is numbered now ([`Moment::renumber`]).
    #[serde(rename = "match", deserialize_with = "in_range")]
    pub number: usize,
    #[serde(deserialize_with = "in_range")]
    pub round: i32,
    /// Time into the round, as `m:ss`.
    pub time: String,
    /// What to look for.
    pub why: String,
    /// The match in the database, filled in from the number: numbers shift
    /// as matches are added. 0 until then.
    #[serde(default)]
    pub match_id: i64,
}

/// A number of the model's. One that can't be a match or a round (negative,
/// far too large) reads as 0, which neither has: [`Moment::settle`] then
/// drops the moment, instead of the whole answer failing to read.
fn in_range<'de, D: serde::Deserializer<'de>, T: TryFrom<i64> + Default>(d: D) -> Result<T, D::Error> {
    Ok(Value::deserialize(d)?.as_i64().and_then(|n| T::try_from(n).ok()).unwrap_or_default())
}

impl std::fmt::Display for Moment {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "match {}, round {} at {}: {}", self.number, self.round, self.time, self.why)
    }
}

impl Moment {
    /// The JSON schema of a list of up to `most` moments.
    pub fn schema(most: usize) -> Value {
        json!({
            "type": "array",
            "maxItems": most,
            "items": {
                "type": "object",
                "properties": {
                    "match": { "type": "integer" },
                    "round": { "type": "integer" },
                    "time": { "type": "string", "maxLength": 5 },
                    "why": { "type": "string" },
                },
                "required": ["match", "round", "time", "why"],
                "additionalProperties": false,
            },
        })
    }

    /// Number the moments of a saved text as their matches are numbered
    /// now: `ids` are the player's matches, newest first. The numbers shift
    /// with every match saved since.
    pub fn renumber<'a>(moments: impl IntoIterator<Item = &'a mut Moment>, ids: &[i64]) {
        for moment in moments {
            if let Some(i) = ids.iter().position(|id| *id == moment.match_id) {
                moment.number = i + 1;
            }
        }
    }

    /// Keep the moments that are in `played`, and note which match each is
    /// in: the model can point at a round that wasn't played.
    pub fn settle(moments: &mut Vec<Moment>, played: &[Played]) {
        moments.retain_mut(|moment| {
            let Some(p) = played.iter().find(|p| p.number == moment.number) else { return false };
            moment.match_id = p.m.match_id;
            p.timeline.as_ref().is_some_and(|t| t.rounds.iter().any(|r| r.number == moment.round))
        });
    }
}

/// Examples given for each habit.
const EXAMPLES: usize = 4;
/// A way of dying is a habit from this many deaths on.
const HABIT_DEATHS: usize = 3;
/// A place needs this many deaths on one side to be named.
const PLACE_DEATHS: usize = 3;
const PLACES: usize = 6;
const COSTLIEST: usize = 6;
const WEAPONS: usize = 15;

fn percent(part: usize, whole: usize) -> String {
    format!("{:.0}%", 100.0 * part as f64 / whole.max(1) as f64)
}

/// Your deaths in `played`, on one side only if given, each with its match.
fn all_deaths(played: &[Played], side: Option<Side>) -> Vec<(&Played, &Death)> {
    played
        .iter()
        .flat_map(|p| p.deaths().map(move |d| (p, d)))
        .filter(|(_, d)| side.is_none_or(|s| d.victim_side == s.short()))
        .collect()
}

/// How much win probability a death cost the team, 0–1.
fn cost(p: &Played, d: &Death) -> f32 {
    swing_of(d, &p.swing).map_or(0.0, |e| -e.change)
}

/// Where a death is found: "match 3, round 12 at 0:42".
fn example(p: &Played, d: &Death) -> Value {
    json!({ "match": p.number, "round": d.round, "time": deaths::clock(d.seconds) })
}

/// Examples of `deaths`, the costliest first.
fn examples(mut deaths: Vec<(&Played, &Death)>) -> Vec<Value> {
    deaths.sort_by(|a, b| cost(b.0, b.1).total_cmp(&cost(a.0, a.1)));
    deaths.into_iter().take(EXAMPLES).map(|(p, d)| example(p, d)).collect()
}

/// The matches themselves, a line each.
pub fn matches(played: &[Played]) -> Value {
    played
        .iter()
        .map(|p| {
            let r = &p.m.report;
            json!({
                "match": p.number,
                "map": map_name(&p.m.map),
                "date": date(p.m.played_at),
                "result": result(r),
                "score": format!("{}-{}", r.rounds_won, r.rounds_lost),
                "kills_deaths_assists": format!("{}-{}-{}", r.stats.kills, r.stats.deaths, r.stats.assists),
                "adr": r.stats.adr.round(),
                "rating": (f64::from(r.metrics.rating.rating) * 100.0).round() / 100.0,
            })
        })
        .collect()
}

pub fn result(r: &PlayerReport) -> &'static str {
    match r.result {
        MatchResult::Win => "win",
        MatchResult::Loss => "loss",
        MatchResult::Tie => "tie",
    }
}

/// The rounds of all of `played` together, as T and as CT.
fn side_rounds<'a>(played: impl IntoIterator<Item = &'a Played>) -> (SideRounds, SideRounds) {
    let (mut t, mut ct) = (SideRounds::default(), SideRounds::default());
    for p in played {
        let (a, b) = p.side_rounds();
        t += a;
        ct += b;
    }
    (t, ct)
}

/// Matches won and rounds won per side.
pub fn record(played: &[Played]) -> Value {
    let count = |r: MatchResult| played.iter().filter(|p| p.m.report.result == r).count();
    let (t, ct) = side_rounds(played);
    let side = |s: SideRounds| s.win_rate().map(|rate| format!("{} of {} ({rate:.0}%)", s.won, s.played));
    json!({
        "matches": played.len(),
        "won": count(MatchResult::Win),
        "lost": count(MatchResult::Loss),
        "tied": count(MatchResult::Tie),
        "t_rounds_won": side(t),
        "ct_rounds_won": side(ct),
    })
}

/// How you die: each known way that shows often enough, with its share of
/// your deaths and the costliest examples.
pub fn how_you_die(played: &[Played], side: Option<Side>) -> Value {
    let deaths = all_deaths(played, side);
    let ways = tally(deaths.iter().flat_map(|(_, d)| deaths::lessons(d)));
    json!({
        "deaths_counted": deaths.len(),
        "ways": ways.into_iter().filter(|(_, n)| *n >= HABIT_DEATHS).map(|(lesson, n)| {
            let these = deaths.iter().filter(|(_, d)| deaths::lessons(d).contains(&lesson)).copied().collect();
            json!({
                "way": lesson.label(),
                "deaths": n,
                "share": percent(n, deaths.len()),
                "measure": Measure::Lesson(lesson).key(),
                "examples": examples(these),
            })
        }).collect::<Vec<_>>(),
    })
}

/// The places you die most, per map and side, with what those deaths have
/// in common and the map guide's advice.
pub fn where_you_die(played: &[Played], side: Option<Side>) -> Value {
    let deaths = all_deaths(played, side);
    let spots = tally(deaths.iter().filter_map(|(p, d)| Some((p.m.map.as_str(), d.place.as_deref()?, d.victim_side.as_str()))));
    let mut guides: Vec<(&str, Option<MapGuide>)> = Vec::new();
    let mut out: Vec<Value> = Vec::new();
    for ((map, place, side), n) in spots.into_iter().filter(|(_, n)| *n >= PLACE_DEATHS).take(PLACES) {
        let here: Vec<(&Played, &Death)> = deaths
            .iter()
            .filter(|(p, d)| p.m.map == map && d.place.as_deref() == Some(place) && d.victim_side == side)
            .copied()
            .collect();
        let from = tally(here.iter().filter_map(|(_, d)| d.killer_place.as_deref()));
        let common = tally(here.iter().flat_map(|(_, d)| deaths::lessons(d)));
        if !guides.iter().any(|(m, _)| *m == map) {
            guides.push((map, knowledge::guide(map)));
        }
        let guide = guides.iter().find(|(m, _)| *m == map).and_then(|(_, g)| g.as_ref());
        let mut entry = json!({
            "map": map_name(map),
            "side": side,
            "place": place,
            "deaths": n,
            "killed_from": from.iter().take(3).map(|(p, n)| format!("{n} from {p}")).collect::<Vec<_>>(),
            "in_common": common.iter()
                .filter(|(_, c)| *c >= 2 && 2 * c >= n)
                .map(|(lesson, c)| format!("{}: {c} of {n}", lesson.label()))
                .collect::<Vec<_>>(),
            "examples": examples(here),
        });
        if let Some(guide) = guide {
            add_guide_notes(&mut entry, guide, place, side, &from);
        }
        out.push(entry);
    }
    out.into()
}

/// The deaths that cost your team the most.
pub fn costliest_deaths(played: &[Played], side: Option<Side>) -> Value {
    let mut deaths: Vec<(f32, &Played, &Death)> =
        all_deaths(played, side).into_iter().map(|(p, d)| (cost(p, d), p, d)).filter(|(c, _, _)| *c > 0.0).collect();
    deaths.sort_by(|a, b| b.0.total_cmp(&a.0));
    deaths
        .into_iter()
        .take(COSTLIEST)
        .map(|(_, p, d)| {
            let mut entry = example(p, d);
            entry["map"] = map_name(&p.m.map).into();
            entry["side"] = d.victim_side.as_str().into();
            entry["place"] = d.place.as_deref().unwrap_or("unknown").into();
            entry["situation"] = deaths::situation(d).into();
            if let Some(chance) = swing_of(d, &p.swing).and_then(|e| win_chance(e, Side::from_short(&d.victim_side))) {
                entry["win_chance"] = chance.into();
            }
            entry["what_went_wrong"] = deaths::lessons(d).into_iter().map(Lesson::label).collect::<Vec<_>>().into();
            entry
        })
        .collect()
}

/// How your rounds go by your team's buy, and your buy mistakes. `None`
/// when no match has buys recorded.
pub fn economy(played: &[Played], side: Option<Side>) -> Option<Value> {
    let rounds: Vec<(&Played, economy::RoundBuy)> = played
        .iter()
        .filter_map(|p| Some((p, economy::rounds(p.timeline.as_ref()?, p.me())?)))
        .flat_map(|(p, rounds)| rounds.into_iter().map(move |r| (p, r)))
        .filter(|(_, r)| side.is_none_or(|s| r.side == s))
        .collect();
    if rounds.is_empty() {
        return None;
    }
    let by_buy: Vec<Value> = Buy::ALL
        .into_iter()
        .filter_map(|buy| {
            let mut stats = BuyStats::default();
            rounds.iter().filter(|(_, r)| r.team == buy).for_each(|(_, r)| stats.add(r));
            Some(json!({
                "team_buy": buy.name(),
                "rounds": stats.rounds,
                "won": format!("{:.0}%", stats.win_rate()?),
                "your_adr": stats.adr()?.round(),
            }))
        })
        .collect();
    let mistakes: Vec<Value> = MistakeKind::ALL
        .into_iter()
        .filter_map(|kind| {
            let these: Vec<(&Played, &economy::RoundBuy)> =
                rounds.iter().filter(|(_, r)| r.mistakes.iter().any(|m| m.kind == kind)).map(|(p, r)| (*p, r)).collect();
            (!these.is_empty()).then(|| {
                let mut entry = json!({
                    "mistake": kind.title(),
                    "rounds": these.len(),
                    "advice": kind.advice(),
                    "examples": these.iter().take(2)
                        .map(|(p, r)| json!({ "match": p.number, "round": r.number, "time": "0:00" }))
                        .collect::<Vec<_>>(),
                });
                // Only what the measure counts can be tracked by it.
                if !kind.minor() {
                    entry["measure"] = Measure::BuyMistakes.key().into();
                }
                entry
            })
        })
        .collect();
    Some(json!({ "by_team_buy": by_buy, "your_buy_mistakes": mistakes }))
}

/// Your opening duels and clutches, with what they led to.
pub fn duels(played: &[Played]) -> Value {
    let mut all = Duels::default();
    for p in played {
        if let Some(t) = &p.timeline {
            all += Duels::of(t, p.me());
        }
    }
    let of = |part: u32, whole: u32| (whole > 0).then(|| format!("{part} of {whole} ({})", percent(part as usize, whole as usize)));
    let openings = all.opening_kills + all.opening_deaths;
    let clutches: Vec<String> = all
        .clutches
        .iter()
        .enumerate()
        .filter(|(_, c)| c.played > 0)
        .map(|(i, c)| format!("1v{}: won {} of {}", i + 1, c.won, c.played))
        .collect();
    json!({
        "rounds": all.rounds,
        "opening_duels_taken": of(openings, all.rounds).map(|s| format!("{s} of rounds")),
        "opening_duels_won": of(all.opening_kills, openings),
        "rounds_won_after_your_opening_kill": of(all.won_after_opening_kill, all.opening_kills),
        "rounds_won_after_your_opening_death": of(all.won_after_opening_death, all.opening_deaths),
        "opening_deaths_traded": of(all.opening_deaths_traded, all.opening_deaths),
        "clutches": clutches,
    })
}

/// The places you get the most kills, per map and side.
pub fn where_you_kill(played: &[Played], side: Option<Side>) -> Value {
    let kills = played.iter().filter_map(|p| Some((p, p.timeline.as_ref()?))).flat_map(|(p, t)| {
        t.own(p.me())
            .filter(|own| own.kill && side.is_none_or(|s| own.side == s))
            .filter_map(move |own| Some((p.m.map.as_str(), own.death.killer_place.as_deref()?, own.side.short())))
    });
    tally(kills)
        .into_iter()
        .filter(|(_, n)| *n >= PLACE_DEATHS)
        .take(PLACES)
        .map(|((map, place, side), n)| json!({ "map": map_name(map), "side": side, "place": place, "kills": n }))
        .collect()
}

/// The weapons you kill with and die to, most first.
pub fn weapons(played: &[Played], side: Option<Side>) -> Value {
    let own = |kills: bool| {
        let all = played
            .iter()
            .filter_map(|p| Some((p, p.timeline.as_ref()?)))
            .flat_map(move |(p, t)| t.own(p.me()).filter(move |o| o.kill == kills && side.is_none_or(|s| o.side == s)));
        let all: Vec<&Death> = all.map(|o| o.death).collect();
        let list: Vec<Value> = tally(all.iter().map(|d| d.weapon.as_str()))
            .into_iter()
            .take(WEAPONS)
            .map(|(weapon, n)| json!({ "weapon": weapon, "count": n, "share": percent(n, all.len()) }))
            .collect();
        json!({ "total": all.len(), "by_weapon": list })
    };
    json!({ "your_kills": own(true), "your_deaths": own(false) })
}

/// Your record on each map, most played first.
pub fn maps(played: &[Played]) -> Value {
    tally(played.iter().map(|p| p.m.map.as_str()))
        .into_iter()
        .map(|(map, n)| {
            let here = || played.iter().filter(move |p| p.m.map == map);
            let (t, ct) = side_rounds(here());
            json!({
                "map": map_name(map),
                "matches": n,
                "won": here().filter(|p| p.m.report.result == MatchResult::Win).count(),
                "t_rounds_won": t.win_rate().map(|r| format!("{r:.0}%")),
                "ct_rounds_won": ct.win_rate().map(|r| format!("{r:.0}%")),
            })
        })
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use cs2_analysis::PlayerStats;
    use cs2_analysis::impact::SwingKind;
    use cs2_analysis::timeline::{RoundInfo, RoundPlayer};

    pub const ME: u64 = 1;

    /// A death of mine alone at `place` on CT, 30 m from the nearest teammate.
    pub fn death(round: i32, place: &str) -> Death {
        Death {
            round,
            seconds: 30.0,
            victim: ME,
            victim_side: "CT".into(),
            place: Some(place.into()),
            killer: Some(9),
            killer_place: Some("Palace Interior".into()),
            health: 100,
            alive_team: 5,
            alive_enemies: 5,
            nearest_teammate: Some(30.0 * 52.5),
            victim_saw_seconds: Some(1.0),
            killer_saw_seconds: Some(1.0),
            ..Default::default()
        }
    }

    /// Match `number`, 3 rounds on CT of which the first is won.
    pub fn played(number: usize, map: &str, deaths: Vec<Death>) -> Played {
        let player = |steamid, side: &str| RoundPlayer { steamid, side: side.into(), equipment: 5000, ..Default::default() };
        let rounds = (1..=3)
            .map(|n| RoundInfo {
                number: n,
                winner: if n == 1 { "CT" } else { "T" }.into(),
                players: vec![player(ME, "CT"), player(9, "T")],
                ..Default::default()
            })
            .collect();
        let swing = deaths
            .iter()
            .map(|d| SwingEvent { player: ME, round: d.round, seconds: d.seconds, kind: SwingKind::Death, alive: (5, 5), change: -0.1 * d.round as f32, ..Default::default() })
            .collect();
        Played {
            number,
            m: PlayerMatch {
                match_id: 100 + number as i64,
                map: map.into(),
                tickrate: 64.0,
                rounds: 3,
                played_at: 1000 - number as i64,
                demo_path: String::new(),
                report: PlayerReport {
                    steamid: ME,
                    name: "me".into(),
                    rounds_won: 1,
                    rounds_lost: 2,
                    result: MatchResult::Loss,
                    stats: PlayerStats::default(),
                    metrics: Default::default(),
                    insights: vec![],
                    rank: None,
                    crosshair: None,
                },
            },
            timeline: Some(Timeline { rounds, deaths, ..Default::default() }),
            swing,
        }
    }

    #[test]
    fn a_place_across_matches_is_a_habit_with_its_costliest_rounds_first() {
        let all = [
            played(1, "de_mirage", vec![death(1, "Bombsite A"), death(3, "Bombsite A")]),
            played(2, "de_mirage", vec![death(2, "Bombsite A"), death(1, "Connector")]),
            played(3, "de_nuke", vec![death(2, "Bombsite A")]),
        ];
        let places = where_you_die(&all, None);
        assert_eq!(places.as_array().map(Vec::len), Some(1), "Nuke's A site is another place, one death at Connector no habit");
        assert_eq!((places[0]["place"].as_str(), places[0]["deaths"].as_u64()), (Some("Bombsite A"), Some(3)));
        assert_eq!(places[0]["killed_from"][0], "3 from Palace Interior");
        assert_eq!(places[0]["in_common"][0], "no teammate close enough to trade you: 3 of 3");
        assert_eq!(places[0]["examples"][0], json!({ "match": 1, "round": 3, "time": "0:30" }));
        assert!(places[0]["advice"].is_string(), "the guide's, for CT");
        assert_eq!(where_you_die(&all, Some(Side::T)), json!([]));

        let how = how_you_die(&all, None);
        assert_eq!((how["deaths_counted"].as_u64(), how["ways"][0]["share"].as_str()), (Some(5), Some("100%")));
        assert_eq!(how["ways"][0]["measure"], "lesson:no_trade");
        assert_eq!(costliest_deaths(&all, None)[0]["round"], 3);
    }

    #[test]
    fn deaths_after_the_round_was_decided_are_no_habit() {
        let late = Death { after_round_end: true, ..death(1, "Bombsite A") };
        let all = [played(1, "de_mirage", vec![late.clone(), late.clone(), late])];
        assert_eq!(how_you_die(&all, None)["deaths_counted"], 0);
        assert_eq!(where_you_die(&all, None), json!([]));
    }

    #[test]
    fn only_the_newest_matches_on_a_map_are_read_and_keep_their_numbers() -> Result<()> {
        let store = Store::open_in_memory()?;
        let all: Vec<PlayerMatch> =
            [(1, "de_mirage"), (2, "de_nuke"), (3, "de_mirage"), (4, "de_mirage")].map(|(n, map)| played(n, map, vec![]).m).into();
        let numbers = |played: Vec<Played>| played.iter().map(|p| p.number).collect::<Vec<_>>();
        assert_eq!(numbers(read(&store, &all, |_, m| m.map == "de_mirage")?), [1, 3, 4]);
        assert_eq!(numbers(read(&store, &all, |i, _| i == 1)?), [2]);
        Ok(())
    }

    #[test]
    fn records_add_up_over_matches_and_maps() {
        let all = [played(1, "de_mirage", vec![]), played(2, "de_nuke", vec![]), played(3, "de_nuke", vec![])];
        let r = record(&all);
        assert_eq!((r["lost"].as_u64(), r["ct_rounds_won"].as_str()), (Some(3), Some("3 of 9 (33%)")));
        assert!(r["t_rounds_won"].is_null(), "never played");
        assert_eq!((maps(&all)[0]["map"].as_str(), maps(&all)[0]["matches"].as_u64()), (Some("Nuke"), Some(2)));
    }

    #[test]
    fn moments_that_were_not_played_are_dropped() {
        let all = [played(4, "de_mirage", vec![])];
        let moment = |number, round| Moment { number, round, time: "0:10".into(), why: String::new(), match_id: 0 };
        let mut moments = vec![moment(4, 2), moment(4, 30), moment(5, 1)];
        // A number no match can have doesn't fail the answer: the moment goes.
        let odd = json!({ "match": -1, "round": 99999999999i64, "time": "0:10", "why": "" });
        moments.push(serde_json::from_value(odd).expect("still a moment"));
        assert_eq!((moments[3].number, moments[3].round), (0, 0));
        Moment::settle(&mut moments, &all);
        assert_eq!(moments, [Moment { match_id: 104, ..moment(4, 2) }]);
        // Two matches were saved since: it is the sixth now.
        Moment::renumber(&mut moments, &[110, 109, 108, 107, 106, 104]);
        assert_eq!(moments[0].number, 6);
    }
}
