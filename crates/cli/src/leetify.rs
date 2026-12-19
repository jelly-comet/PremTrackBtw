//! `cs2a leetify sync`: attach Leetify's per-player stats to stored matches.

use std::time::Duration;

use anyhow::{Result, bail};
use cs2_fetch::leetify::{Leetify, LeetifyMatch};
use cs2_store::{MatchKey, Store};

use crate::local;

/// Leetify's finish time and Valve's match time agree to the second; allow
/// for other sources being off by a while.
const TIME_TOLERANCE_S: i64 = 45 * 60;

pub fn client() -> Result<Option<Leetify>> {
    let config = local::fetch_paths()?.config;
    Ok(cs2_fetch::config::leetify_api_key(&config)?.map(Leetify::new))
}

pub fn require_client() -> Result<Leetify> {
    match client()? {
        Some(c) => Ok(c),
        None => bail!(
            "no Leetify API key. Create one at https://leetify.com/app/developer and add \
             `leetify_api_key = \"…\"` to {}",
            local::fetch_paths()?.config.display()
        ),
    }
}

/// The stored match a Leetify match is, if any: same map and score, close in time.
fn find<'a>(keys: &'a [MatchKey], m: &LeetifyMatch) -> Option<&'a MatchKey> {
    keys.iter()
        .filter(|k| k.map == m.map && k.scores == m.scores)
        .filter(|k| (k.played_at - m.finished_at).abs() <= TIME_TOLERANCE_S)
        .min_by_key(|k| (k.played_at - m.finished_at).abs())
}

/// What a [`sync`] did.
#[derive(Debug, Default, Clone, Copy)]
pub struct Synced {
    /// Your matches Leetify lists.
    pub listed: usize,
    /// Stored matches given Leetify's stats now, and ones that had them already.
    pub synced: usize,
    pub already: usize,
    /// Listed matches without a saved demo.
    pub missing: usize,
    /// Imported FACEIT matches given Leetify's stats now.
    pub faceit: usize,
}

impl std::fmt::Display for Synced {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "Leetify: {} of your matches listed · {} synced, {} already synced, {} without a saved demo",
            self.listed, self.synced, self.already, self.missing
        )?;
        if self.faceit > 0 {
            write!(f, "\nLeetify: {} imported FACEIT match(es) synced", self.faceit)?;
        }
        Ok(())
    }
}

pub fn sync(store: &mut Store, leetify: &Leetify, steamid: u64, force: bool) -> Result<Synced> {
    let matches = leetify.matches(steamid)?;
    let keys = store.match_keys()?;
    let (mut synced, mut already, mut missing) = (0, 0, 0);
    for m in &matches {
        let Some(key) = find(&keys, m) else {
            missing += 1;
            continue;
        };
        if !force && key.leetify_id.as_deref() == Some(m.id.as_str()) {
            already += 1;
            continue;
        }
        // The list only has your stats; the match itself has everyone's.
        std::thread::sleep(Duration::from_millis(1100)); // 60 requests a minute
        let full = match leetify.match_by_id(&m.id) {
            Ok(full) if full.players.len() > m.players.len() => full,
            Ok(_) => m.clone(),
            Err(e) => {
                eprintln!("  Leetify match {}: {e:#}; storing your stats only", m.id);
                m.clone()
            }
        };
        store.set_leetify(key.id, &m.id, &full.players)?;
        synced += 1;
        if synced % 10 == 0 {
            eprintln!("  {synced} matches synced…");
        }
    }

    // FACEIT demos imported for baselines: Leetify may have them too.
    let faceit: Vec<&MatchKey> = keys
        .iter()
        .filter(|k| k.faceit_match_id.is_some() && (force || k.leetify_id.is_none()))
        .collect();
    let mut enriched = 0;
    for key in faceit {
        std::thread::sleep(Duration::from_millis(1100)); // 60 requests a minute
        let id = key.faceit_match_id.as_deref().expect("filtered");
        match leetify.match_by_source("faceit", id) {
            Ok(m) => {
                store.set_leetify(key.id, &m.id, &m.players)?;
                enriched += 1;
            }
            // Leetify answers 404, or sometimes 500, for FACEIT matches it doesn't have.
            Err(e) if e.to_string().contains("not found") || e.to_string().contains("HTTP 5") => {}
            Err(e) => return Err(e),
        }
    }
    Ok(Synced { listed: matches.len(), synced, already, missing, faceit: enriched })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    fn key(id: i64, map: &str, played_at: i64, scores: (i32, i32)) -> MatchKey {
        MatchKey {
            id,
            map: map.into(),
            played_at,
            duration_s: 1800.0,
            scores,
            faceit_match_id: None,
            leetify_id: None,
        }
    }

    #[test]
    fn matches_by_map_score_and_time() {
        let keys = [
            key(1, "de_nuke", 1_000_000, (13, 1)),
            key(2, "de_nuke", 1_000_000 + 4 * 3600, (13, 1)),
            key(3, "de_mirage", 1_000_000, (13, 1)),
        ];
        let lm = |finished_at, map: &str, scores| LeetifyMatch {
            id: "x".into(),
            data_source: "matchmaking".into(),
            map: map.into(),
            finished_at,
            scores,
            players: HashMap::new(),
        };
        assert_eq!(find(&keys, &lm(1_000_000, "de_nuke", (13, 1))).map(|k| k.id), Some(1));
        assert_eq!(find(&keys, &lm(1_000_000 + 4 * 3600 + 60, "de_nuke", (13, 1))).map(|k| k.id), Some(2));
        assert!(find(&keys, &lm(1_000_000, "de_nuke", (13, 2))).is_none());
        assert!(find(&keys, &lm(1_000_000 + 2 * 3600, "de_nuke", (13, 1))).is_none());
    }
}
