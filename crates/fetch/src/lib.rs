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
    /// The installed CS2's `steam.inf`, for its client version.
    pub steam_inf: Option<PathBuf>,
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
}

/// Find new matches and download their demos. `default_steam_id` is used
/// when the config doesn't name one; `ask_password` is only called when no
/// saved login works.
/// With `from`, walk from that (older) share code instead of the last one
/// seen, to pick up earlier matches. Matches whose Valve match ID is in
/// `known` are skipped.
pub fn run(
    paths: &Paths,
    default_steam_id: Option<u64>,
    from: Option<&str>,
    known: &std::collections::HashSet<u64>,
    ask_password: impl FnOnce() -> Result<String>,
) -> Result<Outcome> {
    let config = Config::load_or_create(&paths.config)?;
    let steam_id = config
        .steam_id
        .or(default_steam_id)
        .context("couldn't tell which Steam account is yours; set steam_id in fetch.toml")?;
    let mut state = State::load(&paths.state)?;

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
            state.enqueue(&config.known_share_code);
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
    state.save(&paths.state)?;

    let mut outcome = Outcome::default();
    if state.pending.is_empty() {
        println!("No new matches.");
        return Ok(outcome);
    }
    println!(
        "{} match(es) to fetch. Connecting to CS2's Game Coordinator as {}…",
        state.pending.len(),
        config.account_name
    );

    let codes: Vec<String> = state.pending.iter().map(|p| p.share_code.clone()).collect();
    let runtime = tokio::runtime::Runtime::new()?;
    let (infos, gc_answers) = runtime.block_on(async {
        let files = &paths.login;
        let version = paths.steam_inf.as_deref().and_then(client_version);
        let client = GcClient::connect(&config.account_name, files, version, ask_password).await?;
        let mut infos = Vec::new();
        for code in &codes {
            let info = match ShareCode::parse(code) {
                Ok(parsed) => client.match_info(&parsed).await,
                Err(e) => Err(e),
            };
            infos.push(info);
        }
        // No answer for any match: either they are all too old, or the Game
        // Coordinator is down. It always answers for your recent matches, so
        // ask for those to tell the two apart.
        let gc_answers = infos.iter().any(Result::is_ok) || client.recent_matches(steam_id).await.is_ok();
        anyhow::Ok((infos, gc_answers))
    })?;
    // Dropping the runtime ends the Steam session before the slow downloads.
    drop(runtime);

    for (code, info) in codes.iter().zip(infos) {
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
                outcome.failed.push((code.clone(), reason));
            }
        }
        state.save(&paths.state)?;
    }
    Ok(outcome)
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
        let version = paths.steam_inf.as_deref().and_then(client_version);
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
    #[test]
    fn reads_client_version_from_steam_inf() {
        let path = std::env::temp_dir().join(format!("cs2-steam-inf-{}", std::process::id()));
        std::fs::write(&path, "ClientVersion=2000955\nServerVersion=2000955\nappID=730\n").unwrap();
        assert_eq!(super::client_version(&path), Some(2000955));
        std::fs::remove_file(path).unwrap();
    }
}
