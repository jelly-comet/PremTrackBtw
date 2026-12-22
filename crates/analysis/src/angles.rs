//! What happens on an angle: the moments a line opens between two enemies.
//!
//! A line opens when someone steps past the edge that hid them. How the
//! fight goes then depends on what the player did before it: whether their
//! crosshair was on that edge, whether they were looking that way at all, and
//! whether other enemies could see them too. In 7,200 fights to the death
//! from 47 matches at one rank, players holding still won
//! 65% with the crosshair within 5° of the head and under half beyond 10°;
//! 15% when the enemy wasn't on their screen; and a third when a second
//! enemy had a line to them, whichever team had more players left.
//!
//! Peeks went the same way: 60% won with the crosshair within 5°, under half
//! beyond 10°. Players on the move who went across the enemy's view won 54%,
//! those who went more towards them 49%, and the difference stays with the
//! crosshair, distance and players left taken into account. Two things made
//! no difference, so they aren't measured: how far from the edge each player
//! stood, and whether a peek at someone holding still was run or shift-walked.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::engagements::{self, Lines, Pawn};
use crate::metrics::GOOD_PLACEMENT_DEGREES;

/// Speed is measured over this long before the line opens.
const SPEED_SECONDS: f32 = 0.125;
/// Slower than this, in units per second, is holding still (walking is about 110–130).
const HOLDING_SPEED: f32 = 30.0;
/// Going across the enemy's view at least this fast, and faster than they go
/// across the player's, is peeking them.
const PEEK_SPEED: f32 = 60.0;
/// Moving within 30° of square to the line between the two (the sine of 60°)
/// is going across the enemy's view.
const ACROSS_SHARE: f32 = 0.866;
/// A crosshair further than this from the head is not on the angle: such
/// fights are lost more often than won.
const OFF_ANGLE_DEGREES: f32 = 10.0;

/// A line opening between `player` and `enemy`, from the player's side.
#[derive(Debug, Clone, Copy)]
pub struct Contact {
    pub tick: i32,
    /// The last tick the line was still open, without a gap of
    /// [`engagements::REENGAGE_SECONDS`] or more since `tick`.
    pub until: i32,
    pub player: u64,
    pub enemy: u64,
    pub opened: Opened,
}

/// How a player stood when a line to an enemy opened.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Opened {
    /// They opened the line themselves, by stepping out past the edge.
    pub peeking: bool,
    /// Which way they were moving, `None` when holding still.
    pub moving: Option<Heading>,
    /// Angle between their crosshair and the enemy's head, in degrees.
    pub crosshair_off: f32,
    /// The enemy was on their screen, not off to the side or behind them.
    pub on_screen: bool,
    /// Other enemies who had a line to them at that moment.
    pub other_enemies: u32,
    /// The enemy was standing still as well: nobody stepped out, the line
    /// opened by itself, as when a smoke between the two fades.
    pub enemy_still: bool,
}

impl Opened {
    /// They were standing still, and the enemy stepped out to them.
    pub fn holding(&self) -> bool {
        self.moving.is_none() && !self.enemy_still
    }

    /// Their crosshair was where the enemy appeared.
    pub fn on_angle(&self) -> bool {
        self.on_screen && self.crosshair_off <= GOOD_PLACEMENT_DEGREES
    }

    /// They were looking that way, with the crosshair somewhere else. In
    /// between the two is neither.
    pub fn off_angle(&self) -> bool {
        self.on_screen && self.crosshair_off > OFF_ANGLE_DEGREES
    }

    /// Another enemy could see them too.
    pub fn exposed(&self) -> bool {
        self.other_enemies > 0
    }
}

/// Which way a player moved when a line to an enemy opened.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Heading {
    /// Sideways, across the enemy's view.
    Across,
    Towards,
    Away,
}

/// Every [`Contact`] in `lines`, in tick order, one for each of the two players.
/// A line closed for less than [`engagements::REENGAGE_SECONDS`] is the same fight.
pub fn contacts(lines: &[Lines], tickrate: f32) -> Vec<Contact> {
    let gap = (engagements::REENGAGE_SECONDS * tickrate).round() as i32;
    let back = ((SPEED_SECONDS * tickrate) as i32 / engagements::TICK_STEP).max(1) as usize;
    let mut last_open: HashMap<(u64, u64), i32> = HashMap::new();
    // Where in `out` each pair's contact is, while its line is open.
    let mut latest: HashMap<(u64, u64), usize> = HashMap::new();
    let mut out: Vec<Contact> = Vec::new();
    for (i, Lines { frame, pairs }) in lines.iter().enumerate() {
        // The frames of one round only: the ones before it are the last round's.
        let earlier = i.checked_sub(back).map(|j| lines[j].frame).filter(|f| frame.tick - f.tick <= gap);
        for &(a, b) in pairs {
            let (me, them) = (&frame.pawns[a], &frame.pawns[b]);
            let pair = (me.steamid, them.steamid);
            let last = last_open.insert(pair, frame.tick);
            if last.is_some_and(|t| frame.tick - t < gap) {
                if let Some(&i) = latest.get(&pair) {
                    out[i].until = frame.tick;
                }
                continue;
            }
            // A new line: the one of the pair's last contact has closed.
            latest.remove(&pair);
            let Some(earlier) = earlier else { continue };
            let then = |p: &Pawn| earlier.pawns.iter().find(|e| e.steamid == p.steamid);
            let (Some(me_then), Some(them_then)) = (then(me), then(them)) else { continue };
            let per_second = tickrate / (frame.tick - earlier.tick) as f32;
            let (ahead, across) = velocity(me_then, me, them, per_second);
            let (their_ahead, their_across) = velocity(them_then, them, me, per_second);
            let speed = ahead.hypot(across);
            let moving = if speed < HOLDING_SPEED {
                None
            } else if across >= ACROSS_SHARE * speed {
                Some(Heading::Across)
            } else if ahead > 0.0 {
                Some(Heading::Towards)
            } else {
                Some(Heading::Away)
            };
            let s = engagements::sighting(frame.tick, me, them);
            latest.insert(pair, out.len());
            out.push(Contact {
                tick: frame.tick,
                until: frame.tick,
                player: me.steamid,
                enemy: them.steamid,
                opened: Opened {
                    peeking: across >= PEEK_SPEED && across > their_across,
                    moving,
                    crosshair_off: s.angle,
                    on_screen: s.on_screen(),
                    other_enemies: pairs.iter().filter(|&&(o, t)| t == a && o != b).count() as u32,
                    enemy_still: their_ahead.hypot(their_across) < HOLDING_SPEED,
                },
            });
        }
    }
    out
}

/// How fast a player who was at `then` and is at `now` moves over the ground:
/// towards `other` (negative when away), and across their view (either way).
fn velocity(then: &Pawn, now: &Pawn, other: &Pawn, per_second: f32) -> (f32, f32) {
    let moved = [now.eye[0] - then.eye[0], now.eye[1] - then.eye[1]].map(|d| d * per_second);
    let line = [other.eye[0] - now.eye[0], other.eye[1] - now.eye[1]];
    let length = line[0].hypot(line[1]).max(1.0);
    ((moved[0] * line[0] + moved[1] * line[1]) / length, (moved[0] * line[1] - moved[1] * line[0]).abs() / length)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engagements::Frame;

    /// Looking along +x from (`x`, `y`).
    fn pawn(steamid: u64, team: i64, x: f32, y: f32) -> Pawn {
        let eye = [x, y, 64.0];
        Pawn { steamid, team, alive: true, eye, chest: eye, pitch: 0.0, yaw: 0.0, place: 0 }
    }

    /// Player 1 at the origin; enemy 2 runs along y, enemy 3 stands behind 1.
    /// `open` says which frames have a line between 1 and 2, `behind` between 1 and 3.
    fn play(open: impl Fn(i32) -> bool, behind: impl Fn(i32) -> bool) -> Vec<Contact> {
        let frames: Vec<Frame> = (0..100)
            .map(|i| Frame {
                tick: i * 2,
                pawns: vec![pawn(1, 2, 0.0, 0.0), pawn(2, 3, 500.0, 8.0 * i as f32 - 80.0), pawn(3, 3, -500.0, 0.0)],
            })
            .collect();
        let lines: Vec<Lines> = frames
            .iter()
            .map(|frame| {
                let i = frame.tick / 2;
                let mut pairs = Vec::new();
                if open(i) {
                    pairs.extend([(0, 1), (1, 0)]);
                }
                if behind(i) {
                    pairs.extend([(0, 2), (2, 0)]);
                }
                Lines { frame, pairs }
            })
            .collect();
        contacts(&lines, 64.0)
    }

    #[test]
    fn tells_who_held_and_where_their_crosshair_was() {
        let c = play(|i| i >= 10, |_| false);
        assert_eq!(c.len(), 2, "one for each of the two");
        let (me, them) = (c[0], c[1]);
        assert_eq!((me.tick, me.player, me.enemy), (20, 1, 2));
        assert!(me.opened.holding() && me.opened.on_screen && me.opened.crosshair_off < 0.1, "{me:?}");
        assert!(!them.opened.holding(), "they ran out");
        assert!(!them.opened.on_screen, "looking the other way");
        assert!(them.opened.peeking && !me.opened.peeking, "they opened the line");
        assert_eq!((me.opened.moving, them.opened.moving), (None, Some(Heading::Across)));
        assert_eq!(me.opened.other_enemies, 0);
    }

    #[test]
    fn tells_across_from_towards_and_away() {
        let me = pawn(1, 2, 0.0, 0.0);
        let enemy = pawn(2, 3, 500.0, 0.0);
        let from = |x, y| velocity(&pawn(1, 2, x, y), &me, &enemy, 8.0);
        assert_eq!(from(-20.0, 0.0), (160.0, 0.0), "straight at them");
        assert_eq!(from(20.0, 0.0), (-160.0, 0.0), "backing off");
        assert_eq!(from(0.0, 20.0), (0.0, 160.0));
        assert_eq!(from(0.0, -20.0), (0.0, 160.0), "either side is across");
    }

    #[test]
    fn a_short_gap_is_the_same_fight_and_a_long_one_a_new_one() {
        let of_me = |c: Vec<Contact>| c.iter().filter(|c| c.player == 1).count();
        assert_eq!(of_me(play(|i| i >= 10 && !(20..40).contains(&i), |_| false)), 1);
        assert_eq!(of_me(play(|i| i >= 10 && !(20..60).contains(&i), |_| false)), 2);
        // A line open from a round's first frames is no angle: nobody stepped out.
        assert_eq!(of_me(play(|_| true, |_| false)), 0);
        // A contact lasts to the last frame its line was open in, short gaps included.
        let c = play(|i| (10..30).contains(&i) && i != 20, |_| false);
        assert_eq!((c[0].tick, c[0].until), (20, 58));
    }

    #[test]
    fn counts_the_other_enemies_and_those_behind_you() {
        let c = play(|i| i >= 10, |i| i >= 8);
        let mine: Vec<_> = c.iter().filter(|c| c.player == 1).collect();
        assert_eq!((mine[0].enemy, mine[0].opened.on_screen, mine[0].opened.other_enemies), (3, false, 0));
        assert_eq!((mine[1].enemy, mine[1].opened.on_screen, mine[1].opened.other_enemies), (2, true, 1));
        assert!(!mine[0].opened.holding() && mine[1].opened.holding(), "3 stood still as well: nobody stepped out");
        let theirs = c.iter().find(|c| c.player == 2).expect("the other side of it");
        assert_eq!(theirs.opened.other_enemies, 0, "their teammate is no danger to them");
    }
}
