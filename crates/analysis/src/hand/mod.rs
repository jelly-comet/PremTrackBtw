//! What a player's hand does: how their mouse turns the view, where flicks
//! end, when keys are let go, how sprays drift. All from their commands
//! ([`crate::inputs`]), which show what happened within a tick.

use awpy::{Damage, Shot};

use crate::inputs::{Command, Seat};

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
