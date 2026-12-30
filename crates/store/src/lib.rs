//! Match history in a local SQLite database.
//!
//! Each analyzed demo is one `matches` row, plus one `player_matches` row per
//! player holding a few columns for quick SQL and the full player report as
//! JSON. Demos are identified by a hash of their contents, so importing the
//! same file twice (even renamed) is a no-op.

mod gear;
mod training;

use std::collections::HashMap;
use std::fs::File;
use std::path::Path;

use anyhow::{Context, Result};
use cs2_analysis::rank::{Rank, season_start};
use cs2_analysis::timeline::Timeline;
use cs2_analysis::{MatchReport, PlayerReport};
use rusqlite::{Connection, OptionalExtension, params};

pub use gear::{Gear, GearKind, GearSettings, MatchGear};
pub use training::Training;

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
    -- AI reviews, kept so a match is only reviewed once per model.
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
"#, r#"
    -- FACEIT demos and what FACEIT said about their players are no longer kept.
    DELETE FROM reviews WHERE match_id IN (SELECT id FROM matches WHERE faceit_match_id IS NOT NULL);
    DELETE FROM player_matches WHERE match_id IN (SELECT id FROM matches WHERE faceit_match_id IS NOT NULL);
    DELETE FROM matches WHERE faceit_match_id IS NOT NULL;
    DROP INDEX player_matches_faceit_level;
    ALTER TABLE player_matches DROP COLUMN faceit_level;
    ALTER TABLE player_matches DROP COLUMN faceit_elo;
    ALTER TABLE matches DROP COLUMN faceit_match_id;
    ALTER TABLE matches DROP COLUMN source;
"#, r#"
    -- Leetify links are no longer kept either.
    ALTER TABLE matches DROP COLUMN leetify_id;
"#, r#"
    -- The analysis version that couldn't read the match's demo again, so it
    -- isn't tried at every sync; NULL when none failed.
    ALTER TABLE matches ADD COLUMN failed_version INTEGER;
"#, r#"
    -- The game's rank type of the match (11 for Premier), from its players'
    -- ranks; 0 for unranked modes. NULL when it isn't known: the match was
    -- analyzed before ranks were read (version 5), or they couldn't be read.
    ALTER TABLE matches ADD COLUMN rank_kind INTEGER;
    UPDATE matches SET rank_kind =
        (SELECT max(json_extract(report, '$.rank.kind')) FROM player_matches WHERE match_id = matches.id);
    UPDATE matches SET rank_kind = 0 WHERE rank_kind IS NULL AND analysis_version >= 5;
"#, r#"
    -- The match's swing events (JSON), apart from the reports since only the
    -- match's page reads them. NULL when analyzed before they were kept.
    ALTER TABLE matches ADD COLUMN swing TEXT;
"#, r#"
    -- Each automatic gun's recoil per bullet in the match (JSON), from every
    -- hit. NULL when analyzed before it was kept (version 13).
    ALTER TABLE matches ADD COLUMN recoil TEXT;
"#, r#"
    -- What a model wrote besides match reviews (reports over several
    -- matches, explained rounds, map briefings), kept so it is only written
    -- once. `subject` says what of its kind it is about.
    CREATE TABLE ai_texts (
        kind       TEXT    NOT NULL,
        steamid    INTEGER NOT NULL,
        subject    TEXT    NOT NULL,
        model      TEXT    NOT NULL,
        version    TEXT    NOT NULL,
        match_id   INTEGER REFERENCES matches(id) ON DELETE CASCADE,
        answer     TEXT    NOT NULL,
        facts      TEXT    NOT NULL,
        created_at INTEGER NOT NULL,
        PRIMARY KEY (kind, steamid, subject, model)
    );
    -- What a player is working on, and what it is measured by.
    CREATE TABLE goals (
        id         INTEGER PRIMARY KEY,
        steamid    INTEGER NOT NULL,
        measure    TEXT    NOT NULL,
        title      TEXT    NOT NULL,
        advice     TEXT    NOT NULL,
        -- When the newest match was played when it was set: later ones count.
        since      INTEGER NOT NULL,
        created_at INTEGER NOT NULL,
        -- When it was reached or given up; NULL while it is worked on.
        closed_at  INTEGER
    );
    CREATE INDEX goals_steamid ON goals(steamid);
"#, r#"
    -- When the newest match a text was written from was played: matches
    -- after it are new to the text. NULL for a text that matches don't
    -- change, and for one saved before this was kept.
    ALTER TABLE ai_texts ADD COLUMN known_until INTEGER;
"#, r#"
    -- The mice and keyboards a player configured: `dpi` and `sensitivity`
    -- for a mouse, `actuation` and `rapid_trigger` (mm) for a keyboard.
    CREATE TABLE gear (
        id            INTEGER PRIMARY KEY,
        steamid       INTEGER NOT NULL,
        kind          TEXT    NOT NULL,
        name          TEXT    NOT NULL,
        dpi           INTEGER,
        sensitivity   REAL,
        actuation     REAL,
        rapid_trigger REAL
    );
    CREATE INDEX gear_steamid ON gear(steamid, kind);
    -- From when on matches count for which gear, until the next row of the
    -- kind. NULL once the gear is deleted: they then count for none.
    CREATE TABLE gear_in_use (
        steamid INTEGER NOT NULL,
        kind    TEXT    NOT NULL,
        since   INTEGER NOT NULL,
        gear_id INTEGER REFERENCES gear(id) ON DELETE SET NULL,
        PRIMARY KEY (steamid, kind, since)
    );
    -- The gear picked for a match instead of the one in use; NULL for none.
    CREATE TABLE match_gear (
        match_id INTEGER NOT NULL REFERENCES matches(id) ON DELETE CASCADE,
        steamid  INTEGER NOT NULL,
        kind     TEXT    NOT NULL,
        gear_id  INTEGER REFERENCES gear(id) ON DELETE SET NULL,
        PRIMARY KEY (match_id, steamid, kind)
    );
"#, r#"
    -- Every moment of the players' hands in the match (JSON): first shots
    -- after a run, flicks and sprays. NULL when analyzed before they were
    -- kept (version 20).
    ALTER TABLE matches ADD COLUMN hands TEXT;
"#, r#"
    -- How every smoke, flash and fire of the match was thrown, and the deaths
    -- a smoke could have prevented (JSON). NULL when analyzed before they
    -- were kept (version 23).
    ALTER TABLE matches ADD COLUMN throws TEXT;
"#, r#"
    -- The finished runs of the trainer's drills: how each went (JSON).
    CREATE TABLE trainings (
        id      INTEGER PRIMARY KEY,
        steamid INTEGER NOT NULL,
        at      INTEGER NOT NULL,
        outcome TEXT    NOT NULL
    );
    CREATE INDEX trainings_steamid ON trainings(steamid, at);
"#];

pub struct Store {
    conn: Connection,
    /// Leave out the matches of other modes than Premier ([`Store::premier_only`]).
    premier_only: bool,
}

/// One player's side of one stored match.
#[derive(Debug, Clone)]
pub struct PlayerMatch {
    pub match_id: i64,
    pub map: String,
    pub rounds: i32,
    pub tickrate: f32,
    pub played_at: i64,
    pub demo_path: String,
    pub report: PlayerReport,
}

/// Stored reports of a group of players.
#[derive(Debug, Clone)]
pub struct GroupReports {
    pub reports: Vec<PlayerReport>,
    /// Matches the reports come from.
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

/// A saved text of a model's that isn't a match review.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedText {
    pub saved: SavedReview,
    /// When the newest match it was written from was played; `None` for one
    /// that matches don't change, or saved before this was kept.
    pub known_until: Option<i64>,
}

/// Which text a model wrote: of what kind, about whom and what, by which model.
#[derive(Debug, Clone, Copy)]
pub struct TextKey<'a> {
    pub kind: &'a str,
    pub steamid: u64,
    /// What of its kind it is about (a map, a round, a number of matches).
    pub subject: &'a str,
    /// The model's file name.
    pub model: &'a str,
    /// Version of the prompt and facts; texts of another aren't returned.
    pub version: &'a str,
}

/// Something a player is working on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Goal {
    pub id: i64,
    /// What it is measured by, as the caller names it.
    pub measure: String,
    pub title: String,
    /// Matches played after this moment count towards it.
    pub since: i64,
}

/// One stored match with every player's report.
#[derive(Debug, Clone)]
pub struct StoredMatch {
    pub id: i64,
    pub map: String,
    pub rounds: i32,
    pub played_at: i64,
    pub duration_s: f64,
    /// Most kills first.
    pub players: Vec<PlayerReport>,
    /// What moved each player's win probability, or `None` when the match
    /// was analyzed before these were kept (version 12).
    pub swing: Option<Vec<cs2_analysis::impact::SwingEvent>>,
    /// A sync would analyze the match again if it is outdated: its demo is
    /// still there, and this version of the analysis hasn't failed to read it.
    pub can_reanalyze: bool,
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

    /// A number that changes whenever another connection commits, in this
    /// process or another, and never for this connection's own writes or
    /// reads: a long-lived `Store` asks it to tell that the database changed.
    pub fn data_version(&self) -> Result<i64> {
        Ok(self.conn.pragma_query_value(None, "data_version", |r| r.get(0))?)
    }

    fn init(mut conn: Connection) -> Result<Self> {
        conn.pragma_update(None, "foreign_keys", true)?;
        let version = |conn: &Connection| conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0));
        // The write lock is only taken when there is something to migrate.
        while (version(&conn)? as usize) < MIGRATIONS.len() {
            // A migration and its version number are one transaction: it is
            // never left half done, and of two connections opened at once
            // (the app reads on several threads) only one runs it. The other
            // waits for the lock, then finds the version already moved on.
            let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
            let current = version(&tx)?;
            if let Some(sql) = MIGRATIONS.get(current as usize) {
                tx.execute_batch(sql)
                    .with_context(|| format!("running database migration {}", current + 1))?;
                tx.pragma_update(None, "user_version", current + 1)?;
            }
            tx.commit()?;
        }
        Ok(Self { conn, premier_only: false })
    }

    /// Read only Premier matches: no Competitive, Wingman or unranked ones.
    /// A match whose mode isn't known (analyzed before ranks were read, or
    /// its ranks couldn't be read) is kept rather than lost from sight.
    /// Saving is unaffected.
    pub fn premier_only(self) -> Self {
        Self { premier_only: true, ..self }
    }

    /// The SQL condition that keeps the rows whose match (the `match_id`
    /// column) is read: all of them, or only those [`Store::premier_only`] keeps.
    fn only(&self, match_id: &str) -> String {
        if self.premier_only {
            format!(
                "{match_id} IN (SELECT id FROM matches WHERE rank_kind = {} OR rank_kind IS NULL)",
                Rank::PREMIER
            )
        } else {
            "1".into()
        }
    }

    /// How many of a player's stored matches this store leaves out: those of
    /// other modes when it is [`Store::premier_only`], else none.
    pub fn left_out(&self, steamid: u64) -> Result<i64> {
        if !self.premier_only {
            return Ok(0);
        }
        Ok(self.conn.query_row(
            &format!("SELECT count(*) FROM player_matches WHERE steamid = ?1 AND NOT ({})", self.only("match_id")),
            [steamid as i64],
            |r| r.get(0),
        )?)
    }

    /// Each automatic gun's recoil per bullet, added up over every match this
    /// store reads (see [`MatchReport::recoil`]).
    pub fn recoil(&self) -> Result<Vec<cs2_analysis::guns::Trace>> {
        let mut stmt = self.conn.prepare(&format!("SELECT id, recoil FROM matches WHERE recoil IS NOT NULL AND {}", self.only("id")))?;
        let mut all = Vec::new();
        for row in stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))? {
            let (id, json) = row?;
            match serde_json::from_str::<Vec<cs2_analysis::guns::Trace>>(&json) {
                Ok(traces) => cs2_analysis::guns::Trace::merge(&mut all, &traces),
                Err(e) => eprintln!("prem-track-btw: the recoil of match {id}: {e}"),
            }
        }
        Ok(all)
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

    /// Store a match. An earlier analysis of the same demo is replaced in
    /// place: the match keeps its ID and its reviews.
    pub fn save(
        &mut self,
        demo_hash: &str,
        demo_path: &Path,
        report: &MatchReport,
    ) -> Result<Saved> {
        let tx = self.conn.transaction()?;
        let existing: Option<i64> =
            tx.query_row("SELECT id FROM matches WHERE demo_hash = ?1", [demo_hash], |r| r.get(0)).optional()?;
        let values = params![
            demo_hash,
            demo_path.to_string_lossy(),
            report.valve_match_id.map(|id| id as i64),
            report.map,
            report.rounds,
            report.tickrate,
            report.duration_seconds,
            report.played_at,
            cs2_analysis::ANALYSIS_VERSION,
            serde_json::to_string(&report.timeline)?,
            rank_kind(report),
            serde_json::to_string(&report.swing)?,
            serde_json::to_string(&report.recoil)?,
            report.hands.as_ref().map(serde_json::to_string).transpose()?,
            report.throws.as_ref().map(serde_json::to_string).transpose()?,
        ];
        let match_id = match existing {
            Some(id) => {
                tx.execute(
                    "UPDATE matches SET demo_path = ?2, valve_match_id = ?3, map = ?4, rounds = ?5,
                         tickrate = ?6, duration_s = ?7, played_at = ?8, analyzed_at = unixepoch(),
                         analysis_version = ?9, timeline = ?10, failed_version = NULL, rank_kind = ?11,
                         swing = ?12, recoil = ?13, hands = ?14, throws = ?15
                     WHERE demo_hash = ?1",
                    values,
                )?;
                tx.execute("DELETE FROM player_matches WHERE match_id = ?1", [id])?;
                id
            }
            None => {
                tx.execute(
                    "INSERT INTO matches (demo_hash, demo_path, valve_match_id, map, rounds, tickrate,
                         duration_s, played_at, analyzed_at, analysis_version, timeline, rank_kind, swing, recoil, hands, throws)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, unixepoch(), ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
                    values,
                )?;
                tx.last_insert_rowid()
            }
        };
        let replaced = existing.is_some();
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
                    serde_json::to_string(&p)?,
                ])?;
            }
        }
        tx.commit()?;
        Ok(if replaced { Saved::Replaced(match_id) } else { Saved::Inserted(match_id) })
    }

    /// A player's matches, newest first.
    pub fn player_matches(&self, steamid: u64, limit: Option<usize>) -> Result<Vec<PlayerMatch>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT m.id, m.map, m.rounds, m.played_at, m.demo_path, p.report, m.tickrate
             FROM player_matches p JOIN matches m ON m.id = p.match_id
             WHERE p.steamid = ?1 AND {}
             ORDER BY m.played_at DESC, m.id DESC
             LIMIT ?2",
            self.only("p.match_id"),
        ))?;
        let season = self.season_start(steamid)?;
        let limit = limit.map_or(-1, |l| l as i64);
        let rows = stmt.query_map(params![steamid as i64, limit], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, i32>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, String>(4)?,
                r.get::<_, String>(5)?,
                r.get::<_, f32>(6)?,
            ))
        })?;
        rows.map(|row| {
            let (match_id, map, rounds, played_at, demo_path, json, tickrate) = row?;
            let mut report = serde_json::from_str(&json)
                .with_context(|| format!("reading stored report for match {match_id}"))?;
            mark_season(&mut report, played_at, season);
            Ok(PlayerMatch { match_id, map, rounds, tickrate, played_at, demo_path, report })
        })
        .collect()
    }

    /// When the first match of `steamid`'s latest Premier season was played,
    /// if matches of an earlier one are saved too.
    fn season_start(&self, steamid: u64) -> Result<Option<i64>> {
        let mut stmt = self.conn.prepare(
            "SELECT m.played_at, json_extract(p.report, '$.rank')
             FROM player_matches p JOIN matches m ON m.id = p.match_id
             WHERE p.steamid = ?1 AND m.rank_kind = ?2 AND json_extract(p.report, '$.rank') IS NOT NULL
             ORDER BY m.played_at, m.id",
        )?;
        let rows = stmt.query_map(params![steamid as i64, Rank::PREMIER], |r| Ok((r.get(0)?, r.get::<_, String>(1)?)))?;
        let mut played = Vec::new();
        let mut ranks = Vec::new();
        for row in rows {
            let (at, json) = row?;
            played.push(at);
            ranks.push(serde_json::from_str(&json)?);
        }
        Ok(match season_start(&ranks) {
            0 => None,
            first => Some(played[first]),
        })
    }

    /// The average Premier rating going into the match, of the players that
    /// had one ([`Rank::premier_before`]), in each of this player's Premier
    /// matches: by match id.
    pub fn premier_averages(&self, steamid: u64) -> Result<HashMap<i64, i32>> {
        let mut stmt = self.conn.prepare(
            "SELECT p.match_id, avg(json_extract(p.report, '$.rank.before'))
             FROM player_matches p JOIN matches m ON m.id = p.match_id
             WHERE p.match_id IN (SELECT match_id FROM player_matches WHERE steamid = ?1)
               AND m.rank_kind = ?2
               AND json_extract(p.report, '$.rank.before') > 0
             GROUP BY p.match_id",
        )?;
        let rows = stmt.query_map(params![steamid as i64, Rank::PREMIER], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, f64>(1)?.round() as i32))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The SteamID64 and latest name of the player whose name, in their most
    /// recent match, contains `query` (case-insensitive).
    pub fn find_player(&self, query: &str) -> Result<Option<(u64, String)>> {
        Ok(self
            .conn
            .query_row(
                &format!(
                    "SELECT p.steamid, p.name FROM player_matches p JOIN matches m ON m.id = p.match_id
                     WHERE p.name LIKE '%' || ?1 || '%' AND {}
                     ORDER BY m.played_at DESC LIMIT 1",
                    self.only("p.match_id"),
                ),
                [query],
                |r| Ok((r.get::<_, i64>(0)? as u64, r.get(1)?)),
            )
            .optional()?)
    }

    /// A stored match with all its players, if it exists.
    pub fn stored_match(&self, id: i64) -> Result<Option<StoredMatch>> {
        let Some(m) = self
            .conn
            .query_row(
                "SELECT map, rounds, played_at, duration_s, swing, demo_path,
                        failed_version IS NULL OR failed_version < ?2
                 FROM matches WHERE id = ?1",
                params![id, cs2_analysis::ANALYSIS_VERSION],
                |r| {
                    let m = StoredMatch {
                        id,
                        map: r.get(0)?,
                        rounds: r.get(1)?,
                        played_at: r.get(2)?,
                        duration_s: r.get(3)?,
                        players: Vec::new(),
                        swing: None,
                        can_reanalyze: r.get::<_, bool>(6)? && Path::new(&r.get::<_, String>(5)?).exists(),
                    };
                    Ok((m, r.get::<_, Option<String>>(4)?))
                },
            )
            .optional()?
        else {
            return Ok(None);
        };
        let (mut m, swing) = m;
        m.swing = read_extra(id, "swing events", swing);
        let mut stmt =
            self.conn.prepare("SELECT report FROM player_matches WHERE match_id = ?1 ORDER BY kills DESC")?;
        for json in stmt.query_map([id], |r| r.get::<_, String>(0))? {
            m.players.push(
                serde_json::from_str(&json?).with_context(|| format!("reading stored report for match {id}"))?,
            );
        }
        Ok(Some(m))
    }

    /// The reports of everyone else in `steamid`'s matches: teammates and
    /// opponents at their skill level.
    pub fn lobby_reports(&self, steamid: u64) -> Result<GroupReports> {
        let season = self.season_start(steamid)?;
        let mut stmt = self.conn.prepare(&format!(
            "SELECT p.match_id, p.report, m.played_at FROM player_matches p JOIN matches m ON m.id = p.match_id
             WHERE p.steamid != ?1 AND p.match_id IN (SELECT match_id FROM player_matches WHERE steamid = ?1)
               AND {}",
            self.only("p.match_id"),
        ))?;
        let rows = stmt.query_map([steamid as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?, r.get::<_, i64>(2)?)))?;
        let mut reports = Vec::new();
        let mut matches = std::collections::HashSet::new();
        for row in rows {
            let (match_id, json, played_at) = row?;
            matches.insert(match_id);
            let mut report = serde_json::from_str(&json)?;
            mark_season(&mut report, played_at, season);
            reports.push(report);
        }
        Ok(GroupReports { reports, matches: matches.len() as i64 })
    }

    /// Where the demos of matches analyzed by an older version of the
    /// analysis were when they were saved, leaving out those this version
    /// already failed to read again ([`Store::mark_unreadable`]).
    pub fn outdated(&self) -> Result<Vec<String>> {
        let mut stmt = self.conn.prepare(
            "SELECT demo_path FROM matches
             WHERE analysis_version < ?1 AND (failed_version IS NULL OR failed_version < ?1)
             ORDER BY played_at DESC",
        )?;
        let rows = stmt.query_map([cs2_analysis::ANALYSIS_VERSION], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Have the matches on `map` that were analyzed without its mesh, so
    /// without anything that needs to know who saw whom, count as outdated.
    /// Returns how many there are.
    pub fn outdate_without_sight(&self, map: &str) -> Result<usize> {
        Ok(self.conn.execute(
            "UPDATE matches SET analysis_version = 0
             WHERE map = ?1 AND NOT EXISTS
                (SELECT 1 FROM player_matches WHERE match_id = matches.id
                    AND json_extract(report, '$.metrics.engagements.sightings') > 0)",
            [map],
        )?)
    }

    /// Remember that this version of the analysis couldn't read the demo at
    /// `demo_path` again: its outdated matches stay as they are until the
    /// analysis changes.
    pub fn mark_unreadable(&self, demo_path: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE matches SET failed_version = ?1 WHERE demo_path = ?2 AND analysis_version < ?1",
            params![cs2_analysis::ANALYSIS_VERSION, demo_path],
        )?;
        Ok(())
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
        let json = self.match_json("SELECT timeline FROM matches WHERE id = ?1", match_id)?;
        json.map(|j| serde_json::from_str(&j).with_context(|| format!("reading the timeline of match {match_id}")))
            .transpose()
    }

    /// What moved each player's win probability in a match: `None` if it was
    /// analyzed before these were kept, or they can't be read.
    pub fn swing(&self, match_id: i64) -> Result<Option<Vec<cs2_analysis::impact::SwingEvent>>> {
        Ok(read_extra(match_id, "swing events", self.match_json("SELECT swing FROM matches WHERE id = ?1", match_id)?))
    }

    /// Every moment of the players' hands in a match: `None` if it was
    /// analyzed before these were kept, or the demo's input data or what is
    /// stored can't be read. Empty for a
    /// demo without input data.
    pub fn hands(&self, match_id: i64) -> Result<Option<Vec<cs2_analysis::hand::Hand>>> {
        Ok(read_extra(match_id, "hands", self.match_json("SELECT hands FROM matches WHERE id = ?1", match_id)?))
    }

    /// How a match's smokes, flashes and fires were thrown: `None` if it was
    /// analyzed before that was kept, or it can't be read.
    pub fn throws(&self, match_id: i64) -> Result<Option<cs2_analysis::thrown::Throws>> {
        Ok(read_extra(match_id, "throws", self.match_json("SELECT throws FROM matches WHERE id = ?1", match_id)?))
    }

    /// One of a match's JSON columns, which `sql` picks by the match's ID.
    fn match_json(&self, sql: &str, match_id: i64) -> Result<Option<String>> {
        Ok(self.conn.query_row(sql, [match_id], |r| r.get(0)).optional()?.flatten())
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

    /// The saved text for `key`, unless it was written under another version.
    pub fn text(&self, key: TextKey) -> Result<Option<SavedText>> {
        Ok(self
            .conn
            .query_row(
                "SELECT answer, facts, created_at, known_until FROM ai_texts
                 WHERE kind = ?1 AND steamid = ?2 AND subject = ?3 AND model = ?4 AND version = ?5",
                params![key.kind, key.steamid as i64, key.subject, key.model, key.version],
                |r| {
                    let saved = SavedReview { review: r.get(0)?, facts: r.get(1)?, created_at: r.get(2)? };
                    Ok(SavedText { saved, known_until: r.get(3)? })
                },
            )
            .optional()?)
    }

    /// Save a text, replacing an earlier one for the same key. One about a
    /// single match goes when that match does. `known_until` is when the
    /// newest match it was written from was played, if matches change it.
    pub fn save_text(
        &self,
        key: TextKey,
        match_id: Option<i64>,
        known_until: Option<i64>,
        answer: &str,
        facts: &str,
    ) -> Result<()> {
        self.conn.execute(
            "INSERT OR REPLACE INTO ai_texts
                 (kind, steamid, subject, model, version, match_id, known_until, answer, facts, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, unixepoch())",
            params![key.kind, key.steamid as i64, key.subject, key.model, key.version, match_id, known_until, answer, facts],
        )?;
        Ok(())
    }

    /// The IDs of a player's matches, newest first, as [`Store::player_matches`] orders them.
    pub fn match_ids(&self, steamid: u64) -> Result<Vec<i64>> {
        let mut stmt = self.conn.prepare(&format!(
            "SELECT m.id FROM player_matches p JOIN matches m ON m.id = p.match_id
             WHERE p.steamid = ?1 AND {}
             ORDER BY m.played_at DESC, m.id DESC",
            self.only("p.match_id"),
        ))?;
        let rows = stmt.query_map([steamid as i64], |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// The goals a player still works on, oldest first.
    pub fn goals(&self, steamid: u64) -> Result<Vec<Goal>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, measure, title, since FROM goals
             WHERE steamid = ?1 AND closed_at IS NULL ORDER BY created_at, id",
        )?;
        let rows = stmt.query_map([steamid as i64], |r| {
            Ok(Goal { id: r.get(0)?, measure: r.get(1)?, title: r.get(2)?, since: r.get(3)? })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Start a goal that matches played after `since` count towards. Gives its ID.
    pub fn add_goal(&self, steamid: u64, measure: &str, title: &str, advice: &str, since: i64) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO goals (steamid, measure, title, advice, since, created_at) VALUES (?1, ?2, ?3, ?4, ?5, unixepoch())",
            params![steamid as i64, measure, title, advice, since],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Stop working on one of `steamid`'s goals. Says whether it was one.
    pub fn close_goal(&self, steamid: u64, id: i64) -> Result<bool> {
        let closed = self.conn.execute(
            "UPDATE goals SET closed_at = unixepoch() WHERE id = ?1 AND steamid = ?2 AND closed_at IS NULL",
            params![id, steamid as i64],
        )?;
        Ok(closed > 0)
    }

    /// Where every stored match's demo was when it was saved.
    pub fn demo_paths(&self) -> Result<std::collections::HashSet<String>> {
        let mut stmt = self.conn.prepare("SELECT demo_path FROM matches")?;
        let rows = stmt.query_map([], |r| r.get::<_, String>(0))?;
        Ok(rows.collect::<Result<_, _>>()?)
    }

    /// Points the stored matches whose demos were in folder `from` (at any
    /// depth) at the same files in folder `to`, after it was moved there.
    pub fn move_demo_folder(&self, from: &Path, to: &Path) -> Result<usize> {
        let tx = self.conn.unchecked_transaction()?;
        let moved: Vec<(i64, String)> = {
            let mut stmt = tx.prepare("SELECT id, demo_path FROM matches")?;
            let rows = stmt.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
            rows.filter_map(|row| match row {
                Ok((id, path)) => Path::new(&path)
                    .strip_prefix(from)
                    .ok()
                    .map(|rest| Ok((id, to.join(rest).to_string_lossy().into_owned()))),
                Err(e) => Some(Err(e)),
            })
            .collect::<Result<_, _>>()?
        };
        for (id, path) in &moved {
            tx.execute("UPDATE matches SET demo_path = ?2 WHERE id = ?1", params![id, path])?;
        }
        tx.commit()?;
        Ok(moved.len())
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
            &format!("SELECT count(*) FROM player_matches WHERE steamid = ?1 AND {}", self.only("match_id")),
            [steamid as i64],
            |r| r.get(0),
        )?)
    }

    pub fn match_count(&self) -> Result<i64> {
        Ok(self.conn.query_row("SELECT count(*) FROM matches", [], |r| r.get(0))?)
    }
}

/// Something a match can do without, `what` in words. Unreadable counts as
/// missing: the rest of the match still shows.
fn read_extra<T: serde::de::DeserializeOwned>(id: i64, what: &str, json: Option<String>) -> Option<T> {
    serde_json::from_str(&json?).inspect_err(|e| eprintln!("prem-track-btw: the {what} of match {id}: {e}")).ok()
}

/// Mark the rank in `report`, of a match played at `played_at`, when it is
/// from before the Premier season that starts at `season`.
fn mark_season(report: &mut PlayerReport, played_at: i64, season: Option<i64>) {
    if let Some(rank) = &mut report.rank {
        rank.earlier_season = season.is_some_and(|start| played_at < start);
    }
}

/// The game's rank type of a match, from its players' ranks: 0 for a demo
/// without ranks (an unranked mode), `None` when the ranks couldn't be read.
fn rank_kind(report: &MatchReport) -> Option<i32> {
    match report.players.iter().find_map(|p| p.rank) {
        Some(rank) => Some(rank.kind),
        None => report.ranks_read.then_some(0),
    }
}

/// Whether a match is of another mode than Premier: one that
/// [`Store::premier_only`] leaves out. Not when its mode isn't known.
pub fn other_mode(report: &MatchReport) -> bool {
    rank_kind(report).is_some_and(|kind| kind != Rank::PREMIER)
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
    use cs2_analysis::impact::{SwingEvent, SwingKind};

    #[test]
    fn moves_demo_folder() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        store.save("a", Path::new("/data/cs2-demo/demos/a.dem"), &report(1, vec![player(1, "p", 0)]))?;
        store.save("b", Path::new("/steam/replays/b.dem"), &report(2, vec![player(1, "p", 0)]))?;
        store.save("c", Path::new("/data/cs2-demo-other/c.dem"), &report(3, vec![player(1, "p", 0)]))?;
        let moved = store.move_demo_folder(Path::new("/data/cs2-demo"), Path::new("/data/prem-track-btw"))?;
        assert_eq!(moved, 1);
        let paths = store.demo_paths()?;
        let expected = ["/data/prem-track-btw/demos/a.dem", "/steam/replays/b.dem", "/data/cs2-demo-other/c.dem"];
        assert_eq!(paths, expected.iter().map(|p| p.to_string()).collect());
        Ok(())
    }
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
            rank: None,
            crosshair: None,
        }
    }

    fn ranked(steamid: u64, rank: Rank) -> PlayerReport {
        PlayerReport { rank: Some(rank), ..player(steamid, "p", 0) }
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
            ranks_read: true,
            players,
            timeline: Timeline::default(),
            swing: Vec::new(),
            recoil: Vec::new(),
            hands: Some(Vec::new()),
            throws: None,
        }
    }

    #[test]
    fn the_players_hands_come_back() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let hand = cs2_analysis::hand::Hand { steamid: 1, commands: 9, sensitivity: Some(1.25), ..Default::default() };
        let r = MatchReport { hands: Some(vec![hand.clone()]), ..report(1, vec![player(1, "p", 0)]) };
        let Saved::Inserted(id) = store.save("a", Path::new("a.dem"), &r)? else { panic!("expected an insert") };
        assert_eq!(store.hands(id)?, Some(vec![hand]));
        let Saved::Inserted(without) = store.save("b", Path::new("b.dem"), &report(2, vec![player(1, "p", 0)]))? else { panic!("expected an insert") };
        assert_eq!(store.hands(without)?, Some(vec![]), "no input data in the demo");
        store.save("a", Path::new("a.dem"), &MatchReport { hands: None, ..r })?;
        assert_eq!(store.hands(id)?, None, "couldn't be read");
        Ok(())
    }

    #[test]
    fn how_grenades_were_thrown_comes_back() -> Result<()> {
        use cs2_analysis::thrown::{Open, Throws};
        let mut store = Store::open_in_memory()?;
        let open = Open { death: 3, tick: 900, victim: 1, eye: [1.5; 3], killer_eye: [2.0; 3], been: vec![(700, [0.25; 3])], kept: true };
        let throws = Throws { thrown: Vec::new(), open: vec![open] };
        let r = MatchReport { throws: Some(throws.clone()), ..report(1, vec![player(1, "p", 0)]) };
        let Saved::Inserted(id) = store.save("a", Path::new("a.dem"), &r)? else { panic!("expected an insert") };
        assert_eq!(store.throws(id)?, Some(throws));
        store.save("a", Path::new("a.dem"), &MatchReport { throws: None, ..r })?;
        assert_eq!(store.throws(id)?, None);
        Ok(())
    }

    #[test]
    fn recoil_adds_up_over_matches() -> Result<()> {
        use cs2_analysis::guns::{Trace, TracePoint};
        let mut store = Store::open_in_memory()?;
        let ak = |pitch: f32| Trace { weapon: "ak47".into(), bullets: vec![TracePoint { n: 1, pitch, yaw: 0.0 }] };
        store.save("a", Path::new("a.dem"), &MatchReport { recoil: vec![ak(-1.0)], ..report(1, vec![player(1, "p", 0)]) })?;
        store.save("b", Path::new("b.dem"), &MatchReport { recoil: vec![ak(-3.0)], ..report(2, vec![player(1, "p", 0)]) })?;
        let all = store.recoil()?;
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].mean(0, 2), Some((-2.0, 0.0)));
        Ok(())
    }

    #[test]
    fn premier_only_leaves_out_other_modes() -> Result<()> {
        let ranked = |steamid, kind| ranked(steamid, Rank { kind, before: 15_000, ..Default::default() });
        let mut store = Store::open_in_memory()?;
        // Player 5's rank couldn't be read; the match is still Premier.
        let premier = vec![ranked(1, Rank::PREMIER), ranked(2, Rank::PREMIER), player(5, "r", 0)];
        store.save("a", Path::new("a.dem"), &report(1, premier))?;
        store.save("b", Path::new("b.dem"), &report(2, vec![ranked(1, 7), ranked(3, 7)]))?;
        store.save("c", Path::new("c.dem"), &report(3, vec![player(1, "p", 0), player(4, "q", 0)]))?;
        assert_eq!(store.player_matches(1, None)?.len(), 3);
        assert_eq!(store.left_out(1)?, 0);

        let store = store.premier_only();
        assert_eq!(store.player_matches(1, None)?.len(), 1);
        assert_eq!(store.player_match_count(1)?, 1);
        assert_eq!(store.left_out(1)?, 2);
        assert_eq!(store.left_out(2)?, 0);
        let lobby = store.lobby_reports(1)?;
        assert_eq!((lobby.matches, lobby.reports.len()), (1, 2));
        assert_eq!(store.find_player("q")?, None);
        Ok(())
    }

    #[test]
    fn matches_analyzed_without_a_mesh_are_outdated_once_there_is_one() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let mut seen = player(1, "p", 0);
        seen.metrics.engagements.sightings = 40;
        store.save("a", Path::new("a.dem"), &report(1, vec![seen, player(2, "q", 0)]))?;
        store.save("b", Path::new("b.dem"), &report(2, vec![player(1, "p", 0), player(2, "q", 0)]))?;
        assert_eq!(store.outdate_without_sight("de_nuke")?, 0, "another map");
        assert!(store.outdated()?.is_empty());
        assert_eq!(store.outdate_without_sight("de_mirage")?, 1);
        assert_eq!(store.outdated()?, ["b.dem"]);
        Ok(())
    }

    #[test]
    fn marks_ratings_of_earlier_seasons() -> Result<()> {
        let ranked = |steamid, before, wins| ranked(steamid, Rank { kind: Rank::PREMIER, before, wins, ..Default::default() });
        let mut store = Store::open_in_memory()?;
        store.save("a", Path::new("a.dem"), &report(1, vec![ranked(1, 15_000, 92), ranked(2, 14_000, 50)]))?;
        store.save("b", Path::new("b.dem"), &report(2, vec![ranked(1, 15_300, 93), ranked(3, 16_000, 60)]))?;
        let earlier = |reports: Vec<PlayerReport>| -> Vec<bool> {
            reports.iter().map(|r| r.rank.is_some_and(|rank| rank.earlier_season)).collect()
        };
        let mine = |store: &Store, limit| -> Result<Vec<bool>> {
            Ok(earlier(store.player_matches(1, limit)?.into_iter().map(|m| m.report).collect()))
        };
        assert_eq!(mine(&store, None)?, [false, false], "one season");

        store.save("c", Path::new("c.dem"), &report(3, vec![ranked(1, 0, 0), ranked(4, 0, 2)]))?;
        store.save("d", Path::new("d.dem"), &report(4, vec![ranked(1, 0, 1), ranked(5, 12_000, 11)]))?;
        assert_eq!(mine(&store, None)?, [false, false, true, true]);
        assert_eq!(mine(&store, Some(3))?, [false, false, true], "also when not all are read");
        let mut lobby = store.lobby_reports(1)?.reports;
        lobby.sort_by_key(|r| r.steamid);
        assert_eq!(earlier(lobby), [true, true, false, false]);
        Ok(())
    }

    #[test]
    fn premier_only_keeps_a_match_whose_ranks_could_not_be_read() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        // No ranks in the demo: an unranked mode.
        store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 0)]))?;
        // The ranks couldn't be read: it may well be a Premier match.
        let unread = MatchReport { ranks_read: false, ..report(2, vec![player(1, "p", 0), player(2, "q", 0)]) };
        let Saved::Inserted(unknown) = store.save("b", Path::new("b.dem"), &unread)? else {
            panic!("expected an insert")
        };
        assert!(!other_mode(&unread));
        assert!(other_mode(&report(1, vec![player(1, "p", 0)])));
        let store = store.premier_only();
        let shown: Vec<i64> = store.player_matches(1, None)?.iter().map(|m| m.match_id).collect();
        assert_eq!(shown, [unknown]);
        assert_eq!(store.left_out(1)?, 1);
        assert_eq!(store.find_player("q")?, Some((2, "q".into())));
        Ok(())
    }

    #[test]
    fn the_rank_kind_migration_tells_unranked_from_unknown() -> Result<()> {
        // A database as it was before matches had a rank type.
        let conn = Connection::open_in_memory()?;
        let before = MIGRATIONS.iter().position(|sql| sql.contains("ADD COLUMN rank_kind")).expect("the migration");
        for sql in &MIGRATIONS[..before] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", before as i64)?;
        // Premier, Competitive, an unranked mode, and one from before ranks were read.
        conn.execute_batch(
            r#"INSERT INTO matches (id, demo_hash, demo_path, map, rounds, tickrate, duration_s, played_at,
                   analyzed_at, analysis_version)
               VALUES (1, 'a', 'a.dem', 'de_mirage', 20, 64, 1800, 1, 1, 9),
                      (2, 'b', 'b.dem', 'de_mirage', 20, 64, 1800, 2, 2, 9),
                      (3, 'c', 'c.dem', 'de_mirage', 20, 64, 1800, 3, 3, 9),
                      (4, 'd', 'd.dem', 'de_mirage', 20, 64, 1800, 4, 4, 4);
               INSERT INTO player_matches (match_id, steamid, name, result, rounds_won, rounds_lost, kills,
                   deaths, assists, adr, kast, report)
               VALUES (1, 7, 'me', 'win', 13, 7, 9, 9, 9, 80, 70, '{"rank":{"kind":11,"before":15000}}'),
                      (1, 8, 'bot', 'win', 13, 7, 9, 9, 9, 80, 70, '{}'),
                      (2, 7, 'me', 'win', 13, 7, 9, 9, 9, 80, 70, '{"rank":{"kind":12,"before":9}}'),
                      (3, 7, 'me', 'win', 13, 7, 9, 9, 9, 80, 70, '{}'),
                      (4, 7, 'me', 'win', 13, 7, 9, 9, 9, 80, 70, '{}');"#,
        )?;
        let store = Store::init(conn)?;
        let mut stmt = store.conn.prepare("SELECT rank_kind FROM matches ORDER BY id")?;
        let kinds: Vec<Option<i32>> = stmt.query_map([], |r| r.get(0))?.collect::<rusqlite::Result<_>>()?;
        assert_eq!(kinds, [Some(Rank::PREMIER), Some(12), Some(0), None]);
        drop(stmt);
        // The match of unknown mode stays in sight.
        let store = store.premier_only();
        assert_eq!(store.player_match_count(7)?, 2);
        assert_eq!(store.left_out(7)?, 2);
        Ok(())
    }

    #[test]
    fn premier_averages_leave_out_players_without_a_rating() -> Result<()> {
        let ranked = |steamid, before, kind| ranked(steamid, Rank { kind, before, ..Default::default() });
        let mut store = Store::open_in_memory()?;
        let players = vec![
            ranked(1, 15_000, Rank::PREMIER),
            ranked(2, 16_001, Rank::PREMIER),
            ranked(3, 0, Rank::PREMIER),
            player(4, "bot", 0),
        ];
        let Saved::Inserted(premier) = store.save("a", Path::new("a.dem"), &report(1, players))? else {
            panic!("expected an insert")
        };
        store.save("b", Path::new("b.dem"), &report(2, vec![ranked(1, 12, 6), ranked(2, 14, 6)]))?;
        store.save("c", Path::new("c.dem"), &report(3, vec![ranked(5, 20_000, Rank::PREMIER)]))?;
        assert_eq!(store.premier_averages(1)?, HashMap::from([(premier, 15_501)]));
        Ok(())
    }

    #[test]
    fn analyzing_again_stores_the_new_report_and_timeline() -> Result<()> {
        use cs2_analysis::timeline::Death;

        let mut store = Store::open_in_memory()?;
        let Saved::Inserted(id) =
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3), player(2, "q", 1)]))?
        else {
            panic!("expected an insert")
        };
        assert_eq!(store.timeline(id)?, Some(Timeline::default()));

        let mut again = report(1, vec![player(1, "p", 4), player(2, "q", 1)]);
        again.timeline.deaths.push(Death { round: 3, victim: 2, killer: Some(1), ..Default::default() });
        let Saved::Replaced(new_id) = store.save("a", Path::new("a.dem"), &again)? else {
            panic!("expected a replacement")
        };
        let stored = store.stored_match(new_id)?.expect("stored");
        let p = stored.players.iter().find(|p| p.steamid == 1).expect("player 1");
        assert_eq!(p.stats.kills, 4, "the new analysis");
        assert_eq!(store.timeline(new_id)?.expect("timeline").deaths[0].round, 3);
        assert_eq!(store.timeline(999)?, None);
        Ok(())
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
        assert_eq!(store.demo_paths()?, ["a.dem".to_string()].into());
        assert_eq!(store.player_matches(1, None)?[0].report.stats.kills, 4);
        assert_eq!(store.analysis_version("a")?, Some(cs2_analysis::ANALYSIS_VERSION));
        assert_eq!(store.analysis_version("missing")?, None);
        Ok(())
    }

    #[test]
    fn counts_matches_and_knows_valve_ids() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let me = 76561198000000001;
        store.save("f", Path::new("f.dem"), &report(1, vec![player(me, "me", 1), player(2, "a", 20)]))?;
        store.save("v", Path::new("v.dem"), &report(2, vec![player(2, "a", 9)]))?;
        assert_eq!(store.player_match_count(2)?, 2);
        assert_eq!(store.player_match_count(me)?, 1);
        assert_eq!(store.player_match_count(999)?, 0);
        assert!(store.valve_match_ids()?.contains(&3842710995680100754));
        Ok(())
    }

    #[test]
    fn reads_whole_matches_and_finds_players() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let Saved::Inserted(id) =
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "alice", 5), player(2, "bob", 9)]))?
        else {
            panic!("expected an insert")
        };
        store.save("b", Path::new("b.dem"), &report(2, vec![player(1, "alice2", 3)]))?;

        let m = store.stored_match(id)?.expect("stored");
        assert_eq!(m.players[0].name, "bob", "sorted by kills");
        assert_eq!(m.swing, Some(Vec::new()));
        assert!(store.stored_match(999)?.is_none());

        // The player went by another name before: both find the same account.
        assert_eq!(store.find_player("alice2")?.map(|p| p.0), Some(1));
        assert_eq!(store.find_player("alice")?, Some((1, "alice2".into())));

        // The swing events come back; a match saved before they were kept has none.
        let mut r = report(3, vec![player(1, "alice", 5)]);
        let plant = SwingEvent { player: 1, round: 2, kind: SwingKind::Plant, change: 0.1, ..Default::default() };
        r.swing = vec![plant];
        let Saved::Inserted(with_swing) = store.save("c", Path::new("c.dem"), &r)? else { panic!("expected an insert") };
        assert_eq!(store.stored_match(with_swing)?.expect("stored").swing, Some(vec![plant]));
        store.conn.execute("UPDATE matches SET swing = NULL WHERE id = ?1", [with_swing])?;
        assert_eq!(store.stored_match(with_swing)?.expect("stored").swing, None);
        store.conn.execute("UPDATE matches SET swing = '[{\"round\": \"one\"}]' WHERE id = ?1", [with_swing])?;
        assert_eq!(store.stored_match(with_swing)?.expect("stored").swing, None, "unreadable counts as missing");

        // Sync analyzes a match again only if its demo is there and was readable.
        assert!(!store.stored_match(with_swing)?.expect("stored").can_reanalyze, "no c.dem");
        let dir = std::env::temp_dir().join(format!("prem-track-btw-reanalyze-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let demo = dir.join("c.dem");
        std::fs::write(&demo, b"demo")?;
        store.conn.execute("UPDATE matches SET demo_path = ?1 WHERE id = ?2", params![demo.to_string_lossy(), with_swing])?;
        assert!(store.stored_match(with_swing)?.expect("stored").can_reanalyze);
        store.conn.execute("UPDATE matches SET analysis_version = 1 WHERE id = ?1", [with_swing])?;
        store.mark_unreadable(&demo.to_string_lossy())?;
        assert!(!store.stored_match(with_swing)?.expect("stored").can_reanalyze, "failed this version");
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn reviews_are_kept_per_model_and_version() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let Saved::Inserted(id) =
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3)]))?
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

        // Reading the demo again keeps it: the match is still the same match,
        // and a review takes long to write.
        store.save_review(key, "{}", "{}")?;
        let Saved::Replaced(same_id) =
            store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 4)]))?
        else {
            panic!("expected a replacement")
        };
        assert_eq!(same_id, id);
        assert!(store.review(key)?.is_some());
        Ok(())
    }

    #[test]
    fn texts_are_kept_per_subject_and_go_with_their_match() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let Saved::Inserted(id) = store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3)]))? else {
            panic!("expected an insert")
        };
        let round = TextKey { kind: "round", steamid: 1, subject: "1/3", model: "big.gguf", version: "1" };
        let map = TextKey { kind: "briefing", subject: "de_nuke", ..round };
        store.save_text(round, Some(id), None, "{\"v\":1}", "{}")?;
        store.save_text(round, Some(id), None, "{\"v\":2}", "{}")?;
        store.save_text(map, None, Some(500), "{}", "{}")?;
        assert_eq!(store.text(round)?.map(|t| t.saved.review).as_deref(), Some("{\"v\":2}"));
        assert_eq!(store.text(map)?.and_then(|t| t.known_until), Some(500));
        assert_eq!(store.match_ids(1)?, [id]);
        assert_eq!(store.text(TextKey { subject: "1/4", ..round })?, None);
        assert_eq!(store.text(TextKey { version: "2", ..round })?, None);
        store.conn.execute("DELETE FROM matches", [])?;
        assert_eq!(store.text(round)?, None);
        assert!(store.text(map)?.is_some(), "about no one match");
        Ok(())
    }

    #[test]
    fn goals_are_the_players_own_until_closed() -> Result<()> {
        let store = Store::open_in_memory()?;
        let id = store.add_goal(1, "lesson:no_trade", "Stay close", "Move up together", 500)?;
        store.add_goal(2, "metric:adr", "Theirs", "", 0)?;
        let mine = store.goals(1)?;
        assert_eq!(mine.iter().map(|g| (g.id, g.since, g.title.as_str())).collect::<Vec<_>>(), [(id, 500, "Stay close")]);
        assert!(!store.close_goal(2, id)?, "not theirs to close");
        assert!(store.close_goal(1, id)?);
        assert!(!store.close_goal(1, id)?, "already closed");
        assert!(store.goals(1)?.is_empty());
        let kept: i64 = store.conn.query_row("SELECT count(*) FROM goals WHERE closed_at IS NOT NULL", [], |r| r.get(0))?;
        assert_eq!(kept, 1, "closed, not deleted");
        Ok(())
    }

    /// Save a new match of `me` and another player. Gives its ID.
    fn save_at(store: &mut Store, at: i64, me: PlayerReport) -> Result<i64> {
        match store.save(&at.to_string(), Path::new("a.dem"), &report(at, vec![me, player(2, "b", 3)]))? {
            Saved::Inserted(id) => Ok(id),
            Saved::Replaced(_) => panic!("expected an insert"),
        }
    }

    /// The mice player 1's matches `ids` count for.
    fn mice(store: &Store, ids: &[i64]) -> Result<Vec<Option<i64>>> {
        let all = store.match_gear(1, GearKind::Mouse)?;
        Ok(ids.iter().map(|id| all[id].gear).collect())
    }

    #[test]
    fn matches_count_for_the_gear_in_use_unless_another_is_picked() -> Result<()> {
        let mouse = GearSettings::Mouse { dpi: 800 };
        let mut store = Store::open_in_memory()?;
        let mut ids = Vec::new();
        for at in [100, 200, 300] {
            ids.push(save_at(&mut store, at, player(1, "me", 3))?);
        }
        let old = store.add_gear(1, "Old", &mouse)?;
        assert_eq!(store.current_gear(1, GearKind::Mouse)?, None, "added, not in use yet");
        let new = store.add_gear(1, "New", &GearSettings::Mouse { dpi: 1600 })?;
        store.use_gear(1, old, 150)?;
        store.use_gear(1, new, 250)?;
        assert_eq!(store.current_gear(1, GearKind::Mouse)?, Some(new));
        assert_eq!(mice(&store, &ids)?, [None, Some(old), Some(new)]);
        assert!(store.match_gear(1, GearKind::Keyboard)?.values().all(|g| g.gear.is_none()), "a mouse is no keyboard");
        assert!(store.match_gear(2, GearKind::Mouse)?.values().all(|g| g.gear.is_none()), "someone else's");

        store.pick_match_gear(1, ids[0], GearKind::Mouse, Some(new))?;
        store.pick_match_gear(1, ids[2], GearKind::Mouse, None)?;
        assert_eq!(mice(&store, &ids)?, [Some(new), Some(old), None]);
        // Analyzing the match again keeps the pick.
        store.save("100", Path::new("a.dem"), &report(100, vec![player(1, "me", 4)]))?;
        assert_eq!(mice(&store, &ids)?, [Some(new), Some(old), None]);
        store.pick_match_gear(1, ids[2], GearKind::Mouse, Some(new))?;
        assert_eq!(mice(&store, &ids)?, [Some(new), Some(old), Some(new)]);
        let picks: i64 = store.conn.query_row("SELECT count(*) FROM match_gear", [], |r| r.get(0))?;
        assert_eq!(picks, 1, "the one in use then needs no pick");

        // Its matches don't fall to the mouse used before it.
        store.delete_gear(2, new)?;
        assert_eq!(store.gear(1, GearKind::Mouse)?.len(), 2, "not theirs to delete");
        store.delete_gear(1, new)?;
        assert_eq!(mice(&store, &ids)?, [None, Some(old), None]);
        assert_eq!(store.current_gear(1, GearKind::Mouse)?, None);
        Ok(())
    }

    #[test]
    fn a_match_without_match_info_counts_for_no_gear_in_use() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let mouse = store.add_gear(1, "Mouse", &GearSettings::Mouse { dpi: 800 })?;
        store.use_gear(1, mouse, 100)?;
        let synced = save_at(&mut store, 200, player(1, "me", 3))?;
        // Imported by hand: 300 is the time of its demo file.
        let imported = MatchReport { valve_match_id: None, ..report(300, vec![player(1, "me", 3)]) };
        let Saved::Inserted(imported) = store.save("imported", Path::new("b.dem"), &imported)? else {
            panic!("expected an insert")
        };
        let ids = [synced, imported];
        assert_eq!(mice(&store, &ids)?, [Some(mouse), None]);
        assert_eq!(store.match_gear(1, GearKind::Mouse)?[&imported], MatchGear::default());

        // It can still be picked for the match, or given to it with the others.
        store.pick_match_gear(1, imported, GearKind::Mouse, Some(mouse))?;
        assert_eq!(mice(&store, &ids)?, [Some(mouse), Some(mouse)]);
        store.pick_match_gear(1, imported, GearKind::Mouse, None)?;
        assert_eq!(store.fill_match_gear(1, GearKind::Mouse, mouse)?, 1);
        assert_eq!(mice(&store, &ids)?, [Some(mouse), Some(mouse)]);
        Ok(())
    }

    #[test]
    fn gear_fills_only_the_matches_without_any() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let mut ids = Vec::new();
        for (at, kind) in [(100, 11), (200, 11), (300, 11), (400, 11), (500, 12)] {
            ids.push(save_at(&mut store, at, ranked(1, Rank { kind, ..Default::default() }))?);
        }
        let mouse = GearSettings::Mouse { dpi: 800 };
        let (a, b) = (store.add_gear(1, "A", &mouse)?, store.add_gear(1, "B", &mouse)?);
        store.use_gear(1, a, 300)?;
        store.pick_match_gear(1, ids[1], GearKind::Mouse, Some(a))?;
        store.pick_match_gear(1, ids[3], GearKind::Mouse, None)?;
        store.pick_match_gear(1, ids[4], GearKind::Mouse, None)?;
        let store = store.premier_only();
        assert!(store.fill_match_gear(2, GearKind::Mouse, b).is_err(), "not theirs");
        assert_eq!(store.fill_match_gear(1, GearKind::Mouse, b)?, 2);
        assert_eq!(mice(&store, &ids)?, [Some(b), Some(a), Some(a), Some(b), None], "not the match of another mode");
        assert!(store.match_gear(1, GearKind::Keyboard)?.values().all(|g| g.gear.is_none()));
        assert_eq!(store.fill_match_gear(1, GearKind::Mouse, a)?, 0, "all have one now");
        // Once deleted, its matches can be given to another.
        store.delete_gear(1, b)?;
        assert_eq!(store.fill_match_gear(1, GearKind::Mouse, a)?, 2);
        Ok(())
    }

    #[test]
    fn gear_keeps_its_settings_and_belongs_to_its_player() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let Saved::Inserted(played) = store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "me", 3)]))? else {
            panic!("expected an insert")
        };
        let settings = GearSettings::Keyboard { actuation: 1.2, rapid_trigger: 0.0 };
        let id = store.add_gear(1, "Board", &settings)?;
        assert_eq!(store.gear(1, GearKind::Keyboard)?, [Gear { id, name: "Board".into(), settings }]);
        assert!(store.gear(1, GearKind::Mouse)?.is_empty() && store.gear(2, GearKind::Keyboard)?.is_empty());
        let settings = GearSettings::Keyboard { actuation: 0.4, rapid_trigger: 0.15 };
        store.update_gear(1, id, "Board 2", &settings)?;
        assert_eq!(store.gear(1, GearKind::Keyboard)?, [Gear { id, name: "Board 2".into(), settings }]);

        assert!(store.update_gear(2, id, "Mine", &settings).is_err());
        assert!(store.update_gear(1, id, "Mouse", &GearSettings::Mouse { dpi: 800 }).is_err());
        assert!(store.use_gear(2, id, 0).is_err());
        assert!(store.pick_match_gear(1, played, GearKind::Mouse, Some(id)).is_err());
        Ok(())
    }

    #[test]
    fn older_analyses_are_outdated_until_saved_again() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        let Saved::Inserted(id) = store.save("a", Path::new("a.dem"), &report(500, vec![player(1, "p", 3)]))? else {
            panic!("expected an insert")
        };
        store.conn.execute("UPDATE matches SET analysis_version = 1", [])?;
        assert_eq!(store.outdated()?, ["a.dem".to_string()]);
        store.save("a", Path::new("a.dem"), &report(900, vec![player(1, "p", 5)]))?;
        assert!(store.outdated()?.is_empty());
        let stored = store.stored_match(id)?.expect("stored");
        assert_eq!((stored.played_at, stored.players[0].stats.kills), (900, 5));
        Ok(())
    }

    #[test]
    fn a_demo_that_cannot_be_read_again_is_not_outdated_until_the_analysis_changes() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 3)]))?;
        store.save("b", Path::new("b.dem"), &report(2, vec![player(1, "p", 3)]))?;
        store.conn.execute("UPDATE matches SET analysis_version = 1", [])?;
        store.mark_unreadable("a.dem")?;
        assert_eq!(store.outdated()?, ["b.dem".to_string()]);
        // As if an older version had failed: this one tries again.
        store.conn.execute("UPDATE matches SET failed_version = ?1", [cs2_analysis::ANALYSIS_VERSION - 1])?;
        assert_eq!(store.outdated()?, ["b.dem".to_string(), "a.dem".to_string()]);
        // Saved after all: nothing is left of the failure.
        store.mark_unreadable("a.dem")?;
        store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "p", 4)]))?;
        let failed: Option<i32> =
            store.conn.query_row("SELECT failed_version FROM matches WHERE demo_hash = 'a'", [], |r| r.get(0))?;
        assert_eq!(failed, None);
        Ok(())
    }

    /// Where the migration that removes FACEIT is in [`MIGRATIONS`].
    fn faceit_migration() -> usize {
        MIGRATIONS.iter().position(|sql| sql.contains("DROP COLUMN faceit_level")).expect("the FACEIT migration")
    }

    #[test]
    fn the_data_version_moves_on_only_for_other_connections_commits() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-store-version-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("v.db");
        let watcher = Store::open(&path)?;
        let before = watcher.data_version()?;
        // Reading, from any connection, changes nothing.
        Store::open(&path)?.premier_only().player_matches(1, None)?;
        watcher.match_count()?;
        assert_eq!(watcher.data_version()?, before);
        // Its own write doesn't count; another connection's does.
        watcher.conn.execute_batch("CREATE TABLE scratch (x); INSERT INTO scratch VALUES (1)")?;
        assert_eq!(watcher.data_version()?, before);
        Store::open(&path)?.conn.execute("INSERT INTO scratch VALUES (2)", [])?;
        assert_ne!(watcher.data_version()?, before);
        drop(watcher);
        std::fs::remove_dir_all(&dir)?;
        Ok(())
    }

    #[test]
    fn connections_opened_at_once_migrate_only_once() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-store-migrate-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let path = dir.join("m.db");
        {
            // A database from before the migrations that can't run twice.
            let conn = Connection::open(&path)?;
            conn.pragma_update(None, "journal_mode", "WAL")?;
            let before = faceit_migration();
            for sql in &MIGRATIONS[..before] {
                conn.execute_batch(sql)?;
            }
            conn.pragma_update(None, "user_version", before as i64)?;
        }
        let opened: Vec<Result<i64>> = std::thread::scope(|scope| {
            let threads: Vec<_> =
                (0..8).map(|_| scope.spawn(|| Store::open(&path).and_then(|store| store.match_count()))).collect();
            threads.into_iter().map(|t| t.join().expect("no panic")).collect()
        });
        for result in opened {
            assert_eq!(result?, 0);
        }
        let store = Store::open(&path)?;
        let version: i64 = store.conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
        assert_eq!(version as usize, MIGRATIONS.len());
        drop(store);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn the_faceit_migration_removes_only_faceit_matches() -> Result<()> {
        // A database as it was before FACEIT was removed.
        let conn = Connection::open_in_memory()?;
        let before = faceit_migration();
        for sql in &MIGRATIONS[..before] {
            conn.execute_batch(sql)?;
        }
        conn.pragma_update(None, "user_version", before as i64)?;
        conn.execute_batch(
            "INSERT INTO matches (id, demo_hash, demo_path, source, faceit_match_id, map, rounds, tickrate,
                 duration_s, played_at, analyzed_at, analysis_version)
             VALUES (1, 'a', 'a.dem', 'local', NULL, 'de_mirage', 20, 64, 1800, 1, 1, 1),
                    (2, 'f', 'f.dem', 'faceit', '1-abc', 'de_nuke', 20, 64, 1800, 2, 2, 1);
             INSERT INTO player_matches (match_id, steamid, name, result, rounds_won, rounds_lost, kills,
                 deaths, assists, adr, kast, report, faceit_level, faceit_elo)
             VALUES (1, 7, 'me', 'win', 13, 7, 9, 9, 9, 80, 70, '{}', NULL, NULL),
                    (2, 8, 'pro', 'win', 13, 7, 9, 9, 9, 80, 70, '{}', 10, 3000);
             INSERT INTO reviews VALUES (1, 7, 'm', 'c', 'v', '{}', '{}', 1), (2, 8, 'm', 'c', 'v', '{}', '{}', 1);",
        )?;
        let store = Store::init(conn)?;
        let count = |table: &str| store.conn.query_row(&format!("SELECT count(*) FROM {table}"), [], |r| r.get::<_, i64>(0));
        assert_eq!((count("matches")?, count("player_matches")?, count("reviews")?), (1, 1, 1));
        assert_eq!(store.match_count()?, 1);
        assert_eq!(store.demo_path(1)?.as_deref(), Some("a.dem"));
        Ok(())
    }

    #[test]
    fn lobbies_leave_the_player_out() -> Result<()> {
        let mut store = Store::open_in_memory()?;
        store.save("a", Path::new("a.dem"), &report(1, vec![player(1, "a", 9), player(2, "b", 3), player(3, "c", 1)]))?;
        let lobby = store.lobby_reports(1)?;
        assert_eq!((lobby.reports.len(), lobby.matches), (2, 1));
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
