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

struct Node {
    low: V3,
    high: V3,
    /// A leaf's first triangle in `order`, else the left child; the right one follows it.
    first: u32,
    /// How many triangles a leaf has; 0 for a branch.
    count: u32,
}

/// Where a ray stops.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stop {
    pub distance: f32,
    pub triangle: u32,
}

pub struct World {
    pub points: Vec<V3>,
    pub triangles: Vec<[u32; 3]>,
    nodes: Vec<Node>,
    order: Vec<u32>,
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
        let mut world = World { points, order: (0..triangles.len() as u32).collect(), triangles, nodes: Vec::new() };
        let middles: Vec<V3> = (0..world.triangles.len() as u32)
            .map(|t| {
                let [a, b, c] = world.corners(t);
                scale(add(add(a, b), c), 1.0 / 3.0)
            })
            .collect();
        world.nodes.push(Node { low: [0.0; 3], high: [0.0; 3], first: 0, count: world.order.len() as u32 });
        let mut todo = vec![0usize];
        while let Some(n) = todo.pop() {
            let (first, count) = (world.nodes[n].first as usize, world.nodes[n].count as usize);
            let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
            let (mut near, mut far) = (low, high);
            for &t in &world.order[first..first + count] {
                for p in world.corners(t) {
                    for i in 0..3 {
                        low[i] = low[i].min(p[i]);
                        high[i] = high[i].max(p[i]);
                    }
                }
                for i in 0..3 {
                    near[i] = near[i].min(middles[t as usize][i]);
                    far[i] = far[i].max(middles[t as usize][i]);
                }
            }
            (world.nodes[n].low, world.nodes[n].high) = (low, high);
            if count <= 4 {
                continue;
            }
            let axis = (0..3).max_by(|&a, &b| (far[a] - near[a]).total_cmp(&(far[b] - near[b]))).expect("three axes");
            let half = count / 2;
            world.order[first..first + count]
                .select_nth_unstable_by(half, |&a, &b| middles[a as usize][axis].total_cmp(&middles[b as usize][axis]));
            let left = world.nodes.len();
            for (first, count) in [(first, half), (first + half, count - half)] {
                world.nodes.push(Node { low, high, first: first as u32, count: count as u32 });
            }
            (world.nodes[n].first, world.nodes[n].count) = (left as u32, 0);
            todo.extend([left, left + 1]);
        }
        world
    }

    pub fn corners(&self, triangle: u32) -> [V3; 3] {
        self.triangles[triangle as usize].map(|p| self.points[p as usize])
    }

    /// The first wall from `from` along `way` (of length 1), up to `most` away.
    /// Walls count from both sides.
    pub fn ray(&self, from: V3, way: V3, most: f32) -> Option<Stop> {
        if self.order.is_empty() {
            return None;
        }
        let over = way.map(|d| 1.0 / if d.abs() < 1e-12 { 1e-12f32.copysign(d) } else { d });
        let mut best: Option<Stop> = None;
        let mut stack = [0u32; 64];
        let mut top = 1;
        while top > 0 {
            top -= 1;
            let node = &self.nodes[stack[top] as usize];
            let (mut enter, mut leave) = (0.0f32, best.map_or(most, |b| b.distance));
            for i in 0..3 {
                let (a, b) = ((node.low[i] - from[i]) * over[i], (node.high[i] - from[i]) * over[i]);
                enter = enter.max(a.min(b));
                leave = leave.min(a.max(b));
            }
            // A little slack, for walls that lie flat in their box.
            if enter > leave + 1e-3 {
                continue;
            }
            if node.count == 0 {
                stack[top] = node.first;
                stack[top + 1] = node.first + 1;
                top += 2;
                continue;
            }
            for &t in &self.order[node.first as usize..(node.first + node.count) as usize] {
                let [a, b, c] = self.corners(t);
                let (e1, e2) = (sub(b, a), sub(c, a));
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
                    best = Some(Stop { distance, triangle: t });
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
    fn room_is_the_way_to_the_nearest_wall() {
        let w = room();
        assert!((w.room([50.0, 50.0, 30.0], 1e4) - 30.0).abs() < 1e-3);
        assert!((w.room([90.0, 50.0, 30.0], 1e4) - 10.0).abs() < 1e-3);
        assert_eq!(w.room([50.0, 50.0, 300.0], 64.0), 64.0);
    }
}
