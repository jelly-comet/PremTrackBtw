//! What a player's hand does: how their mouse turns the view, where flicks
//! end, when keys are let go, how sprays drift. All from their commands
//! ([`crate::inputs`]), which show what happened within a tick.

pub mod coach;
pub mod flicks;
pub mod keys;
pub mod sprays;
pub mod turn;

use std::collections::HashMap;

use awpy::{Damage, Shot};
use serde::{Deserialize, Serialize};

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

/// One match of a player's hand in sums, which add up across matches.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct HandStats {
    /// The commands it was read from: 0 for a demo without input data, and
    /// for a match analyzed before version 20.
    pub commands: u32,
    pub keys: keys::Sums,
    /// These two are left at 0 for a player whose view the mouse doesn't
    /// explain ([`turn::Verdict`]): they are about the mouse.
    pub flicks: flicks::Sums,
    pub sprays: sprays::Sums,
}

impl std::ops::AddAssign for HandStats {
    fn add_assign(&mut self, other: Self) {
        self.commands += other.commands;
        self.keys += other.keys;
        self.flicks += other.flicks;
        self.sprays += other.sprays;
    }
}

/// What one match shows of a player's hand, moment by moment.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Hand {
    pub steamid: u64,
    /// The commands it was read from.
    pub commands: u32,
    /// Whether the mouse explains how their view turned. `None` without enough turns to tell.
    pub mouse: Option<bool>,
    /// The in-game sensitivity their turns show.
    pub sensitivity: Option<f64>,
    /// Their first rifle shots after running.
    pub shots: Vec<keys::Event>,
    pub flicks: Vec<flicks::Flick>,
    pub sprays: Vec<sprays::Spray>,
}

impl Hand {
    /// Whether the numbers about the mouse hold: not when the view turned by something else.
    pub fn by_mouse(&self) -> bool {
        self.mouse != Some(false)
    }

    /// Its flicks, where they were the mouse's.
    pub fn flicks(&self) -> impl Iterator<Item = &flicks::Flick> {
        self.flicks.iter().filter(|_| self.by_mouse())
    }

    pub fn stats(&self) -> HandStats {
        let by_mouse = self.by_mouse();
        HandStats {
            commands: self.commands,
            keys: keys::Sums::of(&self.shots),
            flicks: if by_mouse { flicks::Sums::of(&self.flicks) } else { Default::default() },
            sprays: if by_mouse { sprays::Sums::of(&self.sprays) } else { Default::default() },
        }
    }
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
        let turn = turn::fit(&player);
        let hand = hands.entry(steamid).or_insert_with(|| Hand { steamid, ..Default::default() });
        // Of someone who changed slots, the longer stay says it.
        if player.commands.len() as u32 >= hand.commands {
            hand.mouse = match turn.verdict {
                turn::Verdict::Mouse => Some(true),
                turn::Verdict::TurnKeys | turn::Verdict::Unmatched => Some(false),
                turn::Verdict::TooLittle => None,
            };
            hand.sensitivity = turn.sensitivity;
        }
        hand.commands += player.commands.len() as u32;
        hand.shots.extend(keys::read(&player, motion));
        hand.flicks.extend(flicks::flicks(&player, &positions.frames));
        hand.sprays.extend(sprays::read(&player, &positions.frames));
    }
    hands
}
