//! Prints what is chosen from a demo and said about it, with the players as
//! numbers. `moments DEMO [STEAMID] [--maps DIR] [--json]`
use std::path::PathBuf;

use clap::Parser;
use cs2_analysis::replay::Demo;
use cs2_film::{claim, pick, plan::Line, script, words, world::World};

#[derive(Parser)]
struct Args {
    demo: PathBuf,
    /// Only this player. Everyone when left out.
    steamid: Option<u64>,
    /// Holds the map meshes (`de_mirage.mesh`); without one, nothing is said about who saw whom.
    #[arg(long, default_value = "maps")]
    maps: PathBuf,
    /// What the films are about: both, mistakes or good.
    #[arg(long, default_value = "both")]
    show: String,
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
    let about = pick::Show::named(&args.show).ok_or_else(|| anyhow::anyhow!("--show takes both, mistakes or good"))?;
    let mut films = Vec::new();
    for (i, &hero) in heroes.iter().enumerate() {
        match pick::moments(&demo, world.as_ref(), hero, about) {
            Ok(moments) if args.json => films.push(checkable(&moments)),
            Ok(moments) => show(i + 1, &moments),
            Err(why) => eprintln!("== player {}: {why:#}", i + 1),
        }
    }
    if args.json {
        println!("{}", serde_json::to_string_pretty(&films)?);
    }
    Ok(())
}

/// The lines with their claims. What each claim means: `cs2_film::claim`.
fn checkable(m: &pick::Moments) -> serde_json::Value {
    let line = |l: &Line| {
        serde_json::json!({
            "part": l.part_of, "round": m.takes[l.take].replay.round, "text": l.text, "spoken": l.spoken, "about": l.about, "claims": l.claims,
        })
    };
    let replay = &m.takes[0].replay;
    let lines = script::write(m, &Default::default());
    // The app's engine asked again, past everything that chooses and words.
    let chance = |c: &claim::Claim| match *c {
        claim::Claim::WinChance { round, tick, .. } => {
            let replay = &m.takes.iter().find(|t| t.replay.round == round)?.replay;
            Some((round, tick, cs2_analysis::win::engine().t_chance(replay, tick)))
        }
        _ => None,
    };
    let chances: Vec<_> = lines.iter().flat_map(|l| &l.claims).filter_map(chance).collect();
    serde_json::json!({
        "hero": m.hero, "map": replay.map, "tickrate": replay.tickrate, "units_per_metre": claim::UNITS_PER_METRE,
        "round_seconds": replay.timers.round_seconds, "bomb_seconds": replay.timers.bomb_seconds,
        "t_chances": chances,
        "lines": lines.iter().map(line).collect::<Vec<_>>(),
    })
}

fn show(player: usize, m: &pick::Moments) {
    println!("== player {player}");
    let round = |take: usize| &m.takes[take].replay;
    if let Some(b) = &m.best {
        println!("best: round {}, won {}, {:?}, shown {:.0} s", round(b.take).round, b.won, b.clutch, (b.to - b.from) as f32 / round(b.take).tickrate);
        for x in &b.beats {
            println!("    {:.1}s {:?} {:.2} -> {:.2}", round(b.take).seconds_at(x.tick.into()), x.act, x.before, x.after);
        }
    }
    for x in m.lesser.iter().chain(&m.mistake) {
        println!("mistake: round {}, {:.2} -> {:.2}, avoidable {:.2}, {:?}", round(x.take).round, x.before, x.after, x.avoidable, x.reasons);
    }
    let lines = script::write(m, &Default::default());
    println!("{} words", lines.iter().map(|l| words::count(&l.spoken)).sum::<usize>());
    for l in &lines {
        let about = l.about.map_or(String::new(), |t| format!("{:.1}s", round(l.take).seconds_at(t.into())));
        println!("{:<8}{about:>7} | {}", format!("{:?}", l.part_of.expect("a part")), l.text);
    }
}
