//! What has no surface: smoke, flames, flashes, tracers; and the last step
//! from light to a picture.

use rayon::prelude::*;

use super::palette::Palette;
use super::view::View;
use super::wide::{LANES, Wide, Wide3};
use crate::plan::Picture;
use crate::world::{V3, add, dot, length, scale, sub, unit};

/// Light as it arrives at the camera, and 1 over how far ahead it comes
/// from (0 for the sky).
pub struct Light {
    pub width: usize,
    pub height: usize,
    pub dots: Vec<[f32; 4]>,
}

/// A body of smoke or flame: an egg, standing on the ground, whose edge is
/// torn by noise.
#[derive(Debug, Clone, Copy)]
pub struct Puff {
    pub at: V3,
    /// Half its size along the ground and up.
    pub wide: f32,
    pub high: f32,
    /// How thick it is, from 0 to 1.
    pub thick: f32,
    pub colour: V3,
    /// Burns instead of hiding what is behind.
    pub burns: bool,
    /// Moves its noise.
    pub clock: f32,
    pub seed: f32,
}

/// Something thin that shines.
#[derive(Debug, Clone, Copy)]
pub enum Spark {
    /// A round glow, `size` units across its half, tighter with `sharp`.
    Glow { at: V3, size: f32, colour: V3, sharp: i32 },
    /// A line, `size` units thick, from one colour to the other.
    Streak { from: V3, to: V3, size: f32, colours: [V3; 2] },
}

/// Noise in space that repeats every `CELLS` cells.
pub struct Haze {
    pub dots: Vec<f32>,
}

pub const CELLS: usize = 32;
/// Smoke is worked out for every fourth pixel each way.
const COARSE: usize = 4;

impl Haze {
    pub fn new() -> Haze {
        let mut seed = 0x1234_5678u32;
        let raw: Vec<f32> = (0..CELLS * CELLS * CELLS)
            .map(|_| {
                seed ^= seed << 13;
                seed ^= seed >> 17;
                seed ^= seed << 5;
                (seed >> 8) as f32 / (1 << 24) as f32
            })
            .collect();
        Haze { dots: raw }
    }

    #[inline(always)]
    fn at(&self, p: V3) -> f32 {
        let low = p.map(f32::floor);
        let soft = |t: f32| t * t * (3.0 - 2.0 * t);
        let [u, v, w] = [0, 1, 2].map(|i| soft(p[i] - low[i]));
        let [x, y, z] = low.map(|v| v as i32 as usize & (CELLS - 1));
        let (x1, y1, z1) = ((x + 1) & (CELLS - 1), (y + 1) & (CELLS - 1), (z + 1) & (CELLS - 1));
        let get = |x: usize, y: usize, z: usize| self.dots[(z * CELLS + y) * CELLS + x];
        let row = |y: usize, z: usize| get(x, y, z) + (get(x1, y, z) - get(x, y, z)) * u;
        let sheet = |z: usize| row(y, z) + (row(y1, z) - row(y, z)) * v;
        sheet(z) + (sheet(z1) - sheet(z)) * w
    }
}

impl Puff {
    /// How thick it is at a point, from 0 to 1.
    #[inline(always)]
    fn density(&self, haze: &Haze, p: V3) -> f32 {
        let d = sub(p, self.at);
        let (x, y, z) = (d[0] / self.wide, d[1] / self.wide, d[2] / self.high);
        if z < -0.35 {
            return 0.0;
        }
        let r = (x * x + y * y + z * z).sqrt();
        if r > 1.35 {
            return 0.0;
        }
        if self.burns {
            let q = [d[0] * 0.052 + self.seed, d[1] * 0.052, d[2] * 0.026 - self.clock * 2.1];
            let n = 0.62 * haze.at(q) + 0.38 * haze.at(scale(q, 2.7));
            let flat = (x * x + y * y).sqrt();
            // Tongues: high where the noise is high, nothing between them.
            let tongue = haze.at([d[0] * 0.035 + self.seed, d[1] * 0.035 + 7.0, self.clock * 0.9]);
            let tall = (0.15 + 1.5 * tongue * tongue) * (1.15 - flat).max(0.0).sqrt();
            return ((n - 0.42 - 0.42 * (z.max(0.0) / tall.max(0.05)).powf(0.8)) * 6.0).clamp(0.0, 1.0);
        }
        let drift = self.clock;
        let q = [d[0] * 0.026 + self.seed, d[1] * 0.026 + 0.13 * drift, d[2] * 0.030 - 0.10 * drift];
        let mut n = haze.at(q) - 0.5;
        // The fine noise only matters near the edge.
        if (r - 0.85 + 0.6 * n).abs() < 0.32 {
            n += 0.5 * (haze.at(scale(q, 2.3)) - 0.5) + 0.25 * (haze.at(scale(q, 5.1)) - 0.5);
        }
        ((0.98 - r + 0.62 * n) * 4.5).clamp(0.0, 1.0)
    }

    /// How much of the first `far` units of a way are inside it.
    pub fn depth(&self, eye: V3, way: V3, far: f32) -> f32 {
        self.span(eye, way).map_or(0.0, |(a, b)| (b.min(far) - a.max(0.0)).max(0.0))
    }

    /// Where a way enters and leaves the egg around it.
    fn span(&self, eye: V3, way: V3) -> Option<(f32, f32)> {
        let over = [1.0 / self.wide, 1.0 / self.wide, 1.0 / self.high];
        let o = [0, 1, 2].map(|i| (eye[i] - self.at[i]) * over[i]);
        let d = [0, 1, 2].map(|i| way[i] * over[i]);
        let (a, b, c) = (dot(d, d), dot(o, d), dot(o, o) - 1.35 * 1.35);
        let root = b * b - a * c;
        (root > 0.0).then(|| ((-b - root.sqrt()) / a, (-b + root.sqrt()) / a)).filter(|s| s.1 > 0.0)
    }
}

/// Draws all smoke and fire over the light.
pub fn puffs(light: &mut Light, view: &View, palette: &Palette, haze: &Haze, puffs: &[Puff], lamps: &[super::shade::Lamp]) {
    if puffs.is_empty() {
        return;
    }
    let (wide, high) = (light.width.div_ceil(COARSE) + 1, light.height.div_ceil(COARSE) + 1);
    // How far one sees at each coarse pixel, and the smoke before it.
    let dots = &light.dots;
    let width = light.width;
    let height = light.height;
    let coarse: Vec<([f32; 4], f32)> = (0..wide * high)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % wide * COARSE, i / wide * COARSE);
            let near = dots[y.min(height - 1) * width + x.min(width - 1)][3];
            let way = view.way(x as f32 + 0.5, y as f32 + 0.5);
            // A step to and fro that differs from pixel to pixel hides the
            // steps; the smoothing afterwards evens it out.
            let shift = [0.0, 0.5, 0.75, 0.25][(x / COARSE % 2) + (y / COARSE % 2) * 2];
            (march(view, palette, haze, puffs, lamps, way, near, shift), near)
        })
        .collect();
    // Four neighbours together hold all four steps: their mean is smooth.
    let coarse: Vec<([f32; 4], f32)> = (0..wide * high)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % wide, i / wide);
            let near = coarse[i].1;
            let (mut sum, mut all) = ([0.0f32; 4], 0.0);
            for (dx, dy, k) in [(0, 0, 4.0), (1, 0, 2.0), (-1, 0, 2.0), (0, 1, 2.0), (0, -1, 2.0), (1, 1, 1.0), (-1, 1, 1.0), (1, -1, 1.0), (-1, -1, 1.0)] {
                let (x, y) = ((x as i32 + dx).clamp(0, wide as i32 - 1), (y as i32 + dy).clamp(0, high as i32 - 1));
                let (c, other) = coarse[y as usize * wide + x as usize];
                let off = (near - other).abs() / near.max(other).max(1e-5);
                let k = k / (0.02 + off * off * 40.0);
                for i in 0..4 {
                    sum[i] += c[i] * k;
                }
                all += k;
            }
            (sum.map(|v| v / all), near)
        })
        .collect();
    let touched: Vec<bool> = coarse.iter().map(|(c, _)| c[3] < 0.999 || c[0] > 0.0).collect();
    light.dots.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        let (cy, fy) = (y / COARSE, (y % COARSE) as f32 / COARSE as f32);
        for (x, dot) in row.iter_mut().enumerate() {
            let cx = x / COARSE;
            let n = cy * wide + cx;
            let around = [n, n + 1, n + wide, n + wide + 1];
            if !around.iter().any(|&n| touched[n]) {
                continue;
            }
            let fx = (x % COARSE) as f32 / COARSE as f32;
            let share = [(1.0 - fx) * (1.0 - fy), fx * (1.0 - fy), (1.0 - fx) * fy, fx * fy];
            let (mut sum, mut all) = ([0.0f32; 4], 0.0);
            for (n, s) in around.into_iter().zip(share) {
                let (c, near) = coarse[n];
                // Coarse pixels that look at something as far away count.
                let off = (near - dot[3]).abs() / near.max(dot[3]).max(1e-5);
                let k = (s + 0.02) / (0.02 + off * off * 40.0);
                for i in 0..4 {
                    sum[i] += c[i] * k;
                }
                all += k;
            }
            for i in 0..3 {
                dot[i] = dot[i] * sum[3] / all + sum[i] / all;
            }
        }
    });
}

/// The light of the smoke along a way, and how much passes through it.
#[allow(clippy::too_many_arguments)]
fn march(view: &View, palette: &Palette, haze: &Haze, puffs: &[Puff], lamps: &[super::shade::Lamp], way: V3, near: f32, shift: f32) -> [f32; 4] {
    let stretch = length(way);
    let most = if near > 0.0 { 1.0 / near } else { 1e5 };
    let mut spans: Vec<(f32, f32, &Puff)> = Vec::new();
    for p in puffs {
        if let Some((a, b)) = p.span(view.eye, way) {
            let (a, b) = (a.max(2.0), b.min(most));
            if b > a {
                spans.push((a, b, p));
            }
        }
    }
    if spans.is_empty() {
        return [0.0, 0.0, 0.0, 1.0];
    }
    spans.sort_by(|a, b| a.0.total_cmp(&b.0));
    let (mut sum, mut through) = ([0.0f32; 3], 1.0f32);
    for (a, b, p) in spans {
        let steps = if p.burns { 14.0 } else { 16.0 };
        let step = ((b - a) / steps).max(if p.burns { 3.0 } else { 6.0 });
        let mut t = a + step * shift;
        while t < b && through > 0.02 {
            let at = add(view.eye, scale(way, t));
            let thick = p.density(haze, at) * p.thick;
            if thick > 0.004 {
                let far = step * stretch;
                if p.burns {
                    // Hot and pale at the heart, red at the tips.
                    let up = ((at[2] - p.at[2]) / p.high).clamp(0.0, 1.0);
                    let heat = thick * (1.0 - 0.55 * up);
                    let glow = [4.6 * heat, 1.25 * heat * heat, 0.12 * heat * heat * heat];
                    let k = (thick * far * 0.05).min(1.0);
                    sum = add(sum, scale(glow, k * through));
                    through *= 1.0 - k * 0.55;
                } else {
                    let k = 1.0 - (-thick * far * 0.075).exp();
                    // The sun comes through a little less from deeper in.
                    let toward = p.density(haze, add(at, scale(palette.sun_way, p.wide * 0.22)));
                    let deep = p.density(haze, add(at, scale(palette.sun_way, p.wide * 0.55)));
                    let sun = (-(toward * 1.5 + deep * 1.7)).exp();
                    let up = ((at[2] - p.at[2]) / p.high * 0.5 + 0.5).clamp(0.0, 1.0);
                    let sky = 0.30 + 0.45 * up;
                    let mut l = [0, 1, 2].map(|i| palette.sun[i] * 0.23 * sun + (palette.zenith[i] * 0.6 + palette.horizon[i] * 0.4) * sky * 0.75);
                    for lamp in lamps {
                        let d = length(sub(lamp.at, at));
                        if d < lamp.reach {
                            l = add(l, scale(lamp.colour, 0.35 * (1.0 - d / lamp.reach).powi(2)));
                        }
                    }
                    sum = [0, 1, 2].map(|i| sum[i] + p.colour[i] * l[i] * k * through);
                    through *= 1.0 - k;
                }
            }
            t += step;
        }
    }
    [sum[0], sum[1], sum[2], through]
}

/// Adds a round glow around a point: hidden where something is nearer.
pub fn glow(light: &mut Light, view: &View, at: V3, size: f32, colour: V3, sharp: i32) {
    let Some((x, y, z)) = view.place(at) else { return };
    let r = size / (z * view.pixel());
    if r < 0.3 {
        return;
    }
    let (w, h) = (light.width as f32, light.height as f32);
    let (left, right) = ((x - r).clamp(0.0, w) as usize, (x + r + 1.0).clamp(0.0, w) as usize);
    let (top, bottom) = ((y - r).clamp(0.0, h) as usize, (y + r + 1.0).clamp(0.0, h) as usize);
    if left >= right || top >= bottom {
        return;
    }
    let width = light.width;
    light.dots[top * width..bottom * width].par_chunks_mut(width).enumerate().for_each(|(i, row)| {
        let dy = ((top + i) as f32 + 0.5 - y) / r;
        for (j, dot) in row[left..right].iter_mut().enumerate() {
            let dx = ((left + j) as f32 + 0.5 - x) / r;
            let d2 = dx * dx + dy * dy;
            if d2 >= 1.0 {
                continue;
            }
            // Fades out where it meets a wall instead of being cut.
            let room = if dot[3] > 0.0 { ((1.0 / dot[3] - z) / (size * 0.6) + 0.6).clamp(0.0, 1.0) } else { 1.0 };
            let k = (1.0 - d2).powi(sharp) * room;
            for c in 0..3 {
                dot[c] += colour[c] * k;
            }
        }
    });
}

/// A bright streak from `a` to `b`, `size` units thick.
pub fn streak(light: &mut Light, view: &View, a: V3, b: V3, size: f32, colours: [V3; 2]) {
    // Cut off what lies behind the camera.
    let (mut a, mut b, mut colours) = (a, b, colours);
    let ahead = |p: V3| dot(sub(p, view.eye), view.ahead) - 4.0;
    if ahead(a) < 0.0 && ahead(b) < 0.0 {
        return;
    }
    if ahead(a) < 0.0 || ahead(b) < 0.0 {
        let t = ahead(a) / (ahead(a) - ahead(b));
        let (middle, colour) = (add(a, scale(sub(b, a), t)), add(colours[0], scale(sub(colours[1], colours[0]), t)));
        if ahead(a) < 0.0 {
            (a, colours[0]) = (middle, colour);
        } else {
            (b, colours[1]) = (middle, colour);
        }
    }
    let (Some(p), Some(q)) = (view.place(add(a, scale(view.ahead, 0.01))), view.place(add(b, scale(view.ahead, 0.01)))) else { return };
    let along = [q.0 - p.0, q.1 - p.1];
    let far = along[0].hypot(along[1]).max(1e-3);
    let steep = along[1].abs() > along[0].abs();
    let (w, h) = (light.width as f32, light.height as f32);
    let half = |z: f32| (size / (z * view.pixel())).clamp(0.9, 4.0);
    let widest = half(p.2.min(q.2)).min(8.0) * 2.0;
    let (main, cross) = if steep { ((p.1, q.1, h), (p.0, q.0, w)) } else { ((p.0, q.0, w), (p.1, q.1, h)) };
    let (first, last) = ((main.0.min(main.1) - widest).clamp(0.0, main.2), (main.0.max(main.1) + widest).clamp(0.0, main.2));
    for m in first as usize..last as usize {
        let t = if (main.1 - main.0).abs() > 1e-3 { ((m as f32 + 0.5 - main.0) / (main.1 - main.0)).clamp(0.0, 1.0) } else { 0.5 };
        let c = cross.0 + (cross.1 - cross.0) * t;
        for n in (c - widest * 1.5).clamp(0.0, cross.2) as usize..(c + widest * 1.5 + 1.0).clamp(0.0, cross.2) as usize {
            let (x, y) = if steep { (n, m) } else { (m, n) };
            let (dx, dy) = (x as f32 + 0.5 - p.0, y as f32 + 0.5 - p.1);
            let t = ((dx * along[0] + dy * along[1]) / (far * far)).clamp(0.0, 1.0);
            let near = 1.0 / p.2 + (1.0 / q.2 - 1.0 / p.2) * t;
            let dot = &mut light.dots[y * light.width + x];
            if dot[3] > near * 1.002 {
                continue;
            }
            let d = (dx - along[0] * t).hypot(dy - along[1] * t) / half(1.0 / near);
            let k = (1.0 - (d * 0.5) * (d * 0.5)).max(0.0);
            // How far along the streak this is, in space rather than in the picture.
            let s = t * (1.0 / q.2) / near;
            let k = k * k * k * (size / (view.pixel() / near) / 0.9).min(1.0).max(0.35);
            for i in 0..3 {
                dot[i] += (colours[0][i] + (colours[1][i] - colours[0][i]) * s) * k;
            }
        }
    }
}

/// Light that spills from what is very bright, on a small picture.
fn spill(light: &Light) -> (usize, usize, Vec<V3>) {
    const STEP: usize = 4;
    let (wide, high) = (light.width / STEP, light.height / STEP);
    let mut small: Vec<V3> = (0..wide * high)
        .into_par_iter()
        .map(|i| {
            let (x, y) = (i % wide * STEP, i / wide * STEP);
            let mut sum = [0.0; 3];
            for (dx, dy) in [(0, 0), (2, 1), (1, 2), (3, 3)] {
                let d = light.dots[(y + dy) * light.width + x + dx];
                let most = d[0].max(d[1]).max(d[2]);
                let k = ((most - 1.1) / (most + 0.6).max(0.1)).max(0.0) * 0.25 * (8.0 / most.max(8.0));
                sum = add(sum, [d[0] * k, d[1] * k, d[2] * k]);
            }
            sum
        })
        .collect();
    // Three passes each way with a plain mean come out round.
    let mut out = vec![[0.0f32; 3]; wide * high];
    for reach in [2usize, 5, 11] {
        for _ in 0..2 {
            out.par_chunks_mut(high).enumerate().for_each(|(x, column)| {
                let get = |y: usize| small[y * wide + x];
                mean(column, high, reach, get);
            });
            small.par_chunks_mut(wide).enumerate().for_each(|(y, row)| {
                let get = |x: usize| out[x * high + y];
                mean(row, wide, reach, get);
            });
        }
    }
    (wide, high, small)
}

fn mean(out: &mut [V3], count: usize, reach: usize, get: impl Fn(usize) -> V3) {
    let over = 1.0 / (2 * reach + 1) as f32;
    let mut sum = scale(get(0), reach as f32);
    for i in 0..reach {
        sum = add(sum, get(i.min(count - 1)));
    }
    for i in 0..count {
        sum = add(sum, get((i + reach).min(count - 1)));
        if i > 0 {
            sum = sub(sum, get(i.saturating_sub(reach + 1)));
        }
        out[i] = scale(sum, over).map(|v| v.max(0.0));
    }
}

/// From light to a picture: spill, exposure, a film's soft shoulder, the
/// map's grade and a darker rim.
pub fn finish(light: &Light, palette: &Palette, exposure: f32, out: &mut Picture) {
    let (wide, high, small) = spill(light);
    let width = light.width;
    out.pixels.par_chunks_mut(width).enumerate().for_each(|(y, row)| {
        let light_row = &light.dots[y * width..][..width];
        let fy = ((y as f32 + 0.5) / 4.0 - 0.5).clamp(0.0, high as f32 - 1.001);
        let (sy, ty) = (fy as usize, fy.fract());
        let (above, below) = (&small[sy * wide..][..wide], &small[(sy + 1) * wide..][..wide]);
        develop(light_row, above, below, ty, palette, exposure, y, light.height, row);
    });
}

#[inline(always)]
fn eight(row: &[V3], columns: &[i32; LANES], step: usize) -> Wide3 {
    let mut out = [[0.0; LANES]; 3];
    for i in 0..LANES {
        let v = row[columns[i] as usize + step];
        for k in 0..3 {
            out[k][i] = v[k];
        }
    }
    Wide3(Wide(out[0]), Wide(out[1]), Wide(out[2]))
}

/// Numbers from 0 to 1 for eight pixels in a row, without a pattern.
#[inline(always)]
fn grain(x: u32, y: u32) -> Wide {
    let mut out = [0.0; LANES];
    for (i, out) in (0u32..).zip(&mut out) {
        let h = (x + i).wrapping_mul(0x9E37_79B1) ^ y.wrapping_mul(0x85EB_CA77);
        let h = (h ^ (h >> 15)).wrapping_mul(0x2C1B_3C6D);
        *out = (h >> 16) as i32 as f32 * (1.0 / 65536.0);
    }
    Wide(out)
}

#[inline(always)]
#[allow(clippy::too_many_arguments)]
fn develop_body(light: &[[f32; 4]], above: &[V3], below: &[V3], ty: f32, palette: &Palette, exposure: f32, y: usize, height: usize, out: &mut [[u8; 4]]) {
    let width = out.len();
    let dy = (y as f32 + 0.5) / height as f32 - 0.5;
    for x0 in (0..width).step_by(LANES) {
        let n = |i: usize| (x0 + i).min(width - 1);
        let mut c = Wide3::from(|i| {
            let d = light[n(i)];
            [d[0], d[1], d[2]]
        });
        // Eight pixels lie over two and a half dots of the spill.
        let from = (Wide::from(|i| n(i) as f32) * 0.25 - Wide::of(0.375)).between(0.0, above.len() as f32 - 1.001);
        let left = from.floor();
        let (tx, column) = (from - left, left.whole());
        let bright = eight(above, &column, 0).mix(eight(above, &column, 1), tx).mix(eight(below, &column, 0).mix(eight(below, &column, 1), tx), Wide::of(ty));
        let dx = Wide::from(|i| (n(i) as f32 + 0.5) / width as f32 - 0.5);
        let rim = Wide::of(1.0) - (dx * dx * 0.9 + Wide::of(dy * dy * 0.75)).min(Wide::of(0.5));
        c = c.add(bright.times(Wide::of(0.55))).times(rim * (palette.exposure * exposure * 0.62));
        let grade = |v: Wide, i: usize| {
            let v = v.max(Wide::of(0.0));
            let film = (v * (v * 2.51 + Wide::of(0.03))) / (v * (v * 2.43 + Wide::of(0.59)) + Wide::of(0.14));
            let v = (film * palette.gain[i]).between(0.0, 1.0);
            let (a, b) = (v.sqrt(), v.sqrt().sqrt());
            let display = a * 0.585_122_4 + b * 0.783_140_36 - b.sqrt() * 0.368_262_74;
            display + (Wide::of(1.0) - display) * palette.lift[i]
        };
        let (r, g, b) = (grade(c.0, 0), grade(c.1, 1), grade(c.2, 2));
        // A little richer than life.
        let grey = r * 0.30 + g * 0.55 + b * 0.15;
        let (r, g, b) = (grey.mix(r, Wide::of(1.10)), grey.mix(g, Wide::of(1.10)), grey.mix(b, Wide::of(1.10)));
        // A half step to and fro keeps slow gradients free of bands.
        let noise = grain(x0 as u32, y as u32);
        let byte = |v: Wide| (v.between(0.0, 1.0) * 254.4 + noise).whole();
        let (r, g, b) = (byte(r), byte(g), byte(b));
        for i in 0..LANES.min(width - x0) {
            out[x0 + i] = [r[i] as u8, g[i] as u8, b[i] as u8, 255];
        }
    }
}

super::widely!(develop, develop_wide, develop_body, (light: &[[f32; 4]], above: &[V3], below: &[V3], ty: f32, palette: &Palette, exposure: f32, y: usize, height: usize, out: &mut [[u8; 4]]));

/// Which way a direction points on average with some spread; for rays in
/// all directions.
pub fn all_ways(i: usize, count: usize) -> V3 {
    let z = 1.0 - (2.0 * i as f32 + 1.0) / count as f32;
    let angle = i as f32 * 2.399_963;
    let r = (1.0 - z * z).sqrt();
    unit([r * angle.cos(), r * angle.sin(), z])
}
