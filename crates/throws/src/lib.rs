//! Where a thrown grenade goes: the game's own collision shapes, the flight
//! through them, and the search for throws.
//!
//! The shapes are read from the player's own copy of CS2 and never stored or
//! passed on. Every number of the flight was measured in demos: see
//! `research/grenades/PHYSICS.md`.

pub mod advice;
pub mod flight;
pub mod ground;
pub mod kv3;
pub mod release;
pub mod replay;
pub mod search;
pub mod smoke;
pub mod solid;
pub mod spots;
pub mod vpk;
pub mod world;

pub type Vec3 = [f64; 3];

pub(crate) fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

pub(crate) fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn length(a: Vec3) -> f64 {
    dot(a, a).sqrt()
}

pub(crate) fn unit(a: Vec3) -> Option<Vec3> {
    let l = length(a);
    (l > 1e-9).then(|| a.map(|x| x / l))
}
