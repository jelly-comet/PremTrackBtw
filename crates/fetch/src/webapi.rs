//! Finding new match share codes with the Steam Web API.
//!
//! `ICSGOPlayers_730/GetNextMatchSharingCode` takes one of your share codes
//! and returns the next one, so walking it from a known code lists every
//! match since. It needs your Web API key and your match-history
//! authentication code.

use anyhow::{Result, bail};
use serde::Deserialize;

const URL: &str = "https://api.steampowered.com/ICSGOPlayers_730/GetNextMatchSharingCode/v1";
/// Stop after this many codes in one run, as a guard against loops. The
/// next run goes on from the last one.
const MAX_CODES: usize = 100;

pub struct Credentials<'a> {
    pub api_key: &'a str,
    pub steam_id: u64,
    pub auth_code: &'a str,
}

#[derive(Deserialize)]
struct Response {
    result: ResultBody,
}

#[derive(Deserialize)]
struct ResultBody {
    nextcode: String,
}

/// The share code after `known`, or `None` when `known` is your latest match.
pub fn next_code(creds: &Credentials, known: &str) -> Result<Option<String>> {
    let steam_id = creds.steam_id.to_string();
    let response = ureq::get(URL)
        .query("key", creds.api_key)
        .query("steamid", &steam_id)
        .query("steamidkey", creds.auth_code)
        .query("knowncode", known)
        .config()
        .http_status_as_error(false)
        .build()
        .call();
    // Errors are rewritten so they never echo the URL, which holds your keys.
    let mut response = match response {
        Ok(r) => r,
        Err(e) => bail!("couldn't reach the Steam Web API ({})", error_kind(&e)),
    };
    match response.status().as_u16() {
        200 | 202 => {}
        403 => bail!(
            "Steam rejected the request (403): check the Steam Web API key and the match \
             history authentication code, and that the SteamID64 is the account the code belongs to"
        ),
        412 => bail!(
            "Steam doesn't accept the share code {known} (412): it must be from one of \
             your own matches"
        ),
        429 => bail!("Steam is rate limiting requests (429); try again in a few minutes"),
        status => bail!("the Steam Web API answered with HTTP {status}"),
    }
    let body: Response = match response.body_mut().read_json() {
        Ok(b) => b,
        Err(e) => bail!("unexpected answer from the Steam Web API ({})", error_kind(&e)),
    };
    let next = body.result.nextcode;
    Ok((next != "n/a" && !next.is_empty()).then_some(next))
}

/// The share codes after `known`, oldest first: at most [`MAX_CODES`] of them.
pub fn codes_after(creds: &Credentials, known: &str) -> Result<Vec<String>> {
    let mut codes = Vec::new();
    let mut current = known.to_string();
    loop {
        // Steam rate-limits this endpoint; pace requests and wait out a 429.
        if !codes.is_empty() {
            std::thread::sleep(PACE);
        }
        let mut retries = 0;
        let next = loop {
            match next_code(creds, &current) {
                Err(e) if e.to_string().contains("(429)") && retries < MAX_RETRIES => {
                    retries += 1;
                    eprintln!("  Steam asks us to slow down; waiting {}s…", RATE_LIMIT_WAIT.as_secs());
                    std::thread::sleep(RATE_LIMIT_WAIT);
                }
                other => break other?,
            }
        };
        let Some(next) = next else { break };
        codes.push(next.clone());
        if codes.len() >= MAX_CODES {
            eprintln!("  Stopping at {MAX_CODES} matches for this run; fetch again for the ones after them.");
            break;
        }
        if codes.len() % 10 == 0 {
            eprintln!("  {} matches found so far…", codes.len());
        }
        current = next;
    }
    Ok(codes)
}

const PACE: std::time::Duration = std::time::Duration::from_millis(1500);
const RATE_LIMIT_WAIT: std::time::Duration = std::time::Duration::from_secs(60);
const MAX_RETRIES: u32 = 5;

/// A short description of a request error that can't contain the URL.
fn error_kind(e: &ureq::Error) -> &'static str {
    match e {
        ureq::Error::Timeout(_) => "timed out",
        ureq::Error::HostNotFound => "host not found",
        ureq::Error::ConnectionFailed => "connection failed",
        ureq::Error::Io(_) => "network error",
        ureq::Error::Json(_) => "invalid JSON",
        ureq::Error::Tls(_) => "TLS error",
        _ => "request failed",
    }
}
