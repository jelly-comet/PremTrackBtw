//! `cs2a serve`: a local web dashboard over the match history.
//!
//! One page (`web/index.html`, built into the binary) plus a small JSON API.
//! It listens on 127.0.0.1 only and answers only requests addressed to
//! localhost, so other machines and other websites can't read your stats.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::Path;
use std::time::{Duration, Instant};

use anyhow::{Context, Result, anyhow};
use cs2_analysis::trends::{Better, METRICS, Metric, Unit};
use cs2_analysis::{Area, MatchResult, PlayerReport};
use cs2_store::Store;
use serde_json::{Value, json};
use tiny_http::{Header, Method, Request, Response, Server};

use crate::compare::{self, Mode};
use crate::skills;

const PAGE: &str = include_str!("../web/index.html");

pub fn run(db_path: &Path, port: u16, default_player: Option<u64>, open: bool) -> Result<()> {
    let store = Store::open(db_path)?;
    let server = Server::http(("127.0.0.1", port)).map_err(|e| anyhow!("couldn't listen on port {port}: {e}"))?;
    let url = format!("http://localhost:{port}/");
    println!("Dashboard running at {url}  (Ctrl-C to stop)");
    if open {
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
    }
    let leetify = crate::leetify::client().unwrap_or(None);
    let app = App { store, default_player, leetify, leetify_cache: RefCell::new(HashMap::new()) };
    for request in server.incoming_requests() {
        let response = app.handle(&request);
        let _ = request.respond(response);
    }
    Ok(())
}

struct App {
    store: Store,
    default_player: Option<u64>,
    leetify: Option<cs2_fetch::leetify::Leetify>,
    /// Leetify profiles by SteamID64, kept for an hour.
    leetify_cache: RefCell<HashMap<u64, (Instant, Value)>>,
}

/// Matches in the trend charts' moving average.
const ROLLING: usize = 5;

const LEETIFY_CACHE: Duration = Duration::from_secs(3600);

type Reply = Response<std::io::Cursor<Vec<u8>>>;

impl App {
    fn handle(&self, request: &Request) -> Reply {
        if !addressed_to_localhost(request) {
            return text(403, "only requests to localhost are answered");
        }
        if request.method() != &Method::Get {
            return text(405, "read-only");
        }
        let (path, query) = split_url(request.url());
        let result = match path.as_str() {
            "/" | "/index.html" => {
                return Response::from_string(PAGE)
                    .with_header(header("Content-Type", "text/html; charset=utf-8"))
                    .with_header(header("Cache-Control", "no-store"));
            }
            "/api/summary" => self.summary(&query),
            "/api/match" => self.match_details(&query),
            "/api/compare" => self.compare(&query),
            "/api/players" => self.players(&query),
            "/api/leetify" => self.leetify_profile(&query),
            "/api/skills" => self.skills(&query),
            _ => return text(404, "not found"),
        };
        match result {
            Ok(value) => Response::from_string(value.to_string())
                .with_header(header("Content-Type", "application/json"))
                .with_header(header("Cache-Control", "no-store")),
            Err(e) => Response::from_string(json!({ "error": format!("{e:#}") }).to_string())
                .with_status_code(400)
                .with_header(header("Content-Type", "application/json")),
        }
    }

    fn player(&self, query: &HashMap<String, String>) -> Result<u64> {
        match query.get("player").filter(|p| !p.is_empty()) {
            Some(p) => match p.parse() {
                Ok(id) => Ok(id),
                Err(_) => self.store.find_player(p)?.map(|(id, _)| id).with_context(|| format!("no saved player matching {p:?}")),
            },
            None => self.default_player.context("couldn't tell which Steam account is yours; pick a player"),
        }
    }

    /// The player, the metric definitions, and every match with its metric values.
    fn summary(&self, query: &HashMap<String, String>) -> Result<Value> {
        let steamid = self.player(query)?;
        let matches = self.store.player_matches(steamid, None)?;
        let name = matches.first().map(|m| m.report.name.clone()).unwrap_or_default();
        let reports: Vec<&PlayerReport> = matches.iter().map(|m| &m.report).collect();
        let rows: Vec<Value> = matches
            .iter()
            .enumerate()
            .map(|(i, m)| {
                let r = &m.report;
                // This match and the ones just before it (the list is newest first).
                let rolling = values(reports[i..(i + ROLLING).min(reports.len())].iter().copied());
                json!({
                    "id": m.match_id,
                    "played_at": m.played_at,
                    "map": m.map,
                    "rounds": m.rounds,
                    "result": result_name(r.result),
                    "rounds_won": r.rounds_won,
                    "rounds_lost": r.rounds_lost,
                    "kills": r.stats.kills,
                    "deaths": r.stats.deaths,
                    "assists": r.stats.assists,
                    "values": values([r]),
                    "rolling": rolling,
                    "insights": r.insights,
                })
            })
            .collect();
        // Pooled over each window, like `cs2a trends`: accuracy over 10 matches
        // is total hits / total shots, not the mean of 10 percentages.
        let window = |from: usize, to: usize| values(reports[from.min(reports.len())..to.min(reports.len())].iter().copied());
        Ok(json!({
            "player": { "steamid": steamid.to_string(), "name": name },
            "metrics": metric_definitions(),
            "matches": rows,
            "windows": {
                "last5": window(0, 5),
                "last10": window(0, 10),
                "previous10": window(10, 20),
                "all": window(0, reports.len()),
            },
        }))
    }

    fn match_details(&self, query: &HashMap<String, String>) -> Result<Value> {
        let id: i64 = query.get("id").context("missing id")?.parse().context("bad id")?;
        let m = self.store.stored_match(id)?.with_context(|| format!("no match {id}"))?;
        let players: Vec<Value> = m
            .players
            .iter()
            .map(|p| {
                let r = &p.report;
                json!({
                    "steamid": r.steamid.to_string(),
                    "name": r.name,
                    "result": result_name(r.result),
                    "rounds_won": r.rounds_won,
                    "rounds_lost": r.rounds_lost,
                    "kills": r.stats.kills,
                    "deaths": r.stats.deaths,
                    "assists": r.stats.assists,
                    "adr": r.stats.adr,
                    "kast": r.stats.kast,
                    "faceit_level": p.faceit_level,
                    "faceit_elo": p.faceit_elo,
                    "values": values([r]),
                    "insights": r.insights,
                })
            })
            .collect();
        Ok(json!({
            "id": m.id,
            "map": m.map,
            "rounds": m.rounds,
            "played_at": m.played_at,
            "duration_s": m.duration_s,
            "source": m.source,
            "faceit_match_id": m.faceit_match_id,
            "leetify_id": m.leetify_id,
            "players": players,
        }))
    }

    fn compare(&self, query: &HashMap<String, String>) -> Result<Value> {
        let steamid = self.player(query)?;
        let last: usize = query.get("last").and_then(|l| l.parse().ok()).filter(|&l| l > 0).unwrap_or(10);
        let mode = match query.get("mode").map(String::as_str) {
            Some("elo") => Mode::Elo,
            Some("player") => {
                let vs = query.get("vs").filter(|v| !v.is_empty()).context("pick a player to compare with")?;
                Mode::Player(match vs.parse() {
                    Ok(id) => id,
                    Err(_) => self.store.find_player(vs)?.map(|(id, _)| id).with_context(|| format!("no saved player matching {vs:?}"))?,
                })
            }
            Some("lobbies") => Mode::Lobbies,
            Some(level) if level.starts_with('L') => Mode::Levels(level[1..].parse().ok()),
            _ => Mode::Levels(None),
        };
        let mine = self.store.player_matches(steamid, Some(last))?;
        let b = compare::baselines(&self.store, steamid, mode)?;
        let groups: Vec<Value> = b
            .groups
            .iter()
            .map(|g| {
                json!({
                    "label": g.label,
                    "players": g.reports.len(),
                    "matches": g.matches,
                    "enough": !g.reports.is_empty() && g.reports.len() >= b.min_players,
                    "values": values(&g.reports),
                })
            })
            .collect();
        Ok(json!({
            "title": b.title,
            "single_player": matches!(mode, Mode::Player(_)),
            "min_players": b.min_players,
            "you": {
                "name": mine.first().map(|m| m.report.name.clone()).unwrap_or_default(),
                "matches": mine.len(),
                "values": values(mine.iter().map(|m| &m.report)),
            },
            "groups": groups,
            "metrics": metric_definitions(),
        }))
    }

    /// Leetify's overall ratings for the player, or `{"available": false}`
    /// without an API key.
    fn leetify_profile(&self, query: &HashMap<String, String>) -> Result<Value> {
        let Some(leetify) = &self.leetify else { return Ok(json!({ "available": false })) };
        let steamid = self.player(query)?;
        if let Some((at, value)) = self.leetify_cache.borrow().get(&steamid)
            && at.elapsed() < LEETIFY_CACHE
        {
            return Ok(value.clone());
        }
        let p = leetify.profile(steamid)?;
        let value = json!({
            "available": true,
            "steamid": steamid.to_string(),
            "rating": p.rating,
            "ranks": p.ranks,
            "stats": p.stats,
            "total_matches": p.total_matches,
        });
        self.leetify_cache.borrow_mut().insert(steamid, (Instant::now(), value.clone()));
        Ok(value)
    }

    /// Percentiles against a group and the focus areas they suggest.
    fn skills(&self, query: &HashMap<String, String>) -> Result<Value> {
        let steamid = self.player(query)?;
        let last: usize = query.get("last").and_then(|l| l.parse().ok()).filter(|&l| l > 0).unwrap_or(10);
        let groups = skills::available_groups(&self.store, steamid)?;
        let wanted = query.get("group").map(String::as_str).unwrap_or("lobbies");
        let choice = skills::group_choice(wanted, steamid)?;
        let r = skills::report(&self.store, steamid, choice, last)?;
        let opt = |v: Option<f64>| v.map_or(Value::Null, |v| json!(v));
        let family = |f: &skills::FamilyScore| {
            json!({
                "key": f.family.key,
                "title": f.family.title,
                "what": f.family.what,
                "advice": f.family.advice,
                "metrics": f.family.metrics,
                "percentile": f.percentile,
                "previous_percentile": opt(f.previous_percentile),
                "verdict": skills::verdict(f.percentile),
            })
        };
        let focus: Vec<Value> = r.families.iter().take(3).map(family).collect();
        let strengths: Vec<Value> =
            r.families.iter().rev().filter(|f| f.percentile >= 50.0).take(3).map(family).collect();
        Ok(json!({
            "group": { "id": r.group.id, "label": r.group.label, "players": r.group_players, "matches": r.group_matches },
            "groups": groups.iter().map(|(g, n)| json!({ "id": g.id, "label": g.label, "players": n })).collect::<Vec<_>>(),
            "recent": r.recent,
            "previous": r.previous,
            "scores": r.scores.iter().map(|s| {
                let mut def = metric_definition(s.metric);
                let extra = json!({
                    "you": opt(s.you),
                    "previous": opt(s.previous),
                    "group_avg": opt(s.group_avg),
                    "percentile": opt(s.percentile),
                    "previous_percentile": opt(s.previous_percentile),
                    "verdict": s.percentile.map(skills::verdict),
                    "samples": s.samples,
                });
                def.as_object_mut().expect("object").extend(extra.as_object().expect("object").clone());
                def
            }).collect::<Vec<_>>(),
            "focus": focus,
            "strengths": strengths,
        }))
    }

    fn players(&self, query: &HashMap<String, String>) -> Result<Value> {
        let q = query.get("q").map(String::as_str).unwrap_or("");
        let players = self.store.players(q, 50)?;
        Ok(Value::Array(
            players
                .into_iter()
                .map(|p| json!({ "steamid": p.steamid.to_string(), "name": p.name, "matches": p.matches }))
                .collect(),
        ))
    }
}

/// Every metric's value over `reports`, by key (null where there's no data).
fn values<'a>(reports: impl IntoIterator<Item = &'a PlayerReport> + Clone) -> Value {
    Value::Object(
        METRICS
            .iter()
            .map(|m| (m.key.to_string(), m.aggregate(reports.clone()).map_or(Value::Null, |v| json!(v))))
            .collect(),
    )
}

fn metric_definitions() -> Vec<Value> {
    METRICS.iter().map(metric_definition).collect()
}

fn metric_definition(m: &Metric) -> Value {
    json!({
        "key": m.key,
        "label": m.label,
        "area": match m.area {
            Area::Impact => "Impact",
            Area::Positioning => "Positioning",
            Area::Aim => "Aim",
            Area::Movement => "Movement",
            Area::Utility => "Utility",
        },
        "unit": match m.unit {
            Unit::Percent => "percent",
            Unit::Number => "number",
            Unit::Money => "money",
            Unit::Degrees => "degrees",
            Unit::Millis => "millis",
        },
        "better": match m.better {
            Better::Higher => "higher",
            Better::Lower => "lower",
        },
    })
}

fn result_name(r: MatchResult) -> &'static str {
    match r {
        MatchResult::Win => "win",
        MatchResult::Loss => "loss",
        MatchResult::Tie => "tie",
    }
}

/// Requests must name localhost as their host, which stops other websites
/// from reaching the API through DNS rebinding.
fn addressed_to_localhost(request: &Request) -> bool {
    request
        .headers()
        .iter()
        .find(|h| h.field.equiv("Host"))
        .map(|h| {
            let host = h.value.as_str();
            let name = host.rsplit_once(':').map_or(host, |(name, _)| name);
            matches!(name, "localhost" | "127.0.0.1" | "[::1]")
        })
        .unwrap_or(false)
}

fn split_url(url: &str) -> (String, HashMap<String, String>) {
    let (path, query) = url.split_once('?').unwrap_or((url, ""));
    let params = query
        .split('&')
        .filter(|p| !p.is_empty())
        .map(|p| {
            let (k, v) = p.split_once('=').unwrap_or((p, ""));
            (decode(k), decode(v))
        })
        .collect();
    (path.to_string(), params)
}

fn decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'+' => out.push(b' '),
            b'%' => match (bytes.get(i + 1).and_then(hex), bytes.get(i + 2).and_then(hex)) {
                (Some(hi), Some(lo)) => {
                    out.push(hi << 4 | lo);
                    i += 2;
                }
                _ => out.push(b'%'),
            },
            b => out.push(b),
        }
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn hex(b: &u8) -> Option<u8> {
    (*b as char).to_digit(16).map(|d| d as u8)
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

fn text(status: u16, body: &str) -> Reply {
    Response::from_string(body).with_status_code(status)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_query_strings() {
        let (path, q) = split_url("/api/compare?mode=player&vs=donk%20666&x=a+b&bad=%zz&end=%4");
        assert_eq!(path, "/api/compare");
        assert_eq!(q["vs"], "donk 666");
        assert_eq!(q["x"], "a b");
        assert_eq!(q["bad"], "%zz");
        assert_eq!(q["end"], "%4");
        assert_eq!(split_url("/").1.len(), 0);
    }
}
