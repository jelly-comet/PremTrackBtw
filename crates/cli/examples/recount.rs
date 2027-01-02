//! Explains every round of saved matches for every player, without a model:
//! for reading how it sounds, and for counting what it says.
//!
//!     cargo run --example recount -- <db> <maps folder> [match] [round]

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use cs2_analysis::replay::Demo;
use cs2_cli::{explain, recount};
use cs2_moments::{take::Take, world::World};
use cs2_store::Store;

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let (db, maps) = (args.next().context("no database")?, PathBuf::from(args.next().context("no maps folder")?));
    let (only, round): (Option<i64>, Option<i32>) = (args.next().map(|a| a.parse()).transpose()?, args.next().map(|a| a.parse()).transpose()?);
    let store = Store::open(Path::new(&db))?;
    for id in (1..=store.match_count()?).filter(|id| only.is_none_or(|o| o == *id)) {
        let path = store.demo_path(id)?.context("no demo")?;
        let demo = Demo::open(Path::new(&path))?;
        let timeline = store.timeline(id)?.context("no timeline")?;
        let world = World::read(&maps.join(format!("{}.mesh", demo.map()))).ok();
        for r in timeline.rounds.iter().filter(|r| round.is_none_or(|o| o == r.number)) {
            let take = Take::read(&demo, r.number)?;
            for (i, player) in r.players.iter().enumerate() {
                let end = timeline.deaths.iter().filter(|d| d.round == r.number && d.victim == player.steamid && !d.after_round_end).count();
                println!("═══ match {id} round {} player {i} kills {} died {} in-round {end} won {} {}", r.number, player.kills, player.died, r.winner == player.side, r.reason);
                match recount::tell(&take, world.as_ref(), &timeline, player.steamid, id) {
                    Ok(e) => explain::print(&e),
                    Err(e) => println!("ERROR {e:#}"),
                }
            }
        }
    }
    Ok(())
}
