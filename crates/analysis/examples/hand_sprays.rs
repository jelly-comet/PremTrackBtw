//! Prints every spray [`cs2_analysis::hand::sprays`] reads: tick, gun, bullets
//! and how far they rose and fell, as `research/hand-coach/sprays.py match` does.
//! usage: hand_sprays <demo.dem>
use std::collections::{BTreeSet, HashSet};
use std::path::Path;

use cs2_analysis::hand::{Player, sprays};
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
    let mut events = parser.event_datasets()?;
    events.shots.sort_by_key(|s| s.tick);
    let rounds = parser.rounds()?;
    let live: Vec<(i32, i32)> =
        rounds.iter().filter(|r| !r.is_knife_round).map(|r| (r.freeze_end_tick.or(r.start_tick).unwrap_or(r.end_tick), r.end_tick)).collect();
    let (frames, _) = engagements::frames(&parser)?;
    let seats = inputs::read(path)?;
    let gun = |w: &str| weapons::kind(w) == weapons::Kind::Gun;
    let mut found = Vec::new();
    for (slot, steamid) in slots {
        let Some(seat) = seats.iter().find(|s| s.slot == slot) else { continue };
        let shots = events.shots.iter().filter(|s| s.steamid == Some(steamid) && gun(&s.weapon)).collect();
        let hits = events.damages.iter().filter(|d| d.attacker_steamid == Some(steamid) && gun(&d.weapon)).collect();
        let player = Player { steamid, tickrate: parser.tickrate(), seat, commands: &seat.commands, shots, hits, live_windows: &live };
        found.extend(sprays::read(&player, &frames));
    }
    found.sort_by(|a, b| (a.tick, &a.gun).cmp(&(b.tick, &b.gun)));
    for s in found {
        println!("{} {} {} {:.3} {:.3}", s.tick, s.gun, s.bullets, s.up, s.down);
    }
    Ok(())
}
