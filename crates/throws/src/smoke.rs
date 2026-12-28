//! What a smoke hides, whom a flashbang blinds and what a fire covers, from
//! the place where the grenade goes off and the map's shapes alone.
//!
//! A smoke is not a ball. The game fills a grid of voxels round the grenade:
//! about 40 sources, 40 units apart, are put where the smoke can get to from
//! there, and it spreads a little from them, round corners and through doors
//! but never through a wall. A demo has the sources and which voxels are
//! solid ([`decode`]), so [`Cloud::seen_in`] is what was really there, and
//! [`Filler::fill`] what will be there for a smoke that nobody has thrown.
//! How both were measured is in `research/grenades/`.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use anyhow::{Context, Result, bail, ensure};

use crate::solid::Tree;
use crate::world::Part;
use crate::{Vec3, dot, length, sub, unit};

/// Voxels along each side of a smoke's grid. The grenade is in its middle, so
/// on a corner of eight voxels.
pub const SIDE: usize = 32;
/// The size of a voxel, in units.
pub const VOXEL: f64 = 20.0;
/// Half a voxel: the box that has to be free of walls for smoke to be in it.
pub const HALF: Vec3 = [VOXEL / 2.0; 3];
const CELLS: usize = SIDE * SIDE * SIDE;
/// From the grid's middle to its side.
const EDGE: f64 = VOXEL * SIDE as f64 / 2.0;

/// Ticks from going off until a smoke hides what is behind it, and until it
/// no longer does. Its edge goes a little earlier than its middle.
pub const FROM: i32 = 32;
pub const UNTIL: i32 = 1280;

/// How many voxels the smoke fills before it spreads out.
const CORE: usize = 250;
/// How much longer a voxel up and a voxel down are than one to the side,
/// while the core fills.
const UP: f32 = 1.25;
const DOWN: f32 = 0.6;
/// How far from the core, in voxels, a line still counts as hidden, and how
/// far the game still calls a kill one through smoke.
const HIDES: f32 = 2.35;
const TOUCHES: f32 = 3.52;
/// The same from the sources a demo has.
const REAL_HIDES: f32 = 2.54;
const REAL_TOUCHES: f32 = 3.71;
/// How much of a line has to be in the smoke, in units.
const ENOUGH: f64 = 10.0;
/// A cloud's distances are kept in steps of this many to the voxel.
const FINE: f32 = 32.0;
const FAR: u8 = u8::MAX;

/// Whether a surface holds smoke back. Unlike a grenade's way, it doesn't
/// matter whom the shape lets through; fences, clip brushes and the sky don't
/// hold it. Doors and other things on the map are up to the caller.
pub fn stops(part: &Part) -> bool {
    part.acts_as.is_empty() || part.acts_as.split(',').any(|w| ["solid", "window"].iter().any(|s| w.eq_ignore_ascii_case(s)))
}

/// Whether a voxel round `middle` has something in it. The tree has to be
/// made for a box of [`HALF`].
pub fn solid(tree: &Tree, middle: Vec3) -> bool {
    tree.clear(middle, [0.0; 3], 0.0, 0.0, 1.0) <= 0.0
}

/// A point where smoke comes from, in voxels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Source {
    pub cell: [u8; 3],
    /// 5 for nearly all. The few with 0 give no smoke that could be found.
    pub strength: u8,
}

/// 64 voxels that the smoke got to, and which of them are solid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Tile {
    pub index: u16,
    pub solid: u64,
}

/// What a demo adds to a smoke every 7 ticks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
    pub number: u16,
    /// Whether the smoke has begun to fade.
    pub fading: bool,
    pub sources: Vec<Source>,
    pub tiles: Vec<Tile>,
}

/// Reads `m_VoxelFrameData`, of which a demo has the first
/// `m_nVoxelFrameDataSize` bytes. Each frame is its number and its length in
/// 16 bits each, then a byte that is 1 once the smoke fades, and one that says
/// what follows: 1 for sources (a byte with how many, 8 bytes each), 2 for
/// tiles (how many in 16 bits, 10 bytes each). A 0 ends it.
pub fn decode(bytes: &[u8]) -> Result<Vec<Frame>> {
    let mut left = bytes;
    let mut out = Vec::new();
    while !left.is_empty() {
        let mut head = left;
        let (number, size) = (u16::from_le_bytes(take(&mut head)?), u16::from_le_bytes(take(&mut head)?));
        let (mut body, rest) = head.split_at_checked(size.into()).context("a frame of the smoke is cut off")?;
        left = rest;
        let [fading, holds] = take(&mut body)?;
        ensure!(holds <= 3, "a frame of the smoke holds something unknown");
        let mut frame = Frame { number, fading: fading != 0, sources: Vec::new(), tiles: Vec::new() };
        if holds & 1 != 0 {
            let [count] = take(&mut body)?;
            for _ in 0..count {
                let [x, y, z, strength, ..] = take::<8>(&mut body)?;
                ensure!([x, y, z].iter().all(|c| usize::from(*c) < SIDE), "a source of the smoke is outside its grid");
                frame.sources.push(Source { cell: [x, y, z], strength });
            }
        }
        if holds & 2 != 0 {
            for _ in 0..u16::from_le_bytes(take(&mut body)?) {
                let index = u16::from_le_bytes(take(&mut body)?);
                ensure!(index < 512, "a tile of the smoke is outside its grid");
                frame.tiles.push(Tile { index, solid: u64::from_le_bytes(take(&mut body)?) });
            }
        }
        if body != [0] {
            bail!("a frame of the smoke has {} bytes too many", body.len());
        }
        out.push(frame);
    }
    Ok(out)
}

fn take<const N: usize>(from: &mut &[u8]) -> Result<[u8; N]> {
    let (first, rest) = from.split_first_chunk().context("the smoke's volume is cut off")?;
    *from = rest;
    Ok(*first)
}

/// The place of bit or tile `i`: the bits of x, y and z take turns in it.
fn spread(i: usize) -> [usize; 3] {
    [0, 1, 2].map(|axis| (0..3).map(|b| (i >> (3 * b + axis) & 1) << b).sum())
}

impl Tile {
    /// Its voxels, and whether each is solid.
    pub fn voxels(&self) -> impl Iterator<Item = ([usize; 3], bool)> {
        let (tile, solid) = (spread(self.index.into()), self.solid);
        (0..64).map(move |i| {
            let inner = spread(i);
            ([0, 1, 2].map(|k| tile[k] * 4 + inner[k]), solid >> i & 1 == 1)
        })
    }
}

fn index([x, y, z]: [usize; 3]) -> usize {
    x + SIDE * (y + SIDE * z)
}

fn cell(i: usize) -> [usize; 3] {
    [i % SIDE, i / SIDE % SIDE, i / (SIDE * SIDE)]
}

/// The middle of a voxel, for a smoke at `at`.
pub fn middle(at: Vec3, cell: [usize; 3]) -> Vec3 {
    std::array::from_fn(|i| at[i] - EDGE + (cell[i] as f64 + 0.5) * VOXEL)
}

/// The space that a smoke takes.
#[derive(Clone)]
pub struct Cloud {
    pub at: Vec3,
    /// How far each voxel is from the core.
    reach: Box<[u8; CELLS]>,
    hides: u8,
    touches: u8,
    /// The first and the last voxel along each axis that hides something.
    pub bounds: [[usize; 3]; 2],
}

fn fine(voxels: f32) -> u8 {
    (voxels * FINE).round().min(f32::from(FAR - 1)) as u8
}

impl Cloud {
    /// The smoke a demo has: `at` is `m_vSmokeDetonationPos`, and `frames` are
    /// those until the moment in question.
    pub fn seen_in(filler: &mut Filler, at: Vec3, frames: &[Frame]) -> Cloud {
        filler.reset();
        // Where it never got to might as well be a wall.
        filler.known.fill(SOLID);
        for (cell, solid) in frames.iter().flat_map(|f| &f.tiles).flat_map(Tile::voxels) {
            filler.known[index(cell)] = if solid { SOLID } else { OPEN };
        }
        for s in frames.iter().flat_map(|f| &f.sources).filter(|s| s.strength > 0) {
            filler.core.push(index(s.cell.map(usize::from)) as u16);
        }
        filler.spread(at, &|_| true, fine(REAL_HIDES), fine(REAL_TOUCHES))
    }

    /// How many units³ it takes.
    pub fn volume(&self) -> f64 {
        self.reach.iter().filter(|r| **r <= self.hides).count() as f64 * VOXEL.powi(3)
    }

    /// Whether what is at `p` is in the smoke.
    pub fn holds(&self, p: Vec3) -> bool {
        self.reach_at(p) <= self.hides
    }

    fn reach_at(&self, p: Vec3) -> u8 {
        let c: [f64; 3] = std::array::from_fn(|i| ((p[i] - self.at[i] + EDGE) / VOXEL).floor());
        if c.iter().all(|c| (0.0..SIDE as f64).contains(c)) { self.reach[index(c.map(|c| c as usize))] } else { FAR }
    }

    /// Whether the smoke hides `b` from an eye at `a`: the server's own test
    /// of who sees whom calls about half of the lines at the edge blocked.
    pub fn blocks(&self, a: Vec3, b: Vec3) -> bool {
        self.along(a, b, self.hides) > ENOUGH
    }

    /// Whether a bullet's way from `a` to `b` counts as one through smoke, for
    /// which less smoke is enough than to hide somebody.
    pub fn touches(&self, a: Vec3, b: Vec3) -> bool {
        self.along(a, b, self.touches) > ENOUGH
    }

    /// How much of the line from `a` to `b` is in voxels no farther than
    /// `reach` from the core, until that is enough.
    fn along(&self, a: Vec3, b: Vec3, reach: u8) -> f64 {
        let way = sub(b, a);
        let long = length(way);
        // Where the line is in the box round what hides something, with a
        // voxel more, as others count too.
        let (mut near, mut far) = (0.0f64, 1.0f64);
        let from: Vec3 = std::array::from_fn(|i| (a[i] - self.at[i] + EDGE) / VOXEL);
        let by = way.map(|w| w / VOXEL);
        for i in 0..3 {
            let (lo, hi) = (self.bounds[0][i].saturating_sub(2) as f64, (self.bounds[1][i] + 3).min(SIDE) as f64);
            if by[i].abs() < 1e-9 {
                if from[i] < lo || from[i] >= hi {
                    return 0.0;
                }
                continue;
            }
            let (s, t) = ((lo - from[i]) / by[i], (hi - from[i]) / by[i]);
            near = near.max(s.min(t));
            far = far.min(s.max(t));
        }
        if near >= far {
            return 0.0;
        }
        // From voxel to voxel.
        let start: Vec3 = std::array::from_fn(|i| from[i] + by[i] * near);
        let mut at: [i32; 3] = std::array::from_fn(|i| (start[i].floor() as i32).clamp(0, SIDE as i32 - 1));
        let step = by.map(|b| if b < 0.0 { -1 } else { 1 });
        let each = by.map(|b| 1.0 / b.abs().max(1e-12));
        let mut next: Vec3 = std::array::from_fn(|i| {
            let side = f64::from(at[i] + i32::from(step[i] > 0));
            if by[i].abs() < 1e-9 { f64::INFINITY } else { ((side - from[i]) / by[i]).max(near) }
        });
        let (mut here, mut inside) = (near, 0.0);
        loop {
            let axis = if next[0] <= next[1] && next[0] <= next[2] { 0 } else if next[1] <= next[2] { 1 } else { 2 };
            let until = next[axis].min(far);
            if self.reach[index(at.map(|c| c as usize))] <= reach {
                inside += (until - here) * long;
                if inside > ENOUGH {
                    return inside;
                }
            }
            if next[axis] >= far {
                return inside;
            }
            here = until;
            at[axis] += step[axis];
            next[axis] += each[axis];
            if at[axis] < 0 || at[axis] >= SIDE as i32 {
                return inside;
            }
        }
    }
}

const UNKNOWN: u8 = 0;
const OPEN: u8 = 1;
const SOLID: u8 = 2;

/// Works out smokes one after the other, and keeps its memory in between.
pub struct Filler {
    known: Box<[u8; CELLS]>,
    cost: Box<[f32; CELLS]>,
    heap: BinaryHeap<Reverse<(u32, u16)>>,
    core: Vec<u16>,
}

impl Default for Filler {
    fn default() -> Self {
        Self { known: Box::new([UNKNOWN; CELLS]), cost: Box::new([f32::INFINITY; CELLS]), heap: BinaryHeap::new(), core: Vec::new() }
    }
}

impl Filler {
    fn reset(&mut self) {
        self.known.fill(UNKNOWN);
        self.core.clear();
    }

    /// The smoke of a grenade that rests at `at`. `solid` says whether the
    /// voxel with the given middle has something in it: see [`solid`].
    pub fn fill(&mut self, at: Vec3, solid: impl Fn(Vec3) -> bool) -> Cloud {
        self.reset();
        self.cost.fill(f32::INFINITY);
        self.heap.clear();
        // The four voxels round the grenade, or, in a hollow, those above.
        let m = SIDE / 2;
        for lift in 0..4 {
            for (x, y) in [(m - 1, m - 1), (m, m - 1), (m - 1, m), (m, m)] {
                let i = index([x, y, m + lift]);
                if self.open(at, i, &solid) {
                    self.reached(i, std::f32::consts::FRAC_1_SQRT_2 + lift as f32 * UP);
                }
            }
            if !self.heap.is_empty() {
                break;
            }
        }
        while self.core.len() < CORE
            && let Some((i, cost)) = self.nearest()
        {
            self.core.push(i as u16);
            self.around(at, i, cost, UP, DOWN, f32::INFINITY, &solid);
        }
        self.spread(at, &|p| !solid(p), fine(HIDES), fine(TOUCHES))
    }

    /// The cloud round the core.
    fn spread(&mut self, at: Vec3, open: &impl Fn(Vec3) -> bool, hides: u8, touches: u8) -> Cloud {
        self.cost.fill(f32::INFINITY);
        self.heap.clear();
        for i in std::mem::take(&mut self.core) {
            if self.open(at, i.into(), &|p| !open(p)) {
                self.reached(i.into(), 0.0);
            }
        }
        let most = f32::from(touches) / FINE;
        let mut reach = Box::new([FAR; CELLS]);
        let mut bounds = [[SIDE; 3], [0; 3]];
        while let Some((i, cost)) = self.nearest() {
            reach[i] = fine(cost);
            if reach[i] <= hides {
                let c = cell(i);
                bounds = [std::array::from_fn(|k| bounds[0][k].min(c[k])), std::array::from_fn(|k| bounds[1][k].max(c[k]))];
            }
            self.around(at, i, cost, 1.0, 1.0, most, &|p| !open(p));
        }
        Cloud { at, reach, hides, touches, bounds }
    }

    fn open(&mut self, at: Vec3, i: usize, solid: &impl Fn(Vec3) -> bool) -> bool {
        if self.known[i] == UNKNOWN {
            self.known[i] = if solid(middle(at, cell(i))) { SOLID } else { OPEN };
        }
        self.known[i] == OPEN
    }

    fn reached(&mut self, i: usize, cost: f32) {
        if cost < self.cost[i] - 1e-4 {
            self.cost[i] = cost;
            self.heap.push(Reverse(((cost * 1024.0) as u32, i as u16)));
        }
    }

    /// The nearest voxel that wasn't looked at yet.
    fn nearest(&mut self) -> Option<(usize, f32)> {
        while let Some(Reverse((key, i))) = self.heap.pop() {
            let cost = self.cost[usize::from(i)];
            if key <= (cost * 1024.0) as u32 {
                return Some((i.into(), cost));
            }
        }
        None
    }

    /// Goes on from a voxel to those next to it, but not round a corner.
    #[allow(clippy::too_many_arguments)]
    fn around(&mut self, at: Vec3, from: usize, cost: f32, up: f32, down: f32, most: f32, solid: &impl Fn(Vec3) -> bool) {
        let c = cell(from);
        let step = |axis: usize, by: i32| c[axis].checked_add_signed(by as isize).filter(|v| *v < SIDE);
        for (dz, tall) in [(0, 0.0), (1, up), (-1, down)] {
            for dy in -1..=1 {
                for dx in -1..=1 {
                    let (Some(x), Some(y), Some(z)) = (step(0, dx), step(1, dy), step(2, dz)) else { continue };
                    let next = cost + ((dx * dx + dy * dy) as f32 + tall * tall).sqrt();
                    let i = index([x, y, z]);
                    if next > most || next >= self.cost[i] - 1e-4 {
                        continue;
                    }
                    let sides = [(dx, [x, c[1], c[2]]), (dy, [c[0], y, c[2]]), (dz, [c[0], c[1], z])];
                    if self.open(at, i, solid) && sides.iter().all(|(d, side)| *d == 0 || self.open(at, index(*side), solid)) {
                        self.reached(i, next);
                    }
                }
            }
        }
    }
}

/// A standing player's eye and chest above their feet.
pub const EYE: f64 = 64.0;
pub const CHEST: f64 = 45.0;
/// The size of the squares that [`Views`] finds lines by.
const SQUARE: f64 = 160.0;

/// Two places from which players see each other when nothing is thrown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct View {
    pub a: u32,
    pub b: u32,
    /// Whether the head is in view, and the chest of who is at `b` and at `a`.
    pub head: bool,
    pub chests: [bool; 2],
}

/// Every view between places where players stand, to look up which of them a
/// smoke takes away.
pub struct Views {
    places: Vec<Vec3>,
    pub views: Vec<View>,
    /// The views over each square of the map: where each square's begin in `over`.
    corner: [f64; 2],
    size: [usize; 2],
    begins: Vec<u32>,
    over: Vec<u32>,
}

impl Views {
    /// `places` are players' feet, and `clear` says whether nothing of the map
    /// is between two points. Views longer than `longest` are left out.
    pub fn new(places: Vec<Vec3>, longest: f64, threads: usize, clear: impl Fn(Vec3, Vec3) -> bool + Sync) -> Self {
        let up = |p: Vec3, by: f64| [p[0], p[1], p[2] + by];
        let rows = std::sync::atomic::AtomicUsize::new(0);
        let look = || {
            let mut out = Vec::new();
            loop {
                let a = rows.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some(&p) = places.get(a) else { return out };
                for (b, &q) in places.iter().enumerate().skip(a + 1) {
                    if length(sub(q, p)) > longest {
                        continue;
                    }
                    let head = clear(up(p, EYE), up(q, EYE));
                    let chests = [clear(up(p, EYE), up(q, CHEST)), clear(up(q, EYE), up(p, CHEST))];
                    if head || chests != [false; 2] {
                        out.push(View { a: a as u32, b: b as u32, head, chests });
                    }
                }
            }
        };
        let mut views: Vec<View> = std::thread::scope(|scope| {
            let all: Vec<_> = (0..threads.max(1)).map(|_| scope.spawn(look)).collect();
            all.into_iter().flat_map(|t| t.join().expect("a thread that looks for views panicked")).collect()
        });
        views.sort_unstable_by_key(|v| (v.a, v.b));

        let range = |axis: usize| places.iter().map(|p| p[axis]).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
        let ((x0, x1), (y0, y1)) = (range(0), range(1));
        let mut out = Self { corner: [x0, y0], size: [x1 - x0, y1 - y0].map(|d| (d.max(0.0) / SQUARE) as usize + 1), places, views, begins: Vec::new(), over: Vec::new() };
        let mut lists = vec![Vec::new(); out.size[0] * out.size[1]];
        for (i, v) in out.views.iter().enumerate() {
            let (p, q) = (out.places[v.a as usize], out.places[v.b as usize]);
            out.squares(p, q, |s| lists[s].push(i as u32));
        }
        out.begins.push(0);
        for list in lists {
            out.over.extend(list);
            out.begins.push(out.over.len() as u32);
        }
        out
    }

    pub fn place(&self, i: u32) -> Vec3 {
        self.places[i as usize]
    }

    /// The squares a line goes over.
    fn squares(&self, p: Vec3, q: Vec3, mut each: impl FnMut(usize)) {
        let at = |v: Vec3, axis: usize| (v[axis] - self.corner[axis]) / SQUARE;
        let (x0, y0, x1, y1) = (at(p, 0), at(p, 1), at(q, 0), at(q, 1));
        let last = |axis: usize| self.size[axis] - 1;
        // Column by column.
        let ((x0, y0), (x1, y1)) = if x0 <= x1 { ((x0, y0), (x1, y1)) } else { ((x1, y1), (x0, y0)) };
        let slope = if x1 - x0 > 1e-9 { (y1 - y0) / (x1 - x0) } else { 0.0 };
        for x in x0 as usize..=(x1 as usize).min(last(0)) {
            let (mut from, mut to) = (y0, y1);
            if x1 - x0 > 1e-9 {
                from = y0 + slope * ((x as f64).max(x0) - x0);
                to = y0 + slope * ((x as f64 + 1.0).min(x1) - x0);
            }
            for y in from.min(to).max(0.0) as usize..=(from.max(to).max(0.0) as usize).min(last(1)) {
                each(y * self.size[0] + x);
            }
        }
    }

    /// The numbers of the views that `cloud` takes away: the head and the
    /// chest that could be seen no longer can.
    pub fn covered(&self, cloud: &Cloud) -> Vec<u32> {
        self.near(cloud).into_iter().filter(|i| self.hidden(&self.views[*i as usize], |a, b| cloud.blocks(a, b))).collect()
    }

    /// The numbers of the views that go over the smoke, in order.
    pub fn near(&self, cloud: &Cloud) -> Vec<u32> {
        let mut out = Vec::new();
        if cloud.bounds[0][0] > cloud.bounds[1][0] {
            return out;
        }
        let side = |axis: usize, end: usize| {
            let at = cloud.at[axis] - EDGE + (cloud.bounds[end][axis] + end) as f64 * VOXEL;
            ((at - self.corner[axis]) / SQUARE).floor()
        };
        let range = |axis: usize| (side(axis, 0).max(0.0) as usize, side(axis, 1).min(self.size[axis] as f64 - 1.0));
        let ((x0, x1), (y0, y1)) = (range(0), range(1));
        if x1 < 0.0 || y1 < 0.0 {
            return out;
        }
        for y in y0..=y1 as usize {
            for x in x0..=x1 as usize {
                let s = y * self.size[0] + x;
                out.extend_from_slice(&self.over[self.begins[s] as usize..self.begins[s + 1] as usize]);
            }
        }
        out.sort_unstable();
        out.dedup();
        out
    }

    /// Whether `blocks` takes away all that could be seen, both ways.
    pub fn hidden(&self, v: &View, blocks: impl Fn(Vec3, Vec3) -> bool) -> bool {
        let up = |i: u32, by: f64| {
            let p = self.place(i);
            [p[0], p[1], p[2] + by]
        };
        (!v.head || blocks(up(v.a, EYE), up(v.b, EYE)))
            && (!v.chests[0] || blocks(up(v.a, EYE), up(v.b, CHEST)))
            && (!v.chests[1] || blocks(up(v.b, EYE), up(v.a, CHEST)))
    }
}

/// How long a flashbang that goes off at `flash` blinds somebody with their
/// eye at `eye` who looks along `view` and has nothing in between, in seconds.
/// It is what `player_blind` says, so until the last of it is gone. A wall in
/// between leaves a fifth of it or nothing.
pub fn blinds(eye: Vec3, view: Vec3, flash: Vec3) -> f64 {
    let to = sub(flash, eye);
    let full = (5.359 - 0.001_785 * length(to)).max(0.0);
    let (Some(to), Some(view)) = (unit(to), unit(view)) else { return full };
    let facing = dot(to, view);
    // At 53, 72.5 and 101.5 degrees.
    full * if facing > 0.6 {
        1.0
    } else if facing > 0.3 {
        0.7
    } else if facing > -0.2 {
        0.4
    } else {
        0.2
    }
}

/// How far flames get from where a molotov and an incendiary burst.
pub const MOLOTOV: f64 = 150.0;
pub const INCENDIARY: f64 = 110.0;
/// How long a fire burns, in ticks.
pub const BURNS: i32 = 448;
/// The size of the squares of [`burns`].
pub const PATCH: f64 = 20.0;
/// How far up and down flames get from one patch to the next.
const CLIMB: f64 = 24.0;

/// The ground a fire that bursts at `at` can burn, as the middles of squares
/// of [`PATCH`]. `sweep` says how far a small box gets from a point by a way,
/// from 0 to 1, and is that of the grenade's own shapes.
pub fn burns(at: Vec3, far: f64, sweep: impl Fn(Vec3, Vec3) -> f64) -> Vec<Vec3> {
    let n = (far / PATCH) as i32;
    let side = (2 * n + 1) as usize;
    let mut seen = vec![false; side * side];
    let mut out = Vec::new();
    let mut next = std::collections::VecDeque::from([(0, 0, at)]);
    seen[n as usize * side + n as usize] = true;
    while let Some((i, j, from)) = next.pop_front() {
        out.push(from);
        for (di, dj) in [(1, 0), (-1, 0), (0, 1), (0, -1)] {
            let (a, b) = (i + di, j + dj);
            if f64::from(a * a + b * b).sqrt() * PATCH > far {
                continue;
            }
            let k = (b + n) as usize * side + (a + n) as usize;
            if seen[k] {
                continue;
            }
            // Over what is low, and down to the ground.
            let over = [from[0], from[1], from[2] + CLIMB];
            let way = [f64::from(di) * PATCH, f64::from(dj) * PATCH, 0.0];
            if sweep(over, way) < 1.0 {
                continue;
            }
            let down = sweep([over[0] + way[0], over[1] + way[1], over[2]], [0.0, 0.0, -2.0 * CLIMB]);
            if down < 1.0 {
                seen[k] = true;
                next.push_back((a, b, [over[0] + way[0], over[1] + way[1], over[2] - 2.0 * CLIMB * down]));
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Open ground at height 0, with walls where `wall` says.
    fn ground(wall: impl Fn(Vec3) -> bool) -> impl Fn(Vec3) -> bool {
        move |p| p[2] < HALF[2] || wall(p)
    }

    const REST: Vec3 = [3.0, -7.0, 2.03];

    #[test]
    fn a_frame_is_read_as_it_was_written() {
        let mut bytes = vec![0, 0, 24, 0, 0, 3, 1, 16, 15, 17, 5, 0, 0, 0, 0, 1, 0];
        bytes.extend([0x3c, 0, 0xff, 0, 0, 0, 0, 0, 0, 0x80, 0]);
        bytes.extend([1, 0, 3, 0, 1, 0, 0]);
        let frames = decode(&bytes).unwrap();
        assert_eq!(frames[0].sources, [Source { cell: [16, 15, 17], strength: 5 }]);
        assert_eq!(frames[0].tiles, [Tile { index: 0x3c, solid: 0x8000_0000_0000_00ff }]);
        assert_eq!((frames[1].number, frames[1].fading, frames[1].tiles.len()), (1, true, 0));
        assert!(decode(&bytes[..bytes.len() - 1]).is_err());
        assert!(decode(&bytes[..12]).is_err());
        assert!(decode(&[0, 0, 3, 0, 0, 4, 0]).is_err());
        assert!(decode(&[]).unwrap().is_empty());
    }

    #[test]
    fn a_tile_has_its_voxels_in_turns_of_x_y_and_z() {
        // Tile 0b111_100: x 0b10, y 0b10, z 0b11.
        let t = Tile { index: 0b111_100, solid: 1 << 0b001_010 };
        let solid: Vec<_> = t.voxels().filter(|v| v.1).map(|v| v.0).collect();
        assert_eq!(solid, [[8 + 2, 8 + 1, 12]]);
        assert_eq!(t.voxels().count(), 64);
    }

    #[test]
    fn on_open_ground_it_is_a_dome() {
        let c = Filler::default().fill(REST, ground(|_| false));
        let at = |x: f64, y: f64, z: f64| [REST[0] + x, REST[1] + y, REST[2] + z];
        assert!(c.blocks(at(-600.0, 0.0, 62.0), at(600.0, 0.0, 62.0)));
        assert!(c.blocks(at(-600.0, 90.0, 62.0), at(600.0, 90.0, 62.0)));
        assert!(!c.blocks(at(-600.0, 200.0, 62.0), at(600.0, 200.0, 62.0)));
        assert!(!c.blocks(at(-600.0, 0.0, 250.0), at(600.0, 0.0, 250.0)));
        // Neither end has got to the smoke.
        assert!(!c.blocks(at(-600.0, 0.0, 62.0), at(-300.0, 0.0, 62.0)));
        // The same both ways, and in a line along the grid.
        assert!(c.blocks(at(0.0, 0.0, 500.0), at(0.0, 0.0, 5.0)));
        assert!(c.holds(at(0.0, 0.0, 30.0)) && !c.holds(at(0.0, 0.0, -30.0)) && !c.holds(at(900.0, 0.0, 0.0)));
        assert!((3e6..6e6).contains(&c.volume()), "{}", c.volume());
        // To touch it is easier than to be hidden by it.
        let edge = (0..300).filter(|y| c.blocks(at(-600.0, f64::from(*y), 62.0), at(600.0, f64::from(*y), 62.0))).count();
        let touch = (0..300).filter(|y| c.touches(at(-600.0, f64::from(*y), 62.0), at(600.0, f64::from(*y), 62.0))).count();
        assert!(touch > edge, "{touch} {edge}");
    }

    #[test]
    fn a_wall_holds_it_and_a_corridor_makes_it_longer() {
        let mut f = Filler::default();
        let c = f.fill(REST, ground(|p| p[0] > 60.0));
        assert!(!c.holds([75.0, REST[1], 40.0]));
        let open = f.fill(REST, ground(|_| false));
        let hall = f.fill(REST, ground(|p| p[1].abs() > 40.0 || p[2] > 90.0));
        let longest = |c: &Cloud| c.bounds[1][0] - c.bounds[0][0];
        assert!(longest(&hall) > longest(&open) + 4, "{} {}", longest(&hall), longest(&open));
        // A closed box holds what fits.
        let shut = f.fill(REST, ground(|p| p[0].abs() > 40.0 || p[1].abs() > 40.0 || p[2] > 60.0));
        assert!(shut.volume() > 0.0 && shut.volume() <= 5.0 * 5.0 * 3.0 * VOXEL.powi(3));
        // And nothing is where there is no room.
        let none = f.fill(REST, |_| true);
        assert_eq!(none.volume(), 0.0);
        assert!(!none.blocks([-500.0, 0.0, 10.0], [500.0, 0.0, 10.0]));
    }

    #[test]
    fn a_demos_smoke_stays_in_its_tiles() {
        let source = |x, y| Source { cell: [x, y, 16], strength: 5 };
        // The tile at the middle, its lowest layer solid.
        let solid = (0..64).filter(|i| spread(*i)[2] == 0).map(|i| 1u64 << i).sum();
        let t = Tile { index: 0b111_000_000, solid };
        let frames = [Frame { number: 0, fading: false, sources: vec![source(16, 16), source(18, 18)], tiles: vec![t] }];
        let c = Cloud::seen_in(&mut Filler::default(), [0.0; 3], &frames);
        assert!(!c.holds([10.0, 10.0, 10.0]), "the sources are in the solid layer");
        let above = [Frame { sources: vec![Source { cell: [17, 17, 17], strength: 5 }, Source { cell: [30, 30, 30], strength: 5 }], ..frames[0].clone() }];
        let c = Cloud::seen_in(&mut Filler::default(), [0.0; 3], &above);
        assert!(c.volume() > 0.0 && c.volume() < 48.0 * VOXEL.powi(3));
        assert!(!c.holds([-10.0, 30.0, 30.0]) && !c.holds([290.0, 290.0, 290.0]), "it never got there");
        assert!(c.blocks([-100.0, 30.0, 30.0], [200.0, 30.0, 30.0]));
        assert!(!c.blocks([-100.0, 30.0, 10.0], [200.0, 30.0, 10.0]));
    }

    #[test]
    fn a_smoke_takes_the_views_over_it() {
        let places = vec![[-500.0, 0.0, 0.0], [500.0, 0.0, 0.0], [-500.0, 400.0, 0.0], [500.0, 400.0, 0.0]];
        let views = Views::new(places, 2000.0, 2, |_, _| true);
        assert_eq!(views.views.len(), 6);
        let c = Filler::default().fill([0.0, 0.0, 2.03], ground(|_| false));
        let covered: Vec<_> = views.covered(&c).into_iter().map(|i| (views.views[i as usize].a, views.views[i as usize].b)).collect();
        assert_eq!(covered, [(0, 1)]);
        assert!(views.near(&c).len() >= covered.len());
        // Only what could be seen before counts.
        let shut = Views::new(vec![[-500.0, 0.0, 0.0], [500.0, 0.0, 0.0]], 2000.0, 1, |_, _| false);
        assert!(shut.covered(&c).is_empty());
    }

    #[test]
    fn a_flash_blinds_by_distance_and_by_where_one_looks() {
        let to = [1000.0, 0.0, 0.0];
        assert!((blinds([0.0; 3], [1.0, 0.0, 0.0], to) - 3.574).abs() < 1e-9);
        assert!((blinds([0.0; 3], [0.0, 1.0, 0.0], to) - 3.574 * 0.4).abs() < 1e-9);
        assert!((blinds([0.0; 3], [-1.0, 0.0, 0.0], to) - 3.574 * 0.2).abs() < 1e-9);
        assert_eq!(blinds([0.0; 3], [1.0, 0.0, 0.0], [4000.0, 0.0, 0.0]), 0.0);
    }

    #[test]
    fn a_fire_stays_on_its_side_of_a_wall() {
        // Ground at height 0 and a wall at x 50.
        let sweep = |from: Vec3, by: Vec3| {
            if by[2] < 0.0 { (from[2] / -by[2]).min(1.0) } else if by[0] > 0.0 && from[0] < 50.0 && from[0] + by[0] > 50.0 { 0.5 } else { 1.0 }
        };
        let all = burns([0.0; 3], INCENDIARY, sweep);
        assert!(all.iter().all(|p| p[0] < 50.0 && p[2] == 0.0 && length(*p) <= INCENDIARY));
        assert!(all.iter().any(|p| p[0] < -90.0));
    }
}
