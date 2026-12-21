//! What happened in one round besides the kills: who was where and when,
//! where grenades were thrown from and landed, who was flashed and hurt.
//! Read from the demo when a round is explained; the match's timeline
//! already has the deaths.

use std::collections::HashMap;

use anyhow::{Context, Result};
use awpy::EventDatasetSelection;

use crate::engagements::{self, Frame};
use crate::replay::{Demo, GrenadeKind};
use crate::timeline::dealt;

/// Being somewhere for less than this is passing through.
const STAY_SECONDS: f32 = 1.5;
/// Damage between the same two players this close together is one fight.
const FIGHT_SECONDS: f32 = 3.0;
/// How finely places are looked up by position, in game units, and how many
/// position samples are skipped between two that are used for it.
const CELL: f32 = 100.0;
const PLACE_SAMPLES: usize = 16;

/// A place a player stayed at.
#[derive(Debug, Clone, PartialEq)]
pub struct Stay {
    /// Seconds into the round they got there.
    pub seconds: f32,
    pub place: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Throw {
    /// Seconds into the round it was thrown.
    pub seconds: f32,
    pub kind: GrenadeKind,
    pub thrower: u64,
    /// By the map's names: `None` where no player ever stood nearby.
    pub from: Option<String>,
    pub to: Option<String>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Flashed {
    pub seconds: f32,
    pub by: u64,
    pub who: u64,
    /// How long they were blinded.
    pub duration: f32,
}

/// The damage one player did to another in one fight.
#[derive(Debug, Clone, PartialEq)]
pub struct Hurt {
    /// When the fight's first hit landed, and its last.
    pub seconds: f32,
    pub last: f32,
    pub by: u64,
    pub who: u64,
    pub damage: i32,
    pub weapon: String,
}

/// One round's story. Times are seconds into the round, as in the timeline.
pub struct Story {
    tickrate: f32,
    live_tick: i32,
    /// The round's position samples, in tick order.
    frames: Vec<Frame>,
    places: Vec<String>,
    pub throws: Vec<Throw>,
    pub flashed: Vec<Flashed>,
    pub hurt: Vec<Hurt>,
}

/// Where someone was at a moment.
#[derive(Debug, Clone, PartialEq)]
pub struct Whereabouts {
    pub steamid: u64,
    /// 2 for T, 3 for CT, as the game counts.
    pub team: i64,
    pub place: String,
    pub position: [f32; 3],
}

/// Place names by position, from where players stood during the match.
struct PlaceMap(HashMap<Cell, Vec<([f32; 3], u16)>>);

type Cell = (i32, i32, i32);

impl PlaceMap {
    fn cell(p: [f32; 3]) -> Cell {
        let c = |v: f32| (v / CELL).floor() as i32;
        (c(p[0]), c(p[1]), c(p[2]))
    }

    fn of(frames: &[Frame]) -> PlaceMap {
        let mut cells: HashMap<_, Vec<([f32; 3], u16)>> = HashMap::new();
        for pawn in frames.iter().step_by(PLACE_SAMPLES).flat_map(|f| &f.pawns).filter(|p| p.alive && p.place != 0) {
            let here = cells.entry(Self::cell(pawn.eye)).or_default();
            // One sample per place and cell is enough to name it.
            if !here.iter().any(|(_, place)| *place == pawn.place) {
                here.push((pawn.eye, pawn.place));
            }
        }
        PlaceMap(cells)
    }

    /// The place of the nearest known position, looking one cell around.
    fn at(&self, p: [f32; 3]) -> Option<u16> {
        let (x, y, z) = Self::cell(p);
        let around = (-1..=1).flat_map(|dx| (-1..=1).flat_map(move |dy| (-1..=1).map(move |dz| (x + dx, y + dy, z + dz))));
        around
            .filter_map(|cell| self.0.get(&cell))
            .flatten()
            .map(|(q, place)| ((0..3).map(|i| (p[i] - q[i]).powi(2)).sum::<f32>(), *place))
            .min_by(|a, b| a.0.total_cmp(&b.0))
            .map(|(_, place)| place)
    }
}

/// Read the story of round `round` of `demo`, from 1, not counting a knife round.
pub fn read(demo: &Demo, round: i32) -> Result<Story> {
    let parser = demo.parser();
    let (replay, positions, events) = std::thread::scope(|scope| {
        let positions = scope.spawn(|| engagements::frames(parser));
        let events = scope.spawn(|| {
            let selection = EventDatasetSelection { damages: true, blinds: true, ..Default::default() };
            parser.event_datasets_selected(selection)
        });
        let replay = demo.round(round);
        let join = |name: &str| anyhow::anyhow!("reading {name} panicked");
        anyhow::Ok((
            replay?,
            positions.join().map_err(|_| join("positions"))?.context("reading positions")?,
            events.join().map_err(|_| join("events"))?.context("reading events")?,
        ))
    })?;
    let (mut frames, places) = positions;
    let map = PlaceMap::of(&frames);
    frames.retain(|f| f.tick >= replay.first_tick && f.tick <= replay.last_tick);
    let seconds = |tick: i32| replay.seconds_at(f64::from(tick)) as f32;
    let place_at = |p: &(i32, f32, f32, f32)| Some(places[usize::from(map.at([p.1, p.2, p.3])?)].clone());

    let throws = replay
        .grenades
        .iter()
        .filter_map(|g| {
            let (first, last) = (g.path.first()?, g.path.last()?);
            Some(Throw {
                seconds: seconds(first.0),
                kind: g.kind,
                thrower: replay.players.get(usize::from(g.thrower?))?.steamid,
                from: place_at(first),
                to: place_at(last),
            })
        })
        .filter(|t| t.seconds >= 0.0)
        .collect();
    let in_round = |tick: i32| tick >= replay.first_tick && tick <= replay.last_tick;
    let flashed = events
        .blinds
        .iter()
        .filter(|b| in_round(b.tick))
        .filter_map(|b| Some(Flashed { seconds: seconds(b.tick), by: b.attacker_steamid?, who: b.victim_steamid?, duration: b.duration }))
        .collect();
    let mut hurt: Vec<Hurt> = Vec::new();
    for d in events.damages.iter().filter(|d| in_round(d.tick)) {
        let (Some(by), Some(who)) = (d.attacker_steamid, d.victim_steamid) else { continue };
        let at = seconds(d.tick);
        let same = |h: &&mut Hurt| h.by == by && h.who == who && h.weapon == d.weapon && at - h.seconds <= FIGHT_SECONDS;
        match hurt.iter_mut().rev().find(same) {
            Some(fight) => {
                fight.damage += dealt(d);
                fight.last = at;
            }
            None => hurt.push(Hurt { seconds: at, last: at, by, who, damage: dealt(d), weapon: d.weapon.clone() }),
        }
    }
    Ok(Story { tickrate: replay.tickrate, live_tick: replay.live_tick, frames, places, throws, flashed, hurt })
}

impl Story {
    fn seconds(&self, tick: i32) -> f32 {
        (tick - self.live_tick) as f32 / self.tickrate
    }

    /// Where every living player was, `seconds` into the round.
    pub fn everyone_at(&self, seconds: f32) -> Vec<Whereabouts> {
        let tick = self.live_tick + (seconds * self.tickrate).round() as i32;
        let i = self.frames.partition_point(|f| f.tick <= tick).saturating_sub(1);
        let Some(frame) = self.frames.get(i) else { return Vec::new() };
        frame
            .pawns
            .iter()
            .filter(|p| p.alive)
            .map(|p| Whereabouts {
                steamid: p.steamid,
                team: p.team,
                place: self.places[usize::from(p.place)].clone(),
                position: p.eye,
            })
            .collect()
    }

    /// The places `steamid` stayed at, in order, until they died.
    pub fn path(&self, steamid: u64) -> Vec<Stay> {
        // Every place they were in, however briefly, with when they left it.
        let mut visits: Vec<(f32, f32, u16)> = Vec::new();
        for f in &self.frames {
            let Some(p) = f.pawns.iter().find(|p| p.steamid == steamid && p.alive && p.place != 0) else { continue };
            let now = self.seconds(f.tick);
            match visits.last_mut() {
                Some((_, end, place)) if *place == p.place => *end = now,
                _ => visits.push((now, now, p.place)),
            }
        }
        let last = visits.len().saturating_sub(1);
        let mut out: Vec<Stay> = Vec::new();
        for (i, (from, to, place)) in visits.into_iter().enumerate() {
            // Where they ended up counts however short it was: they died there.
            if to - from < STAY_SECONDS && i != last {
                continue;
            }
            let place = &self.places[usize::from(place)];
            if out.last().is_none_or(|s| s.place != *place) {
                out.push(Stay { seconds: from, place: place.clone() });
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engagements::Pawn;

    fn pawn(place: u16, x: f32, alive: bool) -> Pawn {
        Pawn { steamid: 1, team: 2, alive, eye: [x, 0.0, 0.0], chest: [x, 0.0, 0.0], pitch: 0.0, yaw: 0.0, place }
    }

    /// One second a frame, from second 0.
    fn story(pawns: &[Pawn]) -> Story {
        Story {
            tickrate: 64.0,
            live_tick: 640,
            frames: pawns.iter().enumerate().map(|(i, p)| Frame { tick: 640 + 64 * i as i32, pawns: vec![*p] }).collect(),
            places: vec![String::new(), "Mid".into(), "Connector".into(), "Jungle".into()],
            throws: vec![],
            flashed: vec![],
            hurt: vec![],
        }
    }

    #[test]
    fn a_path_leaves_out_places_only_passed_through() {
        let places = [1, 1, 1, 2, 1, 1, 1, 3, 3, 3, 2];
        let s = story(&places.map(|p| pawn(p, 0.0, true)));
        let path: Vec<(f32, String)> = s.path(1).into_iter().map(|s| (s.seconds, s.place)).collect();
        // Back in Mid after a step into Connector is still Mid; the end counts.
        assert_eq!(path, [(0.0, "Mid".into()), (7.0, "Jungle".into()), (10.0, "Connector".into())]);
        assert!(s.path(2).is_empty());
    }

    #[test]
    fn whereabouts_leave_the_dead_out() {
        let s = story(&[pawn(1, 0.0, true), pawn(2, 5.0, true), pawn(2, 5.0, false)]);
        assert_eq!(s.everyone_at(1.4)[0].place, "Connector");
        assert!(s.everyone_at(2.0).is_empty());
    }

    #[test]
    fn places_are_named_by_the_nearest_position() {
        let frames: Vec<Frame> = [(1, 0.0), (2, 250.0)]
            .into_iter()
            .flat_map(|(place, x)| std::iter::repeat_n(Frame { tick: 0, pawns: vec![pawn(place, x, true)] }, PLACE_SAMPLES))
            .collect();
        let map = PlaceMap::of(&frames);
        assert_eq!((map.at([40.0, 0.0, 0.0]), map.at([190.0, 0.0, 0.0])), (Some(1), Some(2)));
        assert_eq!(map.at([5000.0, 0.0, 0.0]), None);
    }
}
