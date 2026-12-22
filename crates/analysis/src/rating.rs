//! A single rating per match in the style of HLTV's Rating 3.0, whose
//! formula isn't public: six sub-ratings, each 1.00 for an average match,
//! weighted into one number.
//!
//! - **Kills** per round, each weighted by the equipment gap: a kill on a
//!   better-equipped opponent counts for more, one on an eco for less.
//! - **Damage** per round (ADR).
//! - **Survival**: rounds not died in, deaths weighted by the same gap, so
//!   losing a fight you were under-equipped for costs less.
//! - **KAST**: rounds with a kill, an assist, survived or traded.
//! - **Multi-kills**: kills beyond the first in a round.
//! - **Round swing**: the [`crate::impact`] rating, win probability added.
//!
//! The averages and the spread of the swing come from 500 player-matches
//! around 15,000 Premier rating, where the rating averages 1.00 and nine in
//! ten matches fall between 0.66 and 1.34. The weights are this tool's own.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::PlayerStats;
use crate::impact::ImpactStats;
use crate::timeline::Timeline;

/// An average match, per round where it applies.
const AVERAGE_KILLS: f32 = 0.71;
const AVERAGE_ADR: f32 = 79.0;
const AVERAGE_SURVIVAL: f32 = 0.28;
const AVERAGE_KAST: f32 = 70.6;
const AVERAGE_MULTI_KILLS: f32 = 0.24;
pub const AVERAGE_IMPACT: f32 = 0.44;
/// Points of impact rating that move the swing sub-rating by 1: it then
/// spreads about as wide as the kills one.
pub const IMPACT_PER_POINT: f32 = 18.0;
/// Equipment below this is counted as this: a knife and a default pistol.
const LEAST_EQUIPMENT: f32 = 200.0;
/// How far the equipment gap can scale one kill or death.
const ECONOMY_RANGE: (f32, f32) = (0.6, 1.5);

const WEIGHTS: [f32; 6] = [0.25, 0.15, 0.12, 0.10, 0.08, 0.30];

#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RatingStats {
    /// Rounds the rating covers; 0 when there is none (too old a timeline).
    pub rounds: u32,
    pub kills: f32,
    pub damage: f32,
    pub survival: f32,
    pub kast: f32,
    pub multi_kills: f32,
    pub swing: f32,
    /// The six above, weighted. 1.00 is an average match.
    pub rating: f32,
}

/// One of the six sub-ratings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    Swing,
    Kills,
    Damage,
    Survival,
    Kast,
    MultiKills,
}

impl Part {
    pub fn name(self) -> &'static str {
        match self {
            Part::Swing => "Round swing",
            Part::Kills => "Kills",
            Part::Damage => "Damage",
            Part::Survival => "Survival",
            Part::Kast => "KAST",
            Part::MultiKills => "Multi-kills",
        }
    }
}

impl RatingStats {
    /// The sub-ratings with their share of the rating, largest share first.
    pub fn parts(&self) -> [(Part, f32, f32); 6] {
        [
            (Part::Swing, self.swing, WEIGHTS[5]),
            (Part::Kills, self.kills, WEIGHTS[0]),
            (Part::Damage, self.damage, WEIGHTS[1]),
            (Part::Survival, self.survival, WEIGHTS[2]),
            (Part::Kast, self.kast, WEIGHTS[3]),
            (Part::MultiKills, self.multi_kills, WEIGHTS[4]),
        ]
    }
}

/// The round swing sub-rating for an impact rating: 1.00 for an average
/// match's, [`IMPACT_PER_POINT`] points more or less for each 1 above or below.
pub fn swing(impact: f32) -> f32 {
    1.0 + (impact - AVERAGE_IMPACT) / IMPACT_PER_POINT
}

/// How much a kill counts for the killer, and the death for the victim,
/// given what each carried when the round went live.
fn economy(victim_equipment: f32, killer_equipment: f32) -> f32 {
    let gap = victim_equipment.max(LEAST_EQUIPMENT) / killer_equipment.max(LEAST_EQUIPMENT);
    gap.sqrt().clamp(ECONOMY_RANGE.0, ECONOMY_RANGE.1)
}

/// Every player's rating, from the match's timeline and their other numbers.
pub fn compute(
    timeline: &Timeline,
    stats: &HashMap<u64, &PlayerStats>,
    impact: &HashMap<u64, ImpactStats>,
) -> HashMap<u64, RatingStats> {
    let mut equipment: HashMap<(i32, u64), f32> = HashMap::new();
    let mut rounds: HashMap<u64, u32> = HashMap::new();
    let mut multi_kills: HashMap<u64, u32> = HashMap::new();
    for round in &timeline.rounds {
        for p in &round.players {
            equipment.insert((round.number, p.steamid), p.equipment as f32);
            *rounds.entry(p.steamid).or_default() += 1;
            *multi_kills.entry(p.steamid).or_default() += p.kills.saturating_sub(1);
        }
    }
    let (mut kills, mut deaths): (HashMap<u64, f32>, HashMap<u64, f32>) = Default::default();
    for d in &timeline.deaths {
        let carried = |id: u64| equipment.get(&(d.round, id)).copied();
        let fight = d.killer.filter(|_| !d.teamkill).and_then(|killer| Some((killer, carried(d.victim)?, carried(killer)?)));
        match fight {
            Some((killer, victim_equipment, killer_equipment)) => {
                let weight = economy(victim_equipment, killer_equipment);
                *kills.entry(killer).or_default() += weight;
                *deaths.entry(d.victim).or_default() += weight;
            }
            // The bomb, a fall, a team kill: a death like any other.
            None => *deaths.entry(d.victim).or_default() += 1.0,
        }
    }
    rounds
        .into_iter()
        .filter_map(|(id, played)| {
            let stats = stats.get(&id)?;
            let per_round = |total: f32| total / played as f32;
            let died = per_round(deaths.get(&id).copied().unwrap_or(0.0)).min(1.0);
            let mut r = RatingStats {
                rounds: played,
                kills: per_round(kills.get(&id).copied().unwrap_or(0.0)) / AVERAGE_KILLS,
                damage: stats.adr / AVERAGE_ADR,
                survival: (1.0 - died) / AVERAGE_SURVIVAL,
                kast: stats.kast / AVERAGE_KAST,
                multi_kills: per_round(multi_kills.get(&id).copied().unwrap_or(0) as f32) / AVERAGE_MULTI_KILLS,
                swing: swing(impact.get(&id).map_or(0.0, |i| i.rating)),
                rating: 0.0,
            };
            r.rating = r.parts().iter().map(|(_, part, w)| part * w).sum();
            Some((id, r))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::{Death, RoundInfo, RoundPlayer};

    #[test]
    fn the_weights_add_up_and_the_gap_scales_a_kill() {
        assert!((WEIGHTS.iter().sum::<f32>() - 1.0).abs() < 1e-6);
        assert_eq!(economy(4000.0, 4000.0), 1.0);
        assert!(economy(5000.0, 1000.0) > 1.0 && economy(1000.0, 5000.0) < 1.0);
        assert_eq!(economy(0.0, 100_000.0), ECONOMY_RANGE.0);
        assert_eq!(economy(100_000.0, 0.0), ECONOMY_RANGE.1);
    }

    #[test]
    fn an_average_match_rates_one_and_eco_kills_count_less() {
        // 100 rounds: player 1 full-buys, player 2 is on an eco throughout.
        let player = |steamid, equipment, kills| RoundPlayer { steamid, equipment, kills, ..Default::default() };
        let rounds = (1..=100)
            .map(|number| RoundInfo {
                number,
                // 24 kills beyond the first: a triple in each of the first 12 rounds.
                players: vec![player(1, 4500, if number <= 12 { 3 } else { 0 }), player(2, 500, 0), player(3, 4500, 0)],
                ..Default::default()
            })
            .collect();
        let kill = |round, killer, victim| Death { round, killer: Some(killer), victim, ..Default::default() };
        // 71 kills on an equal buy, and 72 deaths to one.
        let mut deaths: Vec<Death> = (1..=71).map(|round| kill(round, 1, 3)).collect();
        deaths.extend((1..=72).map(|round| kill(round, 3, 1)));
        // The eco player kills a full buy once, and is killed by it once.
        deaths.push(kill(1, 2, 3));
        deaths.push(kill(2, 3, 2));
        let timeline = Timeline { rounds, deaths, ..Default::default() };
        let average = PlayerStats { adr: 79.0, kast: 70.6, ..Default::default() };
        let stats: HashMap<u64, &PlayerStats> = [(1, &average), (2, &average)].into();
        let impact: HashMap<u64, ImpactStats> = [(1, ImpactStats { rounds: 100, win_prob_added: 0.44, rating: 0.44 })].into();

        let ratings = compute(&timeline, &stats, &impact);
        let r = ratings[&1];
        for (part, value, _) in r.parts() {
            assert!((value - 1.0).abs() < 0.01, "{}: {value}", part.name());
        }
        assert!((r.rating - 1.0).abs() < 0.01);
        assert_eq!(r.rounds, 100);
        // One kill up the economy is worth 1.5, one death to it 0.6 (against 1 each).
        let eco = ratings[&2];
        assert!((eco.kills - 1.5 / 100.0 / AVERAGE_KILLS).abs() < 1e-4);
        assert!((eco.survival - (1.0 - 0.6 / 100.0) / AVERAGE_SURVIVAL).abs() < 1e-4);
        assert!(!ratings.contains_key(&3), "no stats for them");
    }
}
