//! Fetching your new CS2 matchmaking demos from Valve.
//!
//! 1. Walk your share codes with the Steam Web API ([`webapi`]).
//! 2. Ask CS2's Game Coordinator for each match's replay link ([`gc`]).
//! 3. Download and unpack the demo ([`download`]).
//!
//! [`run_recent`] instead asks the Game Coordinator for your recent matches
//! (CS2's "Your Matches" list), which also reaches matches from before your
//! known share code, as long as Valve still keeps their demos.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};

pub mod config;
pub mod download;
pub mod gc;
pub mod sharecode;
mod unbzip;
pub mod webapi;

use config::{Config, MAX_ATTEMPTS, State};
use gc::{GcClient, LoginFiles};
use sharecode::ShareCode;

pub struct Paths {
    /// `fetch.toml`, written by the user.
    pub config: PathBuf,
    /// Progress between runs.
    pub state: PathBuf,
    /// Where demos are saved.
    pub demos: PathBuf,
    pub login: LoginFiles,
    /// Finds the installed CS2's `steam.inf`, for its client version. Only
    /// called to connect: it can look on other drives, which may be asleep.
    pub steam_inf: fn() -> Option<PathBuf>,
}

/// `ClientVersion` from a CS2 `steam.inf`.
pub fn client_version(steam_inf: &std::path::Path) -> Option<u32> {
    std::fs::read_to_string(steam_inf)
        .ok()?
        .lines()
        .find_map(|l| l.trim().strip_prefix("ClientVersion="))?
        .trim()
        .parse()
        .ok()
}

/// Ask the Steam Web API once with these settings, to show that the API key,
/// auth code and share code work together. True if Steam knows of a match
/// after the share code.
pub fn check(config: &Config, default_steam_id: Option<u64>) -> Result<bool> {
    let missing = config.missing_for_web_api();
    if !missing.is_empty() {
        anyhow::bail!("fill in {} first", missing.join(", "));
    }
    ShareCode::parse(&config.known_share_code).context("the share code isn't valid")?;
    let steam_id = config
        .steam_id
        .or(default_steam_id)
        .context("couldn't tell which Steam account is yours; fill in your SteamID64")?;
    let creds = webapi::Credentials { api_key: &config.steam_api_key, steam_id, auth_code: &config.auth_code };
    Ok(webapi::next_code(&creds, &config.known_share_code)?.is_some())
}

#[derive(Debug, Default)]
pub struct Outcome {
    pub downloaded: Vec<PathBuf>,
    /// Share code and reason, for matches that couldn't be fetched this run.
    pub failed: Vec<(String, String)>,
    /// Why a first run couldn't get your recent matches, and what happens next.
    pub recent_error: Option<String>,
}

/// Find new matches and download their demos. `default_steam_id` is used
/// when the config doesn't name one; `ask_password` is only called when no
/// saved login works.
/// With `from`, walk from that (older) share code instead of the last one
/// seen, to pick up earlier matches. Matches whose Valve match ID is in
/// `known` are skipped. `progress` is told how many of the matches to
/// download are done.
/// With none known, this is a first run: the known share code is usually that
/// of the latest match, so walking on from it would find that one only. Then
/// the recent matches the Game Coordinator lists are fetched too, by a later
/// run if it doesn't send the list. `saves` says whether the caller saves the
/// matches: else none is ever known, and the list is fetched only once.
/// The first run for another account than the last run's is a first run too.
pub fn run(
    paths: &Paths,
    default_steam_id: Option<u64>,
    from: Option<&str>,
    known: &std::collections::HashSet<u64>,
    saves: bool,
    ask_password: impl FnOnce() -> Result<String>,
    progress: impl Fn(usize, usize),
) -> Result<Outcome> {
    let config = Config::load_or_create(&paths.config)?;
    let steam_id = config
        .steam_id
        .or(default_steam_id)
        .context("couldn't tell which Steam account is yours; set steam_id in fetch.toml")?;
    let mut state = State::load(&paths.state)?.for_account(steam_id);

    let is_new = |code: &str| ShareCode::parse(code).map_or(true, |c| !known.contains(&c.match_id));
    // First run (or --from): start from that match, and fetch it too.
    let start = match (from, &state.last_share_code) {
        (Some(code), _) => {
            ShareCode::parse(code).context("--from isn't a valid share code")?;
            if is_new(code) {
                state.enqueue(code);
            }
            code.to_string()
        }
        (None, Some(code)) => code.clone(),
        (None, None) => {
            if is_new(&config.known_share_code) {
                state.enqueue(&config.known_share_code);
            }
            config.known_share_code.clone()
        }
    };
    println!("Checking Steam for new matches…");
    let creds = webapi::Credentials {
        api_key: &config.steam_api_key,
        steam_id,
        auth_code: &config.auth_code,
    };
    let new_codes = webapi::codes_after(&creds, &start)?;
    for code in new_codes.iter().filter(|c| is_new(c)) {
        state.enqueue(code);
    }
    // Never move backwards: a --from walk that finds nothing keeps the old position.
    match new_codes.last() {
        Some(last) => state.last_share_code = Some(last.clone()),
        None if from.is_none() || state.last_share_code.is_none() => state.last_share_code = Some(start),
        None => {}
    }
    let first = from.is_none() && state.owe_recent(known.is_empty(), saves);
    state.save(&paths.state)?;

    let mut outcome = Outcome::default();
    if state.pending.is_empty() && !first {
        println!("No new matches.");
        return Ok(outcome);
    }
    println!(
        "{} match(es) to fetch{}. Connecting to CS2's Game Coordinator as {}…",
        state.pending.len(),
        if first { ", and your recent ones" } else { "" },
        config.account_name
    );

    let runtime = tokio::runtime::Runtime::new()?;
    let (codes, infos, recent, gc_answers) = runtime.block_on(async {
        let files = &paths.login;
        let version = (paths.steam_inf)().as_deref().and_then(client_version);
        let client = GcClient::connect(&config.account_name, files, version, ask_password).await?;
        let listed = if first { Some(client.recent_matches(steam_id).await) } else { None };
        let mut recent = Vec::new();
        if let Some(Ok(matches)) = &listed {
            recent = enqueue_recent(&mut state, matches, known);
            state.recent_asked(true, true);
            state.save(&paths.state)?;
        }
        let codes: Vec<String> = state.pending.iter().map(|p| p.share_code.clone()).collect();
        let mut infos = Vec::new();
        for code in &codes {
            let info = match ShareCode::parse(code) {
                // The list has the same details.
                Ok(parsed) => match listed.iter().flatten().flatten().find(|m| m.matchid == Some(parsed.match_id)) {
                    Some(info) => Ok(info.clone()),
                    None => client.match_info(&parsed).await,
                },
                Err(e) => Err(e),
            };
            infos.push(info);
        }
        // No answer for any match: either they are all too old, or the Game
        // Coordinator is down. It always answers for your recent matches, so
        // ask for those to tell the two apart.
        let gc_answers = infos.iter().any(Result::is_ok)
            || match &listed {
                Some(listed) => listed.is_ok(),
                None => client.recent_matches(steam_id).await.is_ok(),
            };
        if let Some(Err(e)) = &listed {
            state.recent_asked(false, gc_answers);
            state.save(&paths.state)?;
            let next = match state.recent {
                config::Recent::Owed { .. } => "the next sync or fetch asks again",
                _ => "run `prem-track-btw fetch --recent` to ask again",
            };
            let why = format!("{e:#}; {next}");
            println!("Couldn't fetch your recent matches: {why}");
            outcome.recent_error = Some(why);
        }
        anyhow::Ok((codes, infos, recent, gc_answers))
    })?;
    // Dropping the runtime ends the Steam session before the slow downloads.
    drop(runtime);

    for (i, (code, info)) in codes.iter().zip(infos).enumerate() {
        progress(i, codes.len());
        // The match isn't to blame for an outage: it keeps its tries.
        let outage = info.is_err() && !gc_answers;
        let result = info.and_then(|info| {
            let url = gc::replay_url(&info).context("the match has no demo link")?;
            let started = Instant::now();
            print!("  {code}  downloading… ");
            let path = download::download(&url, &info, &paths.demos)?;
            let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
            println!("{:.0} MB in {:.0?}", size as f64 / 1e6, started.elapsed());
            Ok(path)
        });
        let entry = state.pending.iter_mut().find(|p| &p.share_code == code);
        match result {
            Ok(path) => {
                state.pending.retain(|p| &p.share_code != code);
                outcome.downloaded.push(path);
            }
            Err(e) => {
                let reason = format!("{e:#}");
                println!("  {code}  failed: {reason}");
                if let Some(p) = entry.filter(|_| !outage) {
                    // An expired demo won't come back; don't retry it.
                    p.attempts = if download::is_expired(&reason) { MAX_ATTEMPTS } else { p.attempts + 1 };
                }
                state.pending.retain(|p| p.attempts < MAX_ATTEMPTS);
                // Nobody asked for this one: that its demo is gone is no failure.
                if !(recent.contains(code) && download::is_expired(&reason)) {
                    outcome.failed.push((code.clone(), reason));
                }
            }
        }
        state.save(&paths.state)?;
    }
    Ok(outcome)
}

/// Queue the `listed` matches that have a demo link, unless they are queued
/// already or in `known`. Returns the share codes it added.
fn enqueue_recent(state: &mut State, listed: &[gc::MatchInfo], known: &std::collections::HashSet<u64>) -> Vec<String> {
    let queued: Vec<u64> =
        state.pending.iter().filter_map(|p| ShareCode::parse(&p.share_code).ok()).map(|c| c.match_id).collect();
    let mut added = Vec::new();
    for info in listed.iter().filter(|info| gc::replay_url(info).is_some()) {
        match ShareCode::of_match(info) {
            Some(code) if queued.contains(&code.match_id) || known.contains(&code.match_id) => {}
            Some(code) => {
                let code = code.to_string();
                state.enqueue(&code);
                added.push(code);
            }
            None => eprintln!("Skipped recent match {}: its share code can't be told", info.matchid.unwrap_or_default()),
        }
    }
    added
}

/// Download every recent match the Game Coordinator still has a demo for,
/// except those whose Valve match ID is in `known` (already saved).
pub fn run_recent(
    paths: &Paths,
    default_steam_id: Option<u64>,
    known: &std::collections::HashSet<u64>,
    ask_password: impl FnOnce() -> Result<String>,
) -> Result<Outcome> {
    let config = Config::load_or_create(&paths.config)?;
    let steam_id = config
        .steam_id
        .or(default_steam_id)
        .context("couldn't tell which Steam account is yours; set steam_id in fetch.toml")?;
    println!("Asking CS2's Game Coordinator for your recent matches as {}…", config.account_name);
    let runtime = tokio::runtime::Runtime::new()?;
    let matches = runtime.block_on(async {
        let version = (paths.steam_inf)().as_deref().and_then(client_version);
        let client = GcClient::connect(&config.account_name, &paths.login, version, ask_password).await?;
        client.recent_matches(steam_id).await
    })?;
    drop(runtime);

    let mut outcome = Outcome::default();
    let (mut saved, mut expired) = (0, 0);
    println!("Valve lists {} recent match(es)", matches.len());
    for info in &matches {
        let id = info.matchid.unwrap_or_default();
        if known.contains(&id) {
            saved += 1;
            continue;
        }
        let Some(url) = gc::replay_url(info) else {
            expired += 1;
            continue;
        };
        let started = Instant::now();
        print!("  match {id}  downloading… ");
        match download::download(&url, info, &paths.demos) {
            Ok(path) => {
                let size = std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0);
                println!("{:.0} MB in {:.0?}", size as f64 / 1e6, started.elapsed());
                outcome.downloaded.push(path);
            }
            Err(e) => {
                let reason = format!("{e:#}");
                if download::is_expired(&reason) {
                    println!("demo expired");
                    expired += 1;
                } else {
                    println!("failed: {reason}");
                    outcome.failed.push((id.to_string(), reason));
                }
            }
        }
    }
    println!(
        "{} downloaded, {saved} already saved, {expired} without a demo any more (Valve deletes them after a few weeks)",
        outcome.downloaded.len()
    );
    Ok(outcome)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A listed match, with a demo link unless `demo` is false.
    fn listed(match_id: u64, demo: bool) -> gc::MatchInfo {
        let mut info = gc::MatchInfo::new();
        info.set_matchid(match_id);
        let mut round = steam_vent_proto::csgo::cstrike15_gcmessages::CMsgGCCStrike15_v2_MatchmakingServerRoundStats::new();
        round.set_reservationid(match_id + 1);
        if demo {
            round.set_map(format!("http://replay1.valve.net/730/{match_id}_1.dem.bz2"));
        }
        info.roundstatsall.push(round);
        info.watchablematchinfo.mut_or_insert_default().set_tv_port(7);
        info
    }

    #[test]
    fn queues_recent_matches_once_and_only_with_a_demo() {
        let mut state = State::default();
        // The known share code's match. Its token differs, the match doesn't.
        state.enqueue(&ShareCode { match_id: 10, outcome_id: 11, token: 9 }.to_string());
        let added = enqueue_recent(&mut state, &[listed(10, true), listed(20, true), listed(30, false), listed(40, true)], &[40].into());
        assert_eq!(added, [ShareCode { match_id: 20, outcome_id: 21, token: 7 }.to_string()]);
        assert_eq!(state.pending.len(), 2);
        assert_eq!(state.pending[1].share_code, added[0]);
        // Asked again after a run that failed: nothing is queued twice.
        assert!(enqueue_recent(&mut state, &[listed(10, true), listed(20, true)], &Default::default()).is_empty());
    }

    #[test]
    fn reads_client_version_from_steam_inf() {
        let path = std::env::temp_dir().join(format!("cs2-steam-inf-{}", std::process::id()));
        std::fs::write(&path, "ClientVersion=2000955\nServerVersion=2000955\nappID=730\n").unwrap();
        assert_eq!(client_version(&path), Some(2000955));
        std::fs::remove_file(path).unwrap();
    }
}
