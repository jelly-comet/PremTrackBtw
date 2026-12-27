//! Prints every flick or spray the app finds in a demo, to compare with
//! `research/hand-coach/flicks.py match` and `sprays.py match`.
//!
//! Flicks: tick, player slot, size, and how far past the enemy, below the head
//! and from the head it was. Sprays: tick, gun, bullets, and how far they rose
//! and fell.
//! usage: hand_moments <demo.dem> flicks|sprays
use std::path::Path;

use cs2_analysis::{engagements, hand, inputs, timeline};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [path, what] = &args[..] else { anyhow::bail!("usage: hand_moments <demo.dem> flicks|sprays") };
    let path = Path::new(path);
    let parser = awpy::Parser::from_file(path)?;
    let positions = engagements::positions(&parser)?;
    let events = parser.event_datasets()?;
    let live = timeline::live_windows(&parser.rounds()?);
    let seats = inputs::read(path)?;
    let players = hand::players(&seats, &positions, &events.shots, &events.damages, &live, parser.tickrate());
    match what.as_str() {
        "flicks" => {
            let of = |p: &hand::Player| hand::flicks::flicks(p, &positions.frames).into_iter().map(|f| (f.tick, p.seat.slot, f)).collect::<Vec<_>>();
            let mut found: Vec<_> = players.iter().flat_map(of).collect();
            found.sort_by_key(|f| (f.0, f.1));
            for (tick, slot, f) in found {
                println!("{tick} {slot} {:.4} {:.4} {:.4} {:.4}", f.size, f.past, f.below, f.miss);
            }
        }
        "sprays" => {
            let mut found: Vec<_> = players.iter().flat_map(|p| hand::sprays::read(p, &positions.frames)).collect();
            found.sort_by(|a, b| (a.tick, &a.gun).cmp(&(b.tick, &b.gun)));
            for s in found {
                println!("{} {} {} {:.3} {:.3}", s.tick, s.gun, s.bullets, s.up, s.down);
            }
        }
        _ => anyhow::bail!("flicks or sprays?"),
    }
    Ok(())
}
