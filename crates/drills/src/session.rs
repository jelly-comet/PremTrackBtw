//! One run of a drill: the mouse and the trigger go in, by the time they were
//! used, and what there is to draw comes out.
//!
//! A frame is [`Session::turn`], [`Session::press`] and [`Session::release`]
//! in the order they happened, then [`Session::advance`]. Times are in seconds
//! from the start of the run.

use cs2_analysis::hand::flicks::{self, FAR, LOW, NEAR};
use cs2_analysis::hand::keys::{self, Event, RATE, Walker};
use cs2_analysis::hand::sprays::{self, MAX_BULLETS, REST_SECONDS};
use cs2_analysis::inputs::button;
use cs2_analysis::weapons::ACCURATE_SHARE;

use crate::finder::{self, REST, ROUND, ROUNDS, Round};
use crate::runner::Runner;
use crate::view::{Point, View};
use crate::{Drill, Outcome, Setup, away, peek};

/// The player's eyes: a standing one's, as high as the head of an enemy who stands.
pub const EYE: Point = [0.0, 0.0, 64.0];
/// How high the eyes of an enemy who crouches are.
const CROUCHED: f64 = 46.0;
/// How large a head is: a little over a quarter of a player's 32 units across.
pub const HEAD_RADIUS: f64 = 4.5;
/// How large the target of a spray is, from its middle in degrees: as on the
/// Recoil Master map.
pub const TARGET: f64 = 1.6;
/// How much of the recoil the picture moves by (`view_recoil_tracking`), and
/// how soon it settles after a spray, in seconds: to a third in this time.
const CLIMB: f64 = 0.45;
const SETTLES: f64 = 0.12;
/// How many sprays a run has.
pub const SPRAYS: u32 = 10;
/// How often a head of [`Drill::Fixes`] is hit.
const HITS: u32 = 3;
/// How far away the target of a spray is, and heads without a body, in game units.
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
/// How many heads there are in [`Drill::Many`], how far to the sides and up,
/// and how far apart at least, in degrees.
const MANY: usize = 6;
const MANY_SIDE: f64 = 9.0;
const MANY_UP: f64 = 4.0;
const APART: f64 = 1.5;
/// How far away someone to track is, how long each of them, in seconds, and
/// how much of that is to find them.
const TRACKED: std::ops::Range<f64> = 400.0..800.0;
const EACH: f64 = 10.0;
const FOUND: f64 = 0.6;
/// Before a peek, and how long it goes on once in sight, in seconds.
const WAIT: std::ops::Range<f64> = 1.0..2.8;
const OUT: std::ops::Range<f64> = 0.3..0.7;
/// How far behind the wall's edge they begin, in game units, and the seconds to there.
const BEFORE: f64 = 60.0;
const TO_EDGE: f64 = 0.42;
/// The lengths of flicks without any of the player's own.
const FLICK: std::ops::Range<f64> = 4.0..18.0;
/// How many ticks after its shot are needed to read a flick.
const AFTER: f64 = 2.5;
/// How far away bullet holes are drawn, in game units: in front of any figure.
const HOLES: f64 = 150.0;
/// How long views are kept, in seconds: more than a flick is read over.
const KEPT: f64 = 2.0;
/// A press comes just before the frame's end, so that the view it was made
/// with stays apart from the frame's last.
const TINY: f64 = 1e-6;

/// Something to shoot at.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Figure {
    pub head: Point,
    pub kind: Kind,
    /// How many hits are left.
    pub left: u32,
}

/// What there is to shoot at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// A round target.
    Target,
    /// A head by itself.
    Head,
    /// A head with a body under it.
    Player,
}

/// Where a bullet landed.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Mark {
    /// Where it was flying, from the player's eyes.
    pub towards: View,
    pub hit: bool,
    /// Where its hole is drawn.
    pub at: Point,
}

/// A spray under way.
struct Spray {
    pressed: f64,
    /// The view at each bullet so far.
    views: Vec<View>,
}

pub struct Session {
    setup: Setup,
    /// How far each bullet of the magazine flies off the view.
    recoil: Vec<[f32; 2]>,
    view: View,
    now: f64,
    /// The view by time.
    views: Vec<(f64, [f64; 2])>,
    figure: Figure,
    /// How many bullets hit, those of a spray that is going on included.
    landed: u32,
    /// The other heads of [`Drill::Many`].
    others: Vec<Figure>,
    /// What moves the figure, if it moves.
    runner: Option<Runner>,
    /// When it came into sight in [`Drill::Angles`].
    sighted: Option<f64>,
    /// The milliseconds to the last hit there.
    last_hit: Option<f64>,
    /// The side of the wall the figure shows at: 1 for left, -1 for right, and 0 without a wall.
    side: f64,
    /// Whether the figure was shot at.
    tried: bool,
    marks: Vec<Mark>,
    spray: Option<Spray>,
    /// When the last spray ended, and how far the recoil had pushed by then.
    pushed: (f64, [f64; 2]),
    /// From when on the gun is at rest.
    rested: f64,
    last: Option<sprays::Sums>,
    note: Option<&'static str>,
    /// First shots whose flicks aren't read yet: when, and the pitch of the head.
    pending: Vec<(f64, f64)>,
    /// How much faster the view turns than with the player's own sensitivity, in each round of [`Drill::Finder`].
    factors: Vec<f64>,
    /// When the figure came.
    came: f64,
    /// Hits in this round so far.
    round_hits: u32,
    walker: Walker,
    /// First shots whose stops aren't read yet, in ticks.
    stops: Vec<f64>,
    last_stop: Option<Event>,
    /// How many frames there were, each of which times the keys.
    frames: u32,
    outcome: Outcome,
    random: Random,
    changes: u32,
}

impl Session {
    pub fn new(setup: Setup, seed: u64) -> Session {
        let gun = if sprays::magazine(&setup.gun).is_some() { setup.gun.clone() } else { crate::GUNS[0].into() };
        let recoil = sprays::magazine(&gun).expect("one of the guns with a known recoil");
        let outcome = Outcome::new(setup.drill, setup.drill.sprays().then_some(gun.clone()), setup.sensitivity);
        // The target of a spray. The other drills begin with the next one, which
        // isn't where the player looks already.
        let figure = Figure { head: [SPRAYED, 0.0, EYE[2]], kind: Kind::Target, left: 1 };
        let mut random = Random::new(seed);
        let factors = if setup.drill == Drill::Finder { finder::factors(&mut random) } else { Vec::new() };
        let mut session = Session {
            setup: Setup { gun, ..setup },
            recoil,
            view: View::default(),
            now: 0.0,
            views: vec![(0.0, [0.0; 2])],
            figure,
            landed: 0,
            others: Vec::new(),
            runner: None,
            sighted: None,
            last_hit: None,
            side: 0.0,
            tried: false,
            marks: Vec::new(),
            spray: None,
            pushed: (0.0, [0.0; 2]),
            rested: 0.0,
            last: None,
            note: None,
            pending: Vec::new(),
            factors,
            came: 0.0,
            round_hits: 0,
            walker: Walker::default(),
            stops: Vec::new(),
            last_stop: None,
            frames: 0,
            outcome,
            random,
            changes: 0,
        };
        session.next();
        while session.setup.drill == Drill::Many && session.others.len() < MANY - 1 {
            session.others.push(session.figure);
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

    /// The player's eyes. They only move in [`Drill::Strafes`].
    pub fn eye(&self) -> Point {
        [EYE[0], self.walker.at(self.now * RATE).0, EYE[2]]
    }

    /// The edge of the wall to look at, where the figure shows: 1 for left, -1
    /// for right, and 0 without a wall.
    pub fn side(&self) -> f64 {
        self.side
    }

    /// How fast the player runs, as a share of the gun's top speed, where they do.
    pub fn speed(&self) -> Option<f64> {
        self.setup.drill.runs().then(|| self.walker.at(self.now * RATE).1)
    }

    /// How the last first shot at someone went, a moment after it.
    pub fn last_stop(&self) -> Option<&Event> {
        self.last_stop.as_ref()
    }

    /// The milliseconds between two frames, on average: keys are timed no finer.
    pub fn frame_ms(&self) -> f64 {
        1000.0 * self.now / f64::from(self.frames.max(1))
    }

    /// How many bullets hit so far, as they do.
    pub fn landed(&self) -> u32 {
        self.landed
    }

    /// Whether the crosshair is on the head to track, where there is one.
    pub fn on_head(&self) -> bool {
        self.setup.drill == Drill::Track && self.figure.is_hit(EYE, self.view)
    }

    /// The other figures there are.
    pub fn others(&self) -> &[Figure] {
        &self.others
    }

    /// The milliseconds the last hit in [`Drill::Angles`] took.
    pub fn last_hit(&self) -> Option<f64> {
        self.last_hit
    }

    /// Where bullets landed: those of the last spray, or the last shot at a head.
    pub fn marks(&self) -> &[Mark] {
        &self.marks
    }

    /// How to pull in a spray: where the crosshair has to be at each bullet, so
    /// that they all land where the first one does. It is the recoil turned
    /// over, less what the [`camera`](Self::camera) climbs by itself, from
    /// where the spray under way began, else from the middle of the target.
    /// Empty in the other drills, which have no recoil.
    pub fn guide(&self) -> Vec<View> {
        if !self.setup.drill.sprays() {
            return Vec::new();
        }
        let from = self.begun();
        self.recoil.iter().map(|r| pulled(from, r.map(f64::from))).collect()
    }

    /// Where the spray under way began, else the middle of the target.
    fn begun(&self) -> View {
        let begun = self.spray.as_ref().and_then(|s| s.views.first().copied());
        begun.unwrap_or(View::towards(EYE, self.figure.head))
    }

    /// Where on the [`guide`](Self::guide) the crosshair has to be right now.
    pub fn lead(&self) -> Option<View> {
        let first = self.recoil.first().filter(|_| self.setup.drill.sprays())?;
        let push = if self.spray.is_some() { self.push() } else { [0.0; 2] };
        Some(pulled(pulled(self.begun(), first.map(f64::from)), push))
    }

    /// Where the picture looks: the recoil moves it up, as in the game, though
    /// not as far as the bullets.
    pub fn camera(&self) -> View {
        pushed(self.view, self.push().map(|by| by * CLIMB))
    }

    /// How far up (negative) and left the recoil pushes a bullet right now, in
    /// degrees. It goes back once the spray is over.
    pub fn push(&self) -> [f64; 2] {
        let Some(spray) = &self.spray else {
            let (ended, push) = self.pushed;
            return push.map(|by| by * (-(self.now - ended).max(0.0) / SETTLES).exp());
        };
        let last = self.recoil.len() - 1;
        let bullet = ((self.now - spray.pressed) / sprays::cycle(&self.setup.gun)).clamp(0.0, last as f64);
        let from = self.recoil[bullet as usize].map(f64::from);
        let to = self.recoil[(bullet as usize + 1).min(last)].map(f64::from);
        [0, 1].map(|k| from[k] + (to[k] - from[k]) * bullet.fract())
    }

    pub fn is_spraying(&self) -> bool {
        self.spray.is_some()
    }

    /// The bullet of the last spray that landed furthest from the first one:
    /// its number, and how far left of and below it, in degrees.
    pub fn furthest(&self) -> Option<(usize, [f64; 2])> {
        let first = self.marks.first()?.towards;
        let off = self.marks.iter().map(|m| m.towards.off(first)).enumerate().skip(1);
        off.max_by(|(_, a), (_, b)| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1]))).map(|(i, off)| (i + 1, off))
    }

    /// Goes up whenever there is something else to draw. In a spray that is only
    /// its first bullet: from then on there are just more [`marks`](Self::marks).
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

    /// What is left of the run: seconds, or sprays.
    pub fn left(&self) -> f64 {
        match self.setup.drill {
            Drill::Spray => f64::from(SPRAYS - self.outcome.sprays.sprays),
            _ => (self.length() - self.now).max(0.0),
        }
    }

    /// How long the run is, in seconds.
    fn length(&self) -> f64 {
        self.setup.drill.seconds().unwrap_or(f64::INFINITY)
    }

    /// The round of [`Drill::Finder`], from 0.
    pub fn round(&self) -> usize {
        if self.setup.drill == Drill::Finder { ((self.now / (REST + ROUND)) as usize).min(ROUNDS - 1) } else { 0 }
    }

    /// Whether it is the rest before a round of it, with nobody to shoot at.
    pub fn resting(&self) -> bool {
        self.setup.drill == Drill::Finder && self.now % (REST + ROUND) < REST
    }

    pub fn over(&self) -> bool {
        match self.setup.drill {
            // The last one can be looked at for a moment.
            Drill::Spray => self.left() == 0.0 && self.now >= self.rested,
            _ => self.now >= self.length() && self.pending.is_empty() && self.stops.is_empty(),
        }
    }

    /// The mouse moved this many counts right and down.
    pub fn turn(&mut self, right: f64, down: f64) {
        let sensitivity = self.setup.sensitivity * self.factors.get(self.round()).unwrap_or(&1.0);
        self.view = self.view.turned(right, down, sensitivity, self.setup.m_yaw);
    }

    /// The trigger was pulled in the frame that ends at `now`.
    pub fn press(&mut self, now: f64) {
        let at = self.see(now - TINY);
        match self.setup.drill {
            Drill::Spray => self.begin_spray(at),
            Drill::Track => {}
            _ if at < self.length() && !self.resting() => self.shoot(at),
            _ => {}
        }
    }

    /// The trigger was let go in the frame that ends at `now`.
    pub fn release(&mut self, now: f64) {
        let at = self.see(now - TINY);
        self.fire_until(at);
        self.end_spray();
    }

    /// A key to run left or right ([`button`]) went down or up in the frame that ends at `now`.
    pub fn key(&mut self, now: f64, key: u64, down: bool) {
        if self.setup.drill.runs() && self.walker.holds(key) != down {
            let at = self.see(now - TINY);
            self.walker.step(at * RATE, key, down);
        }
    }

    /// The player's hands are off the mouse and the keys, such as for a pause.
    pub fn let_go(&mut self, now: f64) {
        self.release(now);
        self.key(now, button::LEFT, false);
        self.key(now, button::RIGHT, false);
    }

    /// The frame ends.
    pub fn advance(&mut self, now: f64) {
        let (before, last) = ((self.round(), self.resting()), self.now);
        self.now = self.see(now);
        self.frames += 1;
        if (self.round(), self.resting()) != before {
            self.changes += 1;
            self.marks.clear();
            (self.came, self.round_hits) = (self.now, 0);
        }
        self.fire_until(self.now);
        self.walker.advance(self.now * RATE);
        self.run(self.now);
        self.track(self.now - last);
        let done = self.stops.iter().take_while(|s| self.now * RATE >= *s + Walker::SETTLED).count();
        for shot in self.stops.drain(..done) {
            self.last_stop = self.walker.read(shot);
            match &self.last_stop {
                Some(event) => self.outcome.keys += keys::Sums::of(std::slice::from_ref(event)),
                None => self.note = Some("No stop to count: run out, stop and shoot in one go"),
            }
        }
        let done = self.pending.iter().take_while(|p| self.now >= p.0 + AFTER / RATE).count();
        for (shot, head) in self.pending.drain(..done) {
            let views: Vec<_> = self.views.iter().map(|v| (v.0 * RATE, v.1)).collect();
            if let Some(flick) = flicks::practised(&views, shot * RATE, head) {
                self.outcome.flicks += 1;
                self.outcome.low += u32::from(flick.below > LOW);
            }
        }
        let old = self.views.partition_point(|v| v.0 < self.now - KEPT);
        // One from before stays, to have a view at every moment since.
        self.views.drain(..old.saturating_sub(1));
    }

    /// Move the figure to where it is at `at`.
    fn run(&mut self, at: f64) {
        let Some(runner) = &mut self.runner else { return };
        self.figure.head[1] = runner.at(at);
        if self.setup.drill != Drill::Angles {
            return;
        }
        let hidden = !self.figure.shows();
        match self.sighted {
            None if !hidden && at < self.length() => {
                self.sighted = Some(at);
                self.outcome.peeks += 1;
            }
            // Gone again without a hit.
            Some(_) if hidden => self.next(),
            _ => {}
        }
    }

    /// Count how close the crosshair was over the last `seconds` of tracking.
    fn track(&mut self, seconds: f64) {
        if self.setup.drill != Drill::Track || self.now >= self.length() {
            return;
        }
        if self.now >= self.came + EACH {
            self.next();
            self.came = self.now;
        } else if self.now >= self.came + FOUND {
            let off = self.view.apart(View::towards(EYE, self.figure.head));
            self.outcome.aimed += seconds;
            self.outcome.off += off * seconds;
            self.outcome.on += if off <= self.figure.size(EYE) { seconds } else { 0.0 };
        }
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
        while spray.views.len() < self.recoil.len() {
            let bullet = spray.views.len();
            let due = spray.pressed + bullet as f64 * cycle;
            if due > at {
                return;
            }
            let [yaw, pitch] = flicks::between(&self.views, due);
            spray.views.push(View { yaw, pitch });
            let [up, left] = self.recoil[bullet].map(f64::from);
            let towards = View { yaw: yaw + left, pitch: pitch + up };
            let hit = self.figure.is_hit(EYE, towards);
            self.landed += u32::from(hit);
            self.marks.push(Mark { towards, hit, at: towards.along(EYE, HOLES) });
            self.rested = due + f64::from(REST_SECONDS);
            // The guide goes on from where the first one was fired.
            self.changes += u32::from(bullet == 0);
        }
        self.end_spray();
    }

    fn end_spray(&mut self) {
        let push = self.push();
        let Some(spray) = self.spray.take() else { return };
        self.pushed = (self.now, push);
        self.changes += 1;
        if spray.views.len() < self.recoil.len() {
            self.note = Some("Too short to count: hold the trigger until the magazine is empty");
            return;
        }
        // As on the Hand page, which follows sprays no further.
        let heights: Vec<f32> = spray.views.iter().zip(&self.recoil).take(MAX_BULLETS).map(|(v, r)| -(v.pitch as f32 + r[0])).collect();
        let sums = sprays::Sums::of_heights(&heights);
        self.outcome.sprays += sums;
        self.outcome.shots += self.marks.len() as u32;
        self.outcome.hits += self.marks.iter().filter(|m| m.hit).count() as u32;
        self.last = Some(sums);
    }

    /// One shot at a head. The gun has no recoil here: it is about the aim.
    fn shoot(&mut self, at: f64) {
        let (runs, walled) = (self.setup.drill.runs(), self.setup.drill.walled());
        self.run(at);
        self.pick_nearest();
        self.walker.advance(at * RATE);
        let (aside, speed) = self.walker.at(at * RATE);
        let eye = [EYE[0], aside, EYE[2]];
        let head = View::towards(eye, self.figure.head);
        let off = self.view.apart(head);
        let blocked = |towards| walled && peek::is_blocked(aside, towards);
        // On the run a bullet goes anywhere but where the crosshair is.
        let hit = off <= self.figure.size(eye) && !blocked(self.view) && !(runs && speed > ACCURATE_SHARE);
        self.outcome.shots += 1;
        self.outcome.hits += u32::from(hit);
        self.landed += u32::from(hit);
        let away = match walled {
            true if blocked(self.view) => peek::AHEAD - 12.0,
            true => self.figure.head[0] - 15.0,
            false => HOLES,
        };
        self.marks = vec![Mark { towards: self.view, hit, at: self.view.along(eye, away) }];
        self.changes += 1;
        // As in a match: a shot further away wasn't meant for them.
        if runs {
            if !self.tried && !blocked(head) {
                self.tried = true;
                self.note = None;
                self.walker.step(at * RATE, button::ATTACK, true);
                self.stops.push(at * RATE);
            }
        } else if !self.tried && off < NEAR {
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
                self.time_hit(at);
                if let Some(sighted) = self.sighted {
                    let ms = 1000.0 * (at - sighted);
                    self.outcome.hit_ms += ms;
                    self.last_hit = Some(ms);
                }
                self.next();
            }
        }
    }

    /// Of many heads, the shot is meant for the nearest.
    fn pick_nearest(&mut self) {
        let off = |f: &Figure| self.view.apart(View::towards(EYE, f.head));
        let nearest = (0..self.others.len()).min_by(|&a, &b| off(&self.others[a]).total_cmp(&off(&self.others[b])));
        if let Some(i) = nearest.filter(|&i| off(&self.others[i]) < off(&self.figure)) {
            std::mem::swap(&mut self.others[i], &mut self.figure);
        }
        // Each shot is the first at its head: there is no order.
        if self.setup.drill == Drill::Many {
            self.tried = false;
        }
    }

    /// Count how long the hit at `at` took, for the sensitivity of its round.
    fn time_hit(&mut self, at: f64) {
        if self.setup.drill == Drill::Finder {
            let round = self.round();
            while self.outcome.rounds.len() <= round {
                let factor = self.factors[self.outcome.rounds.len()];
                self.outcome.rounds.push(Round { sensitivity: self.setup.sensitivity * factor, ..Default::default() });
            }
            self.round_hits += 1;
            if self.round_hits > finder::FIRST {
                self.outcome.rounds[round].hit(at - self.came);
            }
        }
        self.came = at;
    }

    /// The next head: as far from this one as the drill goes.
    fn next(&mut self) {
        let from = View::towards(EYE, self.figure.head);
        (self.runner, self.sighted) = (None, None);
        self.figure = match self.setup.drill {
            Drill::Strafes => self.behind_wall(),
            Drill::Fixes => self.fix_from(from),
            Drill::Many => self.beside_others(),
            Drill::Angles => self.about_to_peek(),
            Drill::Moving => {
                let size = self.flick_size();
                let figure = self.flick_from(from, size);
                self.runner = Some(Runner::dodging(self.now, figure.head[1], &mut self.random));
                figure
            }
            Drill::Track => {
                let (distance, side) = (self.random.within(TRACKED), self.random.within(-0.2..0.2));
                self.runner = Some(Runner::dodging(self.now, side * distance, &mut self.random));
                Figure { head: [distance, side * distance, EYE[2]], kind: Kind::Player, left: 1 }
            }
            // There is only the one target.
            Drill::Spray => self.figure,
            Drill::Flicks => {
                let size = self.flick_size();
                self.flick_from(from, size)
            }
            // As many small ones as flicks.
            Drill::Finder => {
                let size = if self.random.below(2) == 0 { self.random.within(FIX) } else { self.flick_size() };
                self.flick_from(from, size)
            }
        };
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
        Figure { head: to.along(EYE, FIXED), kind: Kind::Head, left: HITS }
    }

    /// How long a flick to train is, in degrees.
    fn flick_size(&mut self) -> f64 {
        let own: Vec<f64> = self.setup.sizes.iter().map(|&s| f64::from(s)).filter(|s| flicks::SIZES.contains(s)).collect();
        match own.len() {
            0 => self.random.within(FLICK),
            n => own[self.random.below(n)],
        }
    }

    fn flick_from(&mut self, from: View, size: f64) -> Figure {
        let side = if self.random.below(2) == 0 { size } else { -size };
        let yaw = if (from.yaw + side).abs() <= SIDE { from.yaw + side } else { from.yaw - side };
        let distance = self.random.within(FLICKED);
        let up = self.height();
        let (sin, cos) = yaw.to_radians().sin_cos();
        Figure { head: [distance * cos, distance * sin, up], kind: Kind::Player, left: 1 }
    }

    /// Someone who shows once the player ran out on the other side of the wall.
    fn behind_wall(&mut self) -> Figure {
        let from = self.eye()[1];
        let left = if from == 0.0 { self.random.below(2) == 0 } else { from < 0.0 };
        let (sight, distance) = (self.random.within(peek::SIGHT), self.random.within(peek::DISTANCE));
        self.side = if left { 1.0 } else { -1.0 };
        let aside = peek::stand(from, self.side, sight, distance);
        Figure { head: [distance, aside, self.height()], kind: Kind::Player, left: 1 }
    }

    /// Someone behind one of the wall's edges, who runs out in a moment.
    fn about_to_peek(&mut self) -> Figure {
        self.side = if self.random.below(2) == 0 { 1.0 } else { -1.0 };
        let (distance, wait, out) = (self.random.within(peek::DISTANCE), self.random.within(WAIT), self.random.within(OUT));
        let from = self.side * (peek::HALF * distance / peek::AHEAD - BEFORE);
        self.runner = Some(Runner::peeking(self.now, from, self.side, wait, TO_EDGE + out));
        Figure { head: [distance, from, self.height()], kind: Kind::Player, left: 1 }
    }

    /// A head apart from all the others.
    fn beside_others(&mut self) -> Figure {
        loop {
            let to = View { yaw: self.random.within(-MANY_SIDE..MANY_SIDE), pitch: self.random.within(-MANY_UP..MANY_UP) };
            let apart = |f: &Figure| to.apart(View::towards(EYE, f.head)) >= APART;
            if self.others.iter().chain([&self.figure]).all(apart) {
                return Figure { head: to.along(EYE, FIXED), kind: Kind::Head, left: 1 };
            }
        }
    }

    /// How high someone's head is: one in four crouches.
    fn height(&mut self) -> f64 {
        if self.random.below(4) == 0 { CROUCHED } else { EYE[2] }
    }
}

impl Figure {
    /// How far from its middle a hit can be, in degrees as seen from `eye`.
    fn size(&self, eye: Point) -> f64 {
        if self.kind == Kind::Target {
            return TARGET;
        }
        (HEAD_RADIUS / away(self.head, eye)).asin().to_degrees()
    }

    /// Whether any of it shows beside the wall, from its middle: as much as can be hit there.
    fn shows(&self) -> bool {
        let head = View::towards(EYE, self.head);
        // As far out as [`View::apart`] still has it on the head.
        let edge = self.size(EYE) / head.pitch.to_radians().cos();
        !peek::is_blocked(0.0, View { yaw: head.yaw + edge.copysign(head.yaw), ..head })
    }

    /// Whether a bullet that flies this way hits it.
    fn is_hit(&self, eye: Point, towards: View) -> bool {
        towards.apart(View::towards(eye, self.head)) <= self.size(eye)
    }
}

/// `view`, moved by the recoil this far up (negative) and left.
fn pushed(view: View, [up, left]: [f64; 2]) -> View {
    View { yaw: view.yaw + left, pitch: view.pitch + up }
}

/// `view`, pulled against this much recoil, less what the picture climbs by itself.
fn pulled(view: View, recoil: [f64; 2]) -> View {
    pushed(view, recoil.map(|by| by * (CLIMB - 1.0)))
}

/// Numbers that look random, the same ones for the same seed (xorshift).
pub(crate) struct Random(u64);

impl Random {
    pub(crate) fn new(seed: u64) -> Self {
        Random(seed | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        // The low bits alone aren't random enough.
        self.0.wrapping_mul(0x2545_f491_4f6c_dd1d) >> 11
    }

    pub(crate) fn within(&mut self, range: std::ops::Range<f64>) -> f64 {
        range.start + (range.end - range.start) * self.next() as f64 / (1u64 << 53) as f64
    }

    pub(crate) fn below(&mut self, n: usize) -> usize {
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
        let recoil: Vec<_> = sprays::magazine("ak47").unwrap().iter().map(|r| r.map(f64::from)).collect();
        let at = (since / 0.1).clamp(0.0, 29.0);
        let (i, part) = (at as usize, at.fract());
        let to = recoil[(i + 1).min(29)];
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
        play(&mut s, &mut now, start + 2.95, |t| against(t - start));
        let sums = *s.last_spray().expect("it counted");
        // Between frames the view is on a line, so what is left is next to nothing.
        assert_eq!((sums.sprays, sums.steps), (1, 9));
        assert!(sums.uneven().unwrap() < 0.03, "{sums:?}");
        assert!(s.marks().iter().all(|m| m.hit && m.towards.pitch.abs() < 0.05), "{:?}", s.marks());
        assert_eq!((s.outcome().shots, s.outcome().hits, s.landed(), s.left()), (30, 30, 30, 9.0));
    }

    #[test]
    fn a_spray_that_follows_the_guide_stays_where_it_began() {
        let mut s = session(Drill::Spray);
        let head = View::towards(EYE, s.figure().head);
        assert_eq!((s.guide()[0], s.lead()), (head, Some(head)), "it starts at the head");
        // The gun climbs and drifts to one side at the end, so the mouse goes down and to the other.
        // The picture climbs by a part of it itself, so the crosshair only has the rest to go.
        let last = s.guide()[9];
        assert!((last.pitch - head.pitch - 9.53 * 0.55).abs() < 1e-3 && (last.yaw - head.yaw - 1.51 * 0.55).abs() < 1e-3, "{last:?}");
        // Begun beside the head, it goes on from there.
        let from = View { yaw: 0.3, pitch: 0.2 };
        look(&mut s, from);
        let mut now = 0.1;
        s.advance(now);
        s.press(now);
        while s.last_spray().is_none() {
            now += FRAME;
            s.advance(now);
            // The crosshair goes to the ring, however much the recoil has moved it.
            let (lead, crosshair, view) = (s.lead().unwrap(), s.camera(), s.view());
            look(&mut s, View { yaw: view.yaw + lead.yaw - crosshair.yaw, pitch: view.pitch + lead.pitch - crosshair.pitch });
        }
        // The mouse is a frame behind the guide here.
        for mark in s.marks() {
            let off = mark.towards.off(from);
            assert!(off[0].hypot(off[1]) < 0.2, "{off:?}");
        }
        assert_eq!(s.guide()[0], head, "back to the middle for the next one");
        // The picture settles before the next one can start.
        s.advance(now + f64::from(REST_SECONDS));
        let left = s.camera().off(s.view());
        assert!(left[0].hypot(left[1]) < 0.02, "{left:?}");
        assert!(session(Drill::Flicks).guide().is_empty() && session(Drill::Fixes).lead().is_none());
    }

    #[test]
    fn a_spray_without_a_pull_climbs_as_the_gun_does() {
        let mut s = session(Drill::Spray);
        let mut now = 0.0;
        s.press(now);
        play(&mut s, &mut now, 3.0, |_| View::default());
        let climb = s.last_spray().unwrap().climb().unwrap();
        assert!((climb - 9.53 / 9.0).abs() < 0.001, "{climb}");
        assert!(s.outcome().hits < 5);
        // The last one is up high.
        let (bullet, [_, below]) = s.furthest().unwrap();
        assert!(bullet >= 24 && below < -11.0, "{bullet} {below}");
    }

    #[test]
    fn a_short_spray_and_one_too_soon_don_t_count() {
        let mut s = session(Drill::Spray);
        let mut now = 0.0;
        s.press(now);
        play(&mut s, &mut now, 2.85, |_| View::default());
        s.release(now);
        assert_eq!((s.marks().len(), s.outcome().sprays.sprays, s.outcome().shots), (29, 0, 0));
        assert!(s.note().is_some());
        s.press(now);
        assert_eq!(s.marks().len(), 29, "the gun isn't at rest yet");
        play(&mut s, &mut now, 3.6, |_| View::default());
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
            play(&mut s, &mut now, 4.0 * f64::from(spray + 1), |_| View::default());
        }
        assert!(s.over());
        assert_eq!((s.outcome().sprays.sprays, s.outcome().shots), (10, 300));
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

    /// Run out until the next player shows and further until `stop`, press the
    /// opposite key `gap` seconds after letting go of the first, and shoot the
    /// head `shot` seconds after that. Then stand for a while.
    fn peek(s: &mut Session, now: &mut f64, gap: f64, shot: f64) {
        let stands = s.figure().head;
        let hidden = |s: &Session| peek::is_blocked(s.eye()[1], View::towards(s.eye(), stands));
        assert!(hidden(s), "out of sight at first");
        let (out, back) = if s.side() > 0.0 { (button::LEFT, button::RIGHT) } else { (button::RIGHT, button::LEFT) };
        let wait = |s: &mut Session, now: &mut f64, seconds: f64| {
            let until = *now + seconds;
            while *now < until {
                *now += FRAME;
                let head = View::towards(s.eye(), stands);
                look(s, head);
                s.advance(*now);
            }
        };
        s.key(*now, out, true);
        while hidden(s) {
            wait(s, now, FRAME);
            assert!(s.eye()[1].abs() < 400.0, "it never shows");
        }
        s.key(*now, out, false);
        wait(s, now, gap);
        s.key(*now, back, true);
        wait(s, now, shot);
        let head = View::towards(s.eye(), stands);
        look(s, head);
        s.press(*now);
        s.key(*now, back, false);
        wait(s, now, 0.6);
    }

    #[test]
    fn whoever_swings_out_is_timed_from_when_they_show() {
        let mut s = session(Drill::Angles);
        let (mut now, mut since) = (0.0, None);
        // Every second one is let go; the others are hit 0.25 seconds after they show.
        while !s.over() {
            now += FRAME;
            s.advance(now);
            let head = View::towards(EYE, s.figure().head);
            let shows = s.figure().shows();
            since = if shows { since.or(Some(now)) } else { None };
            if since.is_some_and(|since| now - since > 0.25) && s.outcome().peeks % 2 == 1 {
                look(&mut s, head);
                s.press(now);
                since = None;
            }
        }
        let run = s.outcome();
        assert!((14..=30).contains(&run.peeks), "{run:?}");
        assert!(run.cleared.abs_diff(run.peeks / 2) <= 1 && run.hits == run.shots, "{run:?}");
        assert!((run.hit_ms / f64::from(run.cleared) - 255.0).abs() < 10.0, "{run:?}");
        assert!(s.last_hit().is_some());
    }

    #[test]
    fn a_hit_on_the_first_of_a_head_is_a_peek_with_a_time() {
        for seed in 1..20 {
            let mut s = Session::new(Setup { drill: Drill::Angles, ..Setup::default() }, seed * 7919);
            let edge = (peek::HALF / peek::AHEAD).atan().to_degrees() + 0.05;
            // Who it is, by how far away they are, and the peeks before theirs.
            let mut who = (0.0, 0);
            // Waits just past the wall's edge and taps ten times a second.
            for frame in 1.. {
                let now = f64::from(frame) * FRAME;
                s.advance(now);
                if s.over() {
                    break;
                }
                if s.figure().head[0] != who.0 {
                    who = (s.figure().head[0], s.outcome().peeks);
                }
                let head = View::towards(EYE, s.figure().head);
                let to = View { yaw: s.side() * edge, ..head };
                look(&mut s, to);
                if frame % 14 == 0 {
                    let before = s.outcome().cleared;
                    s.press(now);
                    s.release(now);
                    let run = s.outcome();
                    assert!(run.cleared == before || run.peeks == who.1 + 1 && s.last_hit().is_some(), "{run:?}");
                }
            }
            assert!(s.outcome().cleared > 5, "{:?}", s.outcome());
        }
    }

    #[test]
    fn a_strafing_head_is_hit_where_it_is_now() {
        let mut s = session(Drill::Moving);
        let mut now = 0.0;
        for cleared in 1..=20 {
            let first = s.figure().head;
            let until = now + 1.3;
            while now < until {
                now += FRAME;
                s.advance(now);
            }
            let head = s.figure().head;
            assert!(head[0] == first[0] && head[1] != first[1], "it moved, but sideways only");
            look(&mut s, View::towards(EYE, head));
            s.press(now);
            assert_eq!((s.outcome().cleared, s.outcome().hits), (cleared, cleared));
        }
    }

    #[test]
    fn many_heads_go_in_any_order() {
        let mut s = session(Drill::Many);
        for shot in 1..=30 {
            assert_eq!(s.others().len(), MANY - 1);
            let all: Vec<_> = s.others().iter().copied().chain([s.figure()]).map(|f| View::towards(EYE, f.head)).collect();
            for (i, a) in all.iter().enumerate() {
                let apart = |b: &View| a.apart(*b) >= APART;
                assert!(all[i + 1..].iter().all(apart));
            }
            look(&mut s, all[shot % MANY]);
            s.press(0.1 * shot as f64);
            assert_eq!(s.outcome().cleared, shot as u32);
        }
        assert!(s.outcome().miss < 1e-6);
    }

    #[test]
    fn tracking_counts_the_time_on_the_head() {
        let run = |beside: f64| {
            let mut s = session(Drill::Track);
            let mut now = 0.0;
            while !s.over() {
                now += FRAME;
                let head = View::towards(EYE, s.figure().head);
                look(&mut s, View { yaw: head.yaw + beside, ..head });
                s.press(now);
                s.advance(now);
            }
            s.outcome().clone()
        };
        let (on, beside) = (run(0.0), run(2.0));
        // A frame behind, which is little even for the nearest.
        assert!((on.aimed - 6.0 * (EACH - FOUND)).abs() < 0.2 && on.on / on.aimed > 0.95, "{on:?}");
        assert!(beside.on == 0.0 && (beside.off / beside.aimed - 2.0).abs() < 0.1, "{beside:?}");
        assert!(on.shots == 0 && !on.is_empty());
    }

    #[test]
    fn the_finder_times_hits_in_every_round() {
        let mut s = session(Drill::Finder);
        let mut now = 0.0;
        let (mut turned, mut rested) = (Vec::new(), 0);
        while !s.over() {
            now += 0.25;
            if s.resting() {
                let hits = s.outcome().shots;
                s.press(now);
                assert_eq!(s.outcome().shots, hits, "nobody to shoot at");
                rested += 1;
            } else {
                let from = s.view().yaw;
                s.turn(-1000.0, 0.0);
                turned.push((s.round(), (s.view().yaw - from) / 22.0));
                s.turn(1000.0, 0.0);
                // Half a second a head, whatever the sensitivity.
                if turned.len() % 2 == 0 {
                    let (to, factor) = (View::towards(EYE, s.figure().head), turned.last().unwrap().1);
                    let v = s.view();
                    s.turn((v.yaw - to.yaw) / 0.022 / factor, (to.pitch - v.pitch) / 0.022 / factor);
                    s.press(now);
                }
            }
            s.advance(now);
        }
        assert!((345.0..346.0).contains(&now) && rested >= 15 * 11, "{now} {rested}");
        let rounds = &s.outcome().rounds;
        assert_eq!(rounds.len(), ROUNDS);
        for (round, factor) in turned {
            assert!((rounds[round].sensitivity - factor).abs() < 1e-6, "round {round}");
        }
        assert!(rounds.iter().all(|r| (36..=39).contains(&r.hits) && ((r.logs / f64::from(r.hits)).exp() - 0.5).abs() < 0.02), "{rounds:?}");
        assert_eq!(s.outcome().hits, s.outcome().shots);
    }

    #[test]
    fn a_stop_is_shot_from_and_read() {
        let mut s = session(Drill::Strafes);
        let mut now = 0.0;
        // Slow enough about 75 ms after the opposite key.
        for cleared in 1..=6 {
            peek(&mut s, &mut now, 0.0, 0.1);
            assert_eq!((s.outcome().cleared, s.outcome().keys.shots), (cleared, cleared), "{:?}", s.last_stop());
        }
        let keys = s.outcome().keys;
        assert_eq!((keys.fast, keys.prompt, keys.waits, keys.counters, keys.late), (0, 6, 6, 6, 0));
        assert!((5.0..50.0).contains(&(keys.wait_ms / 6.0)), "{keys:?}");
        assert!((s.frame_ms() - 1000.0 * FRAME).abs() < 0.1);
    }

    #[test]
    fn a_shot_before_the_stop_misses_and_a_late_key_is_late() {
        let mut s = session(Drill::Strafes);
        let mut now = 0.0;
        peek(&mut s, &mut now, 0.05, 0.02);
        let run = s.outcome();
        assert_eq!((run.shots, run.hits, run.cleared), (1, 0, 0), "on the head, but too fast");
        assert_eq!((run.keys.shots, run.keys.fast, run.keys.late), (1, 1, 1));
        assert!(!s.marks()[0].hit);
        // Another shot, now standing, hits, but isn't a first one.
        let head = View::towards(s.eye(), s.figure().head);
        look(&mut s, head);
        s.press(now);
        assert_eq!((s.outcome().cleared, s.outcome().keys.shots), (1, 1));
    }

    #[test]
    fn a_shot_at_the_wall_hits_nobody() {
        let mut s = session(Drill::Strafes);
        let head = View::towards(s.eye(), s.figure().head);
        look(&mut s, head);
        s.press(0.1);
        s.advance(1.0);
        assert_eq!((s.outcome().shots, s.outcome().hits, s.last_stop()), (1, 0, None));
        assert!(s.marks()[0].at[0] < peek::AHEAD, "the hole is in the wall");
        // Keys do nothing in the other drills, and a pause lets go of them.
        s.key(1.0, button::LEFT, true);
        s.advance(1.5);
        assert!(s.speed().unwrap() > 0.5);
        s.let_go(1.5);
        s.advance(3.0);
        assert!(s.speed().unwrap() < 0.01);
        let mut other = session(Drill::Flicks);
        other.key(0.1, button::LEFT, true);
        other.advance(1.0);
        assert_eq!(other.eye(), EYE);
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

    #[test]
    fn bullets_are_only_added_as_long_as_nothing_changes() {
        for drill in Drill::ALL {
            let mut s = session(drill);
            let mut before = (s.changes(), s.marks().to_vec(), s.guide());
            for i in 1..60 * 100 {
                let now = f64::from(i) / 100.0;
                match i % 400 {
                    50 => s.press(now),
                    390 => s.release(now),
                    _ => s.turn(1.0, 0.0),
                }
                s.advance(now);
                let after = (s.changes(), s.marks().to_vec(), s.guide());
                assert!(after.0 != before.0 || after.1.starts_with(&before.1) && after.2 == before.2, "{drill:?} at {now}");
                before = after;
            }
        }
    }
}
