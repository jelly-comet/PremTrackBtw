//! Where on a map a player can stand to throw: a net of places over the
//! game's own walkable areas, and next to them the walls and corners that a
//! player can press against to find the exact place again.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use awpy::nav::Nav;

use crate::Vec3;
use crate::solid::Tree;
use crate::vpk::Vpk;
use crate::world::{self, Part, Shapes};

/// Half the size of the box a standing player collides as.
pub const BODY: Vec3 = [16.0, 16.0, 36.0];
/// How far apart the places of the net are.
const NET: f64 = 32.0;
/// How far a wall may be from a place to walk up to it.
const REACH: f64 = 40.0;
/// Highest step a player walks up.
const STEP: f64 = 18.0;
/// Highest thing a player jumps onto, ducking in the air.
const JUMP: f64 = 66.0;
/// How high a player is over the ground for most of a running jump.
const LEAP: f64 = 40.0;
/// How many steps, jumps and drops to go on from the walkable areas.
const FURTHEST: u32 = 12;
/// Deepest drop looked at.
const DROP: f64 = 600.0;
/// Corners closer to each other than this are one.
const SAME: f64 = 6.0;

/// What a place has to find it again by.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Hold {
    /// Pressed into a corner: only one place is like that.
    Corner,
    Wall,
    Open,
}

/// A place to stand, at the player's feet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Spot {
    pub at: Vec3,
    pub hold: Hold,
    /// How far below the feet's middle the ground is, on slopes and edges.
    pub dip: f64,
}

/// Whether a surface stops players.
pub fn stops(part: &Part) -> bool {
    !part.lets_through("player") && part.acts_as_any(&["solid", "window", "passbullets", "playerclip"])
}

/// The map's walkable areas, from the player's own copy of the game.
pub fn nav(csgo: &Path, map: &str) -> Result<Nav> {
    let file = Vpk::open(&world::file(csgo, map))?.read(&format!("maps/{map}.nav"))?;
    Nav::from_bytes(&file).with_context(|| format!("reading {map}'s walkable areas"))
}

/// How far below a player's feet the ground is, going by a tree for boxes
/// `half` as high as this.
pub(crate) fn dip(tree: &Tree, half: f64, feet: Vec3) -> f64 {
    let from = [feet[0], feet[1], feet[2] + 4.0];
    tree.sweep(from, [0.0, 0.0, -40.0], |_| true).map_or(36.0, |hit| 40.0 * hit.at + half - 4.0)
}

/// Half the size of the box that looks for the ground under the feet's middle.
const THIN: f64 = 0.5;

/// A player's body among the map's shapes.
pub struct Body {
    tree: Tree,
    /// For the ground under the feet's middle.
    thin: Tree,
}

impl Body {
    pub fn new(shapes: &Shapes, there: impl Fn(&Part) -> bool) -> Self {
        let tree = |half| shapes.tree(half, |p| there(p) && stops(p));
        Self { tree: tree(BODY), thin: tree([THIN; 3]) }
    }

    /// The feet of a player who is let down at `at`, from a step higher.
    pub fn stand(&self, at: Vec3) -> Option<Vec3> {
        let from = [at[0], at[1], at[2] + BODY[2] + STEP];
        let hit = self.tree.sweep(from, [0.0, 0.0, -3.0 * STEP], |_| true)?;
        // Not already in something, and on ground to stand on.
        (hit.at > 0.0 && hit.normal[2] > 0.7).then(|| [at[0], at[1], from[2] - 3.0 * STEP * hit.at - BODY[2] + 1.0 / 32.0])
    }

    fn dip(&self, at: Vec3) -> f64 {
        dip(&self.thin, THIN, at)
    }

    /// What a place somebody stood at has to find it again by.
    pub fn spot(&self, at: Vec3) -> Spot {
        // Lifted a little, so as not to catch on the ground.
        let from = [at[0], at[1], at[2] + BODY[2] + 2.0];
        let mut walls: Vec<Vec3> = Vec::new();
        for k in 0..8 {
            let (s, c) = (f64::from(k) * std::f64::consts::FRAC_PI_4).sin_cos();
            walls.extend(self.tree.sweep(from, [2.0 * c, 2.0 * s, 0.0], |_| true).map(|hit| hit.normal).filter(|n| n[2].abs() <= 0.3));
        }
        let corner = walls.iter().any(|a| walls.iter().any(|b| crate::dot(*a, *b) < 0.7));
        let hold = if corner { Hold::Corner } else if walls.is_empty() { Hold::Open } else { Hold::Wall };
        Spot { at, hold, dip: self.dip(at) }
    }

    /// Where a player's feet are who runs `far` in a direction over the ground,
    /// or nothing if something is in the way or the ground falls off.
    pub fn run(&self, feet: Vec3, yaw: f64, far: f64) -> Option<Vec3> {
        let (sin, cos) = yaw.to_radians().sin_cos();
        let mut at = feet;
        let steps = (far / 12.0).ceil().max(1.0);
        for _ in 0..steps as u32 {
            let next = [at[0] + cos * far / steps, at[1] + sin * far / steps, at[2]];
            at = self.stand(next).filter(|n| (n[2] - at[2]).abs() < 12.0)?;
        }
        Some(at)
    }

    /// Where a player lands who steps, jumps or drops sideways from `at`, first
    /// rising by `lift`.
    fn hop(&self, at: Vec3, by: [f64; 2], lift: f64) -> Option<Vec3> {
        let free = |from: Vec3, by: Vec3| self.tree.sweep(from, by, |_| true).is_none();
        let low = [at[0], at[1], at[2] + BODY[2] + 1.0];
        let high = [low[0], low[1], low[2] + lift];
        let over = [high[0] + by[0], high[1] + by[1], high[2]];
        if !free(low, [0.0, 0.0, lift]) || !free(high, [by[0], by[1], 0.0]) {
            return None;
        }
        let hit = self.tree.sweep(over, [0.0, 0.0, -DROP], |_| true)?;
        (hit.at > 0.0 && hit.normal[2] > 0.7).then(|| [over[0], over[1], over[2] - DROP * hit.at - BODY[2] + 1.0 / 32.0])
    }

    /// Walks from `at` straight in a direction until a wall, at most `far`.
    fn walk(&self, at: Vec3, by: [f64; 2], far: f64) -> Option<Vec3> {
        // Lifted a little, so as not to catch on the ground.
        let from = [at[0], at[1], at[2] + BODY[2] + 2.0];
        let hit = self.tree.sweep(from, [by[0] * far, by[1] * far, 0.0], |_| true)?;
        if hit.normal[2].abs() > 0.3 {
            return None;
        }
        let way = (hit.at * far - 1.0 / 32.0).max(0.0);
        let end = self.stand([at[0] + by[0] * way, at[1] + by[1] * way, at[2]])?;
        ((end[2] - at[2]).abs() <= STEP).then_some(end)
    }
}

/// All places to throw from.
pub fn find(nav: &Nav, body: &Body) -> Vec<Spot> {
    let mut net = Vec::new();
    let mut areas: Vec<_> = nav.areas.iter().collect();
    areas.sort_by_key(|a| a.area_id);
    for area in areas {
        let range = |axis: usize| {
            let along = area.corners.iter().map(|c| f64::from(c[axis]));
            along.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)))
        };
        let ((x0, x1), (y0, y1)) = (range(0), range(1));
        let centre = area.centroid().map(f64::from);
        let mut any = false;
        for i in (x0 / NET).ceil() as i32..=(x1 / NET).floor() as i32 {
            for j in (y0 / NET).ceil() as i32..=(y1 / NET).floor() as i32 {
                let (x, y) = (f64::from(i) * NET, f64::from(j) * NET);
                if area.contains_xy(x as f32, y as f32) {
                    any = true;
                    net.extend(body.stand([x, y, centre[2]]).or_else(|| body.stand([x, y, centre[2] + STEP])));
                }
            }
        }
        if !any {
            net.extend(body.stand(centre));
        }
    }
    // Boxes and ledges are not among the walkable areas, but players throw from
    // them: from what is known, go on wherever a player can.
    let cell = |p: Vec3| [(p[0] / 16.0).round() as i32, (p[1] / 16.0).round() as i32, (p[2] / 24.0).round() as i32];
    let mut known: HashSet<[i32; 3]> = net.iter().map(|p| cell(*p)).collect();
    let mut steps = vec![0; net.len()];
    let mut i = 0;
    while i < net.len() {
        // Walking and jumping up next to it, and running jumps over gaps.
        for (far, lift) in [(16.0, STEP), (16.0, JUMP), (96.0, LEAP), (160.0, LEAP), (208.0, LEAP)] {
            for (dx, dy) in (-1..=1).flat_map(|x| (-1..=1).map(move |y| (f64::from(x) * far, f64::from(y) * far))) {
                if steps[i] < FURTHEST
                    && let Some(p) = body.hop(net[i], [dx, dy], lift)
                    && known.insert(cell(p))
                {
                    net.push(p);
                    steps.push(steps[i] + 1);
                }
            }
        }
        i += 1;
    }
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    let mut add = |at: Vec3, hold: Hold, width: f64| {
        let cell = |x: f64| (x / width).round() as i32;
        if seen.insert((hold, cell(at[0]), cell(at[1]), (at[2] / 32.0).round() as i32)) {
            out.push(Spot { at, hold, dip: body.dip(at) });
        }
    };
    for &at in &net {
        for k in 0..8 {
            let (s, c) = (f64::from(k) * std::f64::consts::FRAC_PI_4).sin_cos();
            let Some(wall) = body.walk(at, [c, s], REACH) else { continue };
            add(wall, Hold::Wall, NET);
            // Along the wall into its corners.
            for (dx, dy) in [(-s, c), (s, -c)] {
                if let Some(corner) = body.walk(wall, [dx, dy], 2.0 * REACH)
                    // Still at the first wall.
                    && body.walk(corner, [c, s], 1.0).is_some()
                {
                    add(corner, Hold::Corner, SAME);
                }
            }
        }
        add(at, Hold::Open, NET);
    }
    out
}

/// Leaves out places closer than `gap` to one that is as easy to find again or
/// easier.
pub fn thin(spots: &[Spot], gap: f64) -> Vec<Spot> {
    let mut sorted: Vec<&Spot> = spots.iter().collect();
    sorted.sort_by_key(|s| s.hold);
    let cell = |x: f64| (x / gap).floor() as i32;
    let mut kept: HashMap<[i32; 3], Vec<Vec3>> = HashMap::new();
    let mut out = Vec::new();
    for s in sorted {
        let [i, j, k] = s.at.map(cell);
        let close = (-1..=1)
            .flat_map(|a| (-1..=1).flat_map(move |b| (-1..=1).map(move |c| [i + a, j + b, k + c])))
            .filter_map(|c| kept.get(&c))
            .flatten()
            .any(|o| crate::length(crate::sub(*o, s.at)) < gap);
        if !close {
            kept.entry([i, j, k]).or_default().push(s.at);
            out.push(*s);
        }
    }
    out
}
