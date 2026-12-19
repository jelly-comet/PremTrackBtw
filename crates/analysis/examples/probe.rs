//! Prints a few raw rows from a demo, to inspect awpy's data shapes.
use std::collections::HashSet;
use std::path::PathBuf;

fn main() -> anyhow::Result<()> {
    let path = PathBuf::from(std::env::args().nth(1).expect("usage: probe <demo.dem>"));
    let p = awpy::Parser::from_file(&path)?;
    println!("map={:?} tickrate={}", p.file_header()?.map_name, p.tickrate());
    let ev = p.event_datasets()?;
    println!("kills={} damages={} blinds={} shots={}", ev.kills.len(), ev.damages.len(), ev.blinds.len(), ev.shots.len());
    for s in ev.shots.iter().skip(500).take(5) { println!("{s:?}"); }
    for d in ev.damages.iter().skip(100).take(3) { println!("{d:?}"); }
    for k in ev.kills.iter().skip(20).take(2) { println!("{k:?}"); }
    let weapons: HashSet<_> = ev.shots.iter().map(|s| s.weapon.as_str()).collect();
    println!("shot weapons: {weapons:?}");
    let ticks: HashSet<i32> = ev.shots.iter().skip(500).take(3).map(|s| s.tick).collect();
    for st in p.snapshots_query(None, &ticks, 0, i32::MAX)?.iter().take(3) { println!("{st:?}"); }
    for r in p.rounds()?.iter().take(2) { println!("{r:?}"); }
    Ok(())
}
