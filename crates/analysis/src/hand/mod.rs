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
    /// The demo has their commands, but none could be read.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub unread: bool,
    /// Whether the mouse explains how their view turned. `None` without enough turns to tell.
    pub mouse: Option<bool>,
    /// The in-game sensitivity their turns show; the one used most, if they changed it.
    pub sensitivity: Option<f64>,
    /// Their `m_yaw`: the degrees a count turns the view sideways at sensitivity
    /// 1. `None` where the sensitivity is, and in matches saved before this was kept.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub m_yaw: Option<f64>,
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

    /// The in-game sensitivity, where the mouse turned the view.
    pub fn sensitivity(&self) -> Option<f64> {
        self.sensitivity.filter(|_| self.by_mouse())
    }

    /// [`Hand::m_yaw`], where the mouse turned the view.
    pub fn m_yaw(&self) -> Option<f64> {
        self.m_yaw.filter(|_| self.by_mouse())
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

/// An angle from -180 to 180 degrees.
pub fn wrap(degrees: f64) -> f64 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// Whose commands are whose: one [`Player`] for each stay in a slot, in the
/// order of `positions.seats`. Empty for a demo without input data.
pub fn players<'a>(
    seats: &'a [Seat],
    positions: &Positions,
    shots: &'a [Shot],
    damages: &'a [Damage],
    live_windows: &'a [(i32, i32)],
    tickrate: f32,
) -> Vec<Player<'a>> {
    let gun = |weapon: &str| weapons::kind(weapon) == weapons::Kind::Gun;
    let stays = positions.seats.iter().enumerate().filter(|(_, seat)| seat.2 != 0);
    let player = |(i, &(from, slot, steamid)): (usize, &(i32, i32, u64))| {
        let seat = seats.iter().find(|s| s.slot == slot)?;
        // Theirs until someone else takes the slot over.
        let until = positions.seats[i + 1..].iter().find(|s| s.1 == slot).map_or(i32::MAX, |s| s.0);
        let at = |tick: i32| seat.commands.partition_point(|c| c.tick < tick);
        let sat = |tick: i32| (from..until).contains(&tick);
        let mut fired: Vec<&Shot> = shots.iter().filter(|s| s.steamid == Some(steamid) && sat(s.tick) && gun(&s.weapon)).collect();
        fired.sort_by_key(|s| s.tick);
        Some(Player {
            steamid,
            tickrate,
            seat,
            commands: &seat.commands[at(from)..at(until)],
            shots: fired,
            hits: damages.iter().filter(|d| d.attacker_steamid == Some(steamid) && sat(d.tick) && gun(&d.weapon)).collect(),
            live_windows,
        })
    };
    stays.filter_map(player).collect()
}

/// Read every player's hand, by SteamID64.
pub fn read(players: &[Player], positions: &Positions) -> HashMap<u64, Hand> {
    // The players don't depend on each other. Finding the step of the turns takes most of the time.
    let stays: Vec<Hand> = std::thread::scope(|scope| {
        let parts: Vec<_> = players.iter().map(|player| scope.spawn(|| stay(player, positions))).collect();
        parts.into_iter().map(|p| p.join().expect("hand pass panicked")).collect()
    });
    join(stays)
}

/// The hand of each player from all their stays.
fn join(stays: Vec<Hand>) -> HashMap<u64, Hand> {
    let mut hands: HashMap<u64, Hand> = HashMap::new();
    let mut longest: HashMap<u64, u32> = HashMap::new();
    for stay in stays {
        let hand = hands.entry(stay.steamid).or_insert_with(|| Hand { steamid: stay.steamid, ..Default::default() });
        // Of someone who changed slots, the longest stay says it.
        let longest = longest.entry(stay.steamid).or_default();
        if stay.commands >= *longest {
            (hand.mouse, hand.sensitivity, hand.m_yaw, *longest) = (stay.mouse, stay.sensitivity, stay.m_yaw, stay.commands);
        }
        hand.commands += stay.commands;
        hand.unread |= stay.unread;
        hand.shots.extend(stay.shots);
        hand.flicks.extend(stay.flicks);
        hand.sprays.extend(stay.sprays);
    }
    hands
}

/// The hand of one stay in a slot.
fn stay(player: &Player, positions: &Positions) -> Hand {
    let moved = positions.motions.get(&player.steamid).map_or(&[][..], |m| m);
    let motion = |tick: i32| moved.binary_search_by_key(&tick, |m| m.0).ok().map(|i| moved[i].1);
    let turn = turn::fit(player, |tick| motion(tick).is_some_and(|m| m.scoped));
    Hand {
        steamid: player.steamid,
        commands: player.commands.len() as u32,
        unread: player.seat.commands.is_empty(),
        mouse: match turn.verdict {
            turn::Verdict::Mouse => Some(true),
            turn::Verdict::TurnKeys | turn::Verdict::Unmatched => Some(false),
            turn::Verdict::TooLittle => None,
        },
        sensitivity: turn.sensitivity,
        m_yaw: turn.m_yaw(),
        shots: keys::read(player, motion),
        flicks: flicks::flicks(player, &positions.frames),
        sprays: sprays::read(player, &positions.frames),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_longest_stay_says_what_turned_the_view() {
        let stay = |commands, mouse, sensitivity| Hand { steamid: 1, commands, mouse: Some(mouse), sensitivity: Some(sensitivity), ..Default::default() };
        let hands = join(vec![stay(30_000, false, 1.0), stay(30_000, false, 1.0), stay(50_000, true, 2.0), stay(40_000, false, 1.0)]);
        let hand = &hands[&1];
        assert_eq!((hand.commands, hand.mouse, hand.sensitivity), (150_000, Some(true), Some(2.0)));
    }

    #[test]
    fn only_a_mouse_shows_a_sensitivity() {
        let shown = |mouse| Hand { mouse, sensitivity: Some(2.0), ..Default::default() }.sensitivity();
        assert_eq!([Some(true), None, Some(false)].map(shown), [Some(2.0), Some(2.0), None]);
    }
}
