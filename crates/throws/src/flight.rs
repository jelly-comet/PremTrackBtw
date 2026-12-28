//! How a thrown grenade flies, tick by tick, as measured in demos.

use crate::solid::{Hit, Tree};
use crate::world::Part;
use crate::{Vec3, dot, length};

/// Half the size of the box a grenade collides as.
pub const HALF: [f64; 3] = [2.0; 3];
pub const TICK: f64 = 1.0 / 64.0;
/// Units per second, each second.
pub const GRAVITY: f64 = 320.0;
/// The share of its speed a grenade keeps when it bounces.
pub const KEPT: f64 = 0.45;
/// How far from a surface the game stops what hits it.
pub const GAP: f64 = 1.0 / 32.0;
/// A surface less steep than this is ground: its normal's upward part.
pub const GROUND: f64 = 0.7;

/// Whether a surface stops grenades, going by what the game says a grenade
/// meets (`m_nInteractsWith`) and by the shape's own exceptions. Doors and
/// other things on the map are up to the caller.
pub fn stops(part: &Part) -> bool {
    let has = |words: &str, word: &str| words.split(',').any(|w| w.eq_ignore_ascii_case(word));
    if has(&part.excludes, "csgo_thrown_grenade") {
        return false;
    }
    part.acts_as.is_empty() || ["solid", "window", "passbullets", "csgo_grenadeclip"].iter().any(|w| has(&part.acts_as, w))
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct State {
    pub at: Vec3,
    pub speed: Vec3,
}

/// A grenade that would leave the ground faster than this, and steeper than
/// [`STEEP`], loses more of its speed. Seen between 306 and 311.
pub const HARD: f64 = 310.0;
/// The upright share of the speed, from where on [`HARD`] counts.
pub const STEEP: f64 = 0.5;
/// Slower than this after a bounce, a grenade stays where it hit the ground.
pub const REST: f64 = 20.0;

/// What a grenade's speed is after it hit a surface.
pub fn bounce(speed: Vec3, normal: Vec3) -> Vec3 {
    let into = dot(speed, normal);
    let away: Vec3 = std::array::from_fn(|i| (speed[i] - 2.0 * into * normal[i]) * KEPT);
    if normal[2] <= GROUND {
        return away;
    }
    let fast = length(away);
    if fast < REST {
        return [0.0; 3];
    }
    let upright = dot(away, normal) / fast;
    if fast > HARD && upright > STEEP { away.map(|v| v * (1.0 + STEEP - upright)) } else { away }
}

/// Moves a grenade by one tick, which the game does in two halves with at most
/// one bounce each: after it, a grenade that meets another surface waits there
/// for the next half. `hits` is told of every bounce: what was hit, where the
/// grenade was and how fast, and its speed afterwards.
pub fn step(tree: &Tree, s: &mut State, wanted: impl Fn(u16) -> bool + Copy, mut hits: impl FnMut(&Hit, &State, Vec3)) {
    for _ in 0..2 {
        let falls = GRAVITY * TICK / 2.0;
        s.speed[2] -= falls;
        // On average over the half, only half of that is there yet.
        let [x, y, z] = s.speed;
        let (at, hit) = slide(tree, s.at, [x, y, z + falls / 2.0].map(|v| v * TICK / 2.0), wanted);
        s.at = at;
        let Some((hit, left)) = hit else { continue };
        let before = State { at, speed: s.speed };
        s.speed = bounce(s.speed, hit.normal);
        hits(&hit, &before, s.speed);
        if s.speed == [0.0; 3] {
            return;
        }
        s.at = slide(tree, s.at, s.speed.map(|v| v * TICK / 2.0 * left), wanted).0;
    }
}

/// Moves a grenade until something is in its way, and says what and how much
/// of the way was left.
fn slide(tree: &Tree, from: Vec3, by: Vec3, wanted: impl Fn(u16) -> bool) -> (Vec3, Option<(Hit, f64)>) {
    let Some(hit) = tree.sweep(from, by, wanted) else {
        return (std::array::from_fn(|i| from[i] + by[i]), None);
    };
    // The game stops it a little before the surface.
    let into = -dot(by, hit.normal);
    let at = (hit.at - GAP / into.max(1e-9)).max(0.0);
    (std::array::from_fn(|i| from[i] + by[i] * at), Some((hit, 1.0 - at)))
}

/// What a grenade does at the end of its flight.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// Rolls out, and goes off where it rests.
    Smoke,
    /// Flashbangs and explosives go off after a fixed time, wherever they are.
    Timed,
    /// Molotovs and incendiaries burst on the ground, or in the air if they
    /// take too long to get there.
    Fire,
}

/// Ticks from the release until a flashbang or an explosive goes off.
pub const FUSE: u32 = 104;
/// Ticks from the release until a molotov bursts in the air.
pub const FIRE_FUSE: u32 = 129;
/// A molotov bursts on ground less steep than 30 degrees.
pub const FIRE_GROUND: f64 = 0.866_025_403_784_438_6;
/// Longest flight looked at, in ticks.
const LONGEST: u32 = 64 * 20;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Landing {
    pub at: Vec3,
    /// Ticks from the release.
    pub ticks: u32,
    pub bounces: u32,
    /// Whether it ended as it should: at rest, on time or on the ground.
    pub settled: bool,
}

/// Follows a grenade from its release to its end. `each` is told of its state
/// after every tick.
pub fn fly(tree: &Tree, kind: Kind, start: State, wanted: impl Fn(u16) -> bool + Copy, mut each: impl FnMut(u32, &State)) -> Landing {
    let mut s = start;
    let mut bounces = 0;
    for tick in 1..=LONGEST {
        let mut burst = None;
        step(tree, &mut s, wanted, |hit, _, _| {
            bounces += 1;
            if hit.normal[2] >= FIRE_GROUND {
                burst = burst.or(Some(()));
            }
        });
        each(tick, &s);
        let done = match kind {
            Kind::Smoke => s.speed == [0.0; 3],
            Kind::Timed => tick >= FUSE,
            Kind::Fire => burst.is_some() || tick >= FIRE_FUSE,
        };
        if done {
            return Landing { at: s.at, ticks: tick, bounces, settled: true };
        }
    }
    Landing { at: s.at, ticks: LONGEST, bounces, settled: false }
}
