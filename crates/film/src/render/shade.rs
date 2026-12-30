//! Turns what each square of the picture sees into light.

use super::bake::{BRIGHTEST, Baked, DARK, SUNNY, Shadow};
use super::figure::{Mesh, Paint};
use super::palette::{Coat, Palette, Stuff};
use super::texture::{CLOUDY, SPAN, Textures};
use super::view::{PLACES, SAMPLES, SKY, TILE, Tile, View};
use super::wide::{LANES, Mask, Wide, Wide3, Whole, half, whole};
use crate::world::{V3, add, cross, dot, length, scale, sub, unit};

/// Triangles from here on are people and things, not walls.
pub const MOVING: u32 = 0x4000_0000;

/// Someone's own shadow picture, seen from the sun.
pub struct Silhouette {
    /// The middle, in the sun's directions right and up, and towards it.
    pub middle: V3,
    pub near: Vec<f32>,
    /// The nearest in and around each block of 8 by 8 dots.
    pub blocks: [f32; 256],
    /// Boxes around the air in their shadow.
    pub low: V3,
    pub high: V3,
}

impl Silhouette {
    pub const SIDE: usize = 128;
    /// Half the picture's size, in game units.
    pub const HALF: f32 = 50.0;
    /// How far shadows reach.
    pub const REACH: f32 = 420.0;

    #[inline(always)]
    fn at(&self, x: f32, y: f32) -> f32 {
        let (x, y) = ((x.max(0.0) as usize).min(Self::SIDE - 1), (y.max(0.0) as usize).min(Self::SIDE - 1));
        self.near[y * Self::SIDE + x]
    }

    /// Someone's shadow picture, around `middle`.
    pub fn new(middle: V3, owner: u32, mesh: &Mesh, shadow: &Shadow) -> Silhouette {
        let place = [dot(middle, shadow.right), dot(middle, shadow.up), dot(middle, shadow.way)];
        let mut near = vec![f32::MIN; Self::SIDE * Self::SIDE];
        let k = Self::SIDE as f32 / (2.0 * Self::HALF);
        for piece in mesh.pieces.iter().filter(|p| p.owner == owner) {
            for t in &mesh.triangles[piece.first as usize..(piece.first + piece.count) as usize] {
                let corners = t.corners.map(|c| {
                    let p = mesh.points[c as usize];
                    [(dot(p, shadow.right) - place[0] + Self::HALF) * k, (dot(p, shadow.up) - place[1] + Self::HALF) * k, dot(p, shadow.way)]
                });
                super::bake::cast(&mut near, Self::SIDE, Self::SIDE, 0.0, corners);
            }
        }
        // The air their shadow falls through.
        let end = add(middle, scale(shadow.way, -Self::REACH));
        let r = 42.0;
        Silhouette {
            middle: place,
            blocks: Self::blocks(&near),
            near,
            low: [0, 1, 2].map(|i| middle[i].min(end[i]) - r),
            high: [0, 1, 2].map(|i| middle[i].max(end[i]) + r),
        }
    }

    /// The nearest to the sun in and around each block.
    pub fn blocks(near: &[f32]) -> [f32; 256] {
        let mut own = [f32::MIN; 256];
        for (i, &z) in near.iter().enumerate() {
            let b = &mut own[i / Self::SIDE / 8 * 16 + i % Self::SIDE / 8];
            *b = b.max(z);
        }
        std::array::from_fn(|i| {
            let (x, y) = (i % 16, i / 16);
            let mut most = f32::MIN;
            for y in y.saturating_sub(1)..(y + 2).min(16) {
                for x in x.saturating_sub(1)..(x + 2).min(16) {
                    most = most.max(own[y * 16 + x]);
                }
            }
            most
        })
    }

    /// How much sun gets past them to a place given in the sun's directions.
    pub fn soft(&self, x: f32, y: f32, z: f32, slack: f32) -> f32 {
        let k = Self::SIDE as f32 / (2.0 * Self::HALF);
        let (px, py) = ((x - self.middle[0] + Self::HALF) * k, (y - self.middle[1] + Self::HALF) * k);
        let block = (py.max(0.0) as usize / 8).min(15) * 16 + (px.max(0.0) as usize / 8).min(15);
        if self.blocks[block] <= z + slack {
            return 1.0;
        }
        let away = (self.middle[2] - z).max(0.0);
        // Softer the farther it falls.
        let wide = ((0.7 + away * 0.016) * k).min(6.0);
        const TAPS: [[f32; 2]; 12] = [
            [0.2, 0.05], [-0.26, 0.24], [0.04, -0.45], [0.33, 0.43], [-0.6, -0.1], [0.57, -0.36],
            [-0.2, 0.71], [-0.36, -0.7], [0.78, 0.29], [-0.81, 0.38], [0.36, -0.86], [0.32, 0.93],
        ];
        let mut lit = 0.0;
        for [dx, dy] in TAPS {
            let (tx, ty) = (px + dx * wide - 0.5, py + dy * wide - 0.5);
            let (u, v) = (tx - tx.floor(), ty - ty.floor());
            let is = |dx: f32, dy: f32| if self.at(tx + dx, ty + dy) <= z + slack { 1.0 } else { 0.0 };
            let top = is(0.0, 0.0) * (1.0 - u) + is(1.0, 0.0) * u;
            let bottom = is(0.0, 1.0) * (1.0 - u) + is(1.0, 1.0) * u;
            lit += top * (1.0 - v) + bottom * v;
        }
        lit / TAPS.len() as f32
    }
}

/// How a body takes the light around it.
pub struct Person {
    /// The light that arrives from ahead and behind along each axis.
    pub around: [[V3; 2]; 3],
    pub hero: bool,
    /// Round shapes that keep the sky from the ground near them: middle and size.
    pub balls: [(V3, f32); 4],
    /// Between hips and chest.
    pub middle: V3,
    /// The colours of [`Paint`], in its order.
    pub paints: [V3; 15],
    pub hurt: f32,
}

/// A light that shines in all directions: fire, a muzzle, the bomb.
#[derive(Debug, Clone, Copy)]
pub struct Lamp {
    pub at: V3,
    pub colour: V3,
    /// Beyond this it gives no light.
    pub reach: f32,
}

/// All that a frame's shading needs.
pub struct Stage<'a> {
    pub view: &'a View,
    pub palette: &'a Palette,
    pub baked: &'a Baked,
    pub textures: &'a Textures,
    pub mesh: &'a Mesh,
    /// Which piece each moving triangle belongs to is found by its owner.
    pub owners: &'a [u32],
    pub people: &'a [Person],
    pub silhouettes: &'a [Silhouette],
    pub lamps: &'a [Lamp],
    /// Smoke clouds, which throw a shadow: middle and half their size.
    pub clouds: &'a [(V3, f32)],
    /// The colour of the film's player.
    pub accent: V3,
    pub second: f32,
    /// The light around things that belong to nobody.
    pub around: [[V3; 2]; 3],
    pub bomb_light: f32,
}

/// What a square of the picture is worked out with.
pub struct Desk {
    walls: Heap,
    moving: Heap,
    sky: Heap,
    sum: [[f32; 4]; TILE * TILE],
    shadows: Vec<usize>,
    close: Vec<usize>,
    lamps: Vec<Lamp>,
    clouds: Vec<(V3, f32)>,
}

const MOST: usize = TILE * TILE * SAMPLES + LANES;

/// Pieces of pixels that wait to be shaded.
struct Heap {
    count: usize,
    id: Vec<u32>,
    pixel: Vec<u16>,
    x: Vec<f32>,
    y: Vec<f32>,
    share: Vec<f32>,
}

impl Heap {
    fn new() -> Heap {
        Heap { count: 0, id: vec![0; MOST], pixel: vec![0; MOST], x: vec![0.0; MOST], y: vec![0.0; MOST], share: vec![0.0; MOST] }
    }
    #[inline(always)]
    fn push(&mut self, id: u32, pixel: usize, x: f32, y: f32, share: f32) {
        let n = self.count;
        self.id[n] = id;
        self.pixel[n] = pixel as u16;
        self.x[n] = x;
        self.y[n] = y;
        self.share[n] = share;
        self.count += 1;
    }
    /// Fills up the last eight with copies that count for nothing.
    #[inline(always)]
    fn close(&mut self) {
        let last = self.count.saturating_sub(1);
        for n in self.count..self.count.next_multiple_of(LANES) {
            self.id[n] = self.id[last];
            self.pixel[n] = self.pixel[last];
            self.x[n] = self.x[last];
            self.y[n] = self.y[last];
            self.share[n] = 0.0;
        }
    }
}

impl Desk {
    pub fn new() -> Box<Desk> {
        Box::new(Desk {
            walls: Heap::new(),
            moving: Heap::new(),
            sky: Heap::new(),
            sum: [[0.0; 4]; TILE * TILE],
            shadows: Vec::new(),
            close: Vec::new(),
            lamps: Vec::new(),
            clouds: Vec::new(),
        })
    }

    /// Adds light to a pixel. Bright pieces count less, so that an edge
    /// between sun and shade stays even once the light is squeezed into a
    /// picture's range.
    #[inline(always)]
    fn put(&mut self, pixel: u16, light: V3, share: f32) {
        let k = share / (1.0 + light[0].max(light[1]).max(light[2]));
        let sum = &mut self.sum[pixel as usize];
        sum[0] += light[0] * k;
        sum[1] += light[1] * k;
        sum[2] += light[2] * k;
        sum[3] += k;
    }
}

/// `e` to the minus `x`, nearly; for `x` of 0 and more.
#[inline(always)]
fn fade(x: Wide) -> Wide {
    let y = x * 0.25;
    let d = Wide::of(1.0) + y + y * y * 0.5 + y * y * y * (1.0 / 6.0);
    let d2 = d * d;
    Wide::of(1.0) / (d2 * d2)
}

impl Stage<'_> {
    /// Shades a square and hands over light and 1 over the distance for each
    /// of its pixels, row by row.
    #[inline(always)]
    pub fn square(&self, tile: &Tile, desk: &mut Desk) {
        desk.sum = [[0.0; 4]; TILE * TILE];
        self.sort(tile, desk);
        self.prepare(tile, desk);
        for n in (0..desk.walls.count).step_by(LANES) {
            self.wall(tile, desk, n);
        }
        for n in 0..desk.moving.count {
            self.moving(tile, desk, n);
        }
        for n in (0..desk.sky.count).step_by(LANES) {
            self.sky(tile, desk, n);
        }
    }

    /// The light of a pixel of the square that was just shaded.
    #[inline(always)]
    pub fn pixel(desk: &Desk, i: usize) -> V3 {
        let [r, g, b, k] = desk.sum[i];
        let k = 1.0 / k.max(1e-9);
        [r * k, g * k, b * k]
    }

    /// Finds which triangles each pixel shows. Most pixels show one; those
    /// on an edge are put together from their parts.
    #[inline(always)]
    fn sort(&self, tile: &Tile, desk: &mut Desk) {
        (desk.walls.count, desk.moving.count, desk.sky.count) = (0, 0, 0);
        let faces = &self.baked.faces;
        // Two triangles of the same patch of wall look the same.
        let patch = |id: u32| if id < MOVING { faces[id as usize].chart } else { id };
        for y in 0..TILE {
            for g in 0..TILE / LANES {
                let ids: [[u32; LANES]; SAMPLES] = std::array::from_fn(|s| tile.seen[s][y][g]);
                let whole = Mask::from(|i| ids[0][i] == ids[1][i] && ids[0][i] == ids[2][i] && ids[0][i] == ids[3][i]);
                for i in 0..LANES {
                    let x = g * LANES + i;
                    let pixel = y * TILE + x;
                    let (fx, fy) = ((tile.x + x) as f32, (tile.y + y) as f32);
                    let id = ids[0][i];
                    if whole.0[i] != 0 {
                        let heap = if id == SKY { &mut desk.sky } else if id >= MOVING { &mut desk.moving } else { &mut desk.walls };
                        heap.push(id, pixel, fx + 0.5, fy + 0.5, 1.0);
                        continue;
                    }
                    let mut done = [false; SAMPLES];
                    for a in 0..SAMPLES {
                        if done[a] {
                            continue;
                        }
                        let id = ids[a][i];
                        let own = patch(id);
                        let (mut n, mut sx, mut sy) = (0.0, 0.0, 0.0);
                        for b in a..SAMPLES {
                            if !done[b] && (ids[b][i] == id || (id < MOVING && ids[b][i] < MOVING && patch(ids[b][i]) == own)) {
                                done[b] = true;
                                n += 1.0;
                                sx += PLACES[b][0];
                                sy += PLACES[b][1];
                            }
                        }
                        let heap = if id == SKY { &mut desk.sky } else if id >= MOVING { &mut desk.moving } else { &mut desk.walls };
                        heap.push(id, pixel, fx + sx / n, fy + sy / n, n / SAMPLES as f32);
                    }
                }
            }
        }
        desk.walls.close();
        desk.sky.close();
    }

    /// Finds the people whose shadow or closeness matters in this square,
    /// and the lamps that light it.
    #[inline(always)]
    fn prepare(&self, tile: &Tile, desk: &mut Desk) {
        desk.shadows.clear();
        desk.close.clear();
        desk.lamps.clear();
        desk.clouds.clear();
        if desk.walls.count == 0 && desk.moving.count == 0 {
            return;
        }
        for (i, (p, s)) in self.people.iter().zip(self.silhouettes).enumerate() {
            if tile.sees(self.view, s.low, s.high) {
                desk.shadows.push(i);
            }
            let around = |k: f32| p.balls.iter().fold(if k < 0.0 { [f32::MAX; 3] } else { [f32::MIN; 3] }, |a, b| {
                [0, 1, 2].map(|i| if k < 0.0 { a[i].min(b.0[i] - 40.0) } else { a[i].max(b.0[i] + 40.0) })
            });
            if tile.sees(self.view, around(-1.0), around(1.0)) {
                desk.close.push(i);
            }
        }
        for &(at, r) in self.clouds {
            // The cloud, and the air in its shadow.
            let end = add(at, scale(self.palette.sun_way, -900.0));
            let (low, high) = ([0, 1, 2].map(|i| at[i].min(end[i]) - r * 1.6), [0, 1, 2].map(|i| at[i].max(end[i]) + r * 1.6));
            if tile.sees(self.view, low, high) {
                desk.clouds.push((at, r));
            }
        }
        for l in self.lamps {
            if tile.sees(self.view, l.at.map(|v| v - l.reach), l.at.map(|v| v + l.reach)) {
                desk.lamps.push(*l);
            }
        }
    }

    #[inline(always)]
    fn way(&self, desk: &Heap, n: usize) -> Wide3 {
        let x = Wide::from(|i| desk.x[n + i]);
        let y = Wide::from(|i| desk.y[n + i]);
        let v = self.view;
        let along = |k: usize| x * v.across[k] + y * v.down[k] + v.corner[k];
        Wide3(along(0), along(1), along(2))
    }

    /// Eight places on walls.
    #[inline(always)]
    fn wall(&self, tile: &Tile, desk: &mut Desk, n: usize) {
        let _ = tile;
        let view = self.view;
        let palette = self.palette;
        let way = self.way(&desk.walls, n);
        let faces: [&super::bake::Face; LANES] = std::array::from_fn(|i| &self.baked.faces[desk.walls.id[n + i] as usize]);
        let charts: [&super::bake::Chart; LANES] = std::array::from_fn(|i| &self.baked.charts[faces[i].chart as usize]);
        let normal = Wide3::from(|i| faces[i].normal);
        let far = Wide::from(|i| faces[i].far);

        // Where the way through the pixel meets the wall.
        let slant = normal.dot(way);
        let slant = Wide::of(1e-7).over(slant.abs()).pick(Wide::of(1e-7), slant);
        let t = ((far - normal.dot(Wide3::of(view.eye))) / slant).between(1.0, 40_000.0);
        let stretch = way.dot(way).sqrt();
        let distance = t * stretch;
        let at = Wide3::of(view.eye).add(way.times(t));

        // Its two coordinates along the wall.
        let along_x = Mask::from(|i| charts[i].axis == 0);
        let along_z = Mask::from(|i| charts[i].axis == 2);
        let u = along_x.pick(at.1, at.0);
        let v = along_z.pick(at.1, at.2);

        // The baked light, smooth between its dots.
        let x = ((u - Wide::from(|i| charts[i].from[0])) * Wide::from(|i| charts[i].dots)).max(Wide::of(0.0));
        let y = ((v - Wide::from(|i| charts[i].from[1])) * Wide::from(|i| charts[i].dots)).max(Wide::of(0.0));
        let x = x.min(Wide::from(|i| charts[i].wide as f32 - 1.001));
        let y = y.min(Wide::from(|i| charts[i].high as f32 - 1.001));
        let (left, top) = (x.floor(), y.floor());
        let (fx, fy) = (x - left, y - top);
        let (column, row) = (left.whole(), top.whole());
        let mut dots = [[[0u32; LANES]; 2]; 4];
        for i in 0..LANES {
            let c = charts[i];
            let first = (c.first + row[i] as u32 * c.wide + column[i] as u32) as usize;
            let below = first + c.wide as usize;
            let light = &self.baked.light;
            for (k, [a, b, c, d]) in [light[first], light[first + 1], light[below], light[below + 1]].into_iter().enumerate() {
                dots[k][0][i] = u32::from(a) | u32::from(b) << 16;
                dots[k][1][i] = u32::from(c) | u32::from(d) << 16;
            }
        }
        let between = |f: &dyn Fn(&[Whole; 2]) -> Wide| f(&dots[0]).mix(f(&dots[1]), fx).mix(f(&dots[2]).mix(f(&dots[3]), fx), fy);
        let unpack = |v: Wide| v * v * (BRIGHTEST / (65535.0 * 65535.0));
        let baked = Wide3(unpack(between(&|d| half(&d[0], 0))), unpack(between(&|d| half(&d[0], 16))), unpack(between(&|d| half(&d[1], 0))));
        let facing = between(&|d| half(&d[1], 18)) * (2.0 / 16383.0) - Wide::of(1.0);
        // What the sun does at the four dots around: 1 means all in the sun.
        let state: Whole = whole(|i| {
            let all = [0, 1, 2, 3].map(|k| dots[k][1][i] >> 16 & 3);
            if all[0] == all[1] && all[0] == all[2] && all[0] == all[3] { all[0] } else { 2 }
        });

        // What the wall is made of here.
        let grazing = (slant.abs() / stretch).max(Wide::of(0.12));
        let size = t * view.pixel();
        let blur = size / grazing.sqrt();
        let far_off = Wide::of(SPAN / 2400.0);
        let [slow, patches, _, _] = self.textures.at([CLOUDY as u32; LANES], u * far_off, v * far_off, blur * 0.1);
        let height = at.2 - Wide::from(|i| charts[i].foot);
        let coats: [&Coat; LANES] = std::array::from_fn(|i| if height.0[i] < 38.0 { &palette.skirting } else { &charts[i].coat });
        let turned = Mask::from(|i| charts[i].turned);
        let [tone, bare, lean_u, lean_v] = self.textures.at(whole(|i| coats[i].stuff as u32), turned.pick(v, u), turned.pick(u, v), blur);
        // Plaster falls off low down and where the slow noise says so.
        let plaster = Mask::from(|i| coats[i].stuff == Stuff::Plaster);
        let fallen = ((patches - Wide::of(0.62)) * 9.0 + (Wide::of(60.0) - height.max(Wide::of(0.0))).max(Wide::of(0.0)) * 0.012).between(0.0, 1.0);
        let bare = plaster.pick(bare * (Wide::of(0.30) + fallen * 0.70), bare);
        // A thin ledge above the skirting, lit from above and dark below.
        let mut ledge = Wide::of(0.0);
        let near_ledge = height.over(Wide::of(30.0)) & Wide::of(44.0).over(height);
        if near_ledge.any() {
            let soft = |edge: f32| ((height - Wide::of(edge)) / blur.max(Wide::of(0.4)) + Wide::of(0.5)).between(0.0, 1.0);
            ledge = near_ledge.pick((soft(36.2) - soft(38.0)) * 0.35 - (soft(34.6) - soft(36.2)) * 0.35, ledge);
        }
        let (colour, worn) = (Wide3::from(|i| coats[i].colour), Wide3::from(|i| coats[i].worn));
        let mut colour = colour.mix(worn, bare);
        colour = colour.times((Wide::of(1.0) + tone) * (Wide::of(1.0) + slow * 0.30));

        // The worn, bright rim where a wall ends.
        let rim = {
            let inside = |k: usize| u * Wide::from(|i| faces[i].rims[k][0]) + v * Wide::from(|i| faces[i].rims[k][1]) + Wide::from(|i| faces[i].rims[k][2]);
            let d = inside(0).min(inside(1)).min(inside(2)).abs();
            let wide = size.max(Wide::of(0.55));
            let line = Wide::of(1.0) - (d / wide - Wide::of(0.6)).between(0.0, 1.0);
            line * (Wide::of(0.8) / wide).min(Wide::of(1.0))
        };

        // The sun.
        let sun_way = palette.sun_way;
        let (sun_u, sun_v) = (along_x.pick(Wide::of(sun_way[1]), Wide::of(sun_way[0])), along_z.pick(Wide::of(sun_way[1]), Wide::of(sun_way[2])));
        let (lean_u, lean_v) = (turned.pick(lean_v, lean_u), turned.pick(lean_u, lean_v));
        let flat = facing.max(Wide::of(0.0));
        let grain = (lean_u * sun_u + lean_v * sun_v) * 0.55;
        let fronting = (flat + grain * flat.smooth(0.0, 0.25)).between(0.0, 1.1) + rim * flat * 0.35;
        let mut sun = [0.0f32; LANES];
        for i in 0..LANES {
            if facing.0[i] > 0.0 {
                sun[i] = match state[i] as u16 {
                    DARK => 0.0,
                    SUNNY => 1.0,
                    _ => self.baked.shadow.soft(at.lane(i), faces[i].normal),
                };
            }
        }
        let mut sun = Wide(sun) * fronting;
        let shadow = &self.baked.shadow;
        for &p in &desk.shadows {
            let s = &self.silhouettes[p];
            let x = at.dot(Wide3::of(shadow.right)) - s.middle[0];
            let y = at.dot(Wide3::of(shadow.up)) - s.middle[1];
            let z = at.dot(Wide3::of(shadow.way));
            let inside = Wide::of(Silhouette::HALF).over(x.abs()) & Wide::of(Silhouette::HALF).over(y.abs()) & sun.over(Wide::of(0.0));
            if inside.any() {
                for i in 0..LANES {
                    if inside.0[i] != 0 && z.0[i] < s.middle[2] + 40.0 {
                        sun.0[i] *= s.soft(x.0[i] + s.middle[0], y.0[i] + s.middle[1], z.0[i], 1.0);
                    }
                }
            }
        }

        // The sky, kept off by people standing near and by smoke.
        let mut open = Wide::of(1.0);
        for &(middle, r) in &desk.clouds {
            let to = Wide3(Wide::of(middle[0]) - at.0, Wide::of(middle[1]) - at.1, Wide::of(middle[2]) - at.2);
            let along = to.dot(Wide3::of(sun_way));
            let d2 = to.dot(to);
            let beside = (d2 - along * along).max(Wide::of(0.0)).sqrt();
            let shade = (Wide::of(1.0) - beside.smooth(r * 0.55, r * 1.05)) * along.smooth(-r, 0.0);
            sun = sun * (Wide::of(1.0) - shade * 0.9);
            open = open * (Wide::of(1.0) - (Wide::of(1.0) - d2.sqrt().smooth(r * 0.6, r * 1.6)) * 0.5);
        }
        for &p in &desk.close {
            for &(middle, r) in &self.people[p].balls {
                let to = Wide3(Wide::of(middle[0]) - at.0, Wide::of(middle[1]) - at.1, Wide::of(middle[2]) - at.2);
                let d2 = to.dot(to).max(Wide::of(r * r * 0.5));
                let d = d2.sqrt();
                let toward = (normal.dot(to).abs() / d).between(0.0, 1.0);
                open = open * (Wide::of(1.0) - (toward * (r * r) / d2).min(Wide::of(0.85)));
            }
        }
        let relief = Wide::of(1.0) + along_z.pick(Wide::of(0.0), lean_v * 0.35) - bare * 0.12 + rim * 0.30 + ledge;
        let sky = baked.times(relief.max(Wide::of(0.0)) * open);
        let mut light = sky.add(Wide3::of(palette.sun).times(sun * std::f32::consts::FRAC_1_PI));
        for l in &desk.lamps {
            light = light.add(lamp_light(l, at, normal));
        }
        let mut shine = colour.by(light);

        // The air between here and the eye.
        shine = self.air(shine, way, distance, stretch, at.2);
        for i in 0..LANES {
            let share = desk.walls.share[n + i];
            if share > 0.0 {
                desk.put(desk.walls.pixel[n + i], shine.lane(i), share);
            }
        }
    }

    #[inline(always)]
    fn air(&self, shine: Wide3, way: Wide3, distance: Wide, stretch: Wide, height: Wide) -> Wide3 {
        let palette = self.palette;
        let near_sun = (way.dot(Wide3::of(palette.sun_way)) / stretch).between(0.0, 1.0);
        let near_sun = near_sun * near_sun * near_sun;
        let _ = height;
        let gone = Wide::of(1.0) - fade((distance - Wide::of(250.0)).max(Wide::of(0.0)) * (1.0 / palette.sight));
        let air = Wide3::of(palette.haze).mix(Wide3::of(palette.glow), near_sun * 0.8);
        shine.mix(air, gone * 0.92)
    }

    /// Eight places in the sky.
    #[inline(always)]
    fn sky(&self, tile: &Tile, desk: &mut Desk, n: usize) {
        let _ = tile;
        let way = self.way(&desk.sky, n);
        for i in 0..LANES {
            let share = desk.sky.share[n + i];
            if share > 0.0 {
                let way = unit(way.lane(i));
                desk.put(desk.sky.pixel[n + i], self.heaven(way), share);
            }
        }
    }

    /// The sky with its clouds and sun, one way.
    fn heaven(&self, way: V3) -> V3 {
        let palette = self.palette;
        let mut sky = palette.sky(way);
        let toward = dot(way, palette.sun_way);
        if way[2] > 0.015 {
            let cloud = |x: f32, y: f32, blur: f32| self.textures.at([CLOUDY as u32; LANES], Wide::of(x), Wide::of(y), Wide::of(blur))[0].0[0];
            // Two layers of thin, drawn-out cloud.
            let k = 420.0 / (way[2] + 0.10);
            let (x, y) = (way[0] * k + self.second * 1.2, way[1] * k);
            let blur = 0.9 / (way[2] + 0.10);
            let a = cloud(x * 0.21, y * 0.45, blur * 0.5);
            let b = cloud(x * 0.65 + 90.0, y * 1.3 + 31.0, blur);
            let thick = ((a + 0.35 * b - 0.03) * 4.2).clamp(0.0, 1.0);
            let thick = thick * thick * (3.0 - 2.0 * thick) * ((way[2] - 0.015) * 5.0).min(1.0) * 0.6;
            let bright = 1.0 + 0.8 * toward.max(0.0).powi(4);
            let cloud = [0, 1, 2].map(|i| (0.55 * palette.glow[i] + 0.55 * palette.horizon[i]) * bright);
            sky = add(scale(sky, 1.0 - thick), scale(cloud, thick));
        }
        // The far haze reaches up a little.
        let low = 1.0 - ((way[2] - 0.0) / 0.22).clamp(0.0, 1.0);
        let near_sun = toward.max(0.0).powi(3) * 0.8;
        let far = add(scale(palette.haze, 1.0 - near_sun), scale(palette.glow, near_sun));
        sky = add(scale(sky, 1.0 - low * low * 0.92), scale(far, low * low * 0.92));
        let disc = ((toward - 0.99935) / 0.00025).clamp(0.0, 1.0);
        let halo = toward.max(0.0).powi(300) * 0.8;
        add(sky, scale(palette.sun, disc * 5.0 + halo))
    }

    /// One place on a person or a thing.
    #[inline(always)]
    fn moving(&self, tile: &Tile, desk: &mut Desk, n: usize) {
        let _ = tile;
        let view = self.view;
        let heap = &desk.moving;
        let (pixel, share) = (heap.pixel[n], heap.share[n]);
        let index = (heap.id[n] - MOVING) as usize;
        let triangle = &self.mesh.triangles[index];
        let way = view.way(heap.x[n], heap.y[n]);
        let corners = triangle.corners.map(|c| sub(self.mesh.points[c as usize], view.eye));
        // Each corner's share where the way meets the triangle.
        let edges = [cross(corners[1], corners[2]), cross(corners[2], corners[0]), cross(corners[0], corners[1])];
        let flat = add(add(edges[0], edges[1]), edges[2]);
        let turn = dot(flat, way);
        let over = 1.0 / if turn.abs() < 1e-9 { 1e-9 } else { turn };
        let mut parts = edges.map(|e| (dot(e, way) * over).clamp(0.0, 1.0));
        let all = (parts[0] + parts[1] + parts[2]).max(1e-6);
        parts = parts.map(|p| p / all);
        let mix = |v: [V3; 3]| add(add(scale(v[0], parts[0]), scale(v[1], parts[1])), scale(v[2], parts[2]));
        let from_eye = mix(corners);
        let at = add(from_eye, view.eye);
        let mut normal = unit(mix(triangle.corners.map(|c| self.mesh.normals[c as usize])));
        let distance = length(from_eye);
        let look = scale(from_eye, 1.0 / distance.max(1e-6));
        if dot(normal, look) > 0.2 {
            normal = scale(normal, -1.0);
        }
        let open = triangle.corners.iter().zip(parts).map(|(&c, p)| self.mesh.open[c as usize] * p).sum::<f32>();
        let person = self.people.get(self.owners[index] as usize);
        let colour = person.map_or_else(|| super::paint(triangle.paint, None, self.accent), |p| p.paints[triangle.paint as usize]);

        let palette = self.palette;
        let shadow = &self.baked.shadow;
        // Cloth lets the light creep a little around the edge of the shade.
        let facing = dot(normal, palette.sun_way);
        let wrapped = ((facing + 0.18) / 1.18).max(0.0);
        let mut sun = 0.0;
        if wrapped > 0.0 {
            sun = shadow.soft(add(at, scale(palette.sun_way, 1.0)), palette.sun_way);
            if sun > 0.0 {
                let place = [dot(at, shadow.right), dot(at, shadow.up), dot(at, shadow.way)];
                for &p in &desk.shadows {
                    let s = &self.silhouettes[p];
                    if (place[0] - s.middle[0]).abs() < Silhouette::HALF && (place[1] - s.middle[1]).abs() < Silhouette::HALF && place[2] < s.middle[2] + 40.0 {
                        let own = self.owners[index] as usize == p;
                        sun *= s.soft(place[0], place[1], place[2], if own { 2.2 } else { 1.0 });
                    }
                }
            }
        }
        let around = person.map_or(&self.around, |p| &p.around);
        let mut sky = [0.0; 3];
        for (k, sides) in around.iter().enumerate() {
            let side = usize::from(normal[k] < 0.0);
            sky = add(sky, scale(sides[side], normal[k] * normal[k]));
        }
        let mut light = add(scale(sky, open), scale(palette.sun, sun * wrapped * std::f32::consts::FRAC_1_PI));
        for l in &desk.lamps {
            let to = sub(l.at, at);
            let far = length(to);
            if far < l.reach {
                let k = lamp_fall(far, l.reach) * (0.35 + 0.65 * dot(normal, to) / far.max(1.0)).max(0.0);
                light = add(light, scale(l.colour, k));
            }
        }
        let mut shine = [0, 1, 2].map(|i| colour[i] * light[i]);

        // A sheen, and light around the outline against the sun and sky.
        let (gloss, tight) = match triangle.paint {
            Paint::Lens => (1.4, 60),
            Paint::Gun | Paint::GunLight => (0.45, 24),
            Paint::Helmet => (0.22, 18),
            Paint::Boot | Paint::Glove => (0.10, 10),
            _ => (0.03, 6),
        };
        let half = unit(sub(palette.sun_way, look));
        let glint = dot(normal, half).max(0.0).powi(tight) * gloss * sun;
        shine = add(shine, scale(palette.sun, glint * 0.5));
        let edge = 1.0 - dot(normal, look).abs();
        let edge2 = edge * edge;
        let rim = edge2 * edge * (0.35 + 0.65 * normal[2].max(0.0)) * open;
        shine = add(shine, scale(palette.sky(add(look, scale(normal, 1.2))), rim * 0.55));
        let hero = person.is_some_and(|p| p.hero);
        if hero {
            // The film's player has a bright outline of their own.
            let line = ((edge - 0.68) / 0.30).clamp(0.0, 1.0);
            shine = add(shine, scale(self.accent, line * line * 0.80));
        }
        if triangle.paint == Paint::Mark {
            shine = add(shine, scale(colour, if hero { 0.9 } else { 0.30 }));
        }
        if triangle.paint == Paint::BombLight {
            shine = add(shine, scale([3.0, 0.12, 0.05], self.bomb_light));
        }
        if let Some(p) = person.filter(|p| p.hurt > 0.02) {
            shine = add(shine, scale([1.0, 0.12, 0.06], p.hurt * (0.07 + 0.5 * edge2)));
        }
        let gone = 1.0 - (-(distance - 250.0).max(0.0) / palette.sight).exp();
        let shine = add(scale(shine, 1.0 - gone * 0.8), scale(palette.haze, gone * 0.8));
        desk.put(pixel, shine, share);
    }
}

/// How much of a lamp's light arrives.
#[inline(always)]
fn lamp_fall(far: f32, reach: f32) -> f32 {
    let edge = (1.0 - (far / reach) * (far / reach)).max(0.0);
    edge * edge / (1.0 + (far / 40.0) * (far / 40.0))
}

#[inline(always)]
fn lamp_light(l: &Lamp, at: Wide3, normal: Wide3) -> Wide3 {
    let to = Wide3(Wide::of(l.at[0]) - at.0, Wide::of(l.at[1]) - at.1, Wide::of(l.at[2]) - at.2);
    let d2 = to.dot(to);
    let edge = (Wide::of(1.0) - d2 * (1.0 / (l.reach * l.reach))).max(Wide::of(0.0));
    let toward = normal.dot(to).abs() / d2.sqrt().max(Wide::of(1.0));
    let k = edge * edge / (Wide::of(1.0) + d2 * (1.0 / 1600.0)) * (Wide::of(0.25) + toward * 0.75);
    Wide3::of(l.colour).times(k)
}
