//! Match history in a local SQLite database.
//!
//! Each analyzed demo is one `matches` row, plus one `player_matches` row per
//! player holding a few columns for quick SQL and the full player report as
//! JSON. Demos are identified by a hash of their contents, so importing the
//! same file twice (even renamed) is a no-op.

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result};
use cs2_analysis::timeline::Timeline;
use cs2_analysis::{MatchReport, PlayerReport};
use rusqlite::{Connection, OptionalExtension, params};

const MIGRATIONS: &[&str] = &[r#"
    CREATE TABLE matches (
        id               INTEGER PRIMARY KEY,
        demo_hash        TEXT    NOT NULL UNIQUE,
        demo_path        TEXT    NOT NULL,
        source           TEXT    NOT NULL DEFAULT 'local',
        valve_match_id   INTEGER,
        map              TEXT    NOT NULL,
        rounds           INTEGER NOT NULL,
        tickrate         REAL    NOT NULL,
        duration_s       REAL    NOT NULL,
        played_at        INTEGER NOT NULL,
        analyzed_at      INTEGER NOT NULL,
        analysis_version INTEGER NOT NULL
    );
    CREATE INDEX matches_played_at ON matches(played_at);

    CREATE TABLE player_matches (
        match_id    INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
        steamid     INTEGER NOT NULL,
        name        TEXT    NOT NULL,
        result      TEXT    NOT NULL,
        rounds_won  INTEGER NOT NULL,
        rounds_lost INTEGER NOT NULL,
        kills       INTEGER NOT NULL,
        deaths      INTEGER NOT NULL,
        assists     INTEGER NOT NULL,
        adr         REAL    NOT NULL,
        kast        REAL    NOT NULL,
        report      TEXT    NOT NULL,
        PRIMARY KEY (match_id, steamid)
    );
    CREATE INDEX player_matches_steamid ON player_matches(steamid);
"#, r#"
    ALTER TABLE matches ADD COLUMN faceit_match_id TEXT;
    ALTER TABLE player_matches ADD COLUMN faceit_level INTEGER;
    CREATE INDEX player_matches_faceit_level ON player_matches(faceit_level)
        WHERE faceit_level IS NOT NULL;
"#, r#"
    ALTER TABLE player_matches ADD COLUMN faceit_elo INTEGER;
"#, r#"
    ALTER TABLE matches ADD COLUMN leetify_id TEXT;
"#, r#"
    -- AI reviews, kept so a match is only reviewed once per model. Re-analyzing
    -- a match deletes its row in `matches`, and its reviews with it.
    CREATE TABLE reviews (
        match_id   INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
        steamid    INTEGER NOT NULL,
        model      TEXT    NOT NULL,
        compared   TEXT    NOT NULL,
        version    TEXT    NOT NULL,
        review     TEXT    NOT NULL,
        facts      TEXT    NOT NULL,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (match_id, steamid, model, compared)
    );
"#, r#"
    -- Rounds and deaths as JSON; NULL for matches analyzed before they existed.
    ALTER TABLE matches ADD COLUMN timeline TEXT;
"#];

pub struct Store {
    conn: Connection,
}

/// One player's side of one stored match.
#[derive(Debug, Clone)]
pub struct PlayerMatch {
    pub match_id: i64,
    pub map: String,
    pub rounds: i32,
    pub played_at: i64,
    pub demo_path: String,
    pub report: PlayerReport,
}

/// Where a match came from, beyond what the demo itself says.
#[derive(Debug, Clone, Default)]
pub struct MatchMeta {
    /// FACEIT match ID, for FACEIT demos.
    pub faceit_match_id: Option<String>,
    /// FACEIT skill level (1–10) per SteamID64, for FACEIT demos.
    pub faceit_levels: HashMap<u64, u8>,
    /// FACEIT Elo per SteamID64, where known.
    pub faceit_elos: HashMap<u64, u32>,
}

/// A set of FACEIT players to compare with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Group {
    Level(u8),
    /// Elo from `min` up to and including `max`.
    Elo { min: u32, max: Option<u32> },
    /// Everyone else in this player's own (non-FACEIT) matches: teammates and
    /// opponents at their skill level.
    Lobbies(u64),
}

/// Stored reports of one [`Group`].
#[derive(Debug, Clone)]
pub struct GroupReports {
    pub reports: Vec<PlayerReport>,
    pub matches: i64,
}

/// How much baseline data there is for one FACEIT level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LevelSample {
    pub level: u8,
    /// Player-matches at this level.
    pub players: i64,
    pub matches: i64,
}

/// Which AI review: of whom in which match, by which model.
#[derive(Debug, Clone, Copy)]
pub struct ReviewKey<'a> {
    pub match_id: i64,
    pub steamid: u64,
    /// The model's file name.
    pub model: &'a str,
    /// What the match was compared with (group and number of earlier matches).
    pub compared: &'a str,
    /// Version of the prompt and facts. A review saved under another version
    /// is out of date and isn't returned.
    pub version: &'a str,
}

/// A saved AI review, as the JSON it was written in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedReview {
    pub review: String,
    /// The facts the model was given.
    pub facts: String,
    pub created_at: i64,
}

/// One stored match with every player's report.
#[derive(Debug, Clone)]
pub struct StoredMatch {
    pub id: i64,
    pub map: String,
    pub rounds: i32,
    pub played_at: i64,
    pub duration_s: f64,
    pub source: String,
    pub faceit_match_id: Option<String>,
    pub leetify_id: Option<String>,
    pub players: Vec<StoredPlayer>,
}

#[derive(Debug, Clone)]
pub struct StoredPlayer {
    pub report: PlayerReport,
    pub faceit_level: Option<u8>,
    pub faceit_elo: Option<u32>,
}

/// A player in the database and how many matches they have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownPlayer {
    pub steamid: u64,
    pub name: String,
    pub matches: i64,
}

/// What identifies a stored match when lining it up with another source.
#[derive(Debug, Clone)]
pub struct MatchKey {
    pub id: i64,
    pub map: String,
    pub played_at: i64,
    pub duration_s: f64,
    /// Final score, highest first.
    pub scores: (i32, i32),
    pub faceit_match_id: Option<String>,
    pub leetify_id: Option<String>,
}

/// What [`Store::save`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Saved {
    Inserted(i64),
    Replaced(i64),
}

impl Store {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)
                .with_context(|| format!("creating {}", dir.display()))?;
        }
        let conn = Connection::open(path)
            .with_context(|| format!("opening database {}", path.display()))?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::init(conn)
    }

    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        let version: i64 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version as usize) {
            conn.execute_batch(sql)
                .with_context(|| format!("running database migration {}", i + 1))?;
            conn.pragma_update(None, "user_version", i as i64 + 1)?;
        }
        Ok(Self { conn })
    }

    /// The analysis version a demo was stored with, if it is stored.
    pub fn analysis_version(&self, demo_hash: &str) -> Result<Option<i32>> {
        Ok(self
            .conn
            .query_row(
                "SELECT analysis_version FROM matches WHERE demo_hash = ?1",
                [demo_hash],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// The FACEIT match ID a stored demo was saved with: `None` if the demo
    /// isn't stored, `Some(None)` if it's stored without one.
    pub fn faceit_match_id(&self, demo_hash: &str) -> Result<Option<Option<String>>> {
        Ok(self
            .conn
            .query_row(
                "SELECT faceit_match_id FROM matches WHERE demo_hash = ?1",
                [demo_hash],
                |r| r.get(0),
            )
            .optional()?)
    }

    /// Store a match, replacing an earlier analysis of the same demo.
    pub fn save(
        &mut self,
        demo_hash: &str,
        demo_path: &Path,
        report: &MatchReport,
        meta: &MatchMeta,
    ) -> Result<Saved> {
        let tx = self.conn.transaction()?;
        // Leetify's stats come from their API, not the demo: keep them when
        // the demo is analyzed again.
        let leetify_id: Option<String> = tx
            .query_row("SELECT leetify_id FROM matches WHERE demo_hash = ?1", [demo_hash], |r| r.get(0))
            .optional()?
            .flatten();
        let mut leetify: HashMap<u64, std::collections::BTreeMap<String, f64>> = HashMap::new();
        if leetify_id.is_some() {
            let mut read = tx.prepare(
                "SELECT p.report FROM player_matches p JOIN matches m ON m.id = p.match_id WHERE m.demo_hash = ?1",
            )?;
            for json in read.query_map([demo_hash], |r| r.get::<_, String>(0))? {
                let old: PlayerReport = serde_json::from_str(&json?)?;
                if let Some(stats) = old.leetify {
                    leetify.insert(old.steamid, stats);
                }
            }
        }
        let replaced = tx.execute("DELETE FROM matches WHERE demo_hash = ?1", [demo_hash])? > 0;
        tx.execute(
            "INSERT INTO matches (demo_hash, demo_path, source, valve_match_id, faceit_match_id,
                 map, rounds, tickrate, duration_s, played_at, analyzed_at, analysis_version,
                 leetify_id, timeline)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, unixepoch(), ?11, ?12, ?13)",
            params![
                demo_hash,
                demo_path.to_string_lossy(),
                if meta.faceit_match_id.is_some() { "faceit" } else { "local" },
                report.valve_match_id.map(|id| id as i64),
                meta.faceit_match_id,
                report.map,
                report.rounds,
                report.tickrate,
                report.duration_seconds,
                report.played_at,
                cs2_analysis::ANALYSIS_VERSION,
                leetify_id,
                serde_json::to_string(&report.timeline)?,
            ],
        )?;
        let match_id = tx.last_insert_rowid();
        {
            let mut insert = tx.prepare(
                "INSERT INTO player_matches (match_id, steamid, name, result, rounds_won,
                     rounds_lost, kills, deaths, assists, adr, kast, report, faceit_level,
                     faceit_elo)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14)",
            )?;
            for p in &report.players {
                let mut p = p.clone();
                if p.leetify.is_none() {
                    p.leetify = leetify.remove(&p.steamid);
                }
                insert.execute(params![
                    match_id,
                    p.steamid as i64,
                    p.name,
                    serde_json::to_value(p.result)?.as_str().unwrap_or_default(),
                    p.rounds_won,
                    p.rounds_lost,
                    p.stats.kills,
                    p.stats.deaths,
                    p.stats.assists,
                    p.stats.adr,
                    p.stats.kast,
                    serde_json::to_string(&p)?,
                    meta.faceit_levels.get(&p.steamid),
                    meta.faceit_elos.get(&p.steamid),
                ])?;
            }
        }
        tx.commit()?;
        Ok(if replaced { Saved::Replaced(match_id) } else { Saved::Inserted(match_id) })
    }

    /// A player's matches, newest first.
    pub fn player_matches(&self, steamid: u64, limit: Option<usize>) -> Result<Vec<PlayerMatch>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.id, m.map, m.rounds, m.played_at, m.demo_path, p.report
             FROM player_matches p JOIN matches m ON m.id = p.match_id
             WHERE p.steamid = ?1
             ORDER BY m.played_at DESC, m.id DESC
             LIMIT ?2",
        )?;
        let limit = limit.map_or(-1, |l| l as i64);
        let rows = stmt.query_map(params![steamid as i64, limit], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i32>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
            ))
        })?;
        rows.map(|row| {
            let (match_id, map, rounds, played_at, demo_path, json) = row?;
            let report = serde_json::from_str(&json)
                .with_context(|| format!("reading stored report for match {match_id}"))?;
            Ok(PlayerMatch { match_id, map, rounds, played_at, demo_path, report })
        })
        .collect()
    }

    /// The SteamID64 and latest name of the player whose name, in their most
    /// recent match, contains `query` (case-insensitive).
    pub fn find_player(&self, query: &str) -> Result<Option<(u64, String)>> {
        Ok(self
            .conn
            .query_row(
                "SELECT p.steamid, p.name FROM player_matches p JOIN matches m ON m.id = p.match_id
                 WHERE p.name LIKE '%' || ?1 || '%'
                 ORDER BY m.played_at DESC LIMIT 1",
                [query],
                |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)),
            )
            .optional()?)
    }

    /// A stored match with all its players, if it exists.
    pub fn stored_match(&self, id: i64) -> Result<Option<StoredMatch>> {
        let Some(mut m) = self
            .conn
            .query_row(
                "SELECT map, rounds, played_at, duration_s, source, faceit_match_id, leetify_id
                 FROM matches WHERE id = ?1",
                [id],
                |r| {
                    Ok(StoredMatch {
                        id,
                        map: r.get(0)?,
                        rounds: r.get(1)?,
                        played_at: r.get(2)?,
                        duration_s: r.get(3)?,
                        source: r.get(4)?,
                        faceit_match_id: r.get(5)?,
                        leetify_id: r.get(6)?,
                        players: Vec::new(),
                    })
                },
            )
            .optional()?
        else {
            return Ok(None);
        };
        let mut stmt = self.conn.prepare(
            "SELECT report, faceit_level, faceit_elo FROM player_matches
             WHERE match_id = ?1 ORDER BY kills DESC",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok((r.get::<_, String>(0)?, r.get::<_, Option<u8>>(1)?, r.get::<_, Option<u32>>(2)?))
        })?;
        for row in rows {
            let (json, faceit_level, faceit_elo) = row?;
            let report = serde_json::from_str(&json)
                .with_context(|| format!("reading stored report for match {id}"))?;
            m.players.push(StoredPlayer { report, faceit_level, faceit_elo });
        }
        Ok(Some(m))
    }

    /// Players whose latest name contains `query` (all players if empty),
    /// those with the most matches first.
    pub fn players(&self, query: &str, limit: usize) -> Result<Vec<KnownPlayer>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.steamid,
                    (SELECT p2.name FROM player_matches p2 JOIN matches m2 ON m2.id = p2.match_id
                     WHERE p2.steamid = p.steamid ORDER BY m2.played_at DESC LIMIT 1) AS name,
                    count(*) AS n
             FROM player_matches p
             GROUP BY p.steamid
             HAVING name LIKE '%' || ?1 || '%'
             ORDER BY n DESC, name
             LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![query, limit as i64], |r| {
            Ok(KnownPlayer { steamid: r.get::<_, i64>(0)? as u64, name: r.get(1)?, matches: r.get(2)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Whether a FACEIT match is already stored.
    pub fn faceit_match_imported(&self, faceit_match_id: &str) -> Result<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM matches WHERE faceit_match_id = ?1)",
            [faceit_match_id],
            |r| r.get(0),
        )?)
    }

    /// How many players and matches each FACEIT level has, lowest level first.
    pub fn level_samples(&self) -> Result<Vec<LevelSample>> {
        let mut stmt = self.conn.prepare(
            "SELECT faceit_level, count(*), count(DISTINCT match_id) FROM player_matches
             WHERE faceit_level IS NOT NULL GROUP BY faceit_level ORDER BY faceit_level",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok(LevelSample { level: r.get(0)?, players: r.get(1)?, matches: r.get(2)? })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Every stored report of a player at a FACEIT level, except `exclude`'s.
    pub fn level_reports(&self, level: u8, exclude: Option<u64>) -> Result<Vec<PlayerReport>> {
        Ok(self.group_reports(Group::Level(level), exclude)?.reports)
    }

    /// Every stored report of a player in `group`, except `exclude`'s.
    pub fn group_reports(&self, group: Group, exclude: Option<u64>) -> Result<GroupReports> {
        let exclude = exclude.map_or(-1, |id| id as i64);
        let rows: Vec<(i64, String)> = match group {
            Group::Level(l) => self.rows(
                "SELECT match_id, report FROM player_matches
                 WHERE faceit_level = ?1 AND steamid != ?2",
                params![l, exclude],
            )?,
            Group::Elo { min, max } => self.rows(
                "SELECT match_id, report FROM player_matches
                 WHERE faceit_elo BETWEEN ?1 AND ?2 AND steamid != ?3",
                params![min, max.map_or(i64::MAX, i64::from), exclude],
            )?,
            Group::Lobbies(steamid) => self.rows(
                "SELECT p.match_id, p.report FROM player_matches p JOIN matches m ON m.id = p.match_id
                 WHERE m.source = 'local' AND p.steamid != ?1 AND p.steamid != ?2
                   AND p.match_id IN (SELECT match_id FROM player_matches WHERE steamid = ?1)",
                params![steamid as i64, exclude],
            )?,
        };
        let mut reports = Vec::new();
        let mut matches = std::collections::HashSet::new();
        for (match_id, json) in rows {
            matches.insert(match_id);
            reports.push(serde_json::from_str(&json)?);
        }
        Ok(GroupReports { reports, matches: matches.len() as i64 })
    }

    /// Every stored match's identifying details.
    pub fn match_keys(&self) -> Result<Vec<MatchKey>> {
        let mut stmt = self.conn.prepare(
            // The score as seen by the player who was there longest.
            "SELECT m.id, m.map, m.played_at, m.duration_s, m.faceit_match_id, m.leetify_id,
                    (SELECT rounds_won FROM player_matches WHERE match_id = m.id
                     ORDER BY rounds_won + rounds_lost DESC LIMIT 1),
                    (SELECT rounds_lost FROM player_matches WHERE match_id = m.id
                     ORDER BY rounds_won + rounds_lost DESC LIMIT 1)
             FROM matches m",
        )?;
        let rows = stmt.query_map([], |r| {
            let (a, b): (i32, i32) = (r.get(6)?, r.get(7)?);
            Ok(MatchKey {
                id: r.get(0)?,
                map: r.get(1)?,
                played_at: r.get(2)?,
                duration_s: r.get(3)?,
                faceit_match_id: r.get(4)?,
                leetify_id: r.get(5)?,
                scores: (a.max(b), a.min(b)),
            })
        })?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Attach Leetify's per-player stats to a stored match. Players Leetify
    /// doesn't list are left as they are.
    pub fn set_leetify(
        &mut self,
        match_id: i64,
        leetify_id: &str,
        players: &HashMap<u64, std::collections::BTreeMap<String, f64>>,
    ) -> Result<usize> {
        let tx = self.conn.transaction()?;
        tx.execute("UPDATE matches SET leetify_id = ?1 WHERE id = ?2", params![leetify_id, match_id])?;
        // New stats change what a review would say.
        tx.execute("DELETE FROM reviews WHERE match_id = ?1", [match_id])?;
        let mut updated = 0;
        {
            let mut read = tx.prepare("SELECT steamid, report FROM player_matches WHERE match_id = ?1")?;
            let rows: Vec<(i64, String)> = read
                .query_map([match_id], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect::<Result<_, _>>()?;
            let mut write = tx.prepare("UPDATE player_matches SET report = ?1 WHERE match_id = ?2 AND steamid = ?3")?;
            for (steamid, json) in rows {
                let Some(stats) = players.get(&(steamid as u64)) else { continue };
                let mut report: PlayerReport = serde_json::from_str(&json)?;
                report.leetify = Some(stats.clone());
                write.execute(params![serde_json::to_string(&report)?, match_id, steamid])?;
                updated += 1;
            }
        }
        tx.commit()?;
        Ok(updated)
    }

    /// Where the match's demo was when it was saved.
    pub fn demo_path(&self, match_id: i64) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT demo_path FROM matches WHERE id = ?1", [match_id], |r| r.get(0))
            .optional()?)
    }

    /// A match's rounds and deaths: `None` if it was analyzed before they
    /// were recorded (analyze the demo again to get them).
    pub fn timeline(&self, match_id: i64) -> Result<Option<Timeline>> {
        let json: Option<String> = self
            .conn
            .query_row("SELECT timeline FROM matches WHERE id = ?1", [match_id], |r| r.get(0))
            .optional()?
            .flatten();
        json.map(|j| serde_json::from_str(&j).with_context(|| format!("reading the timeline of match {match_id}")))
            .transpose()
    }

    /// The saved review for `key`, unless it was written under another version.
    pub fn review(&self, key: ReviewKey) -> Result<Option<SavedReview>> {
        Ok(self
            .conn
            .query_row(
                "SELECT review, facts, created_at FROM reviews
                 WHERE match_id = ?1 AND steamid = ?2 AND model = ?3 AND compared = ?4 AND version = ?5",
                params![key.match_id, key.steamid as i64, key.model, key.compared, key.version],
                |r| Ok(SavedReview { review: r.get(0)?, facts: r.get(1)?, created_at: r.get(2)? }),
            )
            .optional()?)
    }

    /// Save a review, replacing an earlier one for the same match, player,
    /// model and comparison.
    pub fn save_review(&self, key: ReviewKey, review: &str, facts: &str) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO reviews (match_id, steamid, model, compared, version, review, facts, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, unixepoch())",
            params![key.match_id, key.steamid as i64, key.model, key.compared, key.version, review, facts],
        )?;
        Ok(())
    }

    /// Where every stored match's demo was when it was saved.
    pub fn demo_paths(&self) -> Result<std::collections::HashSet<String>> {
        let mut stmt = self.conn.prepare("SELECT demo_path FROM matches")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Valve match IDs of stored matchmaking matches.
    pub fn valve_match_ids(&self) -> Result<std::collections::HashSet<u64>> {
        let mut stmt = self.conn.prepare("SELECT valve_match_id FROM matches WHERE valve_match_id IS NOT NULL")?;
        let rows = stmt.query_map([], |r| r.get::<_, i64>(0))?;
        rows.map(|id| Ok(id? as u64)).collect()
    }

    /// How many stored matches a player played in.
    pub fn player_match_count(&self, steamid: u64) -> Result<i64> {
        Ok(self.conn.query_row(
            "SELECT count(*) FROM player_matches WHERE steamid = ?1",
            [steamid as i64],
            |r| r.get(0),
        )?)
    }

    /// (match ID, report JSON) rows of a query.
    fn rows(&self, sql: &str, params: impl rusqlite::Params) -> Result<Vec<(i64, String)>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, |r| Ok((r.get(0)?, r.get(1)?)))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    pub fn match_count(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT count(*) FROM matches", [], |r| r.get(0))?)
    }
}

/// Content hash identifying a demo file.
pub fn demo_hash(path: &Path) -> Result<String> {
    let file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(file)?;
    Ok(hasher.finalize().to_hex().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::{MatchResult, PlayerMetrics, PlayerStats};

    fn player(steamid: u64, name: &str, kills: i32) -> PlayerReport {
        PlayerReport {
            steamid,
            name: name.into(),
            rounds_won: 13,
            rounds_lost: 7,
            result: MatchResult::Win,
            stats: PlayerStats { kills, ..Default::default() },
            metrics: PlayerMetrics::default(),
            insights: vec![],
            leetify: None,
        }
    }

    fn report(played_at: i64, players: Vec<PlayerReport>) -> MatchReport {
        MatchReport {
            map: "de_mirage".into(),
            tickrate: 64.0,
            rounds: 20,
            duration_seconds: 1800.0,
            played_at,
            valve_match_id: Some(3842710995680100754),
            line_of_sight: false,
            players,
            timeline: Timeline::default(),
        }
    }

    #[test]
    fn analyzing_again_keeps_leetify_stats_and_stores_the_timeline() -> Result<()> {
        use cs2_analysis::timeline::Death;

        let mut store = Store::open_in_memory()?;
        let Saved::Inserted(id) =
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3), player(2, "q", 1)]), &MatchMeta::default())?
        else {
            panic!("expected an insert")
        };
        assert_eq!(store.timeline(id)?, Some(Timeline::default()));
        store.set_leetify(id, "leetify-1", &[(1, [("leetify_rating".to_string(), 0.05)].into())].into())?;

        let mut again = report(1, vec![player(1, "p", 4), player(2, "q", 1)]);
        again.timeline.deaths.push(Death { round: 3, victim: 2, killer: Some(1), ..Default::default() });
        let Saved::Replaced(new_id) = store.save("a", Path::new("a.dem"), &again, &MatchMeta::default())? else {
            panic!("expected a replacement")
        };
        let stored = store.stored_match(new_id)?.expect("stored");
        assert_eq!(stored.leetify_id.as_deref(), Some("leetify-1"));
        let p = stored.players.iter().find(|p| p.report.steamid == 1).expect("player 1");
        assert_eq!(p.report.stats.kills, 4, "the new analysis");
        assert_eq!(p.report.leetify.as_ref().and_then(|l| l.get("leetify_rating")), Some(&0.05));
        assert!(stored.players.iter().find(|p| p.report.steamid == 2).expect("player 2").report.leetify.is_none());
        assert_eq!(store.timeline(new_id)?.expect("timeline").deaths[0].round, 3);
        assert_eq!(store.timeline(999)?, None);
        Ok(())
    }

    #[test]
    fn saves_and_reads_back_newest_first() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let me = 76561198000000001;
        store.save("a", Path::new("a.dem"), &report(100, vec![player(me, "me", 10)]), &MatchMeta::default())?;
        store.save("b", Path::new("b.dem"), &report(200, vec![player(me, "me", 20), player(2, "x", 5)]), &MatchMeta::default())?;

        let matches = store.player_matches(me, None)?;
        assert_eq!(matches.iter().map(|m| m.report.stats.kills).collect::<Vec<_>>(), [20, 10]);
        assert_eq!(matches[0].report.result, MatchResult::Win);
        assert_eq!(store.player_matches(me, Some(1))?.len(), 1);
        assert_eq!(store.find_player("ME")?, Some((me, "me".into())));
        Ok(())
    }

    #[test]
    fn saving_the_same_demo_replaces_it() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        assert!(matches!(store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3)]), &MatchMeta::default())?, Saved::Inserted(_)));
        assert!(matches!(store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 4)]), &MatchMeta::default())?, Saved::Replaced(_)));
        assert_eq!(store.match_count()?, 1);
        assert_eq!(store.demo_paths()?, ["a.dem".to_string()].into());
        assert_eq!(store.player_matches(1, None)?[0].report.stats.kills, 4);
        assert_eq!(store.analysis_version("a")?, Some(cs2_analysis::ANALYSIS_VERSION));
        assert_eq!(store.analysis_version("missing")?, None);
        Ok(())
    }

    #[test]
    fn faceit_levels_feed_baselines() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let me = 76561198000000001;
        let meta = MatchMeta {
            faceit_match_id: Some("1-abc".into()),
            faceit_levels: [(me, 5), (2, 10), (3, 10)].into(),
            faceit_elos: [(2, 2100), (3, 2900)].into(),
        };
        let players = vec![player(me, "me", 1), player(2, "a", 20), player(3, "b", 30), player(4, "nolevel", 0)];
        store.save("f", Path::new("f.dem"), &report(1, players), &meta)?;
        store.save("v", Path::new("v.dem"), &report(2, vec![player(2, "a", 9)]), &MatchMeta::default())?;

        assert_eq!(
            store.level_samples()?,
            [LevelSample { level: 5, players: 1, matches: 1 }, LevelSample { level: 10, players: 2, matches: 1 }]
        );
        let mut tens: Vec<i32> = store.level_reports(10, Some(me))?.iter().map(|r| r.stats.kills).collect();
        tens.sort();
        assert_eq!(tens, [20, 30]);
        assert!(store.level_reports(5, Some(me))?.is_empty(), "you are left out of your own baseline");
        let band = store.group_reports(Group::Elo { min: 2500, max: None }, None)?;
        assert_eq!((band.reports.len(), band.reports[0].stats.kills, band.matches), (1, 30, 1));
        assert_eq!(store.group_reports(Group::Elo { min: 2000, max: Some(2100) }, None)?.reports.len(), 1);
        // Player 2 played the FACEIT match and a local one with nobody else.
        assert!(store.group_reports(Group::Lobbies(2), None)?.reports.is_empty(), "FACEIT matches aren't lobbies");
        assert_eq!(store.faceit_match_id("f")?, Some(Some("1-abc".into())));
        assert_eq!(store.faceit_match_id("v")?, Some(None));
        assert_eq!(store.faceit_match_id("none")?, None);
        assert!(store.faceit_match_imported("1-abc")?);
        assert_eq!(store.player_match_count(2)?, 2);
        assert_eq!(store.player_match_count(me)?, 1);
        assert_eq!(store.player_match_count(999)?, 0);
        assert!(store.valve_match_ids()?.contains(&3842710995680100754));

        let keys = store.match_keys()?;
        let k = keys.iter().find(|k| k.faceit_match_id.as_deref() == Some("1-abc")).unwrap();
        let id = k.id;
        assert_eq!((k.scores, k.leetify_id.as_deref()), ((13, 7), None));
        let stats: HashMap<u64, std::collections::BTreeMap<String, f64>> =
            [(2, [("preaim".to_string(), 9.5)].into())].into();
        assert_eq!(store.set_leetify(id, "lf-1", &stats)?, 1);
        let m = store.stored_match(id)?.unwrap();
        let bob = m.players.iter().find(|p| p.report.steamid == 2).unwrap();
        assert_eq!(bob.report.leetify.as_ref().unwrap()["preaim"], 9.5);
        assert!(m.players.iter().find(|p| p.report.steamid == me).unwrap().report.leetify.is_none());
        assert_eq!(store.match_keys()?.iter().find(|k| k.id == id).unwrap().leetify_id.as_deref(), Some("lf-1"));
        assert!(!store.faceit_match_imported("1-zzz")?);
        Ok(())
    }

    #[test]
    fn reads_whole_matches_and_lists_players() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let meta = MatchMeta {
            faceit_match_id: Some("1-x".into()),
            faceit_levels: [(2, 9)].into(),
            faceit_elos: [(2, 1900)].into(),
        };
        let Saved::Inserted(id) =
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "alice", 5), player(2, "bob", 9)]), &meta)?
        else {
            panic!("expected an insert")
        };
        store.save("b", Path::new("b.dem"), &report(2, vec![player(1, "alice2", 3)]), &MatchMeta::default())?;

        let m = store.stored_match(id)?.expect("stored");
        assert_eq!((m.source.as_str(), m.faceit_match_id.as_deref()), ("faceit", Some("1-x")));
        assert_eq!(m.players[0].report.name, "bob", "sorted by kills");
        assert_eq!((m.players[0].faceit_level, m.players[0].faceit_elo), (Some(9), Some(1900)));
        assert!(store.stored_match(999)?.is_none());

        let all = store.players("", 10)?;
        assert_eq!(all[0], KnownPlayer { steamid: 1, name: "alice2".into(), matches: 2 });
        assert_eq!(store.players("bo", 10)?.len(), 1);
        Ok(())
    }

    #[test]
    fn reviews_are_kept_per_model_and_version() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let Saved::Inserted(id) =
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3)]), &MatchMeta::default())?
        else {
            panic!("expected an insert")
        };
        let key = ReviewKey { match_id: id, steamid: 1, model: "big.gguf", compared: "lobbies/10", version: "1.1" };
        assert_eq!(store.review(key)?, None);
        store.save_review(key, "{\"v\":1}", "{}")?;
        store.save_review(key, "{\"v\":2}", "{}")?;
        assert_eq!(store.review(key)?.map(|r| r.review).as_deref(), Some("{\"v\":2}"), "a new one replaces the old");
        assert_eq!(store.review(ReviewKey { model: "small.gguf", ..key })?, None);
        assert_eq!(store.review(ReviewKey { compared: "L10/10", ..key })?, None);
        assert_eq!(store.review(ReviewKey { version: "2.1", ..key })?, None, "written for an older prompt");

        // New Leetify stats or a new analysis make the review out of date.
        store.set_leetify(id, "leetify-1", &HashMap::new())?;
        assert_eq!(store.review(key)?, None);
        store.save_review(key, "{}", "{}")?;
        let Saved::Replaced(new_id) =
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 4)]), &MatchMeta::default())?
        else {
            panic!("expected a replacement")
        };
        assert_eq!(store.review(ReviewKey { match_id: new_id, ..key })?, None);
        let left: i64 = store.conn.query_row("SELECT count(*) FROM reviews", [], |r| r.get(0))?;
        assert_eq!(left, 0);
        Ok(())
    }

    #[test]
    fn match_keys_use_one_sides_score() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let mut loser = player(2, "b", 3);
        (loser.rounds_won, loser.rounds_lost) = (7, 13);
        let mut late_joiner = player(3, "c", 1);
        (late_joiner.rounds_won, late_joiner.rounds_lost) = (2, 3);
        store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "a", 9), loser, late_joiner]), &MatchMeta::default())?;
        assert_eq!(store.match_keys()?[0].scores, (13, 7));
        let lobby = store.group_reports(Group::Lobbies(1), None)?;
        assert_eq!((lobby.reports.len(), lobby.matches), (2, 1));
        Ok(())
    }

    #[test]
    fn reopening_keeps_data_and_skips_migrations() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-store-test-{}", std::process::id()));
        let path = dir.join("m.db");
        {
            let mut store = Store::open(&path)?;
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3)]), &MatchMeta::default())?;
        }
        let store = Store::open(&path)?;
        assert_eq!(store.match_count()?, 1);
        drop(store);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
