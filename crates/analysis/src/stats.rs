//! Match statistics per player, copied from awpy's `PlayerStats` into a type
//! we own, so stored reports can be read back.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PlayerStats {
    pub rounds_played: i32,
    pub kills: i32,
    pub deaths: i32,
    pub assists: i32,
    pub flash_assists: i32,
    pub headshot_kills: i32,
    /// Headshot kills as a percentage of kills.
    pub headshot_pct: f32,
    pub opening_kills: i32,
    pub opening_deaths: i32,
    pub traded_deaths: i32,
    pub multikill_2k: i32,
    pub multikill_3k: i32,
    pub multikill_4k: i32,
    pub multikill_5k: i32,
    /// Kill / Assist / Survived / Traded percentage (0–100).
    pub kast: f32,
    /// Average damage per round.
    pub adr: f32,
    pub clutches_played: i32,
    pub clutches_won: i32,
    pub clutch_1v1: i32,
    pub clutch_1v2: i32,
    pub clutch_1v3: i32,
    pub clutch_1v4: i32,
    pub clutch_1v5: i32,
    /// HE and fire damage dealt to enemies.
    pub utility_damage: i32,
    pub flashes_thrown: i32,
    pub enemies_flashed: i32,
    pub flash_duration_dealt: f32,
}

impl From<&awpy::PlayerStats> for PlayerStats {
    fn from(s: &awpy::PlayerStats) -> Self {
        Self {
            rounds_played: s.rounds_played,
            kills: s.kills,
            deaths: s.deaths,
            assists: s.assists,
            flash_assists: s.flash_assists,
            headshot_kills: s.headshot_kills,
            headshot_pct: s.headshot_pct,
            opening_kills: s.opening_kills,
            opening_deaths: s.opening_deaths,
            traded_deaths: s.traded_deaths,
            multikill_2k: s.multikill_2k,
            multikill_3k: s.multikill_3k,
            multikill_4k: s.multikill_4k,
            multikill_5k: s.multikill_5k,
            kast: s.kast,
            adr: s.adr,
            clutches_played: s.clutches_played,
            clutches_won: s.clutches_won,
            clutch_1v1: s.clutch_1v1,
            clutch_1v2: s.clutch_1v2,
            clutch_1v3: s.clutch_1v3,
            clutch_1v4: s.clutch_1v4,
            clutch_1v5: s.clutch_1v5,
            utility_damage: s.utility_damage,
            flashes_thrown: s.flashes_thrown,
            enemies_flashed: s.enemies_flashed,
            flash_duration_dealt: s.flash_duration_dealt,
        }
    }
}
