//! Terminal output for stored matches: the match list and trends.

use std::collections::BTreeMap;

use cs2_analysis::trends::{METRICS, Metric, Unit};
use cs2_analysis::{Area, MatchResult, PlayerReport};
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
        "  {:<36} {:>9} {:>9} {:>9}   Change",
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
            "  {:<36} {:>9} {:>9} {:>9}   {change}",
            metric.label,
            now.map_or("–".into(), |v| fmt(metric, v)),
            before.map_or("–".into(), |v| fmt(metric, v)),
            all.map_or("–".into(), |v| fmt(metric, v)),
        );
    }

    print_maps(matches);
}

/// Stored reports of a group of FACEIT players (a level, an Elo band, or one player).
pub struct Baseline {
    pub label: String,
    pub matches: i64,
    pub reports: Vec<PlayerReport>,
}

/// Groups with fewer player-matches than this are too noisy to show,
/// except a single player's own matches.
pub const MIN_BASELINE_PLAYERS: usize = 10;

/// Your recent matches next to each baseline. With one baseline, also how
/// far you are from it; with several, which one you're closest to.
pub fn print_compare(name: &str, mine: &[PlayerMatch], title: &str, baselines: &[Baseline], min_players: usize) {
    let you: Vec<&PlayerReport> = mine.iter().map(|m| &m.report).collect();
    let (shown, hidden): (Vec<&Baseline>, Vec<&Baseline>) =
        baselines.iter().partition(|b| !b.reports.is_empty() && b.reports.len() >= min_players);
    println!("{name} · your last {} matches vs {title}", you.len());
    if !hidden.is_empty() {
        let hidden: Vec<String> = hidden.iter().map(|b| format!("{} ({})", b.label, b.reports.len())).collect();
        println!("Not enough data yet (under {min_players} player-matches): {}", hidden.join(", "));
    }
    if shown.is_empty() {
        println!("Import FACEIT demos with `cs2a faceit import` to build baselines.\n");
        return;
    }
    let samples: Vec<String> = shown
        .iter()
        .map(|b| match min_players {
            // A single player: every report is one of their matches.
            1 => format!("{} in {} matches", b.label, b.matches),
            _ => format!("{} {} players/{} matches", b.label, b.reports.len(), b.matches),
        })
        .collect();
    println!("Baselines: {}\n", samples.join(" · "));

    let single = shown.len() == 1;
    let width = shown.iter().map(|b| b.label.chars().count()).max().unwrap_or(0).max(8) + 1;
    let mut header = format!("  {:<36} {:>9}", "", "You");
    for b in &shown {
        header += &format!(" {:>width$}", b.label);
    }
    header += if single { "   Difference" } else { "   Closest" };
    println!("{header}");

    let mut area = None;
    for metric in METRICS {
        if area != Some(metric.area) {
            area = Some(metric.area);
            println!("{}", area_name(metric.area));
        }
        let mine = metric.aggregate(you.iter().copied());
        let values: Vec<(&str, Option<f64>)> =
            shown.iter().map(|b| (b.label.as_str(), metric.aggregate(b.reports.iter()))).collect();
        let mut line = format!("  {:<36} {:>9}", metric.label, mine.map_or("–".into(), |v| fmt(metric, v)));
        for (_, v) in &values {
            line += &format!(" {:>width$}", v.map_or("–".into(), |v| fmt(metric, v)));
        }
        let note = match mine {
            Some(m) if single => match values[0].1 {
                Some(b) if (m - b).abs() >= 0.005 * b.abs().max(1.0) => format!(
                    "{} {} ({})",
                    if m > b { "▲" } else { "▼" },
                    fmt(metric, (m - b).abs()),
                    if metric.improved(b, m) { "better" } else { "worse" }
                ),
                Some(_) => "≈ same".into(),
                None => String::new(),
            },
            Some(m) => values
                .iter()
                .filter_map(|&(l, v)| Some((l, (v? - m).abs())))
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map_or(String::new(), |(l, _)| format!("≈ {l}")),
            None => String::new(),
        };
        println!("{line}   {note}");
    }
    println!();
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

pub(crate) fn area_name(area: Area) -> &'static str {
    match area {
        Area::Impact => "Impact",
        Area::Positioning => "Positioning",
        Area::Aim => "Aim",
        Area::Movement => "Movement",
        Area::Utility => "Utility",
    }
}

pub(crate) fn fmt(metric: &Metric, v: f64) -> String {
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

/// Percentiles for every metric and the focus areas they point to.
pub fn print_skills(r: &crate::skills::Report) {
    use crate::skills::{MIN_GROUP_SAMPLES, verdict};
    println!(
        "Your last {} matches vs {} ({} player-matches in {} matches)",
        r.recent, r.group.label, r.group_players, r.group_matches
    );
    if r.group_players < MIN_GROUP_SAMPLES {
        println!("Not enough data in this group yet (under {MIN_GROUP_SAMPLES} player-matches).");
        return;
    }
    println!("Percentile = the share of the group's single matches you beat.\n");
    println!("  {:<36} {:>9} {:>9}  {:>14}  Before", "", "You", "Group", "Better than");
    let mut area = None;
    for s in &r.scores {
        if area != Some(s.metric.area) {
            area = Some(s.metric.area);
            println!("{}", area_name(s.metric.area));
        }
        let pct = s.percentile.map_or("–".into(), |p| format!("{p:.0}% {}", verdict(p)));
        let before = match (s.percentile, s.previous_percentile) {
            (Some(now), Some(then)) if (now - then).abs() >= 5.0 => {
                format!("{} from {then:.0}%", if now > then { "▲" } else { "▼" })
            }
            (Some(_), Some(_)) => "≈ same".into(),
            _ => String::new(),
        };
        println!(
            "  {:<36} {:>9} {:>9}  {:>14}  {before}",
            s.metric.label,
            s.you.map_or("–".into(), |v| fmt(s.metric, v)),
            s.group_avg.map_or("–".into(), |v| fmt(s.metric, v)),
            pct,
        );
    }
    println!("\nFocus areas");
    for f in r.families.iter().take(3) {
        println!("  {} · better than {:.0}% ({})", f.family.title, f.percentile, verdict(f.percentile));
        println!("    {}", f.family.what);
        for tip in f.family.advice {
            println!("    - {tip}");
        }
    }
    let strengths: Vec<String> = r
        .families
        .iter()
        .rev()
        .filter(|f| f.percentile >= 50.0)
        .take(3)
        .map(|f| format!("{} ({:.0}%)", f.family.title, f.percentile))
        .collect();
    if !strengths.is_empty() {
        println!("\nStrengths: {}", strengths.join(", "));
    }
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
