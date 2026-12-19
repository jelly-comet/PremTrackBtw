//! Load one round as a 2D replay and print what is in it.
//!
//!     cargo run --release -p cs2-analysis --example replay -- match.dem 11

use std::path::Path;
use std::time::Instant;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let demo = args.next().expect("usage: replay <demo> <round>");
    let round: i32 = args.next().expect("usage: replay <demo> <round>").parse()?;
    let started = Instant::now();
    let r = cs2_analysis::replay::load(Path::new(&demo), round)?;
    println!("{} round {} (live at tick {}) loaded in {:.1?}", r.map, r.round, r.live_tick, started.elapsed());
    println!(
        "{:.1} s, {} frames, {} players, {} shots, {} kills, {} grenades, {} smokes, {} fires, {} bomb events",
        r.seconds_at(f64::from(r.last_tick)),
        r.frames.len(),
        r.players.len(),
        r.shots.len(),
        r.kills.len(),
        r.grenades.len(),
        r.smokes.len(),
        r.fires.len(),
        r.bomb.len()
    );
    for k in &r.kills {
        let name = |i: Option<u8>| i.map_or("-", |i| r.players[usize::from(i)].name.as_str());
        println!("  {:5.1} s  {} killed {} ({})", r.seconds_at(f64::from(k.tick)), name(k.killer), name(Some(k.victim)), k.weapon);
    }
    for g in &r.grenades {
        let (a, b) = (g.path.first().unwrap(), g.path.last().unwrap());
        println!("  {:?} {:.1}–{:.1} s, {} points", g.kind, r.seconds_at(f64::from(a.0)), r.seconds_at(f64::from(b.0)), g.path.len());
    }
    Ok(())
}
