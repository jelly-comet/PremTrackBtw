//! What surfaces feel like up close: stone courses, paving, planks, plaster.
//! Made here from noise, no pictures needed.

use super::palette::Stuff;
use super::wide::{LANES, Whole, Wide, byte, whole};

/// A picture that repeats: `SIDE` dots cover [`SPAN`] game units.
pub const SIDE: usize = 512;
pub const SPAN: f32 = 128.0;
pub const LEVELS: usize = 9;
pub const KINDS: usize = 9;
/// The slow noise that keeps large areas from looking the same everywhere.
pub const CLOUDY: usize = 8;

pub struct Textures {
    /// Each dot is four bytes in one number, lowest first: brightness (128
    /// is unchanged), how much is worn away, and which way the surface
    /// leans across and up (128 is flat).
    dots: Vec<u32>,
    kind: usize,
}

fn hash(x: i32, y: i32, seed: u32) -> f32 {
    let mut h = (x as u32).wrapping_mul(0x9E37_79B1) ^ (y as u32).wrapping_mul(0x85EB_CA77) ^ seed.wrapping_mul(0xC2B2_AE3D);
    h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
    h = (h ^ (h >> 12)).wrapping_mul(0x297A_2D39);
    (h ^ (h >> 15)) as f32 / u32::MAX as f32
}

/// Smooth noise from 0 to 1 that repeats every `cells`.
fn noise(x: f32, y: f32, cells: i32, seed: u32) -> f32 {
    let (x, y) = (x * cells as f32, y * cells as f32);
    let (i, j) = (x.floor(), y.floor());
    let soft = |t: f32| t * t * (3.0 - 2.0 * t);
    let (u, v) = (soft(x - i), soft(y - j));
    let at = |a: i32, b: i32| hash((i as i32 + a).rem_euclid(cells), (j as i32 + b).rem_euclid(cells), seed);
    let row = |b: i32| at(0, b) + (at(1, b) - at(0, b)) * u;
    row(0) + (row(1) - row(0)) * v
}

/// Noise of many sizes, from 0 to 1.
fn rough(x: f32, y: f32, cells: i32, octaves: u32, seed: u32) -> f32 {
    let (mut sum, mut size, mut all) = (0.0, 1.0, 0.0);
    for o in 0..octaves {
        sum += noise(x, y, cells << o, seed + o) * size;
        all += size;
        size *= 0.55;
    }
    sum / all
}

fn step(low: f32, high: f32, v: f32) -> f32 {
    let t = ((v - low) / (high - low)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Stones in rows: how far a point is from the nearest joint, in units, and
/// a number for the stone. `wide` and `high` are a stone's size.
fn stones(x: f32, y: f32, wide: f32, high: f32, seed: u32) -> (f32, f32) {
    let (x, y) = (x * SPAN, y * SPAN);
    let row = (y / high).floor();
    let shift = if row as i32 % 2 == 0 { 0.0 } else { 0.5 } * wide + (hash(row as i32, 7, seed) - 0.5) * wide * 0.25;
    let x = (x + shift).rem_euclid(SPAN);
    let column = (x / wide).floor();
    let (u, v) = (x - column * wide, y - row * high);
    (u.min(wide - u).min(v).min(high - v), hash(column as i32, row as i32, seed + 1))
}

/// Height in units, brightness around 0, and wear from 0 to 1.
fn surface(kind: usize, x: f32, y: f32) -> (f32, f32, f32) {
    let fine = rough(x, y, 32, 4, 3) - 0.5;
    let broad = rough(x, y, 4, 5, 11);
    match kind {
        k if k == Stuff::Plaster as usize => {
            let chips = step(0.64, 0.70, rough(x, y, 5, 5, 21));
            let strokes = noise(x, y * 1.0, 14, 5) - 0.5;
            (-0.5 * chips + 0.55 * fine + 0.25 * strokes, 0.10 * fine + 0.12 * (broad - 0.5), chips * 0.75)
        }
        k if k == Stuff::Paving as usize => {
            let (edge, stone) = stones(x, y, 25.6, 16.0, 31);
            let joint = 1.0 - step(0.3, 1.1, edge + fine * 0.9);
            (-0.6 * joint + 0.35 * fine + 0.2 * stone, 0.26 * (stone - 0.5) + 0.14 * fine, joint * 0.65)
        }
        k if k == Stuff::Tiles as usize => {
            // Half-round tiles in rows down the slope.
            let (u, v) = ((x * SPAN / 10.666_667).fract(), (y * SPAN / 21.333_334).fract());
            let column = (x * SPAN / 10.666_667).floor() as i32;
            let row = (y * SPAN / 21.333_334).floor() as i32;
            let round = (std::f32::consts::PI * u).sin().sqrt();
            let tone = hash(column, row, 41) - 0.5;
            let gap = (1.0 - step(0.0, 0.16, u.min(1.0 - u))).max(1.0 - step(0.0, 0.10, v));
            (1.8 * round + 1.2 * v, 0.34 * tone + 0.1 * fine, gap * 0.9)
        }
        k if k == Stuff::Planks as usize => {
            let wide = SPAN / 12.0;
            let plank = (y * 12.0).floor() as i32;
            let v = (y * 12.0).fract() * wide;
            let edge = v.min(wide - v);
            let grain = rough(x, y * 1.0, 6, 3, 51 + plank as u32) + 0.6 * noise(x, y * 1.0, 96, 57);
            let lines = noise(0.13 * grain + x * 0.02, y, 192, 59) - 0.5;
            let gap = 1.0 - step(0.25, 0.9, edge);
            (-1.0 * gap + 0.25 * lines, 0.30 * (hash(plank, 1, 52) - 0.5) + 0.22 * lines, gap)
        }
        k if k == Stuff::Concrete as usize => {
            let (edge, panel) = stones(x, y, 128.0, 64.0, 61);
            let joint = 1.0 - step(0.35, 1.0, edge);
            let stain = step(0.55, 0.8, rough(x, y, 3, 5, 63));
            (-0.8 * joint + 0.3 * fine, 0.09 * (panel - 0.5) + 0.10 * fine + 0.10 * (broad - 0.5), (joint * 0.8).max(stain * 0.35))
        }
        k if k == Stuff::Blocks as usize => {
            let (edge, stone) = stones(x, y, 32.0, 16.0, 71);
            let joint = 1.0 - step(0.3, 1.2, edge + fine * 1.4);
            (-0.9 * joint + 0.7 * fine + 0.35 * stone, 0.24 * (stone - 0.5) + 0.16 * fine, joint * 0.7)
        }
        k if k == Stuff::Earth as usize => {
            let clumps = rough(x, y, 12, 5, 81);
            (1.4 * clumps, 0.42 * (clumps - 0.5) + 0.12 * fine, step(0.45, 0.68, broad))
        }
        k if k == Stuff::Metal as usize => {
            let v = (x * SPAN / 8.0).fract();
            let ridge = step(0.1, 0.3, v) - step(0.6, 0.8, v);
            let rust = step(0.62, 0.74, rough(x, y, 5, 5, 91));
            (0.9 * ridge, 0.05 * ridge + 0.06 * fine, rust * 0.6)
        }
        _ => (0.0, rough(x, y, 3, 5, 101) - 0.5, rough(x, y, 6, 4, 111)),
    }
}

impl Textures {
    pub fn new() -> Textures {
        use rayon::prelude::*;
        let mut levels = [0; LEVELS];
        let mut kind = 0;
        for (l, at) in levels.iter_mut().enumerate() {
            *at = kind;
            kind += (SIDE >> l) * (SIDE >> l);
        }
        let mut dots = vec![[128u8, 0, 128, 128]; kind * KINDS];
        dots.par_chunks_mut(kind).enumerate().for_each(|(k, dots)| {
            let heights: Vec<(f32, f32, f32)> = (0..SIDE * SIDE)
                .map(|i| surface(k, ((i % SIDE) as f32 + 0.5) / SIDE as f32, ((i / SIDE) as f32 + 0.5) / SIDE as f32))
                .collect();
            let unit = SPAN / SIDE as f32;
            for (i, dot) in dots[..SIDE * SIDE].iter_mut().enumerate() {
                let (x, y) = (i % SIDE, i / SIDE);
                let at = |dx: usize, dy: usize| heights[(y + dy) % SIDE * SIDE + (x + dx) % SIDE].0;
                let lean = |d: f32| (128.0 - d / (2.0 * unit) * 90.0).clamp(0.0, 255.0) as u8;
                let (_, tone, worn) = heights[i];
                *dot = [
                    (128.0 + 128.0 * tone).clamp(0.0, 255.0) as u8,
                    (255.0 * worn.clamp(0.0, 1.0)) as u8,
                    lean(at(1, 0) - at(SIDE - 1, 0)),
                    lean(at(0, 1) - at(0, SIDE - 1)),
                ];
            }
            for l in 1..LEVELS {
                let (from, side) = (levels[l - 1], SIDE >> l);
                for y in 0..side {
                    for x in 0..side {
                        let at = |dx: usize, dy: usize| dots[from + (2 * y + dy) * side * 2 + 2 * x + dx];
                        let four = [at(0, 0), at(1, 0), at(0, 1), at(1, 1)];
                        dots[levels[l] + y * side + x] = [0, 1, 2, 3].map(|c| (four.iter().map(|d| u32::from(d[c])).sum::<u32>() / 4) as u8);
                    }
                }
            }
        });
        Textures { dots: dots.into_iter().map(u32::from_le_bytes).collect(), kind }
    }

    /// One kind's picture at a size: `SIDE` dots wide at level 0, half as many
    /// at each next one.
    pub fn level(&self, kind: usize, level: usize) -> &[u32] {
        let side = SIDE >> level;
        &self.dots[kind * self.kind + (SIDE * SIDE - side * side) / 3 * 4..][..side * side]
    }

    /// The surface at eight places in game units, smoothed over `blur` units:
    /// brightness around 0, wear from 0 to 1, and its two leans.
    #[inline(always)]
    pub fn at(&self, kinds: Whole, x: Wide, y: Wide, blur: Wide) -> [Wide; 4] {
        let blur = (blur * (SIDE as f32 / SPAN * 1.2)).between(1.0, 4000.0);
        // The size whose dots are nearest to the blur asked for.
        let level = whole(|i| ((blur.0[i].to_bits() >> 23) - 127).min(LEVELS as u32 - 1));
        let k = Wide::from(|i| (SIDE as u32 >> level[i]) as i32 as f32 * (1.0 / SPAN));
        let (x, y) = (x * k - Wide::of(0.5), y * k - Wide::of(0.5));
        let (i, j) = (x.floor(), y.floor());
        let (u, v) = (x - i, y - j);
        let (i, j) = (i.whole(), j.whole());
        let mask = whole(|n| (SIDE as u32 >> level[n]) - 1);
        // How many dots there are in the larger sizes before this one.
        let first = whole(|n| {
            let side = SIDE as u32 >> level[n];
            kinds[n] * self.kind as u32 + ((SIDE * SIDE) as u32 - side * side) / 3 * 4
        });
        let (left, right) = (whole(|n| i[n] as u32 & mask[n]), whole(|n| (i[n] as u32).wrapping_add(1) & mask[n]));
        let row = |step: u32| whole(|n| first[n] + ((j[n] as u32).wrapping_add(step) & mask[n]) * (mask[n] + 1));
        let (top, bottom) = (row(0), row(1));
        let four = [self.pick(&top, &left), self.pick(&top, &right), self.pick(&bottom, &left), self.pick(&bottom, &right)];
        [
            (between(&four, 0, u, v) - Wide::of(128.0)) * (1.0 / 128.0),
            between(&four, 8, u, v) * (1.0 / 255.0),
            (between(&four, 16, u, v) - Wide::of(128.0)) * (1.0 / 90.0),
            (between(&four, 24, u, v) - Wide::of(128.0)) * (1.0 / 90.0),
        ]
    }

    #[inline(always)]
    fn pick(&self, row: &Whole, column: &Whole) -> Whole {
        let mut out = [0; LANES];
        for (n, out) in out.iter_mut().enumerate() {
            *out = self.dots[(row[n] + column[n]) as usize];
        }
        out
    }
}

/// One byte of four dots, evened out between them. A function of its own, as
/// a closure would not get the wide instructions.
#[inline(always)]
fn between(four: &[Whole; 4], shift: u32, u: Wide, v: Wide) -> Wide {
    let top = byte(&four[0], shift).mix(byte(&four[1], shift), u);
    top.mix(byte(&four[2], shift).mix(byte(&four[3], shift), u), v)
}
