//! Where a player's flicks end: the aim movement that leads to the first shot
//! of a burst, against the enemy it was meant for.
//!
//! The view is read at the player's own frames ([`crate::inputs::Moment`]), at
//! their own times. The ends of the commands won't do: the time between frames
//! is in them, which makes a movement look three times rougher than it was.
//!
//! `research/hand-coach/flicks.py` is the same reading in Python, with the
//! tests of these numbers and of the ones that failed. Two hold up: the
//! share of flicks that end low, and how far shots are from the head. Going
//! past the enemy or stopping short, corrections, times and speeds say
//! nothing about how good a player is. [`Flick`] has the first two only to
//! describe a moment.

use std::ops::AddAssign;

use serde::{Deserialize, Serialize};

use super::{Player, wrap};
use crate::engagements::{Frame, Pawn};
use crate::{timeline, weapons};

const GUNS: [&str; 24] = [
    "ak47", "m4a1", "m4a1_silencer", "galilar", "famas", "aug", "sg556", "glock", "usp_silencer", "hkp2000", "p250", "fiveseven", "tec9",
    "cz75a", "deagle", "revolver", "elite", "mac10", "mp9", "mp7", "ump45", "p90", "bizon", "mp5sd",
];
/// A shot starts a burst after this many ticks without one.
const PAUSE: i32 = 32;
/// The view is sampled every half tick, this often up to the shot.
const SHOT: usize = 128;
/// The movement's top speed is within this many samples of the shot.
const WINDOW: usize = 64;
/// How many ticks ago an enemy was where the shooter sees them: ping and
/// interpolation. Hits on enemies running sideways fit this best.
const LAG: i32 = 7;
/// The lengths of flicks, in degrees.
pub const SIZES: std::ops::Range<f64> = 2.0..20.0;
/// A target is this close to the crosshair at the shot, in degrees.
pub const NEAR: f64 = 6.0;
/// A flick ends low when it ends this far below the head, in degrees.
pub const LOW: f32 = 1.0;
/// A shot counts as this far from the head at most, in degrees.
pub const FAR: f32 = 3.0;

/// One flick. Angles are in degrees.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Flick {
    /// The shot's tick.
    pub tick: i32,
    pub target: u64,
    /// How far the view turned in the main movement.
    pub size: f32,
    /// Where the main movement ended, along its own direction: positive past
    /// the enemy, negative short of them.
    pub past: f32,
    /// How far below the enemy's head it ended; negative above.
    pub below: f32,
    /// How far from the enemy's head the crosshair was at the shot.
    pub miss: f32,
    /// Milliseconds from the end of the main movement to the shot.
    pub after: f32,
}

/// One match in sums, which add up across matches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Sums {
    pub flicks: u32,
    /// Flicks that ended more than [`LOW`] below the head.
    pub low: u32,
    /// The degrees from the head at the shots, each [`FAR`] at most.
    pub miss: f64,
}

impl Sums {
    pub fn of(flicks: &[Flick]) -> Self {
        Self {
            flicks: flicks.len() as u32,
            low: flicks.iter().filter(|f| f.below > LOW).count() as u32,
            miss: flicks.iter().map(|f| f64::from(f.miss.min(FAR))).sum(),
        }
    }

    /// The share of flicks that ended low.
    pub fn low_share(&self) -> Option<f64> {
        (self.flicks > 0).then(|| f64::from(self.low) / f64::from(self.flicks))
    }

    /// The mean distance from the head at the shot, in degrees.
    pub fn mean_miss(&self) -> Option<f64> {
        (self.flicks > 0).then(|| self.miss / f64::from(self.flicks))
    }
}

impl AddAssign for Sums {
    fn add_assign(&mut self, other: Self) {
        self.flicks += other.flicks;
        self.low += other.low;
        self.miss += other.miss;
    }
}

/// Every flick of a player, in tick order. `frames` are [`crate::engagements::frames`].
pub fn flicks(player: &Player, frames: &[Frame]) -> Vec<Flick> {
    let mut out = Vec::new();
    let mut last = i32::MIN;
    for shot in &player.shots {
        let paused = shot.tick.saturating_sub(last) >= PAUSE;
        last = shot.tick;
        if paused && GUNS.contains(&weapons::short_name(&shot.weapon)) && timeline::is_live(player.live_windows, shot.tick) {
            out.extend(Path::before(player, shot.tick).and_then(|path| flick(player, frames, shot.tick, &path)));
        }
    }
    out
}

/// The view up to a shot.
struct Path {
    /// Where it was at the shot.
    yaw: f64,
    pitch: f64,
    /// Every half tick up to one after the shot, which is at [`SHOT`]: degrees left and down of the shot.
    points: Vec<[f64; 2]>,
    /// The sample after which the mouse didn't move any more, going by its counts.
    moved: f64,
}

/// The samples a movement begins and ends at.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Movement {
    begin: usize,
    end: usize,
}

impl Path {
    /// Around the shot fired at `tick`. `None` if the player's frames have a hole there, or run backwards.
    fn before(player: &Player, tick: i32) -> Option<Path> {
        let commands = player.commands;
        let first = commands.partition_point(|c| c.tick < tick);
        let same = commands[first..].iter().take_while(|c| c.tick == tick);
        let fired = same.clone().position(|c| c.attack >= 0);
        let at = first + fired.unwrap_or(0);
        let command = commands.get(at).filter(|c| c.tick == tick)?;
        let moments = |i: usize| {
            let c = &commands[i];
            player.seat.moments(c).iter().map(move |m| (f64::from(m.player_tick) + f64::from(m.player_fraction), f64::from(m.yaw), f64::from(m.pitch), i))
        };
        let index = if fired.is_some() { command.attack as usize } else { moments(at).len().checked_sub(1)? };
        let (now, yaw, pitch, _) = moments(at).nth(index)?;
        let (from, to) = (now - SHOT as f64 / 2.0 - 2.0, now + 2.0);
        // One moment before `from` up to one after `to`, going out from the shot.
        let mut seen: Vec<_> = moments(at).take(index + 1).collect();
        let mut i = at;
        while i > 0 && !seen.iter().any(|m| m.0 <= from) {
            i -= 1;
            seen.splice(0..0, moments(i));
        }
        seen.drain(..seen.iter().rposition(|m| m.0 <= from)?);
        let shot = seen.len() - 1;
        for m in moments(at).skip(index + 1).chain((at + 1..commands.len()).flat_map(moments)) {
            seen.push(m);
            if m.0 >= to {
                break;
            }
        }
        if seen.windows(2).any(|w| !(-0.001..=4.0).contains(&(w[1].0 - w[0].0))) {
            return None;
        }
        // Without jumps where the yaw goes from 180 to -180.
        let mut turned: Vec<f64> = vec![0.0; seen.len()];
        for i in 1..seen.len() {
            turned[i] = turned[i - 1] + wrap(seen[i].1 - seen[i - 1].1);
        }
        let flat = pitch.to_radians().cos();
        let views: Vec<(f64, [f64; 2])> = seen.iter().zip(&turned).map(|(m, t)| (m.0, [(t - turned[shot]) * flat, m.2 - pitch])).collect();
        // The last command with mouse counts, and the first moment after it.
        let counted = (seen[0].3..=at).rev().find(|&i| commands[i].mouse_dx != 0 || commands[i].mouse_dy != 0)?;
        let moved = seen[..=shot].iter().find(|m| m.3 > counted).map_or(f64::INFINITY, |m| SHOT as f64 + (m.0 - now) * 2.0);
        Some(Path { yaw, pitch, points: sampled(&views, now), moved })
    }
}

fn flick(player: &Player, frames: &[Frame], tick: i32, path: &Path) -> Option<Flick> {
    let Movement { begin, end } = main_movement(&speeds(&path.points));
    let (a, b) = (path.points[begin], path.points[end]);
    let turn = [b[0] - a[0], b[1] - a[1]];
    let size = turn[0].hypot(turn[1]);
    // Another device or a turn key turned the view.
    if !SIZES.contains(&size) || path.moved <= begin as f64 {
        return None;
    }
    let me = frame(frames, tick)?.pawns.iter().find(|p| p.steamid == player.steamid && p.alive)?;
    let offset = |target: u64, tick: f64, yaw: f64, pitch: f64| Offset::of(frames, player.steamid, target, tick, yaw, pitch);
    let enemies = frame(frames, tick - LAG)?.pawns.iter().filter(|p| p.alive && p.team != me.team);
    let (target, shot) = enemies
        .filter_map(|p| Some((p.steamid, offset(p.steamid, f64::from(tick), path.yaw, path.pitch)?)))
        .min_by(|a, b| a.1.body().total_cmp(&b.1.body()))
        .filter(|(_, o)| o.body() < NEAR)?;
    let ended = offset(target, f64::from(tick) + (end as f64 - SHOT as f64) / 2.0, path.yaw + b[0] / path.pitch.to_radians().cos(), path.pitch + b[1])?;
    Some(Flick {
        tick,
        target,
        size: size as f32,
        past: ((ended.left * turn[0] + ended.off_body * turn[1]) / size) as f32,
        below: ended.below as f32,
        miss: shot.left.hypot(shot.below) as f32,
        after: ((SHOT - end) as f64 * 500.0 / f64::from(player.tickrate)) as f32,
    })
}

/// How the main movement of a flick outside a match ended.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Practised {
    /// As [`Flick::size`] and [`Flick::below`].
    pub size: f32,
    pub below: f32,
}

/// A flick in the trainer, read as those of a match are: `views` are the
/// view's yaw (without jumps) and pitch in degrees by time, in 64ths of a
/// second, from half a second or more before the shot at `now` to two ticks
/// after it, and `head` is the pitch the target's head is at. `None` for a
/// movement too short or too long for a flick.
pub fn practised(views: &[(f64, [f64; 2])], now: f64, head: f64) -> Option<Practised> {
    let [yaw, pitch] = (!views.is_empty()).then(|| between(views, now))?;
    let flat = pitch.to_radians().cos();
    let views: Vec<_> = views.iter().map(|&(at, [y, p])| (at, [(y - yaw) * flat, p - pitch])).collect();
    let points = sampled(&views, now);
    let Movement { begin, end } = main_movement(&speeds(&points));
    let (a, b) = (points[begin], points[end]);
    let size = (b[0] - a[0]).hypot(b[1] - a[1]);
    SIZES.contains(&size).then_some(Practised { size: size as f32, below: (pitch + b[1] - head) as f32 })
}

/// Where the crosshair is, seen from an enemy, in degrees.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Offset {
    left: f64,
    /// Below their head.
    below: f64,
    /// Below the chest, above the head (negative), or 0 between the two.
    off_body: f64,
}

impl Offset {
    /// At `tick`, with the enemy where they were [`LAG`] ticks before.
    fn of(frames: &[Frame], me: u64, enemy: u64, tick: f64, yaw: f64, pitch: f64) -> Option<Offset> {
        let then = tick - f64::from(LAG);
        let (eye, head, chest) = (place(frames, me, tick, |p| p.eye)?, place(frames, enemy, then, |p| p.eye)?, place(frames, enemy, then, |p| p.chest)?);
        let (x, y) = (head[0] - eye[0], head[1] - eye[1]);
        let up = |z: f64| -(z - eye[2]).atan2(x.hypot(y)).to_degrees();
        let (top, bottom) = (up(head[2]), up(chest[2]));
        Some(Offset {
            left: wrap(yaw - y.atan2(x).to_degrees()) * pitch.to_radians().cos(),
            below: pitch - top,
            off_body: pitch - pitch.clamp(top, bottom),
        })
    }

    /// How far from the line between head and chest.
    fn body(&self) -> f64 {
        self.left.hypot(self.off_body)
    }
}

/// The main movement among the speeds: around the top speed of the last half
/// second, from where it rises above 15% of it to where it falls below that,
/// or dips below half of it and picks up again, or to the shot.
fn main_movement(speed: &[f64]) -> Movement {
    let peak = (SHOT - WINDOW..SHOT).fold(SHOT - WINDOW, |best, i| if speed[i] > speed[best] { i } else { best });
    let slow = (0.15 * speed[peak]).max(4.0);
    let begin = speed[..peak].iter().rposition(|&s| s < slow).map_or(0, |i| i + 1);
    let ends = |&i: &usize| speed[i] < slow || speed[i] < 0.5 * speed[peak] && speed[i] <= speed[i - 1] && speed[i] < speed[i + 1];
    Movement { begin, end: (peak + 1..SHOT).find(ends).unwrap_or(SHOT) }
}

/// Degrees a second from each sample to the next.
fn speeds(points: &[[f64; 2]]) -> Vec<f64> {
    points.windows(2).map(|w| (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]) * 128.0).collect()
}

/// The view every half tick up to one after the shot at `now`, smoothed.
fn sampled(views: &[(f64, [f64; 2])], now: f64) -> Vec<[f64; 2]> {
    let raw: Vec<[f64; 2]> = (0..SHOT + 8).map(|i| between(views, now + (i as f64 - SHOT as f64 - 3.0) / 2.0)).collect();
    smooth(&raw)
}

/// Smoothed over three samples to each side, which are cut off.
fn smooth(points: &[[f64; 2]]) -> Vec<[f64; 2]> {
    let weights = [-3.0f64, -2.0, -1.0, 0.0, 1.0, 2.0, 3.0].map(|x| (-0.5 * x * x).exp());
    let total: f64 = weights.iter().sum();
    let mean = |w: &[[f64; 2]], k: usize| w.iter().zip(weights).map(|(p, weight)| p[k] * weight).sum::<f64>() / total;
    points.windows(7).map(|w| [mean(w, 0), mean(w, 1)]).collect()
}

/// The view at `time`, on the line between the moments around it, of which there has to be one.
pub fn between(views: &[(f64, [f64; 2])], time: f64) -> [f64; 2] {
    let i = views.partition_point(|v| v.0 <= time);
    let (Some(a), Some(b)) = (i.checked_sub(1).map(|i| views[i]), views.get(i)) else {
        return views[i.min(views.len() - 1)].1;
    };
    let w = (time - a.0) / (b.0 - a.0);
    [a.1[0] + (b.1[0] - a.1[0]) * w, a.1[1] + (b.1[1] - a.1[1]) * w]
}

/// The last frame up to `tick`, if it's no more than one earlier.
fn frame(frames: &[Frame], tick: i32) -> Option<&Frame> {
    frames[..frames.partition_point(|f| f.tick <= tick)].last().filter(|f| tick - f.tick < crate::engagements::TICK_STEP)
}

/// A point of a living player between two frames.
fn place(frames: &[Frame], steamid: u64, tick: f64, point: impl Fn(&Pawn) -> [f32; 3]) -> Option<[f64; 3]> {
    let before = tick.floor() as i32;
    let find = |f: &Frame| f.pawns.iter().find(|p| p.steamid == steamid && p.alive).map(|p| point(p).map(f64::from));
    let a = frame(frames, before)?;
    let step = crate::engagements::TICK_STEP;
    let from = find(a)?;
    let to = frame(frames, a.tick + step).and_then(find).unwrap_or(from);
    let w = (tick - f64::from(a.tick)) / f64::from(step);
    Some([0, 1, 2].map(|k| from[k] + (to[k] - from[k]) * w))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::inputs::Seat;

    const TICK: i32 = 1000;

    fn pawn(steamid: u64, team: i64, x: f32, y: f32) -> Pawn {
        Pawn { steamid, team, alive: true, eye: [x, y, 64.0], chest: [x, y, 44.8], pitch: 0.0, yaw: 0.0, place: 0 }
    }

    /// Player 1 at the origin and an enemy 1000 units ahead, who stood `then` units to the side before the lag.
    fn frames(then: f32) -> Vec<Frame> {
        let side = |tick| if tick <= TICK - LAG + 1 { then } else { 0.0 };
        (900..1010).step_by(2).map(|tick| Frame { tick, pawns: vec![pawn(1, 2, 0.0, 0.0), pawn(2, 2, 500.0, 0.0), pawn(3, 3, 1000.0, side(tick))] }).collect()
    }

    /// A flick that comes in from `size` degrees left at 100 degrees a second, stops
    /// `end` left and down of the shot 40 samples before it, and goes on slowly from 20 before.
    fn path(size: f64, end: [f64; 2], yaw: f64, pitch: f64) -> Path {
        let steps = size / (100.0 / 128.0);
        let points = (0..SHOT + 2).map(|i| {
            let i = i as f64;
            let ahead = (88.0 - i).clamp(0.0, steps) * 100.0 / 128.0;
            let rest = ((128.0 - i) / 20.0).clamp(0.0, 1.0);
            [end[0] * rest + ahead, end[1] * rest]
        });
        Path { yaw, pitch, points: points.collect(), moved: f64::INFINITY }
    }

    fn read(frames: &[Frame], path: &Path) -> Option<Flick> {
        let seat = Seat::default();
        let player = Player { steamid: 1, tickrate: 64.0, seat: &seat, commands: &[], shots: vec![], hits: vec![], live_windows: &[] };
        flick(&player, frames, TICK, path)
    }

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 0.02
    }

    #[test]
    fn a_flick_that_goes_past_and_ends_low() {
        let f = read(&frames(0.0), &path(10.0, [-1.0, 1.5], 0.0, 0.0)).expect("a flick");
        assert_eq!((f.tick, f.target), (TICK, 3));
        assert!(close(f.size, 10.0) && close(f.past, 1.0) && close(f.below, 1.5) && close(f.miss, 0.0), "{f:?}");
        assert!(close(f.after, 312.5), "{f:?}");
        // From the head to the chest is 1.1 degrees here: lower than that is off the body, but the way there was level.
        let short = read(&frames(0.0), &path(10.0, [1.0, 0.0], 0.0, 0.0)).expect("a flick");
        assert!(close(short.past, -1.0) && close(short.below, 0.0), "{short:?}");
    }

    #[test]
    fn the_enemy_is_where_the_shooter_saw_them() {
        let aside = 50.0f32.atan2(1000.0).to_degrees();
        let f = read(&frames(50.0), &path(10.0, [0.0, 0.0], 0.0, 0.0)).expect("a flick");
        assert!(close(f.miss, aside), "{f:?}");
        let f = read(&frames(50.0), &path(10.0, [0.0, 0.0], f64::from(aside), 0.0)).expect("a flick");
        assert!(close(f.miss, 0.0), "{f:?}");
    }

    #[test]
    fn what_is_no_flick() {
        let still = frames(0.0);
        assert!(read(&still, &path(1.5, [0.0, 0.0], 0.0, 0.0)).is_none(), "too small");
        assert!(read(&still, &path(30.0, [0.0, 0.0], 0.0, 0.0)).is_none(), "too large");
        assert!(read(&still, &path(10.0, [0.0, 0.0], 6.5, 0.0)).is_none(), "no enemy near");
        assert!(read(&still, &Path { moved: 60.0, ..path(10.0, [0.0, 0.0], 0.0, 0.0) }).is_none(), "the mouse didn't do it");
        assert!(read(&[], &path(10.0, [0.0, 0.0], 0.0, 0.0)).is_none(), "no positions");
    }

    #[test]
    fn a_practised_flick_reads_like_one_of_a_match() {
        // At rest, 10 degrees left at 100 degrees a second, a rest 1.5 below the head, then up to it.
        let view = |t: f64| {
            let turned = ((t - 40.0) / 64.0 * 100.0).clamp(0.0, 10.0);
            let up = ((t - 60.0) / 10.0).clamp(0.0, 1.0);
            [170.0 + turned, 1.5 * (turned / 10.0 - up)]
        };
        let views: Vec<_> = (0..400).map(|i| (f64::from(i) / 5.0, view(f64::from(i) / 5.0))).collect();
        let f = practised(&views, 72.0, 0.0).expect("a flick");
        assert!((f.size - 10.1).abs() < 0.2 && (f.below - 1.5).abs() < 0.1, "{f:?}");
        assert_eq!(practised(&views, 30.0, 0.0), None, "nothing moved yet");
        assert_eq!(practised(&[], 30.0, 0.0), None);
    }

    #[test]
    fn a_movement_ends_at_a_dip() {
        let mut speed = vec![0.0; SHOT + 1];
        speed[90..100].copy_from_slice(&[10.0, 30.0, 80.0, 100.0, 70.0, 40.0, 30.0, 45.0, 60.0, 20.0]);
        assert_eq!(main_movement(&speed), Movement { begin: 91, end: 96 });
        speed[95..98].fill(60.0);
        assert_eq!(main_movement(&speed), Movement { begin: 91, end: 100 });
        speed[100..].fill(50.0);
        speed[99] = 50.0;
        assert_eq!(main_movement(&speed).end, SHOT, "shot on the move");
    }

    #[test]
    fn sums_add_up() {
        let flick = |below, miss| Flick { tick: 0, target: 3, size: 5.0, past: 0.0, below, miss, after: 0.0 };
        let (a, b) = ([flick(1.5, 0.5), flick(0.5, 5.0)], [flick(-2.0, 1.0)]);
        let mut sums = Sums::of(&a);
        sums += Sums::of(&b);
        assert_eq!(sums, Sums::of(&[a[0], a[1], b[0]]));
        assert_eq!((sums.flicks, sums.low, sums.miss), (3, 1, 4.5));
        assert_eq!(sums.mean_miss(), Some(1.5));
        assert_eq!(Sums::default().low_share(), None);
    }
}
