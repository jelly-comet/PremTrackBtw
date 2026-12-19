//! Finding new match share codes with the Steam Web API.
//!
//! `ICSGOPlayers_730/GetNextMatchSharingCode` takes one of your share codes
//! and returns the next one, so walking it from a known code lists every
//! match since. It needs your Web API key and your match-history
//! authentication code.

use anyhow::{Result, bail};
use serde::Deserialize;

const URL: &str = "https://api.steampowered.com/ICSGOPlayers_730/GetNextMatchSharingCode/v1";
/// Stop after this many codes in one run, as a guard against loops.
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
            "Steam rejected the request (403): check `steam_api_key` and `auth_code`, \
             and that `steam_id` is the account the auth code belongs to"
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

/// Every share code after `known`, oldest first.
pub fn codes_after(creds: &Credentials, known: &str) -> Result<Vec<String>> {
    let mut codes = Vec::new();
    let mut current = known.to_string();
    while let Some(next) = next_code(creds, &current)? {
        if codes.len() >= MAX_CODES {
            bail!("more than {MAX_CODES} new matches in one go; is the known share code very old?");
        }
        codes.push(next.clone());
        current = next;
    }
    Ok(codes)
}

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
