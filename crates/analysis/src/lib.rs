//! Analyze a CS2 demo: per-player match stats plus aim, movement and
//! utility metrics and coaching insights.
//!
//! Parsing is done by [awpy](https://docs.rs/awpy); this crate only adds the
//! analysis on top of its rows.

use std::collections::{HashMap, HashSet};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use anyhow::{Context, Result};
use awpy::{EventDatasetSelection, Parser, Round};
use serde::{Deserialize, Serialize};

pub mod angles;
pub mod crosshair;
pub mod duels;
pub mod economy;
pub mod engagements;
mod grenades;
pub mod guns;
pub mod hand;
pub mod impact;
pub mod inputs;
pub mod insights;
pub mod metrics;
pub mod named;
pub mod replay;
mod speed;
pub mod stats;
pub mod story;
pub mod rank;
pub mod rating;
pub mod throws;
pub mod thrown;
pub mod timeline;
pub mod trends;
pub mod weapons;
pub mod win;

pub use insights::{Area, Insight, Verdict};
pub use metrics::PlayerMetrics;
pub use stats::PlayerStats;

/// Bump when metrics or insights change, so stored matches get re-analyzed.
pub const ANALYSIS_VERSION: i32 = 26;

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
    /// Whether the demo's ranks were read. When they weren't, the players
    /// have none and the match's mode isn't known.
    #[serde(default)]
    pub ranks_read: bool,
    /// Players sorted by kills, then ADR.
    pub players: Vec<PlayerReport>,
    /// Every round and death (empty for matches analyzed before version 4).
    #[serde(default)]
    pub timeline: timeline::Timeline,
    /// Every change to a player's win probability, which their impact and
    /// round swing add up from (empty before analysis version 12). Kept
    /// apart from the players: only a match's own page reads them.
    #[serde(default)]
    pub swing: Vec<impact::SwingEvent>,
    /// Each automatic gun's recoil per bullet, from every hit in the match
    /// (empty before analysis version 13). Kept apart from the players.
    #[serde(default)]
    pub recoil: Vec<guns::Trace>,
    /// Every moment of the players' hands: first shots after a run, flicks and
    /// sprays. Empty for a demo without input data, `None` when that couldn't
    /// be read and before analysis version 20. Kept apart from the players.
    #[serde(default)]
    pub hands: Option<Vec<hand::Hand>>,
    /// How every smoke, flash and fire was thrown, and the deaths a smoke
    /// could have prevented. `None` when that couldn't be read and before
    /// analysis version 23. Kept apart from the players.
    #[serde(default)]
    pub throws: Option<thrown::Throws>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MatchResult {
    Win,
    Loss,
    Tie,
}

impl MatchResult {
    /// The result of winning `won` rounds and losing `lost`.
    pub fn of(won: i32, lost: i32) -> MatchResult {
        match won.cmp(&lost) {
            std::cmp::Ordering::Greater => MatchResult::Win,
            std::cmp::Ordering::Less => MatchResult::Loss,
            std::cmp::Ordering::Equal => MatchResult::Tie,
        }
    }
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
    /// Matchmaking rank, for demos of ranked modes (analysis version 5 on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rank: Option<rank::Rank>,
    /// The crosshair share code the player had (analysis version 13 on).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crosshair: Option<String>,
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

/// The speeds of recordings that say nobody moves: see [`speed`].
fn fill_speeds(snapshots: &mut HashMap<(i32, u64), awpy::PlayerState>, positions: &engagements::Positions) {
    if snapshots.values().any(|s| s.velocity_x.unwrap_or_default() != 0.0 || s.velocity_y.unwrap_or_default() != 0.0) {
        return;
    }
    for ((tick, steamid), state) in snapshots {
        if let Some([x, y]) = positions.speed(*steamid, *tick) {
            (state.velocity_x, state.velocity_y) = (Some(x), Some(y));
        }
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

    let mesh = match maps_dir {
        Some(dir) => engagements::load_mesh(dir, &map)?,
        None => None,
    };

    // Independent passes over the demo, run side by side. The long ones,
    // positions and events, each split the demo over the cores.
    let (positions, inputs, throws, events, all_rounds, raw_events, convars) = std::thread::scope(|scope| {
        let positions = scope.spawn(|| engagements::positions(&parser));
        // What the players' mice and keys did.
        let inputs = scope.spawn(|| inputs::read(path));
        // The grenades, and their throwers as they let go of them.
        let throws = scope.spawn(|| thrown::read(&parser));
        let rounds = scope.spawn(|| timeline::rounds(&parser));
        // The raw event stream, for smokes and the recoil each hit reports.
        let raw_events = scope.spawn(|| parser.events_shared());
        // The server settings, for how long the round clock and the bomb timer run.
        let convars = scope.spawn(|| parser.convars());
        let events = parser.event_datasets_selected(EventDatasetSelection::ALL).context("decoding demo events")?;
        let join = |name: &str| anyhow::anyhow!("{name} pass panicked");
        let positions = positions.join().map_err(|_| join("position"))?;
        // These two are extras: a match is analyzed without them.
        let inputs = extra("input", inputs.join());
        let throws = extra("throw", throws.join());
        let rounds = rounds.join().map_err(|_| join("round"))?.context("reading rounds")?;
        let raw_events = raw_events.join().map_err(|_| join("event"))?;
        // The clock is an extra: without the server settings, times stay counted from the round's start.
        let convars = convars.join().map_err(|_| join("server settings"))?.ok();
        anyhow::Ok((positions, inputs, throws, events, rounds, raw_events, convars))
    })?;
    // Without a mesh, positions are an extra too: ranks and the hands come from them.
    let ranks_read = positions.is_ok();
    let mut positions = match positions {
        Err(e) if mesh.is_some() => return Err(e).context("reading positions"),
        read => read.unwrap_or_default(),
    };
    let smokes = match (&mesh, &raw_events) {
        (None, _) => Vec::new(),
        (Some(_), Ok(events)) => {
            let starts: Vec<i32> = all_rounds.iter().filter_map(|r| r.start_tick).collect();
            engagements::smokes(events, &starts)
        }
        (Some(_), Err(e)) => anyhow::bail!("reading smokes: {e}"),
    };
    let rank::Controllers { ranks, mut crosshairs } = std::mem::take(&mut positions.controllers);
    let rounds: Vec<&Round> = all_rounds.iter().filter(|r| !r.is_knife_round).collect();
    let stats = parser.player_stats_from(&events, &all_rounds, true);

    // A second pass reads player state at every shot, just before every
    // death, and when every round goes live (to know each player's side and
    // buy) and starts (their cash before buying).
    let mut ticks = metrics::snapshot_ticks(&events.shots, &events.kills);
    ticks.extend(rounds.iter().map(|r| timeline::live_tick(r)));
    ticks.extend(rounds.iter().filter_map(|r| r.start_tick));
    ticks.extend(thrown::ticks_before(&events.kills, tickrate));
    let mut snapshots: HashMap<(i32, u64), awpy::PlayerState> = parser
        .snapshots_query(None, &ticks, 0, i32::MAX)
        .context("reading player snapshots")?
        .into_iter()
        .filter_map(|s| Some(((s.tick, s.steamid?), s)))
        .collect();
    fill_speeds(&mut snapshots, &positions);

    let live_windows = timeline::live_windows(&all_rounds);
    let inputs = inputs.inspect_err(|e| eprintln!("prem-track-btw: the input data of {}: {e:#}", path.display())).ok();
    let players = hand::players(inputs.as_deref().unwrap_or_default(), &positions, &events.shots, &events.damages, &live_windows, tickrate);
    let hands = hand::read(&players, &positions);
    drop(players);
    // What the metrics and the timeline count, as the scoreboard does.
    let scored = stats::scored(&events, &all_rounds);
    let throws = throws.and_then(|raw| {
        let round = |tick: i32| rounds.iter().rposition(|r| r.start_tick.is_some_and(|start| start <= tick)).map(|i| i as i32 + 1);
        let work_out = || thrown::Throws {
            thrown: thrown::thrown(&raw, raw_events.as_deref().unwrap_or_default(), inputs.as_deref().unwrap_or_default(), round),
            open: thrown::open(&rounds, &scored.kills, &snapshots, tickrate),
        };
        extra("throw", catch_unwind(AssertUnwindSafe(|| Ok(work_out()))))
    });
    let throws = throws.inspect_err(|e| eprintln!("prem-track-btw: the throws of {}: {e:#}", path.display())).ok();
    // Whose commands are whose comes from the positions.
    let hands_read = inputs.is_some() && ranks_read;
    drop(inputs);
    // The rest reads positions only along with lines of sight.
    let engagements::Positions { frames, places, .. } = if mesh.is_some() { positions } else { Default::default() };
    let lines = match &mesh {
        Some(mesh) => engagements::lines(&frames, mesh, &smokes, &live_windows),
        None => Vec::new(),
    };
    let sightings = engagements::sightings(&lines, tickrate);
    let contacts = angles::contacts(&lines, tickrate);
    let metric_inputs = metrics::Inputs {
        tickrate,
        kills: &scored.kills,
        damages: &scored.damages,
        blinds: &scored.blinds,
        shots: &scored.shots,
        sightings: &sightings,
        contacts: &contacts,
        live_windows: &live_windows,
        snapshots: &snapshots,
    };
    let team_results = team_results(&rounds, &snapshots);
    let mut players: Vec<PlayerReport> = stats
        .iter()
        .filter(|s| s.steamid != 0)
        .map(|s| {
            let stats = PlayerStats::from(s);
            let hand = hands.get(&s.steamid).map(hand::Hand::stats).unwrap_or_default();
            let metrics = PlayerMetrics { hand, ..metrics::compute(&metric_inputs, s.steamid, s.rounds_played) };
            let insights = insights::evaluate(&stats, &metrics);
            let (rounds_won, rounds_lost) = round_record(&rounds, &snapshots, s.steamid);
            let result = MatchResult::of(rounds_won, rounds_lost);
            // The game moves a rating by the team's result, whichever rounds the player was there for.
            let rated_as = team_results.get(&s.steamid).copied().unwrap_or(result);
            PlayerReport {
                steamid: s.steamid,
                name: s.name.clone(),
                rounds_won,
                rounds_lost,
                result,
                stats,
                metrics,
                insights,
                rank: ranks.get(&s.steamid).map(|r| r.rank(rated_as)),
                crosshair: crosshairs.remove(&s.steamid),
            }
        })
        .collect();
    players.sort_by(|a, b| {
        b.stats
            .kills
            .cmp(&a.stats.kills)
            .then(b.stats.adr.total_cmp(&a.stats.adr))
    });

    let timeline_inputs = timeline::Inputs {
        tickrate,
        rounds: &rounds,
        kills: &scored.kills,
        damages: &scored.damages,
        bomb: &events.bomb,
        snapshots: &snapshots,
        sightings: &sightings,
        contacts: &contacts,
        frames: &frames,
        places: &places,
    };
    let timers = convars.as_deref().map(replay::Timers::of);
    let timeline = timeline::Timeline { timers, ..timeline::build(&timeline_inputs) };
    let (impact, swing) = impact::compute(&timeline_inputs);
    let ratings = rating::compute(&timeline, &players.iter().map(|p| (p.steamid, &p.stats)).collect(), &impact);
    for p in &mut players {
        p.metrics.impact = impact.get(&p.steamid).copied().unwrap_or_default();
        p.metrics.rating = ratings.get(&p.steamid).copied().unwrap_or_default();
    }

    // An extra too: without the raw events there is no pattern.
    let recoil = guns::patterns(raw_events.as_deref().unwrap_or_default(), &events.damages);

    let mut hands: Vec<hand::Hand> = hands.into_values().collect();
    hands.sort_unstable_by_key(|h| h.steamid);

    Ok(MatchReport {
        hands: hands_read.then_some(hands),
        throws,
        recoil,
        timeline,
        line_of_sight: mesh.is_some(),
        map,
        tickrate,
        rounds: rounds.len() as i32,
        duration_seconds,
        played_at,
        valve_match_id: info.and_then(|i| i.matchid),
        ranks_read,
        players,
        swing,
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

/// How the match ended for each player's team. A player's own record
/// ([`round_record`]) only has the rounds they were connected for, so it can
/// say they won a match their team lost.
fn team_results(
    rounds: &[&Round],
    snapshots: &HashMap<(i32, u64), awpy::PlayerState>,
) -> HashMap<u64, MatchResult> {
    // Teams swap sides at half time, so follow the players: whoever shares a
    // side with a player already placed is on that player's team.
    let mut teams: HashMap<u64, usize> = HashMap::new();
    let mut won = [0; 2];
    for r in rounds {
        let live = timeline::live_tick(r);
        let mut present: Vec<(u64, &str)> = snapshots
            .iter()
            .filter(|((tick, _), s)| *tick == live && !timeline::side(s.side).is_empty())
            .map(|((_, steamid), s)| (*steamid, timeline::side(s.side)))
            .collect();
        if present.is_empty() {
            continue;
        }
        present.sort_unstable();
        let placed = present.iter().find_map(|(id, side)| Some((*side, *teams.get(id)?)));
        let (side, team) = placed.unwrap_or(("T", 0));
        for (id, theirs) in &present {
            teams.entry(*id).or_insert(if *theirs == side { team } else { 1 - team });
        }
        match timeline::side(Some(r.winner_side.as_str())) {
            "" => {}
            winner => won[if winner == side { team } else { 1 - team }] += 1,
        }
    }
    teams.into_iter().map(|(id, team)| (id, MatchResult::of(won[team], won[1 - team]))).collect()
}

/// What a pass that a match can do without came to: a panic is an error like any other.
fn extra<T>(name: &str, done: std::thread::Result<Result<T>>) -> Result<T> {
    done.unwrap_or_else(|_| Err(anyhow::anyhow!("{name} pass panicked")))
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

#[cfg(test)]
mod tests {
    use super::*;
    use awpy::PlayerState;

    #[test]
    fn a_panic_in_an_extra_is_an_error_of_that_extra() {
        let run = |f: fn() -> Result<i32>| extra("throw", std::thread::spawn(f).join()).map_err(|e| e.to_string());
        assert_eq!(run(|| Ok(3)), Ok(3));
        assert_eq!(run(|| anyhow::bail!("no throws")), Err("no throws".into()));
        assert_eq!(run(|| panic!("bad demo")), Err("throw pass panicked".into()));
    }

    const T: &str = "terrorist";
    const CT: &str = "counter-terrorist";

    #[test]
    fn a_team_result_counts_the_rounds_a_player_missed() {
        // Players 1 and 2 against 8, swapping sides after round 2. Player 2
        // is gone for rounds 2 to 4, which their team loses.
        let round = |n: i32, winner: &str| Round {
            round_num: n,
            start_tick: Some(n * 1000),
            freeze_end_tick: Some(n * 1000 + 100),
            end_tick: n * 1000 + 900,
            winner_side: winner.into(),
            ..Default::default()
        };
        let rounds = [round(1, T), round(2, CT), round(3, T), round(4, T), round(5, CT)];
        let rounds: Vec<&Round> = rounds.iter().collect();
        let mut snapshots = HashMap::new();
        for r in &rounds {
            let (ours, theirs) = if r.round_num <= 2 { (T, CT) } else { (CT, T) };
            let tick = timeline::live_tick(r);
            let mut add = |steamid: u64, side: &'static str| {
                let state = PlayerState { tick, steamid: Some(steamid), side: Some(side), health: 100, ..Default::default() };
                snapshots.insert((tick, steamid), state);
            };
            add(1, ours);
            add(8, theirs);
            if !(2..=4).contains(&r.round_num) {
                add(2, ours);
            }
        }

        assert_eq!(round_record(&rounds, &snapshots, 1), (2, 3));
        assert_eq!(round_record(&rounds, &snapshots, 2), (2, 0), "only the rounds they were there for");
        let results = team_results(&rounds, &snapshots);
        assert_eq!(results[&1], MatchResult::Loss);
        assert_eq!(results[&2], MatchResult::Loss, "their team lost 2-3");
        assert_eq!(results[&8], MatchResult::Win);
    }
}
