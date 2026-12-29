//! Solids widened by the box that moves through them, so that sweeping the
//! box is following a line, and a tree that finds the few a line may touch.

use crate::{Vec3, cross, dot, sub, unit};

/// How far outside a surface a box that touches it is kept, and how deep a
/// box that starts inside one may be for the surface still to stop it.
const TOUCH: f64 = 0.05;

/// Half the box's size each way. What moves is its centre.
pub type Half = [f64; 3];

/// A convex solid as the planes around it, already widened by the box.
/// Relative to `origin`, so that 32 bits are enough.
#[derive(Clone)]
struct Convex {
    origin: [f32; 3],
    first: u32,
    count: u16,
    pub tag: u16,
}

#[derive(Clone, Copy)]
struct Bounds {
    min: [f32; 3],
    max: [f32; 3],
}

impl Bounds {
    const NONE: Bounds = Bounds { min: [f32::INFINITY; 3], max: [f32::NEG_INFINITY; 3] };

    fn add(&mut self, o: &Bounds) {
        for i in 0..3 {
            self.min[i] = self.min[i].min(o.min[i]);
            self.max[i] = self.max[i].max(o.max[i]);
        }
    }

    fn area(&self) -> f32 {
        let d: [f32; 3] = std::array::from_fn(|i| (self.max[i] - self.min[i]).max(0.0));
        d[0] * d[1] + d[1] * d[2] + d[2] * d[0]
    }
}

/// A node of the tree: `count` solids from `first`, or, if that is 0, the
/// next node and the one at `first`.
#[derive(Clone, Copy)]
struct Node {
    bounds: Bounds,
    first: u32,
    count: u32,
}

/// The first thing a sweep hits.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hit {
    /// How far along the sweep, from 0 to 1.
    pub at: f64,
    pub normal: Vec3,
    /// What was hit: the tag the solid was added with.
    pub tag: u16,
    /// Whether it breaks instead of stopping what hits it.
    pub breaks: bool,
}

/// Collects solids for a [`Tree`].
pub struct Builder {
    half: Half,
    solids: Vec<Convex>,
    bounds: Vec<Bounds>,
    planes: Vec<[f32; 4]>,
    /// The tags of what breaks when it is hit.
    pub breaks: Vec<u16>,
}

impl Builder {
    pub fn new(half: Half) -> Self {
        Self { half, solids: Vec::new(), bounds: Vec::new(), planes: Vec::new(), breaks: Vec::new() }
    }

    /// Adds a convex solid by its corners, the outward normals of its faces,
    /// and its edges as pairs of corners.
    pub fn convex(&mut self, corners: &[Vec3], normals: &[Vec3], edges: &[(usize, usize)], tag: u16) {
        let Some(&origin) = corners.first() else { return };
        let local: Vec<Vec3> = corners.iter().map(|c| sub(*c, origin)).collect();
        let half = self.half;
        let first = self.planes.len();
        let support = |n: Vec3| local.iter().map(|c| dot(*c, n)).fold(f64::NEG_INFINITY, f64::max);
        let planes = &mut self.planes;
        let mut add = |n: Vec3, corners: f64| {
            let d = corners + half[0] * n[0].abs() + half[1] * n[1].abs() + half[2] * n[2].abs();
            let plane = [n[0] as f32, n[1] as f32, n[2] as f32, d as f32];
            let same = |p: &[f32; 4]| {
                p[0] * plane[0] + p[1] * plane[1] + p[2] * plane[2] > 0.999_999 && (p[3] - plane[3]).abs() < 1e-3
            };
            if !planes[first..].iter().any(same) {
                planes.push(plane);
            }
        };
        for n in normals {
            add(*n, support(*n));
        }
        let mut bounds = Bounds::NONE;
        for axis in 0..3 {
            for sign in [1.0, -1.0] {
                let mut n = [0.0; 3];
                n[axis] = sign;
                let s = support(n);
                add(n, s);
                let edge = (origin[axis] + sign * (s + half[axis] + 2.0 * TOUCH)) as f32;
                if sign > 0.0 { bounds.max[axis] = edge } else { bounds.min[axis] = edge }
            }
        }
        // Where an edge of the solid slides along an edge of the box.
        for &(a, b) in edges {
            let along = sub(local[b], local[a]);
            for axis in 0..3 {
                let mut e = [0.0; 3];
                e[axis] = 1.0;
                let Some(n) = unit(cross(along, e)) else { continue };
                for n in [n, n.map(|x| -x)] {
                    let (s, here) = (support(n), dot(local[a], n));
                    // Only an edge that is outermost that way makes a face.
                    if here >= s - 1e-3 {
                        add(n, s);
                    }
                }
            }
        }
        let count = u16::try_from(self.planes.len() - first).expect("a solid has few planes");
        self.solids.push(Convex { origin: origin.map(|x| x as f32), first: first as u32, count, tag });
        // The origin is stored rounded: take that back into the planes.
        let off: Vec3 = std::array::from_fn(|i| origin[i] - f64::from(origin[i] as f32));
        for p in &mut self.planes[first..] {
            p[3] += dot([p[0].into(), p[1].into(), p[2].into()], off) as f32;
        }
        self.bounds.push(bounds);
    }

    pub fn triangle(&mut self, c: [Vec3; 3], tag: u16) {
        let Some(n) = unit(cross(sub(c[1], c[0]), sub(c[2], c[0]))) else { return };
        self.convex(&c, &[n, n.map(|x| -x)], &[(0, 1), (1, 2), (2, 0)], tag);
    }

    pub fn build(self) -> Tree {
        let mut order: Vec<u32> = (0..self.solids.len() as u32).collect();
        let mut nodes = Vec::new();
        if !order.is_empty() {
            split(&self.bounds, &mut order, 0, &mut nodes);
        }
        let mut planes = Vec::with_capacity(self.planes.len());
        let mut solids = Vec::with_capacity(self.solids.len());
        for &i in &order {
            let mut s = self.solids[i as usize].clone();
            let from = s.first as usize;
            s.first = planes.len() as u32;
            planes.extend_from_slice(&self.planes[from..from + usize::from(s.count)]);
            solids.push(s);
        }
        Tree { nodes, solids, planes, breaks: self.breaks }
    }
}

/// Fewer solids than this aren't worth a thread.
const ALONE: usize = 1 << 15;

/// Puts the solids of `order`, which starts at `offset`, into nodes.
fn split(bounds: &[Bounds], order: &mut [u32], offset: usize, nodes: &mut Vec<Node>) {
    const BINS: usize = 16;
    let mut all = Bounds::NONE;
    order.iter().for_each(|i| all.add(&bounds[*i as usize]));
    let at = nodes.len();
    nodes.push(Node { bounds: all, first: offset as u32, count: order.len() as u32 });
    if order.len() <= 2 {
        return;
    }
    let centre = |i: u32, axis: usize| bounds[i as usize].min[axis] + bounds[i as usize].max[axis];
    let mut best = (all.area() * order.len() as f32, 0, 0.0);
    for axis in 0..3 {
        let (lo, hi) = order.iter().map(|i| centre(*i, axis)).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), c| (a.min(c), b.max(c)));
        if hi - lo < 1e-3 {
            continue;
        }
        let bin = |c: f32| (((c - lo) / (hi - lo) * BINS as f32) as usize).min(BINS - 1);
        let mut bins = [(Bounds::NONE, 0u32); BINS];
        for i in order.iter() {
            let b = &mut bins[bin(centre(*i, axis))];
            b.0.add(&bounds[*i as usize]);
            b.1 += 1;
        }
        // The size and number of all up to a bin, from the one end and the other.
        let upto = |bins: &mut dyn Iterator<Item = &(Bounds, u32)>| {
            let (mut b, mut n) = (Bounds::NONE, 0);
            let mut out = [(0.0, 0); BINS];
            for ((x, k), out) in bins.zip(&mut out) {
                b.add(x);
                n += k;
                *out = (b.area(), n);
            }
            out
        };
        let (left, right) = (upto(&mut bins.iter()), upto(&mut bins.iter().rev()));
        for cut in 1..BINS {
            let ((a, n), (b, m)) = (left[cut - 1], right[BINS - 1 - cut]);
            let cost = a * n as f32 + b * m as f32 + all.area() * 1.0;
            if n > 0 && m > 0 && cost < best.0 {
                best = (cost, axis + 1, lo + (hi - lo) * cut as f32 / BINS as f32);
            }
        }
    }
    let (_, axis, cut) = best;
    if axis == 0 && order.len() <= 8 {
        return;
    }
    let mut middle = 0;
    if axis > 0 {
        for i in 0..order.len() {
            if centre(order[i], axis - 1) < cut {
                order.swap(i, middle);
                middle += 1;
            }
        }
    }
    if middle == 0 || middle == order.len() {
        middle = order.len() / 2;
    }
    let (left, right) = order.split_at_mut(middle);
    let second;
    if left.len().min(right.len()) < ALONE {
        split(bounds, left, offset, nodes);
        second = nodes.len() as u32;
        split(bounds, right, offset + middle, nodes);
    } else {
        // Both at once, and then the nodes of the second behind the first's.
        let others = std::thread::scope(|scope| {
            let right = scope.spawn(move || {
                let mut nodes = Vec::new();
                split(bounds, right, offset + middle, &mut nodes);
                nodes
            });
            split(bounds, left, offset, nodes);
            right.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic))
        });
        second = nodes.len() as u32;
        nodes.extend(others.into_iter().map(|n| if n.count == 0 { Node { first: n.first + second, ..n } } else { n }));
    }
    nodes[at].first = second;
    nodes[at].count = 0;
}

/// Solids to sweep the box through.
pub struct Tree {
    nodes: Vec<Node>,
    solids: Vec<Convex>,
    planes: Vec<[f32; 4]>,
    breaks: Vec<u16>,
}

impl Tree {
    pub fn len(&self) -> usize {
        self.solids.len()
    }

    pub fn is_empty(&self) -> bool {
        self.solids.is_empty()
    }

    /// The first solid the box meets on its way from `from` by `by`, of those
    /// whose tag `wanted` accepts. Solids it starts deep inside of don't count.
    pub fn sweep(&self, from: Vec3, by: Vec3, wanted: impl Fn(u16) -> bool) -> Option<Hit> {
        if self.nodes.is_empty() {
            return None;
        }
        let start = from.map(|x| x as f32);
        let inverse: [f32; 3] = std::array::from_fn(|i| 1.0 / if by[i].abs() < 1e-12 { 1e-12 } else { by[i] as f32 });
        let mut hit: Option<Hit> = None;
        let mut limit = 1.0f32;
        let mut stack = [0u32; 64];
        let mut depth = 1;
        while depth > 0 {
            depth -= 1;
            let mut at = stack[depth] as usize;
            loop {
                let node = &self.nodes[at];
                if enter(&node.bounds, start, inverse, limit).is_none() {
                    break;
                }
                if node.count > 0 {
                    for i in node.first..node.first + node.count {
                        let solid = &self.solids[i as usize];
                        if !wanted(solid.tag) {
                            continue;
                        }
                        if let Some((t, normal)) = self.meet(solid, from, by)
                            && hit.is_none_or(|h| t < h.at)
                        {
                            hit = Some(Hit { at: t, normal, tag: solid.tag, breaks: false });
                            limit = t as f32 + 1e-6;
                        }
                    }
                    break;
                }
                let (a, b) = (at + 1, node.first as usize);
                let near = enter(&self.nodes[a].bounds, start, inverse, limit);
                let far = enter(&self.nodes[b].bounds, start, inverse, limit);
                at = match (near, far) {
                    (Some(x), Some(y)) => {
                        let (first, then) = if x <= y { (a, b) } else { (b, a) };
                        stack[depth] = then as u32;
                        depth += 1;
                        first
                    }
                    (Some(_), None) => a,
                    (None, Some(_)) => b,
                    (None, None) => break,
                };
            }
        }
        hit.map(|h| Hit { breaks: self.breaks.contains(&h.tag), ..h })
    }

    /// The box around everything, as its lowest and highest corner.
    pub fn bounds(&self) -> Option<([f32; 3], [f32; 3])> {
        self.nodes.first().map(|n| (n.bounds.min, n.bounds.max))
    }

    /// How long, at most `longest` seconds, a thing thrown from `from` at
    /// `speed` that falls by `gravity` surely stays more than `gap` clear of
    /// everything.
    pub fn clear(&self, from: Vec3, speed: Vec3, gravity: f64, gap: f32, longest: f64) -> f64 {
        let mut left = longest as f32;
        let (at, v, g) = (from.map(|x| x as f32), speed.map(|x| x as f32), gravity as f32);
        // Where it is within the time left, along each axis.
        let reach = |left: f32| -> ([f32; 3], [f32; 3]) {
            let mut min = at;
            let mut max = at;
            for i in 0..3 {
                let fall = if i == 2 { g / 2.0 * left * left } else { 0.0 };
                let end = at[i] + v[i] * left - fall;
                min[i] = min[i].min(end) - gap;
                max[i] = max[i].max(end) + gap;
            }
            if v[2] > 0.0 && v[2] < g * left {
                max[2] = max[2].max(at[2] + v[2] * v[2] / (2.0 * g) + gap);
            }
            (min, max)
        };
        let (mut min, mut max) = reach(left);
        let mut stack = [0u32; 64];
        let mut depth = usize::from(!self.nodes.is_empty());
        while depth > 0 {
            depth -= 1;
            let node = &self.nodes[stack[depth] as usize];
            if (0..3).any(|i| node.bounds.min[i] > max[i] || node.bounds.max[i] < min[i]) {
                continue;
            }
            if node.count == 0 {
                // The nearer one last, to be looked at first: it may shorten the time.
                let (a, b) = (stack[depth] + 1, node.first);
                let away = |n: u32| {
                    let b = &self.nodes[n as usize].bounds;
                    (0..3).map(|i| (b.min[i] - at[i]).max(at[i] - b.max[i]).max(0.0)).fold(0.0, f32::max)
                };
                let (near, far) = if away(a) <= away(b) { (a, b) } else { (b, a) };
                stack[depth] = far;
                stack[depth + 1] = near;
                depth += 2;
                continue;
            }
            for s in &self.solids[node.first as usize..(node.first + node.count) as usize] {
                let time = self.apart(s, from, v, g, gap, left);
                if time < left {
                    left = time;
                    if left <= 0.0 {
                        return 0.0;
                    }
                    (min, max) = reach(left);
                }
            }
        }
        left.into()
    }

    /// How long one of a solid's planes keeps it apart from the thrown thing.
    fn apart(&self, s: &Convex, from: Vec3, v: [f32; 3], g: f32, gap: f32, enough: f32) -> f32 {
        let at: [f32; 3] = std::array::from_fn(|i| (from[i] - f64::from(s.origin[i])) as f32);
        let mut best = 0.0f32;
        for p in &self.planes[s.first as usize..s.first as usize + usize::from(s.count)] {
            let here = p[0] * at[0] + p[1] * at[1] + p[2] * at[2] - p[3] - gap;
            if here <= 0.0 {
                continue;
            }
            // here + speed t - fall t² = 0
            let speed = p[0] * v[0] + p[1] * v[1] + p[2] * v[2];
            let fall = g / 2.0 * p[2];
            let root = speed * speed + 4.0 * fall * here;
            let time = if root < 0.0 {
                f32::INFINITY
            } else {
                let below = root.sqrt() - speed;
                if below > 0.0 { 2.0 * here / below } else { f32::INFINITY }
            };
            best = best.max(time);
            if best >= enough {
                break;
            }
        }
        best
    }

    /// Where the line enters a solid, and through which face.
    fn meet(&self, s: &Convex, from: Vec3, by: Vec3) -> Option<(f64, Vec3)> {
        let start: [f32; 3] = std::array::from_fn(|i| (from[i] - f64::from(s.origin[i])) as f32);
        let by = by.map(|x| x as f32);
        let (mut enter, mut leave, mut face) = (f32::NEG_INFINITY, 1.0f32, usize::MAX);
        let planes = &self.planes[s.first as usize..s.first as usize + usize::from(s.count)];
        // The surface the start is closest to, seen from inside.
        let (mut closest, mut nearest) = (f32::NEG_INFINITY, (0, 0.0));
        for (i, p) in planes.iter().enumerate() {
            let gap = p[0] * start[0] + p[1] * start[1] + p[2] * start[2] - p[3];
            let speed = p[0] * by[0] + p[1] * by[1] + p[2] * by[2];
            if gap > closest {
                (closest, nearest) = (gap, (i, speed));
            }
            if speed < 0.0 {
                let t = -gap / speed;
                if t > enter {
                    (enter, face) = (t, i);
                }
            } else if gap > 0.0 {
                // Outside, and not getting closer.
                return None;
            } else if speed > 0.0 {
                leave = leave.min(-gap / speed);
            }
            if enter > leave {
                return None;
            }
        }
        if closest <= 0.0 {
            // Inside from the start. If only just, and going deeper, the
            // surface is where the box is now.
            if closest < -(TOUCH as f32) || nearest.1 >= 0.0 {
                return None;
            }
            (enter, face) = (0.0, nearest.0);
        } else if face == usize::MAX {
            return None;
        }
        let p = planes[face];
        Some((f64::from(enter.max(0.0)), [p[0].into(), p[1].into(), p[2].into()]))
    }
}

fn enter(b: &Bounds, start: [f32; 3], inverse: [f32; 3], limit: f32) -> Option<f32> {
    let (mut near, mut far) = (0.0f32, limit);
    for i in 0..3 {
        let (a, z) = ((b.min[i] - start[i]) * inverse[i], (b.max[i] - start[i]) * inverse[i]);
        near = near.max(a.min(z));
        far = far.min(a.max(z));
    }
    (near <= far).then_some(near)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn cube(b: &mut Builder, min: Vec3, max: Vec3, tag: u16) {
        let corner = |i: usize| std::array::from_fn(|a| if i >> a & 1 == 1 { max[a] } else { min[a] });
        let corners: Vec<Vec3> = (0..8).map(corner).collect();
        let normals: Vec<Vec3> = (0..6).map(|i| std::array::from_fn(|a| if a == i / 2 { 1.0 - 2.0 * (i % 2) as f64 } else { 0.0 })).collect();
        let edges: Vec<(usize, usize)> =
            (0..8usize).flat_map(|i| (0..3).filter(move |a| i >> a & 1 == 0).map(move |a| (i, i | 1 << a))).collect();
        b.convex(&corners, &normals, &edges, tag);
    }

    #[test]
    fn the_box_stops_at_its_own_width() {
        let mut b = Builder::new([2.0; 3]);
        b.triangle([[-100.0, -100.0, 0.0], [100.0, -100.0, 0.0], [0.0, 200.0, 0.0]], 7);
        let t = b.build();
        let hit = t.sweep([0.0, 0.0, 12.0], [0.0, 0.0, -20.0], |_| true).unwrap();
        assert!((hit.at - 0.5).abs() < 1e-6, "{hit:?}");
        assert_eq!((hit.normal, hit.tag), ([0.0, 0.0, 1.0], 7));
        assert_eq!(t.sweep([0.0, 0.0, 12.0], [0.0, 0.0, -9.0], |_| true), None);
        assert_eq!(t.sweep([0.0, 0.0, 12.0], [0.0, 0.0, -20.0], |tag| tag != 7), None);
        // From below too, and past the edge not at all.
        assert_eq!(t.sweep([0.0, 0.0, -12.0], [0.0, 0.0, 20.0], |_| true).unwrap().normal, [0.0, 0.0, -1.0]);
        assert_eq!(t.sweep([0.0, -103.0, 12.0], [0.0, 0.0, -20.0], |_| true), None);
        assert!(t.sweep([0.0, -101.0, 12.0], [0.0, 0.0, -20.0], |_| true).is_some());
    }

    #[test]
    fn the_nearest_of_many_is_hit() {
        let mut b = Builder::new([2.0; 3]);
        for i in 0..200u16 {
            let x = f64::from(i) * 10.0;
            cube(&mut b, [x, -5.0, -5.0], [x + 1.0, 5.0, 5.0], i);
        }
        let t = b.build();
        for i in 1..200u16 {
            let x = f64::from(i) * 10.0;
            let hit = t.sweep([x - 5.0, 0.0, 0.0], [2000.0, 0.0, 0.0], |_| true).unwrap();
            assert_eq!(hit.tag, i);
            assert!((hit.at * 2000.0 - 3.0).abs() < 1e-3);
        }
    }

    #[test]
    fn an_edge_is_met_along_its_own_slope() {
        // A roof's ridge along y; the box falls beside it.
        let mut b = Builder::new([2.0; 3]);
        b.triangle([[0.0, -50.0, 0.0], [0.0, 50.0, 0.0], [50.0, 0.0, -50.0]], 0);
        b.triangle([[0.0, -50.0, 0.0], [-50.0, 0.0, -50.0], [0.0, 50.0, 0.0]], 1);
        let t = b.build();
        let hit = t.sweep([1.0, 0.0, 10.0], [0.0, 0.0, -20.0], |_| true).unwrap();
        assert!((hit.at * 20.0 - 8.0).abs() < 1e-4, "the box's underside is on the ridge: {hit:?}");
        assert_eq!(hit.normal, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn touching_stops_and_deep_inside_does_not() {
        let mut b = Builder::new([2.0; 3]);
        cube(&mut b, [-10.0; 3], [10.0; 3], 0);
        let t = b.build();
        assert_eq!(t.sweep([0.0, 0.0, 12.0], [0.0, 0.0, -1.0], |_| true).unwrap().at, 0.0);
        assert_eq!(t.sweep([0.0, 0.0, 12.0], [0.0, 0.0, 1.0], |_| true), None);
        assert_eq!(t.sweep([0.0, 0.0, 12.0], [5.0, 0.0, 0.0], |_| true), None);
        assert_eq!(t.sweep([0.0, 0.0, 0.0], [50.0, 0.0, 0.0], |_| true), None);
    }
}
