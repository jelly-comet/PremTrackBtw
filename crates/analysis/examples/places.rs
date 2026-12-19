//! Where each of a map's place names is: the average position of players
//! standing in it, and how often each side is there. Helps when writing the
//! map knowledge files, which are keyed by these names.
//!
//!     cargo run --release -p cs2-analysis --example places -- [--map de_mirage] a.dem b.dem ...

use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Default)]
struct Place {
    samples: u64,
    x: f64,
    y: f64,
    z: f64,
    t: u64,
}

fn main() -> anyhow::Result<()> {
    let mut args: Vec<String> = std::env::args().skip(1).collect();
    let only = args.iter().position(|a| a == "--map").map(|i| {
        args.remove(i);
        args.remove(i)
    });
    let mut maps: BTreeMap<String, BTreeMap<String, Place>> = BTreeMap::new();
    for demo in args.iter().map(PathBuf::from) {
        let parser = awpy::Parser::from_file(&demo)?;
        let map = parser.file_header()?.map_name.unwrap_or_default();
        if only.as_ref().is_some_and(|only| *only != map) {
            continue;
        }
        let (frames, names) = cs2_analysis::engagements::frames(&parser)?;
        let places = maps.entry(map).or_default();
        for pawn in frames.iter().flat_map(|f| &f.pawns).filter(|p| p.alive && p.place != 0) {
            let p = places.entry(names[pawn.place as usize].clone()).or_default();
            p.samples += 1;
            p.x += pawn.eye[0] as f64;
            p.y += pawn.eye[1] as f64;
            p.z += pawn.eye[2] as f64;
            p.t += (pawn.team == 2) as u64;
        }
    }
    for (map, places) in maps {
        println!("{map}");
        for (name, p) in places {
            let n = p.samples as f64;
            println!(
                "  {name:<18} x {:>6.0}  y {:>6.0}  z {:>5.0}  T {:>3.0}%  ({} samples)",
                p.x / n,
                p.y / n,
                p.z / n,
                100.0 * p.t as f64 / n,
                p.samples
            );
        }
    }
    Ok(())
}
