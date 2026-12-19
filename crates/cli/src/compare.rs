//! Baselines to compare a player with, shared by `cs2a compare` and the
//! desktop app.

use anyhow::{Result, bail};
use cs2_store::{Group, Store};

use crate::history::{Baseline, MIN_BASELINE_PLAYERS};

/// Level-10 Elo bands: label, lowest and highest Elo.
pub const ELO_BANDS: [(&str, u32, Option<u32>); 4] = [
    ("2.0k", 2001, Some(2299)),
    ("2.5k", 2300, Some(2649)),
    ("2.8k", 2650, Some(2999)),
    ("3.2k+", 3000, None),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// Every FACEIT level with data, or just one.
    Levels(Option<u8>),
    /// Level-10 Elo bands.
    Elo,
    /// One player's stored matches.
    Player(u64),
    /// Everyone else in your own matches.
    Lobbies,
}

/// What to compare with.
pub struct Baselines {
    pub title: String,
    pub groups: Vec<Baseline>,
    /// Groups with fewer player-matches are too noisy to show.
    pub min_players: usize,
}

/// Baselines for `mode`, leaving `steamid`'s own matches out of them.
pub fn baselines(store: &Store, steamid: u64, mode: Mode) -> Result<Baselines> {
    let group = |label: String, group: Group| -> Result<Baseline> {
        let g = store.group_reports(group, Some(steamid))?;
        Ok(Baseline { label, matches: g.matches, reports: g.reports })
    };
    Ok(match mode {
        Mode::Player(other) => {
            let theirs = store.player_matches(other, None)?;
            let Some(first) = theirs.first() else { bail!("no saved matches for {other}") };
            let name = first.report.name.clone();
            let baseline = Baseline {
                label: name.clone(),
                matches: theirs.len() as i64,
                reports: theirs.into_iter().map(|m| m.report).collect(),
            };
            Baselines { title: name, groups: vec![baseline], min_players: 1 }
        }
        Mode::Lobbies => Baselines {
            title: "the other players in your matches".into(),
            groups: vec![group("Your lobbies".into(), Group::Lobbies(steamid))?],
            min_players: MIN_BASELINE_PLAYERS,
        },
        Mode::Elo => Baselines {
            title: "level-10 FACEIT players by Elo".into(),
            groups: ELO_BANDS
                .into_iter()
                .map(|(label, min, max)| group(label.into(), Group::Elo { min, max }))
                .collect::<Result<_>>()?,
            min_players: MIN_BASELINE_PLAYERS,
        },
        Mode::Levels(level) => Baselines {
            title: "FACEIT players by level".into(),
            groups: store
                .level_samples()?
                .into_iter()
                .filter(|s| level.is_none_or(|l| l == s.level))
                .map(|s| group(format!("L{}", s.level), Group::Level(s.level)))
                .collect::<Result<_>>()?,
            min_players: MIN_BASELINE_PLAYERS,
        },
    })
}
