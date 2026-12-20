//! Bring the match history up to date in one go, as the desktop app's Sync
//! button does: download your new matchmaking demos (like `prem-track-btw fetch`),
//! and analyze them.

use std::path::{Path, PathBuf};

use anyhow::{Result, bail};
use cs2_analysis::MatchReport;
use cs2_store::{Saved, Store};

use crate::local;

/// Where a sync is, for showing progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Asking Steam for new matches and downloading their demos.
    Steam,
    /// Analyzing downloaded demos: `done` of `total` so far.
    Analyzing { done: usize, total: usize },
    /// Analyzing saved matches again after an update changed the analysis:
    /// `done` of `total` so far.
    Updating { done: usize, total: usize },
}

#[derive(Debug, Default)]
pub struct Synced {
    /// Steam was skipped because CS2 is running (see [`run`]).
    pub cs2_running: bool,
    /// New matches saved.
    pub added: usize,
    /// Those of them that are of other modes than Premier, which the app
    /// leaves out.
    pub added_other_modes: usize,
    /// Saved matches analyzed again with a newer analysis.
    pub updated: usize,
    /// Saved matches left for the next sync: analyzing them all again is
    /// heavy work, which waits while CS2 is running.
    pub waiting: usize,
    /// Demos that couldn't be downloaded (retried next time) or analyzed.
    pub failed: Vec<String>,
    /// Why Steam couldn't be asked for new matches. The rest of the sync
    /// still ran: demos already downloaded and saved matches were analyzed.
    pub fetch_error: Option<String>,
}

/// A demo that wasn't saved.
struct Failed<'a> {
    demo: &'a Path,
    reason: String,
    /// The analysis couldn't read the demo, which trying again won't change.
    /// Otherwise saving it failed.
    unreadable: bool,
}

impl std::fmt::Display for Failed<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}: {}", self.demo.display(), self.reason)
    }
}

/// Save an analyzed demo, keyed by a hash of its contents.
pub fn save(store: &mut Store, demo: &Path, report: &MatchReport) -> Result<Saved> {
    let hash = cs2_store::demo_hash(demo)?;
    store.save(&hash, &demo.canonicalize()?, report)
}

/// The demos to analyze: the ones just downloaded, and any downloaded
/// earlier that never made it into the database (the app was closed, or
/// analysis failed that time).
fn unsaved_demos(store: &Store, downloaded: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    let dir = local::fetched_demos_dir()?;
    let mut demos = downloaded;
    if dir.is_dir() {
        let saved = store.demo_paths()?;
        for demo in local::find_demos(std::slice::from_ref(&dir))? {
            let is_saved = demo.canonicalize().is_ok_and(|p| saved.contains(p.to_string_lossy().as_ref()));
            // The same demo may be saved from another folder: its contents decide.
            if !is_saved && !demos.contains(&demo) && store.analysis_version(&cs2_store::demo_hash(&demo)?)?.is_none() {
                demos.push(demo);
            }
        }
    }
    Ok(demos)
}

/// The demos of saved matches that an older version of the analysis wrote,
/// where they are still there.
fn outdated_demos(store: &Store) -> Result<Vec<PathBuf>> {
    Ok(store.outdated()?.into_iter().map(PathBuf::from).filter(|demo| demo.exists()).collect())
}

/// Analyze again every saved match that an older version of the analysis
/// wrote and whose demo is still there. A match keeps its ID and reviews.
/// Returns how many were updated, and what failed.
pub fn update(store: &mut Store, maps_dir: &Path, progress: impl Fn(usize, usize)) -> Result<(usize, Vec<String>)> {
    let demos = outdated_demos(store)?;
    let Analyzed { saved: updated, failed, .. } = analyze_all(store, &demos, maps_dir, progress)?;
    // A match that is still outdated now would be read again at every sync
    // and end the same way: its demo can't be analyzed, or the file has
    // become another match's demo. Only a failed save is worth another try.
    let unsaved = |demo: &Path| failed.iter().any(|f| f.demo == demo && !f.unreadable);
    for demo in demos.iter().filter(|demo| !unsaved(demo)) {
        store.mark_unreadable(&demo.to_string_lossy())?;
    }
    Ok((updated, failed.iter().map(Failed::to_string).collect()))
}

/// What [`analyze_all`] did.
#[derive(Default)]
struct Analyzed<'a> {
    saved: usize,
    /// Saved matches of other modes than Premier.
    other_modes: usize,
    failed: Vec<Failed<'a>>,
}

/// Analyze demos a few at a time and save them.
fn analyze_all<'a>(
    store: &mut Store,
    demos: &'a [PathBuf],
    maps_dir: &Path,
    progress: impl Fn(usize, usize),
) -> Result<Analyzed<'a>> {
    use std::sync::atomic::{AtomicUsize, Ordering};
    let total = demos.len();
    let mut analyzed = Analyzed::default();
    if total == 0 {
        return Ok(analyzed);
    }
    progress(0, total);
    // Analysis already uses a few threads per demo and holds the map's mesh.
    let workers = std::thread::available_parallelism().map_or(1, |n| n.get() / 4).clamp(1, 3);
    let next = AtomicUsize::new(0);
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::scope(|scope| -> Result<()> {
        for _ in 0..workers {
            let (send, next) = (send.clone(), &next);
            scope.spawn(move || {
                while let Some(demo) = demos.get(next.fetch_add(1, Ordering::Relaxed)) {
                    if send.send((demo, cs2_analysis::analyze(demo, Some(maps_dir)))).is_err() {
                        break;
                    }
                }
            });
        }
        drop(send);
        // The database is written from this thread only.
        for (done, (demo, report)) in receive.into_iter().enumerate() {
            let unreadable = report.is_err();
            match report.and_then(|report| save(store, demo, &report).map(|_| cs2_store::other_mode(&report))) {
                Ok(other_mode) => {
                    analyzed.saved += 1;
                    analyzed.other_modes += usize::from(other_mode);
                }
                Err(e) => analyzed.failed.push(Failed { demo, reason: format!("{e:#}"), unreadable }),
            }
            progress(done + 1, total);
        }
        Ok(())
    })?;
    Ok(analyzed)
}

/// Download, analyze and save new matches, then bring saved matches up to
/// date with the analysis. Never asks for a password: when Steam wants one,
/// the error says to log in from a terminal.
///
/// Fetching logs the account into CS2 for a moment, which can disconnect a
/// running game from its match, so while CS2 runs nothing is fetched. Saved
/// matches aren't analyzed again then either: that takes every core for
/// minutes, and [`Synced::waiting`] says how many are left. When
/// fetching fails (no `fetch.toml`, no network, an expired login), the rest
/// still runs and [`Synced::fetch_error`] says why.
pub fn run(db: &Path, maps_dir: &Path, progress: impl Fn(Step)) -> Result<Synced> {
    let me = local::local_steamid().and_then(|id| id.parse::<u64>().ok());
    let cs2_running = local::cs2_running();
    let (fetched, fetch_error) = if cs2_running {
        (cs2_fetch::Outcome::default(), None)
    } else {
        let known = Store::open(db)?.valve_match_ids()?;
        progress(Step::Steam);
        let fetch = || {
            let no_password = || -> Result<String> {
                bail!("Steam wants you to log in again under Preferences → Steam (log out there first if it still shows a login)")
            };
            cs2_fetch::run(&local::fetch_paths()?, me, None, &known, no_password)
        };
        match fetch() {
            Ok(fetched) => (fetched, None),
            Err(e) => (cs2_fetch::Outcome::default(), Some(format!("{e:#}"))),
        }
    };

    let mut store = Store::open(db)?;
    let mut synced = Synced {
        cs2_running,
        failed: fetched.failed.iter().map(|(code, reason)| format!("{code}: {reason}")).collect(),
        fetch_error,
        ..Default::default()
    };
    let demos = unsaved_demos(&store, fetched.downloaded)?;
    let added = analyze_all(&mut store, &demos, maps_dir, |done, total| progress(Step::Analyzing { done, total }))?;
    synced.added = added.saved;
    synced.added_other_modes = added.other_modes;
    synced.failed.extend(added.failed.iter().map(Failed::to_string));

    if cs2_running {
        synced.waiting = outdated_demos(&store)?.len();
    } else {
        let (updated, failed) = update(&mut store, maps_dir, |done, total| progress(Step::Updating { done, total }))?;
        synced.updated = updated;
        synced.failed.extend(failed);
    }
    Ok(synced)
}
