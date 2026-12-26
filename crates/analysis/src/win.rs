//! The win chance through a round, and the moment the round was lost.
//!
//! An [`Engine`] scores one moment of a round. [`Curve`] asks it all through
//! the round and finds where the losing side let it go. Everything but the
//! number itself is here, so another engine only has to answer
//! [`Engine::t_chance`], and [`engine`] has to return it.

use std::sync::LazyLock;

use cs2_engine::Snapshot;

use crate::impact::t_win_probability;
use crate::replay::{BombAction, Frame, Replay, Side};

/// Something that says how likely the T side is to win from a moment on.
pub trait Engine: Send + Sync {
    /// What the number goes by, for the player: "players alive and the bomb".
    fn basis(&self) -> &str;

    /// The chance, from 0 to 1, that the T side wins the round as it stands
    /// at `tick`. Must use nothing that happens after it.
    fn t_chance(&self, replay: &Replay, tick: i32) -> f64;
}

/// The engine the app shows.
pub fn engine() -> &'static dyn Engine {
    static TRAINED: LazyLock<Trained> = LazyLock::new(|| Trained(cs2_engine::Engine::load()));
    &*TRAINED
}

/// The frame shown at `tick`.
fn frame(replay: &Replay, tick: i32) -> Option<&Frame> {
    replay.frames.get(replay.frames.partition_point(|f| f.tick <= tick).saturating_sub(1))
}

/// The engine trained on CS:GO and CS2 matches, in `crates/engine`.
struct Trained(cs2_engine::Engine);

impl Engine for Trained {
    fn basis(&self) -> &str {
        "health, gear, the clock, the bomb and where everyone is, learned from CS:GO and CS2 matches"
    }

    fn t_chance(&self, replay: &Replay, tick: i32) -> f64 {
        snapshot(replay, tick).map_or(0.5, |now| self.0.t_chance(&now).into())
    }
}

/// The round at `tick`, as the trained engine takes it.
pub fn snapshot(replay: &Replay, tick: i32) -> Option<Snapshot> {
    let now = frame(replay, tick)?;
    let up = |areas: &[crate::replay::Area]| areas.iter().filter(|a| a.start <= tick && tick <= a.end).map(|a| [a.x, a.y, a.z]).collect();
    let planted = replay.bomb.iter().find(|b| b.action == BombAction::Planted && b.tick <= tick);
    let bomb = match planted {
        Some(b) => cs2_engine::Bomb::Planted { at: [b.x, b.y, b.z], seconds: (tick - b.tick) as f32 / replay.tickrate },
        None if now.states.iter().any(|s| s.gear.bomb) => cs2_engine::Bomb::Carried,
        // It lies where the last player to carry it stood then.
        None => {
            let before = replay.frames[..replay.frames.partition_point(|f| f.tick <= tick)].iter().rev();
            let last = before.flat_map(|f| &f.states).find(|s| s.gear.bomb);
            last.map_or(cs2_engine::Bomb::Carried, |s| cs2_engine::Bomb::Dropped { at: [s.x, s.y, s.z] })
        }
    };
    let players = now.states.iter().map(|s| cs2_engine::Player {
        side: match replay.players[usize::from(s.player)].side {
            Side::T => cs2_engine::Side::T,
            Side::Ct => cs2_engine::Side::Ct,
        },
        health: s.health as f32,
        armor: s.gear.armor.into(),
        helmet: s.gear.helmet,
        kit: s.gear.kit,
        equipment: s.gear.equipment.into(),
        primary: s.gear.primary,
        smoke: s.gear.smokes,
        flash: s.gear.flashes,
        he: s.gear.hes,
        fire: s.gear.fires,
        bomb: s.gear.bomb,
        blinded: s.blinded,
        scoped: s.gear.scoped,
        defusing: s.gear.defusing,
        at: [s.x, s.y, s.z],
        yaw: s.yaw,
        velocity: s.gear.velocity,
    });
    Some(Snapshot {
        map: replay.map.clone(),
        seconds: (tick - replay.live_tick) as f32 / replay.tickrate,
        bomb,
        smokes: up(&replay.smokes),
        fires: up(&replay.fires),
        players: players.collect(),
    })
}

/// The formula behind the impact rating: only who is alive and the bomb.
pub struct Formula;

impl Engine for Formula {
    fn basis(&self) -> &str {
        "players alive and the bomb"
    }

    fn t_chance(&self, replay: &Replay, tick: i32) -> f64 {
        let Some(frame) = frame(replay, tick) else { return 0.5 };
        let alive = |side: Side| frame.states.iter().filter(|s| replay.players[usize::from(s.player)].side == side).count() as u32;
        let planted = replay.bomb.iter().any(|b| b.action == BombAction::Planted && b.tick <= tick);
        t_win_probability(alive(Side::T), alive(Side::Ct), planted)
    }
}

/// How often the engine is asked, in seconds.
const STEP_SECONDS: f32 = 0.25;
/// A fall counts as one when it happens within this long.
const FALL_SECONDS: f32 = 3.0;
/// From here on a side's chance is as good as even: a round of five against
/// five starts there, for either side.
const EVEN: f64 = 0.48;
/// A side below this had as good as lost already: a later fall isn't where
/// the round went.
const STILL_IN_IT: f64 = 0.4;
/// Unless they only slid until then: a fall smaller than this isn't a moment.
const SMALL_FALL: f64 = 0.15;

/// Where the losing side's chance went.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lost {
    /// The side that lost the round.
    pub side: Side,
    /// The steepest point of the fall.
    pub tick: i32,
    /// The fall's first and last tick, and the side's chance at them.
    pub from: i32,
    pub to: i32,
    pub before: f64,
    pub after: f64,
    /// They had an even chance or better before it, and never again after.
    /// When not, they never had one, and this is their biggest fall.
    pub had_even: bool,
}

/// The T side's win chance through a round.
#[derive(Debug, Clone, Default)]
pub struct Curve {
    /// `(tick, chance)` in tick order, from the round going live until it is
    /// decided. The last one is the result, 0 or 1, when that is known.
    pub points: Vec<(i32, f64)>,
    /// `None` when it isn't known who won.
    pub lost: Option<Lost>,
}

impl Curve {
    pub fn of(replay: &Replay, engine: &dyn Engine) -> Curve {
        let step = ((STEP_SECONDS * replay.tickrate) as i32).max(1);
        let end = replay.end_tick.clamp(replay.first_tick, replay.last_tick);
        // The result takes the end tick.
        let mut points: Vec<(i32, f64)> = (replay.first_tick..end)
            .step_by(step as usize)
            .map(|tick| (tick, engine.t_chance(replay, tick).clamp(0.0, 1.0)))
            .collect();
        points.push((end, match replay.winner {
            Some(Side::T) => 1.0,
            Some(Side::Ct) => 0.0,
            None => engine.t_chance(replay, end).clamp(0.0, 1.0),
        }));
        let lost = replay.winner.and_then(|winner| lost(&points, winner.other(), (FALL_SECONDS * replay.tickrate) as i32));
        Curve { points, lost }
    }

    /// The T side's chance at `tick`, between the two nearest points.
    pub fn at(&self, tick: f64) -> f64 {
        let i = self.points.partition_point(|p| f64::from(p.0) <= tick);
        match (i.checked_sub(1).map(|i| self.points[i]), self.points.get(i)) {
            (Some(a), Some(b)) => a.1 + (b.1 - a.1) * (tick - f64::from(a.0)) / f64::from(b.0 - a.0),
            (Some(a), None) => a.1,
            (None, Some(b)) => b.1,
            (None, None) => 0.5,
        }
    }
}

/// Where `side`, who lost, let the round go: their biggest fall since they
/// last had an even chance, while they were still in it.
fn lost(points: &[(i32, f64)], side: Side, within: i32) -> Option<Lost> {
    let chance = |i: usize| if side == Side::T { points[i].1 } else { 1.0 - points[i].1 };
    let even = (0..points.len()).rev().find(|&i| chance(i) >= EVEN);
    // The lowest point soon after `i`.
    let low = |i: usize| {
        (i + 1..points.len()).take_while(|&k| points[k].0 - points[i].0 <= within).min_by(|&a, &b| chance(a).total_cmp(&chance(b)))
    };
    let fall = |f: &(usize, usize)| chance(f.0) - chance(f.1);
    let biggest = |least: f64| {
        let falls = (even.unwrap_or(0)..points.len()).filter(|&i| chance(i) >= least).filter_map(|i| Some((i, low(i)?)));
        falls.max_by(|a, b| fall(a).total_cmp(&fall(b)))
    };
    let in_it = even.and_then(|_| biggest(STILL_IN_IT)).filter(|f| fall(f) >= SMALL_FALL);
    let (mut from, to) = in_it.or_else(|| biggest(0.0))?;
    // Leave out what came before the fall began.
    while from + 1 < to && chance(from + 1) >= chance(from) {
        from += 1;
    }
    if chance(from) <= chance(to) {
        return None;
    }
    let steepest = (from + 1..=to).max_by(|&a, &b| (chance(a - 1) - chance(a)).total_cmp(&(chance(b - 1) - chance(b))))?;
    Some(Lost {
        side,
        tick: points[steepest].0,
        from: points[from].0,
        to: points[to].0,
        before: chance(from),
        after: chance(to),
        had_even: even.is_some(),
    })
}

/// What happened in the fall, with the players called what `name` says:
/// "CT2 killed T4, bomb planted". Empty when nothing did.
pub fn what_happened(replay: &Replay, lost: &Lost, name: impl Fn(u8) -> String) -> String {
    // What came after the last frame before the fall wasn't seen until it.
    let seen = replay.frames.partition_point(|f| f.tick <= lost.from).checked_sub(1).map_or(lost.from, |i| replay.frames[i].tick);
    let during = |tick: i32| tick > seen && tick <= lost.to;
    let mut events: Vec<(i32, String)> = Vec::new();
    for k in replay.kills.iter().filter(|k| during(k.tick) && replay.players[usize::from(k.victim)].side == lost.side) {
        let what = match k.killer.filter(|killer| *killer != k.victim) {
            Some(killer) => format!("{} killed {}", name(killer), name(k.victim)),
            None => format!("{} died", name(k.victim)),
        };
        events.push((k.tick, what));
    }
    for b in replay.bomb.iter().filter(|b| during(b.tick)) {
        match (b.action, lost.side) {
            (BombAction::Planted, Side::Ct) => events.push((b.tick, "the bomb was planted".into())),
            (BombAction::Defused, Side::T) => events.push((b.tick, "the bomb was defused".into())),
            _ => {}
        }
    }
    events.sort_by_key(|e| e.0);
    events.into_iter().map(|e| e.1).collect::<Vec<_>>().join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replay::{Bomb, Frame, Kill, Player, State};

    /// Two against two for 40 s at 64 ticks a second; `deaths` are of player
    /// (0 and 1 are T, 2 and 3 CT) at second.
    fn replay(winner: Side, deaths: &[(u8, i32)], plant: Option<i32>) -> Replay {
        let players = (0..4u8).map(|i| Player { steamid: u64::from(i) + 1, name: format!("p{i}"), side: if i < 2 { Side::T } else { Side::Ct } });
        let state = |player: u8| State { player, x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, health: 100, blinded: false, weapon: None, gear: Default::default() };
        let frames = (0..=43 * 32).map(|i| {
            let tick = i * 2;
            let alive = (0..4).filter(|p| !deaths.iter().any(|(who, at)| who == p && tick >= at * 64));
            Frame { tick, states: alive.map(state).collect() }
        });
        let kill = |&(victim, at): &(u8, i32)| Kill {
            tick: at * 64,
            killer: Some(if victim < 2 { 2 } else { 0 }),
            victim,
            weapon: "ak47".into(),
            headshot: false,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        };
        Replay {
            map: "de_test".into(),
            tickrate: 64.0,
            round: 1,
            live_tick: 0,
            timers: Default::default(),
            first_tick: 0,
            last_tick: 43 * 64,
            end_tick: 40 * 64,
            winner: Some(winner),
            players: players.collect(),
            frames: frames.collect(),
            shots: vec![],
            kills: deaths.iter().map(kill).collect(),
            grenades: vec![],
            smokes: vec![],
            fires: vec![],
            bomb: plant.map(|at| Bomb { tick: at * 64, action: BombAction::Planted, x: 0.0, y: 0.0, z: 0.0 }).into_iter().collect(),
        }
    }

    /// An engine that reads its answers from a list of `(second, chance)`.
    struct Script(Vec<(i32, f64)>);

    impl Engine for Script {
        fn basis(&self) -> &str {
            "a script"
        }
        fn t_chance(&self, _: &Replay, tick: i32) -> f64 {
            self.0.iter().rev().find(|(at, _)| at * 64 <= tick).map_or(0.5, |p| p.1)
        }
    }

    #[test]
    fn the_curve_follows_the_engine_and_ends_with_the_result() {
        let r = replay(Side::Ct, &[(2, 10), (0, 20), (1, 30)], None);
        let curve = Curve::of(&r, &Formula);
        assert!((curve.at(0.0) - t_win_probability(2, 2, false)).abs() < 1e-9);
        assert!((curve.at(15.0 * 64.0) - t_win_probability(2, 1, false)).abs() < 1e-9);
        assert_eq!(curve.at(40.0 * 64.0), 0.0);
        assert_eq!(curve.at(1e9), 0.0, "after the round it stays at the result");
        assert_eq!(curve.at(-5.0), curve.points[0].1);
        assert!(curve.points.windows(2).all(|w| w[0].0 < w[1].0));
    }

    #[test]
    fn the_round_is_lost_at_the_last_fall_from_even() {
        // Ahead after the first kill, one against one after the second.
        let r = replay(Side::Ct, &[(2, 10), (0, 20), (1, 30)], None);
        let lost = Curve::of(&r, &Formula).lost.expect("CT won");
        assert_eq!((lost.side, lost.had_even), (Side::T, true));
        assert_eq!(lost.tick, 30 * 64);
        assert_eq!(what_happened(&r, &lost, |p| format!("P{p}")), "P2 killed P1");
        assert_eq!((lost.before, lost.after), (t_win_probability(1, 1, false), 0.0));
    }

    #[test]
    fn a_lead_won_back_is_not_where_it_was_lost() {
        let r = replay(Side::Ct, &[], None);
        let curve = Curve::of(&r, &Script(vec![(0, 0.9), (5, 0.3), (10, 0.6), (20, 0.25)]));
        let lost = curve.lost.expect("CT won");
        assert_eq!((lost.tick, lost.before, lost.after), (20 * 64, 0.6, 0.25));
    }

    #[test]
    fn drifting_past_even_is_not_the_moment_but_the_fall_after_it_is() {
        let r = replay(Side::Ct, &[], None);
        let curve = Curve::of(&r, &Script(vec![(0, 0.505), (5, 0.47), (15, 0.2), (30, 0.01)]));
        assert_eq!(curve.lost.map(|l| l.tick), Some(15 * 64));
        // Down to 35% and only then lower: the round went at the first fall.
        let curve = Curve::of(&r, &Script(vec![(0, 0.6), (5, 0.35), (15, 0.0)]));
        assert_eq!(curve.lost.map(|l| l.tick), Some(5 * 64));
    }

    #[test]
    fn after_a_slow_slide_the_moment_is_the_real_fall() {
        let r = replay(Side::Ct, &[], None);
        let curve = Curve::of(&r, &Script(vec![(0, 0.5), (5, 0.42), (10, 0.38), (20, 0.1)]));
        assert_eq!(curve.lost.map(|l| (l.tick, l.had_even)), Some((20 * 64, true)));
    }

    #[test]
    fn a_side_that_never_had_an_even_chance_says_so() {
        let r = replay(Side::Ct, &[], None);
        let lost = Curve::of(&r, &Script(vec![(0, 0.3), (10, 0.05)])).lost.expect("CT won");
        assert_eq!((lost.had_even, lost.tick), (false, 10 * 64));
    }

    #[test]
    fn losing_from_ahead_at_the_very_end_is_found_too() {
        let r = replay(Side::T, &[], None);
        let lost = Curve::of(&r, &Script(vec![(0, 0.2)])).lost.expect("T won");
        assert_eq!((lost.side, lost.tick, lost.after), (Side::Ct, 40 * 64, 0.0));
    }

    #[test]
    fn without_a_winner_nothing_was_lost() {
        let r = Replay { winner: None, ..replay(Side::T, &[(2, 10)], None) };
        let curve = Curve::of(&r, &Formula);
        assert!(curve.lost.is_none());
        assert!(curve.points.last().is_some_and(|p| p.1 > 0.5 && p.1 < 1.0));
    }

    #[test]
    fn a_plant_moves_the_formula() {
        let curve = Curve::of(&replay(Side::T, &[], Some(20)), &Formula);
        assert!(curve.at(25.0 * 64.0) > curve.at(10.0 * 64.0));
    }

    #[test]
    fn the_trained_engine_sees_the_round_as_it_is_at_the_tick() {
        let mut r = replay(Side::T, &[(2, 10)], Some(20));
        // Player 1 carries the bomb and drops it after 5 s, at x 7.
        for f in &mut r.frames {
            let carrier = f.states.iter_mut().find(|s| s.player == 1).expect("alive all round");
            (carrier.x, carrier.gear.bomb) = if f.tick <= 5 * 64 { (7.0, true) } else { (50.0, false) };
        }
        r.smokes.push(crate::replay::Area { start: 12 * 64, end: 30 * 64, x: 1.0, y: 2.0, z: 3.0, side: None });
        let at = |seconds: i32| snapshot(&r, seconds * 64).expect("a frame");
        assert_eq!(at(3).bomb, cs2_engine::Bomb::Carried);
        assert_eq!(at(8).bomb, cs2_engine::Bomb::Dropped { at: [7.0, 0.0, 0.0] });
        assert_eq!(at(25).bomb, cs2_engine::Bomb::Planted { at: [0.0; 3], seconds: 5.0 });
        assert_eq!((at(8).players.len(), at(11).players.len()), (4, 3));
        assert_eq!((at(11).smokes.len(), at(12).smokes.len(), at(31).smokes.len()), (0, 1, 0), "only smokes that are up");
        assert_eq!(at(8).seconds, 8.0);
        let t = engine().t_chance(&r, 25 * 64);
        assert!(t > 0.0 && t < 1.0);
    }
}
