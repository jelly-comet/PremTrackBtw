//! What a player's hand does: how their mouse turns the view, where flicks
//! end, when keys are let go, how sprays drift. All from their commands
//! ([`crate::inputs`]), which show what happened within a tick.

pub mod flicks;
pub mod keys;

use std::collections::HashMap;

use awpy::{Damage, Shot};

use crate::engagements::Positions;
use crate::inputs::{Command, Seat};
use crate::weapons;

/// One player's match, as the hand's numbers read it.
pub struct Player<'a> {
    pub steamid: u64,
    pub tickrate: f32,
    /// The player's commands in tick order. Their steps and moments are in `seat`.
    pub seat: &'a Seat,
    pub commands: &'a [Command],
    /// Their gun shots, in tick order.
    pub shots: Vec<&'a Shot>,
    /// Gun damage they did, in tick order.
    pub hits: Vec<&'a Damage>,
    /// Live part of every round: `(freeze end, round end)` ticks.
    pub live_windows: &'a [(i32, i32)],
}

/// What one match shows of a player's hand.
#[derive(Debug, Clone, Default)]
pub struct Hand {
    /// The commands it was read from.
    pub commands: u32,
    /// Their first rifle shots after running.
    pub shots: Vec<keys::Event>,
    pub flicks: Vec<flicks::Flick>,
}

/// Read every player's hand, by SteamID64. Empty for a demo without input data.
pub fn read(
    seats: &[Seat],
    positions: &Positions,
    shots: &[Shot],
    damages: &[Damage],
    live_windows: &[(i32, i32)],
    tickrate: f32,
) -> HashMap<u64, Hand> {
    let gun = |weapon: &str| weapons::kind(weapon) == weapons::Kind::Gun;
    let mut hands: HashMap<u64, Hand> = HashMap::new();
    for (i, &(from, slot, steamid)) in positions.seats.iter().enumerate() {
        let Some(seat) = seats.iter().find(|s| s.slot == slot).filter(|_| steamid != 0) else { continue };
        // Theirs until someone else takes the slot over.
        let until = positions.seats[i + 1..].iter().find(|s| s.1 == slot).map_or(i32::MAX, |s| s.0);
        let at = |tick: i32| seat.commands.partition_point(|c| c.tick < tick);
        let sat = |tick: i32| (from..until).contains(&tick);
        let mut fired: Vec<&Shot> = shots.iter().filter(|s| s.steamid == Some(steamid) && sat(s.tick) && gun(&s.weapon)).collect();
        fired.sort_by_key(|s| s.tick);
        let player = Player {
            steamid,
            tickrate,
            seat,
            commands: &seat.commands[at(from)..at(until)],
            shots: fired,
            hits: damages.iter().filter(|d| d.attacker_steamid == Some(steamid) && sat(d.tick) && gun(&d.weapon)).collect(),
            live_windows,
        };
        let moved = positions.motions.get(&steamid).map_or(&[][..], |m| m);
        let motion = |tick: i32| moved.binary_search_by_key(&tick, |m| m.0).ok().map(|i| moved[i].1);
        let hand = hands.entry(steamid).or_default();
        hand.commands += player.commands.len() as u32;
        hand.shots.extend(keys::read(&player, motion));
        hand.flicks.extend(flicks::flicks(&player, &positions.frames));
    }
    hands
}
