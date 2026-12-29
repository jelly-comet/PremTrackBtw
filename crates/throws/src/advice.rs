//! What a player could have done better with a smoke: the change of aim that
//! would have landed it where it was meant to go, and the throw that would
//! have hidden them from who shot them. Both are found by trying throws from
//! where the player really was.

use crate::flight::{Kind, Landing};
use crate::ground::Ground;
use crate::release::{DELAY, Technique, Thrower};
use crate::search::Way;
use crate::smoke::{FROM, Filler};
use crate::{Vec3, away, dot, length, sub, wrap};

/// The largest change of aim looked for, in degrees.
pub const TURN: f64 = 4.0;
/// A changed aim has to land this close to the target, in units.
pub const HIT: f64 = 10.0;
/// How far an aim may be off, in degrees, and how far a good throw then lands
/// from its place at most, in units.
pub const NUDGE: f64 = 0.25;
pub const LOOSE: f64 = 40.0;

/// Between the tried aims, in degrees, and how close to the target one lands
/// that is worth a closer look.
const APART: f64 = 0.25;
const CLOSE: f64 = 60.0;

/// A change of aim, in degrees as they look on the screen, and where it lands.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mend {
    pub left: f64,
    pub up: f64,
    pub landing: Landing,
    /// How far the smoke lands from there if the aim is [`NUDGE`] off, at worst.
    pub loose: f64,
    /// The whole aim.
    pub pitch: f64,
    pub yaw: f64,
}

/// `thrower` looking so many degrees further left and up. On the screen, a
/// turn is smaller the steeper they look. Who moves is taken to run where they
/// look, as before.
fn turned(thrower: &Thrower, left: f64, up: f64) -> Thrower {
    let turn = left / thrower.pitch.to_radians().cos().max(0.05);
    let (sin, cos) = turn.to_radians().sin_cos();
    let [x, y, z] = thrower.speed;
    Thrower { speed: [x * cos - y * sin, x * sin + y * cos, z], pitch: thrower.pitch - up, yaw: thrower.yaw + turn, ..*thrower }
}

/// How far off a throw that lands at `at` lands at worst with the aim
/// [`NUDGE`] off to any side, and the landings.
fn nudged(ground: &Ground, thrower: &Thrower, strength: f64, at: Vec3) -> (f64, Vec<Vec3>) {
    let mut worst: f64 = 0.0;
    let mut landings = Vec::new();
    for i in 0..8 {
        let (s, c) = (f64::from(i) * std::f64::consts::FRAC_PI_4).sin_cos();
        // Half as far off too: a bounce can go wrong there alone.
        for by in [NUDGE / 2.0, NUDGE] {
            match ground.throw(&turned(thrower, by * c, by * s), strength, Kind::Smoke) {
                Some(l) => {
                    worst = worst.max(away(l.at, at));
                    landings.push(l.at);
                }
                None => worst = f64::INFINITY,
            }
            if worst > LOOSE {
                return (worst, landings);
            }
        }
    }
    (worst, landings)
}

/// The smallest change of aim that lands a smoke at `target`, from exactly
/// where and how `thrower` threw it, and that still does about that when the
/// aim is a little off. `None` if there is none within [`TURN`].
pub fn mend(ground: &Ground, thrower: &Thrower, strength: f64, target: Vec3) -> Option<Mend> {
    let land = |left: f64, up: f64| {
        let t = turned(thrower, left, up);
        (t.pitch.abs() < 89.0).then(|| ground.throw(&t, strength, Kind::Smoke)).flatten()
    };
    let off = |l: &Option<Landing>| l.map_or(f64::INFINITY, |l| away(l.at, target));
    let n = (TURN / APART) as i32;
    let mut near: Vec<(f64, f64, f64)> = Vec::new();
    for (i, j) in (-n..=n).flat_map(|i| (-n..=n).map(move |j| (i, j))) {
        let (left, up) = (f64::from(i) * APART, f64::from(j) * APART);
        if left.hypot(up) <= TURN {
            let off = off(&land(left, up));
            if off < CLOSE {
                near.push((left, up, off));
            }
        }
    }
    near.sort_by(|a, b| a.0.hypot(a.1).total_cmp(&b.0.hypot(b.1)));
    let mut best: Option<Mend> = None;
    for (left, up, off_here) in near {
        // None of the rest can be a smaller change.
        if best.is_some_and(|b| left.hypot(up) - APART > b.left.hypot(b.up)) {
            break;
        }
        // From there on, ever smaller steps to where it lands closest.
        let (mut at, mut step) = ((left, up, off_here), APART / 2.0);
        while step > 0.005 && at.2 > 1.0 {
            let tries = (-1..=1).flat_map(|i| (-1..=1).map(move |j| (at.0 + f64::from(i) * step, at.1 + f64::from(j) * step)));
            let next = tries.map(|(l, u)| (l, u, off(&land(l, u)))).min_by(|a, b| a.2.total_cmp(&b.2)).expect("nine tries");
            if next.2 < at.2 - 1e-9 { at = next } else { step /= 2.0 }
        }
        let (left, up, off) = at;
        if off > HIT || left.hypot(up) > TURN || best.is_some_and(|b| b.left.hypot(b.up) <= left.hypot(up)) {
            continue;
        }
        let Some(landing) = land(left, up) else { continue };
        let t = turned(thrower, left, up);
        let (loose, _) = nudged(ground, &t, strength, landing.at);
        if loose <= LOOSE && !ground.may_be_shut(&t, strength, Kind::Smoke) {
            best = Some(Mend { left, up, landing, loose, pitch: t.pitch, yaw: t.yaw });
        }
    }
    best
}

/// A place a player was at, and how many ticks before they were shot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Been {
    pub feet: Vec3,
    pub before: i32,
}

/// A throw that would have hidden a player from who shot them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cover {
    /// Which of the places it is thrown from.
    pub from: usize,
    pub way: Way,
    pub pitch: f64,
    pub yaw: f64,
    pub landing: Landing,
    pub loose: f64,
    /// How far along the way from the victim to the killer it lies, 0 to 1.
    pub along: f64,
}

/// The ways tried for a cover: those that need no practice at running up.
pub const WAYS: [Way; 3] = [
    Way { technique: Technique::Stand, strength: 1.0 },
    Way { technique: Technique::Jump, strength: 1.0 },
    Way { technique: Technique::Stand, strength: 0.5 },
];

/// Between the tried aims, in degrees.
const COVER_APART: f64 = 2.0;
/// Tried aims go from almost straight up to a little down.
const PITCHES: (f64, f64) = (-86.0, 20.0);
/// Beside the way to the line, for throws that bounce off a wall.
const BESIDE: f64 = 12.0;
/// Ticks to take the smoke out and aim, before the grenade is on its way.
const AIMING: i32 = 64;
/// The chest under the eye, standing.
const CHEST: f64 = 18.0;
/// Closer to each other than this, a smoke doesn't part two players.
const SHORTEST: f64 = 500.0;
/// The smoke has to lie at least this far from the victim, who would else
/// stand in it, and not behind the killer.
const ROOM: f64 = 200.0;
/// The part of the line a smoke may lie on, from the victim.
const PART: (f64, f64) = (0.3, 0.95);
/// A smoke this far beside the line can't reach it.
const WIDE: f64 = 180.0;

/// The best throw that would have hidden an eye at `victim` from one at
/// `killer`, from the places the victim had `been` at, in time to be there.
/// `None` if they were too close, or there is no throw that forgives a small
/// mistake. That they saw each other is up to the caller.
pub fn cover(ground: &Ground, filler: &mut Filler, victim: Vec3, killer: Vec3, been: &[Been]) -> Option<Cover> {
    let line = sub(killer, victim);
    let far = length(line);
    if far < SHORTEST {
        return None;
    }
    let chest = [victim[0], victim[1], victim[2] - CHEST];
    let flat = |v: Vec3| [v[0], v[1], 0.0];
    // Where on the line something is, if a smoke there could be in the way.
    let along = |at: Vec3| {
        let t = dot(flat(sub(at, victim)), flat(line)) / dot(flat(line), flat(line)).max(1.0);
        let on: Vec3 = std::array::from_fn(|i| victim[i] + line[i] * t);
        let beside = length(flat(sub(at, on)));
        let up = at[2] - on[2];
        ((PART.0..PART.1).contains(&t) && t * far > ROOM && beside < WIDE && (-260.0..60.0).contains(&up)).then_some(t)
    };
    let mut best: Option<(f64, Cover)> = None;
    for (from, b) in been.iter().enumerate() {
        let dip = ground.dip(b.feet);
        // The aims towards any part of the line.
        let to = |t: f64| {
            let to: Vec3 = std::array::from_fn(|i| victim[i] + line[i] * t - b.feet[i]);
            (to[1].atan2(to[0]).to_degrees(), length(flat(to)))
        };
        let ends: Vec<(f64, f64)> = (0..=4).map(|i| to(PART.0 + (PART.1 - PART.0) * f64::from(i) / 4.0)).collect();
        let (middle, wide) = if ends.iter().any(|e| e.1 < 200.0) {
            (ends[2].0, 90.0)
        } else {
            let turns = || ends.iter().map(|e| wrap(e.0 - ends[2].0));
            let (lo, hi) = (turns().fold(0.0, f64::min), turns().fold(0.0, f64::max));
            (ends[2].0 + (lo + hi) / 2.0, (hi - lo) / 2.0 + BESIDE)
        };
        for way in WAYS {
            // Without a jump is better, and with one button.
            let jumps = if way.technique == Technique::Stand { 0.0 } else { 6.0 };
            let both = if way.strength == 1.0 { 0.0 } else { 3.0 };
            let there = |ticks: u32| AIMING + (DELAY * 64.0).ceil() as i32 + ticks as i32 + FROM;
            let mut pitch = PITCHES.0;
            while pitch <= PITCHES.1 {
                let apart = COVER_APART / pitch.to_radians().cos().max(0.2);
                let n = (wide / apart).ceil() as i32;
                for i in -n..=n {
                    let yaw = middle + f64::from(i) * apart;
                    let thrower = way.technique.thrower(b.feet, dip, pitch, yaw);
                    // Not on to the end if it comes too late, or can't be the best any more.
                    let most = best.as_ref().map_or(f64::INFINITY, |b| b.0 + 1e-6);
                    let worth = |ticks: u32, bounces: u32| there(ticks) <= b.before && f64::from(ticks) / 64.0 * 3.0 + f64::from(bounces) * 2.0 + jumps + both < most;
                    let Some(landing) = ground.throw_while(&thrower, way.strength, Kind::Smoke, worth) else { continue };
                    if there(landing.ticks) > b.before {
                        continue;
                    }
                    let Some(t) = along(landing.at) else { continue };
                    // Better in the middle or nearer the killer, soon, and without a jump.
                    let cost = 60.0 * (0.6 - t).max(0.0)
                        + 60.0 * (t - 0.85).max(0.0)
                        + f64::from(landing.ticks) / 64.0 * 3.0
                        + jumps
                        + both
                        + f64::from(landing.bounces) * 2.0;
                    if best.as_ref().is_some_and(|b| b.0 <= cost) {
                        continue;
                    }
                    let mut hides = |at: Vec3| {
                        let cloud = ground.fill(filler, at);
                        cloud.blocks(killer, victim) && cloud.blocks(killer, chest) && !cloud.holds(victim)
                    };
                    if !hides(landing.at) {
                        continue;
                    }
                    let (loose, landings) = nudged(ground, &thrower, way.strength, landing.at);
                    if loose > LOOSE {
                        continue;
                    }
                    let cost = cost + loose / 4.0;
                    if best.as_ref().is_some_and(|b| b.0 <= cost) || !landings.into_iter().all(&mut hides) || ground.may_be_shut(&thrower, way.strength, Kind::Smoke) {
                        continue;
                    }
                    best = Some((cost, Cover { from, way, pitch, yaw: wrap(yaw), landing, loose, along: t }));
                }
                pitch += COVER_APART;
            }
        }
    }
    best.map(|b| b.1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::flight;
    use crate::smoke;
    use crate::solid::tests::cube;
    use crate::solid::{Builder, Half, Tree};

    /// A floor below 0 and, if asked for, a window all across at y = 300.
    fn field(window: bool) -> Ground {
        let floor = |half: Half| {
            let mut b = Builder::new(half);
            cube(&mut b, [-3000.0, -3000.0, -50.0], [3000.0, 3000.0, 0.0], 1);
            b
        };
        let mut shut = Builder::new(flight::HALF);
        if window {
            cube(&mut shut, [-3000.0, 300.0, 0.0], [3000.0, 301.0, 2000.0], 2);
        }
        let shut: Tree = shut.build();
        Ground::of(floor(flight::HALF).build(), shut, floor(smoke::HALF).build())
    }

    fn standing(pitch: f64, yaw: f64) -> Thrower {
        Technique::Stand.thrower([0.0, 0.0, 0.03], 0.0, pitch, yaw)
    }

    #[test]
    fn finds_back_the_aim_of_a_throw() {
        let ground = field(false);
        let target = ground.throw(&standing(-20.0, 91.5), 1.0, Kind::Smoke).unwrap().at;
        let missed = standing(-19.0, 90.0);
        let mend = mend(&ground, &missed, 1.0, target).expect("the aim that landed there");
        assert!(away(mend.landing.at, target) <= HIT);
        // On the screen a turn is smaller than in yaw. Landing within 10 units
        // leaves some room.
        assert!((mend.left - 1.5 * 19f64.to_radians().cos()).abs() < 0.4, "{mend:?}");
        assert!((0.0..1.1).contains(&mend.up), "the smallest change that does: {mend:?}");
        assert!(mend.loose <= LOOSE);
    }

    #[test]
    fn no_small_change_reaches_a_place_far_away() {
        let ground = field(false);
        let target = ground.throw(&standing(-20.0, 100.0), 1.0, Kind::Smoke).unwrap().at;
        assert_eq!(mend(&ground, &standing(-20.0, 90.0), 1.0, target), None);
    }

    #[test]
    fn a_window_may_be_whole() {
        let throw = standing(-20.0, 90.0);
        assert!(field(true).may_be_shut(&throw, 1.0, Kind::Smoke));
        assert!(!field(false).may_be_shut(&throw, 1.0, Kind::Smoke));
        assert!(!field(true).may_be_shut(&standing(-20.0, 270.0), 1.0, Kind::Smoke), "thrown the other way");
    }

    #[test]
    fn a_cover_hides_the_victim_and_comes_in_time() {
        let ground = field(false);
        let mut filler = Filler::default();
        let (victim, killer) = ([0.0, 0.0, 64.0], [0.0, 1200.0, 64.0]);
        let been = |before| [Been { feet: [100.0, -100.0, 0.03], before }];
        let c = cover(&ground, &mut filler, victim, killer, &been(1000)).expect("open ground");
        let cloud = ground.fill(&mut filler, c.landing.at);
        assert!(cloud.blocks(killer, victim) && !cloud.holds(victim));
        assert!(PART.0 <= c.along && c.along <= PART.1 && c.loose <= LOOSE);
        assert_eq!(cover(&ground, &mut filler, victim, killer, &been(100)), None, "too late to bloom");
        assert_eq!(cover(&ground, &mut filler, victim, [0.0, 400.0, 64.0], &been(1000)), None, "too close");
    }
}
