//! Bring the match history up to date in one go, as the desktop app's Sync
//! button does: download your new matchmaking demos (like `cs2a fetch`),
//! analyze them, then attach any Leetify stats that are ready.

use std::path::Path;

use anyhow::{Result, bail};
use cs2_analysis::MatchReport;
use cs2_store::{MatchMeta, Saved, Store};

use crate::{leetify, local};

/// Where a sync is, for showing progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Asking Steam for new matches and downloading their demos.
    Steam,
    /// Analyzing downloaded demo `done + 1` of `total`.
    Analyzing { done: usize, total: usize },
    Leetify,
}

#[derive(Debug, Default)]
pub struct Synced {
    /// Steam was skipped because CS2 is running (see [`run`]).
    pub cs2_running: bool,
    /// New matches saved.
    pub added: usize,
    /// Demos that couldn't be downloaded (retried next time) or analyzed.
    pub failed: Vec<String>,
    /// `None` without a Leetify API key.
    pub leetify: Option<Result<leetify::Synced>>,
}

/// Save an analyzed demo, keyed by a hash of its contents.
pub fn save(store: &mut Store, demo: &Path, report: &MatchReport) -> Result<Saved> {
    let hash = cs2_store::demo_hash(demo)?;
    store.save(&hash, &demo.canonicalize()?, report, &MatchMeta::default())
}

/// Download, analyze and save new matches, then sync Leetify. Never asks for
/// a password: when Steam wants one, the error says to log in from a terminal.
///
/// Fetching logs the account into CS2 for a moment, which can disconnect a
/// running game from its match, so while CS2 runs only Leetify is synced.
pub fn run(db: &Path, maps_dir: &Path, progress: impl Fn(Step)) -> Result<Synced> {
    let me = local::local_steamid().and_then(|id| id.parse::<u64>().ok());
    let cs2_running = local::cs2_running();
    let fetched = if cs2_running {
        Default::default()
    } else {
        let paths = local::fetch_paths()?;
        let known = Store::open(db)?.valve_match_ids()?;
        progress(Step::Steam);
        let no_password = || -> Result<String> {
            bail!("Steam wants you to log in again: run `cs2a fetch` in a terminal once")
        };
        cs2_fetch::run(&paths, me, None, &known, no_password)?
    };

    let mut store = Store::open(db)?;
    let mut synced = Synced {
        cs2_running,
        failed: fetched.failed.iter().map(|(code, reason)| format!("{code}: {reason}")).collect(),
        ..Default::default()
    };
    let total = fetched.downloaded.len();
    for (done, demo) in fetched.downloaded.iter().enumerate() {
        progress(Step::Analyzing { done, total });
        let saved = cs2_analysis::analyze(demo, Some(maps_dir)).and_then(|report| save(&mut store, demo, &report));
        match saved {
            Ok(_) => synced.added += 1,
            Err(e) => synced.failed.push(format!("{}: {e:#}", demo.display())),
        }
    }

    // Every time, not only after new matches: Leetify takes a while to process a match.
    if let (Some(client), Some(me)) = (leetify::client()?, me) {
        progress(Step::Leetify);
        synced.leetify = Some(leetify::sync(&mut store, &client, me, false));
    }
    Ok(synced)
}
