//! Reviews saved matches for every player in them, without a model: for
//! reading how it sounds, and for counting what it says.
//!
//!     cargo run --example debrief -- <db> [match] [player's index]
//!
//! With `RANKED=1` against everyone in the database instead of the players in
//! their own matches: a database of a few matches has too few of those.

use std::path::Path;

use anyhow::{Context, Result};
use cs2_cli::debrief::{self, Match};
use cs2_cli::review::Which;
use cs2_store::Store;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let store = Store::open(Path::new(&args.next().context("no database")?))?;
    let (only, index): (Option<i64>, Option<usize>) = (args.next().map(|a| a.parse()).transpose()?, args.next().map(|a| a.parse()).transpose()?);
    let mut everyone = Vec::new();
    if std::env::var_os("RANKED").is_some() {
        for id in 1..=store.match_count()? {
            everyone.extend(store.stored_match(id)?.context("no match")?.players);
        }
    }
    for id in (1..=store.match_count()?).filter(|id| only.is_none_or(|o| o == *id)) {
        let timeline = store.timeline(id)?.context("no timeline")?;
        let players = timeline.rounds.first().map(|r| r.players.iter().map(|p| p.steamid).collect::<Vec<_>>()).unwrap_or_default();
        for (i, steamid) in players.into_iter().enumerate().filter(|(i, _)| index.is_none_or(|o| o == *i)) {
            // Names are nobody's business here.
            println!("═══ match {id} player {i}");
            let (played, mut r) = debrief::review(&store, steamid, Which::Id(id), 10)?;
            if !everyone.is_empty() {
                let swing = store.swing(id)?.unwrap_or_default();
                let report = &played.report;
                r = debrief::tell(&Match { report, map: &played.map, earlier: &[], group: &everyone, timeline: Some(&timeline), swing: &swing, goals: vec![] });
            }
            println!("{}", r.summary);
            for f in &r.focus {
                println!("* {} [{}] {:?}\n    {}\n    → {}", f.title, f.area, f.rounds, f.evidence, f.advice);
            }
            r.strengths.iter().for_each(|s| println!("+ {s}"));
            r.rewatch.iter().for_each(|w| println!("> round {} at {}: {}", w.round, w.time, w.why));
            r.plan.iter().for_each(|p| println!("- {p}"));
        }
    }
    Ok(())
}
