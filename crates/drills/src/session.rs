//! One run of a drill: the mouse and the trigger go in, by the time they were
//! used, and what there is to draw comes out.
//!
//! A frame is [`Session::turn`], [`Session::press`] and [`Session::release`]
//! in the order they happened, then [`Session::advance`]. Times are in seconds
//! from the start of the run.

use cs2_analysis::hand::flicks::{self, FAR, LOW, NEAR};
use cs2_analysis::hand::sprays::{self, MAX_BULLETS, MIN_BULLETS, REST_SECONDS};

use crate::view::{Point, View};
use crate::{Drill, Outcome, Setup};

/// The player's eyes: a standing one's, as high as the head of an enemy who stands.
pub const EYE: Point = [0.0, 0.0, 64.0];
/// How high the eyes of an enemy who crouches are.
const CROUCHED: f64 = 46.0;
/// How large a head is: a little over a quarter of a player's 32 units across.
pub const HEAD_RADIUS: f64 = 4.5;
/// Half the width of a body, for the bullets of a spray.
pub const BODY: f64 = 8.0;
/// How many sprays a run has, and how long one with heads takes.
pub const SPRAYS: u32 = 10;
const SECONDS: f64 = 60.0;
/// How often a head of [`Drill::Fixes`] is hit.
const HITS: u32 = 3;
/// How far away the target of a spray is, and the heads of small fixes, in game units.
const SPRAYED: f64 = 600.0;
const FIXED: f64 = 600.0;
/// The same for flicks, from the nearest to the farthest.
const FLICKED: std::ops::Range<f64> = 450.0..1200.0;
/// How far to the sides they are, in degrees: nobody has to turn around.
const SIDE: f64 = 45.0;
/// How far a small fix goes, in degrees, and how far from the middle.
const FIX: std::ops::Range<f64> = 1.0..4.0;
const FIX_SIDE: f64 = 10.0;
const FIX_UP: f64 = 5.0;
/// The lengths of flicks without any of the player's own.
const FLICK: std::ops::Range<f64> = 4.0..18.0;
/// The game's ticks a second, which flicks are read by, and how many after
/// the shot are needed.
const TICKS: f64 = 64.0;
const AFTER: f64 = 2.5;
/// How long views are kept, in seconds: more than a flick is read over.
const KEPT: f64 = 2.0;
/// A press comes just before the frame's end, so that the view it was made
/// with stays apart from the frame's last.
const TINY: f64 = 1e-6;

/// Something to shoot at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Figure {
    pub head: Point,
    /// With a body under the head.
    pub body: bool,
    /// How many hits are left.
    pub left: u32,
}

/// Where a bullet landed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    /// Where it was flying, from [`EYE`].
    pub towards: View,
    pub hit: bool,
}

/// A spray under way.
struct Spray {
    pressed: f64,
    /// The view at each bullet so far.
    views: Vec<View>,
}

pub struct Session {
    setup: Setup,
    recoil: [[f32; 2]; MAX_BULLETS],
    view: View,
    now: f64,
    /// The view by time.
    views: Vec<(f64, [f64; 2])>,
    figure: Figure,
    /// Whether the figure was shot at.
    tried: bool,
    marks: Vec<Mark>,
    spray: Option<Spray>,
    /// From when on the gun is at rest.
    rested: f64,
    last: Option<sprays::Sums>,
    note: Option<&'static str>,
    /// First shots whose flicks aren't read yet: when, and the pitch of the head.
    pending: Vec<(f64, f64)>,
    outcome: Outcome,
    random: Random,
    changes: u32,
}

impl Session {
    pub fn new(setup: Setup, seed: u64) -> Session {
        let gun = if sprays::recoil(&setup.gun).is_some() { setup.gun.clone() } else { crate::GUNS[0].into() };
        let recoil = sprays::recoil(&gun).expect("one of the guns with a known recoil");
        let outcome = Outcome::new(setup.drill, (setup.drill == Drill::Spray).then_some(gun.clone()), setup.sensitivity);
        let figure = Figure {
            head: [SPRAYED, 0.0, EYE[2]],
            body: setup.drill != Drill::Fixes,
            left: if setup.drill == Drill::Fixes { HITS } else { 1 },
        };
        let mut session = Session {
            setup: Setup { gun, ..setup },
            recoil,
            view: View::default(),
            now: 0.0,
            views: vec![(0.0, [0.0; 2])],
            figure,
            tried: false,
            marks: Vec::new(),
            spray: None,
            rested: 0.0,
            last: None,
            note: None,
            pending: Vec::new(),
            outcome,
            random: Random(seed | 1),
            changes: 0,
        };
        if session.setup.drill != Drill::Spray {
            // Not where the player looks already.
            session.next();
        }
        session
    }

    pub fn view(&self) -> View {
        self.view
    }

    pub fn figure(&self) -> Figure {
        self.figure
    }

    /// Where bullets landed: those of the last spray, or the last shot at a head.
    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    /// Where the bullets of the last spray would have landed without a pull,
    /// from the first one on.
    pub fn unpulled(&self) -> Vec<View> {
        let Some(first) = self.marks.first().filter(|_| self.setup.drill == Drill::Spray) else { return Vec::new() };
        let [up, left] = self.recoil[0].map(f64::from);
        let from = View { yaw: first.towards.yaw - left, pitch: first.towards.pitch - up };
        self.recoil[..self.marks.len()].iter().map(|r| View { yaw: from.yaw + f64::from(r[1]), pitch: from.pitch + f64::from(r[0]) }).collect()
    }

    /// The bullet of the last spray that landed furthest from the first one:
    /// its number, and how far left of and below it, in degrees.
    pub fn furthest(&self) -> Option<(usize, [f64; 2])> {
        let first = self.marks.first()?.towards;
        let off = self.marks.iter().map(|m| m.towards.off(first)).enumerate().skip(1);
        off.max_by(|(_, a), (_, b)| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1]))).map(|(i, off)| (i + 1, off))
    }

    /// Goes up whenever there is something else to draw.
    pub fn changes(&self) -> u32 {
        self.changes
    }

    pub fn outcome(&self) -> &Outcome {
        &self.outcome
    }

    /// The last spray that counted.
    pub fn last_spray(&self) -> Option<&sprays::Sums> {
        self.last.as_ref()
    }

    /// Something the player should know right now.
    pub fn note(&self) -> Option<&'static str> {
        self.note
    }

    /// How far the recoil has pushed the gun off the view.
    pub fn kick(&self) -> [f64; 2] {
        let last = self.spray.as_ref().and_then(|s| s.views.len().checked_sub(1));
        last.map_or([0.0; 2], |i| self.recoil[i].map(f64::from))
    }

    /// What is left of the run: seconds, or sprays.
    pub fn left(&self) -> f64 {
        match self.setup.drill {
            Drill::Spray => f64::from(SPRAYS - self.outcome.sprays.sprays),
            _ => (SECONDS - self.now).max(0.0),
        }
    }

    pub fn over(&self) -> bool {
        match self.setup.drill {
            // The last one can be looked at for a moment.
            Drill::Spray => self.left() == 0.0 && self.now >= self.rested,
            _ => self.now >= SECONDS && self.pending.is_empty(),
        }
    }

    /// The mouse moved this many counts right and down.
    pub fn turn(&mut self, right: f64, down: f64) {
        self.view = self.view.turned(right, down, self.setup.sensitivity, self.setup.m_yaw);
    }

    /// The trigger was pulled in the frame that ends at `now`.
    pub fn press(&mut self, now: f64) {
        let at = self.see(now - TINY);
        match self.setup.drill {
            Drill::Spray => self.begin_spray(at),
            _ if at < SECONDS => self.shoot(at),
            _ => {}
        }
    }

    /// The trigger was let go in the frame that ends at `now`.
    pub fn release(&mut self, now: f64) {
        let at = self.see(now - TINY);
        self.fire_until(at);
        self.end_spray();
    }

    /// The frame ends.
    pub fn advance(&mut self, now: f64) {
        self.now = self.see(now);
        self.fire_until(self.now);
        let done = self.pending.iter().take_while(|p| self.now >= p.0 + AFTER / TICKS).count();
        for (shot, head) in self.pending.drain(..done).collect::<Vec<_>>() {
            let views: Vec<_> = self.views.iter().map(|v| (v.0 * TICKS, v.1)).collect();
            if let Some(flick) = flicks::practised(&views, shot * TICKS, head) {
                self.outcome.flicks += 1;
                self.outcome.low += u32::from(flick.below > LOW);
            }
        }
        let old = self.views.partition_point(|v| v.0 < self.now - KEPT);
        // One from before stays, to have a view at every moment since.
        self.views.drain(..old.saturating_sub(1));
    }

    /// Keep the view as it is at `at`, or at the last time if that is later.
    fn see(&mut self, at: f64) -> f64 {
        let at = at.max(self.views.last().map_or(0.0, |v| v.0));
        self.views.push((at, [self.view.yaw, self.view.pitch]));
        at
    }

    fn begin_spray(&mut self, at: f64) {
        if self.spray.is_some() || self.left() == 0.0 {
            return;
        }
        if at < self.rested {
            self.note = Some("Wait a moment: the recoil isn't back at its start");
            return;
        }
        self.marks.clear();
        self.note = None;
        self.spray = Some(Spray { pressed: at, views: Vec::new() });
        self.fire_until(at);
    }

    /// Fire the bullets of the spray that are due by `at`, each with the view at its own time.
    fn fire_until(&mut self, at: f64) {
        let Some(spray) = &mut self.spray else { return };
        let cycle = sprays::cycle(&self.setup.gun);
        while spray.views.len() < MAX_BULLETS {
            let bullet = spray.views.len();
            let due = spray.pressed + bullet as f64 * cycle;
            if due > at {
                return;
            }
            let [yaw, pitch] = flicks::between(&self.views, due);
            spray.views.push(View { yaw, pitch });
            let [up, left] = self.recoil[bullet].map(f64::from);
            let towards = View { yaw: yaw + left, pitch: pitch + up };
            self.marks.push(Mark { towards, hit: self.figure.is_hit(towards) });
            self.rested = due + f64::from(REST_SECONDS);
            self.changes += 1;
        }
        self.end_spray();
    }

    fn end_spray(&mut self) {
        let Some(spray) = self.spray.take() else { return };
        self.changes += 1;
        if spray.views.len() < MIN_BULLETS {
            self.note = Some("Too short to count: hold the trigger for ten bullets");
            return;
        }
        let heights: Vec<f32> = spray.views.iter().zip(self.recoil).map(|(v, r)| -(v.pitch as f32 + r[0])).collect();
        let sums = sprays::Sums::of_heights(&heights);
        self.outcome.sprays += sums;
        self.outcome.shots += self.marks.len() as u32;
        self.outcome.hits += self.marks.iter().filter(|m| m.hit).count() as u32;
        self.last = Some(sums);
    }

    /// One shot at a head. The gun has no recoil here: it is about the aim.
    fn shoot(&mut self, at: f64) {
        let head = View::towards(EYE, self.figure.head);
        let [left, below] = self.view.off(head);
        let off = left.hypot(below);
        let hit = off <= self.figure.size();
        self.outcome.shots += 1;
        self.outcome.hits += u32::from(hit);
        self.marks = vec![Mark { towards: self.view, hit }];
        self.changes += 1;
        // As in a match: a shot further away wasn't meant for them.
        if !self.tried && off < NEAR {
            self.tried = true;
            self.outcome.firsts += 1;
            self.outcome.miss += off.min(f64::from(FAR));
            if self.setup.drill == Drill::Flicks {
                self.pending.push((at, head.pitch));
            }
        }
        if hit {
            self.figure.left -= 1;
            if self.figure.left == 0 {
                self.outcome.cleared += 1;
                self.next();
            }
        }
    }

    /// The next head: as far from this one as the drill goes.
    fn next(&mut self) {
        let from = View::towards(EYE, self.figure.head);
        self.figure = if self.setup.drill == Drill::Fixes { self.fix_from(from) } else { self.flick_from(from) };
        self.tried = false;
        self.changes += 1;
    }

    fn fix_from(&mut self, from: View) -> Figure {
        let to = loop {
            let (size, way) = (self.random.within(FIX), self.random.within(0.0..360.0).to_radians());
            let to = View { yaw: from.yaw + size * way.cos(), pitch: from.pitch + size * way.sin() };
            if to.yaw.abs() <= FIX_SIDE && to.pitch.abs() <= FIX_UP {
                break to;
            }
        };
        let ahead = to.forward();
        Figure { head: [0, 1, 2].map(|k| EYE[k] + ahead[k] * FIXED), body: false, left: HITS }
    }

    fn flick_from(&mut self, from: View) -> Figure {
        let own: Vec<f64> = self.setup.sizes.iter().map(|&s| f64::from(s)).filter(|s| flicks::SIZES.contains(s)).collect();
        let size = match own.len() {
            0 => self.random.within(FLICK),
            n => own[self.random.below(n)],
        };
        let side = if self.random.below(2) == 0 { size } else { -size };
        let yaw = if (from.yaw + side).abs() <= SIDE { from.yaw + side } else { from.yaw - side };
        let distance = self.random.within(FLICKED);
        // One in four crouches.
        let up = if self.random.below(4) == 0 { CROUCHED } else { EYE[2] };
        let (sin, cos) = yaw.to_radians().sin_cos();
        Figure { head: [distance * cos, distance * sin, up], body: true, left: 1 }
    }
}

impl Figure {
    /// How far its head reaches from the middle, in degrees as seen from [`EYE`].
    pub fn size(&self) -> f64 {
        let away = (0..3).map(|k| (self.head[k] - EYE[k]).powi(2)).sum::<f64>().sqrt();
        (HEAD_RADIUS / away).asin().to_degrees()
    }

    /// Whether a bullet that flies this way hits it, head or body.
    fn is_hit(&self, towards: View) -> bool {
        let [left, below] = towards.off(View::towards(EYE, self.head));
        if left.hypot(below) <= self.size() {
            return true;
        }
        let ahead = self.head[0].hypot(self.head[1]);
        let feet = View::towards(EYE, [ahead, 0.0, 0.0]).pitch;
        let level = View::towards(EYE, [ahead, 0.0, self.head[2]]).pitch;
        self.body && (level..=feet).contains(&towards.pitch) && left.abs() <= (BODY / ahead).atan().to_degrees()
    }
}

/// Numbers that look random, the same ones for the same seed (xorshift).
struct Random(u64);

impl Random {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        // The low bits alone aren't random enough.
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11
    }

    fn within(&mut self, range: std::ops::Range<f64>) -> f64 {
        range.start + (range.end - range.start) * self.next() as f64 / (1u64 << 53) as f64
    }

    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRAME: f64 = 1.0 / 144.0;

    /// A session at sensitivity 1, where [`look`] can put the view anywhere.
    fn session(drill: Drill) -> Session {
        Session::new(Setup { drill, ..Default::default() }, 7)
    }

    fn look(s: &mut Session, to: View) {
        let v = s.view();
        s.turn((v.yaw - to.yaw) / 0.022, (to.pitch - v.pitch) / 0.022);
    }

    /// Frames until `until`, with the view that `way` gives at each one's end.
    fn play(s: &mut Session, now: &mut f64, until: f64, way: impl Fn(f64) -> View) {
        while *now < until {
            *now += FRAME;
            look(s, way(*now));
            s.advance(*now);
        }
    }

    /// Where the view has to be `since` seconds into a spray to cancel the recoil.
    fn against(since: f64) -> View {
        let recoil = sprays::recoil("ak47").unwrap().map(|r| r.map(f64::from));
        let at = (since / 0.1).clamp(0.0, 9.0);
        let (i, part) = (at as usize, at.fract());
        let to = recoil[(i + 1).min(9)];
        let r = [0, 1].map(|k| recoil[i][k] + (to[k] - recoil[i][k]) * part);
        View { pitch: -r[0], yaw: -r[1] }
    }

    #[test]
    fn a_spray_that_follows_the_recoil_is_even() {
        let mut s = session(Drill::Spray);
        let mut now = 0.1;
        s.advance(now);
        s.press(now);
        let start = now;
        play(&mut s, &mut now, start + 0.95, |t| against(t - start));
        let sums = *s.last_spray().expect("it counted");
        // Between frames the view is on a line, so what is left is next to nothing.
        assert_eq!((sums.sprays, sums.steps), (1, 9));
        assert!(sums.uneven().unwrap() < 0.03, "{sums:?}");
        assert!(s.marks().iter().all(|m| m.hit && m.towards.pitch.abs() < 0.05), "{:?}", s.marks());
        assert_eq!((s.outcome().shots, s.outcome().hits, s.left()), (10, 10, 9.0));
    }

    #[test]
    fn a_spray_without_a_pull_climbs_as_the_gun_does() {
        let mut s = session(Drill::Spray);
        let mut now = 0.0;
        s.press(now);
        play(&mut s, &mut now, 1.0, |_| View::default());
        let climb = s.last_spray().unwrap().climb().unwrap();
        assert!((climb - 9.53 / 9.0).abs() < 0.001, "{climb}");
        assert!(s.outcome().hits < 5);
        // Without a pull they land where that says, the last one up high.
        assert!(s.unpulled().iter().zip(s.marks()).all(|(u, m)| (u.yaw - m.towards.yaw).hypot(u.pitch - m.towards.pitch) < 1e-9));
        let (bullet, [_, below]) = s.furthest().unwrap();
        assert!(bullet >= 9 && below < -9.0, "{bullet} {below}");
    }

    #[test]
    fn a_short_spray_and_one_too_soon_don_t_count() {
        let mut s = session(Drill::Spray);
        let mut now = 0.0;
        s.press(now);
        play(&mut s, &mut now, 0.25, |_| View::default());
        s.release(now);
        assert_eq!((s.marks().len(), s.outcome().sprays.sprays, s.outcome().shots), (3, 0, 0));
        assert!(s.note().is_some());
        s.press(now);
        assert_eq!(s.marks().len(), 3, "the gun isn't at rest yet");
        play(&mut s, &mut now, 1.0, |_| View::default());
        s.press(now);
        assert_eq!((s.marks().len(), s.note()), (1, None));
    }

    #[test]
    fn ten_sprays_are_a_run() {
        let mut s = session(Drill::Spray);
        let mut now = 0.0;
        for spray in 0..SPRAYS {
            assert!(!s.over());
            s.press(now);
            play(&mut s, &mut now, 2.0 * f64::from(spray + 1), |_| View::default());
        }
        assert!(s.over());
        assert_eq!((s.outcome().sprays.sprays, s.outcome().shots), (10, 100));
    }

    #[test]
    fn a_head_takes_three_hits_and_the_next_is_close() {
        let mut s = session(Drill::Fixes);
        let mut now = 0.0;
        for cleared in 1..=50 {
            let head = View::towards(EYE, s.figure().head);
            let away = s.view().off(head);
            if cleared > 1 {
                assert!((0.99..4.01).contains(&away[0].hypot(away[1])), "{away:?}");
            }
            assert!(head.yaw.abs() < 10.1 && head.pitch.abs() < 5.1);
            look(&mut s, head);
            for _ in 0..3 {
                now += FRAME;
                s.press(now);
                s.advance(now);
            }
            assert_eq!(s.outcome().cleared, cleared);
        }
        let run = s.outcome();
        assert_eq!((run.shots, run.hits, run.firsts), (150, 150, 50));
        assert!(run.miss < 1e-6);
    }

    #[test]
    fn only_the_first_shot_at_a_head_is_measured() {
        let mut s = session(Drill::Fixes);
        let head = View::towards(EYE, s.figure().head);
        for (i, below) in [20.0, 1.0, 0.5].into_iter().enumerate() {
            look(&mut s, View { pitch: head.pitch + below, ..head });
            s.press(FRAME * (i + 1) as f64);
        }
        // The one 20 degrees off wasn't meant for it.
        assert_eq!((s.outcome().shots, s.outcome().hits, s.outcome().firsts), (3, 0, 1));
        assert!((s.outcome().miss - 1.0).abs() < 1e-9);
    }

    #[test]
    fn flicks_that_stop_under_the_head_are_low() {
        // Each time: a rest, a flick of 0.1 seconds to `below` the head, another
        // rest, then slowly up to it, and the shot.
        let run = |below: f64| {
            let mut s = session(Drill::Flicks);
            let mut now = 0.0;
            for _ in 0..12 {
                let (from, head, start) = (s.view(), View::towards(EYE, s.figure().head), now);
                play(&mut s, &mut now, start + 0.8, |t| {
                    let (flick, up) = (((t - start - 0.35) / 0.1).clamp(0.0, 1.0), ((t - start - 0.55) / 0.2).clamp(0.0, 1.0));
                    let short = head.pitch + below * (1.0 - up);
                    View { yaw: from.yaw + (head.yaw - from.yaw) * flick, pitch: from.pitch + (short - from.pitch) * flick }
                });
                s.press(now);
            }
            let rest = s.view();
            play(&mut s, &mut now, 11.0, |_| rest);
            s.outcome().clone()
        };
        let low = run(1.6);
        assert_eq!((low.cleared, low.firsts, low.flicks, low.low), (12, 12, 12, 12));
        assert_eq!(run(0.2).low, 0);
    }

    #[test]
    fn flicks_are_the_player_s_own_lengths() {
        let mut s = Session::new(Setup { drill: Drill::Flicks, sizes: vec![6.0, 90.0], ..Default::default() }, 3);
        for i in 1..40 {
            let head = View::towards(EYE, s.figure().head);
            let from = s.view();
            assert!(((head.yaw - from.yaw).abs() - 6.0).abs() < 1e-6 && head.yaw.abs() <= SIDE, "{head:?} from {from:?}");
            look(&mut s, head);
            s.press(f64::from(i));
        }
    }

    #[test]
    fn a_minute_is_a_run() {
        let mut s = session(Drill::Flicks);
        s.advance(59.9);
        assert!(!s.over() && s.left() > 0.0);
        s.advance(60.0);
        assert!(s.over());
        s.press(60.1);
        assert_eq!(s.outcome().shots, 0);
    }
}
