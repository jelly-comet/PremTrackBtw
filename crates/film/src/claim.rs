//! What a sentence says about the match, in a form a program can check.
//!
//! Everything needed to check a claim against the demo, with any parser:
//! - Players are Steam IDs. Ticks are demo ticks. Rounds count from 1, a
//!   knife round left out; a round goes live when its freeze time ends.
//! - A state "at a tick" is the last one recorded at or before it. Who is
//!   alive "just before" an event at tick t is the state at t - 1.
//! - Lengths are in game units; a metre is [`UNITS_PER_METRE`] of them.
//! - A clear line is a ray through the map's collision mesh (awpy's `.mesh`)
//!   from one player's eyes, 64 units above their feet and 18 less when fully
//!   crouched, to the other's eyes or chest (0.7 of that height). A smoke
//!   blocks it like a ball of radius 140 around 60 above where it went off.
//! - On someone's screen is within 53 degrees to the side and 37 up or down.
//! - Sentences round: a win chance to 5 percentage points, metres and seconds
//!   to whole ones, health, damage and counts not at all.

use serde::{Deserialize, Serialize};

pub const UNITS_PER_METRE: f32 = 52.5;

/// One checkable fact.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "says", rename_all = "snake_case")]
pub enum Claim {
    /// The kill as the game's own event has it. `weapon` is its short name.
    Killed { round: i32, tick: i32, killer: u64, victim: u64, weapon: String, headshot: bool },
    /// How many enemies a player killed from tick `from` to `to`, both counted.
    KillsBetween { player: u64, from: i32, to: i32, count: usize },
    /// How many enemies a player killed in the round until it was decided.
    KillsInRound { round: i32, player: u64, count: usize },
    /// The kill at `tick` was the first of the round, on either side.
    FirstKill { round: i32, tick: i32 },
    /// Time between two ticks.
    Seconds { from: i32, to: i32, seconds: f32 },
    /// Living players at a tick: on the player's side, themselves counted, and against them.
    Alive { tick: i32, player: u64, own: usize, enemies: usize },
    /// Where a player is, by the map's own name (`m_szLastPlaceName`, words
    /// split), and what the sentence calls it.
    At { tick: i32, player: u64, place: String, called: String },
    Planted { round: i32, tick: i32, player: u64 },
    Defused { round: i32, tick: i32, player: u64 },
    /// Whether the bomb is planted and live at a tick, and since when.
    BombDown { tick: i32, planted_at: Option<i32> },
    /// Time left at a tick: on the planted bomb, or else on the round clock.
    TimeLeft { tick: i32, on_bomb: bool, seconds: f32 },
    Health { tick: i32, player: u64, health: i32 },
    /// Health taken from `from` to `to`, both counted, never more than was left.
    Damage { by: u64, who: u64, from: i32, to: i32, damage: i32 },
    /// Between two living players' feet, or where they fell.
    Distance { tick: i32, a: u64, b: u64, units: f32 },
    /// The player's nearest living teammate.
    NearestTeammate { tick: i32, player: u64, teammate: u64, units: f32 },
    /// Over the ground, in units per second.
    Speed { tick: i32, player: u64, speed: f32 },
    /// The weapon in hand, by its short name.
    Holding { tick: i32, player: u64, weapon: String },
    /// The player carries the bomb, in hand or not.
    HasBomb { tick: i32, player: u64 },
    /// Grenades carried. `fire` is a molotov or an incendiary.
    Grenades { tick: i32, player: u64, flashes: u8, smokes: u8, hes: u8, fires: u8 },
    /// The player fired their first shot since `since` at `tick`.
    FirstShot { tick: i32, since: i32, player: u64, weapon: String },
    /// Blinded by a flash at `from` for `seconds`, and still so at `tick`.
    Blind { tick: i32, from: i32, player: u64, by: Option<u64>, seconds: f32 },
    /// From `tick` on the player has a clear line to the enemy, by the map's
    /// walls and the smokes, after at least a second without one. `stepped_out`:
    /// the player moved across the enemy's view, and faster so than the enemy.
    LineOpened { tick: i32, player: u64, enemy: u64, stepped_out: bool },
    /// The living enemies with a clear line to the player at a tick, and the
    /// player on their screen.
    SeenBy { tick: i32, player: u64, enemies: Vec<u64> },
    /// Angle between the player's view and the enemy's head.
    CrosshairOff { tick: i32, player: u64, enemy: u64, degrees: f32 },
    /// No teammate killed `killer` within `seconds` after the death at `tick`.
    NotTraded { tick: i32, victim: u64, killer: u64, seconds: f32 },
    /// Who won the round, and whether that is the player's side.
    RoundWon { round: i32, winner: String, player: u64, won: bool },
    /// Rounds won before this one by the player's team and by the other.
    Score { round: i32, player: u64, own: usize, other: usize },
    /// How likely the player's side is to win the round, from 0 to 1, by the
    /// app's own win-chance engine (cs2-engine), and 0 or 1 once it is decided.
    WinChance { round: i32, tick: i32, player: u64, chance: f64 },
}
