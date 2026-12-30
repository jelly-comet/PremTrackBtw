//! The people: how a figure's joints lie for what it does, and the body,
//! gear and weapon drawn around them.
//!
//! Every part is a row of rings along a line, closed at both ends. Shapes are
//! our own; sizes are in game units, for someone 72 high.

use cs2_analysis::replay::Side;

use super::moment::{Figure, Foot, Hold, ahead, left_of};
use crate::world::{V3, World, add, cross, dot, length, scale, sub, unit};

/// What a part is painted with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Paint {
    Skin,
    /// Sleeves and shirt, in the side's colour.
    Shirt,
    Trousers,
    Vest,
    Pouch,
    Boot,
    Glove,
    Helmet,
    Band,
    Lens,
    Gun,
    GunLight,
    Wood,
    /// The bright mark of the side, and of the film's player.
    Mark,
    BombLight,
}

/// Every [`Paint`], in its order.
pub const PAINTS: [Paint; 15] = {
    use Paint::*;
    [Skin, Shirt, Trousers, Vest, Pouch, Boot, Glove, Helmet, Band, Lens, Gun, GunLight, Wood, Mark, BombLight]
};

pub struct Triangle {
    pub corners: [u32; 3],
    pub paint: Paint,
}

/// Triangles that lie close together, and the box around them.
pub struct Piece {
    pub first: u32,
    pub count: u32,
    pub low: V3,
    pub high: V3,
    /// Which of the frame's people it belongs to; `u32::MAX` for things.
    pub owner: u32,
}

#[derive(Default)]
pub struct Mesh {
    pub points: Vec<V3>,
    pub normals: Vec<V3>,
    /// How much sky a point sees, from 0 to 1.
    pub open: Vec<f32>,
    pub triangles: Vec<Triangle>,
    pub pieces: Vec<Piece>,
}

/// Directions around a point: right, ahead, up of a body part.
#[derive(Debug, Clone, Copy)]
pub struct Frame {
    pub at: V3,
    pub right: V3,
    pub front: V3,
    pub up: V3,
}

impl Frame {
    /// Up as given, ahead as near to `front` as that allows.
    fn new(at: V3, up: V3, front: V3) -> Frame {
        let up = unit(up);
        let right = unit(cross(front, up));
        Frame { at, right, front: cross(up, right), up }
    }
    fn to(&self, right: f32, front: f32, up: f32) -> V3 {
        add(self.at, add(scale(self.right, right), add(scale(self.front, front), scale(self.up, up))))
    }
    fn moved(&self, right: f32, front: f32, up: f32) -> Frame {
        Frame { at: self.to(right, front, up), ..*self }
    }
    /// Along its own `front`, for things that lie: guns, feet.
    fn along(&self) -> Frame {
        Frame { at: self.at, right: self.right, front: scale(self.up, -1.0), up: self.front }
    }
}

/// How square a ring is.
#[derive(Clone, Copy, PartialEq)]
enum Cut {
    Round,
    Soft,
    Square,
}

const AROUND: usize = 14;

fn cut(shape: Cut) -> &'static [[f32; 2]; AROUND] {
    use std::sync::LazyLock;
    static CUTS: LazyLock<[[[f32; 2]; AROUND]; 3]> = LazyLock::new(|| {
        [2.0f32, 3.0, 9.0].map(|power| {
            std::array::from_fn(|i| {
                let (s, c) = ((i as f32 + 0.5) / AROUND as f32 * std::f32::consts::TAU).sin_cos();
                // Square rings have their dots near the corners.
                let (s, c) = if power > 5.0 { ((s * 1.3).clamp(-1.0, 1.0), (c * 1.3).clamp(-1.0, 1.0)) } else { (s, c) };
                let r = (c.abs().powf(power) + s.abs().powf(power)).powf(-1.0 / power);
                [c * r, s * r]
            })
        })
    });
    &CUTS[shape as usize]
}

/// A ring: its frame's `right` and `front` span it, `up` is the way on.
struct Ring {
    frame: Frame,
    wide: f32,
    deep: f32,
    open: f32,
}

impl Mesh {
    /// A closed shape through rings.
    fn loft(&mut self, shape: Cut, paint: Paint, rings: &[Ring]) {
        let around = cut(shape);
        let first = self.points.len() as u32;
        let n = AROUND as u32;
        for ring in rings {
            for [c, s] in around {
                self.points.push(ring.frame.to(c * ring.wide, s * ring.deep, 0.0));
                self.open.push(ring.open);
            }
        }
        for r in 0..rings.len() as u32 - 1 {
            for i in 0..n {
                let (a, b) = (first + r * n + i, first + r * n + (i + 1) % n);
                self.triangles.push(Triangle { corners: [a, b, b + n], paint });
                self.triangles.push(Triangle { corners: [a, b + n, a + n], paint });
            }
        }
        for (ring, flip) in [(0, true), (rings.len() as u32 - 1, false)] {
            let middle = self.points.len() as u32;
            self.points.push(rings[ring as usize].frame.at);
            self.open.push(rings[ring as usize].open);
            for i in 0..n {
                let (a, b) = (first + ring * n + i, first + ring * n + (i + 1) % n);
                self.triangles.push(Triangle { corners: if flip { [b, a, middle] } else { [a, b, middle] }, paint });
            }
        }
    }

    /// Rings up a frame: `(height, half width, half depth)`.
    fn stack(&mut self, shape: Cut, paint: Paint, frame: &Frame, open: f32, rings: &[(f32, f32, f32)]) {
        let rings: Vec<Ring> = rings.iter().map(|&(up, wide, deep)| Ring { frame: frame.moved(0.0, 0.0, up), wide, deep, open }).collect();
        self.loft(shape, paint, &rings);
    }

    /// A box with soft edges around a point: half sizes to the right, ahead and up.
    fn block(&mut self, paint: Paint, frame: &Frame, open: f32, [wide, deep, high]: V3) {
        let soft = (wide.min(deep).min(high) * 0.35).min(0.9);
        self.stack(
            Cut::Square,
            paint,
            frame,
            open,
            &[(-high, wide - soft, deep - soft), (soft - high, wide, deep), (high - soft, wide, deep), (high, wide - soft, deep - soft)],
        );
    }

    /// A ball, or an egg.
    fn ball(&mut self, paint: Paint, frame: &Frame, open: f32, [wide, deep, high]: V3) {
        let rings = [-0.98f32, -0.8, -0.45, 0.0, 0.45, 0.8, 0.98].map(|h| {
            let r = (1.0 - h * h).sqrt();
            (h * high, r * wide, r * deep)
        });
        self.stack(Cut::Round, paint, frame, open, &rings);
    }

    /// A limb from `a` over the joint `b` to `c`, bending softly. `sizes` are
    /// `(place, half width)`: 0 at `a`, 1 at the joint, 2 at `c`.
    fn limb(&mut self, paint: Paint, [a, b, c]: [V3; 3], side: V3, open: f32, sizes: &[(f32, f32)]) {
        let (d1, d2) = (unit(sub(b, a)), unit(sub(c, b)));
        let rings: Vec<Ring> = sizes
            .iter()
            .map(|&(t, size)| {
                let at = if t <= 1.0 { add(a, scale(sub(b, a), t)) } else { add(b, scale(sub(c, b), t - 1.0)) };
                let k = ((t - 0.75) / 0.5).clamp(0.0, 1.0);
                let way = unit(add(scale(d1, 1.0 - k), scale(d2, k)));
                // The bend cuts the corner a little.
                let near = (1.0 - (t - 1.0).abs() / 0.3).max(0.0);
                let at = add(at, scale(sub(scale(add(a, c), 0.5), b), 0.05 * near));
                Ring { frame: Frame::new(at, way, cross(way, side)), wide: size, deep: size, open }
            })
            .collect();
        self.loft(Cut::Round, paint, &rings);
    }

    /// A round bar from one point to another.
    fn bar(&mut self, paint: Paint, a: V3, b: V3, size: f32, open: f32) {
        let way = unit(sub(b, a));
        let front = if way[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
        let ring = |at, size| Ring { frame: Frame::new(at, way, front), wide: size, deep: size, open };
        self.loft(Cut::Round, paint, &[ring(a, size * 0.8), ring(a, size), ring(b, size), ring(b, size * 0.8)]);
    }

    /// Ends a piece begun at triangle `first`: works out its box.
    fn piece(&mut self, first: usize, owner: u32) {
        let (mut low, mut high) = ([f32::MAX; 3], [f32::MIN; 3]);
        for t in &self.triangles[first..] {
            for c in t.corners {
                let p = self.points[c as usize];
                for i in 0..3 {
                    low[i] = low[i].min(p[i]);
                    high[i] = high[i].max(p[i]);
                }
            }
        }
        if self.triangles.len() > first {
            self.pieces.push(Piece { first: first as u32, count: (self.triangles.len() - first) as u32, low, high, owner });
        }
    }

    /// Works out which way each point faces, from the triangles around it.
    pub fn round_off(&mut self) {
        self.normals.clear();
        self.normals.resize(self.points.len(), [0.0; 3]);
        for t in &self.triangles {
            let [a, b, c] = t.corners.map(|c| self.points[c as usize]);
            let n = cross(sub(b, a), sub(c, a));
            for c in t.corners {
                self.normals[c as usize] = add(self.normals[c as usize], n);
            }
        }
        self.normals.iter_mut().for_each(|n| *n = unit(*n));
    }
}

/// Where a body's joints are. Pairs are left, right.
#[derive(Debug, Clone, Copy)]
pub struct Bones {
    /// At the hips, the shoulders' middle and the head's middle.
    pub hips: Frame,
    pub chest: Frame,
    pub head: Frame,
    pub hip: [V3; 2],
    pub knee: [V3; 2],
    pub ankle: [V3; 2],
    /// A foot's `front` is where the toes point.
    pub foot: [Frame; 2],
    pub shoulder: [V3; 2],
    pub elbow: [V3; 2],
    pub hand: [V3; 2],
    /// The weapon: at its grip, `front` along the barrel.
    pub gun: Frame,
}

const THIGH: f32 = 18.0;
const SHIN: f32 = 17.5;
const UPPER_ARM: f32 = 11.5;
const LOWER_ARM: f32 = 11.0;
/// From the ground to the ankle.
const ANKLE: f32 = 4.2;

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn mix3(a: V3, b: V3, t: f32) -> V3 {
    add(a, scale(sub(b, a), t))
}
fn soft(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Turned around an axis 1 long, in degrees.
fn spin(v: V3, axis: V3, degrees: f32) -> V3 {
    let (sin, cos) = degrees.to_radians().sin_cos();
    add(add(scale(v, cos), scale(cross(axis, v), sin)), scale(axis, dot(axis, v) * (1.0 - cos)))
}
const UP: V3 = [0.0, 0.0, 1.0];

/// The joint between two bones that reach from `a` towards `c`, bent
/// towards `pole`; and the end, which may fall short of `c`.
fn reach(a: V3, c: V3, first: f32, second: f32, pole: V3) -> (V3, V3) {
    let to = sub(c, a);
    let far = length(to).clamp((first - second).abs() + 0.5, (first + second) * 0.998);
    let way = unit(to);
    let along = (far * far + first * first - second * second) / (2.0 * far);
    let out = (first * first - along * along).max(0.0).sqrt();
    let bend = unit(sub(pole, scale(way, dot(pole, way))));
    (add(a, add(scale(way, along), scale(bend, out))), add(a, scale(way, far)))
}

/// Where the hands hold: the other hand's place ahead of the grip and below
/// the barrel, and the muzzle ahead of the grip.
fn grip(hold: Hold) -> (f32, f32, f32) {
    match hold {
        Hold::Rifle => (13.0, -0.6, 27.0),
        Hold::Wooden => (12.5, -0.6, 27.5),
        Hold::Sniper => (14.5, -1.0, 40.0),
        Hold::Smg => (9.5, -1.0, 17.0),
        Hold::Shotgun => (14.0, -0.8, 28.0),
        Hold::Heavy => (13.0, -2.0, 34.0),
        Hold::Pistol => (0.5, -1.2, 8.5),
        Hold::Knife | Hold::Grenade | Hold::Bomb => (0.0, 0.0, 9.0),
    }
}

/// The joints of someone on their feet.
fn upright(f: &Figure) -> Bones {
    let speed = f.velocity[0].hypot(f.velocity[1]);
    let run = (speed / 250.0).min(1.0) * (1.0 - f.air);
    let (hip_front, hip_left) = (ahead(f.hips), left_of(f.hips));
    // The upper body turns with the aim, the right shoulder back for a long gun.
    let bladed = match f.hold {
        Hold::Pistol | Hold::Bomb => 6.0,
        Hold::Knife => 20.0,
        Hold::Grenade => 48.0,
        _ => 30.0,
    };
    let chest_yaw = f.yaw - bladed;
    let front = ahead(f.yaw);

    // The body leans into its speed and against its braking.
    let lean = add(scale(f.velocity, 0.00055), scale(f.push, 0.00013));
    let lean = [lean[0], lean[1], 0.0];
    let lean = scale(lean, (0.26 / length(lean).max(0.26)).min(1.0));
    let stoop = mix(0.10, 0.46, f.crouch) + f.pitch.clamp(-60.0, 60.0) * 0.0035 + 0.03 * f.dip;
    let spine = unit(add(add(UP, scale(front, stoop)), lean));

    let height = mix(35.4, 17.5, f.crouch) - f.dip + f.bob + f.air * 1.5 - 0.8 * run;
    let back = scale(front, -mix(1.6, 5.5, f.crouch));
    let hips = Frame::new(add(add(f.at, [0.0, 0.0, height]), back), unit(add(UP, scale(lean, 0.6))), hip_front);

    let hip = [1.0, -1.0].map(|s| add(hips.at, scale(hip_left, 4.3 * s)));
    let (mut knee, mut ankle, mut foot) = ([[0.0; 3]; 2], [[0.0; 3]; 2], [hips; 2]);
    for i in 0..2 {
        let sign = if i == 0 { 1.0 } else { -1.0 };
        let Foot { at, yaw, heel } = f.feet[i];
        let toes = ahead(yaw);
        // The foot rolls over its ball.
        let ball = add(at, scale(toes, 3.2));
        let axis = left_of(yaw);
        let want = add(ball, spin(add(scale(toes, -5.2), [0.0, 0.0, ANKLE]), axis, heel));
        let pole = add(scale(ahead(f.hips + turn(f.hips, yaw) * 0.5), 1.0), add(scale(hip_left, sign * mix(0.12, 0.34, f.crouch)), [0.0, 0.0, 0.15]));
        (knee[i], ankle[i]) = reach(hip[i], want, THIGH, SHIN, pole);
        foot[i] = Frame::new(ankle[i], spin(UP, axis, heel), spin(toes, axis, heel));
    }

    let kick = f.recoil;
    let chest_at = add(add(hips.at, scale(spine, mix(20.5, 19.0, f.crouch))), scale(front, -0.9 * kick - 1.4 * f.hurt));
    let chest = Frame::new(chest_at, spine, ahead(chest_yaw));
    let aim = {
        let (sin, cos) = (f.pitch - 3.0 * kick).to_radians().sin_cos();
        [front[0] * cos, front[1] * cos, -sin]
    };
    let head_up = unit(add(add(UP, scale(front, 0.004 * f.pitch.clamp(-40.0, 40.0))), scale(lean, 0.4)));
    let neck = add(chest.at, scale(spine, 3.0));
    let mut head = Frame::new(add(neck, add(scale(UP, 6.0), scale(front, 1.9 + 0.8 * f.crouch))), head_up, add(aim, scale(front, 0.4)));
    if f.blinded {
        // Turned away and down from the flash.
        head = Frame::new(head.at, add(head.up, scale(front, 0.45)), add(front, scale(left_of(f.yaw), 0.5)));
    }
    let shoulder = [1.0, -1.0].map(|s| add(chest.at, add(scale(chest.right, -8.2 * s), scale(chest.up, -0.9))));

    let right = scale(left_of(f.yaw), -1.0);
    let gun_up = unit(cross(right, aim));
    let from = |ahead: f32, side: f32, high: f32| add(chest.at, add(scale(aim, ahead - 2.0 * kick), add(scale(right, side), scale(gun_up, high))));
    let sway = run * (f.bob * 0.35);
    let (grip_at, gun_front, gun_up) = match f.hold {
        Hold::Pistol => (from(18.5, 1.2, 3.6 + sway), aim, gun_up),
        Hold::Knife => {
            let point = unit(add(aim, add(scale(gun_up, 0.55), scale(right, -0.35))));
            (from(12.5, 6.0, -5.0 + sway), point, gun_up)
        }
        Hold::Grenade => (add(chest.at, add(scale(front, -1.0), add(scale(right, 11.5), [0.0, 0.0, 8.0]))), aim, gun_up),
        Hold::Bomb => (from(11.0, 2.5, -7.0 + sway), aim, gun_up),
        Hold::Smg => (from(12.0, 4.0, 1.0 + sway), aim, gun_up),
        Hold::Heavy => (from(9.0, 5.5, -5.5 + sway), aim, gun_up),
        // At the eye when scoped, a little lower otherwise.
        _ => (from(10.5, if f.scoped { 3.2 } else { 4.4 }, if f.scoped { 3.4 } else { 1.0 } + sway), aim, gun_up),
    };
    let gun = Frame { at: grip_at, right: unit(cross(gun_front, gun_up)), front: gun_front, up: unit(cross(unit(cross(gun_front, gun_up)), gun_front)) };
    let (other, below, _) = grip(f.hold);
    let holds = match f.hold {
        Hold::Knife => add(chest.at, add(scale(front, 10.0), add(scale(right, -5.5), [0.0, 0.0, -4.0]))),
        Hold::Grenade => add(chest.at, add(scale(aim, 17.0), add(scale(right, -5.0), [0.0, 0.0, 1.0]))),
        Hold::Bomb => gun.to(-6.0, 0.5, -1.0),
        Hold::Pistol => gun.to(-1.4, 0.4, below - 0.6),
        _ => gun.to(-0.4, other, below - 1.2),
    };
    let holds = if f.blinded { add(head.at, add(scale(front, 6.5), scale(right, -2.0))) } else { holds };
    let wrists = [holds, gun.to(0.6, -0.6, -1.8)];
    let (mut elbow, mut hand) = ([[0.0; 3]; 2], [[0.0; 3]; 2]);
    for i in 0..2 {
        let out = if i == 0 { -1.0 } else { 1.0 };
        let pole = add(scale(right, out * if i == 0 { 0.35 } else { 0.75 }), add([0.0, 0.0, -1.0], scale(front, -0.25)));
        (elbow[i], hand[i]) = reach(shoulder[i], wrists[i], UPPER_ARM, LOWER_ARM, pole);
    }
    Bones { hips, chest, head, hip, knee, ankle, foot, shoulder, elbow, hand, gun }
}

fn turn(from: f32, to: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}

/// The joints of someone lying on the ground, fallen towards `way`.
fn lying(f: &Figure, way: f32, floor: &impl Fn(V3) -> f32) -> Bones {
    let along = ahead(way);
    let side = left_of(way);
    // Everyone falls a little differently.
    let own = |n: u32| ((u32::from(f.player) * 2654 + n * 7919) % 101) as f32 / 100.0;
    // On the back when pushed back, on the front when falling ahead.
    let face_up = dot(along, ahead(f.yaw)) < 0.25;
    let faces = if face_up { 1.0 } else { -1.0 };
    let place = |a: f32, s: f32, high: f32| {
        let p = add(f.at, add(scale(along, a), scale(side, s)));
        [p[0], p[1], floor(p) + high]
    };
    let hips_at = place(-3.0, 0.0, 5.2);
    let chest_at = place(16.5, 1.5 * (own(1) - 0.5), 5.6);
    let head_at = place(27.0, 5.0 * (own(2) - 0.5), 4.9);
    let up = unit(sub(chest_at, hips_at));
    let roll = (own(3) - 0.5) * 0.5;
    let belly = add([0.0, 0.0, faces], scale(side, roll));
    let hips = Frame::new(hips_at, up, belly);
    let chest = Frame::new(chest_at, up, add([0.0, 0.0, faces], scale(side, -roll)));
    let head = Frame::new(head_at, sub(head_at, chest_at), add([0.0, 0.0, faces], scale(side, (own(4) - 0.5) * 2.2)));
    let hip = [1.0, -1.0].map(|s| add(hips.at, scale(hips.right, -4.3 * s)));
    let shoulder = [1.0, -1.0].map(|s| add(chest.at, scale(chest.right, -8.2 * s)));
    let (mut knee, mut ankle, mut foot, mut elbow, mut hand) = ([[0.0; 3]; 2], [[0.0; 3]; 2], [hips; 2], [[0.0; 3]; 2], [[0.0; 3]; 2]);
    for i in 0..2 {
        // Which side of the fall this limb lies on.
        let s = if dot(sub(hip[i], hips.at), side) > 0.0 { 1.0 } else { -1.0 };
        let bent = own(5 + i as u32);
        let to = place(-3.0 - mix(34.0, 21.0, bent), s * mix(7.0, 12.0, bent), 3.4);
        let pole = if face_up { add(scale(side, s), [0.0, 0.0, 0.8 * bent]) } else { add(scale(side, s), scale(along, 0.3)) };
        (knee[i], ankle[i]) = reach(hip[i], to, THIGH, SHIN, pole);
        knee[i][2] = knee[i][2].max(floor(knee[i]) + 3.6);
        let toes = if face_up { add([0.0, 0.0, 0.9], scale(side, s * 0.8)) } else { add(scale(along, -1.0), scale(side, s * 0.5)) };
        foot[i] = Frame::new(ankle[i], sub(knee[i], ankle[i]), toes);
        let wide = own(9 + i as u32);
        let to = place(16.0 + mix(-12.0, 14.0, wide), s * mix(17.0, 23.0, own(11 + i as u32)), 2.6);
        (elbow[i], hand[i]) = reach(shoulder[i], to, UPPER_ARM, LOWER_ARM, add(scale(side, s), scale(along, 0.4 - wide)));
        elbow[i][2] = elbow[i][2].max(floor(elbow[i]) + 2.4);
    }
    let gun_at = place(10.0, -26.0, 1.6);
    let gun_front = unit(add(along, scale(side, 0.8 - 1.6 * own(13))));
    let gun = Frame { at: gun_at, front: gun_front, right: UP, up: cross(UP, gun_front) };
    Bones { hips, chest, head, hip, knee, ankle, foot, shoulder, elbow, hand, gun }
}

fn blend(a: &Bones, b: &Bones, t: f32) -> Bones {
    let frame = |a: &Frame, b: &Frame, t: f32| {
        // On the way over, a detour ahead keeps opposite ways from meeting in nothing.
        let up = add(mix3(a.up, b.up, t), scale(a.front, 0.02));
        Frame::new(mix3(a.at, b.at, t), up, add(mix3(a.front, b.front, t), scale(a.up, 0.4 * t * (1.0 - t))))
    };
    let points = |a: [V3; 2], b: [V3; 2]| [mix3(a[0], b[0], t), mix3(a[1], b[1], t)];
    let hips = frame(&a.hips, &b.hips, t);
    let mut out = Bones {
        hips,
        chest: frame(&a.chest, &b.chest, t),
        head: frame(&a.head, &b.head, t),
        hip: [1.0, -1.0].map(|s| add(hips.at, scale(hips.right, -4.3 * s))),
        knee: points(a.knee, b.knee),
        ankle: points(a.ankle, b.ankle),
        foot: [frame(&a.foot[0], &b.foot[0], t), frame(&a.foot[1], &b.foot[1], t)],
        shoulder: a.shoulder,
        elbow: points(a.elbow, b.elbow),
        hand: points(a.hand, b.hand),
        gun: frame(&a.gun, &b.gun, t),
    };
    out.shoulder = [1.0, -1.0].map(|s| add(out.chest.at, add(scale(out.chest.right, -8.2 * s), scale(out.chest.up, -0.9))));
    // Bones keep their length on the way.
    for i in 0..2 {
        (out.knee[i], out.ankle[i]) = reach(out.hip[i], out.ankle[i], THIGH, SHIN, sub(out.knee[i], out.hip[i]));
        (out.elbow[i], out.hand[i]) = reach(out.shoulder[i], out.hand[i], UPPER_ARM, LOWER_ARM, sub(out.elbow[i], out.shoulder[i]));
        out.foot[i].at = out.ankle[i];
    }
    out
}

/// The joints for what someone does. The world is asked where the dead lie.
pub fn bones(f: &Figure, world: &World) -> Bones {
    let Some((age, way)) = f.fallen else { return upright(f) };
    let floor = |p: V3| {
        let from = [p[0], p[1], f.at[2] + 26.0];
        world.ray(from, [0.0, 0.0, -1.0], 70.0).map_or(f.at[2], |s| from[2] - s.distance)
    };
    // Fall where there is room to lie.
    let room = |way: f32| {
        let d = ahead(way);
        [14.0, 32.0].iter().fold(0.0f32, |far, &high| {
            let from = add(f.at, [0.0, 0.0, high]);
            let clear = |d: V3, most: f32| world.ray(from, d, most).map_or(most, |s| s.distance);
            far.max((38.0 - clear(d, 38.0)).max(0.0) + (34.0 - clear(scale(d, -1.0), 34.0)).max(0.0))
        })
    };
    let way = [0.0, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0, 130.0, -130.0, 180.0]
        .map(|turn| way + turn)
        .into_iter()
        .enumerate()
        .min_by(|a, b| (room(a.1) + a.0 as f32).total_cmp(&(room(b.1) + b.0 as f32)))
        .map_or(way, |b| b.1);
    let down = lying(f, way, &floor);
    if age > 1.2 {
        return down;
    }
    // First the knees give, then the body goes over and settles.
    let give = soft(age / 0.32);
    let mut standing = f.clone();
    standing.crouch = f.crouch.max(0.7 * give);
    standing.hurt = f.hurt.max(1.0 - age * 2.0);
    standing.pitch = mix(f.pitch, 25.0, give);
    let over = ((age - 0.08) / 0.62).clamp(0.0, 1.0);
    let over = over * over * (2.2 - 1.2 * over);
    let settle = if age > 0.70 { 1.4 * (-(age - 0.70) * 9.0).exp() * ((age - 0.70) * 22.0).sin() } else { 0.0 };
    let mut out = blend(&upright(&standing), &down, over.min(1.0));
    out.chest.at[2] += settle.max(0.0);
    out.head.at[2] += 1.5 * settle.max(0.0);
    out
}

/// Draws a body, its gear and its weapon around its joints.
pub fn build(mesh: &mut Mesh, f: &Figure, b: &Bones, owner: u32) {
    use Paint::*;
    let ct = f.side == Side::Ct;

    // Legs: trousers, knee pads, boots.
    for i in 0..2 {
        let first = mesh.triangles.len();
        let side = b.hips.right;
        mesh.limb(
            Trousers,
            [b.hip[i], b.knee[i], b.ankle[i]],
            side,
            0.62,
            &[(-0.08, 4.6), (0.12, 5.2), (0.45, 4.7), (0.8, 3.9), (1.0, 3.7), (1.2, 3.75), (1.5, 3.7), (1.75, 3.2), (1.88, 2.9)],
        );
        let shin = unit(sub(b.ankle[i], b.knee[i]));
        let thigh = unit(sub(b.knee[i], b.hip[i]));
        let front = sub(scale(thigh, 1.0), scale(shin, 1.0));
        let front = if length(front) > 0.15 { front } else { b.foot[i].front };
        let pad = Frame::new(add(b.knee[i], scale(unit(front), 2.1)), scale(add(shin, thigh), -1.0), front);
        mesh.ball(if ct { Band } else { Pouch }, &pad, 0.85, [3.0, 2.0, 3.6]);
        mesh.piece(first, owner);

        let first = mesh.triangles.len();
        let foot = &b.foot[i];
        // The shaft, then the shoe, heel to toe.
        let up = Frame::new(b.ankle[i], sub(b.knee[i], b.ankle[i]), foot.front);
        mesh.stack(Cut::Round, Boot, &up, 0.55, &[(-2.4, 2.6, 2.9), (0.0, 2.9, 3.2), (3.4, 3.2, 3.4), (4.6, 3.3, 3.5), (4.9, 2.9, 3.0)]);
        let shoe = foot.moved(0.0, 0.0, -2.1).along();
        mesh.stack(
            Cut::Soft,
            Boot,
            &shoe,
            0.5,
            &[(-3.9, 1.6, 1.3), (-3.5, 2.4, 2.0), (-1.0, 2.6, 2.3), (2.5, 2.75, 2.1), (5.5, 2.8, 1.8), (7.8, 2.3, 1.45), (8.8, 1.2, 0.8)],
        );
        mesh.piece(first, owner);
    }

    // The body: hips, belly, chest, all bending from the hips to the shoulders.
    let first = mesh.triangles.len();
    let spine = |t: f32, wide: f32, deep: f32, open: f32| {
        let straight = mix3(b.hips.at, b.chest.at, t);
        // The belly stays over the hips a little before it bends.
        let bend = scale(sub(add(b.hips.at, scale(b.hips.up, 9.0)), mix3(b.hips.at, b.chest.at, 0.45)), (1.0 - (2.0 * t - 1.0).abs()).max(0.0) * 0.5);
        let k = t.clamp(0.0, 1.0);
        let front = add(mix3(b.hips.front, b.chest.front, k), scale(b.hips.front, 0.05));
        Ring { frame: Frame::new(add(straight, bend), mix3(b.hips.up, b.chest.up, k), front), wide, deep, open }
    };
    mesh.loft(Cut::Round, Trousers, &[spine(-0.24, 4.4, 3.6, 0.4), spine(-0.12, 7.0, 5.2, 0.5), spine(0.05, 7.6, 5.4, 0.6), spine(0.22, 7.2, 5.0, 0.6), spine(0.26, 6.0, 4.0, 0.6)]);
    mesh.loft(Cut::Soft, Pouch, &[spine(0.12, 7.2, 5.2, 0.7), spine(0.13, 7.9, 5.8, 0.7), spine(0.25, 7.8, 5.7, 0.7), spine(0.26, 7.0, 5.0, 0.7)]);
    mesh.loft(
        Cut::Round,
        Shirt,
        &[spine(0.2, 6.8, 4.7, 0.6), spine(0.5, 7.4, 5.0, 0.7), spine(0.8, 8.4, 5.2, 0.8), spine(0.97, 8.6, 4.8, 0.95), spine(1.08, 6.6, 4.0, 1.0), spine(1.14, 3.6, 3.3, 0.8)],
    );
    // The vest over it, open at the sides for the arms.
    mesh.loft(
        Cut::Soft,
        Vest,
        &[
            spine(0.27, 6.9, 5.0, 0.7),
            spine(0.30, 7.9, 6.2, 0.75),
            spine(0.55, 8.1, 6.6, 0.85),
            spine(0.80, 7.7, 6.8, 0.95),
            spine(0.98, 6.2, 6.0, 1.0),
            spine(1.05, 5.6, 5.0, 1.0),
        ],
    );
    let middle = spine(0.5, 1.0, 1.0, 1.0).frame;
    for x in [-4.6, 0.0, 4.6] {
        mesh.block(Pouch, &middle.moved(x, 7.0, -2.6), 0.8, [2.0, 1.5, 3.0]);
    }
    if ct {
        mesh.block(Pouch, &b.chest.moved(-3.6, 6.8, -5.0), 0.9, [2.3, 1.0, 2.0]);
        mesh.block(Vest, &b.chest.moved(0.0, -6.9, -8.0), 0.9, [5.6, 1.6, 7.2]);
        mesh.bar(Gun, b.chest.to(5.2, -7.2, -4.0), b.chest.to(5.4, -7.4, 6.5), 0.45, 1.0);
    } else {
        // A small pack with a roll on it.
        mesh.block(Pouch, &b.chest.moved(0.0, -7.6, -8.4), 0.9, [5.0, 2.6, 6.2]);
        mesh.bar(Band, b.chest.to(-5.6, -8.0, -0.6), b.chest.to(5.6, -8.0, -0.6), 2.0, 0.95);
    }
    // The side's bright mark, on the back.
    let back = if ct { 8.55 } else { 10.3 };
    mesh.block(Mark, &b.chest.moved(0.0, -back, -7.0), 1.0, [3.4, 0.35, 1.1]);
    if f.hero {
        mesh.block(Mark, &b.chest.moved(0.0, -back, -10.4), 1.0, [3.4, 0.35, 1.1]);
        mesh.block(Mark, &b.chest.moved(3.7, 6.4, -4.6), 1.0, [1.7, 0.6, 1.0]);
    }
    if f.carries_bomb && f.hold != Hold::Bomb {
        let pack = Frame::new(b.chest.to(0.0, -back - 2.2, -11.5), b.chest.up, b.chest.front);
        mesh.block(Gun, &pack, 1.0, [4.2, 1.8, 3.0]);
        mesh.block(BombLight, &pack.moved(2.4, -1.9, 1.4), 1.0, [0.6, 0.4, 0.6]);
    }
    mesh.piece(first, owner);

    // Arms.
    for i in 0..2 {
        let first = mesh.triangles.len();
        let side = b.chest.right;
        let sign = if i == 0 { -1.0 } else { 1.0 };
        let arm = [b.shoulder[i], b.elbow[i], b.hand[i]];
        if ct {
            mesh.limb(Shirt, arm, side, 0.85, &[(-0.12, 3.0), (0.05, 3.9), (0.4, 3.5), (0.8, 2.9), (1.0, 2.8), (1.3, 2.8), (1.6, 2.4), (1.84, 2.1)]);
            let pad = Frame::new(b.elbow[i], sub(b.shoulder[i], b.hand[i]), sub(b.elbow[i], mix3(b.shoulder[i], b.hand[i], 0.5)));
            mesh.ball(Band, &pad.moved(0.0, 0.8, 0.0), 0.9, [2.6, 2.4, 3.0]);
        } else {
            // Sleeves rolled up over bare arms.
            mesh.limb(Skin, arm, side, 0.85, &[(0.7, 2.2), (1.0, 2.35), (1.3, 2.45), (1.6, 2.0), (1.86, 1.75)]);
            mesh.limb(Shirt, arm, side, 0.85, &[(-0.12, 3.0), (0.05, 4.0), (0.4, 3.7), (0.8, 3.2), (0.98, 3.2), (1.12, 3.3), (1.2, 3.2), (1.21, 2.4)]);
        }
        let cap = Frame::new(add(b.shoulder[i], scale(unit(sub(b.elbow[i], b.shoulder[i])), 1.6)), sub(b.shoulder[i], b.elbow[i]), b.chest.front);
        if ct {
            mesh.ball(Vest, &cap.moved(sign * 0.5, 0.0, 0.3), 1.0, [4.1, 4.3, 4.4]);
        }
        if f.hero {
            // A bright band around the arm.
            mesh.stack(Cut::Round, Mark, &cap.moved(0.0, 0.0, -5.0), 1.0, &[(-1.3, 3.3, 3.3), (-1.2, 3.95, 3.95), (1.2, 4.1, 4.1), (1.3, 3.4, 3.4)]);
        }
        let wrist = unit(sub(b.hand[i], b.elbow[i]));
        let palm = Frame::new(add(b.hand[i], scale(wrist, 0.6)), scale(wrist, -1.0), b.gun.front);
        mesh.stack(Cut::Soft, Glove, &palm, 0.8, &[(-2.6, 1.2, 1.4), (-2.2, 1.9, 2.1), (0.0, 2.1, 2.4), (1.6, 1.9, 2.0), (3.2, 2.2, 2.2), (3.4, 1.7, 1.7)]);
        mesh.piece(first, owner);
    }

    // Head and neck.
    let first = mesh.triangles.len();
    let neck = add(b.chest.at, scale(b.chest.up, 1.0));
    let neck = Frame::new(neck, sub(b.head.at, neck), b.head.front);
    mesh.stack(Cut::Round, if ct { Skin } else { Band }, &neck, 0.55, &[(-1.0, 3.0, 3.1), (1.0, 2.8, 2.9), (5.0, 2.7, 2.9)]);
    let head = &b.head;
    mesh.stack(
        Cut::Round,
        Skin,
        head,
        0.85,
        &[(-5.6, 1.4, 2.0), (-5.2, 2.4, 3.2), (-3.4, 3.4, 4.3), (-1.0, 3.95, 4.7), (1.5, 4.2, 4.9), (3.5, 3.9, 4.6), (5.2, 2.2, 2.6)],
    );
    // Nose, so that one sees where they look.
    mesh.ball(Skin, &head.moved(0.0, 4.7, -1.0), 0.95, [0.75, 1.0, 1.3]);
    for s in [-1.0, 1.0] {
        mesh.ball(Gun, &head.moved(s * 1.55, 4.45, 0.35), 1.0, [0.62, 0.4, 0.75]);
    }
    if ct {
        if f.helmet {
            mesh.stack(
                Cut::Round,
                Helmet,
                &head.moved(0.0, -0.3, 0.0),
                1.0,
                &[(0.4, 4.4, 5.0), (0.3, 5.3, 6.1), (2.2, 5.35, 6.1), (4.2, 4.85, 5.5), (5.9, 3.7, 4.2), (7.0, 2.1, 2.4), (7.35, 0.7, 0.8)],
            );
            for s in [-1.0, 1.0] {
                mesh.block(Helmet, &head.moved(s * 4.7, -0.8, -0.9), 0.95, [0.8, 2.4, 2.2]);
            }
            mesh.stack(Cut::Round, if f.hero { Mark } else { Band }, &head.moved(0.0, -0.3, 0.0), 1.0, &[(3.0, 5.0, 5.7), (3.05, 5.4, 6.15), (4.1, 5.05, 5.8), (4.15, 4.6, 5.2)]);
        } else {
            // A cap.
            mesh.stack(Cut::Round, Helmet, head, 1.0, &[(1.6, 4.0, 4.7), (1.7, 4.45, 5.2), (3.8, 4.4, 5.1), (5.3, 3.4, 3.9), (6.0, 1.2, 1.4)]);
            mesh.block(if f.hero { Mark } else { Helmet }, &head.moved(0.0, 6.0, 2.0), 1.0, [3.2, 2.6, 0.35]);
        }
        // Goggles.
        mesh.stack(Cut::Soft, Lens, &head.moved(0.0, 0.35, 0.0), 0.95, &[(-1.4, 3.8, 4.4), (-1.2, 4.2, 5.05), (0.9, 4.3, 5.1), (1.0, 3.9, 4.6)]);
    } else {
        // A wound cloth, knotted at the back, and a scarf.
        mesh.stack(
            Cut::Round,
            Helmet,
            &head.moved(0.0, -0.2, 0.0),
            1.0,
            &[(1.0, 4.1, 4.9), (1.1, 4.75, 5.6), (2.4, 4.95, 5.75), (3.4, 4.6, 5.4), (4.6, 4.5, 5.2), (5.8, 3.4, 4.0), (6.4, 1.6, 1.9), (6.5, 0.5, 0.6)],
        );
        mesh.stack(Cut::Round, if f.hero { Mark } else { Band }, &head.moved(0.0, -0.2, 0.0), 1.0, &[(1.4, 4.6, 5.4), (1.5, 5.05, 5.9), (2.9, 5.1, 5.95), (3.0, 4.6, 5.4)]);
        mesh.ball(Helmet, &head.moved(0.0, -6.2, 1.6), 0.95, [1.4, 1.2, 1.5]);
        let tail = Frame::new(head.to(0.8, -6.6, 0.8), add(scale(head.up, 1.0), scale(head.front, 0.45)), head.front);
        mesh.stack(Cut::Soft, Helmet, &tail, 0.9, &[(-6.8, 1.3, 0.3), (-6.6, 1.5, 0.45), (-2.0, 1.0, 0.5), (0.0, 0.7, 0.6)]);
        mesh.stack(Cut::Round, Band, &head.moved(0.0, -0.4, -7.0), 0.8, &[(-1.8, 4.2, 4.4), (-1.6, 5.2, 5.4), (0.4, 5.0, 5.5), (1.9, 4.2, 5.0), (2.0, 3.6, 4.2)]);
        // Cloth over nose and mouth.
        mesh.stack(Cut::Round, Band, head, 0.85, &[(-5.7, 1.6, 2.2), (-5.3, 2.7, 3.5), (-3.4, 3.7, 4.65), (-1.6, 4.1, 5.0), (-1.5, 3.8, 4.6)]);
    }
    mesh.piece(first, owner);

    let first = mesh.triangles.len();
    weapon(mesh, f.hold, &b.gun);
    mesh.piece(first, owner);
}

/// The end of the barrel.
pub fn muzzle(hold: Hold, gun: &Frame) -> V3 {
    gun.to(0.0, grip(hold).2, 1.6)
}

fn weapon(mesh: &mut Mesh, hold: Hold, gun: &Frame) {
    use Paint::*;
    // A box by its middle and half sizes: right, along the barrel, up.
    fn part(mesh: &mut Mesh, paint: Paint, gun: &Frame, at: V3, size: V3) {
        mesh.block(paint, &gun.moved(at[0], at[1], at[2]), 0.95, size);
    }
    fn barrel(mesh: &mut Mesh, paint: Paint, gun: &Frame, from: f32, to: f32, up: f32, size: f32) {
        mesh.bar(paint, gun.to(0.0, from, up), gun.to(0.0, to, up), size, 0.95);
    }
    // A box that leans: a magazine or a grip.
    fn leaning(mesh: &mut Mesh, paint: Paint, gun: &Frame, at: V3, lean: f32, size: V3) {
        let up = unit(add(gun.up, scale(gun.front, lean)));
        mesh.block(paint, &Frame::new(gun.to(at[0], at[1], at[2]), up, gun.front), 0.95, size);
    }
    match hold {
        Hold::Rifle | Hold::Wooden => {
            let wood = if hold == Hold::Wooden { Wood } else { Gun };
            part(mesh, Gun, gun, [0.0, 2.5, 1.4], [1.0, 6.2, 1.7]);
            part(mesh, wood, gun, [0.0, 13.0, 1.4], [1.15, 5.0, 1.45]);
            barrel(mesh, GunLight, gun, 17.0, 27.0, 1.7, 0.55);
            barrel(mesh, Gun, gun, 24.5, 27.3, 1.7, 0.85);
            part(mesh, Gun, gun, [0.0, 21.5, 3.0], [0.35, 0.5, 1.3]);
            part(mesh, wood, gun, [0.0, -9.0, 0.5], [0.85, 4.2, 1.5]);
            part(mesh, wood, gun, [0.0, -12.6, -0.3], [0.95, 0.8, 2.4]);
            leaning(mesh, Gun, gun, [0.0, 0.0, -1.7], 0.35, [0.8, 1.0, 2.3]);
            leaning(mesh, GunLight, gun, [0.0, 6.2, -2.8], if hold == Hold::Wooden { -0.45 } else { -0.18 }, [0.75, 1.35, 3.6]);
            part(mesh, Gun, gun, [0.0, 2.5, 3.8], [0.7, 3.0, 0.8]);
        }
        Hold::Sniper => {
            part(mesh, Trousers, gun, [0.0, 4.0, 0.6], [1.2, 9.0, 1.7]);
            part(mesh, Trousers, gun, [0.0, -9.5, 0.0], [1.1, 5.0, 2.2]);
            part(mesh, Gun, gun, [0.0, -14.2, -0.3], [1.15, 0.7, 2.6]);
            barrel(mesh, GunLight, gun, 12.0, 38.0, 1.7, 0.7);
            barrel(mesh, Gun, gun, 36.0, 40.0, 1.7, 1.15);
            barrel(mesh, Gun, gun, -2.0, 9.5, 4.9, 1.15);
            barrel(mesh, Gun, gun, 8.0, 11.5, 4.9, 1.6);
            barrel(mesh, Lens, gun, 11.45, 11.7, 4.9, 1.3);
            barrel(mesh, Gun, gun, -3.8, -1.0, 4.9, 1.4);
            part(mesh, Gun, gun, [0.0, 4.0, 3.3], [0.5, 2.6, 0.8]);
            leaning(mesh, Gun, gun, [0.0, 5.0, -2.0], 0.0, [0.8, 1.8, 1.8]);
            leaning(mesh, Trousers, gun, [0.0, -0.8, -1.8], 0.4, [0.85, 1.0, 2.2]);
        }
        Hold::Smg => {
            part(mesh, Gun, gun, [0.0, 3.5, 1.3], [1.1, 7.0, 1.8]);
            barrel(mesh, GunLight, gun, 10.0, 17.0, 1.6, 0.7);
            leaning(mesh, GunLight, gun, [0.0, 6.0, -3.0], 0.0, [0.65, 1.0, 3.8]);
            leaning(mesh, Gun, gun, [0.0, 0.0, -1.7], 0.3, [0.8, 1.0, 2.2]);
            part(mesh, Gun, gun, [0.0, -7.0, 1.0], [0.4, 3.8, 0.6]);
            part(mesh, Gun, gun, [0.0, -10.6, 0.2], [0.8, 0.5, 1.9]);
            part(mesh, Gun, gun, [0.0, 3.0, 3.6], [0.6, 1.8, 0.7]);
        }
        Hold::Shotgun => {
            part(mesh, Gun, gun, [0.0, 3.0, 1.2], [1.05, 5.5, 1.6]);
            barrel(mesh, GunLight, gun, 8.0, 28.0, 2.0, 0.75);
            barrel(mesh, Gun, gun, 8.0, 25.0, 0.5, 0.7);
            part(mesh, Wood, gun, [0.0, 14.5, 0.5], [1.2, 3.4, 1.2]);
            part(mesh, Wood, gun, [0.0, -8.5, 0.0], [0.9, 5.2, 1.7]);
        }
        Hold::Heavy => {
            part(mesh, Gun, gun, [0.0, 4.0, 1.2], [1.6, 9.0, 2.2]);
            barrel(mesh, GunLight, gun, 12.0, 34.0, 1.7, 0.9);
            part(mesh, Pouch, gun, [-0.6, 5.0, -4.2], [2.4, 3.0, 3.2]);
            part(mesh, Gun, gun, [0.0, -10.0, 0.4], [1.0, 4.5, 2.0]);
            leaning(mesh, Gun, gun, [0.0, -1.0, -2.2], 0.3, [0.85, 1.0, 2.2]);
        }
        Hold::Pistol => {
            part(mesh, GunLight, gun, [0.0, 3.8, 1.7], [0.75, 4.4, 1.05]);
            part(mesh, Gun, gun, [0.0, 2.8, 0.5], [0.65, 3.2, 0.7]);
            leaning(mesh, Gun, gun, [0.0, 0.0, -1.2], 0.25, [0.7, 1.1, 2.3]);
        }
        Hold::Knife => {
            part(mesh, Gun, gun, [0.0, 0.0, 0.0], [0.6, 2.2, 0.8]);
            part(mesh, GunLight, gun, [0.0, 5.6, 0.2], [0.18, 3.8, 0.95]);
        }
        Hold::Grenade => {
            mesh.ball(GunLight, &gun.moved(0.0, 0.0, 1.6), 1.0, [1.7, 1.7, 2.6]);
            part(mesh, Gun, gun, [0.0, 0.0, 4.4], [0.7, 0.7, 0.6]);
        }
        Hold::Bomb => bomb(mesh, &gun.moved(-3.0, 1.0, 0.0)),
    }
}

/// The bomb: a flat case with a keypad and a light.
fn bomb(mesh: &mut Mesh, at: &Frame) {
    use Paint::*;
    mesh.block(Wood, &at.moved(0.0, 0.0, 1.7), 1.0, [5.8, 3.7, 1.7]);
    mesh.block(Gun, &at.moved(-1.2, 0.0, 3.6), 1.0, [2.9, 2.5, 0.5]);
    mesh.block(GunLight, &at.moved(-1.2, 0.6, 4.2), 1.0, [2.0, 1.2, 0.2]);
    mesh.ball(BombLight, &at.moved(3.6, 0.0, 3.8), 1.0, [0.9, 0.9, 0.8]);
    for x in [-4.6, 4.6] {
        mesh.bar(Gun, at.to(x, -3.2, 3.2), at.to(x, 3.2, 3.2), 0.5, 1.0);
    }
}

/// The bomb where it was planted.
pub fn planted(mesh: &mut Mesh, at: V3) {
    let first = mesh.triangles.len();
    bomb(mesh, &Frame { at, right: [0.8, 0.6, 0.0], front: [-0.6, 0.8, 0.0], up: UP });
    mesh.piece(first, u32::MAX);
}

/// A grenade in the air, tumbling.
pub fn grenade(mesh: &mut Mesh, at: V3, turned: f32) {
    let first = mesh.triangles.len();
    let up = [turned.sin(), 0.3, turned.cos()];
    let frame = Frame::new(at, up, [0.0, 1.0, 0.1]);
    mesh.ball(Paint::GunLight, &frame, 1.0, [1.9, 1.9, 2.9]);
    mesh.block(Paint::Gun, &frame.moved(0.0, 0.0, 3.2), 1.0, [0.8, 0.8, 0.7]);
    mesh.piece(first, u32::MAX);
}
