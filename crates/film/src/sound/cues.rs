//! Every effect of the film: which sound, when, from where and how fast.

use std::collections::HashMap;

use super::dsp::{RATE, Rng};
use super::guns::Gun;
use super::story::{Story, shown};
use crate::plan::{Part, Plan, Scene};
use crate::take::{Pose, Take};
use crate::world::{V3, add, dot, length, scale, sub, unit};
use cs2_analysis::replay::{BombAction, GrenadeKind};

/// Slower than this makes no sound of steps, in units per second.
const RUNNING: f32 = 135.0;
/// How far a runner gets with one step, in units.
const STRIDE: f32 = 78.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum What {
    Shot(Gun),
    Bolt,
    Step,
    Landing,
    Draw,
    Bounce,
    Throw,
    Flash,
    He,
    SmokePop,
    Ignite,
    Plant,
    Beep,
    Defusing,
    Defused,
    BombBlast,
    Hit,
    Impact,
    Flyby,
    /// A note of the kill ladder, from 0.
    Kill(u8),
    Tink(u8),
    Fallen,
}

/// Sounds that last, and move with the camera while they do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lasting {
    Smoke,
    Fire,
}

#[derive(Debug, Clone)]
pub struct Cue {
    pub what: What,
    /// Film second.
    pub at: f32,
    /// None for the edit's own sounds, that come from nowhere.
    pub place: Option<V3>,
    /// The film's player makes this sound, or takes it.
    pub hero: bool,
    pub gain: f32,
    /// How fast time runs there.
    pub speed: f32,
}

#[derive(Debug, Clone)]
pub struct Stay {
    pub what: Lasting,
    pub place: V3,
    pub start: f32,
    pub end: f32,
    /// Film seconds it already burned or hissed when it comes on the screen.
    pub age: f32,
}

/// The hero's ears after a flash.
#[derive(Debug, Clone, Copy)]
pub struct Deaf {
    pub at: f32,
    pub seconds: f32,
}

#[derive(Default)]
pub struct Cues {
    pub cues: Vec<Cue>,
    pub stays: Vec<Stay>,
    pub deaf: Vec<Deaf>,
}

/// One scene being read for its sounds.
struct Reader<'a> {
    scene: &'a Scene,
    take: &'a Take,
    hero: Option<u8>,
    out: &'a mut Cues,
}

pub fn read(plan: &Plan, takes: &[Take], story: &Story) -> Cues {
    let mut out = Cues::default();
    for scene in &plan.scenes {
        let Some(take) = takes.get(scene.take) else { continue };
        let mut reader = Reader { scene, take, hero: take.replay.player_index(plan.hero), out: &mut out };
        reader.movement();
        reader.shots();
        reader.hits();
        reader.grenades();
        reader.areas();
        reader.bomb();
    }
    for kill in &story.kills {
        let note = kill.order.min(5) as u8;
        // The hook only teases: the full accent is the best round's.
        let teaser = story.sections.iter().any(|s| s.part == Part::Hook && kill.at >= s.start && kill.at < s.end);
        let gain = if kill.decisive { 0.62 } else if teaser { 0.34 } else { 0.44 };
        out.accent(What::Kill(note), kill.at, gain);
        if kill.headshot {
            out.accent(What::Tink(note), kill.at + 0.012, 0.30);
        }
    }
    for &at in &story.deaths {
        out.accent(What::Fallen, at, 0.75);
    }
    out.cues.sort_by(|a, b| a.at.total_cmp(&b.at));
    out
}

impl Cues {
    fn accent(&mut self, what: What, at: f32, gain: f32) {
        self.cues.push(Cue { what, at, place: None, hero: true, gain, speed: 1.0 });
    }
}

impl Reader<'_> {
    fn put(&mut self, what: What, tick: f64, place: V3, by: Option<u8>, gain: f32) {
        let Some((at, speed)) = shown(self.scene, tick, self.take.replay.tickrate) else { return };
        // Sped up, sounds crowd together: each gets less.
        let gain = gain / speed.max(1.0).sqrt();
        let hero = by.is_some() && by == self.hero;
        self.out.cues.push(Cue { what, at, place: Some(place), hero, gain, speed });
    }

    /// A player as they were at a tick, or just before.
    fn pose(&self, tick: i32, player: u8) -> Option<&Pose> {
        let i = self.take.instants.partition_point(|i| i.tick <= tick);
        let near = self.take.instants[..i].iter().rev().take(8);
        near.flat_map(|i| &i.poses).find(|p| p.player == player)
    }

    /// Steps, landings and drawn weapons, from how everyone moves.
    fn movement(&mut self) {
        let (Some(first), Some(last)) = (self.scene.time.first(), self.scene.time.last()) else { return };
        let take = self.take;
        let rate = take.replay.tickrate;
        let mut before: HashMap<u8, (i32, &Pose, f32)> = HashMap::new();
        for instant in take.instants.iter().filter(|i| f64::from(i.tick) >= first.1 && f64::from(i.tick) <= last.1) {
            let tick = f64::from(instant.tick);
            let fast = shown(self.scene, tick, rate).is_some_and(|s| s.1 > 2.2);
            for pose in &instant.poses {
                let (then, old, mut walked) = before.get(&pose.player).copied().unwrap_or((instant.tick, pose, 0.6));
                let speed = pose.velocity[0].hypot(pose.velocity[1]);
                if pose.on_ground && speed > RUNNING && !fast {
                    walked += speed * (instant.tick - then) as f32 / rate / STRIDE;
                    if walked >= 1.0 {
                        walked = walked.fract();
                        self.put(What::Step, tick, pose.at, Some(pose.player), 0.30);
                    }
                } else {
                    walked = 0.6;
                }
                if pose.on_ground && !old.on_ground && old.velocity[2] < -180.0 {
                    self.put(What::Landing, tick, pose.at, Some(pose.player), 0.36);
                }
                if Some(pose.player) == self.hero && pose.weapon != old.weapon && pose.weapon.is_some() {
                    self.put(What::Draw, tick, chest(pose), self.hero, 0.13);
                }
                before.insert(pose.player, (instant.tick, pose, walked));
            }
        }
    }

    fn shots(&mut self) {
        let take = self.take;
        for shot in &take.replay.shots {
            let Some(pose) = self.pose(shot.tick, shot.player).cloned() else { continue };
            let Some(gun) = pose.weapon.and_then(Gun::of) else { continue };
            let tick = f64::from(shot.tick);
            let hero = Some(shot.player) == self.hero;
            self.put(What::Shot(gun), tick, chest(&pose), Some(shot.player), if hero { 0.95 } else { 0.72 });
            if gun == Gun::Sniper {
                let after = tick + 0.42 * f64::from(take.replay.tickrate);
                self.put(What::Bolt, after, chest(&pose), Some(shot.player), 0.10);
            }
            if !hero {
                self.near_miss(shot.tick, shot.player, &pose);
            }
        }
    }

    /// A bullet that passes the hero without hitting: torn air, then the wall
    /// behind them.
    fn near_miss(&mut self, tick: i32, shooter: u8, pose: &Pose) {
        let hit = self.take.hits.iter().any(|h| h.by == Some(shooter) && (h.tick - tick).abs() <= 1);
        let Some(hero) = self.hero.filter(|h| !hit && *h != shooter) else { return };
        let Some(hero) = self.pose(tick, hero).map(chest) else { return };
        let (yaw, pitch) = (pose.yaw.to_radians(), pose.pitch.to_radians());
        let way = [yaw.cos() * pitch.cos(), yaw.sin() * pitch.cos(), -pitch.sin()];
        let from = chest(pose);
        let along = dot(sub(hero, from), way);
        let nearest = add(from, scale(way, along));
        if along > 100.0 && length(sub(hero, nearest)) < 130.0 {
            self.put(What::Flyby, f64::from(tick), nearest, None, 0.20);
            self.put(What::Impact, f64::from(tick) + 1.0, add(nearest, scale(way, 140.0)), None, 0.20);
        }
    }

    fn hits(&mut self) {
        let take = self.take;
        for hit in take.hits.iter().filter(|h| Gun::of(&h.weapon).is_some()) {
            let Some(place) = self.pose(hit.tick, hit.who).map(chest) else { continue };
            let mine = hit.by.is_some() && hit.by == self.hero || Some(hit.who) == self.hero;
            self.put(What::Hit, f64::from(hit.tick), place, None, if mine { 0.34 } else { 0.16 });
        }
    }

    fn grenades(&mut self) {
        let take = self.take;
        let rate = take.replay.tickrate;
        for grenade in &take.replay.grenades {
            let point = |p: &(i32, f32, f32, f32)| (f64::from(p.0), [p.1, p.2, p.3]);
            let (Some(first), Some(last)) = (grenade.path.first().map(point), grenade.path.last().map(point)) else { continue };
            self.put(What::Throw, first.0, first.1, grenade.thrower, 0.12);
            let mut quiet_until = first.0;
            for (tick, at, hard) in bounces(&grenade.path, rate) {
                if tick >= quiet_until {
                    self.put(What::Bounce, tick, at, None, 0.16 * hard);
                    quiet_until = tick + 0.06 * f64::from(rate);
                }
            }
            let end = match grenade.kind {
                GrenadeKind::Flash => (What::Flash, 0.8),
                GrenadeKind::He => (What::He, 1.0),
                GrenadeKind::Smoke => (What::SmokePop, 0.4),
                GrenadeKind::Fire => (What::Ignite, 0.5),
                GrenadeKind::Decoy => continue,
            };
            self.put(end.0, last.0, last.1, None, end.1);
        }
        for flash in take.blinded.iter().filter(|b| Some(b.who) == self.hero && b.seconds > 0.4) {
            if let Some((at, speed)) = shown(self.scene, f64::from(flash.tick), rate) {
                let seconds = (flash.seconds / speed.clamp(0.4, 2.0)).min(4.5).min(self.scene.end - at);
                self.out.deaf.push(Deaf { at, seconds });
            }
        }
    }

    /// Smokes and fires, for as long as the scene shows them.
    fn areas(&mut self) {
        let take = self.take;
        let smokes = take.replay.smokes.iter().map(|a| (Lasting::Smoke, a));
        for (what, area) in smokes.chain(take.replay.fires.iter().map(|a| (Lasting::Fire, a))) {
            let inside = |tick: f64| tick >= f64::from(area.start) && tick <= f64::from(area.end);
            let (Some(from), Some(to)) = (self.scene.time.first(), self.scene.time.last()) else { continue };
            let rate = take.replay.tickrate;
            let start = if inside(from.1) { Some((from.0, 1.0)) } else { shown(self.scene, f64::from(area.start), rate) };
            let Some((start, _)) = start else { continue };
            let end = if inside(to.1) { to.0 } else { shown(self.scene, f64::from(area.end), rate).map_or(to.0, |s| s.0) };
            let age = ((from.1 - f64::from(area.start)) / f64::from(rate)).max(0.0) as f32;
            if end - start > 0.2 {
                self.out.stays.push(Stay { what, place: [area.x, area.y, area.z], start, end, age });
            }
        }
    }

    fn bomb(&mut self) {
        let take = self.take;
        let replay = &take.replay;
        let rate = f64::from(replay.tickrate);
        let done = replay.bomb.iter().find(|b| b.action == BombAction::Defused);
        if let Some(done) = done {
            self.put(What::Defused, f64::from(done.tick), [done.x, done.y, done.z], None, 0.4);
        }
        // Someone starts to defuse.
        let mut busy = false;
        for frame in &replay.frames {
            let by = frame.states.iter().find(|s| s.gear.defusing);
            if let (Some(s), false) = (by, busy) {
                self.put(What::Defusing, f64::from(frame.tick), [s.x, s.y, s.z + 20.0], Some(s.player), 0.2);
            }
            busy = by.is_some();
        }
        let Some(planted) = replay.bomb.iter().find(|b| b.action == BombAction::Planted) else { return };
        let place = [planted.x, planted.y, planted.z];
        self.put(What::Plant, f64::from(planted.tick), place, None, 0.42);
        let fuse = replay.timers.bomb_seconds;
        let stop = done.map_or(fuse, |d| (f64::from(d.tick - planted.tick) / rate) as f32);
        for at in beeps(fuse).into_iter().filter(|&at| at < stop) {
            self.put(What::Beep, f64::from(planted.tick) + f64::from(at) * rate, place, None, 0.13);
        }
        let blast = f64::from(planted.tick) + f64::from(fuse) * rate;
        if done.is_none() && blast <= f64::from(replay.last_tick) {
            self.put(What::BombBlast, blast, place, None, 1.0);
        }
    }
}

/// Seconds after the plant when the bomb beeps: once a second at first, and
/// ever faster.
fn beeps(fuse: f32) -> Vec<f32> {
    let mut out = vec![];
    let mut at = 1.0;
    while at < fuse {
        out.push(at);
        at += (0.12 + 0.9 * (1.0 - at / fuse)).max(0.14);
    }
    out
}

/// Where a grenade's flight has a kink no gravity makes: `(tick, place, how
/// hard)`, the last from 0 to 1.
fn bounces(path: &[(i32, f32, f32, f32)], rate: f32) -> Vec<(f64, V3, f32)> {
    let speed = |a: &(i32, f32, f32, f32), b: &(i32, f32, f32, f32)| {
        scale(sub([b.1, b.2, b.3], [a.1, a.2, a.3]), rate / (b.0 - a.0).max(1) as f32)
    };
    path.windows(3)
        .filter_map(|p| {
            let (before, after) = (speed(&p[0], &p[1]), speed(&p[1], &p[2]));
            let change = length(sub(after, before));
            let bend = dot(unit(before), unit(after));
            (change > 130.0 && bend < 0.93).then(|| (f64::from(p[1].0), [p[1].1, p[1].2, p[1].3], (change / 700.0).clamp(0.25, 1.0)))
        })
        .collect()
}

fn chest(pose: &Pose) -> V3 {
    [pose.at[0], pose.at[1], pose.at[2] + 54.0 - 14.0 * pose.crouch]
}

/// A little different each time, as real repeated sounds are.
pub fn jitter(cue: &Cue, rng: &mut Rng) -> f32 {
    match cue.what {
        What::Kill(_) | What::Tink(_) | What::Beep | What::Fallen | What::Plant => 1.0,
        _ => rng.between(0.97, 1.03),
    }
}

/// How much deeper a sound gets where time runs slowly.
pub fn slowed(speed: f32) -> f32 {
    speed.powf(0.5).clamp(0.42, 1.0)
}

pub fn sample_at(second: f32) -> usize {
    (f64::from(second.max(0.0)) * f64::from(RATE)).round() as usize
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beeps_get_faster_and_stop_with_the_fuse() {
        let all = beeps(40.0);
        let gaps: Vec<f32> = all.windows(2).map(|p| p[1] - p[0]).collect();
        assert!(gaps.windows(2).all(|g| g[1] <= g[0] + 1e-4));
        assert!(gaps[0] > 0.9 && *gaps.last().unwrap() < 0.2 && *all.last().unwrap() < 40.0);
    }

    #[test]
    fn a_thrown_grenade_clinks_where_it_hits_the_floor_only() {
        // Falling freely from 100 up, then up again from the floor at tick 40.
        let flight = |tick: i32| {
            let t = (tick - 40) as f32 / 64.0;
            let z = if t < 0.0 { -350.0 * t - 400.0 * t * t } else { 200.0 * t - 400.0 * t * t };
            (tick, 300.0 * t, 0.0, z)
        };
        let path: Vec<_> = (0..60).step_by(2).map(flight).collect();
        let found = bounces(&path, 64.0);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, 40.0);
    }
}
