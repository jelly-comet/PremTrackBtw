//! The light that does not change while a film runs, worked out once a map:
//! which walls the sun reaches, how much sky each spot sees, and the light
//! walls throw on each other.

use std::collections::HashMap;
use std::path::Path;

use rayon::prelude::*;

use super::palette::{Coat, Palette, Stuff};
use super::wide::{Wide, Whole, whole};
use crate::world::{V3, World, add, cross, dot, length, scale, sub, unit};

/// Grow this when the light would come out differently, so that kept files
/// are made anew.
const VERSION: u32 = 9;
/// The size of a dot of baked light, in game units.
const DOT: f32 = 8.0;
/// Two walls that look the same way, this close behind each other, are layers of one.
const LAYER: f32 = 6.0;
/// The sun's shadow picture is this many dots wide and high.
const SHADOW: usize = 4096;
/// Shadow dots in one block that is known to be all lit or all dark.
const BLOCK: usize = 8;

/// Connected triangles that face about the same way: one patch of light and
/// one material.
#[derive(Clone)]
pub struct Chart {
    /// The axis it faces most; light is laid out along the other two.
    pub axis: u8,
    pub coat: Coat,
    /// Where its foot is, for the skirting; far below when it has none.
    pub foot: f32,
    /// Texture lies turned by a quarter.
    pub turned: bool,
    /// The light: where it starts in the list, how wide and high it is, and
    /// how places become dots.
    pub first: u32,
    pub wide: u32,
    pub high: u32,
    pub from: [f32; 2],
    pub dots: f32,
}

/// What drawing needs to know of a triangle, in the order of the map's tree.
#[derive(Clone)]
pub struct Face {
    pub normal: V3,
    /// How far the triangle's plane is from the map's middle, along `normal`.
    pub far: f32,
    pub chart: u32,
    /// For each side, how far a point is inside of it, from its two
    /// coordinates across `axis`; huge for sides that do not stand out.
    pub rims: [[f32; 3]; 3],
    /// Rough maps have walls in the same place twice. By this factor, a hair
    /// above 1, each chart counts as nearer, so that the same one always shows.
    pub nearer: f32,
}

/// The sky's and the walls' light on a spot, each from 0 to 65535 after a
/// square root; and how much the surface faces the sun, from 0 to 16383,
/// times 4, plus what the sun does there: [`DARK`], [`SUNNY`] or [`MIXED`].
pub type Dot = [u16; 4];
pub const DARK: u16 = 0;
pub const SUNNY: u16 = 1;
pub const MIXED: u16 = 2;

/// Light brighter than this is cut.
pub const BRIGHTEST: f32 = 4.0;

pub struct Baked {
    pub charts: Vec<Chart>,
    pub faces: Vec<Face>,
    /// Where each of the map's triangles is in `faces`.
    pub places: Vec<u32>,
    pub light: Vec<Dot>,
    pub shadow: Shadow,
}

impl Baked {
    /// The light a wall throws back from a point on it to someone who looks
    /// along `way`. Faces are in the tree's order, so the triangle is looked
    /// up by `places`.
    pub fn shine(&self, triangle: u32, at: V3, way: V3, palette: &Palette) -> V3 {
        let face = &self.faces[self.places[triangle as usize] as usize];
        let chart = &self.charts[face.chart as usize];
        if dot(face.normal, way) > 0.0 {
            // From behind, as the outside of a roof from the room below it.
            let colour = paler(chart.coat.colour);
            return [0, 1, 2].map(|i| colour[i] * palette.indoors[i]);
        }
        let [u, v] = across(at, chart.axis);
        let x = (((u - chart.from[0]) * chart.dots + 0.5).max(0.0) as u32).min(chart.wide - 1);
        let y = (((v - chart.from[1]) * chart.dots + 0.5).max(0.0) as u32).min(chart.high - 1);
        let [r, g, b, _] = self.light[(chart.first + y * chart.wide + x) as usize];
        let facing = dot(face.normal, self.shadow.way);
        let sun = if facing > 0.0 && self.shadow.lit(add(at, face.normal)) { facing / std::f32::consts::PI } else { 0.0 };
        let sky = [r, g, b].map(|v| (f32::from(v) / 65535.0).powi(2) * BRIGHTEST);
        let colour = paler(chart.coat.colour);
        [0, 1, 2].map(|i| colour[i] * (sky[i] + palette.sun[i] * sun))
    }
}

/// The two coordinates across an axis.
#[inline(always)]
pub fn across(p: V3, axis: u8) -> [f32; 2] {
    match axis {
        0 => [p[1], p[2]],
        1 => [p[0], p[2]],
        _ => [p[0], p[1]],
    }
}

/// How far towards the sun the first thing in its light is, over the map.
pub struct Shadow {
    pub way: V3,
    pub right: V3,
    pub up: V3,
    pub from: [f32; 2],
    /// Dots per game unit.
    pub dots: f32,
    pub near: Vec<f32>,
    /// For each block with the dots around it: the farthest and nearest.
    pub blocks: Vec<[f32; 2]>,
}

impl Shadow {
    fn new(world: &World, way: V3) -> Shadow {
        let right = unit(cross([0.0, 0.0, 1.0], way));
        let up = cross(way, right);
        let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
        for &p in &world.points {
            for (i, v) in [dot(p, right), dot(p, up)].into_iter().enumerate() {
                low[i] = low[i].min(v);
                high[i] = high[i].max(v);
            }
        }
        let size = (high[0] - low[0]).max(high[1] - low[1]).max(1.0);
        let dots = (SHADOW as f32 - 2.0 * BLOCK as f32) / size;
        let from = [0, 1].map(|i| low[i] - BLOCK as f32 / dots);
        let mut shadow = Shadow { way, right, up, from, dots, near: vec![f32::MIN; SHADOW * SHADOW], blocks: Vec::new() };
        shadow.fill(world);
        shadow
    }

    /// Where a point is in the shadow picture, and how far towards the sun.
    #[inline(always)]
    pub fn place(&self, p: V3) -> V3 {
        [(dot(p, self.right) - self.from[0]) * self.dots, (dot(p, self.up) - self.from[1]) * self.dots, dot(p, self.way)]
    }

    fn fill(&mut self, world: &World) {
        let corners: Vec<[V3; 3]> = (0..world.triangles.len() as u32).map(|t| world.corners(t).map(|p| self.place(p))).collect();
        const ROWS: usize = 128;
        self.near.par_chunks_mut(SHADOW * ROWS).enumerate().for_each(|(band, near)| {
            let from = (band * ROWS) as f32;
            corners.iter().for_each(|&c| cast(near, SHADOW, ROWS, from, c));
        });
        let side = SHADOW / BLOCK;
        let own: Vec<[f32; 2]> = (0..side * side)
            .into_par_iter()
            .map(|i| {
                let (x, y) = (i % side * BLOCK, i / side * BLOCK);
                let mut range = [f32::MAX, f32::MIN];
                for row in y..y + BLOCK {
                    for &z in &self.near[row * SHADOW + x..row * SHADOW + x + BLOCK] {
                        range = [range[0].min(z), range[1].max(z)];
                    }
                }
                range
            })
            .collect();
        self.blocks = (0..side * side)
            .into_par_iter()
            .map(|i| {
                let (x, y) = ((i % side) as i32, (i / side) as i32);
                let mut range = [f32::MAX, f32::MIN];
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (x, y) = ((x + dx).clamp(0, side as i32 - 1) as usize, (y + dy).clamp(0, side as i32 - 1) as usize);
                        let o = own[y * side + x];
                        range = [range[0].min(o[0]), range[1].max(o[1])];
                    }
                }
                range
            })
            .collect();
    }

    /// Whether the sun reaches a spot, yes or no.
    fn lit(&self, p: V3) -> bool {
        let [x, y, z] = self.place(p);
        let (x, y) = (x as usize, y as usize);
        x >= SHADOW || y >= SHADOW || self.near[y * SHADOW + x] <= z + 4.0
    }

    /// How much of the sun reaches a spot on a wall that faces `normal`, from
    /// 0 to 1: sharp where the wall that casts the shadow is near, soft where
    /// it is far.
    #[inline(always)]
    pub fn soft(&self, p: V3, normal: V3) -> f32 {
        let toward = dot(normal, self.way);
        let normal = if toward < 0.0 { scale(normal, -1.0) } else { normal };
        let [x, y, z] = self.place(add(p, scale(normal, 1.0)));
        let z = z + 1.0;
        if !(x >= 0.0 && y >= 0.0 && x < SHADOW as f32 && y < SHADOW as f32) {
            return 1.0;
        }
        let [low, high] = self.blocks[(y as usize / BLOCK) * (SHADOW / BLOCK) + x as usize / BLOCK];
        if high <= z {
            return 1.0;
        }
        if low > z + 90.0 {
            return 0.0;
        }
        let mut lit = 0.0;
        edge(self, [x, y, z], normal, &mut lit);
        lit
    }

    /// The dots of eight places in the shadow picture, kept inside it.
    #[inline(always)]
    fn dots(&self, x: Wide, y: Wide) -> Whole {
        let most = SHADOW as f32 - 2.0;
        let (x, y) = (x.between(0.0, most).whole(), y.between(0.0, most).whole());
        whole(|i| (y[i] * SHADOW as i32 + x[i]) as u32)
    }

    #[inline(always)]
    fn at(&self, dots: &Whole, step: usize) -> Wide {
        Wide::from(|i| self.near[dots[i] as usize + step])
    }
}

/// How much of the sun gets past an edge to a place in the shadow picture.
#[inline(always)]
fn edge_body(shadow: &Shadow, [x, y, z]: V3, normal: V3, out: &mut f32) {
    // The wall itself comes nearer to the sun on one side of the spot.
    let lean = 1.0 / (dot(normal, shadow.way).abs().max(0.12) * shadow.dots);
    let (lx, ly) = (-dot(normal, shadow.right) * lean, -dot(normal, shadow.up) * lean);
    let slack = 0.35 * (lx.abs() + ly.abs());
    // How far away the walls in the way are.
    let (dx, dy) = (Wide::from(|i| DISC[2 * i][0] * 5.0), Wide::from(|i| DISC[2 * i][1] * 5.0));
    let far = shadow.at(&shadow.dots(dx + x, dy + y), 0) - (dx * lx + dy * ly + (z + 2.0 * slack));
    let (mut sum, mut count) = (0.0, 0.0);
    for far in far.0 {
        if far > 0.0 {
            sum += far;
            count += 1.0;
        }
    }
    if count == 0.0 {
        *out = 1.0;
        return;
    }
    let wide = (sum / count * 0.020 * shadow.dots).clamp(0.9, 7.0);
    let one = Wide::of(1.0);
    let mut lit = Wide::of(0.0);
    for part in [0, 8] {
        let (dx, dy) = (Wide::from(|i| DISC[part + i][0] * wide), Wide::from(|i| DISC[part + i][1] * wide));
        let (px, py) = ((dx + (x - 0.5)).max(Wide::of(0.0)), (dy + (y - 0.5)).max(Wide::of(0.0)));
        let n = shadow.dots(px, py);
        let (u, v) = (px - px.floor(), py - py.floor());
        let z = dx * lx + dy * ly + (z + slack);
        let is = |step: usize| z.at_least(shadow.at(&n, step)).pick(one, Wide::of(0.0));
        lit = lit + is(0).mix(is(1), u).mix(is(SHADOW).mix(is(SHADOW + 1), u), v);
    }
    *out = lit.0.iter().sum::<f32>() / 16.0;
}
super::widely!(edge, edge_wide, edge_body, (shadow: &Shadow, place: V3, normal: V3, out: &mut f32));

/// Draws a triangle into a shadow picture that starts at row `from`, keeping
/// what is nearest to the sun.
pub fn cast(near: &mut [f32], wide: usize, rows: usize, from: f32, [a, b, c]: [V3; 3]) {
    let (low, high) = (a[1].min(b[1]).min(c[1]), a[1].max(b[1]).max(c[1]));
    if high < from || low > from + rows as f32 {
        return;
    }
    let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
    if area.abs() < 1e-6 {
        return;
    }
    let over = 1.0 / area;
    let left = a[0].min(b[0]).min(c[0]).floor().max(0.0) as usize;
    let right = (a[0].max(b[0]).max(c[0]).ceil().max(0.0) as usize).min(wide - 1);
    if left > right {
        return;
    }
    // The shares of b and c, growing evenly over the picture.
    let (ux, uy) = ((c[1] - a[1]) * over, -(c[0] - a[0]) * over);
    let (vx, vy) = (-(b[1] - a[1]) * over, (b[0] - a[0]) * over);
    let (u0, v0) = (-(a[0] * ux + a[1] * uy), -(a[0] * vx + a[1] * vy));
    let top = (low.floor().max(from) - from) as usize;
    let bottom = ((high.ceil() - from) as usize).min(rows - 1);
    for y in top..=bottom {
        let py = from + y as f32 + 0.5;
        let (u, v) = (u0 + py * uy, v0 + py * vy);
        for (i, dot) in near[y * wide + left..=y * wide + right].iter_mut().enumerate() {
            let px = (left + i) as f32 + 0.5;
            let (s, t) = (u + px * ux, v + px * vx);
            let z = a[2] + (b[2] - a[2]) * s + (c[2] - a[2]) * t;
            let inside = s >= -1e-4 && t >= -1e-4 && s + t <= 1.0001;
            *dot = if inside && z > *dot { z } else { *dot };
        }
    }
}

/// Places spread evenly over a disc.
static DISC: [[f32; 2]; 16] = [
    [0.177, 0.0], [-0.226, 0.207], [0.035, -0.394], [0.284, 0.371], [-0.522, -0.093], [0.495, -0.315], [-0.168, 0.615], [-0.315, -0.607],
    [0.676, 0.249], [-0.700, 0.328], [0.314, -0.746], [0.274, 0.802], [-0.760, -0.444], [0.871, -0.198], [-0.509, 0.779], [-0.153, -0.960],
];

/// Turns a map into charts, works out their light, or reads it from the last
/// time.
pub fn bake(world: &World, palette: &Palette, map: &str, kept: &Path) -> Baked {
    let shadow = Shadow::new(world, palette.sun_way);
    let mut plan = Layout::new(world, palette);
    let mark = mark(world, palette);
    let file = kept.join(format!("{map}.light"));
    let light = match read(&file, mark, plan.dots) {
        Some((light, flips)) => {
            plan.flips = flips;
            plan.turn();
            light
        }
        None => {
            plan.find_sides(world);
            plan.turn();
            let light = plan.light(world, palette, &shadow);
            let _ = write(&file, mark, &light, &plan.flips);
            light
        }
    };
    let rims = plan.rims(world);
    let faces = world
        .order
        .iter()
        .map(|&t| {
            let t = t as usize;
            let normal = plan.normals[t];
            let chart = plan.chart_of[t];
            Face { normal, far: dot(normal, world.corners(t as u32)[0]), chart, rims: rims[t], nearer: 1.0 + (chart.wrapping_mul(0x9E37_79B1) >> 27) as f32 * 4e-6 }
        })
        .collect();
    let mut places = vec![0; world.order.len()];
    world.order.iter().enumerate().for_each(|(i, &t)| places[t as usize] = i as u32);
    Baked { charts: plan.charts, faces, places, light, shadow }
}

/// A wall's colour as it shows on other walls: a street of one colour would
/// otherwise glow in it.
fn paler(c: V3) -> V3 {
    let grey = dot(c, [0.3, 0.55, 0.15]);
    c.map(|v| v * 0.55 + grey * 0.45)
}

/// A number that changes when the map or its look does.
fn mark(world: &World, palette: &Palette) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64 ^ u64::from(VERSION);
    let mut eat = |v: u32| h = (h ^ u64::from(v)).wrapping_mul(0x0100_0000_01b3);
    world.points.iter().flatten().for_each(|v| eat(v.to_bits()));
    let coats = palette.walls.iter().chain(&palette.props).chain([
        &palette.thin, &palette.skirting, &palette.floor, &palette.wild, &palette.flat_roof, &palette.roof, &palette.ceiling,
    ]);
    let colours = coats.map(|c| c.colour).chain([palette.sun_way, palette.sun, palette.zenith, palette.horizon, palette.glow, palette.indoors]);
    colours.flatten().for_each(|v| eat(v.to_bits()));
    h
}

fn write(file: &Path, mark: u64, light: &[Dot], flips: &[bool]) -> std::io::Result<()> {
    if let Some(folder) = file.parent() {
        std::fs::create_dir_all(folder)?;
    }
    let mut data = Vec::with_capacity(light.len() * 8 + flips.len() + 16);
    data.extend(mark.to_le_bytes());
    data.extend((light.len() as u64).to_le_bytes());
    data.extend(light.iter().flatten().flat_map(|v| v.to_le_bytes()));
    data.extend(flips.iter().map(|&f| u8::from(f)));
    // Under another name first, so that a half-written file is never read.
    let part = file.with_extension(format!("part{}", std::process::id()));
    std::fs::write(&part, data)?;
    std::fs::rename(part, file)
}

fn read(file: &Path, mark: u64, dots: usize) -> Option<(Vec<Dot>, Vec<bool>)> {
    let data = std::fs::read(file).ok()?;
    let word = |i: usize| Some(u64::from_le_bytes(data.get(i..i + 8)?.try_into().ok()?));
    if (word(0)? != mark && std::env::var_os("LOOK_STALE").is_none()) || word(8)? != dots as u64 {
        return None;
    }
    let (light, flips) = data[16..].split_at_checked(dots * 8)?;
    let light = light.chunks_exact(8).map(|d| [0, 2, 4, 6].map(|i| u16::from_le_bytes([d[i], d[i + 1]]))).collect();
    Some((light, flips.iter().map(|&f| f != 0).collect()))
}

/// How the light is laid out over the map.
struct Layout {
    charts: Vec<Chart>,
    chart_of: Vec<u32>,
    normals: Vec<V3>,
    /// The triangles of each chart.
    members: Vec<Vec<u32>>,
    /// The same corner has the same number in every triangle.
    welded: Vec<[u32; 3]>,
    /// Charts whose triangles were drawn inside out.
    flips: Vec<bool>,
    dots: usize,
}

/// A spot whose light is worked out.
#[derive(Clone, Copy)]
struct Spot {
    dot: u32,
    at: V3,
    normal: V3,
}

impl Layout {
    fn new(world: &World, palette: &Palette) -> Layout {
        let count = world.triangles.len();
        let mut numbers: HashMap<[i32; 3], u32> = HashMap::with_capacity(world.points.len());
        let corner: Vec<u32> = world
            .points
            .iter()
            .map(|p| {
                let n = numbers.len() as u32;
                *numbers.entry(p.map(|v| (v * 8.0).round() as i32)).or_insert(n)
            })
            .collect();
        let welded: Vec<[u32; 3]> = world.triangles.iter().map(|t| t.map(|p| corner[p as usize])).collect();
        let normals: Vec<V3> = (0..count as u32)
            .map(|t| {
                let [a, b, c] = world.corners(t);
                unit(cross(sub(b, a), sub(c, a)))
            })
            .collect();
        let beside = neighbours(&welded);
        let axis = |n: V3| (0..3).max_by(|&a, &b| n[a].abs().total_cmp(&n[b].abs())).expect("three axes") as u8;

        // Things that hang together, to tell crates from houses.
        let mut thing: Vec<u32> = (0..numbers.len() as u32).collect();
        fn root(thing: &mut [u32], mut i: u32) -> u32 {
            while thing[i as usize] != i {
                thing[i as usize] = thing[thing[i as usize] as usize];
                i = thing[i as usize];
            }
            i
        }
        for t in &welded {
            let a = root(&mut thing, t[0]);
            for &p in &t[1..] {
                let b = root(&mut thing, p);
                thing[b as usize] = a;
            }
        }
        let mut boxes: HashMap<u32, (V3, V3)> = HashMap::new();
        for (t, corners) in welded.iter().enumerate() {
            let b = boxes.entry(root(&mut thing, corners[0])).or_insert(([f32::MAX; 3], [f32::MIN; 3]));
            for p in world.corners(t as u32) {
                for i in 0..3 {
                    b.0[i] = b.0[i].min(p[i]);
                    b.1[i] = b.1[i].max(p[i]);
                }
            }
        }
        let ground = Ground::new(world, &normals);

        let mut chart_of = vec![u32::MAX; count];
        let (mut charts, mut members) = (Vec::new(), Vec::new());
        let mut dots = 0usize;
        for seed in 0..count {
            if chart_of[seed] != u32::MAX {
                continue;
            }
            let id = charts.len() as u32;
            let face = normals[seed];
            let (axis_, side) = (axis(face), face[axis(face) as usize] > 0.0);
            let mut group = vec![seed as u32];
            chart_of[seed] = id;
            let mut next = 0;
            while next < group.len() {
                let t = group[next] as usize;
                next += 1;
                for &o in beside[t].iter().filter(|&&o| o != u32::MAX) {
                    let n = normals[o as usize];
                    let fits = axis(n) == axis_ && (n[axis_ as usize] > 0.0) == side && dot(n, normals[t]) > 0.90 && dot(n, face) > 0.80;
                    if chart_of[o as usize] == u32::MAX && fits {
                        chart_of[o as usize] = id;
                        group.push(o);
                    }
                }
            }
            let (mut low, mut high, mut middle, mut area) = ([f32::MAX; 3], [f32::MIN; 3], [0.0; 3], 0.0f32);
            for &t in &group {
                let [a, b, c] = world.corners(t);
                let size = length(cross(sub(b, a), sub(c, a))) / 2.0;
                area += size;
                for p in [a, b, c] {
                    middle = add(middle, scale(p, size / 3.0));
                    for i in 0..3 {
                        low[i] = low[i].min(p[i]);
                        high[i] = high[i].max(p[i]);
                    }
                }
            }
            let middle = scale(middle, 1.0 / area.max(1e-6));
            let (u, v) = (across(low, axis_), across(high, axis_));
            let size = (v[0] - u[0]).max(v[1] - u[1]);
            // Roofs and the plains around a map are seen from afar, and tiny
            // things need no more than their four corners.
            let dot_size = if !(14.0..3200.0).contains(&size) || (size > 200.0 && ground.above(middle) > 300.0) { DOT * 2.0 } else { DOT };
            // Dots lie on the same grid all over the map, so light goes on
            // over the seam between two charts of one wall.
            let from = u.map(|v| (v / dot_size - 0.5).floor() * dot_size + 0.5 * dot_size);
            let [wide, high_] = [0, 1].map(|i| ((v[i] - from[i]) / dot_size).ceil().max(1.0) as u32 + 1);
            let body = boxes[&root(&mut thing, welded[seed][0])];
            let (coat, foot) = dress(palette, &ground, face, middle, (low, high), area, body);
            charts.push(Chart {
                axis: axis_,
                coat,
                foot,
                turned: axis_ == 2 && face[0].abs() > face[1].abs(),
                first: dots as u32,
                wide,
                high: high_,
                from,
                dots: 1.0 / dot_size,
            });
            dots += (wide * high_) as usize;
            members.push(group);
        }
        let flips = vec![false; charts.len()];
        Layout { charts, chart_of, normals, members, welded, flips, dots }
    }

    /// Finds charts that were drawn inside out: from their front one sees the
    /// backs of other walls.
    fn find_sides(&mut self, world: &World) {
        let normals = &self.normals;
        self.flips = self
            .members
            .par_iter()
            .map(|group| {
                let mut backs = [0.0f32; 2];
                let mut rays = 0;
                for &t in group.iter().step_by((group.len() / 4).max(1)).take(5) {
                    let [a, b, c] = world.corners(t);
                    let at = scale(add(add(a, b), c), 1.0 / 3.0);
                    for (side, sign) in [1.0, -1.0].into_iter().enumerate() {
                        let n = scale(normals[t as usize], sign);
                        for i in 0..10 {
                            let way = over_dome(n, i, 10, 0.3);
                            if let Some(stop) = world.ray(add(at, n), way, 1e4) {
                                backs[side] += f32::from(dot(normals[stop.triangle as usize], way) > 0.0);
                            }
                        }
                    }
                    rays += 10;
                }
                backs[0] - backs[1] > 0.35 * rays as f32
            })
            .collect();
    }

    /// Turns the charts found inside out.
    fn turn(&mut self) {
        for (group, _) in self.members.iter().zip(&self.flips).filter(|(_, f)| **f) {
            for &t in group {
                self.normals[t as usize] = scale(self.normals[t as usize], -1.0);
            }
        }
    }

    /// The spots of a chart that lie on it, or just beside.
    fn spots(&self, world: &World, c: usize) -> Vec<Spot> {
        let chart = &self.charts[c];
        let (wide, high) = (chart.wide as usize, chart.high as usize);
        let mut best: Vec<(f32, Spot)> = vec![(1.6 * 1.6, Spot { dot: 0, at: [0.0; 3], normal: [0.0; 3] }); wide * high];
        // Corners shared by triangles that hardly turn get a normal between them.
        let mut round: HashMap<u32, V3> = HashMap::new();
        for &t in &self.members[c] {
            let [a, b, c] = world.corners(t);
            let size = length(cross(sub(b, a), sub(c, a)));
            for p in self.welded[t as usize] {
                let n = round.entry(p).or_insert([0.0; 3]);
                *n = add(*n, scale(self.normals[t as usize], size));
            }
        }
        for &t in &self.members[c] {
            let corners = world.corners(t);
            let flat = corners.map(|p| {
                let [u, v] = across(p, chart.axis);
                [(u - chart.from[0]) * chart.dots, (v - chart.from[1]) * chart.dots]
            });
            let bends = self.welded[t as usize].map(|p| unit(round[&p]));
            let range = |i: usize, most: usize| {
                let (low, high) = (flat[0][i].min(flat[1][i]).min(flat[2][i]), flat[0][i].max(flat[1][i]).max(flat[2][i]));
                ((low - 1.0).ceil().max(0.0) as usize, ((high + 1.0).floor().max(0.0) as usize).min(most - 1))
            };
            let ((left, right), (top, bottom)) = (range(0, wide), range(1, high));
            for y in top..=bottom {
                for x in left..=right {
                    let (share, off) = nearest_share([x as f32, y as f32], flat);
                    let i = y * wide + x;
                    if off < best[i].0 {
                        let mix = |v: [V3; 3]| add(add(scale(v[0], share[0]), scale(v[1], share[1])), scale(v[2], share[2]));
                        best[i] = (off, Spot { dot: chart.first + i as u32, at: mix(corners), normal: unit(mix(bends)) });
                    }
                }
            }
        }
        best.into_iter().filter(|b| b.1.normal != [0.0; 3]).map(|b| b.1).collect()
    }

    /// How deep a spot lies under other layers of its own wall. Rough maps have
    /// some with gaps in them, and what shows there is lit like the wall around it.
    fn under(&self, world: &World, at: V3, normal: V3) -> f32 {
        let mut deep = 0.0;
        for _ in 0..3 {
            let Some(stop) = world.ray(add(at, scale(normal, deep + 0.05)), normal, LAYER) else { break };
            if dot(self.normals[stop.triangle as usize], normal) < 0.9 {
                break;
            }
            deep += stop.distance + 0.05;
        }
        deep
    }

    /// Works out all light, in two rounds: the second round's walls shine
    /// with what the first round found.
    fn light(&self, world: &World, palette: &Palette, shadow: &Shadow) -> Vec<Dot> {
        let spots: Vec<Vec<Spot>> = (0..self.charts.len()).into_par_iter().map(|c| self.spots(world, c)).collect();
        let used: usize = spots.iter().map(Vec::len).sum();
        let rays = (56_000_000 / used.max(1)).clamp(10, 32);
        if std::env::var_os("LOOK_TIMES").is_some() { eprintln!("{} charts, {} dots, {} spots, {} rays", self.charts.len(), self.dots, used, rays); }
        let first = self.gather(world, palette, shadow, &spots, rays.min(16) / 2, None);
        self.gather(world, palette, shadow, &spots, rays, Some(&first))
            .into_iter()
            .zip(self.facing(&spots, shadow))
            .map(|(l, sun)| {
                let pack = |v: f32| ((v / BRIGHTEST).clamp(0.0, 1.0).sqrt() * 65535.0) as u16;
                [pack(l[0]), pack(l[1]), pack(l[2]), sun]
            })
            .collect()
    }

    /// How much each spot faces the sun, and whether all of its surroundings
    /// are in the sun or in the shade, as the last part of a [`Dot`].
    fn facing(&self, spots: &[Vec<Spot>], shadow: &Shadow) -> Vec<u16> {
        let mut out = vec![1 << 15 | MIXED; self.dots];
        let each: Vec<Vec<u16>> = self
            .charts
            .par_iter()
            .zip(spots)
            .map(|(chart, spots)| {
                let half = 0.5 / chart.dots;
                spots
                    .iter()
                    .map(|s| {
                        let facing = dot(s.normal, shadow.way);
                        let n = s.normal;
                        let k = chart.axis as usize;
                        let mut lit = 0;
                        for i in 0..9 {
                            // A step along the wall, by its two coordinates.
                            let step = [(i % 3 - 1) as f32 * half, (i / 3 - 1) as f32 * half];
                            let mut p = match k {
                                0 => [0.0, step[0], step[1]],
                                1 => [step[0], 0.0, step[1]],
                                _ => [step[0], step[1], 0.0],
                            };
                            p[k] = -dot(p, n) / if n[k].abs() < 0.2 { 0.2f32.copysign(n[k]) } else { n[k] };
                            let sun = if facing > -0.05 { shadow.soft(add(s.at, p), n) } else { 0.0 };
                            lit += if sun >= 0.999 { 1 } else if sun <= 0.001 { 0 } else { 100 };
                        }
                        let state = match lit {
                            0 => DARK,
                            9 => SUNNY,
                            _ => MIXED,
                        };
                        ((facing * 0.5 + 0.5).clamp(0.0, 1.0) * 16383.0) as u16 * 4 + state
                    })
                    .collect()
            })
            .collect();
        for ((chart, spots), each) in self.charts.iter().zip(spots).zip(each) {
            spots.iter().zip(each).for_each(|(s, v)| out[s.dot as usize] = v);
            let known = self.known(chart, spots);
            // Beside the wall: as much facing as the nearest dots, sun unknown.
            let mut only: Vec<u16> = out[chart.first as usize..][..known.len()].iter().map(|v| v & !3).collect();
            spread(&Chart { first: 0, ..chart.clone() }, &known, &mut only);
            for (i, known) in known.iter().enumerate().filter(|k| !k.1) {
                let _ = known;
                out[chart.first as usize + i] = only[i] & !3 | MIXED;
            }
        }
        out
    }

    fn known(&self, chart: &Chart, spots: &[Spot]) -> Vec<bool> {
        let mut known = vec![false; (chart.wide * chart.high) as usize];
        spots.iter().for_each(|s| known[(s.dot - chart.first) as usize] = true);
        known
    }

    fn gather(&self, world: &World, palette: &Palette, shadow: &Shadow, spots: &[Vec<Spot>], rays: usize, last: Option<&[V3]>) -> Vec<V3> {
        let seen = |way: V3, from: V3| -> (V3, f32, bool) {
            let Some(stop) = world.ray(from, way, 5000.0) else { return (palette.sky(way), 1.0, false) };
            let t = stop.triangle as usize;
            let n = self.normals[t];
            if dot(n, way) > 0.0 {
                return ([0.0; 3], 0.0, true);
            }
            let at = add(from, scale(way, stop.distance));
            let chart = &self.charts[self.chart_of[t] as usize];
            let facing = dot(n, shadow.way);
            let sun = if facing > 0.0 && shadow.lit(at) { facing } else { 0.0 };
            let other = match last {
                Some(last) => {
                    let [u, v] = across(at, chart.axis);
                    let x = (((u - chart.from[0]) * chart.dots + 0.5).max(0.0) as u32).min(chart.wide - 1);
                    let y = (((v - chart.from[1]) * chart.dots + 0.5).max(0.0) as u32).min(chart.high - 1);
                    last[(chart.first + y * chart.wide + x) as usize]
                }
                None => scale(palette.zenith, 0.25),
            };
            let colour = paler(chart.coat.colour);
            let shine = [0, 1, 2].map(|i| colour[i] * (palette.sun[i] * sun / std::f32::consts::PI + other[i]));
            (shine, (stop.distance / 170.0).min(1.0), false)
        };
        let mut out = vec![[0.0f32; 3]; self.dots];
        let results: Vec<(Vec<bool>, Vec<V3>)> = self
            .charts
            .par_iter()
            .zip(spots)
            .map(|(chart, spots)| {
                let mut known = vec![false; (chart.wide * chart.high) as usize];
                let mut light = vec![[0.0; 3]; known.len()];
                // The light on a spot from the side of `normal`, unless more than
                // `most` in ten ways end at the back of a wall: then it is inside one.
                let look = |spot: &Spot, normal: V3, most: usize| -> Option<(usize, V3)> {
                    let i = (spot.dot - chart.first) as usize;
                    let (x, y) = (i as u32 % chart.wide, i as u32 / chart.wide);
                    let turn = TURNS[(y % 4 * 4 + x % 4) as usize];
                    let from = add(spot.at, scale(normal, 0.8 + self.under(world, spot.at, normal)));
                    let (mut sum, mut open, mut backs) = ([0.0; 3], 0.0, 0);
                    for r in 0..rays {
                        let (l, o, back) = seen(over_dome(normal, r, rays, turn), from);
                        sum = add(sum, l);
                        open += o;
                        backs += usize::from(back);
                        if r == 4 && backs > 4 {
                            return None;
                        }
                    }
                    if backs * 10 > rays * most {
                        return None;
                    }
                    let good = 1.0 / (rays - backs) as f32;
                    Some((i, [0, 1, 2].map(|k| sum[k] * good + palette.indoors[k] * (open * good).powf(0.8))))
                };
                // A floor goes on below walls, and what is under it is not for
                // it to see. Only a surface whose whole front is inside a wall
                // is seen from its other side.
                let mut found: Vec<(usize, V3)> = Vec::new();
                for (side, most) in [(1.0, 3), (1.0, 6), (-1.0, 3)] {
                    if found.len() * 5 < spots.len() {
                        found.extend(spots.iter().filter_map(|s| look(s, scale(s.normal, side), most)));
                    }
                }
                if found.is_empty() {
                    light.fill(scale(palette.indoors, 0.6));
                }
                for (i, l) in found {
                    (light[i], known[i]) = (l, true);
                }
                smooth(chart, &known, &mut light);
                (known, light)
            })
            .collect();
        for (chart, (known, light)) in self.charts.iter().zip(results) {
            let first = chart.first as usize;
            out[first..first + light.len()].copy_from_slice(&light);
            spread(chart, &known, &mut out);
        }
        out
    }

    /// The sides of triangles where a wall ends or turns outward: their worn
    /// edge catches the light.
    fn rims(&self, world: &World) -> Vec<[[f32; 3]; 3]> {
        let beside = neighbours(&self.welded);
        (0..self.normals.len())
            .into_par_iter()
            .map(|t| {
                let corners = world.corners(t as u32);
                let n = self.normals[t];
                let axis = self.charts[self.chart_of[t] as usize].axis;
                let middle = scale(add(add(corners[0], corners[1]), corners[2]), 1.0 / 3.0);
                [0, 1, 2].map(|side| {
                    const NONE: [f32; 3] = [0.0, 0.0, 1e6];
                    let (a, b) = (corners[side], corners[(side + 1) % 3]);
                    let along = sub(b, a);
                    if length(along) < 1e-3 || length(n) < 0.5 {
                        return NONE;
                    }
                    let mut inward = unit(cross(n, along));
                    if dot(inward, sub(middle, a)) < 0.0 {
                        inward = scale(inward, -1.0);
                    }
                    let stands_out = match beside[t][side] {
                        u32::MAX => {
                            // A wall may go on in triangles with other corners.
                            let half = scale(add(a, b), 0.5);
                            let past = add(add(half, scale(inward, -0.6)), scale(n, 1.0));
                            world.ray(past, scale(n, -1.0), 2.0).is_none() && world.sees(add(half, scale(n, 0.5)), past)
                        }
                        o => {
                            let far = world.corners(o).into_iter().max_by(|p, q| dot(sub(a, *p), inward).total_cmp(&dot(sub(a, *q), inward)));
                            dot(self.normals[o as usize], n) < 0.85 && far.is_some_and(|p| dot(sub(p, a), n) < -0.01) || dot(self.normals[o as usize], n) < -0.5
                        }
                    };
                    if !stands_out {
                        return NONE;
                    }
                    // `inward` along the wall, written with two coordinates.
                    let k = axis as usize;
                    let lean = [0, 1, 2].map(|i| if i == k { 0.0 } else { inward[i] - inward[k] * n[i] / n[k] });
                    let [u, v] = across(lean, axis);
                    let [x, y] = across(a, axis);
                    [u, v, -(u * x + v * y)]
                })
            })
            .collect()
    }
}

/// The triangle on the other side of each side; `u32::MAX` when there is none.
fn neighbours(welded: &[[u32; 3]]) -> Vec<[u32; 3]> {
    let mut sides: Vec<(u64, u32)> = Vec::with_capacity(welded.len() * 3);
    for (t, c) in welded.iter().enumerate() {
        for i in 0..3 {
            let (a, b) = (c[i].min(c[(i + 1) % 3]), c[i].max(c[(i + 1) % 3]));
            sides.push((u64::from(a) << 32 | u64::from(b), (t * 3 + i) as u32));
        }
    }
    sides.par_sort_unstable();
    let mut out = vec![[u32::MAX; 3]; welded.len()];
    for group in sides.chunk_by(|a, b| a.0 == b.0) {
        for (i, s) in group.iter().enumerate() {
            let o = group[(i + 1) % group.len()].1;
            if o != s.1 {
                out[s.1 as usize / 3][s.1 as usize % 3] = o / 3;
            }
        }
    }
    out
}

/// The lowest floor around each place, to know how high up something is.
struct Ground {
    low: HashMap<(i32, i32), f32>,
}

impl Ground {
    const CELL: f32 = 160.0;

    fn new(world: &World, normals: &[V3]) -> Ground {
        let mut own: HashMap<(i32, i32), f32> = HashMap::new();
        for (t, n) in normals.iter().enumerate().filter(|(_, n)| n[2] > 0.7) {
            let _ = n;
            let [a, b, c] = world.corners(t as u32);
            let cell = |v: f32| (v / Self::CELL).floor() as i32;
            let range = |i: usize| (cell(a[i].min(b[i]).min(c[i])), cell(a[i].max(b[i]).max(c[i])));
            let z = a[2].max(b[2]).max(c[2]);
            let ((l, r), (t, o)) = (range(0), range(1));
            for x in l..=r {
                for y in t..=o {
                    let e = own.entry((x, y)).or_insert(z);
                    *e = e.min(z);
                }
            }
        }
        Ground { low: own }
    }

    /// How far a point is above the lowest floor near it.
    fn above(&self, p: V3) -> f32 {
        let (x, y) = ((p[0] / Self::CELL).floor() as i32, (p[1] / Self::CELL).floor() as i32);
        let around = (-1..=1).flat_map(|dx| (-1..=1).map(move |dy| (x + dx, y + dy)));
        let low = around.filter_map(|c| self.low.get(&c)).fold(f32::MAX, |a, &b| a.min(b));
        if low == f32::MAX { 0.0 } else { p[2] - low }
    }
}

/// Decides what a chart is made of, from its size, place and direction.
fn dress(palette: &Palette, ground: &Ground, face: V3, middle: V3, (low, high): (V3, V3), area: f32, body: (V3, V3)) -> (Coat, f32) {
    const NO_FOOT: f32 = -1e6;
    let pick = |x: f32, y: f32, z: f32, salt: u32| {
        let mut h = [x, y, z].iter().fold(salt.wrapping_mul(0x9E37_79B1) ^ 0x5bd1_e995, |h, v| (h ^ (v.round() as i32 as u32)).wrapping_mul(0x0100_0193) ^ (h >> 13));
        h ^= h >> 15;
        h.wrapping_mul(0x2C1B_3C6D) >> 8
    };
    // The same crate looks a little different from the next one.
    let tone = |coat: Coat, n: u32| {
        let k = 0.9 + 0.2 * (n % 97) as f32 / 96.0;
        Coat { colour: scale(coat.colour, k), ..coat }
    };
    let size = [0, 1, 2].map(|i| body.1[i] - body.0[i]);
    let biggest = size[0].max(size[1]).max(size[2]);
    if biggest < 190.0 && size[2] > 6.0 {
        let n = pick(body.0[0], body.0[1], body.0[2], 1);
        // Thin things are pipes, rails and lamps: metal.
        let thin = { let mut s = size; s.sort_by(f32::total_cmp); s[1] < 14.0 };
        let coat = if thin { palette.thin } else { palette.props[(n % 7).min(3) as usize] };
        return (tone(coat, n / 7), NO_FOOT);
    }
    let above = ground.above(middle);
    if face[2] > 0.6 {
        let coat = if above > 200.0 {
            if face[2] < 0.985 { palette.roof } else { palette.flat_roof }
        } else if (face[2] < 0.97 && high[2] - low[2] > 24.0 && area > 40_000.0) || area > palette.plain {
            palette.wild
        } else {
            palette.floor
        };
        return (coat, NO_FOOT);
    }
    if face[2] < -0.6 {
        return (palette.ceiling, NO_FOOT);
    }
    // Kerbs and steps are part of the ground.
    if high[2] - low[2] < 22.0 && above < 90.0 {
        return (Coat { stuff: Stuff::Plaster, colour: scale(palette.floor.colour, 0.92), worn: palette.floor.worn }, NO_FOOT);
    }
    // Houses: walls near each other share a colour, up to a point where
    // the next one starts.
    let (mut best, mut house) = (f32::MAX, 0);
    // Small parts of one wall are asked for the same place.
    let middle = [0, 1].map(|i| (middle[i] / 192.0).round() * 192.0);
    let cell = |v: f32| (v / 620.0).floor() as i32;
    for x in cell(middle[0]) - 1..=cell(middle[0]) + 1 {
        for y in cell(middle[1]) - 1..=cell(middle[1]) + 1 {
            let n = pick(x as f32, y as f32, 0.0, 9);
            let at = [(x as f32 + (n & 255) as f32 / 255.0) * 620.0, (y as f32 + (n >> 8 & 255) as f32 / 255.0) * 620.0];
            let far = (at[0] - middle[0]).hypot(at[1] - middle[1]);
            if far < best {
                (best, house) = (far, n >> 5);
            }
        }
    }
    let coat = tone(palette.walls[[0, 0, 1, 2, 2, 3, 0, 1][(house % 8) as usize]], house / 8);
    let tall = high[2] - low[2] > 90.0 && above < 260.0;
    (coat, if tall { low[2] } else { NO_FOOT })
}

/// Direction `i` of `count` around a normal, denser towards it, so that all
/// directions count the same. `turn` shifts the pattern.
fn over_dome(normal: V3, i: usize, count: usize, turn: f32) -> V3 {
    let share = (i as f32 + 0.5 * (1.0 + turn).fract().max(0.02)) / count as f32;
    let angle = (i as f32 * 0.618_034 + turn).fract() * std::f32::consts::TAU;
    let r = share.sqrt();
    let side = unit(if normal[2].abs() < 0.9 { cross(normal, [0.0, 0.0, 1.0]) } else { cross(normal, [1.0, 0.0, 0.0]) });
    let other = cross(normal, side);
    let (sin, cos) = angle.sin_cos();
    add(scale(normal, (1.0 - share).max(0.0004).sqrt()), add(scale(side, r * cos), scale(other, r * sin)))
}

/// A different turn for each of 4 by 4 dots; smoothing then mixes them.
static TURNS: [f32; 16] = [
    0.0, 0.5, 0.125, 0.625, 0.75, 0.25, 0.875, 0.375, 0.1875, 0.6875, 0.0625, 0.5625, 0.9375, 0.4375, 0.8125, 0.3125,
];

/// The point of a flat triangle nearest to `p`: the share of each corner,
/// and how far away it is, squared.
fn nearest_share(p: [f32; 2], c: [[f32; 2]; 3]) -> ([f32; 3], f32) {
    let sub = |a: [f32; 2], b: [f32; 2]| [a[0] - b[0], a[1] - b[1]];
    let turn = |a: [f32; 2], b: [f32; 2]| a[0] * b[1] - a[1] * b[0];
    let area = turn(sub(c[1], c[0]), sub(c[2], c[0]));
    if area.abs() > 1e-9 {
        let share = [0, 1, 2].map(|i| turn(sub(c[(i + 1) % 3], p), sub(c[(i + 2) % 3], p)) / area);
        if share.iter().all(|&s| s >= 0.0) {
            return (share, 0.0);
        }
    }
    let mut best = ([1.0, 0.0, 0.0], f32::MAX);
    for i in 0..3 {
        let j = (i + 1) % 3;
        let along = sub(c[j], c[i]);
        let size = along[0] * along[0] + along[1] * along[1];
        let to = sub(p, c[i]);
        let t = if size > 0.0 { ((to[0] * along[0] + to[1] * along[1]) / size).clamp(0.0, 1.0) } else { 0.0 };
        let off = sub(to, [along[0] * t, along[1] * t]);
        let off = off[0] * off[0] + off[1] * off[1];
        if off < best.1 {
            let mut share = [0.0; 3];
            share[i] = 1.0 - t;
            share[j] = t;
            best = (share, off);
        }
    }
    best
}

/// Smooths a chart's light over neighbouring dots, twice.
fn smooth(chart: &Chart, known: &[bool], light: &mut Vec<V3>) {
    let (wide, high) = (chart.wide as i32, chart.high as i32);
    for _ in 0..2 {
        *light = (0..wide * high)
            .map(|i| {
                if !known[i as usize] {
                    return light[i as usize];
                }
                let (x, y) = (i % wide, i / wide);
                let (mut sum, mut all) = ([0.0; 3], 0.0);
                for dy in -1..=1 {
                    for dx in -1..=1 {
                        let (x, y) = (x + dx, y + dy);
                        if x < 0 || y < 0 || x >= wide || y >= high || !known[(y * wide + x) as usize] {
                            continue;
                        }
                        let k = [1.0, 0.6, 0.35][(dx * dx + dy * dy) as usize];
                        sum = add(sum, scale(light[(y * wide + x) as usize], k));
                        all += k;
                    }
                }
                scale(sum, 1.0 / all)
            })
            .collect();
    }
}

/// Dots that can be spread to their neighbours.
trait Mean: Copy + Default {
    fn mean(of: &[Self]) -> Self;
}
impl Mean for V3 {
    fn mean(of: &[V3]) -> V3 {
        scale(of.iter().fold([0.0; 3], |a, &b| add(a, b)), 1.0 / of.len() as f32)
    }
}
impl Mean for u16 {
    fn mean(of: &[u16]) -> u16 {
        (of.iter().map(|&v| u32::from(v)).sum::<u32>() / of.len() as u32) as u16
    }
}

/// Fills dots that lie off the chart, or inside another wall, from the dots
/// around them.
fn spread<T: Mean>(chart: &Chart, known: &[bool], out: &mut [T]) {
    let (wide, high) = (chart.wide as i32, chart.high as i32);
    let out = &mut out[chart.first as usize..][..known.len()];
    let mut known = known.to_vec();
    let mut left: Vec<i32> = (0..wide * high).filter(|&i| !known[i as usize]).collect();
    if left.len() == known.len() {
        return;
    }
    for _ in 0..24 {
        if left.is_empty() {
            return;
        }
        let mut found = Vec::new();
        left.retain(|&i| {
            let (x, y) = (i % wide, i / wide);
            let mut near = [T::default(); 8];
            let mut n = 0;
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
                let (x, y) = (x + dx, y + dy);
                if x >= 0 && y >= 0 && x < wide && y < high && known[(y * wide + x) as usize] {
                    near[n] = out[(y * wide + x) as usize];
                    n += 1;
                }
            }
            if n > 0 {
                found.push((i, T::mean(&near[..n])));
            }
            n == 0
        });
        for (i, v) in found {
            out[i as usize] = v;
            known[i as usize] = true;
        }
    }
}
