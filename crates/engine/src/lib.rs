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

mod features;
mod map;
mod rows;
mod snapshot;
mod trees;

use features::Features;
use map::Map;
pub use snapshot::{Bomb, Player, Point, Primary, Side, Snapshot};
use trees::Trees;

/// What the training tools in `examples` share with the engine.
#[doc(hidden)]
pub mod training {
    pub use crate::features::{Features, placed, plain};
    pub use crate::map::Map;
    pub use crate::rows::{ROW, read};
}

/// Which engine this is; it changes with every model.
pub const VERSION: &str = "2-mixed";

pub struct Engine {
    /// The demo is from CS2, not CS:GO.
    cs2: bool,
    maps: Vec<Map>,
    full: Trees,
    no_positions: Trees,
}

impl Engine {
    /// Loads the engine built into the program, for CS2. Do it once and keep it.
    pub fn load() -> Engine {
        Engine {
            cs2: true,
            maps: Map::read(include_bytes!("../model/maps.bin")),
            full: Trees::read(include_bytes!("../model/full.bin")),
            no_positions: Trees::read(include_bytes!("../model/no_positions.bin")),
        }
    }

    /// The same engine for CS:GO demos, which most of its training rounds are from.
    pub fn for_csgo() -> Engine {
        Engine { cs2: false, ..Engine::load() }
    }

    /// The map, if the engine knows it. CS2 rebuilt Train, so CS:GO's is not known.
    fn map(&self, name: &str) -> Option<&Map> {
        self.maps.iter().find(|m| m.name == name && (self.cs2 || name != "de_train"))
    }

    /// The T side's chance to win the round, from 0 to 1. On a map the
    /// engine doesn't know, the same as [`Engine::t_chance_without_positions`].
    pub fn t_chance(&self, now: &Snapshot) -> f32 {
        let Some(map) = self.map(&now.map) else { return self.t_chance_without_positions(now) };
        decided(now).unwrap_or_else(|| {
            let mut features = Features::default();
            features::plain(now, self.cs2, &self.maps, &mut features);
            features::placed(now, map, &mut features);
            chance(self.full.score(&features.values))
        })
    }

    /// The same from an engine that never sees where anyone is or looks.
    pub fn t_chance_without_positions(&self, now: &Snapshot) -> f32 {
        decided(now).unwrap_or_else(|| {
            let mut features = Features::default();
            features::plain(now, self.cs2, &self.maps, &mut features);
            chance(self.no_positions.score(&features.values))
        })
    }
}

/// Log-odds as a chance.
fn chance(odds: f32) -> f32 {
    1.0 / (1.0 + (-odds).exp())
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

#[cfg(test)]
mod tests {
    use super::*;

    fn player(side: Side, at: Point) -> Player {
        Player {
            side,
            health: 100.0,
            armor: 100.0,
            helmet: true,
            kit: false,
            equipment: 4700.0,
            primary: Primary::Rifle,
            smoke: 1,
            flash: 1,
            he: 0,
            fire: 1,
            bomb: false,
            blinded: false,
            scoped: false,
            defusing: false,
            at,
            yaw: 0.0,
            velocity: [0.0, 0.0],
        }
    }

    /// A full buy on Mirage, half a minute in: T in their spawn, CT on the sites.
    fn round() -> Snapshot {
        let t = (0..5).map(|i| player(Side::T, [1200.0, -200.0 - 100.0 * i as f32, -160.0]));
        let ct = [[-460.0, -2038.0, -180.0], [-700.0, -1300.0, -170.0], [-1971.0, 430.0, -160.0], [-1700.0, 500.0, -160.0], [-1100.0, -600.0, -160.0]];
        let mut players: Vec<Player> = t.chain(ct.map(|at| player(Side::Ct, at))).collect();
        players[0].bomb = true;
        Snapshot { map: "de_mirage".into(), seconds: 30.0, bomb: Bomb::Carried, smokes: vec![], fires: vec![], players }
    }

    #[test]
    fn a_dead_side_decides_the_round_unless_the_bomb_is_down() {
        let engine = Engine::load();
        let mut now = round();
        now.players.retain(|p| p.side == Side::Ct);
        assert_eq!(engine.t_chance(&now), 0.0);
        now.bomb = Bomb::Planted { at: [-460.0, -2038.0, -180.0], seconds: 5.0 };
        assert!(engine.t_chance(&now) > 0.0);
        now.players = vec![player(Side::T, [0.0; 3])];
        assert_eq!(engine.t_chance(&now), 1.0);
    }

    #[test]
    fn losing_a_player_costs_chance_and_the_order_of_players_does_not_matter() {
        let engine = Engine::load();
        let mut now = round();
        let before = engine.t_chance(&now);
        now.players.reverse();
        assert!((engine.t_chance(&now) - before).abs() < 1e-4);
        now.players.iter_mut().find(|p| p.side == Side::T && !p.bomb).unwrap().health = 0.0;
        assert!(engine.t_chance(&now) < before - 0.1);
        assert!(engine.t_chance_without_positions(&now) < 0.5);
    }

    #[test]
    fn only_the_full_engine_minds_where_players_are_and_only_on_a_map_it_knows() {
        let engine = Engine::load();
        let (mut here, mut there) = (round(), round());
        there.players[5].at = [1200.0, -900.0, -160.0];
        assert_ne!(engine.t_chance(&here), engine.t_chance(&there));
        assert_eq!(engine.t_chance_without_positions(&here), engine.t_chance_without_positions(&there));
        here.map = "de_elsewhere".into();
        there.map = here.map.clone();
        assert_eq!(engine.t_chance(&here), engine.t_chance(&there));
    }

    #[test]
    fn no_bomb_on_the_map_is_fine() {
        let mut now = round();
        now.players[0].bomb = false;
        assert!((0.0..=1.0).contains(&Engine::load().t_chance(&now)));
    }
}
