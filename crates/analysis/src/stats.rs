//! Match statistics per player, copied from awpy's `PlayerStats` into a type
//! we own, so stored reports can be read back.

use awpy::datasets::EventDatasets;
use awpy::Round;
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

/// The kills, damage, blinds and shots that the scoreboard counts: not those
/// of warmup, freeze time and a knife round. People die there too: a player who
/// leaves or is moved is reported as killed by the world.
///
/// `rounds` are all rounds in order, as awpy's `player_stats` takes them. What
/// happens after a round is decided still counts, as it does there.
pub(crate) fn scored(events: &EventDatasets, rounds: &[Round]) -> EventDatasets {
    let start = |r: &Round| r.start_tick.or(r.freeze_end_tick).unwrap_or(r.end_tick);
    let scored = |tick: i32| {
        rounds[..rounds.partition_point(|r| start(r) <= tick)]
            .last()
            .is_some_and(|r| !r.is_knife_round && r.freeze_end_tick.is_none_or(|live| tick >= live))
    };
    EventDatasets {
        kills: events.kills.iter().filter(|e| scored(e.tick)).cloned().collect(),
        damages: events.damages.iter().filter(|e| scored(e.tick)).cloned().collect(),
        blinds: events.blinds.iter().filter(|e| scored(e.tick)).cloned().collect(),
        shots: events.shots.iter().filter(|e| scored(e.tick)).cloned().collect(),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    use awpy::{Blind, Damage, Kill, Shot};

    use crate::metrics;

    #[test]
    fn deaths_are_those_of_the_scoreboard() {
        let round = |start, live, end, is_knife_round| Round {
            start_tick: Some(start),
            freeze_end_tick: Some(live),
            end_tick: end,
            is_knife_round,
            ..Default::default()
        };
        let rounds = [round(1000, 1100, 1900, true), round(2000, 2100, 2900, false), round(3000, 3100, 3900, false)];
        // Warmup, freeze time before the knife round, the knife round, freeze
        // time, then what counts: the first live tick, after the round is
        // decided, and after the last one.
        let ticks = [500, 1050, 1500, 2050, 2099, 2100, 2950, 3050, 3500, 4000];
        let me = Some(1);
        let kills = ticks.map(|tick| Kill {
            tick,
            attacker_steamid: Some(9),
            attacker_side: Some("terrorist".into()),
            victim_steamid: me,
            victim_side: Some("counter-terrorist".into()),
            weapon: "weapon_ak47".into(),
            ..Default::default()
        });
        let shots = ticks.map(|tick| Shot { tick, steamid: me, weapon: "weapon_flashbang".into(), ..Default::default() });
        let blinds = ticks.map(|tick| Blind { tick, attacker_steamid: me, victim_steamid: Some(9), ..Default::default() });
        let hits = ticks.map(|tick| Damage { tick, attacker_steamid: me, victim_steamid: Some(9), weapon: "weapon_ak47".into(), ..Default::default() });
        let events =
            EventDatasets { kills: kills.into(), damages: hits.into(), blinds: blinds.into(), shots: shots.into(), ..Default::default() };
        let board = awpy::stats::player_stats(&events.kills, &events.damages, &events.blinds, &events.shots, &rounds, 320, true);
        let deaths = board.iter().find(|s| Some(s.steamid) == me).expect("my line").deaths;

        let events = scored(&events, &rounds);
        let m = metrics::compute(
            &metrics::Inputs {
                tickrate: 64.0,
                kills: &events.kills,
                damages: &events.damages,
                blinds: &events.blinds,
                shots: &events.shots,
                sightings: &[],
                contacts: &[],
                live_windows: &[],
                snapshots: &HashMap::new(),
            },
            1,
            2,
        );
        assert_eq!((deaths, m.deaths.deaths), (4, 4));
        assert_eq!((m.utility.flashes_thrown, m.utility.enemies_flashed, m.aim.bullet_hits), (4, 4, 4));
    }

    #[test]
    fn a_warmup_hit_leaves_the_match_its_recoil() {
        let rounds = [Round { start_tick: Some(1000), freeze_end_tick: Some(1100), end_tick: 1900, ..Default::default() }];
        let hit = |tick| Damage { tick, weapon: "ak47".into(), ..Default::default() };
        let events = EventDatasets { damages: vec![hit(500), hit(1500)], ..Default::default() };
        let raw = |tick, name: &str, keys: &[(&str, &str)]| awpy::GameEvent {
            tick,
            name: name.into(),
            keys: keys.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            msg_type: 0,
            payload: Vec::new(),
        };
        let bullet = [("attacker", "3"), ("recoil_index", "2"), ("aim_punch_x", "-1.5"), ("aim_punch_y", "0.5")];
        let raw_events = [
            raw(500, "player_hurt", &[("attacker", "3")]),
            raw(1500, "player_hurt", &[("attacker", "3")]),
            raw(1500, "bullet_damage", &bullet),
        ];

        assert_eq!(scored(&events, &rounds).damages.len(), 1);
        // The pattern needs the hit of every `player_hurt`, so not only what counts.
        assert_eq!(crate::guns::patterns(&raw_events, &events.damages).len(), 1);
        assert!(crate::guns::patterns(&raw_events, &scored(&events, &rounds).damages).is_empty());
    }
}
