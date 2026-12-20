//! Everything the pages show, read from the match database on a worker
//! thread. Nothing here touches GTK, so it can all be sent between threads.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cs2_analysis::PlayerReport;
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
    /// Every metric pooled over `reports`, like `cs2a trends`: accuracy over 10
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
}

pub struct Summary {
    pub steamid: u64,
    pub name: String,
    /// Newest first.
    pub matches: Vec<MatchRow>,
    pub last5: Values,
    pub last10: Values,
    pub previous10: Values,
    pub all: Values,
}

pub fn summary(db: &Path, steamid: u64) -> Result<Summary> {
    let store = Store::open(db)?;
    let matches = store.player_matches(steamid, None)?;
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
        })
        .collect();
    Ok(Summary {
        steamid,
        name,
        last5: window(0, 5),
        last10: window(0, 10),
        previous10: window(10, 20),
        all: window(0, reports.len()),
        matches: rows,
    })
}

/// A stored match, and which of its two teams (0 or 1) each player was on
/// (empty for matches analyzed before rounds were recorded).
pub fn stored_match(db: &Path, id: i64) -> Result<(StoredMatch, Teams)> {
    let store = Store::open(db)?;
    let m = store.stored_match(id)?.with_context(|| format!("no match {id}"))?;
    let teams = store.timeline(id)?.map(|t| teams(&t)).unwrap_or_default();
    Ok((m, teams))
}

pub type Teams = std::collections::HashMap<u64, u8>;

/// Teams swap sides at half time, so follow the players: whoever shares a
/// side with a player already placed is on that player's team.
fn teams(timeline: &cs2_analysis::timeline::Timeline) -> Teams {
    let mut teams = Teams::new();
    for round in &timeline.rounds {
        let anchor = round.players.iter().find_map(|p| Some((p.side.as_str(), *teams.get(&p.steamid)?)));
        let (side, team) = anchor.unwrap_or(("T", 0));
        for p in &round.players {
            teams.entry(p.steamid).or_insert(if p.side == side { team } else { 1 - team });
        }
    }
    teams
}

pub fn players(db: &Path) -> Result<Vec<KnownPlayer>> {
    Store::open(db)?.players("", 200)
}

/// A SteamID64, or the saved player whose name matches.
pub fn find_player(db: &Path, query: &str) -> Result<(u64, String)> {
    let store = Store::open(db)?;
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
    pub groups: Vec<Group>,
}

pub fn comparison(db: &Path, steamid: u64, mode: Mode, last: usize) -> Result<Comparison> {
    let store = Store::open(db)?;
    let mine = store.player_matches(steamid, Some(last))?;
    let b = compare::baselines(&store, steamid, mode)?;
    Ok(Comparison {
        title: b.title,
        single_player: matches!(mode, Mode::Player(_)),
        min_players: b.min_players,
        you_matches: mine.len(),
        you: Values::of(mine.iter().map(|m| &m.report)),
        groups: b
            .groups
            .iter()
            .map(|g| Group {
                label: g.label.clone(),
                players: g.reports.len(),
                matches: g.matches,
                enough: !g.reports.is_empty() && g.reports.len() >= b.min_players,
                values: Values::of(&g.reports),
            })
            .collect(),
    })
}

/// Reference lines for the trend charts: your lobbies, FACEIT levels and
/// level-10 Elo bands that have enough data.
pub fn references(db: &Path, steamid: u64) -> Result<Vec<Group>> {
    let mut out = Vec::new();
    for (mode, prefix) in [(Mode::Lobbies, ""), (Mode::Levels(None), ""), (Mode::Elo, "L10 ")] {
        for mut g in comparison(db, steamid, mode, 1)?.groups.into_iter().filter(|g| g.enough) {
            g.label = format!("{prefix}{}", g.label);
            out.push(g);
        }
    }
    Ok(out)
}

pub struct Skills {
    pub report: skills::Report,
    /// Groups with enough data, and their player-matches.
    pub groups: Vec<(String, String, usize)>,
}

pub fn skills(db: &Path, steamid: u64, group: &str, last: usize) -> Result<Skills> {
    let store = Store::open(db)?;
    let groups = skills::available_groups(&store, steamid)?
        .into_iter()
        .map(|(g, n)| (g.id, g.label, n))
        .collect();
    let choice = skills::group_choice(group, steamid).or_else(|_| skills::group_choice("lobbies", steamid))?;
    Ok(Skills { report: skills::report(&store, steamid, choice, last)?, groups })
}

/// Leetify's overall ratings, or `None` without an API key.
pub fn leetify(steamid: u64) -> Result<Option<cs2_fetch::leetify::Profile>> {
    match cs2_cli::leetify::client()? {
        Some(client) => Ok(Some(client.profile(steamid)?)),
        None => Ok(None),
    }
}

/// What the match page's "AI review" group has to show.
pub enum ReviewState {
    /// There is nothing to write one with: neither Claude Code nor a local model.
    NoEngine(String),
    /// None written yet; `engine` would write it.
    Ready(cs2_cli::review::Engine),
    Saved(cs2_cli::review::Written),
}

/// The match is compared the way `cs2a review` does by default, so both
/// share their saved reviews.
fn review_facts(
    store: &Store,
    match_id: i64,
    steamid: u64,
    engine: &cs2_cli::review::Engine,
) -> Result<cs2_cli::review::Facts> {
    use cs2_cli::review::{Which, facts};
    facts(store, steamid, Which::Id(match_id), &skills::group_choice("lobbies", steamid)?, 10, engine.depth())
}

/// The engine for the model picked in the app, or the default when none is
/// picked or the pick is gone (a local model that was removed, say).
pub fn review_engine(model: Option<&str>) -> Result<cs2_cli::review::Engine> {
    use cs2_cli::review::Engine;
    model.and_then(|m| Engine::resolve(Some(m)).ok()).map_or_else(|| Engine::resolve(None), Ok)
}

pub fn review_state(db: &Path, match_id: i64, steamid: u64, model: Option<&str>) -> Result<ReviewState> {
    let engine = match review_engine(model) {
        Ok(engine) => engine,
        Err(e) => return Ok(ReviewState::NoEngine(format!("{e:#}"))),
    };
    let store = Store::open(db)?;
    let facts = review_facts(&store, match_id, steamid, &engine)?;
    Ok(match cs2_cli::review::saved(&store, &facts, &engine)? {
        Some(written) => ReviewState::Saved(written),
        None => ReviewState::Ready(engine),
    })
}

/// Write and save a new review, counting the pieces of text a local model
/// has written in `progress` (Claude answers all at once).
pub fn write_review(
    db: &Path,
    match_id: i64,
    steamid: u64,
    engine: &cs2_cli::review::Engine,
    progress: &std::sync::atomic::AtomicUsize,
) -> Result<cs2_cli::review::Written> {
    let store = Store::open(db)?;
    let facts = review_facts(&store, match_id, steamid, engine)?;
    cs2_cli::review::write(&store, &facts, engine, |_| {
        progress.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    })
}

/// One round of a match's demo, ready to replay on the map's radar.
pub struct ReplayData {
    pub replay: cs2_analysis::replay::Replay,
    pub radar: cs2_cli::maps::Radar,
    pub demo: PathBuf,
}

/// Read round `round` of a stored match from its demo, downloading the radar
/// images the first time.
pub fn replay(db: &Path, match_id: i64, round: i32) -> Result<ReplayData> {
    let demo = Store::open(db)?.demo_path(match_id)?.context("this match is no longer saved")?;
    let demo = PathBuf::from(demo);
    if !demo.exists() {
        bail!("the demo file is gone: {}", demo.display());
    }
    let maps = cs2_cli::maps::default_dir()?;
    let radars = std::thread::spawn({
        let maps = maps.clone();
        move || cs2_cli::maps::ensure_radars(&maps)
    });
    let replay = cs2_analysis::replay::load(&demo, round)?;
    radars.join().map_err(|_| anyhow::anyhow!("downloading radar images crashed"))?.context("downloading radar images")?;
    let radar = cs2_cli::maps::radar(&maps, &replay.map)
        .with_context(|| format!("there is no radar image for {}", replay.map))?;
    Ok(ReplayData { replay, radar, demo })
}
