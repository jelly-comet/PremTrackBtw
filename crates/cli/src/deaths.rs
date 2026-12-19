//! A player's deaths in one match, in words: where, to whom, and what the
//! situation was. Used by `cs2a deaths` and as the detail an AI review reads.

use std::collections::HashMap;

use anyhow::{Context, Result, bail};
use cs2_analysis::timeline::{Death, Timeline};
use cs2_store::{PlayerMatch, Store};

use crate::review::Which;

/// Game units per metre.
const UNITS_PER_METRE: f32 = 52.5;
/// Faster than this just before dying counts as running (knife-out top speed is 250).
const RUNNING_SPEED: f32 = 150.0;
/// Sightings closer together than this count as seeing each other at once.
const SAME_MOMENT_SECONDS: f32 = 0.1;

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
    let mine = store.player_matches(steamid, None)?;
    if mine.is_empty() {
        bail!("no saved matches for {steamid}; run `cs2a fetch` or `cs2a import` first");
    }
    let played = match which {
        Which::Nth(nth) => nth.checked_sub(1).and_then(|i| mine.get(i)),
        Which::Id(id) => mine.iter().find(|m| m.match_id == id),
    }
    .with_context(|| format!("no such match; you have {} saved", mine.len()))?
    .clone();
    let timeline = store.timeline(played.match_id)?.with_context(|| {
        "this match was analyzed before deaths were recorded; run `cs2a import` \
         (or `cs2a faceit import` for FACEIT demos) to analyze your demos again"
    })?;
    let names = store
        .stored_match(played.match_id)?
        .map(|m| m.players.into_iter().map(|p| (p.report.steamid, p.report.name)).collect())
        .unwrap_or_default();
    Ok(MatchDeaths { played, timeline, names })
}

pub fn metres(units: f32) -> f32 {
    units / UNITS_PER_METRE
}

/// `0:42` for seconds into the round.
pub fn clock(seconds: f32) -> String {
    let s = seconds.round() as i32;
    format!("{}:{:02}", s / 60, s % 60)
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
    }
    if deaths.is_empty() {
        println!("You didn't die in this match.");
    }
}
