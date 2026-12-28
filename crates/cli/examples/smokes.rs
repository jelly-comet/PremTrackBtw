//! The smoke tips of every saved match of a player, to look into. It prints
//! no names. `all` takes every player of the matches in turn, with the same
//! line-ups.
//!
//!     cargo run --release -p prem-track-btw --example smokes -- matches.db STEAMID [all]

use anyhow::{Context, Result};
use cs2_cli::smokes;
use cs2_store::Store;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let store = Store::open(args.first().context("which database?")?.as_ref())?;
    let me: u64 = args.get(1).context("whose matches?")?.parse()?;
    let all = args.get(2).is_some_and(|a| a == "all");
    let (mut matches, mut missed, mut covers) = (0, 0, 0);
    for (n, m) in store.player_matches(me, None)?.into_iter().enumerate() {
        let players = if all { store.stored_match(m.match_id)?.map(|m| m.players.iter().map(|p| p.steamid).collect()).unwrap_or_default() } else { vec![me] };
        for (i, player) in players.into_iter().enumerate() {
            let start = std::time::Instant::now();
            let s = smokes::smokes_among(&store, me, player, m.match_id)?;
            matches += 1;
            missed += s.missed.len();
            covers += s.covers.len();
            println!("match {n} player {i} {}: {} missed, {} covers, {:.1?} {}", m.map, s.missed.len(), s.covers.len(), start.elapsed(), s.why_not.unwrap_or(""));
            for t in &s.missed {
                let (a, b) = (&t.throw, &t.target);
                println!(
                    "  MISS {}\n       {}\n       change {:.2}, lands {:.1} from it, loose {:.0}, ticks {}; feet {:.0} apart, aims {:.1} {:.1} against {:.1} {:.1}, speed {:.0} against {:.0}; {:.0?} against {:.0?}; {}",
                    t.text(),
                    t.about(),
                    t.mend.left.hypot(t.mend.up),
                    dist(t.mend.landing.at, b.at),
                    t.mend.loose,
                    t.mend.landing.ticks,
                    dist(a.feet, b.feet),
                    a.yaw,
                    a.pitch,
                    b.yaw,
                    b.pitch,
                    a.speed[0].hypot(a.speed[1]),
                    b.speed[0].hypot(b.speed[1]),
                    a.at,
                    b.at,
                    t.practice.as_deref().unwrap_or("")
                );
            }
            for c in &s.covers {
                println!(
                    "  COVER round {} {}\n        {}\n        loose {:.0}, along {:.2}, ticks {}, bounces {}; {}",
                    c.round,
                    c.text(),
                    c.about(),
                    c.throw.loose,
                    c.throw.along,
                    c.throw.landing.ticks,
                    c.throw.landing.bounces,
                    c.practice
                );
            }
        }
    }
    println!("{matches} players' matches, {missed} missed, {covers} covers");
    Ok(())
}

fn dist(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}
