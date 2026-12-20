//! Baselines to compare a player with, shared by `prem-track-btw compare` and the
//! desktop app.

use anyhow::{Result, bail};
use cs2_store::Store;

use crate::history::{Baseline, MIN_BASELINE_PLAYERS};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    /// One player's stored matches.
    Player(u64),
    /// Everyone else in your own matches.
    Lobbies,
}

/// What to compare with.
pub struct Baselines {
    pub title: String,
    pub baseline: Baseline,
    /// With fewer player-matches the baseline is too noisy to show.
    pub min_players: usize,
}

/// The baseline for `mode`, leaving `steamid`'s own matches out of it.
pub fn baselines(store: &Store, steamid: u64, mode: Mode) -> Result<Baselines> {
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
            Baselines { title: name, baseline, min_players: 1 }
        }
        Mode::Lobbies => {
            let g = store.lobby_reports(steamid)?;
            Baselines {
                title: "the other players in your matches".into(),
                baseline: Baseline { label: "Your lobbies".into(), matches: g.matches, reports: g.reports },
                min_players: MIN_BASELINE_PLAYERS,
            }
        }
    })
}
