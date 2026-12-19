//! Terminal output for stored matches: the match list and trends.

use std::collections::BTreeMap;

use cs2_analysis::trends::{METRICS, Metric, Unit};
use cs2_analysis::{Area, MatchResult};
use cs2_store::PlayerMatch;

use crate::report::truncate;

pub fn print_history(name: &str, matches: &[PlayerMatch]) {
    println!("{name} · {} matches\n", matches.len());
    println!(
        "  {:<10} {:<12} {:>7} {:>3}  {:>8} {:>5} {:>5} {:>5} {:>9} {:>9} {:>7} {:>7} {:>7}",
        "Date", "Map", "Score", "", "K-D-A", "ADR", "KAST", "HS%", "1st hit", "1st move", "Xhair", "TTD", "Util/rd"
    );
    for m in matches {
        let (r, s, mt) = (&m.report, &m.report.stats, &m.report.metrics);
        let util = &mt.utility;
        let thrown = util.flashes_thrown + util.smokes_thrown + util.he_thrown + util.fire_thrown;
        println!(
            "  {:<10} {:<12} {:>7} {:>3}  {:>8} {:>5.0} {:>4.0}% {:>4.0}% {:>8.0}% {:>8.0}% {:>7} {:>7} {:>7.1}",
            date(m.played_at),
            truncate(m.map.trim_start_matches("de_"), 12),
            format!("{}-{}", r.rounds_won, r.rounds_lost),
            match r.result {
                MatchResult::Win => "W",
                MatchResult::Loss => "L",
                MatchResult::Tie => "T",
            },
            format!("{}-{}-{}", s.kills, s.deaths, s.assists),
            s.adr,
            s.kast,
            s.headshot_pct,
            mt.aim.first_shot_accuracy_pct,
            mt.movement.moving_first_shot_pct,
            if mt.engagements.sightings > 0 { format!("{:.1}°", mt.engagements.crosshair_median_deg) } else { "–".into() },
            if mt.engagements.damaged > 0 { format!("{:.0}ms", mt.engagements.ttd_median_ms) } else { "–".into() },
            thrown as f32 / s.rounds_played.max(1) as f32,
        );
    }
    println!();
}

pub fn print_trends(name: &str, matches: &[PlayerMatch], last: usize) {
    let reports: Vec<_> = matches.iter().map(|m| &m.report).collect();
    let recent = &reports[..last.min(reports.len())];
    let previous = &reports[recent.len()..(2 * last).min(reports.len())];

    println!("{name} · {} matches stored", reports.len());
    if previous.is_empty() {
        println!("Not enough matches yet to compare; import more to see how you are trending.\n");
    } else {
        println!(
            "Comparing your last {} matches with the {} before.\n",
            recent.len(),
            previous.len()
        );
    }
    println!(
        "  {:<30} {:>9} {:>9} {:>9}   Change",
        "", format!("Last {}", recent.len()), "Before", "All"
    );

    let mut area = None;
    for metric in METRICS {
        if area != Some(metric.area) {
            area = Some(metric.area);
            println!("{}", area_name(metric.area));
        }
        let now = metric.aggregate(recent.iter().copied());
        let before = metric.aggregate(previous.iter().copied());
        let all = metric.aggregate(reports.iter().copied());
        let change = match (now, before) {
            (Some(n), Some(b)) if (n - b).abs() >= 0.005 * b.abs().max(1.0) => format!(
                "{} {} ({})",
                if n > b { "▲" } else { "▼" },
                fmt(metric, (n - b).abs()),
                if metric.improved(b, n) { "better" } else { "worse" }
            ),
            (Some(_), Some(_)) => "– same".into(),
            _ => String::new(),
        };
        println!(
            "  {:<30} {:>9} {:>9} {:>9}   {change}",
            metric.label,
            now.map_or("–".into(), |v| fmt(metric, v)),
            before.map_or("–".into(), |v| fmt(metric, v)),
            all.map_or("–".into(), |v| fmt(metric, v)),
        );
    }

    print_maps(matches);
}

fn print_maps(matches: &[PlayerMatch]) {
    let mut by_map: BTreeMap<&str, Vec<&PlayerMatch>> = BTreeMap::new();
    for m in matches {
        by_map.entry(&m.map).or_default().push(m);
    }
    let metric = |key: &str| METRICS.iter().find(|m| m.key == key).expect("known metric");
    let (win, adr, kd) = (metric("win_rate"), metric("adr"), metric("kd"));
    println!("\nBy map");
    for (map, ms) in by_map {
        let reports = || ms.iter().map(|m| &m.report);
        println!(
            "  {:<14} {:>3} matches   win {:>5}   ADR {:>5}   K/D {:>5}",
            map,
            ms.len(),
            win.aggregate(reports()).map_or("–".into(), |v| fmt(win, v)),
            adr.aggregate(reports()).map_or("–".into(), |v| fmt(adr, v)),
            kd.aggregate(reports()).map_or("–".into(), |v| fmt(kd, v)),
        );
    }
    println!();
}

fn area_name(area: Area) -> &'static str {
    match area {
        Area::Impact => "Impact",
        Area::Positioning => "Positioning",
        Area::Aim => "Aim",
        Area::Movement => "Movement",
        Area::Utility => "Utility",
    }
}

fn fmt(metric: &Metric, v: f64) -> String {
    match metric.unit {
        Unit::Percent => format!("{v:.1}%"),
        Unit::Money => format!("${v:.0}"),
        Unit::Degrees => format!("{v:.1}°"),
        Unit::Millis => format!("{v:.0} ms"),
        Unit::Number if v >= 20.0 => format!("{v:.0}"),
        Unit::Number => format!("{v:.2}"),
    }
}

/// `YYYY-MM-DD` (UTC) for a Unix timestamp.
pub fn date(unix: i64) -> String {
    // Howard Hinnant's days-to-civil algorithm.
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{year:04}-{month:02}-{day:02}")
}

#[cfg(test)]
mod tests {
    use super::date;

    #[test]
    fn formats_dates() {
        assert_eq!(date(0), "1970-01-01");
        assert_eq!(date(1_789_401_749), "2026-09-14");
        assert_eq!(date(951_782_400), "2000-02-29");
    }
}
