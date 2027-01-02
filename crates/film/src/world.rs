//! A map's walls as triangles, and quick answers about what is in the way.

use std::path::Path;

use anyhow::{Context, Result, ensure};

pub type V3 = [f32; 3];

pub fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn scale(a: V3, k: f32) -> V3 {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}
pub fn length(a: V3) -> f32 {
    dot(a, a).sqrt()
}
pub fn unit(a: V3) -> V3 {
    scale(a, 1.0 / length(a).max(1e-9))
}

/// A box around some triangles, and the two boxes inside it.
#[derive(Clone)]
pub(crate) struct Node {
    pub low: V3,
    /// A leaf's first triangle in `order`, else the left child; the right one follows it.
    pub first: u32,
    pub high: V3,
    /// How many triangles a leaf has; 0 for a branch.
    pub count: u32,
}

/// Triangles that lie close together: a stretch of [`World::order`].
#[derive(Debug, Clone, Copy)]
pub struct Group {
    pub first: u32,
    pub count: u32,
    pub low: V3,
    pub high: V3,
}

/// Where a ray stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub distance: f32,
    pub triangle: u32,
}

#[derive(Clone)]
pub struct World {
    pub points: Vec<V3>,
    pub triangles: Vec<[u32; 3]>,
    pub(crate) nodes: Vec<Node>,
    /// The triangles sorted so that close ones are next to each other.
    pub order: Vec<u32>,
    /// One corner and the two sides from it, in the same order as `order`:
    /// what a ray needs, side by side in memory.
    pub(crate) sides: Vec<[V3; 3]>,
}

impl World {
    /// Reads awpy's `AWMH` format, as in geometry.zip.
    pub fn read(path: &Path) -> Result<World> {
        let data = std::fs::read(path).with_context(|| format!("reading the map {}", path.display()))?;
        ensure!(data.len() >= 16 && &data[..4] == b"AWMH", "{} is not a map mesh", path.display());
        let word = |i: usize| u32::from_le_bytes(data[i..i + 4].try_into().expect("four bytes"));
        ensure!(word(4) == 1, "unknown version of the map mesh");
        let (points, triangles) = (word(8) as usize, word(12) as usize);
        ensure!(data.len() == 16 + 12 * (points + triangles), "the map mesh is cut short");
        let point = |i: usize| [0, 4, 8].map(|k| f32::from_bits(word(16 + 12 * i + k)));
        let corners = |i: usize| [0, 4, 8].map(|k| word(16 + 12 * (points + i) + k));
        let points_: Vec<V3> = (0..points).map(point).collect();
        let triangles: Vec<[u32; 3]> = (0..triangles).map(corners).collect();
        ensure!(triangles.iter().flatten().all(|&c| (c as usize) < points), "the map mesh points outside itself");
        Ok(World::new(points_, triangles))
    }

    pub fn new(points: Vec<V3>, triangles: Vec<[u32; 3]>) -> World {
        let count = triangles.len() as u32;
        let mut world = World { points, order: (0..count).collect(), triangles, nodes: Vec::new(), sides: Vec::new() };
        let boxes: Vec<(V3, V3)> = (0..count)
            .map(|t| {
                let [a, b, c] = world.corners(t);
                ([0, 1, 2].map(|i| a[i].min(b[i]).min(c[i])), [0, 1, 2].map(|i| a[i].max(b[i]).max(c[i])))
            })
            .collect();
        world.nodes.push(Node { low: [0.0; 3], high: [0.0; 3], first: 0, count });
        let mut todo = vec![0usize];
        while let Some(n) = todo.pop() {
            let (first, count) = (world.nodes[n].first as usize, world.nodes[n].count as usize);
            let inside = &mut world.order[first..first + count];
            let (low, high) = inside.iter().fold(NOTHING, |b, &t| around(b, boxes[t as usize]));
            (world.nodes[n].low, world.nodes[n].high) = (low, high);
            let Some(half) = split(inside, &boxes) else { continue };
            let left = world.nodes.len();
            for (first, count) in [(first, half), (first + half, count - half)] {
                world.nodes.push(Node { low, high, first: first as u32, count: count as u32 });
            }
            (world.nodes[n].first, world.nodes[n].count) = (left as u32, 0);
            todo.extend([left, left + 1]);
        }
        world.sides = world.order.iter().map(|&t| world.corners(t)).map(|[a, b, c]| [a, sub(b, a), sub(c, a)]).collect();
        world
    }

    pub fn corners(&self, triangle: u32) -> [V3; 3] {
        self.triangles[triangle as usize].map(|p| self.points[p as usize])
    }

    /// Groups of up to `most` triangles that lie close together, each a stretch
    /// of `order` with the box around it.
    pub fn groups(&self, most: u32) -> Vec<Group> {
        let mut out = Vec::new();
        let mut todo = if self.order.is_empty() { Vec::new() } else { vec![(0u32, self.order.len() as u32)] };
        while let Some((n, count)) = todo.pop() {
            let node = &self.nodes[n as usize];
            if node.count == 0 && count > most {
                let left = self.size(node.first);
                todo.extend([(node.first, left), (node.first + 1, count - left)]);
            } else {
                out.push(Group { first: self.start(n), count, low: node.low, high: node.high });
            }
        }
        out
    }

    /// How many triangles are inside a node's box.
    fn size(&self, n: u32) -> u32 {
        let node = &self.nodes[n as usize];
        if node.count > 0 { node.count } else { self.size(node.first) + self.size(node.first + 1) }
    }

    /// Where a node's triangles start in `order`.
    fn start(&self, n: u32) -> u32 {
        let node = &self.nodes[n as usize];
        if node.count > 0 { node.first } else { self.start(node.first) }
    }

    /// The first wall from `from` along `way` (of length 1), up to `most` away.
    /// Walls count from both sides.
    pub fn ray(&self, from: V3, way: V3, most: f32) -> Option<Stop> {
        if self.order.is_empty() {
            return None;
        }
        let over = way.map(|d| 1.0 / if d.abs() < 1e-12 { 1e-12f32.copysign(d) } else { d });
        // Where the ray enters a box, if it does before `most`. A little
        // slack, for walls that lie flat in their box.
        let enters = |node: &Node, most: f32| {
            let (mut enter, mut leave) = (0.0f32, most);
            for i in 0..3 {
                let (a, b) = ((node.low[i] - from[i]) * over[i], (node.high[i] - from[i]) * over[i]);
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
            }
            (enter <= leave + 1e-3).then_some(enter)
        };
        let mut best: Option<Stop> = None;
        let mut stack = [(0u32, 0.0f32); 96];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let (n, enter) = stack[top];
            if enter > best.map_or(most, |b| b.distance) + 1e-3 {
                continue;
            }
            let node = &self.nodes[n as usize];
            if node.count == 0 {
                let far = best.map_or(most, |b| b.distance);
                let near = [node.first, node.first + 1].map(|n| (n, enters(&self.nodes[n as usize], far)));
                // The nearer box last, so it is looked into first.
                let order = if near[0].1 <= near[1].1 { [near[1], near[0]] } else { near };
                for (n, enter) in order {
                    if let Some(enter) = enter {
                        stack[top] = (n, enter);
                        top += 1;
                    }
                }
                continue;
            }
            for i in node.first as usize..(node.first + node.count) as usize {
                let [a, e1, e2] = self.sides[i];
                let p = cross(way, e2);
                let det = dot(e1, p);
                if det.abs() < 1e-9 {
                    continue;
                }
                let s = scale(sub(from, a), 1.0 / det);
                let u = dot(s, p);
                let q = cross(s, e1);
                let v = dot(way, q);
                let distance = dot(e2, q);
                if u >= 0.0 && v >= 0.0 && u + v <= 1.0 && distance > 0.0 && distance <= best.map_or(most, |b| b.distance) {
                    best = Some(Stop { distance, triangle: self.order[i] });
                }
            }
        }
        best
    }

    /// Whether nothing is between two points.
    pub fn sees(&self, a: V3, b: V3) -> bool {
        let way = sub(b, a);
        let far = length(way);
        far < 1e-3 || self.ray(a, scale(way, 1.0 / far), far).is_none()
    }

    /// How far the nearest wall is from `at`, up to `most`.
    pub fn room(&self, at: V3, most: f32) -> f32 {
        let mut best = most * most;
        let mut stack = if self.order.is_empty() { vec![] } else { vec![0u32] };
        while let Some(n) = stack.pop() {
            let node = &self.nodes[n as usize];
            let out = [0, 1, 2].map(|i| (node.low[i] - at[i]).max(at[i] - node.high[i]).max(0.0));
            if dot(out, out) >= best {
                continue;
            }
            if node.count == 0 {
                stack.extend([node.first, node.first + 1]);
                continue;
            }
            for &t in &self.order[node.first as usize..(node.first + node.count) as usize] {
                let away = sub(nearest(at, self.corners(t)), at);
                best = best.min(dot(away, away));
            }
        }
        best.sqrt()
    }
}

/// A box around no point at all.
const NOTHING: (V3, V3) = ([f32::MAX; 3], [f32::MIN; 3]);

/// The box around two boxes.
fn around(a: (V3, V3), b: (V3, V3)) -> (V3, V3) {
    ([0, 1, 2].map(|i| a.0[i].min(b.0[i])), [0, 1, 2].map(|i| a.1[i].max(b.1[i])))
}

/// How likely a ray is to cross a box.
fn surface((low, high): (V3, V3)) -> f32 {
    let [x, y, z] = [0, 1, 2].map(|i| (high[i] - low[i]).max(0.0));
    x * y + y * z + z * x
}

/// Sorts triangles into two groups that a ray rarely crosses both of, and
/// says how many are in the first; `None` when they are few enough to stay
/// together.
fn split(inside: &mut [u32], boxes: &[(V3, V3)]) -> Option<usize> {
    const BINS: usize = 16;
    if inside.len() <= 4 {
        return None;
    }
    let middle = |t: u32, i: usize| boxes[t as usize].0[i] + boxes[t as usize].1[i];
    let (mut near, mut far) = NOTHING;
    for &t in inside.iter() {
        for i in 0..3 {
            near[i] = near[i].min(middle(t, i));
            far[i] = far[i].max(middle(t, i));
        }
    }
    let bin = |t: u32, i: usize| (((middle(t, i) - near[i]) / (far[i] - near[i]) * BINS as f32) as usize).min(BINS - 1);
    let mut best: Option<(f32, usize, usize)> = None;
    for axis in (0..3).filter(|&i| far[i] > near[i]) {
        let mut bins = [(0usize, NOTHING); BINS];
        for &t in inside.iter() {
            let b = &mut bins[bin(t, axis)];
            *b = (b.0 + 1, around(b.1, boxes[t as usize]));
        }
        let mut right = [0.0; BINS];
        let mut sum = (0, NOTHING);
        for i in (1..BINS).rev() {
            sum = (sum.0 + bins[i].0, around(sum.1, bins[i].1));
            right[i] = if sum.0 > 0 { surface(sum.1) * sum.0 as f32 } else { f32::MAX };
        }
        let mut sum = (0, NOTHING);
        for i in 1..BINS {
            sum = (sum.0 + bins[i - 1].0, around(sum.1, bins[i - 1].1));
            let cost = surface(sum.1) * sum.0 as f32 + right[i];
            if sum.0 > 0 && right[i] < f32::MAX && best.is_none_or(|b| cost < b.0) {
                best = Some((cost, axis, i));
            }
        }
    }
    let Some((_, axis, at)) = best else { return Some(inside.len() / 2) };
    let mut half = 0;
    for i in 0..inside.len() {
        if bin(inside[i], axis) < at {
            inside.swap(i, half);
            half += 1;
        }
    }
    Some(half)
}

/// The point of a triangle nearest to `p`.
fn nearest(p: V3, [a, b, c]: [V3; 3]) -> V3 {
    let (ab, ac, ap) = (sub(b, a), sub(c, a), sub(p, a));
    let (d1, d2) = (dot(ab, ap), dot(ac, ap));
    if d1 <= 0.0 && d2 <= 0.0 {
        return a;
    }
    let bp = sub(p, b);
    let (d3, d4) = (dot(ab, bp), dot(ac, bp));
    if d3 >= 0.0 && d4 <= d3 {
        return b;
    }
    let vc = d1 * d4 - d3 * d2;
    if vc <= 0.0 && d1 >= 0.0 && d3 <= 0.0 {
        return add(a, scale(ab, d1 / (d1 - d3)));
    }
    let cp = sub(p, c);
    let (d5, d6) = (dot(ab, cp), dot(ac, cp));
    if d6 >= 0.0 && d5 <= d6 {
        return c;
    }
    let vb = d5 * d2 - d1 * d6;
    if vb <= 0.0 && d2 >= 0.0 && d6 <= 0.0 {
        return add(a, scale(ac, d2 / (d2 - d6)));
    }
    let va = d3 * d6 - d5 * d4;
    if va <= 0.0 && d4 - d3 >= 0.0 && d5 - d6 >= 0.0 {
        return add(b, scale(sub(c, b), (d4 - d3) / ((d4 - d3) + (d5 - d6))));
    }
    let over = 1.0 / (va + vb + vc);
    add(a, add(scale(ab, vb * over), scale(ac, vc * over)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A floor of many small squares at z 0, and a wall at x 100.
    fn room() -> World {
        let (mut points, mut triangles) = (vec![], vec![]);
        let mut square = |p: [V3; 4]| {
            let n = points.len() as u32;
            points.extend(p);
            triangles.extend([[n, n + 1, n + 2], [n, n + 2, n + 3]]);
        };
        for i in 0..20 {
            for j in 0..20 {
                let (x, y) = (i as f32 * 10.0, j as f32 * 10.0);
                square([[x, y, 0.0], [x + 10.0, y, 0.0], [x + 10.0, y + 10.0, 0.0], [x, y + 10.0, 0.0]]);
            }
        }
        square([[100.0, 0.0, 0.0], [100.0, 200.0, 0.0], [100.0, 200.0, 100.0], [100.0, 0.0, 100.0]]);
        World::new(points, triangles)
    }

    #[test]
    fn a_ray_stops_at_the_first_wall_from_either_side() {
        let w = room();
        assert!((w.ray([50.0, 50.0, 50.0], [1.0, 0.0, 0.0], 1e4).unwrap().distance - 50.0).abs() < 1e-3);
        assert!((w.ray([150.0, 50.0, 50.0], [-1.0, 0.0, 0.0], 1e4).unwrap().distance - 50.0).abs() < 1e-3);
        assert!((w.ray([53.0, 57.0, 50.0], [0.0, 0.0, -1.0], 1e4).unwrap().distance - 50.0).abs() < 1e-3);
        assert_eq!(w.ray([50.0, 50.0, 50.0], [-1.0, 0.0, 0.0], 1e4), None);
        assert_eq!(w.ray([50.0, 50.0, 50.0], [1.0, 0.0, 0.0], 40.0), None);
        assert!(!w.sees([50.0, 50.0, 50.0], [150.0, 50.0, 50.0]));
        assert!(w.sees([50.0, 50.0, 50.0], [90.0, 150.0, 5.0]));
    }

    #[test]
    fn groups_hold_every_triangle_once_inside_their_box() {
        let w = room();
        let mut seen = vec![0; w.triangles.len()];
        for g in w.groups(60) {
            assert!(g.count <= 60);
            for &t in &w.order[g.first as usize..(g.first + g.count) as usize] {
                seen[t as usize] += 1;
                assert!(w.corners(t).iter().all(|p| (0..3).all(|i| p[i] >= g.low[i] && p[i] <= g.high[i])));
            }
        }
        assert!(seen.iter().all(|&n| n == 1));
    }

    #[test]
    fn room_is_the_way_to_the_nearest_wall() {
        let w = room();
        assert!((w.room([50.0, 50.0, 30.0], 1e4) - 30.0).abs() < 1e-3);
        assert!((w.room([90.0, 50.0, 30.0], 1e4) - 10.0).abs() < 1e-3);
        assert_eq!(w.room([50.0, 50.0, 300.0], 64.0), 64.0);
    }
}
