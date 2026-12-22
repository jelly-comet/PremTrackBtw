//! The mice and keyboards a player plays with, as they configured them, and
//! which one each match was played with: the one in use when it was played,
//! unless another was picked for it. When a match was played is only known
//! from Valve's match info: without it, the match has the time of its demo
//! file, and none is in use for it.

use std::collections::HashMap;

use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, Row, params};

use crate::Store;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GearKind {
    Mouse,
    Keyboard,
}

impl GearKind {
    pub const ALL: [GearKind; 2] = [GearKind::Mouse, GearKind::Keyboard];

    /// As the database names it.
    fn key(self) -> &'static str {
        match self {
            GearKind::Mouse => "mouse",
            GearKind::Keyboard => "keyboard",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum GearSettings {
    Mouse { dpi: i32, sensitivity: f64 },
    /// In millimetres of key travel; a rapid trigger of 0 is off.
    Keyboard { actuation: f64, rapid_trigger: f64 },
}

impl GearSettings {
    pub fn kind(&self) -> GearKind {
        match self {
            GearSettings::Mouse { .. } => GearKind::Mouse,
            GearSettings::Keyboard { .. } => GearKind::Keyboard,
        }
    }

    /// The columns `dpi`, `sensitivity`, `actuation` and `rapid_trigger`.
    fn columns(&self) -> (Option<i32>, Option<f64>, Option<f64>, Option<f64>) {
        match *self {
            GearSettings::Mouse { dpi, sensitivity } => (Some(dpi), Some(sensitivity), None, None),
            GearSettings::Keyboard { actuation, rapid_trigger } => (None, None, Some(actuation), Some(rapid_trigger)),
        }
    }
}

/// One configuration of a mouse or keyboard.
#[derive(Debug, Clone, PartialEq)]
pub struct Gear {
    pub id: i64,
    pub name: String,
    pub settings: GearSettings,
}

/// The gear of one kind a match was played with.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct MatchGear {
    /// The gear in use when the match was played. None for a match without
    /// Valve's match info, which doesn't say when that was.
    pub in_use: Option<i64>,
    /// The gear the match counts for: the one in use then, unless another or
    /// none was picked. Also none once that gear is deleted.
    pub gear: Option<i64>,
}

/// The `in_use` and `gear` (see [`MatchGear`]) of every match of player ?1,
/// for the kind ?2. A match has Valve's match info when it has its match ID:
/// without it, `played_at` is the time of the demo file.
const MATCH_GEAR: &str = "
    SELECT match_id, in_use, CASE WHEN picked THEN gear_id ELSE in_use END AS gear
    FROM (SELECT p.match_id, g.match_id IS NOT NULL AS picked, g.gear_id,
                 CASE WHEN m.valve_match_id IS NOT NULL THEN
                     (SELECT gear_id FROM gear_in_use
                      WHERE steamid = ?1 AND kind = ?2 AND since <= m.played_at ORDER BY since DESC LIMIT 1)
                 END AS in_use
          FROM player_matches p JOIN matches m ON m.id = p.match_id
          LEFT JOIN match_gear g ON g.match_id = p.match_id AND g.steamid = ?1 AND g.kind = ?2
          WHERE p.steamid = ?1)";

fn read_gear(kind: GearKind, r: &Row) -> rusqlite::Result<Gear> {
    let settings = match kind {
        GearKind::Mouse => GearSettings::Mouse { dpi: r.get(2)?, sensitivity: r.get(3)? },
        GearKind::Keyboard => GearSettings::Keyboard { actuation: r.get(4)?, rapid_trigger: r.get(5)? },
    };
    Ok(Gear { id: r.get(0)?, name: r.get(1)?, settings })
}

impl Store {
    /// A player's configurations of one kind, the newest first.
    pub fn gear(&self, steamid: u64, kind: GearKind) -> Result<Vec<Gear>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, name, dpi, sensitivity, actuation, rapid_trigger FROM gear
             WHERE steamid = ?1 AND kind = ?2 ORDER BY id DESC",
        )?;
        let rows = stmt.query_map(params![steamid as i64, kind.key()], |r| read_gear(kind, r))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Save a new configuration. Gives its ID.
    pub fn add_gear(&self, steamid: u64, name: &str, settings: &GearSettings) -> Result<i64> {
        let (dpi, sensitivity, actuation, rapid_trigger) = settings.columns();
        self.conn.execute(
            "INSERT INTO gear (steamid, kind, name, dpi, sensitivity, actuation, rapid_trigger)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![steamid as i64, settings.kind().key(), name, dpi, sensitivity, actuation, rapid_trigger],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    /// Change a configuration, for every match played with it.
    pub fn update_gear(&self, steamid: u64, id: i64, name: &str, settings: &GearSettings) -> Result<()> {
        let (dpi, sensitivity, actuation, rapid_trigger) = settings.columns();
        let changed = self.conn.execute(
            "UPDATE gear SET name = ?4, dpi = ?5, sensitivity = ?6, actuation = ?7, rapid_trigger = ?8
             WHERE id = ?1 AND steamid = ?2 AND kind = ?3",
            params![id, steamid as i64, settings.kind().key(), name, dpi, sensitivity, actuation, rapid_trigger],
        )?;
        if changed == 0 {
            bail!("this configuration no longer exists");
        }
        Ok(())
    }

    /// Delete a configuration. The matches played with it then count for
    /// none, not for the one in use before it.
    pub fn delete_gear(&self, steamid: u64, id: i64) -> Result<()> {
        self.conn.execute("DELETE FROM gear WHERE id = ?1 AND steamid = ?2", params![id, steamid as i64])?;
        Ok(())
    }

    /// Have the matches played from `since` on count for this configuration.
    pub fn use_gear(&self, steamid: u64, id: i64, since: i64) -> Result<()> {
        let used = self.conn.execute(
            "INSERT OR REPLACE INTO gear_in_use (steamid, kind, since, gear_id)
             SELECT steamid, kind, ?3, id FROM gear WHERE id = ?1 AND steamid = ?2",
            params![id, steamid as i64, since],
        )?;
        if used == 0 {
            bail!("this configuration no longer exists");
        }
        Ok(())
    }

    /// The configuration in use now: the next match counts for it.
    pub fn current_gear(&self, steamid: u64, kind: GearKind) -> Result<Option<i64>> {
        let current: Option<Option<i64>> = self
            .conn
            .query_row(
                "SELECT gear_id FROM gear_in_use WHERE steamid = ?1 AND kind = ?2 ORDER BY since DESC LIMIT 1",
                params![steamid as i64, kind.key()],
                |r| r.get(0),
            )
            .optional()?;
        Ok(current.flatten())
    }

    /// Have one of the player's matches count for this gear, or for none,
    /// whatever was in use when it was played.
    pub fn pick_match_gear(&self, steamid: u64, match_id: i64, kind: GearKind, gear: Option<i64>) -> Result<()> {
        if let Some(id) = gear {
            self.check_gear(steamid, kind, id)?;
        }
        let in_use = self.match_gear(steamid, kind)?.get(&match_id).and_then(|m| m.in_use);
        if gear == in_use {
            // What it counts for by itself.
            self.conn.execute(
                "DELETE FROM match_gear WHERE match_id = ?1 AND steamid = ?2 AND kind = ?3",
                params![match_id, steamid as i64, kind.key()],
            )?;
        } else {
            self.conn.execute(
                "INSERT OR REPLACE INTO match_gear (match_id, steamid, kind, gear_id) VALUES (?1, ?2, ?3, ?4)",
                params![match_id, steamid as i64, kind.key(), gear],
            )?;
        }
        Ok(())
    }

    /// Have every match this store reads that counts for no gear of this
    /// kind count for this one, also those where none was picked. Gives how many.
    pub fn fill_match_gear(&self, steamid: u64, kind: GearKind, id: i64) -> Result<usize> {
        self.check_gear(steamid, kind, id)?;
        Ok(self.conn.execute(
            &format!(
                "INSERT OR REPLACE INTO match_gear (match_id, steamid, kind, gear_id)
                 SELECT match_id, ?1, ?2, ?3 FROM ({MATCH_GEAR}) WHERE gear IS NULL AND {}",
                self.only("match_id"),
            ),
            params![steamid as i64, kind.key(), id],
        )?)
    }

    fn check_gear(&self, steamid: u64, kind: GearKind, id: i64) -> Result<()> {
        if !self.gear(steamid, kind)?.iter().any(|g| g.id == id) {
            bail!("this configuration no longer exists");
        }
        Ok(())
    }

    /// The gear of one kind each of a player's matches was played with, by match ID.
    pub fn match_gear(&self, steamid: u64, kind: GearKind) -> Result<HashMap<i64, MatchGear>> {
        let mut stmt = self.conn.prepare(MATCH_GEAR)?;
        let rows = stmt.query_map(params![steamid as i64, kind.key()], |r| {
            Ok((r.get(0)?, MatchGear { in_use: r.get(1)?, gear: r.get(2)? }))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
