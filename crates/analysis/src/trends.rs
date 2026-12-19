//! Metrics tracked across matches.
//!
//! Every metric is a ratio of two sums, so combining matches weights them by
//! volume: accuracy over 10 matches is total hits / total shots, not the
//! average of 10 percentages.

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

    /// Whether going from `old` to `new` is an improvement.
    pub fn improved(&self, old: f64, new: f64) -> bool {
        match self.better {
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

/// A raw Leetify field, or 0 when the match isn't synced.
fn lf(r: &PlayerReport, key: &str) -> f64 {
    r.leetify.as_ref().and_then(|l| l.get(key)).copied().unwrap_or(0.0)
}

/// Rounds, for matches with Leetify data only.
fn leetify_rounds(r: &PlayerReport) -> f64 {
    if r.leetify.is_some() { rounds(r) } else { 0.0 }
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
    // ── Impact ──  (metrics marked Leetify come from `cs2a leetify sync`, in their definitions)
    metric!("win_rate", "Win rate", Impact, Percent, Higher,
        |r| u8::from(r.result == MatchResult::Win), one),
    metric!("kd", "K/D", Impact, Number, Higher,
        |r| r.stats.kills, |r| r.stats.deaths as f64),
    metric!("adr", "ADR", Impact, Number, Higher,
        |r| r.stats.adr * r.stats.rounds_played as f32, rounds),
    metric!("kast", "KAST", Impact, Percent, Higher,
        |r| r.stats.kast / 100.0 * r.stats.rounds_played as f32, rounds),
    metric!("leetify_rating", "Leetify rating", Impact, Number, Higher,
        |r| 100.0 * lf(r, "leetify_rating") * rounds(r), leetify_rounds),
    metric!("opening_win", "Opening duels won", Positioning, Percent, Higher,
        |r| r.stats.opening_kills,
        |r| (r.stats.opening_kills + r.stats.opening_deaths) as f64),
    metric!("traded_deaths", "Deaths traded", Positioning, Percent, Higher,
        |r| r.metrics.deaths.traded, |r| r.metrics.deaths.deaths as f64),
    metric!("leetify_trade_kills", "Trade kill success (Leetify)", Positioning, Percent, Higher,
        |r| lf(r, "trade_kills_succeed"), |r| lf(r, "trade_kill_attempts")),
    metric!("leetify_traded_deaths", "Traded death success (Leetify)", Positioning, Percent, Higher,
        |r| lf(r, "traded_deaths_succeed"), |r| lf(r, "traded_death_attempts")),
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
    metric!("reaction", "Reaction to first shot (median)", Aim, Millis, Lower,
        |r| r.metrics.engagements.reaction_median_ms * r.metrics.engagements.reactions as f32,
        |r| r.metrics.engagements.reactions as f64),
    metric!("ttd", "Time to damage (median)", Aim, Millis, Lower,
        |r| r.metrics.engagements.ttd_median_ms * r.metrics.engagements.damaged as f32,
        |r| r.metrics.engagements.damaged as f64),
    metric!("leetify_preaim", "Preaim (Leetify)", Aim, Degrees, Lower,
        |r| lf(r, "preaim") * rounds(r), leetify_rounds),
    metric!("leetify_reaction", "Reaction time (Leetify)", Aim, Millis, Lower,
        |r| 1000.0 * lf(r, "reaction_time") * rounds(r), leetify_rounds),
    metric!("leetify_spotted_accuracy", "Accuracy, enemy spotted (Leetify)", Aim, Percent, Higher,
        |r| lf(r, "shots_hit_enemy_spotted"), |r| lf(r, "shots_fired_enemy_spotted")),
    // ── Movement ──
    metric!("moving_first_shots", "First shots while moving", Movement, Percent, Lower,
        |r| r.metrics.movement.moving_first_shots,
        |r| r.metrics.movement.first_shots_checked as f64),
    metric!("moving_shots", "All shots while moving", Movement, Percent, Lower,
        |r| r.metrics.movement.moving_shots, |r| r.metrics.movement.shots_checked as f64),
    metric!("airborne_shots", "Shots mid-air", Movement, Percent, Lower,
        |r| r.metrics.movement.airborne_shots, |r| r.metrics.movement.shots_checked as f64),
    metric!("leetify_counter_strafing", "Counter-strafing (Leetify)", Movement, Percent, Higher,
        |r| lf(r, "counter_strafing_shots_good"), |r| lf(r, "counter_strafing_shots_all")),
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
    metric!("leetify_flash_kills", "Flashes leading to a kill (Leetify)", Utility, Percent, Higher,
        |r| lf(r, "flashbang_leading_to_kill"), |r| lf(r, "flashbang_thrown")),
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
            leetify: None,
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
