//! Numbers, dates and grades as the apps write them.

use cs2_analysis::rank::{Rank, Standing};
use cs2_analysis::trends::{Better, Metric, Unit};
use cs2_analysis::{Area, MatchResult};

pub const AREAS: [Area; 5] = [Area::Impact, Area::Positioning, Area::Aim, Area::Movement, Area::Utility];

pub const fn area_name(a: Area) -> &'static str {
    match a {
        Area::Impact => "Impact",
        Area::Positioning => "Positioning",
        Area::Aim => "Aim",
        Area::Movement => "Movement",
        Area::Utility => "Utility",
    }
}

pub fn fmt(unit: Unit, v: Option<f64>) -> String {
    let decimals = match unit {
        Unit::Percent | Unit::Degrees => 1,
        Unit::Number if v.is_some_and(|v| v.abs() < 20.0) => 2,
        Unit::Number | Unit::Money | Unit::Millis => 0,
    };
    fmt_to(unit, v, decimals)
}

/// [`fmt`] with this many decimals; money never has any.
pub fn fmt_to(unit: Unit, v: Option<f64>, decimals: usize) -> String {
    let Some(v) = v.filter(|v| v.is_finite()) else { return "–".into() };
    match unit {
        Unit::Percent => format!("{v:.decimals$}%"),
        Unit::Money => cs2_analysis::economy::money(v.round() as i32),
        Unit::Degrees => format!("{v:.decimals$}°"),
        Unit::Millis => format!("{v:.decimals$} ms"),
        Unit::Number => format!("{v:.decimals$}"),
    }
}

/// What a standing without a rating means.
pub fn standing_note(standing: Standing) -> Option<String> {
    Some(match standing {
        Standing::Rated(_) => return None,
        Standing::Placed => "Placements done: the rating shows with the next match".into(),
        Standing::Placement(wins) => format!("Placement: {wins} of the {} wins it takes to get a rating this season", Rank::PLACEMENT_WINS),
        Standing::Expired => "The rating expired after too long without a match: one win brings it back".into(),
        Standing::Back => "This win brought the expired rating back: it shows with the next match".into(),
    })
}

/// How good a rating is (1.00 is an average match): 0 for 2.00 and up, then
/// down through the good and bad steps to 5; `None` near average, and for
/// what isn't a number. Goes by the rating as it is shown, in hundredths:
/// two that read "0.90" are the same step.
pub fn rating_step(rating: f64) -> Option<usize> {
    if !rating.is_finite() {
        return None;
    }
    Some(match (rating * 100.0).round() as i64 {
        r if r >= 200 => 0,
        r if r >= 140 => 1,
        r if r >= 110 => 2,
        r if r >= 90 => return None,
        r if r >= 75 => 3,
        r if r >= 60 => 4,
        _ => 5,
    })
}

/// How many decimals a scoreboard value shows, and its steps: where it stops
/// being very good, good and fairly good, then where it starts being fairly poor, poor and very poor, each still inside
/// its step. Set so that about 7, 16 and 34% of the players in real matches
/// are beyond them at either end, which is where the rating's red steps are.
pub fn grades(key: &str) -> Option<(usize, [f64; 6])> {
    Some(match key {
        "adr" => (0, [107.0, 97.0, 86.0, 70.0, 59.0, 49.0]),
        "kast" => (0, [87.0, 82.0, 76.0, 66.0, 58.0, 50.0]),
        "crosshair" => (1, [2.9, 3.4, 4.1, 5.7, 7.2, 8.9]),
        "ttd" => (0, [422.0, 445.0, 500.0, 587.0, 656.0, 719.0]),
        "kd" => (2, [1.75, 1.45, 1.11, 0.83, 0.60, 0.47]),
        "hs_kills" => (0, [69.0, 58.0, 50.0, 35.0, 27.0, 20.0]),
        "spotted_accuracy" => (0, [37.0, 34.0, 30.0, 25.0, 22.0, 19.0]),
        "counter_strafe" => (0, [92.0, 88.0, 83.0, 72.0, 64.0, 55.0]),
        _ => return None,
    })
}

/// How good a scoreboard value is for one match: 0 for very good, down to 5
/// for very poor; `None` near average, and for what has no grades. Goes by
/// the value as the scoreboard shows it, like [`rating_step`].
pub fn grade_step(m: &Metric, v: f64) -> Option<usize> {
    let (decimals, cuts) = grades(m.key)?;
    if !v.is_finite() {
        return None;
    }
    // Rounded by printing it, so that it can't differ from what is shown.
    let v: f64 = format!("{v:.decimals$}").parse().ok()?;
    // Turned around where lower is better, so that more is always better.
    let sign = if m.better == Better::Lower { -1.0 } else { 1.0 };
    let (v, cuts) = (sign * v, cuts.map(|cut| sign * cut));
    (0..3).find(|&i| v >= cuts[i]).or_else(|| (3..6).rev().find(|&i| v <= cuts[i]))
}

/// An in-game sensitivity, up to three decimals as players write it: 0.5, 1.25.
pub fn sensitivity(v: f64) -> String {
    cs2_drills::trimmed(v, 3)
}

/// The game's colour tiers: one per 5000 rating, the last from 30000 up.
pub fn premier_tier(rating: i32) -> i32 {
    (rating / 5_000).clamp(0, 6)
}

/// "12 W · 9 L", with the ties when there are any.
pub fn record(wins: usize, losses: usize, ties: usize) -> String {
    let mut parts = vec![format!("{wins} W"), format!("{losses} L")];
    if ties > 0 {
        parts.push(format!("{ties} T"));
    }
    parts.join(" · ")
}

/// A size for people: "12 kB", "450 MB", "3.4 GB".
pub fn size(bytes: u64) -> String {
    match bytes as f64 {
        // From where the step below would read "1000".
        b if b >= 999.5e6 => format!("{:.1} GB", b / 1e9),
        b if b >= 999.5e3 => format!("{:.0} MB", b / 1e6),
        // Something is there, however little.
        b if b > 0.0 => format!("{:.0} kB", (b / 1e3).max(1.0)),
        _ => "0 kB".into(),
    }
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Axis labels: like [`fmt`], with fewer decimals.
pub fn tick(unit: Unit, v: f64) -> String {
    match unit {
        Unit::Percent => format!("{v:.0}%"),
        Unit::Number if v.abs() >= 10.0 => format!("{v:.0}"),
        Unit::Number => format!("{v:.1}"),
        _ => fmt(unit, Some(v)),
    }
}

/// A day as "3 Dec 2026", in this computer's time zone.
pub fn date(unix: i64) -> String {
    jiff::Timestamp::from_second(unix)
        .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%-d %b %Y").to_string())
        .unwrap_or_default()
}

/// A moment as "2026-12-03 18.42", in this computer's time zone, for the names
/// of files: Windows allows no colon in them.
pub fn file_time(unix: i64) -> String {
    jiff::Timestamp::from_second(unix)
        .map(|t| t.to_zoned_datetime(jiff::tz::TimeZone::system()).strftime("%Y-%m-%d %H.%M").to_string())
        .unwrap_or_default()
}

pub use cs2_cli::review::map_name;

pub fn result_word(r: MatchResult) -> &'static str {
    match r {
        MatchResult::Win => "Win",
        MatchResult::Loss => "Loss",
        MatchResult::Tie => "Tie",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratings_step_from_gold_to_dark_red() {
        assert_eq!(rating_step(2.31), Some(0));
        assert_eq!(rating_step(2.0), Some(0));
        assert_eq!(rating_step(1.5), Some(1));
        assert_eq!(rating_step(1.15), Some(2));
        assert_eq!(rating_step(1.0), None);
        assert_eq!(rating_step(0.9), None);
        assert_eq!(rating_step(0.8), Some(3));
        assert_eq!(rating_step(0.65), Some(4));
        assert_eq!(rating_step(0.3), Some(5));
    }

    #[test]
    fn ratings_that_read_the_same_are_the_same_step() {
        // Both show as "0.90": near average, like 0.9 itself.
        assert_eq!(rating_step(0.896), None);
        assert_eq!(rating_step(f64::from(0.9_f32)), None);
        assert_eq!(rating_step(0.894), Some(3));
        // "1.40" from a part rating, which is an f32.
        assert_eq!(rating_step(f64::from(1.4_f32)), Some(1));
        assert_eq!(rating_step(1.996), Some(0));
        // "–" has no colour.
        assert_eq!(rating_step(f64::NAN), None);
        assert_eq!(rating_step(f64::INFINITY), None);
    }

    fn grade_step(key: &str, v: f64) -> Option<usize> {
        super::grade_step(crate::data::metric(key).unwrap(), v)
    }

    #[test]
    fn scoreboard_values_step_from_dark_green_to_dark_red() {
        let steps = |key, values: [f64; 7]| values.map(|v| grade_step(key, v));
        let all = [Some(0), Some(1), Some(2), None, Some(3), Some(4), Some(5)];
        assert_eq!(steps("adr", [120.0, 99.0, 87.0, 79.0, 65.0, 55.0, 30.0]), all);
        assert_eq!(steps("kast", [95.0, 83.0, 78.0, 71.0, 62.0, 52.0, 30.0]), all);
        assert_eq!(steps("kd", [2.5, 1.5, 1.2, 1.0, 0.75, 0.5, 0.2]), all);
        assert_eq!(steps("hs_kills", [80.0, 60.0, 52.0, 43.0, 30.0, 23.0, 8.0]), all);
        assert_eq!(steps("spotted_accuracy", [47.0, 35.0, 31.0, 27.0, 24.0, 20.0, 12.0]), all);
        assert_eq!(steps("counter_strafe", [95.0, 90.0, 85.0, 77.0, 70.0, 60.0, 40.0]), all);
        // Lower is better.
        assert_eq!(steps("crosshair", [2.0, 3.2, 4.0, 4.9, 6.6, 8.0, 13.3]), all);
        assert_eq!(steps("ttd", [390.0, 438.0, 453.0, 516.0, 600.0, 672.0, 900.0]), all);
    }

    #[test]
    fn scoreboard_values_that_read_the_same_are_the_same_step() {
        // "86", "4.1°", "422 ms" and "1.11", each the last of its step.
        assert_eq!(grade_step("adr", 85.6), grade_step("adr", 86.0));
        assert_eq!(grade_step("crosshair", 4.14), grade_step("crosshair", 4.1));
        assert_eq!(grade_step("ttd", 422.4), grade_step("ttd", 422.0));
        assert_eq!(grade_step("kd", 10.0 / 9.0), Some(2));
        assert_eq!(grade_step("kd", 1.104), None);
        // Shown as "36%": printing rounds halves to even.
        assert_eq!(grade_step("spotted_accuracy", 36.5), grade_step("spotted_accuracy", 36.0));
        assert_eq!(grade_step("ttd", f64::NAN), None);
        // Not graded here.
        assert_eq!(grade_step("rating", 2.0), None);
    }

    #[test]
    fn a_sensitivity_reads_as_players_write_it() {
        assert_eq!([3.499999, 0.47002, 1.25, 2.0, 1.7408, 10.0].map(sensitivity), ["3.5", "0.47", "1.25", "2", "1.741", "10"]);
    }

    #[test]
    fn sizes_are_for_people() {
        let sizes = [0, 300, 12_400, 450_000_000, 999_600_000, 3_400_000_000].map(size);
        assert_eq!(sizes, ["0 kB", "1 kB", "12 kB", "450 MB", "1.0 GB", "3.4 GB"]);
    }

    #[test]
    fn premier_tiers_follow_the_game() {
        assert_eq!(premier_tier(0), 0);
        assert_eq!(premier_tier(4_999), 0);
        assert_eq!(premier_tier(5_000), 1);
        assert_eq!(premier_tier(14_999), 2);
        assert_eq!(premier_tier(15_000), 3);
        assert_eq!(premier_tier(24_999), 4);
        assert_eq!(premier_tier(29_999), 5);
        assert_eq!(premier_tier(30_000), 6);
        assert_eq!(premier_tier(41_000), 6);
    }
}
