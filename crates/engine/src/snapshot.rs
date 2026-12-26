//! What the engine looks at: one moment of a round.

use serde::{Deserialize, Serialize};

/// `[x, y, z]` in game units, as in the demo.
pub type Point = [f32; 3];

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Side {
    T,
    #[serde(rename = "CT")]
    Ct,
}

/// The kind of primary weapon a player carries, held or not.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Primary {
    /// Only a pistol, or nothing.
    #[default]
    None,
    /// An SMG, shotgun or machine gun.
    Close,
    /// An assault rifle, SG 553 and AUG included.
    Rifle,
    /// The SSG 08.
    Scout,
    /// The AWP or an automatic sniper rifle.
    Sniper,
}

impl Primary {
    /// From a weapon's short name, as in the demo (`ak47`, `m4a1_silencer`).
    /// Anything that isn't a primary weapon is `None`.
    pub fn from_name(name: &str) -> Primary {
        match name {
            "ak47" | "m4a1" | "m4a1_silencer" | "galilar" | "famas" | "aug" | "sg556" => Primary::Rifle,
            "ssg08" => Primary::Scout,
            "awp" | "g3sg1" | "scar20" => Primary::Sniper,
            "mac10" | "mp9" | "mp7" | "mp5sd" | "ump45" | "p90" | "bizon" | "nova" | "xm1014" | "sawedoff" | "mag7" | "m249" | "negev" => {
                Primary::Close
            }
            _ => Primary::None,
        }
    }
}

/// One player. A dead one can be left out or have `health` 0.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Player {
    pub side: Side,
    pub health: f32,
    pub armor: f32,
    pub helmet: bool,
    /// Has a defuse kit.
    pub kit: bool,
    /// What the player's equipment cost, in dollars.
    pub equipment: f32,
    pub primary: Primary,
    /// Grenades carried. `fire` is a molotov or an incendiary.
    pub smoke: u8,
    pub flash: u8,
    pub he: u8,
    pub fire: u8,
    /// Carries the bomb.
    pub bomb: bool,
    pub blinded: bool,
    pub scoped: bool,
    /// Is defusing the bomb right now.
    pub defusing: bool,
    pub at: Point,
    /// Where the player looks: degrees, counter-clockwise from +x.
    pub yaw: f32,
    /// Units per second along x and y.
    pub velocity: [f32; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Bomb {
    /// On the player with `bomb` set.
    Carried,
    Dropped { at: Point },
    /// `seconds` since it was planted.
    Planted { at: Point, seconds: f32 },
}

/// One moment of a round, from the round going live until it is decided.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    /// The map's name in the demo, such as `de_mirage`.
    pub map: String,
    /// Seconds since freeze time ended.
    pub seconds: f32,
    pub bomb: Bomb,
    /// Smoke clouds up now: where each one sits.
    pub smokes: Vec<Point>,
    /// Fires burning now: where each one started.
    pub fires: Vec<Point>,
    pub players: Vec<Player>,
}

impl Snapshot {
    pub fn alive(&self, side: Side) -> impl Iterator<Item = &Player> {
        self.players.iter().filter(move |p| p.side == side && p.health > 0.0)
    }
}
