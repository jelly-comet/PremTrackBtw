//! Everything the pages show, read from the match database on a worker
//! thread. Nothing here touches a toolkit, so it can all be sent between threads.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, PoisonError};

use anyhow::{Context, Result, bail};
use cs2_analysis::PlayerReport;
use cs2_analysis::duels::Duels;
use cs2_analysis::rank::Standing;
use cs2_analysis::trends::{METRICS, Metric};
use cs2_cli::compare::{self, Mode};
use cs2_cli::skills;
use cs2_store::{PlayerMatch, Store, StoredMatch};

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
    /// Where the match left the player in Premier.
    pub standing: Option<Standing>,
}

pub struct Summary {
    pub steamid: u64,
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
pub fn open(db: &Path) -> Result<Store> {
    Ok(Store::open(db)?.premier_only())
}

/// Where match `i` of a player's `matches`, newest first, left them in
/// Premier.
fn standing(matches: &[PlayerMatch], i: usize) -> Option<Standing> {
    let report = &matches[i].report;
    let next = matches[..i].iter().rev().find_map(|m| m.report.rank);
    report.rank?.standing_after(report.result, next)
}

pub fn summary(db: &Path, steamid: u64) -> Result<Summary> {
    let store = open(db)?;
    let matches = store.player_matches(steamid, None)?;
    let averages = store.premier_averages(steamid)?;
    let other_modes = store.left_out(steamid)? as usize;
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
            standing: standing(&matches, i),
        })
        .collect();
    Ok(Summary {
        steamid,
        all: window(0, reports.len()),
        matches: rows,
        other_modes,
    })
}

pub type Teams = std::collections::HashMap<u64, u8>;

pub struct Group {
    pub label: String,
    pub players: usize,
    pub matches: i64,
    /// Enough player-matches to be worth showing.
    pub enough: bool,
    pub values: Values,
}

/// The other players in `steamid`'s matches: what Compare and the trend
/// charts set you against.
pub fn reference(db: &Path, steamid: u64) -> Result<Group> {
    let b = compare::baselines(&open(db)?, steamid, Mode::Lobbies)?;
    Ok(Group {
        label: b.baseline.label,
        players: b.baseline.reports.len(),
        matches: b.baseline.matches,
        enough: b.baseline.reports.len() >= b.min_players,
        values: Values::of(&b.baseline.reports),
    })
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

/// What the player's saved matches say about them, for the Profile page.
pub fn profile_stats(db: &Path, steamid: u64, areas: Vec<skills::FamilyScore>) -> Result<cs2_cli::profile::Stats> {
    cs2_cli::profile::stats(&open(db)?, steamid, areas)
}

/// The match is compared the way `prem-track-btw review` does by default, so both
/// share their saved reviews; unless the player has matches of other modes,
/// which the app leaves out of the comparison (`review::facts` then saves
/// the review apart).
pub fn review_facts(
    store: &Store,
    match_id: i64,
    steamid: u64,
    engine: &cs2_cli::review::Engine,
) -> Result<cs2_cli::review::Facts> {
    use cs2_cli::review::{Which, facts};
    facts(store, steamid, Which::Id(match_id), 10, engine.depth)
}

/// The same review without a model, compared the same way.
pub fn debrief(db: &Path, match_id: i64, steamid: u64) -> Result<cs2_coach::Review> {
    use cs2_cli::review::Which;
    cs2_cli::debrief::review(&open(db)?, steamid, Which::Id(match_id), 10).map(|(_, review)| review)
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

/// What a panel for a text a model writes has to show.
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

/// `model`: as [`review_engine`] takes it.
pub fn text_state<T>(db: &Path, model: Option<&str>, read: &ReadText<T>, since: Option<&Since>) -> Result<TextState<T>> {
    let engine = match engine_or_why(model) {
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

/// A stored match's demo opened for replays, with its map's radar. That
/// reads all of it: its rounds are then there at once.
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

/// Your hand over your last matches: what your mouse and keys did, and every
/// moment behind it.
pub struct Hand {
    /// Matches without anything to read: their demos have no input data.
    pub no_input: usize,
    /// Matches where something else than the mouse turned your view: their
    /// flicks and sprays are left out.
    pub not_by_mouse: usize,
    /// Matches saved before the hand was read, or whose input data couldn't be read.
    pub missing: Missing,
    /// Your Premier rating this season.
    pub rating: Option<i32>,
    pub stats: cs2_analysis::hand::HandStats,
    /// For each of [`cs2_analysis::hand::coach::NUMBERS`], the moments that show the habit, newest match first.
    pub moments: Vec<Vec<HandMoment>>,
}

/// A moment of your hand, to open in the replay.
#[derive(Debug, Clone, PartialEq)]
pub struct HandMoment {
    pub match_id: i64,
    pub map: String,
    pub played_at: i64,
    pub round: i32,
    /// Seconds into the round.
    pub seconds: f32,
    /// What the game's clock showed.
    pub clock: String,
    /// What the hand did.
    pub what: String,
}

/// A player's hand in a match, with 0 commands if the demo has no input data.
/// `None` if it was saved before the hand was read, or its input data
/// couldn't be read.
fn read_hand(store: &Store, match_id: i64, steamid: u64) -> Result<Option<cs2_analysis::hand::Hand>> {
    let Some(hands) = store.hands(match_id)? else { return Ok(None) };
    let hand = hands.into_iter().find(|h| h.steamid == steamid).unwrap_or_default();
    Ok((hand.commands > 0 || !hand.unread).then_some(hand))
}

/// The rating the latest rated match of this season left, of a player's `matches`, newest first.
fn rating_now(matches: &[PlayerMatch]) -> Option<i32> {
    let this_season = |i: &usize| matches[*i].report.rank.is_some_and(|r| !r.earlier_season);
    (0..matches.len()).filter(this_season).find_map(|i| match standing(matches, i) {
        Some(Standing::Rated(rating)) => Some(rating),
        _ => None,
    })
}

pub fn hand(db: &Path, steamid: u64, last: usize) -> Result<Hand> {
    use cs2_analysis::hand::coach::NUMBERS;
    let store = open(db)?;
    let all = store.player_matches(steamid, None)?;
    let shown = &all[..all.len().min(last)];
    let mut out = Hand {
        no_input: 0,
        not_by_mouse: 0,
        missing: Missing::default(),
        rating: rating_now(&all),
        stats: Default::default(),
        moments: NUMBERS.iter().map(|_| Vec::new()).collect(),
    };
    let mut before = Vec::new();
    for m in shown {
        let Some(hand) = read_hand(&store, m.match_id, steamid)? else {
            before.push(m);
            continue;
        };
        if hand.commands == 0 {
            out.no_input += 1;
            continue;
        }
        out.stats += hand.stats();
        out.not_by_mouse += usize::from(!hand.by_mouse());
        let Some(timeline) = store.timeline(m.match_id)? else { continue };
        for (number, moments) in NUMBERS.iter().zip(&mut out.moments) {
            moments.extend(number.moments(&hand).into_iter().filter_map(|(tick, what)| {
                let (round, seconds) = timeline.at_tick(tick, m.tickrate)?;
                let clock = timeline.clock(round, seconds)?.to_string();
                Some(HandMoment { match_id: m.match_id, map: m.map.clone(), played_at: m.played_at, round, seconds, clock, what })
            }));
        }
    }
    out.missing = Missing::of(&store, before)?;
    Ok(out)
}

/// What the trainer needs to know of a player, and how their runs went.
pub struct Trainer {
    /// Their sensitivity and crosshair, and the flicks to train; what to
    /// train is still to be picked.
    pub setup: cs2_drills::Setup,
    /// Whether a match shows their sensitivity.
    pub known: bool,
    /// The resolution they play CS2 at on this computer.
    pub game: Option<[u32; 2]>,
    /// The hand's numbers that are clearly behind, the one to train first first.
    pub habits: Vec<&'static cs2_analysis::hand::coach::Number>,
    /// Newest first.
    pub runs: Vec<cs2_store::Training>,
}

/// The flicks and the habits are those of the last `last` matches.
pub fn trainer(db: &Path, steamid: u64, last: usize) -> Result<Trainer> {
    use cs2_analysis::hand::{HandStats, coach, turn};
    let store = open(db)?;
    let matches = store.player_matches(steamid, None)?;
    let (mut stats, mut flicks, mut turned) = (HandStats::default(), Vec::new(), None);
    for (i, m) in matches.iter().enumerate() {
        if i >= last && turned.is_some() {
            break;
        }
        let Some(hand) = read_hand(&store, m.match_id, steamid)? else { continue };
        turned = turned.or(hand.sensitivity().map(|s| (s, hand.m_yaw().unwrap_or(turn::UNIT))));
        if i < last {
            stats += hand.stats();
            flicks.extend(hand.flicks().copied());
        }
    }
    let habits = coach::habits(&stats, rating_now(&matches)).into_iter().map(|(n, _)| n).collect();
    let crosshair = matches.iter().find_map(|m| m.report.crosshair.clone());
    let (sensitivity, m_yaw) = turned.unwrap_or((1.0, turn::UNIT));
    let setup = cs2_drills::Setup { sensitivity, m_yaw, crosshair, sizes: flick_sizes(&flicks), steamid, db: Some(db.into()), ..Default::default() };
    Ok(Trainer { setup, known: turned.is_some(), game: cs2_cli::local::cs2_resolution(steamid), habits, runs: store.trainings(steamid)? })
}

/// How long the flicks to train are, in degrees: as long as the player's own,
/// newest first, those that went wrong twice.
fn flick_sizes(flicks: &[cs2_analysis::hand::flicks::Flick]) -> Vec<f32> {
    use cs2_analysis::hand::flicks::{FAR, LOW};
    /// More say nothing new.
    const MOST: usize = 200;
    let wrong = flicks.iter().filter(|f| f.below > LOW || f.miss >= FAR);
    flicks.iter().take(MOST).chain(wrong.take(MOST)).map(|f| (f.size * 10.0).round() / 10.0).collect()
}

/// A stored match's demo file, if it is still there.
pub fn demo(db: &Path, match_id: i64) -> Option<PathBuf> {
    let path = open(db).and_then(|store| store.demo_path(match_id));
    path.ok().flatten().map(PathBuf::from).filter(|p| p.exists())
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
    pub played: Played,
    pub t: SideRounds,
    pub ct: SideRounds,
    pub events: Vec<MapEvent>,
    pub radar: Option<cs2_cli::maps::Radar>,
}

/// How a player's fights on one side of a map went.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Fights {
    pub kills: usize,
    pub deaths: usize,
}

impl MapStats {
    /// The player's kills and deaths on `side`, all over the map or in the
    /// place with that name.
    pub fn fights(&self, side: Side, place: Option<&str>) -> Fights {
        let mut fights = Fights::default();
        for e in self.events.iter().filter(|e| e.side == side && (place.is_none() || e.place.as_deref() == place)) {
            match e.kind {
                EventKind::Kill => fights.kills += 1,
                EventKind::Death => fights.deaths += 1,
            }
        }
        fights
    }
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
        let mut stats = MapStats {
            map: name.to_string(),
            played: Played::of(&played),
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
    maps.sort_by(|a, b| b.played.matches.cmp(&a.played.matches).then(b.played.last.cmp(&a.played.last)));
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

/// How you did over some of your matches: those on a map, or with a crosshair.
pub struct Played {
    pub matches: usize,
    pub wins: usize,
    pub losses: usize,
    pub ties: usize,
    pub first: i64,
    pub last: i64,
    pub values: Values,
}

impl Played {
    fn of(played: &[&PlayerMatch]) -> Played {
        use cs2_analysis::MatchResult;
        let count = |r: MatchResult| played.iter().filter(|m| m.report.result == r).count();
        Played {
            matches: played.len(),
            wins: count(MatchResult::Win),
            losses: count(MatchResult::Loss),
            ties: count(MatchResult::Tie),
            first: played.iter().map(|m| m.played_at).min().unwrap_or_default(),
            last: played.iter().map(|m| m.played_at).max().unwrap_or_default(),
            values: Values::of(played.iter().map(|m| &m.report)),
        }
    }
}

/// One crosshair and the matches played with it.
pub struct CrosshairUse {
    pub code: String,
    /// `None` for a code this app can't read.
    pub crosshair: Option<cs2_analysis::crosshair::Crosshair>,
    pub played: Played,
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

/// Matches (newest first) by what they were played with, the last used first.
fn grouped<'a, K>(matches: impl IntoIterator<Item = (K, &'a PlayerMatch)>, same: impl Fn(&K, &K) -> bool) -> Vec<(K, Vec<&'a PlayerMatch>)> {
    let mut groups: Vec<(K, Vec<&PlayerMatch>)> = Vec::new();
    for (key, m) in matches {
        match groups.iter_mut().find(|(k, _)| same(k, &key)) {
            Some((_, played)) => played.push(m),
            None => groups.push((key, vec![m])),
        }
    }
    groups
}

/// `matches` (newest first) grouped by the crosshair they were played with.
fn crosshair_uses(matches: &[PlayerMatch]) -> Vec<CrosshairUse> {
    grouped(matches.iter().filter_map(|m| Some((m.report.crosshair.as_deref()?, m))), |a, b| a == b)
        .into_iter()
        .map(|(code, played)| CrosshairUse {
            code: code.to_string(),
            crosshair: cs2_analysis::crosshair::Crosshair::decode(code),
            played: Played::of(&played),
        })
        .collect()
}

/// One in-game sensitivity and the matches played with it.
pub struct SensitivityUse {
    /// As the last of these matches shows it ([`same_sensitivity`]).
    pub sensitivity: f64,
    /// The mice saved for these matches, by name and DPI, the last used first.
    pub mice: Vec<(String, i32)>,
    pub played: Played,
}

pub struct Sensitivities {
    /// Most recently used first: the first is the current one.
    pub uses: Vec<SensitivityUse>,
    /// Matches saved before the hand was read, or whose input data couldn't be read.
    pub missing: Missing,
    /// Matches whose demos have no input data, or don't show your sensitivity.
    pub unknown: usize,
    /// Whether any mouse is saved, for these matches or not.
    pub has_mouse: bool,
}

/// Whether two sensitivities are one setting: a demo shows it with an error
/// far under a thousandth, and players set it in steps of one or more.
pub fn same_sensitivity(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.0005
}

pub fn sensitivities(db: &Path, steamid: u64) -> Result<Sensitivities> {
    let store = open(db)?;
    let matches = store.player_matches(steamid, None)?;
    let (mut shown, mut before, mut unknown) = (Vec::new(), Vec::new(), 0);
    for m in &matches {
        let Some(hand) = read_hand(&store, m.match_id, steamid)? else {
            before.push(m);
            continue;
        };
        match hand.sensitivity() {
            Some(sensitivity) => shown.push((m, sensitivity)),
            None => unknown += 1,
        }
    }
    let mice = store.gear(steamid, GearKind::Mouse)?;
    let uses = sensitivity_uses(&shown, &mice, &store.match_gear(steamid, GearKind::Mouse)?);
    Ok(Sensitivities { uses, missing: Missing::of(&store, before)?, unknown, has_mouse: !mice.is_empty() })
}

/// Matches (newest first) grouped by the sensitivity they were played with.
fn sensitivity_uses(matches: &[(&PlayerMatch, f64)], mice: &[Gear], played_with: &HashMap<i64, MatchGear>) -> Vec<SensitivityUse> {
    let mouse = |m: &PlayerMatch| {
        let id = played_with.get(&m.match_id)?.gear?;
        let gear = mice.iter().find(|g| g.id == id)?;
        let GearSettings::Mouse { dpi } = gear.settings else { return None };
        Some((gear.name.clone(), dpi))
    };
    grouped(matches.iter().map(|&(m, sensitivity)| (sensitivity, m)), |a, b| same_sensitivity(*a, *b))
        .into_iter()
        .map(|(sensitivity, played)| {
            let mut mice = Vec::new();
            for mouse in played.iter().filter_map(|m| mouse(m)) {
                if !mice.contains(&mouse) {
                    mice.push(mouse);
                }
            }
            SensitivityUse { sensitivity, mice, played: Played::of(&played) }
        })
        .collect()
}

pub use cs2_store::{Gear, GearKind, GearSettings, MatchGear};

/// One configuration of a mouse or keyboard and the matches played with it.
pub struct GearUse {
    pub gear: Gear,
    /// The next match counts for it.
    pub current: bool,
    pub played: Played,
}

/// Everything configured of one kind.
pub struct GearUses {
    pub kind: GearKind,
    /// The current one first, then the most recently used, then those
    /// without a match, newest first.
    pub uses: Vec<GearUse>,
    /// Your matches that count for none of them.
    pub without: usize,
}

/// Everything configured, of each kind.
pub fn gear(db: &Path, steamid: u64) -> Result<Vec<GearUses>> {
    let store = open(db)?;
    let matches = store.player_matches(steamid, None)?;
    let of_kind = |kind| {
        let played_with = store.match_gear(steamid, kind)?;
        let uses = gear_uses(store.gear(steamid, kind)?, store.current_gear(steamid, kind)?, &matches, &played_with);
        Ok(GearUses { kind, without: matches.len() - uses.iter().map(|u| u.played.matches).sum::<usize>(), uses })
    };
    GearKind::ALL.into_iter().map(of_kind).collect()
}

fn gear_uses(
    gear: Vec<Gear>,
    current: Option<i64>,
    matches: &[PlayerMatch],
    played_with: &HashMap<i64, MatchGear>,
) -> Vec<GearUse> {
    let mut uses: Vec<GearUse> = gear
        .into_iter()
        .map(|gear| {
            let with = |m: &&PlayerMatch| played_with.get(&m.match_id).and_then(|w| w.gear) == Some(gear.id);
            let played = Played::of(&matches.iter().filter(with).collect::<Vec<_>>());
            GearUse { current: current == Some(gear.id), played, gear }
        })
        .collect();
    uses.sort_by_key(|u| std::cmp::Reverse((u.current, u.played.last)));
    uses
}

/// Save a configuration, over the one with this `id` if given. With
/// `in_use`, matches played from now on count for it.
pub fn save_gear(db: &Path, steamid: u64, id: Option<i64>, name: &str, settings: &GearSettings, in_use: bool) -> Result<()> {
    let store = open(db)?;
    let id = match id {
        Some(id) => {
            store.update_gear(steamid, id, name, settings)?;
            id
        }
        None => store.add_gear(steamid, name, settings)?,
    };
    if in_use { store.use_gear(steamid, id, now()?) } else { Ok(()) }
}

/// Have matches played from now on count for this configuration.
pub fn use_gear(db: &Path, steamid: u64, id: i64) -> Result<()> {
    open(db)?.use_gear(steamid, id, now()?)
}

/// Have every match that counts for no gear of this kind count for this one.
pub fn fill_match_gear(db: &Path, steamid: u64, kind: GearKind, id: i64) -> Result<()> {
    open(db)?.fill_match_gear(steamid, kind, id).map(|_| ())
}

pub fn delete_gear(db: &Path, steamid: u64, id: i64) -> Result<()> {
    open(db)?.delete_gear(steamid, id)
}

/// The time in Unix seconds, as matches have it.
pub fn now() -> Result<i64> {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).context("the clock is before 1970")?;
    Ok(since.as_secs() as i64)
}

/// The configurations of one kind, and which of them a match counts for.
pub struct GearChoice {
    pub kind: GearKind,
    pub gear: Vec<Gear>,
    pub with: MatchGear,
}

/// What one of your matches was played with: the kinds something is
/// configured of.
pub fn match_gear(db: &Path, steamid: u64, match_id: i64) -> Result<Vec<GearChoice>> {
    let store = open(db)?;
    let mut choices = Vec::new();
    for kind in GearKind::ALL {
        let gear = store.gear(steamid, kind)?;
        if !gear.is_empty() {
            let with = store.match_gear(steamid, kind)?.remove(&match_id).unwrap_or_default();
            choices.push(GearChoice { kind, gear, with });
        }
    }
    Ok(choices)
}

pub fn pick_match_gear(db: &Path, steamid: u64, match_id: i64, kind: GearKind, gear: Option<i64>) -> Result<()> {
    open(db)?.pick_match_gear(steamid, match_id, kind, gear)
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

/// The moment `seconds` into a round of a stored match, as a row names it:
/// what the game's clock showed. `None` when that round isn't recorded.
pub fn moment_time(db: &Path, match_id: i64, round: i32, seconds: f32) -> Result<Option<String>> {
    let Some(timeline) = open(db)?.timeline(match_id)? else { return Ok(None) };
    Ok(timeline.clock(round, seconds).map(|c| c.to_string()))
}

/// A stored match, its rounds (`None` for matches analyzed before rounds
/// were recorded), and the in-game sensitivities its players' turns show, by
/// SteamID64.
pub fn stored_match(db: &Path, id: i64) -> Result<(StoredMatch, Option<cs2_analysis::timeline::Timeline>, HashMap<u64, f64>)> {
    let store = open(db)?;
    let m = store.stored_match(id)?.with_context(|| format!("no match {id}"))?;
    let hands = store.hands(id)?.unwrap_or_default();
    Ok((m, store.timeline(id)?, hands.iter().filter_map(|h| Some((h.steamid, h.sensitivity()?))).collect()))
}

/// What a player could have done better with their smokes in a match. It may
/// read the map from the game, which takes a few seconds.
pub fn smokes(db: &Path, steamid: u64, match_id: i64) -> Result<cs2_cli::smokes::Smokes> {
    cs2_cli::smokes::smokes(&open(db)?, steamid, match_id)
}

/// The throws the finder has for a map, marked with how often they are thrown
/// in `steamid`'s matches. `None` for a map without any.
pub fn line_ups(db: &Path, steamid: u64, map: &str) -> Result<Option<cs2_cli::finder::LineUps>> {
    cs2_cli::finder::line_ups(&open(db)?, steamid, map)
}

/// Whether no match is saved. Asking doesn't create the database.
pub fn is_empty(db: &Path) -> Result<bool> {
    Ok(!db.exists() || Store::open(db)?.match_count()? == 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::timeline::{Death, RoundInfo, RoundPlayer, Timeline};

    #[test]
    fn fights_are_counted_by_side_and_place() {
        let event = |kind, side, place: Option<&str>| MapEvent {
            kind,
            at: [0.0; 3],
            side,
            place: place.map(String::from),
            weapon: "ak47".into(),
            round: 1,
            played_at: 0,
        };
        let stats = MapStats {
            map: "de_mirage".into(),
            played: Played::of(&[]),
            t: SideRounds::default(),
            ct: SideRounds::default(),
            events: vec![
                event(EventKind::Kill, Side::Ct, Some("Connector")),
                event(EventKind::Death, Side::Ct, Some("Connector")),
                event(EventKind::Death, Side::Ct, Some("Jungle")),
                event(EventKind::Death, Side::Ct, None),
                event(EventKind::Death, Side::T, Some("Connector")),
            ],
            radar: None,
        };
        assert_eq!(stats.fights(Side::Ct, Some("Connector")), Fights { kills: 1, deaths: 1 });
        assert_eq!(stats.fights(Side::Ct, None), Fights { kills: 1, deaths: 3 });
        assert_eq!(stats.fights(Side::T, Some("Jungle")), Fights::default());
    }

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
            ..Default::default()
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

    use cs2_analysis::rank::Rank;
    use cs2_analysis::{MatchResult, PlayerStats};

    /// A match played `at`, which is also its ID.
    fn played(at: i64, code: Option<&str>, result: MatchResult) -> PlayerMatch {
        PlayerMatch {
            match_id: at,
            map: "de_mirage".into(),
            tickrate: 64.0,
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
        }
    }

    #[test]
    fn the_rating_now_is_of_this_season() {
        let ranked = |at, before, wins, earlier_season| {
            let mut m = played(at, None, MatchResult::Loss);
            m.report.rank = Some(Rank { kind: Rank::PREMIER, before, after: None, wins, earlier_season });
            m
        };
        let last_season = ranked(1, 16_757, 80, true);
        assert_eq!(rating_now(&[ranked(3, 0, 2, false), ranked(2, 0, 1, false), last_season.clone()]), None, "still in placement");
        assert_eq!(rating_now(&[ranked(3, 15_000, 12, false), last_season]), Some(15_000));
        assert_eq!(rating_now(&[]), None);
    }

    #[test]
    fn flicks_that_went_wrong_are_trained_twice() {
        let flick = |size, below, miss| cs2_analysis::hand::flicks::Flick { tick: 0, target: 0, size, past: 0.0, below, miss, after: 0.0 };
        assert_eq!(flick_sizes(&[flick(5.04, 0.2, 0.5), flick(12.0, 1.4, 0.5), flick(8.0, 0.0, 3.5)]), [5.0, 12.0, 8.0, 12.0, 8.0]);
        assert!(flick_sizes(&vec![flick(5.0, 2.0, 0.0); 5000]).len() == 400, "it has to fit in an argument");
    }

    #[test]
    fn a_player_without_matches_can_still_train() {
        let dir = std::env::temp_dir().join(format!("cs2-view-trainer-{}", std::process::id()));
        let db = dir.join("matches.db");
        let read = trainer(&db, 7, 10).unwrap();
        assert!(!read.known && read.runs.is_empty() && read.habits.is_empty());
        assert_eq!((read.setup.sensitivity, read.setup.m_yaw, read.setup.db.as_deref()), (1.0, 0.022, Some(db.as_path())));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn crosshairs_group_matches_newest_first() {
        let green = "CSWJXMhDkQRUEnQ8JjbtaTfoOWaKxQKeqxRSTSVxFah6qi";
        let matches = [
            played(5, Some(green), MatchResult::Win),
            played(4, Some("CSnot-a-code"), MatchResult::Loss),
            played(3, None, MatchResult::Win),
            played(2, Some(green), MatchResult::Tie),
        ];
        let uses = crosshair_uses(&matches);
        assert_eq!(uses.len(), 2);
        let p = &uses[0].played;
        assert_eq!((p.matches, p.wins, p.ties, p.first, p.last), (2, 1, 1, 2, 5));
        assert_eq!(uses[0].crosshair.as_ref().map(|c| c.style), Some(4));
        assert!(uses[1].crosshair.is_none(), "kept, though it can't be drawn");
        assert_eq!(uses[1].played.losses, 1);
    }

    #[test]
    fn sensitivities_group_matches_newest_first_with_their_mice() {
        let matches = [5, 4, 3, 2].map(|at| played(at, None, MatchResult::Win));
        // The turns show a setting only almost exactly.
        let shown: Vec<_> = matches.iter().zip([0.5, 0.47002, 0.499999, 0.95]).collect();
        let mouse = |id, dpi| Gear { id, name: format!("Mouse {id}"), settings: GearSettings::Mouse { dpi } };
        let with = [(5, Some(1)), (4, None), (3, Some(2)), (2, Some(1))].map(|(id, gear)| (id, MatchGear { in_use: None, gear }));
        let uses = sensitivity_uses(&shown, &[mouse(1, 1600), mouse(2, 800)], &with.into_iter().collect());
        let seen: Vec<_> = uses.iter().map(|u| (u.sensitivity, u.played.matches, u.played.first, u.played.last)).collect();
        assert_eq!(seen, [(0.5, 2, 3, 5), (0.47002, 1, 4, 4), (0.95, 1, 2, 2)]);
        assert_eq!(uses[0].mice, [("Mouse 1".to_string(), 1600), ("Mouse 2".to_string(), 800)]);
        assert!(uses[1].mice.is_empty(), "no mouse saved for it");
    }

    #[test]
    fn a_sensitivity_between_two_roundings_is_one() {
        let matches = [5, 4, 3, 2].map(|at| played(at, None, MatchResult::Win));
        // The last one is a thousandth less: another setting.
        let shown: Vec<_> = matches.iter().zip([1.0624999, 1.0625001, 1.0625, 1.0615]).collect();
        let uses = sensitivity_uses(&shown, &[], &HashMap::new());
        assert_eq!(uses.iter().map(|u| u.played.matches).collect::<Vec<_>>(), [3, 1]);
    }

    #[test]
    fn gear_counts_the_matches_played_with_it_and_puts_the_current_first() {
        let mouse = |id| Gear { id, name: format!("Mouse {id}"), settings: GearSettings::Mouse { dpi: 800 } };
        let matches = [
            played(5, None, MatchResult::Win),
            played(4, None, MatchResult::Loss),
            played(3, None, MatchResult::Win),
            played(2, None, MatchResult::Win),
        ];
        let with = [(5, Some(1)), (4, Some(2)), (3, None), (2, Some(1))].map(|(id, gear)| (id, MatchGear { in_use: Some(1), gear }));
        // Newest first, as the store gives them; the current one has no match yet.
        let uses = gear_uses(vec![mouse(4), mouse(3), mouse(2), mouse(1)], Some(3), &matches, &with.into_iter().collect());
        let seen: Vec<_> = uses.iter().map(|u| (u.gear.id, u.current, u.played.matches, u.played.wins)).collect();
        assert_eq!(seen, [(3, true, 0, 0), (1, false, 2, 2), (2, false, 1, 0), (4, false, 0, 0)]);
        assert_eq!(uses[1].played.values.key("win_rate"), Some(100.0));
        assert_eq!(uses[0].played.values.key("win_rate"), None);
    }

    #[test]
    fn a_database_without_matches_is_empty() -> Result<()> {
        let db = std::env::temp_dir().join(format!("prem-track-setup-{}.db", std::process::id()));
        assert!(is_empty(&db)?, "none yet");
        assert!(!db.exists(), "asking doesn't create it");
        drop(Store::open(&db)?);
        assert!(is_empty(&db)?, "created, but nothing saved");
        std::fs::remove_file(db)?;
        Ok(())
    }
}
