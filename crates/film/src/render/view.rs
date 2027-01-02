//! The camera's side of things: which way each point of the picture looks,
//! and which triangle is seen there.
//!
//! The picture is cut in small squares. Each square walks the map's tree of
//! boxes from near to far and leaves out every box that is behind what it
//! has already drawn, so hidden streets cost nothing.

use super::wide::{LANES, Mask, Wide};
use crate::plan::Camera;
use crate::world::{Node, V3, World, add, cross, dot, scale, sub, unit};

/// A square's side, in pixels.
pub const TILE: usize = 32;
/// Places looked at in every pixel, for clean edges.
pub const SAMPLES: usize = 4;
pub const PLACES: [[f32; 2]; SAMPLES] = [[0.375, 0.125], [0.875, 0.375], [0.125, 0.625], [0.625, 0.875]];
/// Nothing nearer than this is drawn, in game units.
const NEAR: f32 = 3.0;
/// No triangle: the sky.
pub const SKY: u32 = u32::MAX;

pub struct View {
    pub eye: V3,
    /// The way through the picture's top left corner, and the steps from one
    /// pixel to the next. Its length straight ahead is 1.
    pub corner: V3,
    pub across: V3,
    pub down: V3,
    pub ahead: V3,
    pub width: usize,
    pub height: usize,
}

impl View {
    pub fn new(camera: &Camera, width: usize, height: usize) -> View {
        let ahead = unit(sub(camera.target, camera.eye));
        let side = cross(ahead, [0.0, 0.0, 1.0]);
        let right = if dot(side, side) < 1e-6 { [1.0, 0.0, 0.0] } else { unit(side) };
        let up = cross(right, ahead);
        let (sin, cos) = camera.roll.to_radians().sin_cos();
        let (right, up) = (sub(scale(right, cos), scale(up, sin)), add(scale(up, cos), scale(right, sin)));
        let step = 2.0 * (camera.fov.to_radians() / 2.0).tan() / height as f32;
        let (across, down) = (scale(right, step), scale(up, -step));
        let corner = sub(ahead, add(scale(across, width as f32 / 2.0), scale(down, height as f32 / 2.0)));
        View { eye: camera.eye, corner, across, down, ahead, width, height }
    }

    /// The way through a place in the picture, 1 long straight ahead.
    pub fn way(&self, x: f32, y: f32) -> V3 {
        add(self.corner, add(scale(self.across, x), scale(self.down, y)))
    }

    /// Where a point is in the picture, and how far ahead.
    pub fn place(&self, p: V3) -> Option<(f32, f32, f32)> {
        let d = sub(p, self.eye);
        let z = dot(d, self.ahead);
        if z < NEAR {
            return None;
        }
        let step = dot(self.across, self.across);
        let x = dot(d, self.across) / (z * step) + self.width as f32 / 2.0;
        let y = dot(d, self.down) / (z * step) + self.height as f32 / 2.0;
        Some((x, y, z))
    }

    /// The size of a pixel at distance 1.
    pub fn pixel(&self) -> f32 {
        dot(self.across, self.across).sqrt()
    }
}

/// One square of the picture: for every place in every pixel, what is seen
/// there and 1 over how far ahead it is.
pub struct Tile {
    pub x: usize,
    pub y: usize,
    pub near: [[[Wide; TILE / LANES]; TILE]; SAMPLES],
    pub seen: [[[[u32; LANES]; TILE / LANES]; TILE]; SAMPLES],
    /// The way through the square's top left corner.
    corner: V3,
    /// Planes through the eye that the square lies between.
    sides: [V3; 4],
    /// 1 over the farthest distance drawn so far; 0 while there is a hole.
    far: f32,
    drawn: u32,
}

/// Where a linear amount grows: `a * x + b * y + c`.
type Slope = [f32; 3];

impl Tile {
    pub fn new() -> Box<Tile> {
        Box::new(Tile {
            x: 0,
            y: 0,
            near: [[[Wide([0.0; LANES]); TILE / LANES]; TILE]; SAMPLES],
            seen: [[[[SKY; LANES]; TILE / LANES]; TILE]; SAMPLES],
            corner: [0.0; 3],
            sides: [[0.0; 3]; 4],
            far: 0.0,
            drawn: 0,
        })
    }

    #[inline(always)]
    pub fn start(&mut self, view: &View, x: usize, y: usize) {
        (self.x, self.y) = (x, y);
        self.near = [[[Wide([0.0; LANES]); TILE / LANES]; TILE]; SAMPLES];
        self.seen = [[[[SKY; LANES]; TILE / LANES]; TILE]; SAMPLES];
        let (x, y, t) = (x as f32, y as f32, TILE as f32);
        self.corner = view.way(x, y);
        let corners = [self.corner, view.way(x + t, y), view.way(x + t, y + t), view.way(x, y + t)];
        let middle = view.way(x + t / 2.0, y + t / 2.0);
        self.sides = [0, 1, 2, 3].map(|i| {
            let side = cross(corners[i], corners[(i + 1) % 4]);
            if dot(side, middle) < 0.0 { scale(side, -1.0) } else { side }
        });
        (self.far, self.drawn) = (0.0, 0);
    }

    /// 1 over how near a box can be, or `None` when it is outside the square
    /// or behind what is drawn.
    #[inline(always)]
    fn reach(&self, view: &View, low: V3, high: V3) -> Option<f32> {
        let farthest = |way: V3| {
            let mut sum = 0.0;
            for i in 0..3 {
                sum += way[i] * (if way[i] > 0.0 { high[i] } else { low[i] } - view.eye[i]);
            }
            sum
        };
        if self.sides.iter().any(|&s| farthest(s) < 0.0) || farthest(view.ahead) < NEAR {
            return None;
        }
        let nearest = -farthest(scale(view.ahead, -1.0));
        let reach = 1.0 / nearest.max(NEAR);
        (reach > self.far).then_some(reach)
    }

    /// Draws the map's walls, each a hair nearer by a factor: of two in the
    /// same place always the same one shows.
    #[inline(always)]
    pub fn walls(&mut self, view: &View, world: &World, nearer: impl Fn(u32) -> f32) {
        let mut stack = [(0u32, 0.0f32); 96];
        let root: &Node = &world.nodes[0];
        let Some(reach) = self.reach(view, root.low, root.high) else { return };
        stack[0] = (0, reach);
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let (n, reach) = stack[top];
            if reach <= self.far {
                continue;
            }
            let node = &world.nodes[n as usize];
            if node.count == 0 {
                let [a, b] = [node.first, node.first + 1].map(|n| {
                    let node = &world.nodes[n as usize];
                    (n, self.reach(view, node.low, node.high))
                });
                for (n, reach) in if a.1 > b.1 { [b, a] } else { [a, b] } {
                    if let Some(reach) = reach {
                        stack[top] = (n, reach);
                        top += 1;
                    }
                }
                continue;
            }
            for i in node.first..node.first + node.count {
                let [a, e1, e2] = world.sides[i as usize];
                let a = sub(a, view.eye);
                self.triangle(view, [a, add(a, e1), add(a, e2)], i, nearer(i));
            }
            if self.drawn > 24 {
                self.drawn = 0;
                self.far = self.near.iter().flatten().flatten().fold(f32::MAX, |m, w| {
                    let mut low = m;
                    for v in w.0 {
                        low = low.min(v);
                    }
                    low
                });
            }
        }
    }

    /// Whether anything in a box can be seen in this square.
    #[inline(always)]
    pub fn sees(&self, view: &View, low: V3, high: V3) -> bool {
        self.reach(view, low, high).is_some()
    }

    /// Draws a triangle given from the eye.
    #[inline(always)]
    pub fn triangle(&mut self, view: &View, [a, b, c]: [V3; 3], id: u32, nearer: f32) {
        let mut edges = [cross(b, c), cross(c, a), cross(a, b)];
        let flat = add(add(edges[0], edges[1]), edges[2]);
        let mut volume = dot(flat, a);
        if volume < 0.0 {
            edges = edges.map(|e| scale(e, -1.0));
            volume = -volume;
        }
        if volume < 1e-6 {
            return;
        }
        // How big each corner's share is, over the picture; together they
        // give 1 over the distance.
        let slope = |e: V3| -> Slope { [dot(e, view.across), dot(e, view.down), dot(e, self.corner)] };
        let edges = edges.map(slope);
        let over = nearer / volume;
        let near: Slope = [0, 1, 2].map(|i| (edges[0][i] + edges[1][i] + edges[2][i]) * over);

        let (mut left, mut right, mut top, mut bottom) = (0i32, TILE as i32 - 1, 0i32, TILE as i32 - 1);
        let ahead = [a, b, c].map(|p| dot(p, view.ahead));
        if ahead[0] > NEAR && ahead[1] > NEAR && ahead[2] > NEAR {
            let step = 1.0 / dot(view.across, view.across);
            let (mut low, mut high) = ([f32::MAX; 2], [f32::MIN; 2]);
            for (p, z) in [a, b, c].into_iter().zip(ahead) {
                let k = step / z;
                let at = [
                    dot(p, view.across) * k + (view.width / 2) as f32 - self.x as f32,
                    dot(p, view.down) * k + (view.height / 2) as f32 - self.y as f32,
                ];
                for i in 0..2 {
                    low[i] = low[i].min(at[i]);
                    high[i] = high[i].max(at[i]);
                }
            }
            // Between two rows or columns of sample places: nothing to draw.
            left = left.max((low[0] - 0.9).clamp(-1.0, 99.0).ceil() as i32);
            right = right.min((high[0] - 0.1).clamp(-1.0, 99.0).floor() as i32);
            top = top.max((low[1] - 0.9).clamp(-1.0, 99.0).ceil() as i32);
            bottom = bottom.min((high[1] - 0.1).clamp(-1.0, 99.0).floor() as i32);
            if left > right || top > bottom {
                return;
            }
        }
        // Most triangles in a square either miss it or cover it: look at the
        // corners of the part in question before going through its pixels.
        let mut whole = true;
        for e in edges {
            let (dx, dy) = (e[0] * (right - left + 1) as f32, e[1] * (bottom - top + 1) as f32);
            let at = e[2] + e[0] * left as f32 + e[1] * top as f32;
            if at + dx.max(0.0) + dy.max(0.0) < 0.0 {
                return;
            }
            whole &= at + dx.min(0.0) + dy.min(0.0) >= 0.0;
        }
        const COLUMN: Wide = Wide([0.0, 1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0]);
        let (first, last) = (left as usize / LANES, right as usize / LANES);
        let zero = Wide::of(0.0);
        let most = Wide::of(1.0 / NEAR);
        for (s, [sx, sy]) in PLACES.into_iter().enumerate() {
            for y in top as usize..=bottom as usize {
                let at = |s: Slope| COLUMN * s[0] + ((y as f32 + sy) * s[1] + s[2] + sx * s[0]);
                let start = [at(edges[0]), at(edges[1]), at(edges[2]), at(near)];
                for g in first..=last {
                    let go = |i: usize, s: Slope| start[i] + (g * LANES) as f32 * s[0];
                    let inside = if whole {
                        Mask::from(|i| (g * LANES + i) as i32 >= left && (g * LANES + i) as i32 <= right)
                    } else {
                        go(0, edges[0]).at_least(zero) & go(1, edges[1]).at_least(zero) & go(2, edges[2]).at_least(zero)
                    };
                    let n = go(3, near);
                    let old = self.near[s][y][g];
                    let draw: Mask = inside & n.over(old) & most.over(n);
                    if draw.any() {
                        self.near[s][y][g] = draw.pick(n, old);
                        self.seen[s][y][g] = draw.pick_id(id, self.seen[s][y][g]);
                        self.drawn += 1;
                    }
                }
            }
        }
    }
}
