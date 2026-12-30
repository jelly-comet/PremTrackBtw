//! How a player's mouse turns their view: the degrees one mouse count turns
//! it, the sensitivity setting that gives, and whether the mouse explains the
//! turns at all.
//!
//! The game turns the view in whole mouse counts, each worth the sensitivity
//! times 0.022 degrees. So every turn between two commands is a whole number
//! of steps, and the step is what divides them all: it comes out to five
//! digits. A turn divided by the step is the mouse's own count for that tick.
//!
//! A command's `mouse_dx` and `mouse_dy` are not that count. They hold only the
//! last frame of the command, already multiplied by the sensitivity and cut
//! to a whole number. They can't rebuild a tick with several frames, but they
//! tell whether it was the mouse that turned the view.
//!
//! `research/hand-coach/turn.py` has the numbers behind this.

use std::collections::HashMap;

use super::{Player, wrap};
use crate::inputs::{Command, Moment, button};

/// The degrees a count turns the view at sensitivity 1, unless the player changed `m_yaw` or `m_pitch`.
pub const UNIT: f64 = 0.022;
/// How far a turn can be off a whole number of steps, in degrees: what the angles lose as `f32`.
const NEAR: f64 = 5e-4;
/// Turns looked at for the step, taken evenly from all of them.
const SAMPLE: usize = 1000;
/// Fewer turns than this say nothing about the player.
const ENOUGH: u32 = 1000;
/// Turns in a row that are taken to be made with one setting.
const BLOCK: usize = 200;

/// What turned a player's view.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// The mouse, as its counts say: the hand's numbers hold for this player.
    Mouse,
    /// Turn keys did a good part of it.
    TurnKeys,
    /// The view turned in ways the mouse data don't show: turns that aren't whole
    /// counts, or counts that go another way than the view. Another device or an
    /// unusual setting does that. It says nothing about how fair the player is.
    Unmatched,
    /// Too few turns to tell.
    TooLittle,
}

/// How a player's mouse turned their view in a match.
#[derive(Debug, Clone, PartialEq)]
pub struct Turn {
    /// Degrees one mouse count turns the view sideways and up or down, unscoped. 0 if unknown.
    ///
    /// Scoped, the step is this times the scope's field of view over 90
    /// (AWP 40 and 10, SSG 08 and the automatic snipers 40 and 15, AUG and
    /// SG 553 45), times the player's zoom sensitivity.
    pub yaw: f64,
    pub pitch: f64,
    /// The in-game sensitivity: `pitch` over 0.022, as many players change `m_yaw`.
    /// It holds all the digits of the setting, which can be more than the two the
    /// menu shows. Of a sensitivity changed during the match, the one used most.
    /// None where `mouse_dx` has another scale: `m_pitch` is changed too.
    pub sensitivity: Option<f64>,
    /// The steps, sideways and up or down, of the turns that aren't on those:
    /// scopes, and a sensitivity changed during the match.
    pub others: Vec<(f64, f64)>,
    /// The share of the turns without a turn key that are whole counts.
    pub whole: f32,
    pub verdict: Verdict,
}

impl Turn {
    /// The player's `m_yaw`: what `yaw` is at sensitivity 1.
    pub fn m_yaw(&self) -> Option<f64> {
        self.sensitivity.map(|sensitivity| self.yaw / sensitivity)
    }
}

/// A command in which the view turned, from the one before it.
struct Change {
    /// Its place in the player's commands.
    at: usize,
    /// Degrees, right and down positive as the mouse counts.
    yaw: f64,
    pitch: f64,
    mouse_dx: i32,
    /// A turn key was held in it, in one of the two before it or in the next one:
    /// the view goes on turning a little when the key is let go.
    keyed: bool,
    /// Made through a scope, which turns in steps of its own.
    scoped: bool,
}

/// Find the step of a player's turns and whether the mouse explains them.
///
/// The verdict: too little below 1,000 turns; turn keys if they had a part in
/// over 5% of them; unmatched if under 70% are whole counts (a scope at a low
/// sensitivity turns in steps too fine to tell, a quarter of a sniper's turns),
/// under 10% have mouse counts, or the mouse went the view's way in under 95% of
/// those; else the mouse.
///
/// `scoped` says whether the player looked through a scope at a tick.
pub fn fit(player: &Player, scoped: impl Fn(i32) -> bool) -> Turn {
    let commands = player.commands;
    let key = |c: &Command| c.buttons[0] & (button::TURN_LEFT | button::TURN_RIGHT) != 0;
    // Dead players have another pawn, and turn with whoever they watch. The
    // pawn they play is the one the mouse and the movement keys are used with.
    let mut used: HashMap<u32, u32> = HashMap::new();
    for c in commands.iter().filter(|c| c.mouse_dx != 0 || c.forward != 0.0 || c.left != 0.0) {
        *used.entry(c.pawn).or_default() += 1;
    }
    let played = used.into_iter().max_by_key(|&(pawn, n)| (n, pawn)).map(|(pawn, _)| pawn);
    let mut changes = Vec::with_capacity(commands.len() / 2);
    for at in 1..commands.len() {
        let (a, b) = (&commands[at - 1], &commands[at]);
        // Dead, turned by the server, or commands are missing between the two.
        if b.number != a.number + 1 || b.server_turns != a.server_turns || b.pawn != a.pawn || Some(b.pawn) != played {
            continue;
        }
        let (yaw, pitch) = (-wrap(f64::from(b.yaw) - f64::from(a.yaw)), f64::from(b.pitch) - f64::from(a.pitch));
        if yaw != 0.0 || pitch != 0.0 {
            let keyed = commands[at.saturating_sub(2)..(at + 2).min(commands.len())].iter().any(key);
            changes.push(Change { at, yaw, pitch, mouse_dx: b.mouse_dx, keyed, scoped: scoped(b.tick) });
        }
    }
    let mut turn = explain(&changes);
    if turn.pitch > 0.0 && !scale_holds(player, &changes, &turn) {
        turn.sensitivity = None;
    }
    turn
}

/// A [`Turn`] from the turns alone, before its sensitivity is held against `mouse_dx`.
fn explain(changes: &[Change]) -> Turn {
    let mouse: Vec<&Change> = changes.iter().filter(|c| !c.keyed).collect();
    // The share that a turn key had a part in; of the others over 0.1 degrees
    // sideways, the share that `mouse_dx` has counts for; and of those, the
    // share where the mouse went the same way as the view.
    let turns = changes.len() as u32;
    let keyed = (changes.len() - mouse.len()) as f32 / turns.max(1) as f32;
    let (mut sideways, mut counted, mut same) = (0u32, 0u32, 0u32);
    for c in mouse.iter().filter(|c| c.yaw.abs() > 0.1) {
        sideways += 1;
        counted += u32::from(c.mouse_dx != 0);
        same += u32::from(c.mouse_dx != 0 && (c.mouse_dx > 0) == (c.yaw > 0.0));
    }
    let same_way = same as f32 / counted.max(1) as f32;
    let counted = counted as f32 / sideways.max(1) as f32;
    let mut off = mouse.clone();
    let mut found = Vec::new();
    while found.len() < 5 && (found.is_empty() || off.len() > mouse.len() / 50) {
        let Some((yaw, pitch)) = steps(&off) else { break };
        off.retain(|c| !(on(c.yaw, yaw) && on(c.pitch, pitch)));
        found.push((yaw, pitch));
    }
    let whole = 1.0 - off.len() as f32 / mouse.len().max(1) as f32;
    let (yaw, pitch) = if found.is_empty() { (0.0, 0.0) } else { found.remove(most_used(&found, &mouse)) };
    let verdict = if turns < ENOUGH {
        Verdict::TooLittle
    } else if keyed > 0.05 {
        Verdict::TurnKeys
    } else if whole < 0.7 || counted < 0.1 || same_way < 0.95 {
        Verdict::Unmatched
    } else {
        Verdict::Mouse
    };
    let sensitivity = (pitch > 0.0).then_some(pitch / UNIT);
    Turn { yaw, pitch, sensitivity, others: found, whole, verdict }
}

/// The place in `found` of the steps that most turns outside a scope were made
/// with. Counting the turns on each isn't enough: half of those at one setting
/// are on the steps of twice that setting too. A setting is kept for a while,
/// so each stretch of turns goes to the largest steps that fit nearly all of it
/// that any do.
fn most_used(found: &[(f64, f64)], mouse: &[&Change]) -> usize {
    let mut made = vec![0; found.len()];
    let unscoped: Vec<&&Change> = mouse.iter().filter(|c| !c.scoped).collect();
    for block in unscoped.chunks(BLOCK) {
        let fits = found.iter().map(|&(yaw, pitch)| block.iter().filter(|c| on(c.yaw, yaw) && on(c.pitch, pitch)).count());
        let fits: Vec<usize> = fits.collect();
        let most = fits.iter().copied().max().unwrap_or(0);
        let largest = (0..found.len()).filter(|&i| 10 * fits[i] >= 9 * most).max_by(|&a, &b| found[a].1.total_cmp(&found[b].1));
        if let Some(i) = largest {
            made[i] += fits[i];
        }
    }
    (0..found.len()).max_by_key(|&i| (made[i], std::cmp::Reverse(i))).unwrap_or(0)
}

/// The steps sideways and up or down that go together: a sensitivity changed during the match has two of each.
fn steps(changes: &[&Change]) -> Option<(f64, f64)> {
    let yaw = step(changes.iter().map(|c| c.yaw))?;
    let pitch = step(changes.iter().filter(|c| c.yaw != 0.0 && on(c.yaw, yaw)).map(|c| c.pitch))?;
    Some((yaw, pitch))
}

/// Hold `mouse_dx` against the last frame of every command where that can be
/// seen: where the next command's first moment is the view just before it, on the
/// way from this command's last moment to its end. The moments leave some
/// frames out, so elsewhere it's unknown when the last one began. False if
/// `mouse_dx` has another scale than the sensitivity found.
fn scale_holds(player: &Player, changes: &[Change], turn: &Turn) -> bool {
    // Degrees for one whole unit of `mouse_dx`: `m_yaw`.
    let unit = turn.yaw / turn.pitch * UNIT;
    let between = |a: &Moment, yaw: f32, pitch: f32| [-wrap(f64::from(yaw) - f64::from(a.yaw)), f64::from(pitch) - f64::from(a.pitch)];
    let (mut frames, mut matched) = (0u32, 0u32);
    for c in changes.iter().filter(|c| !c.keyed) {
        let command = &player.commands[c.at];
        let Some(next) = player.commands.get(c.at + 1).filter(|n| n.number == command.number + 1) else { continue };
        let (Some(last), Some(start)) = (player.seat.moments(command).last(), player.seat.moments(next).first()) else { continue };
        let (before, frame) = (between(last, start.yaw, start.pitch), between(start, command.yaw, command.pitch));
        // The moments' angles are cut to 0.001 degrees.
        let still = |t: [f64; 2]| t[0].abs().max(t[1].abs()) <= 0.0015;
        if still(before) || still(frame) || before[0] * frame[0] + before[1] * frame[1] < 0.0 || command.mouse_dx == 0 {
            continue;
        }
        let real = frame[0] * f64::from(command.mouse_dx.signum()) / unit;
        frames += 1;
        matched += u32::from((real - f64::from(command.mouse_dx.abs()) - 0.5).abs() < 0.6);
    }
    frames < 30 || f64::from(matched) >= 0.7 * f64::from(frames)
}

/// The largest step that the turns are whole multiples of, in degrees. None with under 200 turns.
fn step(turns: impl Iterator<Item = f64>) -> Option<f64> {
    let turns: Vec<f64> = turns.map(f64::abs).filter(|t| *t > 9e-4).collect();
    if turns.len() < 200 {
        return None;
    }
    let mut sample: Vec<f64> = turns.iter().copied().step_by(turns.len().div_ceil(SAMPLE)).collect();
    sample.sort_unstable_by(f64::total_cmp);
    // Try steps of 0.0011 to 0.4 degrees, 0.15% apart: close enough for turns of up to 20 counts.
    let mut tried: Vec<(f64, f64)> = Vec::with_capacity(4000);
    let mut q: f64 = 0.0011;
    let mut n = 0;
    while q < 0.4 {
        n += sample[n..].partition_point(|t| *t < 20.0 * q);
        if n >= (sample.len() / 10).max(60) {
            // A turn under half a step isn't a multiple of it.
            let per_degree = 1.0 / q;
            let off: f64 = sample[..n]
                .iter()
                .map(|t| {
                    let counts = t * per_degree;
                    (counts - nearest(counts).max(1.0)).abs().min(0.5)
                })
                .sum();
            tried.push((q, 1.0 - 4.0 * off / n as f64));
        }
        q *= 1.0015;
    }
    // A half or a third of the step fits as well, and scopes or a changed
    // setting add steps of their own that share a smaller one. So it's the
    // largest step that fits far better than chance, which is 0.
    let at = tried.iter().rposition(|t| t.1 >= 0.35)?;
    let near = &tried[at.saturating_sub(14)..=at];
    refine(&turns, near.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))?.0)
}

/// Pin the step down with ever longer turns: first with those near enough to a
/// whole number of steps, then with those on it, as turns of another step pull it off.
fn refine(turns: &[f64], mut q: f64) -> Option<f64> {
    let near = [5.0, 10.0, 20.0].map(|most| (most, 0.15 * q));
    let on = [5.0, 10.0, 20.0, 50.0, 100.0, 200.0, 400.0, 400.0].map(|most| (most, 2.0 * NEAR));
    for (most, off) in near.into_iter().chain(on) {
        let (mut sum, mut weight) = (0.0, 0.0);
        for t in turns.iter().filter(|t| **t < most * q) {
            let n = nearest(t / q);
            if (t - n * q).abs() < off.min(0.15 * q) {
                sum += n * t;
                weight += n * n;
            }
        }
        if weight == 0.0 {
            return None;
        }
        q = sum / weight;
    }
    Some(q)
}

/// Whether a turn is a whole number of steps.
fn on(turn: f64, step: f64) -> bool {
    (turn.abs() - nearest(turn.abs() / step) * step).abs() < NEAR
}

/// The nearest whole number of a positive one, much faster than `round`: a match takes millions.
fn nearest(a: f64) -> f64 {
    f64::from((a + 0.5) as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Commands whose view turns by these counts, one frame each.
    fn turns(counts: impl Iterator<Item = (i32, i32)>, yaw_step: f64, pitch_step: f64) -> Vec<Change> {
        counts
            .filter(|c| *c != (0, 0))
            .enumerate()
            .map(|(at, (x, y))| Change {
                at,
                // As two `f32` angles leave it.
                yaw: f64::from((170.0 + f64::from(x) * yaw_step) as f32) - f64::from(170.0f32),
                pitch: f64::from(y) * pitch_step,
                mouse_dx: (f64::from(x) * pitch_step / UNIT) as i32,
                keyed: false,
                scoped: false,
            })
            .collect()
    }

    /// Counts as a hand makes them: mostly small, some large, all ways.
    fn hand(n: u32) -> impl Iterator<Item = (i32, i32)> {
        let mut seed = 1u64;
        let mut upto = move |most: u64| {
            seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
            ((seed >> 33) % (2 * most + 1)) as i32 - most as i32
        };
        (0..n).map(move |i| if i % 3 == 0 { (upto(150), upto(20)) } else { (upto(12), upto(5)) })
    }

    #[test]
    fn the_step_gives_the_sensitivity_with_all_its_digits() {
        for sensitivity in [0.4, 1.74079, 3.1] {
            let turn = explain(&turns(hand(4000), sensitivity * UNIT, sensitivity * UNIT));
            assert!((turn.sensitivity.unwrap() - sensitivity).abs() < 1e-4, "{sensitivity}: {turn:?}");
            assert!(turn.whole > 0.99 && turn.others.is_empty());
            assert_eq!(turn.verdict, Verdict::Mouse);
        }
    }

    #[test]
    fn a_changed_m_yaw_leaves_the_sensitivity_alone() {
        let turn = explain(&turns(hand(4000), 1.5 * 0.0165, 1.5 * UNIT));
        assert!((turn.sensitivity.unwrap() - 1.5).abs() < 1e-4 && (turn.yaw - 1.5 * 0.0165).abs() < 1e-6, "{turn:?}");
        assert!((turn.m_yaw().unwrap() - 0.0165).abs() < 1e-6, "{turn:?}");
    }

    #[test]
    fn scoped_turns_are_a_step_of_their_own() {
        let q = 1.25 * UNIT;
        let mut all = turns(hand(4000), q, q);
        let mut scoped = turns(hand(2000), q * 40.0 / 90.0, q * 40.0 / 90.0);
        scoped.iter_mut().for_each(|c| c.scoped = true);
        all.extend(scoped);
        let turn = explain(&all);
        assert!((turn.sensitivity.unwrap() - 1.25).abs() < 1e-4, "{turn:?}");
        assert!((turn.others[0].1 / q - 40.0 / 90.0).abs() < 1e-4, "{turn:?}");
        assert!(turn.whole > 0.99);
    }

    #[test]
    fn a_sensitivity_changed_twice_is_still_the_mouse() {
        let mut all = Vec::new();
        for sensitivity in [1.7, 1.73, 1.77] {
            all.extend(turns(hand(3000), sensitivity * UNIT, sensitivity * UNIT));
        }
        let turn = explain(&all);
        assert!((turn.yaw - turn.pitch).abs() < 1e-6 && turn.others.len() == 2, "{turn:?}");
        assert_eq!(turn.verdict, Verdict::Mouse);
    }

    #[test]
    fn of_two_sensitivities_the_one_used_most_counts() {
        // The largest step that fits comes first, however little it was used;
        // and half the turns at 0.5 are whole counts at 1 too.
        for (most, less) in [(0.5, 0.6), (0.6, 0.5), (0.5, 0.95), (0.5, 1.0), (1.0, 0.5)] {
            let at = |n, sensitivity: f64| turns(hand(n), sensitivity * UNIT, sensitivity * UNIT);
            let all: Vec<_> = at(3300, less).into_iter().chain(at(4700, most)).collect();
            let turn = explain(&all);
            assert!((turn.sensitivity.unwrap() - most).abs() < 1e-4, "{most} over {less}: {turn:?}");
            assert_eq!(turn.verdict, Verdict::Mouse);
        }
    }

    #[test]
    fn a_sniper_s_sensitivity_is_the_one_without_the_scope() {
        let q = 1.25 * UNIT;
        let mut all = turns(hand(6000), q * 40.0 / 90.0, q * 40.0 / 90.0);
        all.iter_mut().for_each(|c| c.scoped = true);
        all.extend(turns(hand(3000), q, q));
        let turn = explain(&all);
        assert!((turn.sensitivity.unwrap() - 1.25).abs() < 1e-4, "{turn:?}");
    }

    #[test]
    fn turn_keys_are_told_apart() {
        let mut all = turns(hand(4000), UNIT, UNIT);
        all[1000..1400].iter_mut().for_each(|c| c.keyed = true);
        assert_eq!(explain(&all).verdict, Verdict::TurnKeys);
    }

    #[test]
    fn a_view_without_matching_counts_is_unmatched() {
        // A stick turns the view by any amount.
        let mut stick = turns(hand(4000), UNIT, UNIT);
        stick.iter_mut().enumerate().for_each(|(i, c)| c.yaw += (i as f64 * 0.618).fract() * 0.5);
        assert_eq!(explain(&stick).verdict, Verdict::Unmatched);
        // Whole counts, but no mouse behind them.
        let mut still = turns(hand(4000), UNIT, UNIT);
        still.iter_mut().for_each(|c| c.mouse_dx = 0);
        assert_eq!(explain(&still).verdict, Verdict::Unmatched);
    }

    #[test]
    fn a_few_turns_say_nothing() {
        assert_eq!(explain(&turns(hand(500), UNIT, UNIT)).verdict, Verdict::TooLittle);
    }
}
