//! Metrics tracked across matches.
//!
//! Every metric is a ratio of two sums, so combining matches weights them by
//! volume: accuracy over 10 matches is total hits / total shots, not the
//! average of 10 percentages.

use crate::rank::Rank;
use crate::{Area, MatchResult, PlayerReport};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Unit {
    Percent,
    Number,
    Money,
    Degrees,
    Millis,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Better {
    Higher,
    Lower,
}

pub struct Metric {
    pub key: &'static str,
    pub label: &'static str,
    pub area: Area,
    pub unit: Unit,
    pub better: Better,
    num: fn(&PlayerReport) -> f64,
    den: fn(&PlayerReport) -> f64,
}

impl Metric {
    /// The metric over a set of matches, or `None` when there is no data
    /// (e.g. no flashes thrown).
    pub fn aggregate<'a>(&self, reports: impl IntoIterator<Item = &'a PlayerReport>) -> Option<f64> {
        let (num, den) = reports
            .into_iter()
            .fold((0.0, 0.0), |(n, d), r| (n + (self.num)(r), d + (self.den)(r)));
        let scale = if self.unit == Unit::Percent { 100.0 } else { 1.0 };
        (den > 0.0).then(|| scale * num / den)
    }

    /// How much the metric rests on over a set of matches: the events it
    /// divides by (shots, duels, deaths, rounds…). A ratio of two or three
    /// events says little.
    pub fn volume<'a>(&self, reports: impl IntoIterator<Item = &'a PlayerReport>) -> f64 {
        reports.into_iter().map(|r| (self.den)(r)).sum()
    }

    /// Where the player stands after each match (a rating), rather than
    /// something measured in it: charts show it as it is, not averaged.
    pub fn is_standing(&self) -> bool {
        self.key == "premier"
    }

    /// Whether going from `old` to `new` is an improvement.
    pub fn improved(&self, old: f64, new: f64) -> bool {
        self.better.improved(old, new)
    }
}

impl Better {
    /// Whether going from `old` to `new` is an improvement.
    pub fn improved(self, old: f64, new: f64) -> bool {
        match self {
            Better::Higher => new > old,
            Better::Lower => new < old,
        }
    }
}

fn rounds(r: &PlayerReport) -> f64 {
    r.stats.rounds_played as f64
}

fn one(_: &PlayerReport) -> f64 {
    1.0
}

fn premier(r: &PlayerReport) -> Option<i32> {
    r.rank.as_ref().and_then(Rank::premier_this_season)
}

macro_rules! metric {
    ($key:literal, $label:literal, $area:ident, $unit:ident, $better:ident, |$r:ident| $num:expr, $den:expr) => {
        Metric {
            key: $key,
            label: $label,
            area: Area::$area,
            unit: Unit::$unit,
            better: Better::$better,
            num: |$r: &PlayerReport| ($num) as f64,
            den: $den,
        }
    };
}

pub static METRICS: &[Metric] = &[
    // ── Impact ──
    metric!("win_rate", "Win rate", Impact, Percent, Higher,
        |r| u8::from(r.result == MatchResult::Win), one),
    metric!("kd", "K/D", Impact, Number, Higher,
        |r| r.stats.kills, |r| r.stats.deaths as f64),
    metric!("adr", "ADR", Impact, Number, Higher,
        |r| r.stats.adr * r.stats.rounds_played as f32, rounds),
    metric!("kast", "KAST", Impact, Percent, Higher,
        |r| r.stats.kast / 100.0 * r.stats.rounds_played as f32, rounds),
    metric!("rating", "Rating", Impact, Number, Higher,
        |r| r.metrics.rating.rating * r.metrics.rating.rounds as f32, |r| r.metrics.rating.rounds as f64),
    metric!("impact", "Impact rating", Impact, Number, Higher,
        |r| 100.0 * r.metrics.impact.win_prob_added, |r| r.metrics.impact.rounds as f64),
    metric!("premier", "Premier rating", Impact, Number, Higher,
        |r| premier(r).unwrap_or(0), |r| f64::from(u8::from(premier(r).is_some()))),
    metric!("opening_win", "Opening duels won", Positioning, Percent, Higher,
        |r| r.stats.opening_kills,
        |r| (r.stats.opening_kills + r.stats.opening_deaths) as f64),
    metric!("traded_deaths", "Deaths traded", Positioning, Percent, Higher,
        |r| r.metrics.deaths.traded, |r| r.metrics.deaths.deaths as f64),
    metric!("trade_kills", "Teammates traded when close", Positioning, Percent, Higher,
        |r| r.metrics.trades.kills, |r| r.metrics.trades.chances as f64),
    metric!("close_deaths_traded", "Deaths traded with a teammate close", Positioning, Percent, Higher,
        |r| r.metrics.trades.tradeable_deaths_traded, |r| r.metrics.trades.tradeable_deaths as f64),
    metric!("angle_unwatched", "Fights from an unwatched angle", Positioning, Percent, Lower,
        |r| r.metrics.angles.unwatched, |r| r.metrics.angles.fights as f64),
    metric!("angle_exposed", "Fights in view of several enemies", Positioning, Percent, Lower,
        |r| r.metrics.angles.exposed, |r| r.metrics.angles.fights as f64),
    // ── Aim ──
    metric!("accuracy", "Accuracy", Aim, Percent, Higher,
        |r| r.metrics.aim.shots_hit, |r| r.metrics.aim.shots_fired as f64),
    metric!("first_shot_accuracy", "First-bullet accuracy", Aim, Percent, Higher,
        |r| r.metrics.aim.first_shots_hit, |r| r.metrics.aim.first_shots as f64),
    metric!("head_hits", "Headshot share of hits", Aim, Percent, Higher,
        |r| r.metrics.aim.head_hits, |r| r.metrics.aim.bullet_hits as f64),
    metric!("hs_kills", "Headshot kills", Aim, Percent, Higher,
        |r| r.stats.headshot_kills, |r| r.stats.kills as f64),
    metric!("spray_accuracy", "Spray accuracy (bullets 4+)", Aim, Percent, Higher,
        |r| r.metrics.aim.spray_hits, |r| r.metrics.aim.spray_shots as f64),
    // Medians can't be summed, so these average each match's median,
    // weighted by how many samples it had.
    metric!("crosshair", "Crosshair from head (median)", Aim, Degrees, Lower,
        |r| r.metrics.engagements.crosshair_median_deg * r.metrics.engagements.sightings as f32,
        |r| r.metrics.engagements.sightings as f64),
    metric!("crosshair_good", "Crosshair within 5° of head", Aim, Percent, Higher,
        |r| r.metrics.engagements.crosshair_good, |r| r.metrics.engagements.sightings as f64),
    metric!("angle_hold", "Crosshair on the angle when holding", Aim, Percent, Higher,
        |r| r.metrics.angles.holds_on_angle, |r| r.metrics.angles.holds as f64),
    metric!("angle_peek", "Crosshair on the angle when peeking", Aim, Percent, Higher,
        |r| r.metrics.angles.peeks_on_angle, |r| r.metrics.angles.peeks as f64),
    metric!("peek_across", "Fights entered moving sideways", Aim, Percent, Higher,
        |r| r.metrics.angles.across, |r| r.metrics.angles.moving_fights as f64),
    metric!("reaction", "Reaction to first shot (median)", Aim, Millis, Lower,
        |r| r.metrics.engagements.reaction_median_ms * r.metrics.engagements.reactions as f32,
        |r| r.metrics.engagements.reactions as f64),
    metric!("ttd", "Time to damage (median)", Aim, Millis, Lower,
        |r| r.metrics.engagements.ttd_median_ms * r.metrics.engagements.damaged as f32,
        |r| r.metrics.engagements.damaged as f64),
    metric!("spotted_accuracy", "Accuracy with an enemy in view", Aim, Percent, Higher,
        |r| r.metrics.aim.spotted_hits, |r| r.metrics.aim.spotted_shots as f64),
    // ── Movement ──
    metric!("moving_first_shots", "First shots while moving", Movement, Percent, Lower,
        |r| r.metrics.movement.moving_first_shots,
        |r| r.metrics.movement.first_shots_checked as f64),
    metric!("moving_shots", "All shots while moving", Movement, Percent, Lower,
        |r| r.metrics.movement.moving_shots, |r| r.metrics.movement.shots_checked as f64),
    metric!("counter_strafe", "Counter-strafed rifle shots", Movement, Percent, Higher,
        |r| r.metrics.movement.stopped_shots, |r| r.metrics.movement.strafe_shots as f64),
    metric!("airborne_shots", "Shots mid-air", Movement, Percent, Lower,
        |r| r.metrics.movement.airborne_shots, |r| r.metrics.movement.shots_checked as f64),
    // From the players' input ([`crate::hand`]); demos without it have none.
    metric!("hand_fast", "Rifle shots before the stop", Movement, Percent, Lower,
        |r| r.metrics.hand.keys.fast, |r| r.metrics.hand.keys.shots as f64),
    metric!("hand_prompt", "Rifle shots right after the stop", Movement, Percent, Higher,
        |r| r.metrics.hand.keys.prompt, |r| r.metrics.hand.keys.shots as f64),
    metric!("hand_wait", "Wait from stop to shot", Movement, Millis, Lower,
        |r| r.metrics.hand.keys.wait_ms, |r| r.metrics.hand.keys.waits as f64),
    metric!("hand_late", "Opposite key pressed late", Movement, Percent, Lower,
        |r| r.metrics.hand.keys.late, |r| r.metrics.hand.keys.counters as f64),
    metric!("hand_low", "Flicks that end below the head", Aim, Percent, Lower,
        |r| r.metrics.hand.flicks.low, |r| r.metrics.hand.flicks.flicks as f64),
    metric!("hand_miss", "Distance from the head after a flick", Aim, Degrees, Lower,
        |r| r.metrics.hand.flicks.miss, |r| r.metrics.hand.flicks.flicks as f64),
    metric!("hand_uneven", "Spray jumps per bullet", Aim, Degrees, Lower,
        |r| r.metrics.hand.sprays.up + r.metrics.hand.sprays.down, |r| r.metrics.hand.sprays.steps as f64),
    // ── Utility ──
    metric!("grenades_per_round", "Grenades per round", Utility, Number, Higher,
        |r| { let u = &r.metrics.utility; u.flashes_thrown + u.smokes_thrown + u.he_thrown + u.fire_thrown },
        rounds),
    metric!("flash_efficiency", "Enemies blinded per flash", Utility, Number, Higher,
        |r| r.metrics.utility.enemies_flashed, |r| r.metrics.utility.flashes_thrown as f64),
    metric!("team_flashes", "Teammates flashed per match", Utility, Number, Lower,
        |r| r.metrics.utility.teammates_flashed, one),
    metric!("utility_damage", "Utility damage per round", Utility, Number, Higher,
        |r| r.stats.utility_damage, rounds),
    metric!("unused_utility", "Unused utility per death", Utility, Money, Lower,
        |r| r.metrics.utility.unused_utility_value, |r| r.metrics.deaths.deaths as f64),
    metric!("flash_kills", "Flashes leading to a kill", Utility, Percent, Higher,
        |r| r.metrics.utility.flashes_leading_to_kill, |r| r.metrics.utility.flashes_thrown as f64),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{PlayerMetrics, PlayerStats};

    fn report(hits: u32, shots: u32, result: MatchResult) -> PlayerReport {
        let mut metrics = PlayerMetrics::default();
        metrics.aim.shots_hit = hits;
        metrics.aim.shots_fired = shots;
        PlayerReport {
            steamid: 1,
            name: "p".into(),
            rounds_won: 0,
            rounds_lost: 0,
            result,
            stats: PlayerStats::default(),
            metrics,
            insights: vec![],
            rank: None,
            crosshair: None,
        }
    }

    fn metric(key: &str) -> &'static Metric {
        METRICS.iter().find(|m| m.key == key).unwrap()
    }

    #[test]
    fn rates_are_weighted_by_volume() {
        // 10/100 and 30/100 → 40/200 = 20%, while 1/2 alone would be 50%.
        let a = report(10, 100, MatchResult::Win);
        let b = report(30, 100, MatchResult::Loss);
        assert_eq!(metric("accuracy").aggregate([&a, &b]), Some(20.0));
        let c = report(1, 2, MatchResult::Loss);
        let all = metric("accuracy").aggregate([&a, &b, &c]).unwrap();
        assert!((all - 4100.0 / 202.0).abs() < 1e-9);
    }

    #[test]
    fn no_data_gives_none() {
        let a = report(0, 0, MatchResult::Win);
        assert_eq!(metric("accuracy").aggregate([&a]), None);
        assert_eq!(metric("win_rate").aggregate([&a]), Some(100.0));
    }

    #[test]
    fn improvement_respects_direction() {
        assert!(metric("accuracy").improved(15.0, 18.0));
        assert!(metric("moving_first_shots").improved(20.0, 12.0));
        assert!(!metric("moving_first_shots").improved(12.0, 20.0));
    }

    #[test]
    fn metric_keys_are_unique() {
        let mut keys: Vec<_> = METRICS.iter().map(|m| m.key).collect();
        keys.sort();
        keys.dedup();
        assert_eq!(keys.len(), METRICS.len());
    }
}
