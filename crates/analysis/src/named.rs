//! Who an event is about, in recordings that write it in an unusual way.
//!
//! Some matchmaking recordings give their players' handles a serial that fits
//! no player, and the parser's kills, hits and shots then name nobody. The
//! events still carry the players' slots, which the parser reads another way.

use std::collections::HashSet;

use anyhow::Result;
use awpy::datasets::EventDatasets;
use awpy::{EventPlayer, Parser, PlayerEvent};

const EVENTS: [&str; 6] = ["player_death", "player_hurt", "weapon_fire", "bomb_planted", "bomb_defused", "flashbang_detonate"];

/// Name the players of all `events` when no kill has any. Does nothing for
/// every other recording.
pub fn fill(parser: &Parser, events: &mut EventDatasets) -> Result<()> {
    if events.kills.is_empty() || events.kills.iter().any(|k| k.victim_steamid.is_some()) {
        return Ok(());
    }
    let read = parser.events_with_players(&HashSet::from(EVENTS))?;
    fill_from(&read, events);
    Ok(())
}

fn player<'a>(event: &'a PlayerEvent, role: &str) -> Option<&'a EventPlayer> {
    event.players.iter().find(|p| p.role == role)
}

/// The events called `name`, one for each of `ticks`, if they are the same ones.
fn matching<'a>(read: &'a [PlayerEvent], name: &str, ticks: impl Iterator<Item = i32>) -> Vec<&'a PlayerEvent> {
    let named: Vec<&PlayerEvent> = read.iter().filter(|e| e.name == name).collect();
    if named.iter().map(|e| e.tick).eq(ticks) { named } else { Vec::new() }
}

fn fill_from(read: &[PlayerEvent], events: &mut EventDatasets) {
    /// Copies who and where from an event's player to a row's fields.
    macro_rules! copy {
        ($row:ident, $player:expr, $id:ident, $name:ident, $side:ident, $x:ident, $y:ident, $z:ident) => {
            if let Some(p) = $player {
                ($row.$id, $row.$name, $row.$side) = (p.steamid, p.name.clone(), p.side.clone());
                ($row.$x, $row.$y, $row.$z) = (p.x, p.y, p.z);
            }
        };
    }
    let deaths = matching(read, "player_death", events.kills.iter().map(|k| k.tick));
    for (k, e) in events.kills.iter_mut().zip(deaths) {
        copy!(k, player(e, "userid"), victim_steamid, victim_name, victim_side, victim_x, victim_y, victim_z);
        copy!(k, player(e, "attacker"), attacker_steamid, attacker_name, attacker_side, attacker_x, attacker_y, attacker_z);
        copy!(k, player(e, "assister"), assister_steamid, assister_name, assister_side, assister_x, assister_y, assister_z);
    }
    let hits = matching(read, "player_hurt", events.damages.iter().map(|d| d.tick));
    for (d, e) in events.damages.iter_mut().zip(hits) {
        copy!(d, player(e, "userid"), victim_steamid, victim_name, victim_side, victim_x, victim_y, victim_z);
        copy!(d, player(e, "attacker"), attacker_steamid, attacker_name, attacker_side, attacker_x, attacker_y, attacker_z);
    }
    let shots = matching(read, "weapon_fire", events.shots.iter().map(|s| s.tick));
    for (s, e) in events.shots.iter_mut().zip(shots) {
        copy!(s, player(e, "userid"), steamid, name, side, x, y, z);
    }
    for b in &mut events.bomb {
        let name = match b.event.as_str() {
            "finish_plant" => "bomb_planted",
            "defuse" => "bomb_defused",
            _ => continue,
        };
        if let Some(p) = read.iter().find(|e| e.name == name && e.tick == b.tick).and_then(|e| player(e, "userid")) {
            (b.steamid, b.name) = (b.steamid.or(p.steamid), b.name.take().or(p.name.clone()));
            (b.x, b.y, b.z) = (b.x.or(p.x), b.y.or(p.y), b.z.or(p.z));
        }
    }
    for b in events.blinds.iter_mut().filter(|b| b.attacker_steamid.is_none()) {
        let mut flashes = read.iter().filter(|e| e.name == "flashbang_detonate" && e.tick == b.tick);
        // Two flashes at once: nobody can say whose it was.
        if let (Some(flash), None) = (flashes.next(), flashes.next()) {
            copy!(b, player(flash, "userid"), attacker_steamid, attacker_name, attacker_side, attacker_x, attacker_y, attacker_z);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use awpy::{Damage, Kill};

    fn event(name: &str, tick: i32, victim: u64, attacker: Option<u64>) -> PlayerEvent {
        let of = |role, id| EventPlayer { role, steamid: Some(id), x: Some(1.0), ..Default::default() };
        let players = std::iter::once(of("userid", victim)).chain(attacker.map(|a| of("attacker", a))).collect();
        PlayerEvent { tick, name: name.into(), players, ..Default::default() }
    }

    #[test]
    fn rows_get_the_players_of_their_own_events() {
        let read = [event("player_hurt", 5, 1, Some(2)), event("player_death", 5, 1, Some(2)), event("player_death", 9, 3, None)];
        let row = |tick| Kill { tick, ..Default::default() };
        let mut events = EventDatasets { kills: vec![row(5), row(9)], damages: vec![Damage { tick: 7, ..Default::default() }], ..Default::default() };
        fill_from(&read, &mut events);
        let who: Vec<_> = events.kills.iter().map(|k| (k.victim_steamid, k.attacker_steamid, k.victim_x)).collect();
        assert_eq!(who, [(Some(1), Some(2), Some(1.0)), (Some(3), None, Some(1.0))]);
        assert_eq!(events.damages[0].victim_steamid, None, "another hit's player is worse than none");
    }
}
