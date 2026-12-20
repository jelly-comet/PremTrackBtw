//! Terminal output for a single analyzed match.

use cs2_analysis::{MatchReport, PlayerReport, Verdict};

pub fn print_scoreboard(r: &MatchReport, focus: Option<u64>) {
    let mins = (r.duration_seconds / 60.0) as u32;
    let secs = (r.duration_seconds % 60.0) as u32;
    println!(
        "{} · {} rounds · {mins}:{secs:02} · {:.0} tick\n",
        r.map, r.rounds, r.tickrate
    );
    println!(
        "  {:<20} {:>3} {:>3} {:>3} {:>6} {:>5} {:>5} {:>8} {:>6}",
        "Player", "K", "D", "A", "ADR", "KAST", "HS%", "Opening", "Util"
    );
    for p in &r.players {
        let s = &p.stats;
        let marker = if Some(p.steamid) == focus { "▶" } else { " " };
        println!(
            "{marker} {:<20} {:>3} {:>3} {:>3} {:>6.1} {:>4.0}% {:>4.0}% {:>4}/{:<3} {:>6}",
            truncate(&p.name, 20),
            s.kills,
            s.deaths,
            s.assists,
            s.adr,
            s.kast,
            s.headshot_pct,
            s.opening_kills,
            s.opening_deaths,
            s.utility_damage,
        );
    }
    println!();
}

pub fn print_player(p: &PlayerReport, line_of_sight: bool) {
    let (s, m) = (&p.stats, &p.metrics);
    let (aim, en, mv, ut, de) = (&m.aim, &m.engagements, &m.movement, &m.utility, &m.deaths);
    println!("━━ {} ({}) ━━\n", p.name, p.steamid);

    section("Aim");
    row("Accuracy", format!("{:.1}%  ({}/{} shots hit)", aim.accuracy_pct, aim.shots_hit, aim.shots_fired));
    row("First-bullet accuracy", format!("{:.1}%  ({}/{})", aim.first_shot_accuracy_pct, aim.first_shots_hit, aim.first_shots));
    row("Headshot hits", format!("{:.1}% of hits  ·  {:.0}% of kills", aim.head_hit_pct, s.headshot_pct));
    row("Spray control", format!("{:.1}% of bullets 4+ hit  ({} sprays)", aim.spray_accuracy_pct, aim.sprays));
    row("Avg kill distance", format!("{:.0} units (~{:.0} m)", aim.avg_kill_distance, aim.avg_kill_distance / 52.5));
    let weapons: Vec<String> = aim.kills_by_weapon.iter().take(5).map(|(w, n)| format!("{w} {n}")).collect();
    row("Kills by weapon", weapons.join(", "));

    section("When an enemy appears");
    if !line_of_sight {
        row("Not available", "no map mesh for this map; run `prem-track-btw maps update`".into());
    } else if en.sightings == 0 {
        row("No data", "no enemy came into view on this player's screen".into());
    } else {
        row("Enemies seen", format!("{} times on screen in line of sight", en.sightings));
        row("Crosshair placement", format!(
            "{:.1}° from the head (median)  ·  {:.0}% within {}°  ·  {}",
            en.crosshair_median_deg,
            en.crosshair_good_pct,
            cs2_analysis::metrics::GOOD_PLACEMENT_DEGREES,
            if en.crosshair_below_median_deg >= 0.0 {
                format!("{:.1}° low", en.crosshair_below_median_deg)
            } else {
                format!("{:.1}° high", -en.crosshair_below_median_deg)
            }
        ));
        row("Reaction (first shot)", format!("{:.0} ms median  ({} of {} sightings)", en.reaction_median_ms, en.reactions, en.sightings));
        row("Time to damage", format!("{:.0} ms median  ({} of {} sightings)", en.ttd_median_ms, en.damaged, en.sightings));
    }

    section("Movement");
    row("Moving while shooting", format!("{:.1}% of shots  ·  {:.1}% of first shots", mv.moving_shot_pct, mv.moving_first_shot_pct));
    row("Avg speed at shot", format!("{:.0} u/s", mv.avg_speed_at_shot));
    row("Shooting mid-air", format!("{} ({:.1}%)", mv.airborne_shots, mv.airborne_shot_pct));
    row("Shooting crouched", format!("{:.1}%", mv.crouched_shot_pct));

    section("Utility");
    row("Thrown", format!(
        "{} flash, {} smoke, {} HE, {} molly, {} decoy  ({:.1}/round)",
        ut.flashes_thrown, ut.smokes_thrown, ut.he_thrown, ut.fire_thrown, ut.decoys_thrown, ut.grenades_per_round
    ));
    row("Enemies flashed", format!(
        "{} ({:.1} per flash, {:.1}s total, {} long)  ·  {} flash assists",
        ut.enemies_flashed, ut.enemies_flashed_per_flash, ut.enemy_blind_seconds, ut.enemies_flashed_long, ut.flash_assists
    ));
    row("Team / self flashes", format!("{} ({:.1}s)  /  {}", ut.teammates_flashed, ut.team_blind_seconds, ut.self_flashes));
    row("Grenade damage", format!("{} HE  ·  {} fire", ut.he_damage, ut.fire_damage));
    row("Unused at death", format!("${} total  (${:.0} per death)", ut.unused_utility_value, ut.unused_utility_per_death));

    section("Deaths & impact");
    row("K / D / A", format!("{} / {} / {}  ·  ADR {:.1}  ·  KAST {:.0}%", s.kills, s.deaths, s.assists, s.adr, s.kast));
    row("Opening duels", format!("{} won, {} lost", s.opening_kills, s.opening_deaths));
    row("Deaths traded", format!("{}/{} ({:.0}%)", de.traded, de.deaths, de.traded_pct));
    row("Died blind / reloading", format!("{} / {}", de.while_blind, de.while_reloading));
    row("Multi-kills", format!("{}×2k {}×3k {}×4k {}×5k", s.multikill_2k, s.multikill_3k, s.multikill_4k, s.multikill_5k));
    row("Clutches", format!("{}/{} won", s.clutches_won, s.clutches_played));

    for (verdict, title) in [(Verdict::Improve, "What to work on"), (Verdict::Strength, "What went well")] {
        let items: Vec<_> = p.insights.iter().filter(|i| i.verdict == verdict).collect();
        if items.is_empty() {
            continue;
        }
        section(title);
        for i in items {
            println!("  • [{:?}] {}", i.area, i.message);
        }
    }
    println!();
}

pub fn section(title: &str) {
    println!("\n{title}");
}

pub fn row(label: &str, value: String) {
    println!("  {label:<24} {value}");
}

pub fn truncate(s: &str, n: usize) -> String {
    if s.chars().count() <= n {
        s.to_string()
    } else {
        s.chars().take(n - 1).chain(std::iter::once('…')).collect()
    }
}

