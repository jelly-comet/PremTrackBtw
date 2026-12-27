//! Prints every flick [`cs2_analysis::hand::flicks`] finds, as
//! `research/hand-coach/flicks.py match` does: tick, slot, size, how far past
//! the enemy, below the head and from the head it was, for each player slot.
//! usage: hand_flicks <demo.dem>
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use cs2_analysis::hand::{Player, flicks};
use cs2_analysis::{engagements, inputs, weapons};

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("which demo?"))?;
    let path = Path::new(&path);
    let parser = awpy::Parser::from_file(path)?;
    let mut slots: BTreeSet<(i32, u64)> = BTreeSet::new();
    let controller = "CCSPlayerController";
    parser.run_to_end_filtered(&HashSet::from([controller]), |ctx: &awpy::Context| {
        let key = ctx.serializers().get(controller).and_then(|s| s.resolve_field_key("m_steamID"));
        let controllers = ctx.entities().iter().filter(|(_, e)| e.active && e.class_name.as_ref() == controller);
        slots.extend(controllers.filter_map(|(_, e)| Some((e.index - 1, e.get_u64(key).filter(|id| *id != 0)?))));
    })?;
    let mut shots = parser.event_datasets()?.shots;
    shots.sort_by_key(|s| s.tick);
    let rounds = parser.rounds()?;
    let live: Vec<(i32, i32)> =
        rounds.iter().filter(|r| !r.is_knife_round).map(|r| (r.freeze_end_tick.or(r.start_tick).unwrap_or(r.end_tick), r.end_tick)).collect();
    let (frames, _) = engagements::frames(&parser)?;
    let seats = inputs::read(path)?;
    let mut found = Vec::new();
    let start = std::time::Instant::now();
    for (slot, steamid) in slots {
        let Some(seat) = seats.iter().find(|s| s.slot == slot) else { continue };
        let shots = shots.iter().filter(|s| s.steamid == Some(steamid) && weapons::kind(&s.weapon) == weapons::Kind::Gun).collect();
        let player = Player { steamid, tickrate: parser.tickrate(), seat, commands: &seat.commands, shots, hits: vec![], live_windows: &live };
        found.extend(flicks::flicks(&player, &frames).into_iter().map(|f| (f.tick, slot, f)));
    }
    eprintln!("{} flicks, {:.1?}", found.len(), start.elapsed());
    found.sort_by_key(|f| (f.0, f.1));
    for (tick, slot, f) in found {
        println!("{tick} {slot} {:.4} {:.4} {:.4} {:.4}", f.size, f.past, f.below, f.miss);
    }
    Ok(())
}
