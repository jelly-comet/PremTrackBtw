//! The runs of the trainer's drills.

use anyhow::Result;
use cs2_drills::Outcome;
use rusqlite::params;

use crate::Store;

/// A finished run of a drill.
#[derive(Debug, Clone, PartialEq)]
pub struct Training {
    /// When it ended, in unix seconds.
    pub at: i64,
    pub outcome: Outcome,
}

impl Store {
    pub fn save_training(&self, steamid: u64, training: &Training) -> Result<()> {
        self.conn.execute(
            "INSERT INTO trainings (steamid, at, outcome) VALUES (?1, ?2, ?3)",
            params![steamid as i64, training.at, serde_json::to_string(&training.outcome)?],
        )?;
        Ok(())
    }

    /// A player's runs, newest first. One this version can't read, of a drill
    /// a later one added say, is left out.
    pub fn trainings(&self, steamid: u64) -> Result<Vec<Training>> {
        let mut stmt = self.conn.prepare("SELECT at, outcome FROM trainings WHERE steamid = ?1 ORDER BY at DESC, id DESC")?;
        let rows = stmt.query_map([steamid as i64], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))?;
        let rows = rows.collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(rows.into_iter().filter_map(|(at, json)| Some(Training { at, outcome: serde_json::from_str(&json).ok()? })).collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_drills::Drill;

    #[test]
    fn runs_come_back_newest_first_and_only_the_player_s() -> Result<()> {
        let store = Store::open_in_memory()?;
        let run = |at, drill| Training { at, outcome: Outcome { shots: 12, ..Outcome::new(drill, None, 1.25) } };
        for (steamid, training) in [(1, run(100, Drill::Fixes)), (2, run(150, Drill::Flicks)), (1, run(200, Drill::Flicks))] {
            store.save_training(steamid, &training)?;
        }
        store.conn.execute("INSERT INTO trainings (steamid, at, outcome) VALUES (1, 300, '{\"drill\":\"peeks\",\"sensitivity\":1.0}')", [])?;
        assert_eq!(store.trainings(1)?, [run(200, Drill::Flicks), run(100, Drill::Fixes)]);
        assert!(store.trainings(3)?.is_empty());
        Ok(())
    }
}
