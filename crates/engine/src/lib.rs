//! The win-chance engine: how likely the T side is to win the round from
//! one moment of it, judged on what the game's state shows then.
//!
//! ```
//! use cs2_engine::{Bomb, Engine, Snapshot};
//!
//! let engine = Engine::load();
//! let now = Snapshot { map: "de_mirage".into(), seconds: 0.0, bomb: Bomb::Carried, smokes: vec![], fires: vec![], players: vec![] };
//! let chance = engine.t_chance(&now);
//! assert!((0.0..=1.0).contains(&chance));
//! ```

mod snapshot;

pub use snapshot::{Bomb, Player, Point, Primary, Side, Snapshot};

/// Which engine this is; it changes with every model.
pub const VERSION: &str = "0-formula";

pub struct Engine {}

impl Engine {
    /// Loads the engine built into the program. Do it once and keep it.
    #[allow(clippy::new_without_default)]
    pub fn load() -> Engine {
        Engine {}
    }

    /// The T side's chance to win the round, from 0 to 1.
    pub fn t_chance(&self, now: &Snapshot) -> f32 {
        decided(now).unwrap_or_else(|| formula(now))
    }

    /// The same from an engine that never sees where anyone is or looks.
    pub fn t_chance_without_positions(&self, now: &Snapshot) -> f32 {
        decided(now).unwrap_or_else(|| formula(now))
    }
}

/// The chance when a side is dead: only a planted bomb keeps such a round open.
fn decided(now: &Snapshot) -> Option<f32> {
    let planted = matches!(now.bomb, Bomb::Planted { .. });
    match (now.alive(Side::T).count(), now.alive(Side::Ct).count()) {
        (0, 0) => Some(if planted { 1.0 } else { 0.5 }),
        (_, 0) => Some(1.0),
        (0, _) if !planted => Some(0.0),
        _ => None,
    }
}

/// The app's formula in `cs2-analysis`, on players alive and the bomb: a
/// stand-in until the first trained model.
fn formula(now: &Snapshot) -> f32 {
    let (t, ct) = (now.alive(Side::T).count() as f32, now.alive(Side::Ct).count() as f32);
    let planted = f32::from(u8::from(matches!(now.bomb, Bomb::Planted { .. })));
    let lead = t - ct;
    let logit = -0.0517 + 0.4948 * lead + 0.8138 * planted + 0.3014 * planted * lead + 3.6613 * lead / (t + ct);
    1.0 / (1.0 + (-logit).exp())
}
