//! How a thrown grenade flies, tick by tick, as measured in demos.

use crate::solid::{Hit, Tree};
use crate::world::Part;
use crate::{Vec3, dot, length, sub, unit};

/// Half the size of the box a grenade collides as: 2, and 0.025 more because it
/// hits a surface as soon as it would end that near to it.
pub const HALF: [f64; 3] = [2.0 + 0.025; 3];
pub const TICK: f64 = 1.0 / 64.0;
/// Units per second, each second.
pub const GRAVITY: f64 = 320.0;
/// The share of its speed a grenade keeps when it bounces.
pub const KEPT: f64 = 0.45;
/// How far from a surface the game stops what hits it, past the 0.025 that
/// [`HALF`] has too much.
pub const GAP: f64 = 1.0 / 32.0 - 0.025;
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

fn mirror(v: Vec3, normal: Vec3) -> Vec3 {
    let into = dot(v, normal);
    std::array::from_fn(|i| v[i] - 2.0 * into * normal[i])
}

/// What a grenade's speed is after it hit a surface.
pub fn bounce(speed: Vec3, normal: Vec3) -> Vec3 {
    let away = mirror(speed, normal).map(|v| v * KEPT);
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

/// The share of its speed a grenade keeps when it breaks something.
pub const BROKE: f64 = 0.4;
/// The share it keeps when it hits a player.
pub const PLAYER_KEPT: f64 = 0.3;
/// Half the width of a player's box, and how close to it a grenade's middle
/// counts as a hit.
const PLAYER_HALF: f64 = 16.0;
const PLAYER_NEAR: f64 = 3.0;
/// A smoke that bounces within this distance of a flame, or of the line up to
/// [`FLAME_TALL`] above it, puts the fire out and goes off.
pub const FLAME_NEAR: f64 = 70.0;
pub const FLAME_TALL: f64 = 40.0;

/// Someone a grenade can hit: only enemies of the thrower stop it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Player {
    pub feet: Vec3,
    /// 72, or 54 when ducked.
    pub tall: f64,
}

/// What there is besides the map while a grenade flies. The ticks count from
/// the release, as in [`Landing`]. Nothing of it is there for `()`.
pub trait Around {
    /// Whether the part of the map with this tag is there.
    fn there(&self, _tick: u32, _tag: u16) -> bool {
        true
    }
    /// Shapes that aren't where the map has them, such as open doors.
    fn moved(&self, _tick: u32) -> Option<&Tree> {
        None
    }
    /// The living enemies of the thrower.
    fn enemies(&self, _tick: u32) -> &[Player] {
        &[]
    }
    /// Every burning flame, in the game's own order.
    fn flames(&self, _tick: u32) -> &[Vec3] {
        &[]
    }
    /// Whether nothing of the map is between a smoke and the top of a flame.
    fn sees(&self, _from: Vec3, _to: Vec3) -> bool {
        true
    }
}

impl Around for () {}

/// Only some of the map's parts, and nothing else.
struct Only<F>(F);

impl<F: Fn(u16) -> bool> Around for Only<F> {
    fn there(&self, _: u32, tag: u16) -> bool {
        self.0(tag)
    }
}

/// What a grenade has already met on its way.
#[derive(Debug, Clone, Copy, Default)]
pub struct Met {
    /// The parts it broke. Nothing on the maps has as many panes in a row.
    broken: [Option<u16>; 4],
    /// Only the first player it hits stops it.
    player: bool,
    /// Whether a fire set it off.
    pub fire: bool,
}

impl Met {
    fn broke(&self, tag: u16) -> bool {
        self.broken.contains(&Some(tag))
    }

    fn breaks(&mut self, tag: u16) {
        self.broken.rotate_right(1);
        self.broken[0] = Some(tag);
    }
}

/// Moves a grenade by one tick past what the tree holds: see [`advance`].
pub fn step(tree: &Tree, s: &mut State, wanted: impl Fn(u16) -> bool + Copy, hits: impl FnMut(&Hit, &State, Vec3)) {
    advance(tree, &Only(wanted), Kind::Timed, 0, s, &mut Met::default(), hits);
}

/// Moves a grenade by one tick, which the game does in two halves with at most
/// one bounce each: after it, a grenade that meets another surface waits there
/// for the next half. `hits` is told of every bounce: what was hit, where the
/// grenade was and how fast, and its speed afterwards.
pub fn advance<A: Around>(tree: &Tree, around: &A, kind: Kind, tick: u32, s: &mut State, met: &mut Met, mut hits: impl FnMut(&Hit, &State, Vec3)) {
    if !met.player && let Some(p) = around.enemies(tick).iter().find(|p| touches(p, s.at)) {
        met.player = true;
        s.speed = deflect(s.at, s.speed, p);
    }
    for _ in 0..2 {
        let falls = GRAVITY * TICK / 2.0;
        s.speed[2] -= falls;
        // On average over the half, only half of that is there yet.
        let [x, y, z] = s.speed;
        let by = [x, y, z + falls / 2.0].map(|v| v * TICK / 2.0);
        if met.fire {
            // It goes off, and nothing stops it for the rest of the tick.
            s.at = std::array::from_fn(|i| s.at[i] + by[i]);
            return;
        }
        let (at, hit) = slide(tree, around, tick, met, s.at, by);
        s.at = at;
        let Some((hit, left)) = hit else { continue };
        if hit.breaks {
            // It waits for the next half, where there is nothing any more.
            met.breaks(hit.tag);
            s.speed = s.speed.map(|v| v * BROKE);
            continue;
        }
        let before = *s;
        s.speed = bounce(s.speed, hit.normal);
        hits(&hit, &before, s.speed);
        if s.speed == [0.0; 3] {
            return;
        }
        let on = s.speed.map(|v| v * TICK / 2.0 * left);
        let (at, again) = slide(tree, around, tick, met, s.at, on);
        s.at = at;
        // In a corner it waits for the next half, unless it came off a wall and
        // has more than half of its way left: that is mirrored, its speed isn't.
        if let Some((other, left)) = again && left > 0.5 && hit.normal[2] <= GROUND {
            s.at = slide(tree, around, tick, met, s.at, mirror(on, other.normal).map(|v| v * left)).0;
        }
        if kind == Kind::Smoke && !met.fire && let Some(flame) = around.flames(tick).iter().find(|f| {
            let [x, y, z] = **f;
            reaches(f, s.at) && around.sees(s.at, [x, y, z + FLAME_TALL])
        }) {
            // It goes to that flame, as far as the ground lets it.
            met.fire = true;
            s.at = slide(tree, around, tick, met, s.at, sub(*flame, s.at)).0;
        }
    }
}

/// Whether a grenade at `at` hits a player.
fn touches(p: &Player, at: Vec3) -> bool {
    let [x, y, z] = sub(at, p.feet);
    let out = [x.abs() - PLAYER_HALF, y.abs() - PLAYER_HALF, (-z).max(z - p.tall)].map(|v| v.max(0.0));
    dot(out, out) <= PLAYER_NEAR * PLAYER_NEAR
}

/// A grenade's speed after it hit a player: mirrored as if on a ball around
/// the player's middle.
fn deflect(at: Vec3, speed: Vec3, p: &Player) -> Vec3 {
    let [x, y, z] = p.feet;
    let Some(n) = unit(sub(at, [x, y, z + p.tall / 2.0])) else { return speed.map(|v| v * PLAYER_KEPT) };
    mirror(speed, n).map(|v| v * PLAYER_KEPT)
}

/// Whether a smoke that bounces at `at` reaches a flame.
fn reaches(flame: &Vec3, at: Vec3) -> bool {
    let [x, y, z] = sub(at, *flame);
    let z = z - z.clamp(0.0, FLAME_TALL);
    x * x + y * y + z * z <= FLAME_NEAR * FLAME_NEAR
}

/// Moves a grenade until something is in its way, and says what and how much
/// of the way was left.
fn slide<A: Around>(tree: &Tree, around: &A, tick: u32, met: &Met, from: Vec3, by: Vec3) -> (Vec3, Option<(Hit, f64)>) {
    let mut hit = tree.sweep(from, by, |tag| around.there(tick, tag) && !met.broke(tag));
    if let Some(moved) = around.moved(tick) {
        let other = moved.sweep(from, by, |_| true);
        hit = if other.is_some_and(|o| hit.is_none_or(|h| o.at < h.at)) { other } else { hit };
    }
    let Some(hit) = hit else {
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

/// Follows a grenade from its release to its end, past the parts of the map
/// whose tag `wanted` accepts. `each` is told of its state after every tick.
pub fn fly(tree: &Tree, kind: Kind, start: State, wanted: impl Fn(u16) -> bool + Copy, each: impl FnMut(u32, &State)) -> Landing {
    fly_among(tree, &Only(wanted), kind, start, each)
}

/// Like [`fly`], with everything else that is there, such as players.
pub fn fly_among<A: Around>(tree: &Tree, around: &A, kind: Kind, start: State, mut each: impl FnMut(u32, &State)) -> Landing {
    let mut s = start;
    let mut met = Met::default();
    let mut bounces = 0;
    for tick in 1..=LONGEST {
        let mut burst = None;
        advance(tree, around, kind, tick, &mut s, &mut met, |hit, before, _| {
            bounces += 1;
            if hit.normal[2] >= FIRE_GROUND {
                burst = burst.or(Some(before.at));
            }
        });
        if kind == Kind::Fire && let Some(at) = burst {
            s.at = at;
        }
        each(tick, &s);
        let done = match kind {
            Kind::Smoke => s.speed == [0.0; 3] || met.fire,
            Kind::Timed => tick >= FUSE,
            // Once it hit a player, only ground sets it off.
            Kind::Fire => burst.is_some() || tick >= FIRE_FUSE && !met.player,
        };
        if done {
            return Landing { at: s.at, ticks: tick, bounces, settled: true };
        }
    }
    Landing { at: s.at, ticks: LONGEST, bounces, settled: false }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solid::Builder;
    use crate::solid::tests::cube;

    const FLOOR: u16 = 1;
    const WALL: u16 = 2;
    const PANE: u16 = 3;

    /// A floor below 0, a wall beyond x = 100 and, if asked for, a pane at x = 50.
    fn room(pane: bool) -> Tree {
        let mut b = Builder::new(HALF);
        cube(&mut b, [-1000.0, -1000.0, -50.0], [1000.0, 1000.0, 0.0], FLOOR);
        cube(&mut b, [100.0, -1000.0, 0.0], [150.0, 1000.0, 1000.0], WALL);
        if pane {
            cube(&mut b, [50.0, -1000.0, 0.0], [51.0, 1000.0, 1000.0], PANE);
            b.breaks.push(PANE);
        }
        b.build()
    }

    #[derive(Default)]
    struct Scene {
        enemies: Vec<Player>,
        flames: Vec<Vec3>,
        blind: bool,
    }

    impl Around for Scene {
        fn enemies(&self, _: u32) -> &[Player] {
            &self.enemies
        }
        fn flames(&self, _: u32) -> &[Vec3] {
            &self.flames
        }
        fn sees(&self, _: Vec3, _: Vec3) -> bool {
            !self.blind
        }
    }

    fn near(a: Vec3, b: Vec3, by: f64) -> bool {
        length(sub(a, b)) < by
    }

    #[test]
    fn what_ends_close_to_a_surface_hits_it() {
        // The box's side is at 98 when it touches: 0.02 before that counts, 0.03 doesn't.
        for (gap, hits) in [(0.02, true), (0.03, false)] {
            let (_, hit) = slide(&room(false), &(), 0, &Met::default(), [97.0 - gap, 0.0, 500.0], [1.0, 0.0, 0.0]);
            assert_eq!(hit.is_some(), hits, "{gap}");
        }
        // It stops a 32nd before the surface.
        let (at, _) = slide(&room(false), &(), 0, &Met::default(), [90.0, 0.0, 500.0], [20.0, 0.0, 0.0]);
        assert!((at[0] - (98.0 - 1.0 / 32.0)).abs() < 1e-4, "{at:?}");
    }

    #[test]
    fn a_pane_breaks_and_slows_what_hits_it() {
        let tree = room(true);
        let (mut s, mut met, mut bounces) = (State { at: [45.0, 0.0, 500.0], speed: [640.0, 0.0, 2.5] }, Met::default(), 0);
        advance(&tree, &(), Kind::Smoke, 1, &mut s, &mut met, |_, _, _| bounces += 1);
        // 3 units to the pane, where it waits for the second half: 2 more at 0.4.
        assert_eq!(bounces, 0);
        assert!((s.speed[0] - 256.0).abs() < 1e-9, "{s:?}");
        assert!((s.at[0] - (48.0 - 1.0 / 32.0 + 2.0)).abs() < 1e-3, "{s:?}");
        // It is gone afterwards, and the wall behind it still stands.
        let end = fly(&tree, Kind::Timed, State { at: [45.0, 0.0, 500.0], speed: [640.0, 0.0, 0.0] }, |_| true, |_, _| {});
        assert_eq!(end.bounces, 1);
        assert!(end.at[0] < 98.0);
    }

    #[test]
    fn in_a_corner_it_waits_or_is_mirrored() {
        // Off the ground into the wall: it waits at the wall.
        let tree = room(false);
        let mut s = State { at: [97.0, 0.0, 2.5], speed: [900.0, 0.0, -900.0] };
        let mut hit = Vec::new();
        step(&tree, &mut s, |_| true, |h, _, _| hit.push(h.tag));
        assert_eq!(hit, [FLOOR, WALL]);
        // Off a wall into another one. Early in what is left of its way that is
        // mirrored, but not its speed, so the second half takes it there again.
        // Late, it waits at the wall and leaves it in the second half.
        let mut b = Builder::new(HALF);
        cube(&mut b, [100.0, -1000.0, 0.0], [150.0, 1000.0, 1000.0], WALL);
        cube(&mut b, [-1000.0, 100.0, 0.0], [1000.0, 150.0, 1000.0], PANE);
        let tree = b.build();
        for (from, to) in [(97.4, 97.77), (96.0, 96.96)] {
            let mut s = State { at: [97.5, from, 500.0], speed: [1280.0, 640.0, 0.0] };
            let mut hit = Vec::new();
            step(&tree, &mut s, |_| true, |h, _, _| hit.push(h.tag));
            assert_eq!(hit, [WALL, PANE]);
            assert!((s.at[1] - to).abs() < 0.02, "{s:?}");
        }
    }

    #[test]
    fn only_the_first_enemy_hit_deflects() {
        let player = Player { feet: [0.0; 3], tall: 72.0 };
        // Three units from a side, but not from an edge that far away both ways.
        assert!(touches(&player, [18.9, 0.0, 30.0]) && !touches(&player, [19.1, 0.0, 30.0]));
        assert!(!touches(&player, [18.5, 18.5, 30.0]) && touches(&player, [18.0, 18.0, 30.0]));
        assert!(touches(&player, [0.0, 0.0, 74.9]) && !touches(&Player { tall: 54.0, ..player }, [0.0, 0.0, 60.0]));
        let tree = room(false);
        let scene = Scene { enemies: vec![player], ..Scene::default() };
        let (mut s, mut met, mut bounces) = (State { at: [-18.0, 0.0, 36.0], speed: [500.0, 0.0, 0.0] }, Met::default(), 0);
        advance(&tree, &scene, Kind::Timed, 1, &mut s, &mut met, |_, _, _| bounces += 1);
        assert!(near(s.speed, [-150.0, 0.0, -5.0], 1e-9), "{s:?}");
        assert_eq!(bounces, 0);
        s = State { at: [-18.0, 0.0, 36.0], speed: [500.0, 0.0, 0.0] };
        advance(&tree, &scene, Kind::Timed, 2, &mut s, &mut met, |_, _, _| {});
        assert_eq!(s.speed[0], 500.0);
    }

    #[test]
    fn a_bottle_that_hit_a_player_only_bursts_on_ground() {
        let tree = room(false);
        let start = State { at: [-18.0, 0.0, 900.0], speed: [500.0, 0.0, 400.0] };
        let alone = fly(&tree, Kind::Fire, start, |_| true, |_, _| {});
        assert_eq!((alone.ticks, alone.at[2] > 100.0), (FIRE_FUSE, true));
        let scene = Scene { enemies: vec![Player { feet: [0.0, 0.0, 864.0], tall: 72.0 }], ..Scene::default() };
        let hit = fly_among(&tree, &scene, Kind::Fire, start, |_, _| {});
        assert!(hit.settled && hit.ticks > FIRE_FUSE, "{hit:?}");
        // It burst where it hit, not where the tick would have ended.
        assert!((hit.at[2] - (2.0 + 1.0 / 32.0)).abs() < 1e-3, "{hit:?}");
    }

    #[test]
    fn a_smoke_that_bounces_near_a_flame_goes_off_there() {
        let tree = room(false);
        let start = State { at: [0.0, 0.0, 10.0], speed: [100.0, 0.0, -300.0] };
        let far = Scene { flames: vec![[-80.0, 0.0, 0.0]], ..Scene::default() };
        assert!(fly_among(&tree, &far, Kind::Smoke, start, |_, _| {}).ticks > 60);
        let fire = Scene { flames: vec![[-80.0, 0.0, 0.0], [-40.0, 30.0, 2.5], [5.0, 0.0, 2.5]], ..Scene::default() };
        let end = fly_among(&tree, &fire, Kind::Smoke, start, |_, _| {});
        // To the first flame within reach, not the nearest.
        assert!(end.ticks <= 3 && near(end.at, [-40.0, 30.0, 2.5], 4.0), "{end:?}");
        // Other grenades and smokes behind a wall don't care.
        assert!(!near(fly_among(&tree, &fire, Kind::Timed, start, |_, _| {}).at, [-40.0, 30.0, 2.5], 4.0));
        assert!(fly_among(&tree, &Scene { blind: true, ..fire }, Kind::Smoke, start, |_, _| {}).ticks > 60);
        // A flame reaches 70 out and 40 up.
        assert!(reaches(&[0.0; 3], [0.0, 0.0, 109.0]) && !reaches(&[0.0; 3], [0.0, 0.0, 111.0]));
        assert!(!reaches(&[0.0; 3], [0.0, 0.0, -71.0]) && !reaches(&[0.0; 3], [60.0, 40.0, 20.0]));
    }
}
