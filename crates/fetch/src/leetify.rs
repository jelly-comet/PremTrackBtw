//! Leetify's public CS API: their per-player stats for matches you played.
//!
//! <https://api-public-docs.cs-prod.leetify.com>. 60 requests a minute and
//! 10,000 a day per key.

use std::collections::{BTreeMap, HashMap};
use std::io::Read;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

const API: &str = "https://api-public.cs-prod.leetify.com";

pub struct Leetify {
    key: String,
}

/// One match as Leetify sees it.
#[derive(Debug, Clone)]
pub struct LeetifyMatch {
    pub id: String,
    /// `matchmaking`, `matchmaking_competitive`, `faceit`, …
    pub data_source: String,
    pub map: String,
    pub finished_at: i64,
    /// Both teams' scores, highest first.
    pub scores: (i32, i32),
    /// Every player's numeric stats by SteamID64.
    pub players: HashMap<u64, BTreeMap<String, f64>>,
}

/// Leetify's overall ratings for a player.
#[derive(Debug, Clone, Deserialize, serde::Serialize)]
pub struct Profile {
    pub name: Option<String>,
    pub rating: BTreeMap<String, Option<f64>>,
    pub ranks: Value,
    pub stats: BTreeMap<String, Option<f64>>,
    pub total_matches: Option<i64>,
}

#[derive(Deserialize)]
struct MatchJson {
    id: String,
    finished_at: String,
    data_source: String,
    map_name: String,
    #[serde(default)]
    team_scores: Vec<TeamScore>,
    #[serde(default)]
    stats: Vec<serde_json::Map<String, Value>>,
}

#[derive(Deserialize)]
struct TeamScore {
    score: i32,
}

impl Leetify {
    pub fn new(key: impl Into<String>) -> Self {
        Self { key: key.into() }
    }

    fn get<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let mut response = ureq::get(format!("{API}{path}"))
            .header("Authorization", format!("Bearer {}", self.key))
            .config()
            .http_status_as_error(false)
            .build()
            .call()
            .context("couldn't reach the Leetify API")?;
        match response.status().as_u16() {
            200 => {}
            401 | 403 => bail!("Leetify rejected the API key ({})", response.status()),
            404 => bail!("not found on Leetify"),
            429 => bail!("Leetify is rate limiting requests (429); try again in a minute"),
            status => bail!("the Leetify API answered with HTTP {status}"),
        }
        let mut body = String::new();
        response.body_mut().as_reader().read_to_string(&mut body)?;
        serde_json::from_str(&body).context("unexpected answer from the Leetify API")
    }

    /// A player's recent matches (Leetify returns up to 100), newest first.
    pub fn matches(&self, steam_id: u64) -> Result<Vec<LeetifyMatch>> {
        let raw: Vec<MatchJson> = self.get(&format!("/v3/profile/matches?steam64_id={steam_id}"))?;
        raw.into_iter().map(parse_match).collect()
    }

    /// One match with every player's stats (the profile's match list only
    /// has the profile owner's).
    pub fn match_by_id(&self, id: &str) -> Result<LeetifyMatch> {
        parse_match(self.get(&format!("/v2/matches/{id}"))?)
    }

    /// One match by its source's ID, e.g. (`faceit`, `1-…`).
    pub fn match_by_source(&self, source: &str, id: &str) -> Result<LeetifyMatch> {
        parse_match(self.get(&format!("/v2/matches/{source}/{id}"))?)
    }

    pub fn profile(&self, steam_id: u64) -> Result<Profile> {
        self.get(&format!("/v3/profile?steam64_id={steam_id}"))
    }
}

fn parse_match(m: MatchJson) -> Result<LeetifyMatch> {
    let finished_at = parse_time(&m.finished_at).with_context(|| format!("bad finished_at {:?}", m.finished_at))?;
    let mut scores: Vec<i32> = m.team_scores.iter().map(|t| t.score).collect();
    scores.sort_unstable_by(|a, b| b.cmp(a));
    let players = m
        .stats
        .into_iter()
        .filter_map(|s| {
            let steamid = s.get("steam64_id")?.as_str()?.parse().ok()?;
            let numbers = s
                .iter()
                .filter_map(|(k, v)| Some((k.clone(), v.as_f64()?)))
                .collect();
            Some((steamid, numbers))
        })
        .collect();
    Ok(LeetifyMatch {
        id: m.id,
        data_source: m.data_source,
        map: m.map_name,
        finished_at,
        scores: (scores.first().copied().unwrap_or(0), scores.get(1).copied().unwrap_or(0)),
        players,
    })
}

/// Seconds since 1970 for an RFC 3339 UTC time like `2026-12-18T19:31:23.000Z`.
fn parse_time(s: &str) -> Option<i64> {
    let (date, time) = s.trim_end_matches('Z').split_once('T')?;
    let mut d = date.split('-').map(|p| p.parse::<i64>());
    let (y, mo, day) = (d.next()?.ok()?, d.next()?.ok()?, d.next()?.ok()?);
    let mut t = time.split(':');
    let (h, mi) = (t.next()?.parse::<i64>().ok()?, t.next()?.parse::<i64>().ok()?);
    let sec = t.next()?.split('.').next()?.parse::<i64>().ok()?;
    // Days from civil date (Howard Hinnant's algorithm).
    let y = if mo <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (mo + if mo > 2 { -3 } else { 9 }) + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    let days = era * 146_097 + doe - 719_468;
    Some(days * 86_400 + h * 3600 + mi * 60 + sec)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_times() {
        assert_eq!(parse_time("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(parse_time("2026-12-18T19:31:23.000Z"), Some(1_797_622_283));
        assert_eq!(parse_time("2000-02-29T12:00:00Z"), Some(951_825_600));
        assert_eq!(parse_time("garbage"), None);
    }

    #[test]
    fn parses_matches() {
        let json = r#"{"id": "abc", "finished_at": "2026-12-18T19:31:23.000Z", "data_source": "matchmaking",
            "map_name": "de_nuke", "has_banned_player": false,
            "team_scores": [{"team_number": 2, "score": 1}, {"team_number": 3, "score": 13}],
            "stats": [{"steam64_id": "76561198000000001", "name": "x", "preaim": 10.5, "leetify_rating": null},
                      {"steam64_id": "bad", "preaim": 1.0}]}"#;
        let m = parse_match(serde_json::from_str(json).unwrap()).unwrap();
        assert_eq!((m.scores, m.map.as_str()), ((13, 1), "de_nuke"));
        let p = &m.players[&76561198000000001];
        assert_eq!(p["preaim"], 10.5);
        assert!(!p.contains_key("leetify_rating") && !p.contains_key("name"));
        assert_eq!(m.players.len(), 1);
    }
}
