//! A map made ready to try throws on it: what stops a grenade and what holds
//! smoke back. It is made from the player's
//! own copy of the game each time and only ever kept in memory.

use std::path::Path;

use anyhow::Result;

use crate::flight::{self, Kind, Landing};
use crate::release::Thrower;
use crate::search;
use crate::smoke::{self, Cloud, Filler};
use crate::solid::Tree;
use crate::world::{Part, Shapes};
use crate::Vec3;

/// What of a map's things is there when a round starts. Doors and glass are
/// left out: whether they are open or broken isn't known.
fn there(p: &Part) -> bool {
    match p.class.as_str() {
        "" => true,
        "func_brush" => p.solid != Some(1) && (p.solid == Some(2) || !p.starts_off),
        "prop_dynamic" | "prop_dynamic_override" => p.solid != Some(0) && !p.starts_off,
        "prop_physics" | "prop_physics_multiplayer" => true,
        _ => false,
    }
}

pub struct Ground {
    shapes: Shapes,
    flight: Tree,
    smoke: Tree,
}

impl Ground {
    /// The map as it is in the game's `csgo` folder. Takes from half a second
    /// to a few.
    pub fn load(csgo: &Path, map: &str) -> Result<Self> {
        let shapes = Shapes::load(csgo, map)?;
        let (flight, smoke) = std::thread::scope(|scope| {
            let flight = scope.spawn(|| shapes.tree(flight::HALF, |p| there(p) && flight::stops(p)));
            let smoke = shapes.tree(smoke::HALF, |p| there(p) && smoke::stops(p));
            (flight.join(), smoke)
        });
        let flight = flight.map_err(|_| anyhow::anyhow!("making {map} ready crashed"))?;
        Ok(Self { flight, smoke, shapes })
    }

    /// The map's own name for a place, or for the one next to it: `TopofMid`.
    pub fn callout(&self, at: Vec3) -> Option<&str> {
        self.shapes.callout(at, 200.0).filter(|name| !name.is_empty())
    }

    /// Where a grenade goes, unless a wall is in the way of the hand.
    pub fn throw(&self, thrower: &Thrower, strength: f64, kind: Kind) -> Option<Landing> {
        thrower.has_room(strength, &self.flight).then(|| search::fly(&self.flight, kind, thrower.release(strength))).filter(|l| l.settled)
    }

    /// The smoke of a grenade that rests at `at`.
    pub fn fill(&self, filler: &mut Filler, at: Vec3) -> Cloud {
        filler.fill(at, |middle| smoke::solid(&self.smoke, middle))
    }

    /// How far below a player's feet the ground is, for [`crate::release::eye`].
    pub fn dip(&self, feet: Vec3) -> f64 {
        let from = [feet[0], feet[1], feet[2] + 4.0];
        self.flight.sweep(from, [0.0, 0.0, -40.0], |_| true).map_or(36.0, |hit| 40.0 * hit.at + flight::HALF[2] - 4.0)
    }
}
impl Ground { pub fn sizes(&self) -> (usize, usize) { (self.flight.len(), self.smoke.len()) } }
