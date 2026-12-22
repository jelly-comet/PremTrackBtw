//! A player's deaths in one match, in words: where, to whom, and what the
//! situation was. Used by `prem-track-btw deaths` and as the detail an AI review reads.

use std::collections::HashMap;

use anyhow::{Context, Result};
use cs2_analysis::angles::{Heading, Opened};
use cs2_analysis::timeline::{Death, Timeline};
#[cfg(test)]
use cs2_analysis::timeline::Grenades;
use cs2_store::{PlayerMatch, Store};

use crate::review::Which;

/// Game units per metre.
const UNITS_PER_METRE: f32 = 52.5;
/// Faster than this just before dying counts as running (knife-out top speed is 250).
const RUNNING_SPEED: f32 = 150.0;
/// Sightings closer together than this count as seeing each other at once.
const SAME_MOMENT_SECONDS: f32 = 0.1;
/// A teammate further away than this can rarely trade a death in time.
const TRADE_METRES: f32 = 20.0;
/// Going into a fight on this much health or less is fighting hurt.
const HURT_HEALTH: i32 = 50;

pub struct MatchDeaths {
    pub played: PlayerMatch,
    pub timeline: Timeline,
    /// Names of everyone in the match, by SteamID64.
    pub names: HashMap<u64, String>,
}

impl MatchDeaths {
    /// The player's own deaths, in order.
    pub fn mine(&self) -> impl Iterator<Item = &Death> {
        let me = self.played.report.steamid;
        self.timeline.deaths.iter().filter(move |d| d.victim == me)
    }

    pub fn name(&self, steamid: u64) -> &str {
        self.names.get(&steamid).map_or("someone", String::as_str)
    }
}

/// One of a player's matches with its rounds and deaths.
pub fn load(store: &Store, steamid: u64, which: Which) -> Result<MatchDeaths> {
    let (mut mine, index) = which.find(store, steamid)?;
    let played = mine.swap_remove(index);
    let timeline = store.timeline(played.match_id)?.with_context(|| {
        "this match was analyzed before deaths were recorded; run `prem-track-btw import` to analyze your demos again"
    })?;
    let names = store
        .stored_match(played.match_id)?
        .map(|m| m.players.into_iter().map(|p| (p.steamid, p.name)).collect())
        .unwrap_or_default();
    Ok(MatchDeaths { played, timeline, names })
}

pub fn metres(units: f32) -> f32 {
    units / UNITS_PER_METRE
}

/// `0:42` for seconds into the round: counting up, unlike the game's clock
/// ([`cs2_analysis::replay::Clock`]).
pub fn clock(seconds: f32) -> String {
    let s = seconds.round() as i32;
    format!("{}:{:02}", s / 60, s % 60)
}

/// The seconds into the round a [`clock`] text stands for.
pub fn parse_clock(time: &str) -> Option<f32> {
    let (m, s) = time.trim().split_once(':')?;
    Some(m.parse::<f32>().ok()? * 60.0 + s.parse::<f32>().ok()?)
}

/// "ak47, headshot, through smoke, 14 m".
pub fn how(d: &Death) -> String {
    let mut parts = vec![d.weapon.clone()];
    for (flag, word) in [
        (d.headshot, "headshot"),
        (d.through_smoke, "through smoke"),
        (d.wallbang, "through a wall"),
        (d.noscope, "no-scope"),
    ] {
        if flag {
            parts.push(word.into());
        }
    }
    if let Some(distance) = d.distance {
        parts.push(format!("{:.0} m", metres(distance)));
    }
    parts.join(", ")
}

/// "4v5, opening death, bomb planted": the round's state when it happened.
pub fn situation(d: &Death) -> String {
    let mut parts = vec![format!("{}v{}", d.alive_team, d.alive_enemies)];
    for (flag, word) in [
        (d.opening, "opening death"),
        (d.bomb_planted, "bomb planted"),
        (d.after_round_end, "after the round was decided"),
        (d.teamkill, "killed by a teammate"),
    ] {
        if flag {
            parts.push(word.into());
        }
    }
    parts.join(", ")
}

/// Who had whom in view first, from the victim's side.
pub fn sight(d: &Death) -> Option<String> {
    match (d.victim_saw_seconds, d.killer_saw_seconds) {
        (Some(you), Some(they)) if they - you > SAME_MOMENT_SECONDS => {
            Some(format!("they saw you {:.1} s before you saw them", they - you))
        }
        (Some(you), Some(they)) if you - they > SAME_MOMENT_SECONDS => {
            Some(format!("you saw them {:.1} s before they saw you", you - they))
        }
        // Peeking usually shows both players each other at once: not worth a note.
        (Some(_), Some(_)) => None,
        (None, Some(_)) => Some("you never had them in view".into()),
        (Some(_), None) => Some("you had them in view, they shot without a clear view of you".into()),
        (None, None) => None,
    }
}

/// "2 flash, smoke": the grenades the victim died holding, or `None`.
pub fn held_grenades(d: &Death) -> Option<String> {
    let g = d.grenades;
    let parts: Vec<String> = [(g.flash, "flash"), (g.smoke, "smoke"), (g.he, "HE"), (g.fire, "molotov"), (g.decoy, "decoy")]
        .into_iter()
        .filter(|(n, _)| *n > 0)
        .map(|(n, name)| if n > 1 { format!("{n} {name}") } else { name.to_string() })
        .collect();
    (!parts.is_empty()).then(|| parts.join(", "))
}

/// Everything else worth knowing about a death, each as a short phrase.
pub fn notes(d: &Death) -> Vec<String> {
    let mut out = Vec::new();
    if d.killer.is_some() && !d.teamkill {
        out.push(match d.trade_seconds {
            Some(s) if d.traded => format!("traded after {s:.1} s"),
            _ if d.traded => "traded".into(),
            _ => "not traded".into(),
        });
    }
    match d.nearest_teammate {
        Some(units) => out.push(format!("nearest teammate {:.0} m away", metres(units))),
        None if d.alive_team <= 1 => out.push("last one alive".into()),
        None => {}
    }
    out.extend(sight(d));
    if let Some(angle) = d.angle {
        if !angle.on_screen {
            out.push("they came from outside your view".into());
        } else if angle.holding() {
            out.push(format!("you held still, crosshair {:.0}° from their head as they stepped out", angle.crosshair_off));
        } else if angle.peeking {
            out.push(format!("you peeked them, crosshair {:.0}° from their head as you stepped out", angle.crosshair_off));
        } else if angle.moving == Some(Heading::Towards) {
            out.push("you were moving towards them, not across their view".into());
        }
        match angle.other_enemies {
            0 => {}
            1 => out.push("another enemy could see you too".into()),
            n => out.push(format!("{n} other enemies could see you too")),
        }
    }
    if d.blind_seconds > 0.0 {
        out.push(format!("flashed ({:.1} s of blindness left)", d.blind_seconds));
    }
    if d.reloading {
        out.push("reloading".into());
    }
    if d.speed > RUNNING_SPEED {
        out.push("running".into());
    }
    if d.health < 100 && d.health > 0 {
        out.push(format!("went in on {} hp", d.health));
    }
    if d.damage_to_killer > 0 {
        out.push(format!("had dealt them {} damage", d.damage_to_killer));
    }
    if let Some(grenades) = held_grenades(d) {
        out.push(format!("still holding {grenades}"));
    }
    out
}

/// A known way of dying, as a coach would name it, worked out from what the
/// demo recorded about the death.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Lesson {
    /// The enemy had you in view first, or you never saw them.
    CaughtOffGuard,
    /// You had them in view first and still lost the fight.
    LostAfterSeeingFirst,
    /// Standing still to hold an angle, with the crosshair somewhere else.
    HeldOffAngle,
    /// Stepping out on an enemy, with the crosshair somewhere else.
    PeekedOffAngle,
    /// Another enemy had a line to you when the fight began.
    OpenToSeveral,
    /// No teammate close enough to trade, and nobody did.
    NoTrade,
    /// Two or more players down: a fight to avoid, not take.
    Outnumbered,
    Running,
    Hurt,
    Blind,
    Reloading,
    /// A flash, HE or molotov still in hand. Smokes and decoys don't count:
    /// they are often kept for later on purpose.
    UtilityUnused,
}

impl Lesson {
    pub const ALL: [Lesson; 12] = [
        Lesson::CaughtOffGuard,
        Lesson::LostAfterSeeingFirst,
        Lesson::HeldOffAngle,
        Lesson::PeekedOffAngle,
        Lesson::OpenToSeveral,
        Lesson::NoTrade,
        Lesson::Outnumbered,
        Lesson::Running,
        Lesson::Hurt,
        Lesson::Blind,
        Lesson::Reloading,
        Lesson::UtilityUnused,
    ];

    /// Whether it is read from [`Death::angle`], which only matches saved
    /// with angles can show ([`crate::habits::Played::has_angles`]).
    pub fn needs_angle(self) -> bool {
        matches!(self, Lesson::HeldOffAngle | Lesson::PeekedOffAngle | Lesson::OpenToSeveral)
    }

    /// The name goals are saved under.
    pub fn key(self) -> &'static str {
        match self {
            Lesson::CaughtOffGuard => "caught_off_guard",
            Lesson::LostAfterSeeingFirst => "lost_after_seeing_first",
            Lesson::HeldOffAngle => "held_off_angle",
            Lesson::PeekedOffAngle => "peeked_off_angle",
            Lesson::OpenToSeveral => "open_to_several",
            Lesson::NoTrade => "no_trade",
            Lesson::Outnumbered => "outnumbered",
            Lesson::Running => "running",
            Lesson::Hurt => "hurt",
            Lesson::Blind => "blind",
            Lesson::Reloading => "reloading",
            Lesson::UtilityUnused => "utility_unused",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Lesson::CaughtOffGuard => "caught by an enemy who saw you first",
            Lesson::LostAfterSeeingFirst => "saw the enemy first and still lost the fight",
            Lesson::HeldOffAngle => "held an angle with the crosshair off it",
            Lesson::PeekedOffAngle => "peeked with the crosshair not on them",
            Lesson::OpenToSeveral => "in view of two or more enemies at once",
            Lesson::NoTrade => "no teammate close enough to trade you",
            Lesson::Outnumbered => "took a fight two or more players down",
            Lesson::Running => "shot while running",
            Lesson::Hurt => "took the fight already hurt",
            Lesson::Blind => "died while flashed",
            Lesson::Reloading => "died while reloading",
            Lesson::UtilityUnused => "died with a flash, HE or molotov unused",
        }
    }
}

/// What a death teaches. Deaths that cost nothing (after the round was
/// decided), to a teammate, or without a killer teach nothing.
pub fn lessons(d: &Death) -> Vec<Lesson> {
    if d.after_round_end || d.teamkill || d.killer.is_none() {
        return Vec::new();
    }
    let blind_shot = d.through_smoke || d.wallbang;
    let caught = match (d.victim_saw_seconds, d.killer_saw_seconds) {
        (Some(you), Some(they)) => they - you > SAME_MOMENT_SECONDS,
        (None, Some(_)) => !blind_shot,
        _ => false,
    };
    let saw_first = match (d.victim_saw_seconds, d.killer_saw_seconds) {
        (Some(you), Some(they)) => you - they > SAME_MOMENT_SECONDS,
        (Some(_), None) => true,
        _ => false,
    };
    let off_angle = d.angle.filter(Opened::off_angle);
    let g = d.grenades;
    [
        (caught, Lesson::CaughtOffGuard),
        (saw_first, Lesson::LostAfterSeeingFirst),
        (off_angle.is_some_and(|a| a.holding()), Lesson::HeldOffAngle),
        (off_angle.is_some_and(|a| a.peeking), Lesson::PeekedOffAngle),
        (d.angle.is_some_and(|a| a.exposed()), Lesson::OpenToSeveral),
        (!d.traded && d.nearest_teammate.is_some_and(|u| metres(u) > TRADE_METRES), Lesson::NoTrade),
        (d.alive_enemies >= d.alive_team + 2, Lesson::Outnumbered),
        (d.speed > RUNNING_SPEED, Lesson::Running),
        (d.health > 0 && d.health <= HURT_HEALTH, Lesson::Hurt),
        (d.blind_seconds > 0.0, Lesson::Blind),
        (d.reloading, Lesson::Reloading),
        (g.flash + g.he + g.fire > 0, Lesson::UtilityUnused),
    ]
    .into_iter()
    .filter_map(|(applies, lesson)| applies.then_some(lesson))
    .collect()
}

pub fn print(m: &MatchDeaths) {
    let p = &m.played;
    let deaths: Vec<&Death> = m.mine().collect();
    println!(
        "{} · {} · {} · {}-{} · {} deaths\n",
        p.report.name,
        crate::history::date(p.played_at),
        p.map,
        p.report.rounds_won,
        p.report.rounds_lost,
        deaths.len()
    );
    for d in &deaths {
        let place = d.place.as_deref().unwrap_or("unknown place");
        println!("Round {:>2}  {}  {:<2}  {place}  ({})", d.round, clock(d.seconds), d.victim_side, situation(d));
        match d.killer {
            Some(killer) => {
                let from = d.killer_place.as_deref().map(|p| format!(" from {p}")).unwrap_or_default();
                println!("    by {}{from}: {}", m.name(killer), how(d));
            }
            None => println!("    by {}", d.weapon),
        }
        println!("    {}", notes(d).join(" · "));
        let lessons: Vec<&str> = lessons(d).into_iter().map(Lesson::label).collect();
        if !lessons.is_empty() {
            println!("    → {}", lessons.join(" · "));
        }
    }
    if deaths.is_empty() {
        println!("You didn't die in this match.");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn death() -> Death {
        Death {
            killer: Some(2),
            health: 100,
            alive_team: 5,
            alive_enemies: 5,
            nearest_teammate: Some(5.0 * 52.5),
            victim_saw_seconds: Some(1.0),
            killer_saw_seconds: Some(1.0),
            ..Default::default()
        }
    }

    #[test]
    fn clocks_read_as_minutes_and_seconds() {
        assert_eq!(parse_clock("0:25"), Some(25.0));
        assert_eq!(parse_clock("1:05"), Some(65.0));
        assert_eq!(parse_clock("25"), None);
    }

    #[test]
    fn an_even_fight_teaches_nothing() {
        assert!(lessons(&death()).is_empty());
    }

    #[test]
    fn names_who_saw_whom_first() {
        let caught = Death { killer_saw_seconds: Some(1.5), ..death() };
        assert_eq!(lessons(&caught), [Lesson::CaughtOffGuard]);
        let never = Death { victim_saw_seconds: None, ..death() };
        assert_eq!(lessons(&never), [Lesson::CaughtOffGuard]);
        // Shot through a smoke you couldn't see through is not being caught out.
        let smoke = Death { victim_saw_seconds: None, through_smoke: true, ..death() };
        assert!(lessons(&smoke).is_empty());
        let lost = Death { victim_saw_seconds: Some(1.5), ..death() };
        assert_eq!(lessons(&lost), [Lesson::LostAfterSeeingFirst]);
    }

    #[test]
    fn a_far_teammate_is_no_trade_unless_they_traded() {
        let alone = Death { nearest_teammate: Some(30.0 * 52.5), ..death() };
        assert_eq!(lessons(&alone), [Lesson::NoTrade]);
        assert!(lessons(&Death { traded: true, ..alone }).is_empty());
    }

    #[test]
    fn only_deaths_that_cost_something_teach() {
        let running = Death { speed: 240.0, ..death() };
        assert_eq!(lessons(&running), [Lesson::Running]);
        assert!(lessons(&Death { after_round_end: true, ..running.clone() }).is_empty());
        assert!(lessons(&Death { killer: None, ..running }).is_empty());
    }

    #[test]
    fn an_angle_is_held_only_with_the_crosshair_on_it() {
        let on = Opened { crosshair_off: 3.0, on_screen: true, ..Default::default() };
        let with = |angle| Death { angle: Some(angle), ..death() };
        assert!(lessons(&with(on)).is_empty());
        let off = Opened { crosshair_off: 25.0, ..on };
        assert_eq!(lessons(&with(off)), [Lesson::HeldOffAngle]);
        assert!(notes(&with(off)).iter().any(|n| n.contains("crosshair 25°")));
        let peek = Opened { peeking: true, moving: Some(Heading::Across), ..off };
        assert_eq!(lessons(&with(peek)), [Lesson::PeekedOffAngle]);
        assert!(lessons(&with(Opened { crosshair_off: 3.0, ..peek })).is_empty());
        let walked_in = with(Opened { peeking: false, moving: Some(Heading::Towards), ..peek });
        assert!(lessons(&walked_in).is_empty(), "neither held nor peeked");
        assert!(notes(&walked_in).contains(&"you were moving towards them, not across their view".to_string()));
        // Behind you is another mistake than a crosshair off the angle.
        let behind = with(Opened { crosshair_off: 150.0, on_screen: false, ..on });
        assert!(lessons(&behind).is_empty());
        assert!(notes(&behind).contains(&"they came from outside your view".to_string()));
        assert_eq!(lessons(&with(Opened { other_enemies: 1, ..on })), [Lesson::OpenToSeveral]);
    }

    #[test]
    fn one_player_down_is_not_outnumbered() {
        assert!(lessons(&Death { alive_team: 4, ..death() }).is_empty());
        assert_eq!(lessons(&Death { alive_team: 3, ..death() }), [Lesson::Outnumbered]);
    }

    #[test]
    fn smokes_kept_for_later_are_not_unused_utility() {
        let smoke = Death { grenades: Grenades { smoke: 1, ..Default::default() }, ..death() };
        assert!(lessons(&smoke).is_empty());
        let flash = Death { grenades: Grenades { flash: 1, ..Default::default() }, ..death() };
        assert_eq!(lessons(&flash), [Lesson::UtilityUnused]);
    }
}
