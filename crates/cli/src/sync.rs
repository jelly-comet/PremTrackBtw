//! Bring the match history up to date in one go, as the desktop app's Sync
//! button does: download your new matchmaking demos (like `prem-track-btw fetch`)
//! and new map data (like `prem-track-btw maps update`), and analyze them.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cs2_analysis::MatchReport;
use cs2_store::{Saved, Store};

use crate::{local, maps};

/// Where a sync is, for showing progress.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Step {
    /// Asking Steam for new matches.
    Steam,
    /// Downloading the demos of new matches: `done` of `total` so far.
    Demos { done: usize, total: usize },
    /// Downloading the data of new and changed maps: `done` of `total` files
    /// so far.
    Maps { done: usize, total: usize },
    /// Analyzing downloaded demos: `done` of `total` so far.
    Analyzing { done: usize, total: usize },
    /// Analyzing saved matches again after an update changed the analysis:
    /// `done` of `total` so far.
    Updating { done: usize, total: usize },
}

#[derive(Debug, Default)]
pub struct Synced {
    /// Steam was skipped because CS2 is running on the account that would
    /// log in (see [`run`]).
    pub fetch_skipped: bool,
    /// New matches saved.
    pub added: usize,
    /// Those of them that are of other modes than Premier, which the app
    /// leaves out.
    pub added_other_modes: usize,
    /// New matches analyzed without the data of their map, which waits while
    /// CS2 is running: the next sync gets it and analyzes them again.
    pub without_map: usize,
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
    /// Why a first sync couldn't get the recent matches, and what happens next.
    pub recent_error: Option<String>,
    /// Maps with new data, as demos name them.
    pub maps: Vec<String>,
    /// Why there is no new map data, unless that is a missing network and
    /// [`Synced::fetch_error`] is there to say so. The next sync tries again.
    pub maps_error: Option<String>,
}

impl Synced {
    /// Whether Steam was asked for new matches and gave what there was. Some
    /// that failed don't change that, unless no match was added at all.
    pub fn fetched(&self) -> bool {
        let missed = self.recent_error.is_some() || !self.failed.is_empty();
        !self.fetch_skipped && self.fetch_error.is_none() && (self.added > 0 || !missed)
    }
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

/// Save an analyzed demo, keyed by a hash of its contents. `dunce` keeps the
/// `\\?\` that few Windows programs can read out of the saved path.
pub fn save(store: &mut Store, demo: &Path, report: &MatchReport) -> Result<Saved> {
    let hash = cs2_store::demo_hash(demo)?;
    store.save(&hash, &dunce::canonicalize(demo)?, report)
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
            // The same demo may be saved from another folder: its contents decide.
            if !is_saved(&demo, &saved) && !demos.contains(&demo) && store.analysis_version(&cs2_store::demo_hash(&demo)?)?.is_none() {
                demos.push(demo);
            }
        }
    }
    Ok(demos)
}

/// Whether `demo` is the file a saved match was analyzed from, going by the
/// paths matches were saved from (`saved`, from [`Store::demo_paths`]).
fn is_saved(demo: &Path, saved: &HashSet<String>) -> bool {
    dunce::canonicalize(demo).is_ok_and(|p| saved.contains(p.to_string_lossy().as_ref()))
}

/// The demos in a download folder, by whether their matches are saved.
#[derive(Debug, Default, PartialEq)]
pub struct Downloaded {
    /// Demos whose matches are saved, with their sizes: they can go, and
    /// the matches stay without them.
    pub analyzed: Vec<(PathBuf, u64)>,
    /// How many aren't analyzed yet: they are kept for the next sync.
    pub unanalyzed: usize,
}

impl Downloaded {
    /// The demos in `dir`, at any depth, with the matches in `store`.
    pub fn find(dir: &Path, store: &Store) -> Result<Downloaded> {
        let saved = store.demo_paths()?;
        Self::find_with(dir, &saved, |demo| Ok(store.analysis_version(&cs2_store::demo_hash(demo)?)?.is_some()))
    }

    /// The demos in `dir`, at any depth; `saved` as for [`is_saved`]. A demo
    /// saved from another folder counts as analyzed too, as a sync has it:
    /// `known` tells by its contents.
    pub fn find_with(dir: &Path, saved: &HashSet<String>, known: impl Fn(&Path) -> Result<bool>) -> Result<Downloaded> {
        let mut found = Downloaded::default();
        if !dir.is_dir() {
            return Ok(found);
        }
        for demo in local::find_demos(&[dir.to_path_buf()])? {
            if is_saved(&demo, saved) || known(&demo)? {
                let size = demo.metadata().map_or(0, |m| m.len());
                found.analyzed.push((demo, size));
            } else {
                found.unanalyzed += 1;
            }
        }
        Ok(found)
    }

    /// The analyzed demos' size in bytes.
    pub fn analyzed_size(&self) -> u64 {
        self.analyzed.iter().map(|(_, size)| size).sum()
    }
}

/// Delete `demos` (from [`Downloaded::analyzed`]), each with its `.dem.info`
/// file; one that is gone already is skipped. Returns how many demos were
/// deleted and the bytes freed.
pub fn remove_demos(demos: &[(PathBuf, u64)]) -> Result<(usize, u64)> {
    let (mut count, mut bytes) = (0, 0);
    for (demo, size) in demos {
        match std::fs::remove_file(demo) {
            Ok(()) => (count, bytes) = (count + 1, bytes + size),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e).with_context(|| format!("deleting {}", demo.display())),
        }
        // The match info is of no use without its demo.
        let info = cs2_fetch::download::info_path(demo);
        let info_size = info.metadata().map_or(0, |m| m.len());
        if std::fs::remove_file(&info).is_ok() {
            bytes += info_size;
        }
    }
    Ok((count, bytes))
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
    /// Saved matches there was no map mesh for.
    without_map: usize,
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
    // Analysis already splits a demo over the cores and holds the map's mesh.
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
            match report.and_then(|report| save(store, demo, &report).map(|_| (cs2_store::other_mode(&report), report.line_of_sight))) {
                Ok((other_mode, line_of_sight)) => {
                    analyzed.saved += 1;
                    analyzed.other_modes += usize::from(other_mode);
                    analyzed.without_map += usize::from(!line_of_sight);
                }
                Err(e) => analyzed.failed.push(Failed { demo, reason: format!("{e:#}"), unreadable }),
            }
            progress(done + 1, total);
        }
        Ok(())
    })?;
    Ok(analyzed)
}

/// Bring the map data in `maps_dir` up to date (see [`maps::update`]). Saved
/// matches on maps that are new in it are analyzed again by the next
/// [`update`]: they were analyzed without knowing who saw whom. Returns the
/// maps with new data, and how many matches those are.
pub fn update_maps(
    store: &Store,
    maps_dir: &Path,
    force: bool,
    progress: impl Fn(usize, usize),
) -> Result<(Vec<String>, usize)> {
    let mut matches = 0;
    // Before the map is there: closing the app halfway loses none of them.
    let adding = |map: &str| {
        matches += store.outdate_without_sight(map)?;
        Ok(())
    };
    let maps = maps::update(maps_dir, force, adding, progress)?;
    Ok((maps, matches))
}

/// Download the demos of matches that aren't in `known`, the Valve match IDs
/// of the saved ones.
fn fetch(me: Option<u64>, known: &HashSet<u64>, progress: impl Fn(usize, usize)) -> Result<cs2_fetch::Outcome> {
    let no_password = || -> Result<String> {
        bail!("Steam wants you to log in again under Preferences → Steam (log out there first if it still shows a login)")
    };
    cs2_fetch::run(&local::fetch_paths()?, me, None, known, true, no_password, progress)
}

/// Download, analyze and save new matches, then bring saved matches up to
/// date with the analysis. Never asks for a password: when Steam wants one,
/// the error says to log in from a terminal.
///
/// Fetching logs the account into CS2 for a moment, which can disconnect a
/// running game from its match, so while CS2 runs nothing is fetched, unless
/// a second account logs in ([`local::login_is_second_account`]). Saved
/// matches aren't analyzed again while it runs, whichever account it is: that
/// takes every core for minutes, and [`Synced::waiting`] says how many are
/// left. The map data waits too, and [`Synced::without_map`] says how many new
/// matches miss it. When
/// fetching fails (no `fetch.toml`, no network, an expired login), the rest
/// still runs and [`Synced::fetch_error`] says why. The same goes for map
/// data, which comes before the analysis that needs it and is checked once
/// a day at most ([`maps::checked_lately`]).
pub fn run(db: &Path, maps_dir: &Path, progress: impl Fn(Step)) -> Result<Synced> {
    let me = local::my_steamid();
    let playing = local::cs2_running();
    let fetch_skipped = playing && !local::login_is_second_account(me);
    let (fetched, fetch_error) = if fetch_skipped {
        (cs2_fetch::Outcome::default(), None)
    } else {
        let known = Store::open(db)?.valve_match_ids()?;
        progress(Step::Steam);
        match fetch(me, &known, |done, total| progress(Step::Demos { done, total })) {
            Ok(fetched) => (fetched, None),
            Err(e) => (cs2_fetch::Outcome::default(), Some(format!("{e:#}"))),
        }
    };

    let mut store = Store::open(db)?;
    let mut synced = Synced {
        fetch_skipped,
        failed: fetched.failed.iter().map(|(code, reason)| format!("{code}: {reason}")).collect(),
        fetch_error,
        recent_error: fetched.recent_error,
        ..Default::default()
    };
    let maps_due = !maps::checked_lately(maps_dir);
    if maps_due && !playing {
        match update_maps(&store, maps_dir, false, |done, total| progress(Step::Maps { done, total })) {
            Ok((maps, _)) => synced.maps = maps,
            // Offline, once is enough to say so. Any other reason is said
            // even when fetching failed too: that may be for good, as
            // without a `fetch.toml`.
            Err(e) if synced.fetch_error.is_some() && maps::unreachable(&e) => {}
            Err(e) => synced.maps_error = Some(format!("{e:#}")),
        }
    }
    let demos = unsaved_demos(&store, fetched.downloaded)?;
    let added = analyze_all(&mut store, &demos, maps_dir, |done, total| progress(Step::Analyzing { done, total }))?;
    synced.added = added.saved;
    synced.added_other_modes = added.other_modes;
    if maps_due && playing {
        synced.without_map = added.without_map;
    }
    synced.failed.extend(added.failed.iter().map(Failed::to_string));

    if playing {
        synced.waiting = outdated_demos(&store)?.len();
    } else {
        let (updated, failed) = update(&mut store, maps_dir, |done, total| progress(Step::Updating { done, total }))?;
        synced.updated = updated;
        synced.failed.extend(failed);
    }
    Ok(synced)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_sync_that_only_failed_fetched_nothing() {
        assert!(Synced::default().fetched(), "no new matches");
        let failed = |added| Synced { added, failed: vec!["CSGO-x: no answer".into()], ..Default::default() };
        assert!(!failed(0).fetched());
        assert!(failed(1).fetched());
        assert!(!Synced { recent_error: Some("no answer".into()), ..Default::default() }.fetched());
        assert!(!Synced { fetch_error: Some("no network".into()), added: 1, ..Default::default() }.fetched());
        assert!(!Synced { fetch_skipped: true, ..Default::default() }.fetched());
    }

    #[test]
    fn only_analyzed_demos_can_go() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-sync-demos-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("older"))?;
        std::fs::write(dir.join("saved.dem"), b"demo")?;
        std::fs::write(dir.join("older/saved.dem"), b"old demo")?;
        std::fs::write(dir.join("saved.dem.info"), b"info")?;
        std::fs::write(dir.join("new.dem"), b"not analyzed")?;
        std::fs::write(dir.join("copy.dem"), b"saved from elsewhere")?;
        let saved = [dir.join("saved.dem"), dir.join("older/saved.dem")]
            .iter()
            .map(|p| dunce::canonicalize(p).map(|p| p.to_string_lossy().into_owned()))
            .collect::<std::io::Result<_>>()?;
        let known = |demo: &Path| Ok(demo.ends_with("copy.dem"));
        let found = Downloaded::find_with(&dir, &saved, known)?;
        assert_eq!(found.analyzed, [(dir.join("copy.dem"), 20), (dir.join("older/saved.dem"), 8), (dir.join("saved.dem"), 4)]);
        assert_eq!((found.unanalyzed, found.analyzed_size()), (1, 32));
        assert_eq!(Downloaded::find_with(&dir.join("missing"), &saved, known)?, Downloaded::default(), "no folder, nothing to delete");

        assert_eq!(remove_demos(&found.analyzed)?, (3, 36), "the match info goes with its demo");
        assert!(!dir.join("saved.dem.info").exists());
        assert_eq!(remove_demos(&found.analyzed)?, (0, 0), "gone already");
        assert!(dir.join("new.dem").exists(), "the demo not analyzed yet is kept");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
