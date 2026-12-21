//! Everything the pages show, read from the match database on a worker
//! thread. Nothing here touches GTK, so it can all be sent between threads.

use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, bail};
use cs2_analysis::PlayerReport;
use cs2_analysis::duels::Duels;
use cs2_analysis::trends::{METRICS, Metric};
use cs2_cli::compare::{self, Mode};
use cs2_cli::skills;
use cs2_store::{KnownPlayer, PlayerMatch, Store, StoredMatch};

/// Matches in the trend charts' moving average.
pub const ROLLING: usize = 5;

/// One value per entry of [`METRICS`], in the same order (`None`: no data).
#[derive(Debug, Clone, Default)]
pub struct Values(pub Vec<Option<f64>>);

impl Values {
    /// Every metric pooled over `reports`, like `prem-track-btw trends`: accuracy over 10
    /// matches is total hits / total shots, not the mean of 10 percentages.
    pub fn of<'a>(reports: impl IntoIterator<Item = &'a PlayerReport> + Clone) -> Self {
        Values(METRICS.iter().map(|m| m.aggregate(reports.clone())).collect())
    }

    pub fn get(&self, metric: &Metric) -> Option<f64> {
        let i = METRICS.iter().position(|m| std::ptr::eq(m, metric))?;
        self.0.get(i).copied().flatten()
    }

    pub fn key(&self, key: &str) -> Option<f64> {
        self.get(metric(key)?)
    }
}

pub fn metric(key: &str) -> Option<&'static Metric> {
    METRICS.iter().find(|m| m.key == key)
}

pub struct MatchRow {
    pub m: PlayerMatch,
    pub values: Values,
    /// This match and the [`ROLLING`] − 1 before it, pooled.
    pub rolling: Values,
    /// The average Premier rating of everyone in the match, going into it.
    pub premier_average: Option<i32>,
}

pub struct Summary {
    pub steamid: u64,
    pub name: String,
    /// Newest first.
    pub matches: Vec<MatchRow>,
    /// The player's saved matches of other modes, which the app leaves out.
    pub other_modes: usize,
    pub all: Values,
}

impl Summary {
    /// Every metric pooled over the matches `from..to`, newest first: 0..10 is
    /// your last 10 matches, 10..20 the 10 before them.
    pub fn window(&self, from: usize, to: usize) -> Values {
        let n = self.matches.len();
        Values::of(self.matches[from.min(n)..to.min(n)].iter().map(|r| &r.m.report))
    }
}

/// The match database, as the app reads it: Premier matches only, and those
/// whose mode isn't known.
fn open(db: &Path) -> Result<Store> {
    Ok(Store::open(db)?.premier_only())
}

pub fn summary(db: &Path, steamid: u64) -> Result<Summary> {
    let store = open(db)?;
    let matches = store.player_matches(steamid, None)?;
    let averages = store.premier_averages(steamid)?;
    let other_modes = store.left_out(steamid)? as usize;
    let name = matches.first().map(|m| m.report.name.clone()).unwrap_or_default();
    let reports: Vec<&PlayerReport> = matches.iter().map(|m| &m.report).collect();
    let window = |from: usize, to: usize| {
        Values::of(reports[from.min(reports.len())..to.min(reports.len())].iter().copied())
    };
    let rows = matches
        .iter()
        .enumerate()
        .map(|(i, m)| MatchRow {
            m: m.clone(),
            values: Values::of([&m.report]),
            rolling: window(i, i + ROLLING),
            premier_average: averages.get(&m.match_id).copied(),
        })
        .collect();
    Ok(Summary {
        steamid,
        name,
        all: window(0, reports.len()),
        matches: rows,
        other_modes,
    })
}

pub type Teams = std::collections::HashMap<u64, u8>;

pub fn players(db: &Path) -> Result<Vec<KnownPlayer>> {
    open(db)?.players("", 200)
}

/// A SteamID64, or the saved player whose name matches.
pub fn find_player(db: &Path, query: &str) -> Result<(u64, String)> {
    let store = open(db)?;
    if let Ok(id) = query.parse::<u64>() {
        let name = store.player_matches(id, Some(1))?.first().map(|m| m.report.name.clone()).unwrap_or_default();
        return Ok((id, name));
    }
    store.find_player(query)?.with_context(|| format!("no saved player matching “{query}”"))
}

pub struct Group {
    pub label: String,
    pub players: usize,
    pub matches: i64,
    /// Enough player-matches to be worth showing.
    pub enough: bool,
    pub values: Values,
}

pub struct Comparison {
    pub title: String,
    pub single_player: bool,
    pub min_players: usize,
    pub you_matches: usize,
    pub you: Values,
    pub group: Group,
}

pub fn comparison(db: &Path, steamid: u64, mode: Mode, last: usize) -> Result<Comparison> {
    let store = open(db)?;
    let mine = store.player_matches(steamid, Some(last))?;
    let b = compare::baselines(&store, steamid, mode)?;
    Ok(Comparison {
        title: b.title,
        single_player: matches!(mode, Mode::Player(_)),
        min_players: b.min_players,
        you_matches: mine.len(),
        you: Values::of(mine.iter().map(|m| &m.report)),
        group: Group {
            label: b.baseline.label,
            players: b.baseline.reports.len(),
            matches: b.baseline.matches,
            enough: !b.baseline.reports.is_empty() && b.baseline.reports.len() >= b.min_players,
            values: Values::of(&b.baseline.reports),
        },
    })
}

/// The reference line for the trend charts: the other players in your
/// matches, once there are enough of them.
pub fn reference(db: &Path, steamid: u64) -> Result<Option<Group>> {
    Ok(Some(comparison(db, steamid, Mode::Lobbies, 1)?.group).filter(|g| g.enough))
}

/// `steamid`'s opening duels and clutches in each of `matches`, from their
/// timelines: none for matches saved without one, or with one that can't be
/// read.
pub fn duels(db: &Path, steamid: u64, matches: Vec<i64>) -> Result<Vec<Duels>> {
    let store = open(db)?;
    Ok(matches
        .into_iter()
        .map(|id| match store.timeline(id) {
            Ok(t) => t.map(|t| Duels::of(&t, steamid)).unwrap_or_default(),
            Err(e) => {
                eprintln!("prem-track-gui: {e:#}");
                Duels::default()
            }
        })
        .collect())
}

pub fn skills(db: &Path, steamid: u64, last: usize) -> Result<skills::Report> {
    skills::report(&open(db)?, steamid, last)
}

/// What the player's saved matches say about them, for the Coaching page.
pub fn coaching_stats(db: &Path, steamid: u64, areas: Vec<skills::FamilyScore>) -> Result<cs2_cli::profile::Stats> {
    cs2_cli::profile::stats(&open(db)?, steamid, areas)
}

/// What the match page's "AI review" group has to show.
pub enum ReviewState {
    /// There is nothing to write one with: no model, or a build without llama.cpp.
    NoEngine(String),
    /// None written yet; `engine` would write it.
    Ready(cs2_cli::review::Engine),
    Saved(cs2_cli::review::Written),
}

/// The match is compared the way `prem-track-btw review` does by default, so both
/// share their saved reviews; unless the player has matches of other modes,
/// which the app leaves out of the comparison (`review::facts` then saves
/// the review apart).
fn review_facts(
    store: &Store,
    match_id: i64,
    steamid: u64,
    engine: &cs2_cli::review::Engine,
) -> Result<cs2_cli::review::Facts> {
    use cs2_cli::review::{Which, facts};
    facts(store, steamid, Which::Id(match_id), 10, engine.depth)
}

/// The engine for the model picked in the app, or the default when none is
/// picked or the pick is gone (a local model that was removed, say).
pub fn review_engine(model: Option<&str>) -> Result<cs2_cli::review::Engine> {
    use cs2_cli::review::Engine;
    model.and_then(|m| Engine::resolve(Some(m)).ok()).map_or_else(|| Engine::resolve(None), Ok)
}

/// The engine to write with, or for the player why there is none.
pub fn engine_or_why(model: Option<&str>) -> std::result::Result<cs2_cli::review::Engine, String> {
    if !cs2_cli::review::CAN_RUN_MODELS {
        return Err("This build of PremTrackBtw can't run models. Install it with the default features, which \
                    include llama.cpp on the graphics card (Vulkan)."
            .into());
    }
    review_engine(model).map_err(|e| {
        // Nothing installed is the usual reason; anything else (settings
        // that don't read, several model files and no default) is said as it is.
        let nothing_installed = cs2_cli::ai::Config::load().is_ok() && cs2_cli::review::Engine::choices().is_empty();
        if nothing_installed {
            "No model installed yet. Download one under Preferences → AI models (Ctrl+,).".into()
        } else {
            format!("{e:#}")
        }
    })
}

pub fn review_state(db: &Path, match_id: i64, steamid: u64, model: Option<&str>) -> Result<ReviewState> {
    let engine = match engine_or_why(model) {
        Ok(engine) => engine,
        Err(why) => return Ok(ReviewState::NoEngine(why)),
    };
    let store = open(db)?;
    let facts = review_facts(&store, match_id, steamid, &engine)?;
    Ok(match cs2_cli::review::saved(&store, &facts, &engine)? {
        Some(written) => ReviewState::Saved(written),
        None => ReviewState::Ready(engine),
    })
}

/// Write and save a new review, counting the pieces of text the model has
/// written in `progress`.
pub fn write_review(
    db: &Path,
    match_id: i64,
    steamid: u64,
    engine: &cs2_cli::review::Engine,
    progress: &std::sync::atomic::AtomicUsize,
) -> Result<cs2_cli::review::Written> {
    let store = open(db)?;
    let facts = review_facts(&store, match_id, steamid, engine)?;
    cs2_cli::review::write(&store, &facts, engine, |_| {
        progress.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    })
}

/// What a panel of the coach's has to show (see `pages::ai_panel`).
pub enum TextState<T> {
    NoEngine(String),
    /// None written yet; the engine would write it.
    Ready(cs2_cli::review::Engine),
    /// And how many matches were played since.
    Saved(cs2_cli::texts::Written<T>, usize),
}

pub type ReadText<T> = dyn Fn(&Store, &cs2_cli::review::Engine) -> Result<Option<cs2_cli::texts::Written<T>>> + Send + Sync;
pub type WriteText<T> =
    dyn Fn(&Store, &cs2_cli::review::Engine, &mut dyn FnMut(&str)) -> Result<cs2_cli::texts::Written<T>> + Send + Sync;
pub type Since = dyn Fn(&Store, i64) -> Result<usize> + Send + Sync;

pub fn text_state<T>(db: &Path, read: &ReadText<T>, since: Option<&Since>) -> Result<TextState<T>> {
    let engine = match engine_or_why(None) {
        Ok(engine) => engine,
        Err(why) => return Ok(TextState::NoEngine(why)),
    };
    let store = open(db)?;
    Ok(match read(&store, &engine)? {
        Some(written) => {
            let newer = since.map_or(Ok(0), |since| since(&store, written.known_until))?;
            TextState::Saved(written, newer)
        }
        None => TextState::Ready(engine),
    })
}

/// Write and save a text, counting the pieces the model has written in `progress`.
pub fn write_text<T>(
    db: &Path,
    engine: &cs2_cli::review::Engine,
    write: &WriteText<T>,
    progress: &std::sync::atomic::AtomicUsize,
) -> Result<cs2_cli::texts::Written<T>> {
    write(&open(db)?, engine, &mut |_| {
        progress.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    })
}

pub fn ask(
    db: &Path,
    steamid: u64,
    engine: &cs2_cli::review::Engine,
    question: &str,
    before: &[cs2_cli::ask::Exchange],
    on_stage: impl FnMut(cs2_cli::ask::Stage),
) -> Result<cs2_cli::ask::Reply> {
    cs2_cli::ask::ask(&open(db)?, steamid, engine, question, before, on_stage)
}

pub fn goals(db: &Path, steamid: u64) -> Result<Vec<cs2_cli::goals::Progress>> {
    cs2_cli::goals::progress(&open(db)?, steamid)
}

pub fn add_goal(db: &Path, steamid: u64, p: &cs2_cli::coach::Priority) -> Result<()> {
    cs2_cli::goals::add(&open(db)?, steamid, &p.measure, &p.title, &p.advice).map(|_| ())
}

pub fn close_goal(db: &Path, steamid: u64, id: i64) -> Result<()> {
    open(db)?.close_goal(steamid, id).map(|_| ())
}

/// One round of a match's demo, ready to replay on the map's radar.
pub struct ReplayData {
    pub replay: cs2_analysis::replay::Replay,
    pub radar: cs2_cli::maps::Radar,
    pub demo: PathBuf,
}

/// A stored match's demo opened for replays, with its map's radar: reading
/// one of its rounds then takes a tenth of opening it.
pub struct ReplayDemo {
    demo: cs2_analysis::replay::Demo,
    radar: cs2_cli::maps::Radar,
    path: PathBuf,
}

impl ReplayDemo {
    pub fn demo(&self) -> &cs2_analysis::replay::Demo {
        &self.demo
    }

    /// How many rounds the demo has, not counting a knife round.
    pub fn rounds(&self) -> usize {
        self.demo.rounds()
    }

    pub fn round(&self, round: i32) -> Result<ReplayData> {
        Ok(ReplayData { replay: self.demo.round(round)?, radar: self.radar.clone(), demo: self.path.clone() })
    }
}

/// A match's demo, opened by whichever gets here first and kept for the
/// others, who wait for that.
pub type OpenDemo = Mutex<Option<Arc<ReplayDemo>>>;

pub fn opened(slot: &OpenDemo, db: &Path, match_id: i64) -> Result<Arc<ReplayDemo>> {
    let mut opened = slot.lock().unwrap_or_else(PoisonError::into_inner);
    Ok(match &*opened {
        Some(demo) => demo.clone(),
        None => opened.insert(Arc::new(replay_demo(db, match_id)?)).clone(),
    })
}

/// Open a stored match's demo for replays, downloading the radar images
/// the first time.
fn replay_demo(db: &Path, match_id: i64) -> Result<ReplayDemo> {
    let path = open(db)?.demo_path(match_id)?.context("this match is no longer saved")?;
    let path = PathBuf::from(path);
    if !path.exists() {
        bail!("the demo file is gone: {}", path.display());
    }
    let maps = cs2_cli::maps::default_dir()?;
    let radars = std::thread::spawn({
        let maps = maps.clone();
        move || cs2_cli::maps::ensure_radars(&maps)
    });
    let demo = cs2_analysis::replay::Demo::open(&path)?;
    radars.join().map_err(|_| anyhow::anyhow!("downloading radar images crashed"))?.context("downloading radar images")?;
    let radar = cs2_cli::maps::radar(&maps, demo.map())
        .with_context(|| format!("there is no radar image for {}", demo.map()))?;
    Ok(ReplayDemo { demo, radar, path })
}

/// Read round `round` of a stored match from its demo.
#[cfg(test)]
pub fn replay(db: &Path, match_id: i64, round: i32) -> Result<ReplayData> {
    replay_demo(db, match_id)?.round(round)
}

/// Whether a stored match's demo file is still there to replay.
pub fn has_demo(db: &Path, match_id: i64) -> bool {
    let path = open(db).and_then(|store| store.demo_path(match_id));
    path.ok().flatten().is_some_and(|p| Path::new(&p).exists())
}

/// A stored match's share code, when it is a Valve match whose demo is still there.
pub fn share_code(db: &Path, match_id: i64) -> Option<String> {
    let demo = open(db).ok()?.demo_path(match_id).ok()??;
    cs2_fetch::sharecode::ShareCode::of_demo(Path::new(&demo)).map(|c| c.to_string())
}

pub use cs2_analysis::replay::Side;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EventKind {
    Kill,
    Death,
}

/// A kill or a death of the player's, and where they stood.
#[derive(Debug, Clone, PartialEq)]
pub struct MapEvent {
    pub kind: EventKind,
    /// The player's position, in game coordinates.
    pub at: [f32; 3],
    /// The side the player was on.
    pub side: Side,
    /// The map's name for where the player stood.
    pub place: Option<String>,
    pub weapon: String,
    pub round: i32,
    pub played_at: i64,
}

pub use cs2_analysis::timeline::SideRounds;

/// Everything the player did on one map.
pub struct MapStats {
    pub map: String,
    pub matches: usize,
    pub wins: usize,
    pub losses: usize,
    pub ties: usize,
    pub last_played: i64,
    pub values: Values,
    pub t: SideRounds,
    pub ct: SideRounds,
    pub events: Vec<MapEvent>,
    pub radar: Option<cs2_cli::maps::Radar>,
}

pub struct Maps {
    /// Most played first.
    pub maps: Vec<MapStats>,
    /// Matches without kill and death positions that the next sync analyzes
    /// again: saved by an older analysis, with their demos still there.
    pub unplaced: usize,
    /// Matches without positions that stay that way: their demos are gone,
    /// or can't be read again.
    pub lost: usize,
    /// Why there are no radar images, if downloading them failed.
    pub radar_error: Option<String>,
}

/// The player's side of a match: rounds per side, and kills and deaths that
/// have a position.
fn map_events(timeline: &cs2_analysis::timeline::Timeline, steamid: u64, played_at: i64) -> (SideRounds, SideRounds, Vec<MapEvent>) {
    let (t, ct) = timeline.side_rounds(steamid);
    let events = timeline
        .own(steamid)
        .filter_map(|own| {
            let kind = if own.kill { EventKind::Kill } else { EventKind::Death };
            let d = own.death;
            Some(MapEvent { kind, at: own.position()?, side: own.side, place: own.place().map(String::from), weapon: d.weapon.clone(), round: d.round, played_at })
        })
        .collect();
    (t, ct, events)
}

/// Whether a match's kills and deaths can be put on the map: not when it was
/// saved before timelines existed, or before they recorded positions.
fn has_positions(timeline: Option<&cs2_analysis::timeline::Timeline>) -> bool {
    timeline.is_some_and(|t| t.deaths.is_empty() || t.deaths.iter().any(|d| d.position.is_some()))
}

/// The player's matches grouped by map, with radar images for the heatmaps
/// (downloaded the first time).
pub fn maps(db: &Path, steamid: u64) -> Result<Maps> {
    use cs2_analysis::MatchResult;
    let store = open(db)?;
    let matches = store.player_matches(steamid, None)?;
    let maps_dir = cs2_cli::maps::default_dir()?;
    if matches.is_empty() {
        return Ok(Maps { maps: Vec::new(), unplaced: 0, lost: 0, radar_error: None });
    }
    // Downloaded the first time, while the timelines load.
    let radars = std::thread::spawn({
        let maps_dir = maps_dir.clone();
        move || cs2_cli::maps::ensure_radars(&maps_dir).err().map(|e| format!("{e:#}"))
    });
    let mut by_map: std::collections::HashMap<&str, Vec<&PlayerMatch>> = Default::default();
    for m in &matches {
        by_map.entry(&m.map).or_default().push(m);
    }
    // The demos a sync reads again.
    let outdated: std::collections::HashSet<String> = store.outdated()?.into_iter().collect();
    let (mut unplaced, mut lost) = (0, 0);
    let mut maps: Vec<MapStats> = Vec::new();
    for (name, played) in by_map {
        let count = |r: MatchResult| played.iter().filter(|m| m.report.result == r).count();
        let mut stats = MapStats {
            map: name.to_string(),
            matches: played.len(),
            wins: count(MatchResult::Win),
            losses: count(MatchResult::Loss),
            ties: count(MatchResult::Tie),
            last_played: played.iter().map(|m| m.played_at).max().unwrap_or_default(),
            values: Values::of(played.iter().map(|m| &m.report)),
            t: SideRounds::default(),
            ct: SideRounds::default(),
            events: Vec::new(),
            radar: None,
        };
        for m in played {
            let timeline = store.timeline(m.match_id)?;
            if !has_positions(timeline.as_ref()) {
                if outdated.contains(&m.demo_path) && Path::new(&m.demo_path).exists() {
                    unplaced += 1;
                } else {
                    lost += 1;
                }
            }
            let Some(timeline) = timeline else { continue };
            let (t, ct, events) = map_events(&timeline, steamid, m.played_at);
            stats.t += t;
            stats.ct += ct;
            stats.events.extend(events);
        }
        maps.push(stats);
    }
    let radar_error = radars.join().map_err(|_| anyhow::anyhow!("downloading radar images crashed"))?;
    for m in &mut maps {
        m.radar = cs2_cli::maps::radar(&maps_dir, &m.map);
    }
    maps.sort_by(|a, b| b.matches.cmp(&a.matches).then(b.last_played.cmp(&a.last_played)));
    Ok(Maps { maps, unplaced, lost, radar_error })
}

/// A player's matches saved without something an older analysis didn't
/// record: those a sync analyzes again, and those whose demo is gone.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Missing {
    pub readable: usize,
    pub lost: usize,
}

impl Missing {
    fn of<'a>(store: &Store, without: impl IntoIterator<Item = &'a PlayerMatch>) -> Result<Missing> {
        let outdated: std::collections::HashSet<String> = store.outdated()?.into_iter().collect();
        let mut missing = Missing::default();
        // A demo a sync couldn't read again is no longer outdated: it is lost too.
        for m in without {
            if outdated.contains(&m.demo_path) && Path::new(&m.demo_path).exists() {
                missing.readable += 1;
            } else {
                missing.lost += 1;
            }
        }
        Ok(missing)
    }
}

/// Analyzed before weapons and crosshairs were recorded (version 13).
fn before_weapons(m: &PlayerMatch) -> bool {
    m.report.crosshair.is_none() && m.report.metrics.aim.weapons.is_empty()
}

/// One crosshair and the matches played with it.
pub struct CrosshairUse {
    pub code: String,
    /// `None` for a code this app can't read.
    pub crosshair: Option<cs2_analysis::crosshair::Crosshair>,
    pub matches: usize,
    pub wins: usize,
    pub losses: usize,
    pub ties: usize,
    pub first_used: i64,
    pub last_used: i64,
    pub values: Values,
}

pub struct Crosshairs {
    /// Most recently used first: the first is the current one.
    pub uses: Vec<CrosshairUse>,
    pub missing: Missing,
}

pub fn crosshairs(db: &Path, steamid: u64) -> Result<Crosshairs> {
    let store = open(db)?;
    let matches = store.player_matches(steamid, None)?;
    Ok(Crosshairs { uses: crosshair_uses(&matches), missing: Missing::of(&store, matches.iter().filter(|m| before_weapons(m)))? })
}

/// `matches` (newest first) grouped by the crosshair they were played with.
fn crosshair_uses(matches: &[PlayerMatch]) -> Vec<CrosshairUse> {
    use cs2_analysis::MatchResult;
    let mut groups: Vec<(&str, Vec<&PlayerMatch>)> = Vec::new();
    for m in matches {
        let Some(code) = m.report.crosshair.as_deref() else { continue };
        match groups.iter_mut().find(|(c, _)| *c == code) {
            Some((_, played)) => played.push(m),
            None => groups.push((code, vec![m])),
        }
    }
    groups
        .into_iter()
        .map(|(code, played)| {
            let count = |r: MatchResult| played.iter().filter(|m| m.report.result == r).count();
            CrosshairUse {
                code: code.to_string(),
                crosshair: cs2_analysis::crosshair::Crosshair::decode(code),
                matches: played.len(),
                wins: count(MatchResult::Win),
                losses: count(MatchResult::Loss),
                ties: count(MatchResult::Tie),
                first_used: played.iter().map(|m| m.played_at).min().unwrap_or_default(),
                last_used: played.iter().map(|m| m.played_at).max().unwrap_or_default(),
                values: Values::of(played.iter().map(|m| &m.report)),
            }
        })
        .collect()
}

pub struct Weapons {
    /// Matches with weapons recorded.
    pub matches: usize,
    /// Every gun used, added up over those matches; most kills first.
    pub weapons: Vec<cs2_analysis::guns::WeaponStats>,
    /// How your aim moved through your sprays, per automatic gun.
    pub sprays: Vec<cs2_analysis::guns::Trace>,
    /// Each automatic gun's recoil per bullet, from every hit in every match saved.
    pub patterns: Vec<cs2_analysis::guns::Trace>,
    pub missing: Missing,
}

pub fn weapons(db: &Path, steamid: u64) -> Result<Weapons> {
    use cs2_analysis::guns::{Trace, WeaponStats};
    let store = open(db)?;
    let matches = store.player_matches(steamid, None)?;
    let (mut weapons, mut sprays): (Vec<WeaponStats>, Vec<Trace>) = Default::default();
    for m in &matches {
        let aim = &m.report.metrics.aim;
        WeaponStats::merge(&mut weapons, &aim.weapons);
        Trace::merge(&mut sprays, &aim.spray_traces);
    }
    WeaponStats::sort(&mut weapons);
    sprays.sort_by_key(|t| std::cmp::Reverse(t.sprays()));
    Ok(Weapons {
        matches: matches.iter().filter(|m| !before_weapons(m)).count(),
        weapons,
        sprays,
        patterns: store.recoil()?,
        missing: Missing::of(&store, matches.iter().filter(|m| before_weapons(m)))?,
    })
}

/// One match's rounds, by what you bought in them.
pub struct EconomyMatch {
    pub match_id: i64,
    pub map: String,
    pub played_at: i64,
    pub rounds: Vec<cs2_analysis::economy::RoundBuy>,
}

pub struct Economy {
    /// Your matches with buys recorded, newest first: as many as the page
    /// shows and compares with.
    pub matches: Vec<EconomyMatch>,
    /// How many of them are your last ones; the rest are only compared with.
    pub recent: usize,
    pub baseline: Option<skills::Baseline>,
    /// Of the matches read for those, the ones without buys.
    pub missing: Missing,
}

impl Economy {
    pub fn recent(&self) -> &[EconomyMatch] {
        &self.matches[..self.recent]
    }

    /// What the last matches are compared with, as the Overview does.
    pub fn compared(&self) -> Option<&[EconomyMatch]> {
        self.baseline.map(|b| &self.matches[b.range()])
    }
}

/// Your last `last` matches with buys and what they're compared with. Reads
/// timelines newest first, only until it has those.
pub fn economy(db: &Path, steamid: u64, last: usize) -> Result<Economy> {
    let store = open(db)?;
    let mut matches = Vec::new();
    let mut without = Vec::new();
    for m in store.player_matches(steamid, None)? {
        if matches.len() == 2 * last {
            break;
        }
        match store.timeline(m.match_id)?.and_then(|t| cs2_analysis::economy::rounds(&t, steamid)) {
            Some(rounds) => matches.push(EconomyMatch { match_id: m.match_id, map: m.map, played_at: m.played_at, rounds }),
            None => without.push(m),
        }
    }
    let baseline = skills::Baseline::of(matches.len(), last);
    Ok(Economy { recent: matches.len().min(last), baseline, matches, missing: Missing::of(&store, &without)? })
}

/// A stored match and its rounds (`None` for matches analyzed before rounds
/// were recorded).
pub fn stored_match(db: &Path, id: i64) -> Result<(StoredMatch, Option<cs2_analysis::timeline::Timeline>)> {
    let store = open(db)?;
    let m = store.stored_match(id)?.with_context(|| format!("no match {id}"))?;
    Ok((m, store.timeline(id)?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::timeline::{Death, RoundInfo, RoundPlayer, Timeline};

    #[test]
    fn map_events_follow_the_player_across_sides() {
        let me = 7;
        let round = |number, side: &str, winner: &str| RoundInfo {
            number,
            winner: winner.into(),
            players: vec![RoundPlayer { steamid: me, side: side.into(), ..Default::default() }],
            ..Default::default()
        };
        let death = |victim, killer, victim_side: &str| Death {
            victim,
            killer: Some(killer),
            victim_side: victim_side.into(),
            position: Some([1.0, 0.0, 0.0]),
            killer_position: Some([2.0, 0.0, 0.0]),
            ..Default::default()
        };
        let timeline = Timeline {
            rounds: vec![round(1, "T", "T"), round(2, "T", "CT"), round(3, "CT", "CT")],
            deaths: vec![
                death(1, me, "CT"),
                death(me, 1, "T"),
                death(2, 1, "T"),
                Death { teamkill: true, ..death(3, me, "T") },
                Death { killer_position: None, ..death(1, me, "CT") },
            ],
        };
        let (t, ct, events) = map_events(&timeline, me, 0);
        assert_eq!((t, ct), (SideRounds { won: 1, played: 2 }, SideRounds { won: 1, played: 1 }));
        assert_eq!(t.win_rate(), Some(50.0));
        let seen: Vec<_> = events.iter().map(|e| (e.kind, e.side, e.at[0])).collect();
        assert_eq!(seen, [(EventKind::Kill, Side::T, 2.0), (EventKind::Death, Side::T, 1.0)]);

        assert!(has_positions(Some(&timeline)));
        assert!(has_positions(Some(&Timeline::default())), "nobody died: nothing to place");
        let old = Timeline { deaths: vec![Death { position: None, killer_position: None, ..death(me, 1, "T") }], ..Default::default() };
        assert!(!has_positions(Some(&old)), "saved before positions were recorded");
        assert!(!has_positions(None), "saved before timelines were");
    }

    #[test]
    fn crosshairs_group_matches_newest_first() {
        use cs2_analysis::{MatchResult, PlayerReport, PlayerStats};
        let played = |at: i64, code: Option<&str>, result: MatchResult| PlayerMatch {
            match_id: at,
            map: "de_mirage".into(),
            rounds: 24,
            played_at: at,
            demo_path: String::new(),
            report: PlayerReport {
                steamid: 1,
                name: "p".into(),
                rounds_won: 0,
                rounds_lost: 0,
                result,
                stats: PlayerStats::default(),
                metrics: Default::default(),
                insights: vec![],
                rank: None,
                crosshair: code.map(str::to_string),
            },
        };
        let green = "CSWJXMhDkQRUEnQ8JjbtaTfoOWaKxQKeqxRSTSVxFah6qi";
        let matches = [
            played(5, Some(green), MatchResult::Win),
            played(4, Some("CSnot-a-code"), MatchResult::Loss),
            played(3, None, MatchResult::Win),
            played(2, Some(green), MatchResult::Tie),
        ];
        let uses = crosshair_uses(&matches);
        assert_eq!(uses.len(), 2);
        assert_eq!((uses[0].matches, uses[0].wins, uses[0].ties, uses[0].first_used, uses[0].last_used), (2, 1, 1, 2, 5));
        assert_eq!(uses[0].crosshair.as_ref().map(|c| c.style), Some(4));
        assert!(uses[1].crosshair.is_none(), "kept, though it can't be drawn");
        assert_eq!(uses[1].losses, 1);
    }
}
