//! Films a plan: where every frame is seen from.
//!
//! A film is a row of shots. Each hangs the camera on an arm that starts at
//! a player's head, points some way and is as long as the walls allow: a
//! camera that comes to its place through free space can't end up in a wall
//! or behind one, and always sees the player it hangs on. For every shot many
//! ways to hold the arm are tried and the one that shows the most is kept, so
//! within a shot nothing jumps. The ways of neighbouring shots on the same
//! player run into each other; only a new subject or a jump in time cuts.

use std::ops::Range;

use crate::plan::{Camera, FPS, HEIGHT, Part, Plan, WIDTH};
use crate::take::{Pose, Take};
use crate::world::{V3, World, add, cross, dot, length, scale, sub, unit};

/// The camera keeps this far from walls, in game units; checked is less.
const MARGIN: f32 = 11.0;
pub const CLOSEST: f32 = 8.0;
/// The parts of the picture that TikTok's buttons and the captions cover.
pub const COVERED_TOP: f32 = 0.15;
pub const COVERED_BOTTOM: f32 = 0.22;
const COVERED_SIDE: f32 = 0.07;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    /// Behind the hero, looking where they look.
    Chase,
    /// Over the subject's shoulder at the player they fight.
    Duel,
    /// The same from the enemy's side.
    Reveal,
    /// From high above, as if the map were a model on a table.
    Model,
    /// The hero from the front.
    Portrait,
}

/// Film without a change of subject.
#[derive(Debug, Clone, PartialEq)]
pub struct Shot {
    pub frames: Range<usize>,
    pub view: View,
    pub take: usize,
    /// Who the camera hangs on, and who else has to be in the picture.
    pub on: u8,
    pub with: Option<u8>,
    /// Whether it starts with a cut.
    pub cut: bool,
}

/// The cameras of a film, one per frame, and why they are where they are.
#[derive(Debug, Clone, Default)]
pub struct Filmed {
    pub cameras: Vec<Camera>,
    pub shots: Vec<Shot>,
}

/// One camera for each frame of the plan.
pub fn cameras(plan: &Plan, takes: &[Take], world: &World) -> Vec<Camera> {
    film(plan, takes, world).cameras
}

pub fn film(plan: &Plan, takes: &[Take], world: &World) -> Filmed {
    let stage = Stage::new(plan, takes);
    let mut shots = shots(plan, takes, &stage);
    let set = Set { plan, takes, world, stage: &stage };
    let mut holds: Vec<Hold> = vec![];
    for i in 0..shots.len() {
        let joined = i.checked_sub(1).filter(|_| !shots[i].cut).map(|j| holds[j]);
        // The last shot leads back to the film's first picture.
        let again = shots[i].cut && set.part(&shots[i]) == Part::Outro && shots[i].with == shots[0].with;
        let (mut hold, mut score) = if again { (holds[0], f32::MAX) } else { set.best_hold(&shots[i], joined) };
        // The model view needs open sky; indoors, show the fight instead.
        if shots[i].view == View::Model && score < 0.6 {
            let mut other = Shot { view: if shots[i].with.is_some() { View::Reveal } else { View::Portrait }, ..shots[i].clone() };
            if let (View::Reveal, Some(enemy)) = (other.view, other.with) {
                (other.on, other.with) = (enemy, Some(other.on));
            }
            let (h, s) = set.best_hold(&other, None);
            if s > score {
                (hold, score) = (h, s);
                shots[i] = other;
            }
        }
        if shots[i].view != View::Chase && score < 0.25 {
            let other = Shot { view: View::Chase, on: set.hero(shots[i].take), with: None, ..shots[i].clone() };
            let (h, s) = set.best_hold(&other, None);
            if s > score {
                hold = h;
                shots[i] = other;
            }
        }
        holds.push(hold);
    }
    for i in 1..shots.len() {
        let (before, now) = (&shots[i - 1], &shots[i]);
        let new = before.on != now.on || before.view == View::Model || now.view == View::Model || now.view == View::Portrait;
        shots[i].cut |= new || before.view == View::Portrait;
    }
    let mut cameras = Vec::with_capacity(plan.frames());
    let mut i = 0;
    while i < shots.len() {
        let n = 1 + shots[i + 1..].iter().take_while(|s| !s.cut).count();
        cameras.extend(set.run(&shots[i..i + n], &holds[i..i + n]));
        i += n;
    }
    Filmed { cameras, shots }
}

/// Where everyone is on each frame. The dead stay where they fell.
struct Stage {
    ticks: Vec<f64>,
    scenes: Vec<usize>,
    /// By frame, then player.
    poses: Vec<Vec<Option<Pose>>>,
    alive: Vec<Vec<bool>>,
}

impl Stage {
    fn new(plan: &Plan, takes: &[Take]) -> Stage {
        let last_seen: Vec<Vec<f64>> = takes
            .iter()
            .map(|take| {
                let mut last = vec![f64::MIN; take.replay.players.len()];
                for instant in &take.instants {
                    instant.poses.iter().for_each(|p| last[usize::from(p.player)] = f64::from(instant.tick));
                }
                last
            })
            .collect();
        let mut stage = Stage { ticks: vec![], scenes: vec![], poses: vec![], alive: vec![] };
        for frame in 0..plan.frames() {
            let second = frame as f32 / FPS as f32;
            let Some((scene, tick)) = plan.at(second) else { break };
            let index = plan.scenes.iter().position(|s| std::ptr::eq(s, scene)).unwrap_or(0);
            let take = &takes[scene.take];
            let mut poses = vec![None; take.replay.players.len()];
            take.poses_at(tick).into_iter().for_each(|p| { let i = usize::from(p.player); poses[i] = Some(p) });
            let alive = poses.iter().map(Option::is_some).collect();
            for (player, pose) in poses.iter_mut().enumerate() {
                if pose.is_none() && last_seen[scene.take][player] > f64::MIN {
                    *pose = take.pose_at(player as u8, last_seen[scene.take][player].min(tick)).map(|p| Pose { health: 0, ..p });
                }
            }
            stage.ticks.push(tick);
            stage.scenes.push(index);
            stage.poses.push(poses);
            stage.alive.push(alive);
        }
        stage
    }

    fn pose(&self, frame: usize, player: u8) -> Option<&Pose> {
        self.poses.get(frame)?.get(usize::from(player))?.as_ref()
    }
}

/// The middle of the head: what the camera hangs on.
pub fn head(pose: &Pose) -> V3 {
    let up = if pose.health <= 0 { 20.0 } else { 64.0 - 18.0 * pose.crouch };
    [pose.at[0], pose.at[1], pose.at[2] + up]
}

fn chest(pose: &Pose) -> V3 {
    let up = if pose.health <= 0 { 12.0 } else { 46.0 - 12.0 * pose.crouch };
    [pose.at[0], pose.at[1], pose.at[2] + up]
}

fn seconds(s: f32) -> usize {
    (s * FPS as f32) as usize
}

/// A kill by or of the hero on film.
struct Beat {
    frame: usize,
    other: u8,
}

/// Splits the film into shots.
fn shots(plan: &Plan, takes: &[Take], stage: &Stage) -> Vec<Shot> {
    let mut shots = vec![];
    let mut from = 0;
    while from < stage.scenes.len() {
        let index = stage.scenes[from];
        let to = from + stage.scenes[from..].iter().take_while(|s| **s == index).count();
        scene_shots(plan, takes, stage, index, from..to, &mut shots);
        from = to;
    }
    shots
}

fn scene_shots(plan: &Plan, takes: &[Take], stage: &Stage, index: usize, frames: Range<usize>, out: &mut Vec<Shot>) {
    let scene = &plan.scenes[index];
    let take = &takes[scene.take];
    let Some(hero) = take.replay.player_index(plan.hero) else { return };
    let kills = take.replay.kills.iter().filter_map(|k| match k.killer {
        Some(killer) if killer == hero && k.victim != hero => Some((k.tick, k.victim)),
        Some(killer) if k.victim == hero && killer != hero => Some((k.tick, killer)),
        _ => None,
    });
    let kills: Vec<(i32, u8)> = kills.collect();
    let shown = |tick: i32| frames.clone().find(|&f| stage.ticks[f] >= f64::from(tick)).filter(|_| stage.ticks[frames.start] <= f64::from(tick));
    let beats: Vec<Beat> = kills.iter().filter_map(|&(tick, other)| Some(Beat { frame: shown(tick)?, other })).collect();
    // Who a moment without a kill is about: the next one fought, else the last.
    let next = |frame: usize| {
        let tick = stage.ticks[frame] as i32;
        kills.iter().find(|k| k.0 >= tick).or(kills.last()).map(|k| k.1)
    };
    let chase = (View::Chase, hero, None);
    let mut views = vec![chase; frames.len()];
    let mut paint = |range: Range<usize>, view: (View, u8, Option<u8>)| {
        let (a, b) = (range.start.max(frames.start), range.end.min(frames.end));
        if a < b {
            views[a - frames.start..b - frames.start].fill(view);
        }
    };
    let whole = frames.clone();
    match scene.part {
        Part::Hook => {
            if let Some(beat) = beats.last() {
                paint(whole, (View::Duel, hero, Some(beat.other)));
            }
        }
        // As in the hook, which it leads into.
        Part::Outro => {
            if let Some(shot) = out.first().filter(|s| s.take == scene.take) {
                paint(whole, (shot.view, shot.on, shot.with));
            }
        }
        Part::Best | Part::Mistake => {
            let mut free = frames.start;
            for (i, beat) in beats.iter().enumerate() {
                let until = beats.get(i + 1).map_or(frames.end, |b| b.frame);
                let duel = beat.frame.saturating_sub(seconds(1.5)).max(free);
                if duel >= free + seconds(2.4) {
                    paint(duel - seconds(1.3)..duel, (View::Reveal, beat.other, Some(hero)));
                }
                let mut stop = beat.frame + seconds(1.6);
                if until < stop + seconds(3.0) {
                    stop = until.min(beat.frame + seconds(3.0));
                }
                paint(duel..stop, (View::Duel, hero, Some(beat.other)));
                if until > stop + seconds(5.0) || (until == frames.end && until > stop + seconds(1.2)) {
                    paint(stop..stop + seconds(3.0), (View::Portrait, hero, None));
                }
                free = stop;
            }
            if scene.part == Part::Mistake {
                for line in plan.lines.iter().filter(|l| l.part_of == Some(Part::Mistake)) {
                    // Words about a fight show the fight; others, where everyone is.
                    if line.about.is_some_and(|t| kills.iter().any(|k| (k.0 - t).abs() <= 4)) {
                        continue;
                    }
                    let range = (line.start * FPS as f32) as usize..((line.end + 0.25) * FPS as f32) as usize;
                    let clear = beats.iter().all(|b| b.frame + seconds(0.7) < range.start || b.frame > range.end + seconds(0.6));
                    if clear && range.start < frames.end && range.end > frames.start && range.len() > seconds(1.2) {
                        let at = range.start.clamp(frames.start, frames.end - 1);
                        paint(range, (View::Model, hero, next(at)));
                    }
                }
            }
        }
    }
    let first = out.len();
    for (i, view) in views.iter().enumerate() {
        let frame = frames.start + i;
        match out[first..].last_mut() {
            Some(shot) if (shot.view, shot.on, shot.with) == *view => shot.frames.end = frame + 1,
            // Too short a shot goes to the one before it.
            Some(shot) if views[i..].iter().take_while(|v| *v == view).count() < seconds(0.8) => shot.frames.end = frame + 1,
            last => {
                let cut = last.is_none_or(|l| l.on != view.1);
                out.push(Shot { frames: frame..frame + 1, view: view.0, take: scene.take, on: view.1, with: view.2, cut });
            }
        }
    }
}

/// How the arm is held in a shot: degrees from where it would point by
/// itself, degrees up, and its length.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hold {
    turn: f32,
    up: f32,
    arm: f32,
}

/// Everything there is to film.
struct Set<'a> {
    plan: &'a Plan,
    takes: &'a [Take],
    world: &'a World,
    stage: &'a Stage,
}

impl Set<'_> {
    fn hero(&self, take: usize) -> u8 {
        self.takes[take].replay.player_index(self.plan.hero).unwrap_or(0)
    }

    fn part(&self, shot: &Shot) -> Part {
        self.plan.scenes[self.stage.scenes[shot.frames.start]].part
    }

    fn head(&self, frame: usize, player: u8) -> V3 {
        self.stage.pose(frame, player).map_or([0.0; 3], head)
    }

    /// Which way the arm points by itself, in degrees around z.
    fn way(&self, shot: &Shot, frame: usize) -> f32 {
        let yaw = |f: usize, p: u8| self.stage.pose(f, p).map_or(0.0, |p| p.yaw);
        match (shot.view, shot.with) {
            (View::Model, _) => 0.0,
            (View::Portrait, _) => yaw(shot.frames.start, shot.on),
            (View::Duel | View::Reveal, Some(with)) => {
                let away = sub(self.head(frame, shot.on), self.head(frame, with));
                if away[0].hypot(away[1]) < 40.0 { yaw(frame, shot.on) + 180.0 } else { away[1].atan2(away[0]).to_degrees() }
            }
            _ => yaw(frame, shot.on) + 180.0,
        }
    }

    /// Degrees the arm has drifted by at a frame: still pictures stay alive.
    fn drift(&self, shot: &Shot, frame: usize) -> f32 {
        let t = (frame as f32 - shot.frames.start as f32) / FPS as f32;
        match (self.part(shot), shot.view) {
            (Part::Outro, _) => (frame as f32 - shot.frames.end as f32) / FPS as f32 * 7.0,
            (_, View::Chase) => 0.0,
            (_, View::Model) => t * 4.0,
            (_, View::Portrait) => t * 9.0,
            _ => t * 7.0,
        }
    }

    /// Of all ways to hold the arm, the one that shows a shot best.
    fn best_hold(&self, shot: &Shot, joined: Option<Hold>) -> (Hold, f32) {
        let mut holds = vec![];
        let mut hold = |turns: &[f32], ups: &[f32], arms: &[f32]| {
            for &turn in turns {
                for &up in ups {
                    holds.extend(arms.iter().map(|&arm| Hold { turn, up, arm }));
                }
            }
        };
        match shot.view {
            View::Chase => hold(&[14.0, -14.0, 30.0, -30.0, 50.0, -50.0], &[14.0, 24.0, 38.0], &[165.0]),
            View::Duel => hold(&[18.0, -18.0, 30.0, -30.0, 46.0, -46.0, 70.0, -70.0], &[10.0, 20.0, 32.0, 46.0], &[150.0, 220.0]),
            View::Reveal => hold(&[18.0, -18.0, 32.0, -32.0, 50.0, -50.0], &[8.0, 18.0, 32.0], &[130.0, 190.0]),
            View::Portrait => hold(&[28.0, -28.0, 50.0, -50.0, 80.0, -80.0], &[2.0, 12.0, 24.0], &[150.0]),
            View::Model => {
                let around: Vec<f32> = (0..18).map(|i| i as f32 * 20.0).collect();
                hold(&around, &[42.0, 54.0, 66.0], &[1500.0, 1100.0, 800.0, 550.0]);
            }
        }
        let count = 7.min(shot.frames.len());
        let samples: Vec<usize> = (0..count).map(|i| shot.frames.start + (2 * i + 1) * shot.frames.len() / (2 * count)).collect();
        let scored = holds.into_iter().map(|hold| {
            let sum: f32 = samples.iter().map(|&f| self.score(shot, hold, f)).sum();
            let worst = samples.iter().map(|&f| self.score(shot, hold, f)).fold(f32::MAX, f32::min);
            let mut score = 0.75 * sum / count as f32 + 0.25 * worst;
            if let Some(before) = joined.filter(|_| shot.view != View::Model) {
                score -= 0.002 * (before.turn - hold.turn).abs() + 0.002 * (before.up - hold.up).abs();
            }
            // Given the same picture, the calmer angle.
            (hold, score - 0.0006 * hold.turn.abs() * f32::from(u8::from(shot.view != View::Model)) - 0.001 * hold.up)
        });
        scored.max_by(|a, b| a.1.total_cmp(&b.1)).expect("there are ways to hold it")
    }

    /// How good a picture one frame would be, from about 0 to 1.
    fn score(&self, shot: &Shot, hold: Hold, frame: usize) -> f32 {
        let from = self.head(frame, shot.on);
        let way = pointing(self.way(shot, frame) + hold.turn + self.drift(shot, frame), hold.up);
        let arm = self.reach(from, way, hold.arm);
        let eye = add(from, scale(way, arm));
        let mut score = match shot.view {
            View::Model => (arm / 700.0).min(1.0) * 0.35,
            _ => (arm / hold.arm.min(150.0)).min(1.0) * 0.5,
        };
        if arm < 60.0 {
            score -= 0.5;
        }
        if shot.view == View::Model && arm < 400.0 {
            score -= 0.6;
        }
        let crowded = self.stage.poses[frame].iter().enumerate().any(|(p, pose)| {
            self.stage.alive[frame][p] && p != usize::from(shot.on) && pose.as_ref().is_some_and(|p| length(sub(chest(p), eye)) < 55.0)
        });
        let take = &self.takes[shot.take];
        let tick = self.stage.ticks[frame] as i32;
        let clouded = take.replay.smokes.iter().any(|s| tick >= s.start && tick < s.end && length(sub([s.x, s.y, s.z + 60.0], eye)) < 180.0);
        score -= 0.4 * f32::from(u8::from(crowded)) + 0.6 * f32::from(u8::from(clouded));
        let feet = |p: &Pose| add(p.at, [0.0, 0.0, 6.0]);
        if let Some(with) = shot.with.and_then(|w| self.stage.pose(frame, w)) {
            let seen = [head(with), chest(with), feet(with)].iter().filter(|p| self.world.sees(eye, **p)).count();
            score += 0.3 * seen as f32 / 3.0;
            let pair = pair(eye, from, head(with));
            score += if pair.fits { 0.2 } else { 0.0 };
            // One in front of the other hides them.
            if pair.apart < 4.0 {
                score -= 0.15;
            }
        } else {
            score += 0.5;
        }
        if shot.view == View::Model {
            let seen = self.stage.pose(frame, shot.on).map_or(0, |p| [chest(p), feet(p)].iter().filter(|p| self.world.sees(eye, **p)).count());
            score += 0.15 * seen as f32 / 2.0;
        }
        score
    }

    /// How long an arm from a head can be before a wall is too near: the
    /// whole of it runs through free space.
    fn reach(&self, from: V3, way: V3, most: f32) -> f32 {
        // Heads can be near walls themselves: the first bit is looser.
        let need = |far: f32| (2.0 + far * 0.25).min(MARGIN);
        let (mut far, mut good) = (0.0, 0.0);
        while far < most {
            let room = self.world.room(add(from, scale(way, far)), 160.0);
            if room < need(far) {
                break;
            }
            good = far;
            far += (room - need(far)).max(2.0);
        }
        if far >= most { most } else { good }
    }

    /// Films shots that run into each other.
    fn run(&self, shots: &[Shot], holds: &[Hold]) -> Vec<Camera> {
        let (start, end) = (shots[0].frames.start, shots[shots.len() - 1].frames.end);
        let of: Vec<(&Shot, Hold)> = shots.iter().zip(holds).flat_map(|(s, h)| s.frames.clone().map(move |_| (s, *h))).collect();
        let frames: Vec<usize> = (start..end).collect();
        let on = shots[0].on;
        let raw: Vec<V3> = frames.iter().map(|&f| self.head(f, on)).collect();
        let anchors: Vec<V3> = smooth_points(&raw, 3.0).into_iter().zip(&raw).map(|(soft, hard)| self.near(soft, *hard)).collect();

        let mut turn = 0.0;
        let ways: Vec<f32> = frames
            .iter()
            .zip(&of)
            .enumerate()
            .map(|(i, (&f, (shot, hold)))| {
                let now = self.way(shot, f) + hold.turn + self.drift(shot, f);
                turn = if i == 0 { now } else { turn + wrap(now - turn) };
                turn
            })
            .collect();
        let ways = calm(&ways, 8.0, 3.2);
        let ups = smooth(&of.iter().map(|(_, h)| h.up).collect::<Vec<_>>(), 9.0);
        let most = smooth(&of.iter().map(|(_, h)| h.arm).collect::<Vec<_>>(), 9.0);
        let arms: Vec<V3> = ways.iter().zip(&ups).map(|(w, u)| pointing(*w, *u)).collect();
        let free: Vec<f32> = (0..frames.len()).map(|i| self.reach(anchors[i], arms[i], most[i])).collect();
        let lengths = below(&free, 9);
        let eyes: Vec<V3> = (0..frames.len()).map(|i| self.clear(anchors[i], arms[i], lengths[i])).collect();

        let others: Vec<Option<V3>> = of.iter().zip(&frames).map(|((s, _), &f)| s.with.map(|w| self.head(f, w))).collect();
        let mut aims = vec![];
        let mut fovs = vec![];
        for (i, &eye) in eyes.iter().enumerate() {
            let shot = of[i].0;
            let (aim, fov) = match others[i] {
                Some(other) => {
                    let pair = pair(eye, anchors[i], other);
                    (pair.aim, pair.fov)
                }
                None => alone(eye, anchors[i], shot.view),
            };
            aims.push(aim);
            fovs.push(fov);
        }
        let aims = smooth_points(&aims, 5.0);
        let fovs = smooth(&fovs, 6.0);
        let pushes = self.pushes(&of, start);
        (0..frames.len())
            .map(|i| {
                let target = add(eyes[i], scale(unit(aims[i]), 100.0));
                Camera { eye: eyes[i], target, roll: 0.0, fov: (fovs[i] * (1.0 - 0.13 * pushes[i])).clamp(24.0, 88.0) }
            })
            .collect()
    }

    /// How far the camera pushes in: a jolt with each kill, that lets go
    /// slowly.
    fn pushes(&self, of: &[(&Shot, Hold)], start: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; of.len()];
        for i in 1..of.len() {
            let (shot, _) = of[i];
            let (a, b) = (self.stage.ticks[start + i - 1], self.stage.ticks[start + i]);
            let hero = self.hero(shot.take);
            let hit = self.takes[shot.take].replay.kills.iter().any(|k| {
                f64::from(k.tick) > a && f64::from(k.tick) <= b && (k.killer == Some(hero) || k.victim == hero)
            });
            if hit && shot.view != View::Model {
                for (j, o) in out[i..].iter_mut().enumerate() {
                    let t = j as f32 / FPS as f32;
                    *o = o.max(if t < 0.13 { t / 0.13 } else { (-(t - 0.13) / 0.9).exp() });
                }
            }
        }
        smooth(&out, 1.5)
    }

    /// The smoothed head, unless smoothing took it round a corner.
    fn near(&self, soft: V3, hard: V3) -> V3 {
        let mut share = 1.0;
        while share > 0.05 {
            let at = add(hard, scale(sub(soft, hard), share));
            if self.world.sees(hard, at) && self.world.room(at, 6.0) >= 5.9 {
                return at;
            }
            share *= 0.6;
        }
        hard
    }

    /// The camera's place, pulled in a little more if a wall is still too
    /// near.
    fn clear(&self, from: V3, way: V3, arm: f32) -> V3 {
        let mut best = (f32::MIN, from);
        for i in 0..20 {
            let at = add(from, scale(way, arm * (1.0 - i as f32 / 20.0)));
            let room = self.world.room(at, CLOSEST + 0.5);
            if room > CLOSEST + 0.2 {
                return at;
            }
            if room > best.0 {
                best = (room, at);
            }
        }
        // The head is in a nook: step out of it, away from the wall.
        let mut at = best.1;
        for i in 0..64 {
            let out = pointing(i as f32 * 137.5, (i % 7) as f32 * 20.0 - 40.0);
            let to = add(best.1, scale(out, 10.0));
            if self.world.sees(from, to) && self.world.room(to, CLOSEST + 0.5) > self.world.room(at, CLOSEST + 0.5) {
                at = to;
            }
        }
        at
    }
}

/// The direction `yaw` degrees around and `up` degrees up.
fn pointing(yaw: f32, up: f32) -> V3 {
    let (yaw, up) = (yaw.to_radians(), up.to_radians());
    [yaw.cos() * up.cos(), yaw.sin() * up.cos(), up.sin()]
}

fn wrap(degrees: f32) -> f32 {
    (degrees + 180.0).rem_euclid(360.0) - 180.0
}

/// Two players in one picture.
struct Pair {
    aim: V3,
    fov: f32,
    /// Whether both are in the free part of the picture.
    fits: bool,
    /// Degrees between them.
    apart: f32,
}

/// Looks so that both are in the free part of the picture, as near as it can.
fn pair(eye: V3, a: V3, b: V3) -> Pair {
    let body = [0.0, 0.0, -30.0];
    let points = [add(a, [0.0, 0.0, 9.0]), add(a, body), add(b, [0.0, 0.0, 12.0]), add(b, scale(body, 1.6))].map(|p| unit(sub(p, eye)));
    let apart = dot(unit(sub(a, eye)), unit(sub(b, eye))).clamp(-1.0, 1.0).acos().to_degrees();
    let mut aim = unit(add(unit(sub(a, eye)), unit(sub(b, eye))));
    let mut fov = 60.0f32;
    // The free part's middle is above the picture's: a few steps settle it.
    for _ in 0..6 {
        let (right, up) = across(aim);
        let mut low = [f32::MAX; 2];
        let mut high = [f32::MIN; 2];
        for p in points {
            let deep = dot(p, aim).max(0.15);
            for (i, axis) in [right, up].into_iter().enumerate() {
                low[i] = low[i].min(dot(p, axis) / deep);
                high[i] = high[i].max(dot(p, axis) / deep);
            }
        }
        let wide = (high[0] - low[0]) / (2.0 * (1.0 - 2.0 * COVERED_SIDE)) * HEIGHT as f32 / WIDTH as f32;
        let tall = (high[1] - low[1]) / (2.0 * (1.0 - COVERED_TOP - COVERED_BOTTOM));
        fov = 2.0 * wide.max(tall).atan().to_degrees();
        fov = fov.clamp(34.0, 82.0);
        let half = (fov / 2.0).to_radians().tan();
        let shift = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0 - half * (COVERED_BOTTOM - COVERED_TOP)];
        aim = unit(add(aim, add(scale(right, shift[0]), scale(up, shift[1]))));
    }
    let camera = Camera { eye, target: add(eye, scale(aim, 100.0)), roll: 0.0, fov };
    Pair { aim, fov, fits: [a, b].iter().all(|p| free(on_screen(&camera, *p))), apart }
}

/// Looks at one player: from behind, a little past them.
fn alone(eye: V3, at: V3, view: View) -> (V3, f32) {
    let to = sub(at, eye);
    match view {
        View::Model => (add(to, [0.0, 0.0, -30.0]), 40.0),
        View::Portrait => (add(to, [0.0, 0.0, -14.0]), 52.0),
        _ => {
            let flat = unit([to[0], to[1], 0.0]);
            (add(to, add(scale(flat, 110.0), [0.0, 0.0, -14.0])), 68.0)
        }
    }
}

/// To the right and up in a picture that looks along `aim`.
fn across(aim: V3) -> (V3, V3) {
    let right = unit(cross(aim, [0.0, 0.0, 1.0]));
    (right, cross(right, aim))
}

/// Where a point is in the picture, from 0 to 1 from the left and the top.
pub fn on_screen(camera: &Camera, point: V3) -> Option<[f32; 2]> {
    let aim = unit(sub(camera.target, camera.eye));
    let (right, up) = across(aim);
    let to = sub(point, camera.eye);
    let deep = dot(to, aim);
    if deep <= 1.0 {
        return None;
    }
    let half = (camera.fov / 2.0).to_radians().tan();
    let (x, y) = (dot(to, right) / deep / half * HEIGHT as f32 / WIDTH as f32, dot(to, up) / deep / half);
    Some([0.5 + x / 2.0, 0.5 - y / 2.0])
}

/// Whether a place in the picture is not under buttons or captions.
fn free(at: Option<[f32; 2]>) -> bool {
    at.is_some_and(|[x, y]| (0.03..=0.97).contains(&x) && (COVERED_TOP..=1.0 - COVERED_BOTTOM).contains(&y))
}

/// Rounds off a row of numbers, looking as far ahead as back, so nothing
/// comes late. `width` is in frames.
fn smooth(of: &[f32], width: f32) -> Vec<f32> {
    let reach = (width * 2.5).ceil() as i32;
    let bell: Vec<f32> = (-reach..=reach).map(|d| (-(d as f32 / width).powi(2) / 2.0).exp()).collect();
    let total: f32 = bell.iter().sum();
    let at = |i: i32| of[i.clamp(0, of.len() as i32 - 1) as usize];
    (0..of.len() as i32).map(|i| bell.iter().enumerate().map(|(k, w)| w * at(i + k as i32 - reach)).sum::<f32>() / total).collect()
}

fn smooth_points(of: &[V3], width: f32) -> Vec<V3> {
    let axis = |k: usize| smooth(&of.iter().map(|p| p[k]).collect::<Vec<_>>(), width);
    let (x, y, z) = (axis(0), axis(1), axis(2));
    x.into_iter().zip(y).zip(z).map(|((x, y), z)| [x, y, z]).collect()
}

/// Smooths angles until none turns by more than `most` a frame.
fn calm(of: &[f32], mut width: f32, most: f32) -> Vec<f32> {
    loop {
        let soft = smooth(of, width);
        let fastest = soft.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        if fastest <= most || width > 45.0 {
            return soft;
        }
        width *= 1.3;
    }
}

/// A smooth row of numbers that is nowhere above the given one.
fn below(of: &[f32], reach: usize) -> Vec<f32> {
    let around = |i: usize| i.saturating_sub(reach)..(i + reach + 1).min(of.len());
    let lowest: Vec<f32> = (0..of.len()).map(|i| of[around(i)].iter().copied().fold(f32::MAX, f32::min)).collect();
    // Averaged over the same reach, every term is the lowest of a stretch
    // that includes this frame.
    let once: Vec<f32> = (0..of.len()).map(|i| lowest[around(i)].iter().sum::<f32>() / around(i).len() as f32).collect();
    once
}

/// Whether a point is inside something solid, or outside the map: walls seen
/// from there show their back. The mesh has holes, so many ways are asked.
pub fn inside(world: &World, at: V3) -> bool {
    let (mut front, mut back) = (0, 0);
    for i in 0..48 {
        let up = 1.0 - (i as f32 + 0.5) / 24.0;
        let flat = (1.0 - up * up).sqrt();
        let turn = i as f32 * 2.399_963;
        let way = [flat * turn.cos(), flat * turn.sin(), up];
        if let Some(stop) = world.ray(at, way, 1e5) {
            let [a, b, c] = world.corners(stop.triangle);
            if dot(cross(sub(b, a), sub(c, a)), way) < 0.0 { front += 1 } else { back += 1 }
        }
    }
    back * 10 > (front + back) * 3
}

/// What a program finds wrong with a film's cameras.
#[derive(Debug, Clone, Default)]
pub struct Checks {
    pub frames: usize,
    pub inside: usize,
    pub too_close: usize,
    /// Frames on which no part of the hero, or of the one fought, is seen
    /// although the shot is about them.
    pub hero_hidden: usize,
    pub longest_hidden: usize,
    pub other_hidden: usize,
    /// Frames on which they are outside the free part of the picture.
    pub hero_outside: usize,
    pub other_outside: usize,
    pub cuts: usize,
    /// The shortest shot, in seconds.
    pub shortest: f32,
    /// Units per second and degrees per second between cuts.
    pub fastest_move: f32,
    pub fastest_turn: f32,
    /// The largest change of the camera's turning in one frame, in degrees.
    pub jolt: f32,
    pub nearest_body: f32,
}

/// Looks at every frame of a film for mistakes.
pub fn check(plan: &Plan, takes: &[Take], world: &World, filmed: &Filmed) -> Checks {
    let stage = Stage::new(plan, takes);
    let mut out = Checks { frames: filmed.cameras.len(), nearest_body: f32::MAX, ..Checks::default() };
    let mut hidden = 0;
    let mut long = 0;
    let mut shortest = usize::MAX;
    let mut before: Option<(Camera, f32)> = None;
    for shot in &filmed.shots {
        let hero = takes[shot.take].replay.player_index(plan.hero).unwrap_or(0);
        if shot.cut {
            out.cuts += usize::from(shot.frames.start > 0);
            if long > 0 {
                shortest = shortest.min(long);
            }
            (before, long, hidden) = (None, 0, 0);
        }
        long += shot.frames.len();
        for frame in shot.frames.clone() {
            let camera = filmed.cameras[frame];
            out.inside += usize::from(inside(world, camera.eye));
            out.too_close += usize::from(world.room(camera.eye, CLOSEST) < CLOSEST);
            let seen = |p: &Pose| [head(p), chest(p)].iter().any(|at| world.sees(camera.eye, *at));
            let subject = |player: u8| stage.pose(frame, player).map(|p| (seen(p), free(on_screen(&camera, head(p)))));
            let (sees, inside) = subject(hero).unwrap_or((true, true));
            hidden = if sees { 0 } else { hidden + 1 };
            out.hero_hidden += usize::from(!sees);
            out.longest_hidden = out.longest_hidden.max(hidden);
            out.hero_outside += usize::from(!inside);
            if let Some(other) = shot.with.filter(|w| *w != hero).or((shot.on != hero).then_some(shot.on)) {
                let (sees, inside) = subject(other).unwrap_or((true, true));
                out.other_hidden += usize::from(!sees);
                out.other_outside += usize::from(!inside);
            }
            for (p, pose) in stage.poses[frame].iter().enumerate() {
                if let Some(pose) = pose.as_ref().filter(|_| stage.alive[frame][p]) {
                    out.nearest_body = out.nearest_body.min(length(sub(chest(pose), camera.eye)));
                }
            }
            let turned = |a: &Camera, b: &Camera| {
                dot(unit(sub(a.target, a.eye)), unit(sub(b.target, b.eye))).clamp(-1.0, 1.0).acos().to_degrees()
            };
            let turn = before.map_or(0.0, |(b, _)| turned(&b, &camera));
            if let Some((b, last)) = before {
                out.fastest_move = out.fastest_move.max(length(sub(camera.eye, b.eye)) * FPS as f32);
                out.fastest_turn = out.fastest_turn.max(turn * FPS as f32);
                out.jolt = out.jolt.max((turn - last).abs());
            }
            before = Some((camera, turn));
        }
    }
    out.shortest = shortest.min(long.max(1)) as f32 / FPS as f32;
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A room 600 wide and 300 high, walls facing inwards.
    fn room() -> World {
        let (a, b, h) = (0.0, 600.0, 300.0);
        let points = vec![[a, a, 0.0], [b, a, 0.0], [b, b, 0.0], [a, b, 0.0], [a, a, h], [b, a, h], [b, b, h], [a, b, h]];
        let square = |p: [u32; 4]| [[p[0], p[1], p[2]], [p[0], p[2], p[3]]];
        let sides = [[0, 1, 2, 3], [7, 6, 5, 4], [4, 5, 1, 0], [5, 6, 2, 1], [6, 7, 3, 2], [7, 4, 0, 3]];
        World::new(points, sides.into_iter().flat_map(square).collect())
    }

    #[test]
    fn walls_show_their_back_from_outside() {
        assert!(!inside(&room(), [300.0, 200.0, 60.0]));
        assert!(inside(&room(), [-20.0, 200.0, 60.0]));
    }

    #[test]
    fn a_smooth_row_stays_below_the_one_it_is_made_from() {
        let of: Vec<f32> = (0..100).map(|i| if (40..45).contains(&i) { 50.0 } else { 160.0 }).collect();
        let soft = below(&of, 9);
        assert!(soft.iter().zip(&of).all(|(s, o)| s <= &(o + 1e-3)));
        assert!(soft.windows(2).all(|w| (w[1] - w[0]).abs() < 8.0));
    }

    #[test]
    fn two_players_fit_into_the_free_part_of_the_picture() {
        for turn in [20.0, -40.0] {
            let me = [0.0, 0.0, 64.0];
            let eye = add(me, scale(pointing(180.0 + turn, 18.0), 170.0));
            assert!(pair(eye, me, [900.0, 0.0, 64.0]).fits);
        }
    }
}
