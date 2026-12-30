//! Prints what is chosen from a demo and said about it, with the players as
//! numbers. `moments DEMO [STEAMID] [--maps DIR] [--json]`
use std::path::PathBuf;

use clap::Parser;
use cs2_analysis::replay::Demo;
use cs2_film::{pick, script, words, world::World};

#[derive(Parser)]
struct Args {
    demo: PathBuf,
    /// Only this player. Everyone when left out.
    steamid: Option<u64>,
    /// Holds the map meshes.
    #[arg(long, default_value = "/root/film/maps")]
    maps: PathBuf,
    /// Everything said with its claims, for a checker. Holds Steam IDs.
    #[arg(long)]
    json: bool,
}

fn main() -> anyhow::Result<()> {
    let args = Args::parse();
    let demo = Demo::open(&args.demo)?;
    let world = World::read(&args.maps.join(format!("{}.mesh", demo.map()))).ok();
    let everyone = || demo.round(1).map(|r| r.players.iter().map(|p| p.steamid).collect());
    let heroes: Vec<u64> = args.steamid.map_or_else(everyone, |id| Ok(vec![id]))?;
    for (i, &hero) in heroes.iter().enumerate() {
        let start = std::time::Instant::now();
        let m = pick::moments(&demo, world.as_ref(), hero)?;
        println!("== player {} ({:?})", i + 1, start.elapsed());
        let b = &m.best;
        println!("best: round {} won {} clutch {:?} {}s score {:?}", m.takes[0].replay.round, b.won, b.clutch, (b.to - b.from) / 64, m.scores[0]);
        for x in &b.beats { println!("   {:.1}s {:?} {:.2}->{:.2}", m.takes[0].replay.seconds_at(x.tick.into()), x.act, x.before, x.after); }
        if let Some(x) = &m.mistake {
            println!("mistake: round {} {:.2}->{:.2} avoidable {:.2} out {} contact {:?} {:?}", m.takes[1].replay.round, x.before, x.after, x.avoidable, x.stepped_out, x.contact.map(|c| x.death - c), x.reasons);
        }
        let lines = script::write(&m);
        println!("-- {} words", lines.iter().map(|l| words::count(&l.spoken)).sum::<usize>());
        for l in &lines {
            println!("{:<8} {:>6} | {}", format!("{:?}", l.part_of.unwrap()), l.about.map_or(String::new(), |t| format!("{:.1}s", m.takes[l.take].replay.seconds_at(t.into()))), l.text);
        }
    }
    Ok(())
}
