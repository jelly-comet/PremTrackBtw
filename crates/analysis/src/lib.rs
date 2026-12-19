//! Analyze a CS2 demo: per-player match stats plus aim, movement and
//! utility metrics and coaching insights.
//!
//! Parsing is done by [awpy](https://docs.rs/awpy); this crate only adds the
//! analysis on top of its rows.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use awpy::{EventDatasetSelection, Parser, Round};
use serde::{Deserialize, Serialize};

pub mod engagements;
pub mod insights;
pub mod metrics;
pub mod replay;
pub mod stats;
pub mod timeline;
pub mod trends;
pub mod weapons;

pub use insights::{Area, Insight, Verdict};
pub use metrics::PlayerMetrics;
pub use stats::PlayerStats;

/// Bump when metrics or insights change, so stored matches get re-analyzed.
pub const ANALYSIS_VERSION: i32 = 4;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MatchReport {
    pub map: String,
    pub tickrate: f32,
    pub rounds: i32,
    pub duration_seconds: f32,
    /// When the match was played (Unix seconds): from Valve's `.dem.info`
    /// file when present, else the demo file's modification time.
    pub played_at: i64,
    /// Valve's match ID, from the `.dem.info` file.
    pub valve_match_id: Option<u64>,
    /// Whether a map mesh was available, so line-of-sight metrics (crosshair
    /// placement, reaction, time to damage) were computed.
    #[serde(default)]
    pub line_of_sight: bool,
    /// Players sorted by kills, then ADR.
    pub players: Vec<PlayerReport>,
    /// Every round and death (empty for matches analyzed before version 4).
    #[serde(default)]
    pub timeline: timeline::Timeline,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchResult {
    Win,
    Loss,
    Tie,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlayerReport {
    pub steamid: u64,
    pub name: String,
    /// Rounds won and lost by the player's side, counting only rounds they
    /// were in the server for.
    pub rounds_won: i32,
    pub rounds_lost: i32,
    pub result: MatchResult,
    pub stats: PlayerStats,
    pub metrics: PlayerMetrics,
    pub insights: Vec<Insight>,
    /// Leetify's numbers for this player in this match, when synced
    /// (`cs2a leetify sync`): raw fields from their API, fractions as 0–1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leetify: Option<std::collections::BTreeMap<String, f64>>,
}

impl MatchReport {
    /// Find a player by exact SteamID64, or by a case-insensitive part of
    /// their name.
    pub fn find_player(&self, query: &str) -> Option<&PlayerReport> {
        if let Ok(id) = query.parse::<u64>()
            && let Some(p) = self.players.iter().find(|p| p.steamid == id)
        {
            return Some(p);
        }
        let q = query.to_lowercase();
        self.players.iter().find(|p| p.name.to_lowercase().contains(&q))
    }
}

/// Analyze a demo. `maps_dir` holds map meshes (`<map>.mesh`); without one
/// for the demo's map, line-of-sight metrics are left empty.
pub fn analyze(path: &Path, maps_dir: Option<&Path>) -> Result<MatchReport> {
    let parser =
        Parser::from_file(path).with_context(|| format!("opening demo {}", path.display()))?;
    parser.verify().context("not a CS2 demo")?;

    let header = parser.file_header().context("reading demo header")?;
    let map = header.map_name.clone().unwrap_or_default();
    let tickrate = parser.tickrate();
    let duration_seconds = parser
        .file_info()
        .ok()
        .and_then(|i| i.playback_time)
        .unwrap_or_default();
    let info = read_match_info(path);
    let played_at = info
        .as_ref()
        .and_then(|i| i.matchtime)
        .map(i64::from)
        .or_else(|| file_mtime(path))
        .unwrap_or_default();

    // Independent passes over the demo, run side by side.
    let (inputs, (frames, places), smokes, mesh) = std::thread::scope(|scope| {
        let mesh = scope.spawn(|| match maps_dir {
            Some(dir) => engagements::load_mesh(dir, &map),
            None => Ok(None),
        });
        let mesh = mesh.join().map_err(|_| anyhow::anyhow!("mesh loading panicked"))??;
        let frames = mesh.is_some().then(|| scope.spawn(|| engagements::frames(&parser)));
        let smokes = mesh.is_some().then(|| scope.spawn(|| parser.smokes()));
        // One decode pass for rounds, roster, and fully enriched event rows.
        let inputs = parser
            .player_stats_inputs_selected(None, EventDatasetSelection::ALL)
            .context("decoding demo events")?;
        let join = |name: &str| anyhow::anyhow!("{name} pass panicked");
        let (frames, places) = match frames {
            Some(h) => h.join().map_err(|_| join("position"))?.context("reading positions")?,
            None => Default::default(),
        };
        let smokes = match smokes {
            Some(h) => h.join().map_err(|_| join("smoke"))?.context("reading smokes")?,
            None => Vec::new(),
        };
        anyhow::Ok((inputs, (frames, places), smokes, mesh))
    })?;
    let events = inputs.event_datasets();
    let rounds: Vec<&Round> = inputs.rounds().iter().filter(|r| !r.is_knife_round).collect();
    let stats = parser.player_stats_from(events, inputs.rounds(), true);

    // A second pass reads player state at every shot, just before every
    // death, and at the start of every round (to know each player's side).
    let mut ticks = metrics::snapshot_ticks(&events.shots, &events.kills);
    ticks.extend(rounds.iter().map(|r| timeline::live_tick(r)));
    let snapshots: HashMap<(i32, u64), awpy::PlayerState> = parser
        .snapshots_query(None, &ticks, 0, i32::MAX)
        .context("reading player snapshots")?
        .into_iter()
        .filter_map(|s| Some(((s.tick, s.steamid?), s)))
        .collect();

    let live_windows: Vec<(i32, i32)> = rounds
        .iter()
        .map(|r| (r.freeze_end_tick.or(r.start_tick).unwrap_or(r.end_tick), r.end_tick))
        .collect();
    let sightings = match &mesh {
        Some(mesh) => engagements::sightings(&frames, mesh, &smokes, &live_windows, tickrate),
        None => Vec::new(),
    };
    let metric_inputs = metrics::Inputs {
        tickrate,
        kills: &events.kills,
        damages: &events.damages,
        blinds: &events.blinds,
        shots: &events.shots,
        sightings: &sightings,
        live_windows: &live_windows,
        snapshots: &snapshots,
    };
    let mut players: Vec<PlayerReport> = stats
        .iter()
        .filter(|s| s.steamid != 0)
        .map(|s| {
            let stats = PlayerStats::from(s);
            let metrics = metrics::compute(&metric_inputs, s.steamid, s.rounds_played);
            let insights = insights::evaluate(&stats, &metrics);
            let (rounds_won, rounds_lost) = round_record(&rounds, &snapshots, s.steamid);
            PlayerReport {
                steamid: s.steamid,
                name: s.name.clone(),
                rounds_won,
                rounds_lost,
                result: match rounds_won.cmp(&rounds_lost) {
                    std::cmp::Ordering::Greater => MatchResult::Win,
                    std::cmp::Ordering::Less => MatchResult::Loss,
                    std::cmp::Ordering::Equal => MatchResult::Tie,
                },
                stats,
                metrics,
                insights,
                leetify: None,
            }
        })
        .collect();
    players.sort_by(|a, b| {
        b.stats
            .kills
            .cmp(&a.stats.kills)
            .then(b.stats.adr.total_cmp(&a.stats.adr))
    });

    let timeline = timeline::build(&timeline::Inputs {
        tickrate,
        rounds: &rounds,
        kills: &events.kills,
        damages: &events.damages,
        bomb: &events.bomb,
        snapshots: &snapshots,
        sightings: &sightings,
        frames: &frames,
        places: &places,
    });

    Ok(MatchReport {
        timeline,
        line_of_sight: mesh.is_some(),
        map,
        tickrate,
        rounds: rounds.len() as i32,
        duration_seconds,
        played_at,
        valve_match_id: info.and_then(|i| i.matchid),
        players,
    })
}

fn round_record(
    rounds: &[&Round],
    snapshots: &HashMap<(i32, u64), awpy::PlayerState>,
    steamid: u64,
) -> (i32, i32) {
    let sides: HashSet<&str> = ["terrorist", "counter-terrorist"].into();
    let (mut won, mut lost) = (0, 0);
    for r in rounds {
        let Some(side) = snapshots.get(&(timeline::live_tick(r), steamid)).and_then(|s| s.side) else {
            continue;
        };
        if !sides.contains(side) || !sides.contains(r.winner_side.as_str()) {
            continue;
        }
        if side == r.winner_side {
            won += 1;
        } else {
            lost += 1;
        }
    }
    (won, lost)
}

/// Valve match demos come with a `<demo>.dem.info` protobuf holding the match
/// time, match ID and scores.
fn read_match_info(demo: &Path) -> Option<awpy_proto::proto::CDataGccStrike15V2MatchInfo> {
    use prost::Message;
    let mut info_path = PathBuf::from(demo).into_os_string();
    info_path.push(".info");
    let bytes = std::fs::read(info_path).ok()?;
    awpy_proto::proto::CDataGccStrike15V2MatchInfo::decode(&bytes[..]).ok()
}

fn file_mtime(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    Some(modified.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64)
}
