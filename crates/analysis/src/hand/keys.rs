//! When a player let go of a movement key, pressed the opposite one and
//! fired: the first shots they took after running, timed within the tick.
//!
//! Keys and the trigger say when in the tick they moved. The speed is only
//! recorded once a tick, but the game's walking is known: friction, then
//! acceleration towards the held keys. So each tick is played again from the
//! speed at its start, with the keys at their own times, which gives the
//! moment the player got slow enough to shoot straight. Played over a whole
//! stop, it stays within a fraction of a millisecond of the recorded speeds.
//!
//! `research/hand-coach/keys.py` holds the same reading and the numbers' tests.


use std::ops::AddAssign;

use serde::{Deserialize, Serialize};

use super::Player;
use crate::engagements::Motion;
use crate::inputs::{Step, button};
use crate::{timeline, weapons};

/// The first shot of a burst, taken with a rifle after running. Times are in
/// milliseconds.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Event {
    /// The shot's tick, and how far into it the trigger was pulled (0 to 1).
    pub tick: i32,
    pub when: f32,
    /// The speed at the trigger, as a share of the gun's top speed.
    pub speed: f32,
    /// How the run ended, or `None` if the player was still running.
    pub stop: Option<Stop>,
}

impl Event {
    /// Fired faster than the gun shoots straight.
    pub fn fast(&self) -> bool {
        f64::from(self.speed) > weapons::ACCURATE_SHARE
    }
}

/// The end of a run.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Stop {
    /// The movement key ([`button`]).
    pub key: u64,
    /// From the first change of keys that ended the run to the trigger.
    pub began: f32,
    /// From letting go of the key to pressing the opposite one: negative if
    /// both were down for a while. `None` without one of the two.
    pub gap: Option<f32>,
    /// How long the opposite key was down, if it was let go soon after the shot at the latest.
    pub held: Option<f32>,
    /// From getting slow enough to shoot straight to the trigger: negative if
    /// the shot came first. `None` if the player didn't get that slow.
    pub wait: Option<f32>,
}

/// One match in sums, which add up across matches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Sums {
    /// First shots after a run.
    pub shots: u32,
    /// Those fired faster than the gun shoots straight.
    pub fast: u32,
    /// Those fired within [`PROMPT_MS`] after stopping, and still slow enough.
    pub prompt: u32,
    /// Shots after a stop, and the milliseconds between the two.
    pub waits: u32,
    pub wait_ms: f64,
    /// Runs that ended with the opposite key, and those where it came late:
    /// more than [`LATE_MS`] after the first key was let go.
    pub counters: u32,
    pub late: u32,
}

impl Sums {
    pub fn of(events: &[Event]) -> Self {
        let mut s = Sums::default();
        for e in events {
            let fast = e.fast();
            s.shots += 1;
            s.fast += u32::from(fast);
            let Some(stop) = e.stop else { continue };
            if let Some(wait) = stop.wait.filter(|&w| w >= 0.0) {
                s.waits += 1;
                s.wait_ms += f64::from(wait);
                s.prompt += u32::from(wait <= PROMPT_MS && !fast);
            }
            if let Some(gap) = stop.gap {
                s.counters += 1;
                s.late += u32::from(gap > LATE_MS);
            }
        }
        s
    }
}

impl AddAssign for Sums {
    fn add_assign(&mut self, other: Self) {
        self.shots += other.shots;
        self.fast += other.fast;
        self.prompt += other.prompt;
        self.waits += other.waits;
        self.wait_ms += other.wait_ms;
        self.counters += other.counters;
        self.late += other.late;
    }
}

pub const PROMPT_MS: f32 = 100.0;
pub const LATE_MS: f32 = 2.0;

/// The key, the opposite one, and where it leads from the view, in degrees.
const KEYS: [(u64, u64, f64); 4] = [
    (button::FORWARD, button::BACK, 0.0),
    (button::BACK, button::FORWARD, 180.0),
    (button::LEFT, button::RIGHT, 90.0),
    (button::RIGHT, button::LEFT, -90.0),
];
const MOVES: u64 = button::FORWARD | button::BACK | button::LEFT | button::RIGHT;
/// The timing is the game's own, at 64 ticks a second.
pub const RATE: f64 = 64.0;
const MS: f64 = 1000.0 / RATE;
/// Ticks without a shot before a first one.
const BURST: i32 = 16;
/// A run counts if it ended this many ticks before the shot.
const BEFORE: i32 = 32;
/// How many ticks after the shot a stop is still looked for.
const AFTER: i32 = 16;
/// A key let go and the opposite one pressed further apart than this many ticks don't belong together.
const PAIR: f64 = 12.0;

/// The player's first shots after a run, in tick order. `motion`, by tick, is needed
/// from 33 ticks before each shot to 15 after it; shots without it are left
/// out, and so are those with a command lost since the run.
pub fn read(player: &Player, motion: impl Fn(i32) -> Option<Motion>) -> Vec<Event> {
    let mut events = Vec::new();
    let mut last = i32::MIN / 2;
    for shot in &player.shots {
        let first = shot.tick - last >= BURST;
        last = shot.tick;
        let live = timeline::is_live(player.live_windows, shot.tick);
        if !first || !live || shot.scoped == Some(true) || !weapons::is_rifle(&shot.weapon) {
            continue;
        }
        let from = shot.tick - BEFORE - 1;
        let at = player.commands.partition_point(|c| c.tick < from);
        let ticks: Vec<Tick> = player.commands[at..]
            .iter()
            .zip(from..=shot.tick + AFTER)
            .map_while(|(c, tick)| {
                let steps = player.seat.steps(c);
                (c.tick == tick).then(|| Tick {
                    number: c.number,
                    held: c.buttons[0],
                    yaw: c.yaw.into(),
                    steps,
                    start: motion(tick - 1),
                })
            })
            .collect();
        events.extend(event(&ticks, shot.tick, weapons::max_speed(&shot.weapon).into()));
    }
    events
}

/// A tick's command, and how the player moved when it began.
struct Tick<'a> {
    number: i32,
    held: u64,
    yaw: f64,
    steps: &'a [Step],
    start: Option<Motion>,
}

/// A movement key going down or up, in ticks from the first of the stretch.
#[derive(Clone, Copy)]
struct Change {
    /// The command it came with.
    tick: usize,
    at: f64,
    /// When it worked. A few keys come with a time just below 0, pressed
    /// before the tick: the speeds show they work from the tick's end on.
    applied: f64,
    key: u64,
    down: bool,
}

/// The run's end before a shot: which key, when, and how fast along it.
struct End {
    speed: f64,
    key: u64,
    release: Option<Change>,
    press: Option<Change>,
    began: f64,
}

/// A first shot from the ticks around it, which begin [`BEFORE`] + 1 ticks
/// before the shot's. `None` if there was no run, or something else than the
/// keys moved the player.
fn event(ticks: &[Tick], tick: i32, top: f64) -> Option<Event> {
    let shot_tick = BEFORE as usize + 1;
    let slow = weapons::ACCURATE_SHARE * top;
    let trigger = ticks.get(shot_tick)?.steps.iter().rfind(|s| s.button == button::ATTACK && s.pressed)?;
    let shot = shot_tick as f64 + f64::from(trigger.when).max(0.0);
    let mut changes: Vec<Change> = ticks
        .iter()
        .enumerate()
        .skip(1)
        .flat_map(|(i, t)| {
            t.steps.iter().filter(|s| s.button & MOVES != 0).map(move |s| Change {
                tick: i,
                at: i as f64 + f64::from(s.when),
                applied: i as f64 + if s.when < 0.0 { 1.0 } else { f64::from(s.when) },
                key: s.button,
                down: s.pressed,
            })
        })
        .collect();
    changes.sort_by(|a, b| a.applied.total_cmp(&b.applied));
    let start = |i: usize| ticks.get(i)?.start.map(|m| m.velocity.map(f64::from));
    if (1..=shot_tick + 1).any(|i| start(i).is_none()) {
        return None;
    }
    let play = |i: usize, until: f64| {
        let own = changes.iter().filter(|c| c.tick == i).map(|c| (c.applied - i as f64, c.key, c.down));
        Some(walk_tick(start(i)?, ticks[i - 1].held, own, until, top, ticks[i].yaw))
    };

    // The last run along each key that ended before the shot; of those the fastest.
    let mut end: Option<End> = None;
    let near = |c: &Change| shot - f64::from(BEFORE) <= c.applied && c.applied <= shot;
    for (key, opposite, turn) in KEYS {
        let presses: Vec<Change> = changes.iter().filter(|c| c.key == opposite && c.down && c.applied <= shot).copied().collect();
        let mut ends: Vec<(Option<Change>, Option<Change>)> = changes
            .iter()
            .filter(|c| c.key == key && !c.down && near(c))
            .map(|r| {
                let apart = |p: &Change| (p.applied - r.applied).abs();
                let press = presses.iter().min_by(|a, b| apart(a).total_cmp(&apart(b))).filter(|p| apart(p) <= PAIR);
                (Some(*r), press.copied())
            })
            .collect();
        if ends.is_empty() && ticks[shot_tick].held & key != 0 {
            ends = presses.iter().filter(|p| near(p)).map(|p| (None, Some(*p))).collect();
        }
        for (release, press) in ends.into_iter().rev() {
            let began = release.iter().chain(&press).map(|c| c.applied).fold(f64::INFINITY, f64::min);
            let i = began as usize;
            let (sin, cos) = (ticks[i].yaw + turn).to_radians().sin_cos();
            let v = start(i)?;
            let speed = v[0] * cos + v[1] * sin;
            if speed >= top / 2.0 {
                if end.as_ref().is_none_or(|e| speed > e.speed) {
                    end = Some(End { speed, key, release, press, began });
                }
                break;
            }
        }
    }

    let (v, _) = play(shot_tick, shot - shot_tick as f64)?;
    let speed = v[0].hypot(v[1]);
    let first = end.as_ref().map_or(shot_tick, |e| e.began as usize);
    if end.is_none() {
        let peak = (1..=shot_tick).filter_map(start).map(|v| v[0].hypot(v[1])).fold(0.0, f64::max);
        if peak < top / 2.0 || speed <= slow {
            return None;
        }
    }
    let on_foot = ticks[first - 1..=shot_tick].iter().all(|t| t.held & button::WALK == 0)
        && ticks[first - 1..=shot_tick].windows(2).all(|t| t[1].number - t[0].number == 1)
        && (first..=shot_tick + 1).all(|i| ticks.get(i).and_then(|t| t.start).is_some_and(|m| m.free));
    if !on_foot {
        return None;
    }
    let ms = |ticks: f64| (ticks * MS) as f32;
    let stop = end.map(|e| {
        let ends = |i: &usize| start(i + 1).is_some();
        let stopped = (first..shot_tick + AFTER as usize).take_while(ends).find_map(|i| {
            let at = i as f64 + play(i, 1.0)?.1?;
            (at >= e.began).then_some(at)
        });
        let up = e.press.and_then(|p| Some(changes.iter().find(|c| c.key == p.key && !c.down && c.applied > p.applied)?.at - p.at));
        Stop {
            key: e.key,
            began: ms(shot - e.began),
            gap: e.release.zip(e.press).map(|(r, p)| ms(p.at - r.at)),
            held: up.map(ms),
            wait: stopped.map(|s| ms(shot - s)),
        }
    });
    Some(Event { tick, when: shot.fract() as f32, speed: (speed / top) as f32, stop })
}

/// Up to `until` of one tick of walking, cut where keys change: the velocity
/// then, and when the player first got slow enough to shoot straight.
fn walk_tick(v: [f64; 2], held: u64, changes: impl Iterator<Item = (f64, u64, bool)>, until: f64, top: f64, yaw: f64) -> ([f64; 2], Option<f64>) {
    let slow = weapons::ACCURATE_SHARE * top;
    let mut fell = None;
    let v = walk_through(v, held, changes, until, top, yaw, |at, when, v, next| {
        let (before, after) = (v[0].hypot(v[1]), next[0].hypot(next[1]));
        if fell.is_none() && before > slow && slow >= after {
            fell = Some(at + (when - at) * (before - slow) / (before - after));
        }
    });
    (v, fell)
}

/// Walk through one tick up to `until`: `part` is told when each part between
/// two changes of the keys begins and ends, and the velocities there. The last
/// one is returned.
fn walk_through(
    mut v: [f64; 2],
    mut held: u64,
    changes: impl Iterator<Item = (f64, u64, bool)>,
    until: f64,
    top: f64,
    yaw: f64,
    mut part: impl FnMut(f64, f64, [f64; 2], [f64; 2]),
) -> [f64; 2] {
    let mut at = 0.0;
    for (when, key, down) in changes.chain([(until, 0, false)]) {
        let when = when.clamp(at, until);
        let next = walk(v, when - at, top, held, yaw);
        part(at, when, v, next);
        (v, at) = (next, when);
        held = if down { held | key } else { held & !key };
    }
    v
}

/// How fast a run with the AK-47 is at each millisecond up to `until`, as a
/// share of its top speed, for showing what a stop is: the key goes up at
/// `release` and the opposite one down at `press`, until the player stands.
/// And the first millisecond that is slow enough to shoot straight.
pub fn run_out(release: f64, press: f64, until: usize) -> (Vec<f32>, Option<usize>) {
    let top = f64::from(weapons::max_speed("ak47"));
    let mut v = [0.0, top];
    let speeds = (0..=until).map(|ms| {
        let share = v[1] / top;
        let now = ms as f64;
        let held = if now < release { button::LEFT } else { 0 } | if now >= press { button::RIGHT } else { 0 };
        v = walk(v, 1.0 / MS, top, held, 0.0);
        v[1] = v[1].max(0.0);
        share as f32
    });
    let speeds: Vec<f32> = speeds.collect();
    let slow = speeds.iter().position(|s| f64::from(*s) <= weapons::ACCURATE_SHARE);
    (speeds, slow)
}

/// The game's walking for `dt` ticks: friction, then acceleration towards the held keys.
fn walk([x, y]: [f64; 2], dt: f64, top: f64, held: u64, yaw: f64) -> [f64; 2] {
    let speed = x.hypot(y);
    let kept = if speed > 0.0 { (speed - speed.max(80.0) * 5.2 * dt / RATE).max(0.0) / speed } else { 0.0 };
    let (x, y) = (x * kept, y * kept);
    let axis = |plus: u64, minus: u64| f64::from(u8::from(held & plus != 0)) - f64::from(u8::from(held & minus != 0));
    let (forward, left) = (axis(button::FORWARD, button::BACK), axis(button::LEFT, button::RIGHT));
    let n = forward.hypot(left);
    if n == 0.0 {
        return [x, y];
    }
    let (sin, cos) = yaw.to_radians().sin_cos();
    let (wx, wy) = ((forward * cos - left * sin) / n, (forward * sin + left * cos) / n);
    let gain = (top - (x * wx + y * wy)).max(0.0).min(5.5 * dt / RATE * top);
    [x + gain * wx, y + gain * wy]
}

/// Someone who runs sideways with the AK-47 outside a match, by the game's own walking, so
/// that their stops are read as those of a match are. Times are in ticks from
/// the start.
#[derive(Debug, Clone)]
pub struct Walker {
    top: f64,
    /// Every tick up to the one under way, after [`STOOD`] in which nothing happened.
    ticks: Vec<Walked>,
}

/// One tick of it: how it began, and what was pressed and let go in it.
#[derive(Debug, Clone, Default)]
struct Walked {
    velocity: [f64; 2],
    left: f64,
    held: u64,
    steps: Vec<Step>,
}

/// As many ticks as are looked at before a shot.
const STOOD: usize = BEFORE as usize + 1;

impl Walked {
    /// The velocity and how far left the player is, `until` into the tick.
    fn play(&self, until: f64, top: f64) -> ([f64; 2], f64) {
        let mut left = self.left;
        let changes = self.steps.iter().filter(|s| s.button & MOVES != 0).map(|s| (f64::from(s.when), s.button, s.pressed));
        let v = walk_through(self.velocity, self.held, changes, until, top, 0.0, |at, when, v, next| {
            left += (v[1] + next[1]) / 2.0 * (when - at) / RATE;
        });
        (v, left)
    }

    fn held_after(&self) -> u64 {
        let moves = self.steps.iter().filter(|s| s.button & MOVES != 0);
        moves.fold(self.held, |held, s| if s.pressed { held | s.button } else { held & !s.button })
    }
}

impl Default for Walker {
    fn default() -> Self {
        Walker { top: weapons::max_speed("ak47").into(), ticks: vec![Walked::default(); STOOD + 1] }
    }
}

impl Walker {
    /// How long after a shot [`read`](Self::read) needs to know of, in ticks.
    pub const SETTLED: f64 = AFTER as f64 + 2.0;

    /// Walk on to `at`.
    pub fn advance(&mut self, at: f64) {
        while self.ticks.len() <= STOOD + at as usize {
            let last = self.ticks.last().expect("it begins with some");
            let (velocity, left) = last.play(1.0, self.top);
            self.ticks.push(Walked { velocity, left, held: last.held_after(), steps: Vec::new() });
        }
    }

    /// A key or the trigger ([`button`]) goes down or up, no earlier than what was before.
    pub fn step(&mut self, at: f64, button: u64, pressed: bool) {
        self.advance(at);
        let last = self.ticks.last_mut().expect("it begins with some");
        last.steps.push(Step { button, pressed, when: at.fract() as f32, ..Default::default() });
    }

    /// Whether this movement key is down.
    pub fn holds(&self, key: u64) -> bool {
        self.ticks.last().is_some_and(|t| t.held_after() & key != 0)
    }

    /// How far left of the start the player is at `at`, in game units, and how
    /// fast, as a share of the gun's top speed. Not before the last tick.
    pub fn at(&self, at: f64) -> (f64, f64) {
        let last = self.ticks.last().expect("it begins with some");
        let (v, left) = last.play((STOOD as f64 + at - (self.ticks.len() - 1) as f64).clamp(0.0, 1.0), self.top);
        (left, v[0].hypot(v[1]) / self.top)
    }

    /// The shot of the trigger at `at`, once the player walked [`SETTLED`](Self::SETTLED)
    /// further. `None` without a run before it.
    pub fn read(&self, at: f64) -> Option<Event> {
        let from = at as usize;
        let motion = |t: &Walked| Motion { velocity: t.velocity.map(|v| v as f32), free: true, scoped: false };
        let ticks = self.ticks.iter().enumerate().skip(from).take(STOOD + AFTER as usize + 1);
        let ticks = ticks.map(|(i, t)| Tick { number: i as i32, held: t.held_after(), yaw: 0.0, steps: &t.steps, start: Some(motion(t)) });
        event(&ticks.collect::<Vec<_>>(), from as i32, self.top)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const TOP: f64 = 215.0;

    fn step(button: u64, pressed: bool, when: f32) -> Step {
        Step { button, pressed, when, ..Default::default() }
    }

    /// 50 ticks of somebody who looks along x and runs left with an AK-47
    /// until the steps, moved by the game's walking. The shot's tick is 33.
    fn play(steps: &[(usize, Step)], check: impl Fn(&mut Vec<Tick>)) -> Option<Event> {
        let by_tick: Vec<Vec<Step>> = (0..50).map(|i| steps.iter().filter(|s| s.0 == i).map(|s| s.1).collect()).collect();
        let (mut v, mut held) = ([0.0, TOP], button::LEFT);
        let mut ticks = Vec::new();
        for (i, steps) in by_tick.iter().enumerate() {
            let start = Motion { velocity: v.map(|v| v as f32), free: true, scoped: false };
            let own = steps.iter().filter(|s| s.button & MOVES != 0).map(|s| (f64::from(s.when), s.button, s.pressed));
            v = walk_tick(v, held, own, 1.0, TOP, 0.0).0;
            for s in steps.iter().filter(|s| s.button & MOVES != 0) {
                held = if s.pressed { held | s.button } else { held & !s.button };
            }
            ticks.push(Tick { number: i as i32, held, yaw: 0.0, steps, start: Some(start) });
        }
        check(&mut ticks);
        event(&ticks, 1033, TOP)
    }

    fn close(a: Option<f32>, b: f32) {
        assert!((a.unwrap() - b).abs() < 0.05, "{a:?} isn't {b}");
    }

    #[test]
    fn times_a_counter_strafe_within_the_tick() {
        let steps = [
            (25, step(button::LEFT, false, 0.25)),
            (25, step(button::RIGHT, true, 0.75)),
            (32, step(button::RIGHT, false, 0.5)),
            (33, step(button::ATTACK, true, 0.5)),
        ];
        let e = play(&steps, |_| {}).unwrap();
        let stop = e.stop.unwrap();
        assert_eq!((e.tick, e.when, stop.key), (1033, 0.5, button::LEFT));
        close(stop.gap, 0.5 * 15.625);
        close(stop.held, 6.75 * 15.625);
        close(Some(stop.began), 8.25 * 15.625);
        // Friction takes 8% a tick and the opposite key 18.5: five ticks from 215 to 73.
        let to_stop = stop.began - stop.wait.unwrap();
        assert!((70.0..82.0).contains(&to_stop), "{to_stop}");
        assert!(e.speed < 0.34);
        let s = Sums::of(&[e]);
        assert_eq!(s, Sums { shots: 1, fast: 0, prompt: 1, waits: 1, wait_ms: stop.wait.unwrap().into(), counters: 1, late: 1 });
    }

    #[test]
    fn overlapping_keys_are_a_negative_gap_and_an_early_shot_a_negative_wait() {
        let steps =
            [(30, step(button::RIGHT, true, 0.5)), (31, step(button::LEFT, false, 0.5)), (33, step(button::ATTACK, true, 0.0))];
        let e = play(&steps, |_| {}).unwrap();
        let stop = e.stop.unwrap();
        close(stop.gap, -15.625);
        assert_eq!(stop.held, None);
        assert!(stop.wait.unwrap() < 0.0 && e.speed > 0.34);
        assert_eq!(Sums::of(&[e]), Sums { shots: 1, fast: 1, counters: 1, ..Default::default() });
    }

    #[test]
    fn a_practised_stop_is_read_like_one_of_a_match() {
        let mut walker = Walker::default();
        walker.step(3.4, button::LEFT, true);
        walker.advance(40.0);
        let (left, speed) = walker.at(40.0);
        assert!(speed > 0.9 && (60.0..120.0).contains(&left), "{left} {speed}");
        walker.step(40.25, button::LEFT, false);
        walker.step(40.75, button::RIGHT, true);
        walker.step(47.5, button::RIGHT, false);
        walker.step(48.5, button::ATTACK, true);
        assert!(!walker.holds(button::LEFT) && !walker.holds(button::RIGHT));
        walker.advance(48.5 + Walker::SETTLED);
        let e = walker.read(48.5).unwrap();
        let stop = e.stop.unwrap();
        assert_eq!((e.when, stop.key), (0.5, button::LEFT));
        close(stop.gap, 0.5 * 15.625);
        close(stop.held, 6.75 * 15.625);
        close(Some(stop.began), 8.25 * 15.625);
        assert!(!e.fast() && stop.wait.unwrap() > 0.0);
    }

    #[test]
    fn a_practised_shot_without_a_run_is_none() {
        let mut walker = Walker::default();
        walker.step(2.5, button::ATTACK, true);
        walker.advance(30.0);
        assert_eq!(walker.read(2.5), None);
        // On the run it is one without a stop.
        walker.step(30.0, button::RIGHT, true);
        walker.step(60.0, button::ATTACK, true);
        walker.advance(60.0 + Walker::SETTLED);
        let e = walker.read(60.0).unwrap();
        assert!(e.stop.is_none() && e.fast());
        assert!(walker.at(60.0 + Walker::SETTLED).0 < -100.0, "right is right");
    }

    #[test]
    fn a_shot_on_the_run_has_no_stop() {
        let e = play(&[(33, step(button::ATTACK, true, 0.5))], |_| {}).unwrap();
        assert_eq!(e.stop, None);
        assert!((e.speed - 1.0).abs() < 0.001);
    }

    #[test]
    fn a_key_pressed_before_its_tick_works_from_the_tick_on() {
        let steps = [(28, step(button::LEFT, false, -0.1)), (33, step(button::ATTACK, true, 0.5))];
        let e = play(&steps, |_| {}).unwrap();
        close(Some(e.stop.unwrap().began), 4.5 * 15.625);
    }

    #[test]
    fn leaves_out_what_the_keys_dont_explain() {
        let steps = [(28, step(button::LEFT, false, 0.5)), (33, step(button::ATTACK, true, 0.5))];
        assert!(play(&steps, |_| {}).is_some());
        assert!(play(&steps[..1], |_| {}).is_none(), "no trigger");
        assert!(play(&steps, |t| t[30].number += 1).is_none(), "a lost command");
        assert!(play(&steps, |t| t[30].held |= button::WALK).is_none(), "walking");
        assert!(play(&steps, |t| t[31].start.as_mut().unwrap().free = false).is_none(), "jumping, crouching or hit");
        assert!(play(&steps, |t| t[31].start = None).is_none(), "dead or unknown");
        let still = |t: &mut Vec<Tick>| t.iter_mut().for_each(|t| t.start.as_mut().unwrap().velocity = [0.0; 2]);
        assert!(play(&steps, still).is_none(), "no run");
    }
}
