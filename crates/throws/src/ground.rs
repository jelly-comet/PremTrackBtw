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
use crate::world::{Part, Shapes, there};
use crate::{Vec3, sub};

/// Doors may be open, and windows broken.
fn shuts(p: &Part) -> bool {
    p.breaks || p.class == "prop_door_rotating"
}

pub struct Ground {
    shapes: Shapes,
    /// Without doors, windows and other things that break.
    flight: Tree,
    /// Only those.
    shut: Tree,
    smoke: Tree,
}

impl Ground {
    /// The map as it is in the game's `csgo` folder. Takes from half a second
    /// to a few.
    pub fn load(csgo: &Path, map: &str) -> Result<Self> {
        let shapes = Shapes::load(csgo, map)?;
        let (flight, smoke) = std::thread::scope(|scope| {
            let flight = scope.spawn(|| shapes.tree(flight::HALF, |p| there(p) && !shuts(p) && flight::stops(p)));
            let smoke = shapes.tree(smoke::HALF, |p| there(p) && !shuts(p) && smoke::stops(p));
            (flight.join(), smoke)
        });
        let flight = flight.map_err(|_| anyhow::anyhow!("making {map} ready crashed"))?;
        let shut = shapes.tree(flight::HALF, |p| there(p) && shuts(p) && flight::stops(p));
        Ok(Self { flight, shut, smoke, shapes })
    }

    /// The map's own name for a place, or for the one next to it: `TopofMid`.
    pub fn callout(&self, at: Vec3) -> Option<&str> {
        self.shapes.callout(at, 200.0).filter(|name| !name.is_empty())
    }

    /// Where a grenade goes, unless a wall is in the way of the hand.
    pub fn throw(&self, thrower: &Thrower, strength: f64, kind: Kind) -> Option<Landing> {
        thrower.has_room(strength, &self.flight).then(|| search::fly(&self.flight, kind, thrower.release(strength))).filter(|l| l.settled)
    }

    /// Whether a closed door, a window or anything else that isn't always there
    /// could be in the way of a throw.
    pub fn may_be_shut(&self, thrower: &Thrower, strength: f64, kind: Kind) -> bool {
        let mut last = thrower.release(strength);
        let mut met = false;
        if !self.shut.is_empty() {
            flight::fly(&self.flight, kind, last, |_| true, |_, s| {
                met |= self.shut.sweep(last.at, sub(s.at, last.at), |_| true).is_some();
                last = *s;
            });
        }
        met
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

#[cfg(test)]
impl Ground {
    /// A made-up map.
    pub(crate) fn of(flight: Tree, shut: Tree, smoke: Tree) -> Self {
        Self { flight, shut, smoke, shapes: Shapes::default() }
    }
}
