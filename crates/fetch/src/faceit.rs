//! FACEIT's Data API: players' skill levels for a match, and match history
//! for finding demos to download.
//!
//! Demo files themselves can't be fetched here: FACEIT's Downloads API is
//! closed to new applications, so demos are downloaded by hand from match
//! rooms and imported (see [`crate::unpack`]).
//!
//! Levels and Elo can also come from a manifest file (see [`load_manifest`])
//! instead of the API, e.g. one collected from match rooms in a browser.

use std::collections::HashMap;
use std::io::Read;
use std::path::Path;

use anyhow::{Context, Result, bail};
use serde::Deserialize;
use serde::de::DeserializeOwned;

const API: &str = "https://open.faceit.com/data/v4";
const GAME: &str = "cs2";

pub struct Faceit {
    key: String,
    base: String,
}

/// What a match's details say about its players.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MatchPlayers {
    /// FACEIT skill level (1–10) by SteamID64.
    pub levels: HashMap<u64, u8>,
    /// FACEIT Elo at the time of the match by SteamID64, where known. The
    /// Data API doesn't give it; manifests can.
    pub elos: HashMap<u64, u32>,
    pub started_at: Option<i64>,
}

#[derive(Deserialize)]
struct ManifestMatch {
    started_at: Option<i64>,
    players: Vec<ManifestPlayer>,
}

#[derive(Deserialize)]
struct ManifestPlayer {
    steamid: String,
    level: Option<u8>,
    elo: Option<u32>,
}

/// Players' levels and Elo for many matches, keyed by FACEIT match ID:
///
/// ```json
/// {"1-…": {"started_at": 1766000000,
///          "players": [{"steamid": "7656…", "level": 10, "elo": 2510}]}}
/// ```
///
/// A missing file is an empty manifest.
pub fn load_manifest(path: &Path) -> Result<HashMap<String, MatchPlayers>> {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
        Err(e) => return Err(e).with_context(|| format!("reading {}", path.display())),
    };
    let raw: HashMap<String, ManifestMatch> =
        serde_json::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
    Ok(raw
        .into_iter()
        .map(|(id, m)| {
            let mut players = MatchPlayers { started_at: m.started_at, ..Default::default() };
            for p in m.players {
                let Ok(steamid) = p.steamid.parse() else { continue };
                if let Some(level) = p.level {
                    players.levels.insert(steamid, level);
                }
                if let Some(elo) = p.elo {
                    players.elos.insert(steamid, elo);
                }
            }
            (id, players)
        })
        .collect())
}

#[derive(Debug, Clone)]
pub struct Player {
    pub player_id: String,
    pub nickname: String,
    pub level: Option<u8>,
    pub elo: Option<u32>,
}

#[derive(Debug, Clone)]
pub struct HistoryMatch {
    pub match_id: String,
    pub started_at: Option<i64>,
    /// The match room, where the demo can be downloaded.
    pub room_url: String,
}

#[derive(Deserialize)]
struct MatchJson {
    started_at: Option<i64>,
    #[serde(default)]
    teams: HashMap<String, TeamJson>,
}

#[derive(Deserialize)]
struct TeamJson {
    #[serde(default)]
    roster: Vec<RosterJson>,
}

#[derive(Deserialize)]
struct RosterJson {
    game_player_id: Option<String>,
    game_skill_level: Option<u8>,
}

#[derive(Deserialize)]
struct PlayerJson {
    player_id: String,
    nickname: String,
    #[serde(default)]
    games: HashMap<String, GameJson>,
}

#[derive(Deserialize)]
struct GameJson {
    skill_level: Option<u8>,
    faceit_elo: Option<u32>,
}

#[derive(Deserialize)]
struct HistoryJson {
    #[serde(default)]
    items: Vec<HistoryItemJson>,
}

#[derive(Deserialize)]
struct HistoryItemJson {
    match_id: String,
    started_at: Option<i64>,
    faceit_url: Option<String>,
}

impl Faceit {
    /// A client for FACEIT's API. `FACEIT_API_BASE` overrides the address
    /// (for testing against a local server).
    pub fn new(key: impl Into<String>) -> Self {
        let base = std::env::var("FACEIT_API_BASE").unwrap_or_else(|_| API.to_string());
        Self { key: key.into(), base: base.trim_end_matches('/').to_string() }
    }

    fn get<T: DeserializeOwned>(&self, path: &str, query: &[(&str, &str)]) -> Result<T> {
        let mut request = ureq::get(format!("{}{path}", self.base))
            .header("Authorization", format!("Bearer {}", self.key))
            .header("Accept", "application/json");
        for (k, v) in query {
            request = request.query(*k, *v);
        }
        let mut response = request
            .config()
            .http_status_as_error(false)
            .build()
            .call()
            .context("couldn't reach the FACEIT API")?;
        match response.status().as_u16() {
            200 => {}
            401 | 403 => bail!("FACEIT rejected the API key ({})", response.status()),
            404 => bail!("not found on FACEIT ({path})"),
            429 => bail!("FACEIT is rate limiting requests; try again in a minute"),
            status => bail!("the FACEIT API answered with HTTP {status}"),
        }
        let mut body = String::new();
        response.body_mut().as_reader().read_to_string(&mut body)?;
        serde_json::from_str(&body).context("unexpected answer from the FACEIT API")
    }

    /// Every player's skill level in a match.
    pub fn match_players(&self, match_id: &str) -> Result<MatchPlayers> {
        let m: MatchJson = self.get(&format!("/matches/{match_id}"), &[])?;
        Ok(parse_match(m))
    }

    pub fn player(&self, nickname: &str) -> Result<Player> {
        let p: PlayerJson = self.get("/players", &[("nickname", nickname), ("game", GAME)])?;
        let cs2 = p.games.get(GAME);
        Ok(Player {
            player_id: p.player_id,
            nickname: p.nickname,
            level: cs2.and_then(|g| g.skill_level),
            elo: cs2.and_then(|g| g.faceit_elo),
        })
    }

    /// A player's most recent CS2 matches, newest first.
    pub fn recent_matches(&self, player_id: &str, limit: u32) -> Result<Vec<HistoryMatch>> {
        let limit = limit.clamp(1, 100).to_string();
        let h: HistoryJson = self.get(
            &format!("/players/{player_id}/history"),
            &[("game", GAME), ("limit", &limit)],
        )?;
        Ok(h.items
            .into_iter()
            .map(|i| HistoryMatch {
                room_url: i
                    .faceit_url
                    .map(|u| u.replace("{lang}", "en"))
                    .unwrap_or_else(|| format!("https://www.faceit.com/en/cs2/room/{}", i.match_id)),
                match_id: i.match_id,
                started_at: i.started_at,
            })
            .collect())
    }
}

fn parse_match(m: MatchJson) -> MatchPlayers {
    let levels = m
        .teams
        .into_values()
        .flat_map(|t| t.roster)
        .filter_map(|p| Some((p.game_player_id?.parse().ok()?, p.game_skill_level?)))
        .collect();
    MatchPlayers { levels, elos: HashMap::new(), started_at: m.started_at }
}

/// The FACEIT match ID (`1-` followed by a UUID) in a demo's file name,
/// e.g. `1-cb038819-b0d0-4471-b25c-0e7468ab1eb1-1-1.dem.zst`.
pub fn match_id_from_file_name(name: &str) -> Option<String> {
    const UUID_GROUPS: [usize; 5] = [8, 4, 4, 4, 12];
    let bytes = name.as_bytes();
    let len = 2 + UUID_GROUPS.iter().sum::<usize>() + UUID_GROUPS.len() - 1;
    (0..bytes.len().saturating_sub(len - 1)).find_map(|start| {
        let candidate = name.get(start..start + len)?;
        let rest = candidate.strip_prefix("1-")?;
        let groups: Vec<&str> = rest.split('-').collect();
        let valid = groups.len() == UUID_GROUPS.len()
            && groups.iter().zip(UUID_GROUPS).all(|(g, n)| {
                g.len() == n && g.bytes().all(|b| b.is_ascii_hexdigit() && !b.is_ascii_uppercase())
            });
        valid.then(|| candidate.to_string())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_match_id_in_demo_file_names() {
        let id = "1-cb038819-b0d0-4471-b25c-0e7468ab1eb1";
        assert_eq!(match_id_from_file_name(&format!("{id}-1-1.dem.zst")).as_deref(), Some(id));
        assert_eq!(match_id_from_file_name(&format!("{id}.dem")).as_deref(), Some(id));
        assert_eq!(match_id_from_file_name(&format!("demo_{id}_x.dem.gz")).as_deref(), Some(id));
        assert_eq!(match_id_from_file_name("match730_003842714680762040845_1.dem"), None);
        assert_eq!(match_id_from_file_name("1-cb038819-b0d0-4471.dem"), None);
    }

    #[test]
    fn reads_player_and_history_json() {
        let p: PlayerJson = serde_json::from_str(r#"{"player_id": "abc", "nickname": "Nick",
            "games": {"cs2": {"skill_level": 9, "faceit_elo": 1950}, "csgo": {"skill_level": 3}}}"#).unwrap();
        assert_eq!((p.player_id.as_str(), p.games["cs2"].skill_level, p.games["cs2"].faceit_elo), ("abc", Some(9), Some(1950)));
        let h: HistoryJson = serde_json::from_str(r#"{"items": [
            {"match_id": "1-a", "started_at": 1766000000, "faceit_url": "https://www.faceit.com/{lang}/cs2/room/1-a"},
            {"match_id": "1-b"}]}"#).unwrap();
        assert_eq!(h.items.len(), 2);
        assert_eq!(h.items[0].faceit_url.as_deref().map(|u| u.replace("{lang}", "en")).as_deref(),
            Some("https://www.faceit.com/en/cs2/room/1-a"));
        assert!(h.items[1].faceit_url.is_none());
    }

    #[test]
    fn reads_manifests() {
        let path = std::env::temp_dir().join(format!("cs2-manifest-{}.json", std::process::id()));
        std::fs::write(&path, r#"{"1-a": {"started_at": 5, "players": [
            {"steamid": "76561198000000001", "level": 10, "elo": 2510, "nickname": "x"},
            {"steamid": "76561198000000002", "level": 3},
            {"steamid": "bad", "level": 4, "elo": 800}]}}"#).unwrap();
        let manifest = load_manifest(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        let m = &manifest["1-a"];
        assert_eq!(m.started_at, Some(5));
        assert_eq!(m.levels.len(), 2);
        assert_eq!(m.elos.len(), 1);
        assert_eq!(m.elos[&76561198000000001], 2510);
        assert!(load_manifest(&path).unwrap().is_empty());
    }

    #[test]
    fn reads_levels_from_match_details() {
        let json = r#"{
            "match_id": "1-x", "started_at": 1766000000,
            "teams": {
                "faction1": {"roster": [
                    {"player_id": "a", "nickname": "A", "game_player_id": "76561198000000001", "game_skill_level": 10},
                    {"player_id": "b", "nickname": "B", "game_player_id": "76561198000000002", "game_skill_level": 7}
                ]},
                "faction2": {"roster": [
                    {"player_id": "c", "nickname": "C", "game_player_id": "76561198000000003", "game_skill_level": 9},
                    {"player_id": "d", "nickname": "D", "game_player_id": "not-a-number", "game_skill_level": 3}
                ]}
            }
        }"#;
        let players = parse_match(serde_json::from_str(json).unwrap());
        assert_eq!(players.started_at, Some(1766000000));
        assert_eq!(players.levels.len(), 3);
        assert_eq!(players.levels[&76561198000000002], 7);
    }
}
