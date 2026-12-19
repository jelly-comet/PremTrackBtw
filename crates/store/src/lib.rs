//! Match history in a local SQLite database.
//!
//! Each analyzed demo is one `matches` row, plus one `player_matches` row per
//! player holding a few columns for quick SQL and the full player report as
//! JSON. Demos are identified by a hash of their contents, so importing the
//! same file twice (even renamed) is a no-op.

use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result};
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

    /// Store a match, replacing an earlier analysis of the same demo.
    pub fn save(&mut self, demo_hash: &str, demo_path: &Path, report: &MatchReport) -> Result<Saved> {
        let tx = self.conn.transaction()?;
        let replaced = tx.execute("DELETE FROM matches WHERE demo_hash = ?1", [demo_hash])? > 0;
        tx.execute(
            "INSERT INTO matches (demo_hash, demo_path, valve_match_id, map, rounds, tickrate,
                 duration_s, played_at, analyzed_at, analysis_version)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, unixepoch(), ?9)",
            params![
                demo_hash,
                demo_path.to_string_lossy(),
                report.valve_match_id.map(|id| id as i64),
                report.map,
                report.rounds,
                report.tickrate,
                report.duration_seconds,
                report.played_at,
                cs2_analysis::ANALYSIS_VERSION,
            ],
        )?;
        let match_id = tx.last_insert_rowid();
        {
            let mut insert = tx.prepare(
                "INSERT INTO player_matches (match_id, steamid, name, result, rounds_won,
                     rounds_lost, kills, deaths, assists, adr, kast, report)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)",
            )?;
            for p in &report.players {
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
                    serde_json::to_string(p)?,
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
        }
    }

    #[test]
    fn saves_and_reads_back_newest_first() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let me = 76561198000000001;
        store.save("a", Path::new("a.dem"), &report(100, vec![player(me, "me", 10)]))?;
        store.save("b", Path::new("b.dem"), &report(200, vec![player(me, "me", 20), player(2, "x", 5)]))?;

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
        assert!(matches!(store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3)]))?, Saved::Inserted(_)));
        assert!(matches!(store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 4)]))?, Saved::Replaced(_)));
        assert_eq!(store.match_count()?, 1);
        assert_eq!(store.player_matches(1, None)?[0].report.stats.kills, 4);
        assert_eq!(store.analysis_version("a")?, Some(cs2_analysis::ANALYSIS_VERSION));
        assert_eq!(store.analysis_version("missing")?, None);
        Ok(())
    }

    #[test]
    fn reopening_keeps_data_and_skips_migrations() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-store-test-{}", std::process::id()));
        let path = dir.join("m.db");
        {
            let mut store = Store::open(&path)?;
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3)]))?;
        }
        let store = Store::open(&path)?;
        assert_eq!(store.match_count()?, 1);
        drop(store);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
