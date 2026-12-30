//! Films a plan: where every frame is seen from.
//!
//! A film is a row of shots. Each hangs the camera on an arm that starts at
//! a player's head, points some way and is as long as the walls allow: a
//! camera that comes to its place through free space can't end up in a wall
//! or behind one, and always sees the player it hangs on. Three times a second
//! every way to point the arm is judged by what it shows, and the film takes
//! the row of ways that shows the most while turning the least. Neighbouring
//! shots on the same player run into each other; only a new subject or a jump
//! in time cuts. The view from above hangs on nobody and stands still.

use std::collections::HashMap;
use std::ops::Range;

use rayon::prelude::*;

use serde::Serialize;

use crate::sound::{music::Score, story::Story};
use crate::plan::{Camera, FPS, Line, Part, Plan};
use crate::take::{Pose, Take};
use crate::world::{V3, World, add, cross, dot, length, scale, sub, unit};

/// TODO: the shape of the plan; every framing here is still meant for a tall picture.
const TALL: f32 = 1080.0 / 1920.0;

/// The camera keeps this far from walls, in game units; checked is less.
const MARGIN: f32 = 11.0;
pub const CLOSEST: f32 = 8.0;
/// The parts of the picture that TikTok's buttons and the captions cover.
pub const COVERED_TOP: f32 = 0.15;
pub const COVERED_BOTTOM: f32 = 0.22;
/// People are kept this far from the sides.
const SIDE: f32 = 0.08;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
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
    /// From one spot, turning after the hero as they pass.
    Watch,
}

/// Film without a change of subject.
#[derive(Debug, Clone, PartialEq, Serialize)]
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
    let mut shots = shots(plan, takes, world, &stage);
    on_the_beat(&mut shots, &Score::write(&Story::of(plan, takes, &[])).beats());
    let set = Set { plan, takes, world, stage: &stage };
    let hero = |shot: &Shot| takes[shot.take].replay.player_index(plan.hero).unwrap_or(0);
    let chase = |shot: &Shot| Shot { view: View::Chase, on: hero(shot), with: None, ..shot.clone() };
    // Shots of an enemy worth showing though the hero isn't in their sight.
    let mut closer: Vec<bool> = vec![];
    for mut shot in std::mem::take(&mut shots) {
        // The model view needs open sky; indoors, show the one who waits and
        // then the one who comes.
        if shot.view == View::Model {
            let (_, score) = set.best_above(&shot);
            if score >= 0.55 {
                closer.push(false);
                shots.push(shot);
                continue;
            }
            let Range { start, end } = shot.frames;
            let middle = if end - start > seconds(3.0) { start + (end - start) / 2 } else { start };
            if let Some(enemy) = shot.with.filter(|_| middle > start) {
                shots.push(Shot { frames: start..middle, view: View::Reveal, on: enemy, with: Some(shot.on), ..shot.clone() });
                closer.push(true);
            }
            shot = Shot { frames: middle..end, cut: shot.cut || middle > start, ..chase(&shot) };
        }
        // An enemy waiting for someone who isn't in sight says little.
        if shot.view == View::Reveal && stage.alive[shot.frames.start][usize::from(hero(&shot))] {
            let frames = || shot.frames.clone().step_by(5);
            let met = frames().filter(|&f| shot.with.is_some_and(|w| meet(world, &stage, f, shot.on, w))).count();
            if met * 2 < frames().count() {
                shot = chase(&shot);
            }
        }
        closer.push(false);
        shots.push(shot);
    }
    let mut filmed = Filmed::default();
    let mut opening = None;
    let mut i = 0;
    while i < shots.len() {
        let n = 1 + shots[i..].windows(2).take_while(|w| joins(&w[0], &w[1])).count();
        // The last shot leads back to the film's first picture.
        let again = opening.filter(|_| set.part(&shots[i]) == Part::Outro && shots[i].on == filmed.shots[0].on);
        let mut row = set.row(&shots[i..i + n], again);
        let weak = row.score < 0.45 && matches!(shots[i].view, View::Portrait | View::Reveal);
        if weak && !closer[i] && stage.alive[shots[i].frames.start][usize::from(hero(&shots[i]))] {
            let other = set.row(&[chase(&shots[i])], None);
            if other.score > row.score {
                row = other;
            }
        }
        row = set.improved(row, again);
        opening = opening.or(row.opening);
        if let (Some(before), Some(first)) = (filmed.shots.last(), row.shots.first_mut()) {
            first.cut |= !joins(before, first);
        }
        filmed.shots.extend(row.shots);
        filmed.cameras.extend(row.cameras);
        i += n;
    }
    filmed
}

/// Moves changes of view within a scene onto the nearest beat of the music.
fn on_the_beat(shots: &mut [Shot], beats: &[f32]) {
    for i in 1..shots.len() {
        let (before, after) = (shots[i - 1].frames.clone(), shots[i].frames.clone());
        let nearest = beats.iter().map(|b| (b * FPS as f32).round() as usize).min_by_key(|b| b.abs_diff(after.start));
        let room = |at: &usize| at.abs_diff(after.start) <= 6 && *at >= before.start + seconds(0.8) && at + seconds(0.8) <= after.end;
        if let Some(at) = nearest.filter(room).filter(|_| !shots[i].cut) {
            (shots[i - 1].frames.end, shots[i].frames.start) = (at, at);
        }
    }
}

/// Whether one shot can run into the next.
fn joins(a: &Shot, b: &Shot) -> bool {
    !b.cut && a.on == b.on && [a, b].iter().all(|s| !matches!(s.view, View::Model | View::Portrait | View::Watch))
}

/// `new` put in the place of what the shots showed then. What would be left
/// over as a flash goes with it.
fn spliced(shots: &[Shot], mut new: Shot) -> Vec<Shot> {
    let least = seconds(0.8);
    for shot in shots {
        let (a, b) = (shot.frames.start, shot.frames.end);
        if a < new.frames.start && new.frames.start < b && new.frames.start - a < least {
            new.frames.start = a;
        }
        if a < new.frames.end && new.frames.end < b && b - new.frames.end < least {
            new.frames.end = b;
        }
    }
    let mut out: Vec<Shot> = vec![];
    for shot in shots.iter().filter(|s| s.frames.start < new.frames.start) {
        out.push(Shot { frames: shot.frames.start..shot.frames.end.min(new.frames.start), ..shot.clone() });
    }
    let end = new.frames.end;
    out.push(Shot { cut: true, ..new });
    for (i, shot) in shots.iter().filter(|s| s.frames.end > end).enumerate() {
        out.push(Shot { frames: shot.frames.start.max(end)..shot.frames.end, cut: shot.cut || i == 0, ..shot.clone() });
    }
    out
}

/// A shot in pieces, each after the first starting with a cut.
fn split(shot: &Shot, cuts: &[usize]) -> Vec<Shot> {
    let mut out = vec![shot.clone()];
    for &cut in cuts {
        let last = out.last_mut().expect("starts with one");
        if cut == last.frames.start {
            last.cut = true;
        } else if last.frames.contains(&cut) {
            let rest = Shot { frames: cut..last.frames.end, cut: true, ..last.clone() };
            last.frames.end = cut;
            out.push(rest);
        }
    }
    out
}

/// Where everyone is on each frame. The dead stay where they fell.
struct Stage {
    ticks: Vec<f64>,
    scenes: Vec<usize>,
    /// By frame, then player.
    poses: Vec<Vec<Option<Pose>>>,
    alive: Vec<Vec<bool>>,
    /// The hero's kills and deaths on film, in order.
    fights: Vec<Fight>,
}

/// A kill by or of the hero on film: the first frame after it, and the other
/// one in it.
#[derive(Debug, Clone, Copy)]
struct Fight {
    frame: usize,
    other: u8,
    /// The hero won it.
    won: bool,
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
        let mut stage = Stage { ticks: vec![], scenes: vec![], poses: vec![], alive: vec![], fights: vec![] };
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
            if frame == 0 || stage.scenes[frame - 1] != index {
                continue;
            }
            let hero = take.replay.player_index(plan.hero);
            for kill in take.replay.kills.iter().filter(|k| f64::from(k.tick) > stage.ticks[frame - 1] && f64::from(k.tick) <= tick) {
                match kill.killer {
                    Some(killer) if Some(killer) == hero && killer != kill.victim => stage.fights.push(Fight { frame, other: kill.victim, won: true }),
                    Some(killer) if Some(kill.victim) == hero && killer != kill.victim => stage.fights.push(Fight { frame, other: killer, won: false }),
                    _ => {}
                }
            }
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
fn shots(plan: &Plan, takes: &[Take], world: &World, stage: &Stage) -> Vec<Shot> {
    let mut shots = vec![];
    let mut from = 0;
    while from < stage.scenes.len() {
        let index = stage.scenes[from];
        let to = from + stage.scenes[from..].iter().take_while(|s| **s == index).count();
        scene_shots(plan, takes, world, stage, index, from..to, &mut shots);
        from = to;
    }
    shots
}

/// The part of the film a shot is in.
fn part_of(plan: &Plan, stage: &Stage, shot: &Shot) -> Part {
    plan.scenes[stage.scenes[shot.frames.start]].part
}

fn scene_shots(plan: &Plan, takes: &[Take], world: &World, stage: &Stage, index: usize, frames: Range<usize>, out: &mut Vec<Shot>) {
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
                // The two come into one picture shortly before they see each other.
                let early = beat.frame.saturating_sub(seconds(2.2)).max(free);
                let meets = (early..beat.frame).find(|&f| meet(world, stage, f, hero, beat.other)).unwrap_or(beat.frame);
                let duel = meets.saturating_sub(seconds(0.4)).min(beat.frame.saturating_sub(seconds(0.8))).max(free);
                if duel >= free + seconds(2.4) {
                    paint(duel - seconds(1.3)..duel, (View::Reveal, beat.other, Some(hero)));
                }
                let died = !stage.alive[beat.frame][usize::from(hero)];
                let mut stop = beat.frame + seconds(1.6);
                if until < stop + seconds(3.0) {
                    stop = until.min(beat.frame + seconds(3.0));
                }
                if died {
                    // The hero is down: over to who did it.
                    paint(duel..frames.end, (View::Duel, hero, Some(beat.other)));
                    paint(beat.frame + seconds(0.9)..frames.end, (View::Reveal, beat.other, Some(hero)));
                    break;
                }
                paint(duel..stop, (View::Duel, hero, Some(beat.other)));
                if until > stop + seconds(5.0) || (until == frames.end && until > stop + seconds(1.2)) {
                    paint(stop..stop + seconds(3.0), (View::Portrait, hero, None));
                }
                free = stop;
            }
            let second = out.iter().any(|s| s.take == scene.take && part_of(plan, stage, s) == Part::Mistake);
            if let Some(death) = beats.iter().find(|b| second && !stage.alive[b.frame][usize::from(hero)]) {
                // Seen once more: first where everyone is, then from the other side.
                let middle = frames.start + (death.frame - frames.start) * 11 / 20;
                paint(frames.start..middle, (View::Model, hero, Some(death.other)));
                paint(middle..frames.end, (View::Reveal, death.other, Some(hero)));
            } else if scene.part == Part::Mistake {
                let here = |l: &&Line| l.part_of == Some(Part::Mistake) && l.start >= scene.start && l.start < scene.end;
                // First the hero; where everyone is once it matters.
                let opening = |l: &&Line| l.about.is_none();
                for line in plan.lines.iter().filter(here).skip_while(opening) {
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
    let mut runs: Vec<(Range<usize>, (View, u8, Option<u8>))> = vec![];
    for (i, view) in views.iter().enumerate() {
        match runs.last_mut() {
            Some((range, last)) if last == view => range.end = i + 1,
            _ => runs.push((i..i + 1, *view)),
        }
    }
    // Too short a shot goes to the one before it, or after it if it is the first.
    while runs.len() > 1 {
        let Some(i) = runs.iter().position(|(range, _)| range.len() < seconds(0.8)) else { break };
        let (range, _) = runs.remove(i);
        match i.checked_sub(1) {
            Some(before) => runs[before].0.end = range.end,
            None => runs[0].0.start = range.start,
        }
    }
    for (i, (range, (view, on, with))) in runs.into_iter().enumerate() {
        let frames = frames.start + range.start..frames.start + range.end;
        out.push(Shot { frames, view, take: scene.take, on, with, cut: i == 0 });
    }
}

/// Whether two players could see each other.
fn meet(world: &World, stage: &Stage, frame: usize, a: u8, b: u8) -> bool {
    matches!((stage.pose(frame, a), stage.pose(frame, b)), (Some(a), Some(b)) if world.sees(head(a), head(b)) || world.sees(head(a), chest(b)))
}

/// Frames between two choices of how to hold the arm.
const CHOICE: usize = 6;
/// The steps between the ways to point the arm, in degrees around z.
const AROUND: f32 = 15.0;
const UPS: [f32; 5] = [4.0, 14.0, 26.0, 40.0, 56.0];
/// What a cut to another angle of the same player costs, in good pictures:
/// less each time the film turned out bad.
const CUT_COSTS: [f32; 6] = [3.0, 3.0, 2.0, 2.0, 1.0, 0.7];

/// How the arm is held: degrees around z and up, and its length.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Hold {
    turn: f32,
    up: f32,
    arm: f32,
}

/// All the ways there are to choose from.
fn ways() -> Vec<Hold> {
    (0..24).flat_map(|i| UPS.map(|up| Hold { turn: i as f32 * AROUND, up, arm: 160.0 })).collect()
}

/// Shots filmed, and how good they are.
struct Filming {
    shots: Vec<Shot>,
    cameras: Vec<Camera>,
    score: f32,
    opening: Hold,
}

/// Shots filmed one after the other.
struct Row {
    shots: Vec<Shot>,
    cameras: Vec<Camera>,
    score: f32,
    opening: Option<Hold>,
}

/// Ways found bad once they were filmed, by choice and way: what they cost.
type Bans = HashMap<(usize, usize), f32>;

/// Everything there is to film.
struct Set<'a> {
    plan: &'a Plan,
    takes: &'a [Take],
    world: &'a World,
    stage: &'a Stage,
}

impl Set<'_> {
    fn part(&self, shot: &Shot) -> Part {
        part_of(self.plan, self.stage, shot)
    }

    fn head(&self, frame: usize, player: u8) -> V3 {
        self.stage.pose(frame, player).map_or([0.0; 3], head)
    }

    /// The place the model view turns around: the middle of where the people
    /// it is about are during the shot.
    fn centre(&self, shot: &Shot) -> V3 {
        let (mut sum, mut count) = ([0.0; 3], 0.0);
        for frame in shot.frames.clone().step_by(10) {
            for player in [Some(shot.on), shot.with].into_iter().flatten() {
                sum = add(sum, self.head(frame, player));
                count += 1.0;
            }
        }
        scale(sum, 1.0 / f32::max(count, 1.0))
    }

    /// Where the model view is seen from.
    fn above(&self, shot: &Shot, centre: V3, hold: Hold, frame: usize) -> V3 {
        let gone = (frame - shot.frames.start) as f32 / FPS as f32 * 3.0;
        add(centre, scale(pointing(hold.turn + gone, hold.up), hold.arm))
    }

    /// How good a model view would be: it hangs on nobody, so it has to be
    /// proven clear of walls, and has to see everyone it is about.
    fn score_above(&self, shot: &Shot, centre: V3, hold: Hold) -> f32 {
        let mut score = 0.0;
        let mut count = 0.0;
        for frame in shot.frames.clone().step_by(9) {
            let eye = self.above(shot, centre, hold, frame);
            if self.world.room(eye, 3.0 * MARGIN) < 2.0 * MARGIN {
                return -1.0;
            }
            let people = [Some(shot.on), shot.with];
            let people: Vec<&Pose> = people.iter().flatten().filter_map(|p| self.stage.pose(frame, *p)).collect();
            let seen = people.iter().filter(|p| self.world.sees(eye, head(p)) && self.world.sees(eye, chest(p))).count();
            let fov = match people[..] {
                [a, b] => pair(eye, head(a), head(b)).fov,
                _ => 45.0,
            };
            score += seen as f32 / people.len().max(1) as f32 - (fov - 45.0).max(0.0) * 0.012;
            count += 1.0;
        }
        if inside(self.world, self.above(shot, centre, hold, shot.frames.start)) {
            return -1.0;
        }
        score / f32::max(count, 1.0) - 0.0002 * hold.arm
    }

    /// Who else a frame has to show: in a row of fights, the next one, until
    /// just after it is over.
    fn other(&self, shot: &Shot, frame: usize) -> Option<u8> {
        if shot.view != View::Duel {
            return shot.with;
        }
        let here = |f: &&Fight| self.stage.scenes[f.frame] == self.stage.scenes[frame] && f.frame + 9 > frame && f.frame < frame + seconds(2.5);
        self.stage.fights.iter().find(here).map(|f| f.other).or(shot.with)
    }

    /// Whether a frame is at a fight's end or just before it: what matters most.
    fn decisive(&self, frame: usize) -> bool {
        self.stage.fights.iter().any(|f| f.frame < frame + 20 && f.frame + 4 > frame)
    }

    /// Which way the arm points by itself, in degrees around z.
    fn way(&self, shot: &Shot, frame: usize) -> f32 {
        let yaw = |f: usize, p: u8| self.stage.pose(f, p).map_or(0.0, |p| p.yaw);
        match (shot.view, self.other(shot, frame)) {
            (View::Portrait, _) => yaw(shot.frames.start, shot.on),
            (View::Duel | View::Reveal, Some(with)) => {
                let away = sub(self.head(frame, shot.on), self.head(frame, with));
                if away[0].hypot(away[1]) < 40.0 { yaw(frame, shot.on) + 180.0 } else { away[1].atan2(away[0]).to_degrees() }
            }
            _ => yaw(frame, shot.on) + 180.0,
        }
    }

    /// Degrees the camera has gone around by itself at a frame: pictures that
    /// nearly stand still stay alive.
    fn drift(&self, start: usize, frame: usize) -> f32 {
        let normal = self.takes[self.plan.scenes[self.stage.scenes[frame]].take].replay.tickrate / FPS as f32;
        let slow = (start + 1..=frame).filter(|&f| self.stage.ticks[f] - self.stage.ticks[f - 1] < f64::from(normal) * 0.7).count();
        slow as f32 / FPS as f32 * 6.0
    }

    /// The best place to look down from, and how good it is.
    fn best_above(&self, shot: &Shot) -> (Hold, f32) {
        let centre = self.centre(shot);
        let mut best = (Hold { turn: 0.0, up: 60.0, arm: 1000.0 }, f32::MIN);
        for turn in (0..360).step_by(20) {
            for up in [42.0, 54.0, 66.0] {
                for arm in [1500.0, 1100.0, 800.0, 550.0, 400.0] {
                    let hold = Hold { turn: turn as f32, up, arm };
                    let score = self.score_above(shot, centre, hold);
                    if score > best.1 {
                        best = (hold, score);
                    }
                }
            }
        }
        best
    }

    /// How the arm is held through shots that run into each other, chosen
    /// every [`CHOICE`] frames, and how good the pictures are on average.
    /// The arm moves step by step past the ways in between, so it doesn't
    /// swing through a wall; if there is no good way round, it cuts.
    fn holds(&self, shots: &[Shot], again: Option<Hold>, bans: &Bans, cut_costs: f32) -> (Vec<(Hold, bool)>, f32) {
        let ways = ways();
        let (start, end) = (shots[0].frames.start, shots[shots.len() - 1].frames.end);
        let at: Vec<usize> = (start..end).step_by(CHOICE).collect();
        // The best sum of scores up to each choice, for each way, and the way before it.
        let mut sums: Vec<f32> = vec![0.0; ways.len()];
        let mut back: Vec<Vec<(usize, bool)>> = vec![];
        let mut since = vec![0; ways.len()];
        let mut before = vec![0.0f32; ways.len()];
        for (n, &frame) in at.iter().enumerate() {
            let shot = shots.iter().find(|s| s.frames.contains(&frame)).unwrap_or(&shots[0]);
            let drift = self.drift(start, frame);
            let (scores, arms): (Vec<f32>, Vec<f32>) = ways.par_iter().map(|w| self.score(shot, Hold { turn: w.turn + drift, ..*w }, frame)).unzip();
            let turning = |a: &Hold, b: &Hold| {
                let (turn, up) = (wrap(a.turn - b.turn).abs() / AROUND, (a.up - b.up).abs() / AROUND);
                0.02 * (turn + up) + 0.03 * (turn * turn + up * up)
            };
            let top = (0..ways.len()).max_by(|a, b| sums[*a].total_cmp(&sums[*b])).unwrap_or(0);
            let mut next = vec![0.0; ways.len()];
            let mut from = vec![(0, false); ways.len()];
            let mut lasted = vec![0; ways.len()];
            for (b, way) in ways.iter().enumerate() {
                let come = |a: &usize| sums[*a] - if n == 0 { 0.0 } else { turning(&ways[*a], way) + 0.004 * (before[*a] - arms[b]).abs() };
                let near = (0..ways.len()).filter(|a| wrap(ways[*a].turn - way.turn).abs() < 2.5 * AROUND);
                let a = near.max_by(|a, b| come(a).total_cmp(&come(b))).unwrap_or(b);
                // A new angle has to be a different one, and nothing flashes by.
                let long = since[top] * CHOICE > seconds(1.2) && at.len() - n > seconds(1.2) / CHOICE;
                let other = wrap(ways[top].turn - way.turn).abs() >= 30.0;
                let jumps = n > 0 && long && other && sums[top] - cut_costs > come(&a);
                (next[b], from[b]) = if jumps { (sums[top] - cut_costs, (top, true)) } else { (come(&a), (a, false)) };
                next[b] += scores[b] - bans.get(&(n, b)).copied().unwrap_or(0.0);
                lasted[b] = if jumps { 0 } else { since[from[b].0] + 1 };
                if let Some(again) = again.filter(|_| n + 1 == at.len()) {
                    next[b] -= 5.0 * turning(&Hold { turn: way.turn + drift, ..*way }, &again);
                }
            }
            since = lasted;
            before = arms;
            sums = next;
            back.push(from);
        }
        let mut way = (0..ways.len()).max_by(|a, b| sums[*a].total_cmp(&sums[*b])).unwrap_or(0);
        let average = sums[way] / at.len() as f32;
        let mut holds = vec![];
        for (from, &frame) in back.iter().zip(&at).rev() {
            let (before, cut) = from[way];
            holds.push((Hold { turn: ways[way].turn + self.drift(start, frame), ..ways[way] }, cut));
            way = before;
        }
        holds.reverse();
        (holds, average)
    }

    /// How good a picture one frame would be, from about 0 to 1, and how long
    /// the arm is.
    fn score(&self, shot: &Shot, hold: Hold, frame: usize) -> (f32, f32) {
        let from = self.head(frame, shot.on);
        let off = wrap(hold.turn - self.way(shot, frame)).abs();
        let arm = self.reach(from, pointing(hold.turn, hold.up), hold.arm);
        let eye = add(from, scale(pointing(hold.turn, hold.up), arm));
        // A long arm shows more; one shorter than a step only shows a neck.
        let mut score = (arm / hold.arm).min(1.0) * 0.5 - ((115.0 - arm) / 60.0).clamp(0.0, 1.0) * 1.3;
        score -= (off - if shot.view == View::Portrait { 60.0 } else { 30.0 }).max(0.0) * 0.004;
        score -= 0.0025 * (hold.up - 14.0).abs();
        let near = self.stage.poses[frame].iter().enumerate().filter(|(p, _)| self.stage.alive[frame][*p] && *p != usize::from(shot.on));
        let nearest = near.filter_map(|(_, p)| p.as_ref()).map(|p| length(sub(chest(p), eye))).fold(f32::MAX, f32::min);
        score -= ((110.0 - nearest) / 60.0).clamp(0.0, 1.0) * 0.6;
        let take = &self.takes[shot.take];
        let tick = self.stage.ticks[frame] as i32;
        let clouded = take.replay.smokes.iter().any(|s| tick >= s.start && tick < s.end && length(sub([s.x, s.y, s.z + 60.0], eye)) < 180.0);
        score -= 0.5 * f32::from(u8::from(clouded));
        let Some(with) = self.other(shot, frame).and_then(|w| self.stage.pose(frame, w)) else { return (score + 0.5, arm) };
        let seen = [head(with), chest(with), add(with.at, [0.0, 0.0, 6.0])].iter().filter(|p| self.world.sees(eye, **p)).count();
        if seen == 0 {
            return (score + 0.1, arm);
        }
        let pair = pair(eye, from, head(with));
        score += 0.3 * seen as f32 / 3.0 + if pair.fits { 0.2 } else { 0.0 } - (pair.fov - 50.0).max(0.0) * 0.008;
        // One in front of the other hides them.
        score -= (6.0 - pair.apart).max(0.0) * 0.04;
        if self.decisive(frame) {
            score += if pair.shows { 0.8 } else { 0.0 } + if pair.fits { 0.4 } else { 0.0 };
        }
        (score, arm)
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

    /// The best spot to watch a player from. Wherever anyone stood in this
    /// round is free space, so those are the spots tried.
    fn best_spot(&self, shot: &Shot) -> (V3, f32) {
        let frames: Vec<usize> = shot.frames.clone().step_by(6).chain([shot.frames.end - 1]).collect();
        let people: Vec<&Pose> = frames.iter().filter_map(|&f| self.stage.pose(f, shot.on)).collect();
        let near = |at: V3| people.iter().map(|p| length(sub(head(p), at))).fold(f32::MAX, f32::min);
        let mut spots: Vec<V3> = vec![];
        for instant in self.takes[shot.take].instants.iter().step_by(24) {
            for pose in &instant.poses {
                let spot = add(pose.at, [0.0, 0.0, 58.0]);
                if (85.0..900.0).contains(&near(spot)) && spots.iter().all(|s| length(sub(*s, spot)) > 40.0) {
                    spots.push(spot);
                }
            }
        }
        let score = |spot: &V3| {
            if self.world.room(*spot, 2.0 * MARGIN) < 1.3 * MARGIN || inside(self.world, *spot) {
                return -1.0;
            }
            let seen = people.iter().filter(|p| self.world.sees(*spot, head(p)) && self.world.sees(*spot, chest(p))).count() as f32 / people.len() as f32;
            let crowd = frames.iter().any(|&f| self.stage.poses[f].iter().flatten().any(|p| length(sub(chest(p), *spot)) < 80.0));
            let far = people.iter().map(|p| length(sub(head(p), *spot))).sum::<f32>() / people.len() as f32;
            // How fast the camera would have to turn.
            let turn = people.windows(2).map(|w| dot(unit(sub(head(w[0]), *spot)), unit(sub(head(w[1]), *spot))).clamp(-1.0, 1.0).acos().to_degrees()).fold(0.0, f32::max);
            seen - if crowd { 0.5 } else { 0.0 } - (far - 260.0).abs() * 0.0004 - (turn - 8.0).max(0.0) * 0.03
        };
        let scored: Vec<(V3, f32)> = spots.par_iter().map(|s| (*s, score(s))).collect();
        scored.into_iter().max_by(|a, b| a.1.total_cmp(&b.1)).unwrap_or((self.head(shot.frames.start, shot.on), -1.0))
    }

    /// Films a player from one spot.
    fn look_after(&self, shot: &Shot, eye: V3) -> Vec<Camera> {
        let heads: Vec<V3> = shot.frames.clone().map(|f| self.head(f, shot.on)).collect();
        let aims: Vec<V3> = heads.iter().map(|h| sub(add(*h, [0.0, 0.0, -22.0]), eye)).collect();
        // The whole of them, large enough to follow.
        let fovs: Vec<f32> = aims.iter().map(|a| (2.0 * (85.0 / length(*a)).atan().to_degrees()).clamp(26.0, 72.0)).collect();
        let (aims, fovs) = (calm_aims(&aims, 4.0, 3.0), smooth(&fovs, 10.0));
        aims.into_iter().zip(fovs).map(|(aim, fov)| Camera { eye, target: add(eye, scale(unit(aim), 100.0)), roll: 0.0, fov }).collect()
    }

    /// Films a shot from above.
    fn look_down(&self, shot: &Shot, hold: Hold) -> Vec<Camera> {
        let centre = self.centre(shot);
        let mut eyes = vec![];
        let (mut aims, mut fovs) = (vec![], vec![]);
        for frame in shot.frames.clone() {
            let eye = self.above(shot, centre, hold, frame);
            let on = self.head(frame, shot.on);
            let (aim, fov) = match shot.with {
                Some(with) => { let p = pair(eye, on, self.head(frame, with)); (p.aim, p.fov) }
                None => (sub(on, eye), 40.0),
            };
            eyes.push(eye);
            aims.push(aim);
            // A slow push in keeps the picture alive.
            fovs.push(fov.max(30.0) * (1.06 - 0.06 * (frame - shot.frames.start) as f32 / shot.frames.len() as f32));
        }
        let (aims, fovs) = (calm_aims(&aims, 9.0, 1.5), smooth(&fovs, 9.0));
        eyes.into_iter().zip(aims).zip(fovs).map(|((eye, aim), fov)| Camera { eye, target: add(eye, scale(unit(aim), 100.0)), roll: 0.0, fov }).collect()
    }

    /// Films shots in a row, whether they run into each other or not.
    fn row(&self, shots: &[Shot], again: Option<Hold>) -> Row {
        let mut row = Row { shots: vec![], cameras: vec![], score: 0.0, opening: None };
        let mut i = 0;
        while i < shots.len() {
            let n = 1 + shots[i..].windows(2).take_while(|w| joins(&w[0], &w[1])).count();
            let from = row.shots.len();
            if matches!(shots[i].view, View::Model | View::Watch) {
                let (cameras, score) = if shots[i].view == View::Model {
                    let (hold, score) = self.best_above(&shots[i]);
                    (self.look_down(&shots[i], hold), score)
                } else {
                    let (eye, score) = self.best_spot(&shots[i]);
                    (self.look_after(&shots[i], eye), score)
                };
                row.cameras.extend(cameras);
                row.shots.push(shots[i].clone());
                row.score += score;
            } else {
                let last = i + n == shots.len() && shots[i].on == shots[0].on;
                let filming = self.film(&shots[i..i + n], again.filter(|_| last));
                row.opening = row.opening.or(Some(filming.opening).filter(|_| i == 0));
                row.score += filming.score;
                row.shots.extend(filming.shots);
                row.cameras.extend(filming.cameras);
            }
            row.shots[from].cut |= i > 0;
            i += n;
        }
        row
    }

    /// What is wrong with shots as filmed: frames, and how much it matters.
    fn faults(&self, row: &Row) -> Vec<(usize, f32)> {
        let start = row.shots[0].frames.start;
        let mut faults = vec![];
        for shot in &row.shots {
            let hero = self.takes[shot.take].replay.player_index(self.plan.hero).unwrap_or(0);
            for frame in shot.frames.clone() {
                let i = frame - start;
                let first = shot.cut && frame == shot.frames.start;
                let mut weight = 0.0;
                if self.bad(shot.on, frame, &row.cameras, i, first) {
                    weight += 2.0;
                }
                if self.stage.alive[frame][usize::from(hero)] {
                    let at = self.head(frame, hero);
                    if self.world.sees(row.cameras[i].eye, at) && !free(on_screen(&row.cameras[i], at)) {
                        weight += 0.4;
                    }
                }
                let killed = self.stage.fights.iter().find(|f| f.won && f.frame == frame + 1);
                if let Some(fight) = killed.filter(|f| meet(self.world, self.stage, frame, hero, f.other)) {
                    let at = self.head(frame, fight.other);
                    let shows = on_screen(&row.cameras[i], at).is_some_and(|[x, y]| (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
                    if !shows || !self.world.sees(row.cameras[i].eye, at) {
                        weight += 40.0;
                    }
                }
                if weight > 0.0 {
                    faults.push((frame, weight));
                }
            }
        }
        faults
    }

    /// Where a row of shots has faults that filming it differently can't
    /// mend, shows that moment some other way.
    fn improved(&self, mut row: Row, again: Option<Hold>) -> Row {
        let part_take = |frame: usize| self.plan.scenes[self.stage.scenes[frame]].take;
        let sum = |faults: &[(usize, f32)]| faults.iter().map(|f| f.1).sum::<f32>();
        let (start, end) = (row.shots[0].frames.start, row.shots[row.shots.len() - 1].frames.end);
        let mut mended: Vec<usize> = vec![];
        for _ in 0..8 {
            let faults = self.faults(&row);
            let worst = faults.iter().filter(|f| mended.iter().all(|m| m.abs_diff(f.0) > 10)).max_by(|a, b| a.1.total_cmp(&b.1));
            let Some(&(at, weight)) = worst else { break };
            mended.push(at);
            // All the faults around it, and some room.
            let (mut from, mut to) = (at, at);
            for &(f, _) in faults.iter().filter(|f| f.0 > at) {
                if f <= to + 12 { to = f } else { break }
            }
            for &(f, _) in faults.iter().rev().filter(|f| f.0 < at) {
                if f + 12 >= from { from = f } else { break }
            }
            let kill = weight >= 40.0;
            from = from.min(at).saturating_sub(if kill { seconds(0.9) } else { 12 }).max(start);
            to = (to + if kill { seconds(0.7) } else { 12 }).min(end);
            let from = from.min(to.saturating_sub(seconds(1.1)).max(start));
            let to = to.max(from + seconds(1.1)).min(end);
            let Some(shot) = row.shots.iter().find(|s| s.frames.contains(&at)) else { break };
            let hero = self.takes[shot.take].replay.player_index(self.plan.hero).unwrap_or(0);
            let near = self.stage.fights.iter().filter(|f| self.stage.scenes[f.frame] == self.stage.scenes[at]);
            let later = self.stage.fights.iter().find(|f| f.frame > at && part_take(f.frame) == part_take(at));
            let enemy = near.min_by_key(|f| f.frame.abs_diff(at)).or(later).map(|f| f.other);
            let enemy = enemy.filter(|e| self.stage.pose(at, *e).is_some());
            let shot = Shot { frames: from..to, cut: true, ..shot.clone() };
            let mut ways = vec![
                Shot { view: View::Portrait, on: hero, with: None, ..shot.clone() },
                Shot { view: View::Chase, on: hero, with: None, ..shot.clone() },
                Shot { view: View::Model, on: hero, with: enemy, ..shot.clone() },
                Shot { view: View::Watch, on: hero, with: None, ..shot.clone() },
            ];
            if let Some(enemy) = enemy {
                ways.push(Shot { view: View::Reveal, on: enemy, with: Some(hero), ..shot.clone() });
                ways.push(Shot { view: View::Duel, on: hero, with: Some(enemy), ..shot.clone() });
            }
            ways.retain(|s| s.view != View::Model || self.best_above(s).1 >= 0.55);
            ways.retain(|s| s.view != View::Watch || self.best_spot(s).1 >= 0.6);
            // A cut more has to be worth it.
            let now = sum(&faults);
            let tried = ways.into_iter().map(|new| {
                let row = self.row(&spliced(&row.shots, new), again);
                (sum(&self.faults(&row)) + 1.0, row)
            });
            if let Some((better, mended)) = tried.min_by(|a, b| a.0.total_cmp(&b.0)).filter(|t| t.0 < now) {
                row = mended;
                if better <= 1.0 {
                    break;
                }
            }
        }
        row
    }

    /// Films shots that run into each other: chooses the ways, looks at the
    /// result, and chooses again without the ways that turned out bad.
    fn film(&self, shots: &[Shot], again: Option<Hold>) -> Filming {
        let (start, end) = (shots[0].frames.start, shots[shots.len() - 1].frames.end);
        let mut bans = Bans::new();
        let mut best: Option<(usize, Filming)> = None;
        for cut_costs in CUT_COSTS {
            let (holds, score) = self.holds(shots, again, &bans, cut_costs);
            // The cuts within: each stretch between them is filmed by itself.
            let mut cuts: Vec<usize> = (0..holds.len()).filter(|&k| holds[k].1).collect();
            let at: Vec<usize> = cuts.iter().map(|c| start + c * CHOICE).collect();
            let pieces: Vec<Shot> = shots.iter().flat_map(|s| split(s, &at)).collect();
            cuts.push(holds.len());
            let mut cameras = vec![];
            let mut from = 0;
            for to in cuts {
                let until = if to == holds.len() { end } else { start + to * CHOICE };
                let within = |s: &&Shot| s.frames.start >= start + from * CHOICE && s.frames.end <= until;
                let stretch: Vec<Shot> = pieces.iter().filter(within).cloned().collect();
                let holds: Vec<Hold> = holds[from..to].iter().map(|h| h.0).collect();
                cameras.extend(self.run(&stretch, &holds));
                from = to;
            }
            let bad: Vec<usize> = (0..cameras.len()).filter(|&i| self.bad(shots[0].on, start + i, &cameras, i, at.contains(&(start + i)))).collect();
            for &i in &bad {
                let n = i / CHOICE;
                let turn = holds[n].0.turn - self.drift(start, start + n * CHOICE);
                for (k, way) in ways().iter().enumerate() {
                    let off = (wrap(way.turn - turn).abs() + (way.up - holds[n].0.up).abs()) / AROUND;
                    for n in [n.saturating_sub(1), n, n + 1] {
                        *bans.entry((n, k)).or_default() += (1.5 - off).max(0.0) * 0.12;
                    }
                }
            }
            if best.as_ref().is_none_or(|(count, _)| bad.len() < *count) {
                best = Some((bad.len(), Filming { shots: pieces, cameras, score, opening: holds[0].0 }));
            }
            if bad.is_empty() {
                break;
            }
        }
        best.expect("filmed at least once").1
    }

    /// Whether a camera is too near somebody, or somewhere it can't be.
    fn bad(&self, on: u8, frame: usize, cameras: &[Camera], i: usize, first: bool) -> bool {
        let eye = cameras[i].eye;
        let unseen = |p: &Pose| !self.world.sees(eye, head(p)) && !self.world.sees(eye, chest(p));
        if self.stage.alive[frame][usize::from(on)] && self.stage.pose(frame, on).is_some_and(unseen) {
            return true;
        }
        let step = i.checked_sub(1).filter(|_| !first).map_or(0.0, |j| length(sub(eye, cameras[j].eye)));
        if step > 19.0 {
            return true;
        }
        let near = |(p, pose): (usize, &Option<Pose>)| {
            let least = if p == usize::from(on) { 75.0 } else { 45.0 };
            pose.as_ref().is_some_and(|pose| length(sub(if p == usize::from(on) { head(pose) } else { chest(pose) }, eye)) < least)
        };
        self.stage.poses[frame].iter().enumerate().any(near) || inside(self.world, eye)
    }

    /// Films a stretch without a cut.
    fn run(&self, shots: &[Shot], holds: &[Hold]) -> Vec<Camera> {
        let (start, end) = (shots[0].frames.start, shots[shots.len() - 1].frames.end);
        let of: Vec<&Shot> = shots.iter().flat_map(|s| s.frames.clone().map(move |_| s)).collect();
        let frames: Vec<usize> = (start..end).collect();
        let on = shots[0].on;
        let raw: Vec<V3> = frames.iter().map(|&f| self.head(f, on)).collect();
        let anchors: Vec<V3> = smooth_points(&raw, 3.0).into_iter().zip(&raw).map(|(soft, hard)| self.near(soft, *hard)).collect();

        // From one choice to the next, the short way round.
        let mut turns: Vec<f32> = vec![];
        for hold in holds {
            turns.push(turns.last().map_or(hold.turn, |t| t + wrap(hold.turn - t)));
        }
        let between = |of: &[f32], i: usize| {
            let (k, share) = (i / CHOICE, (i % CHOICE) as f32 / CHOICE as f32);
            let next = of[(k + 1).min(of.len() - 1)];
            of[k] + (next - of[k]) * share
        };
        let ups: Vec<f32> = holds.iter().map(|h| h.up).collect();
        let ways = calm(&(0..frames.len()).map(|i| between(&turns, i)).collect::<Vec<_>>(), 8.0, 3.2);
        let ups = smooth(&(0..frames.len()).map(|i| between(&ups, i)).collect::<Vec<_>>(), 9.0);
        let most = holds[0].arm;
        let arms: Vec<V3> = ways.iter().zip(&ups).map(|(w, u)| pointing(*w, *u)).collect();
        let clear: Vec<f32> = (0..frames.len()).map(|i| self.reach(anchors[i], arms[i], most)).collect();
        let lengths = below(&clear, 12);
        let eyes: Vec<V3> = (0..frames.len()).map(|i| self.clear(anchors[i], arms[i], lengths[i])).collect();
        let others: Vec<Option<V3>> = of.iter().zip(&frames).map(|(s, &f)| self.other(s, f).map(|w| self.head(f, w))).collect();
        let seen = |i: usize| self.other(of[i], frames[i]).and_then(|w| self.stage.pose(frames[i], w)).is_some_and(|p| self.world.sees(eyes[i], head(p)) || self.world.sees(eyes[i], chest(p)));
        let shares = smooth(&(0..frames.len()).map(|i| f32::from(u8::from(seen(i)))).collect::<Vec<_>>(), 9.0);
        let singles: Vec<(V3, f32)> = (0..frames.len()).map(|i| alone(eyes[i], anchors[i], of[i].view)).collect();
        let pairs: Vec<Option<Pair>> = (0..frames.len()).map(|i| others[i].map(|other| pair(eyes[i], anchors[i], other))).collect();
        let pushes = self.pushes(&of, start);
        // How much the picture may care for the other one before the subject
        // leaves its free part: found by looking, a few times over.
        let mut most = vec![1.0f32; frames.len()];
        let mut cameras = vec![];
        for _ in 0..8 {
            let most_now = below(&most, 7);
            let mut aims = vec![];
            let mut fovs = vec![];
            for (i, (aim, fov)) in singles.iter().enumerate() {
                let (mut aim, mut fov) = (unit(*aim), *fov);
                // The other one comes into the picture as they come into sight.
                if let Some(pair) = &pairs[i] {
                    let share = shares[i] * shares[i] * (3.0 - 2.0 * shares[i]) * most_now[i];
                    aim = add(scale(aim, 1.0 - share), scale(pair.aim, share));
                    fov += (pair.fov - fov) * share;
                }
                aims.push(aim);
                fovs.push(fov);
            }
            let (aims, fovs) = (calm_aims(&aims, 5.0, 3.0), smooth(&fovs, 6.0));
            let camera = |i: usize| {
                let target = add(eyes[i], scale(unit(aims[i]), 100.0));
                Camera { eye: eyes[i], target, roll: 0.0, fov: (fovs[i] * (1.0 - 0.13 * pushes[i] * most_now[i])).clamp(24.0, 88.0) }
            };
            cameras = (0..frames.len()).map(camera).collect::<Vec<_>>();
            let lost: Vec<usize> = (0..frames.len()).filter(|&i| !free(on_screen(&cameras[i], raw[i]))).collect();
            if lost.is_empty() {
                break;
            }
            lost.iter().for_each(|&i| most[i] = (most_now[i] - 0.2).max(0.0));
        }
        cameras
    }

    /// How far the camera pushes in: a jolt with each kill, that lets go
    /// slowly.
    fn pushes(&self, of: &[&Shot], start: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; of.len()];
        for i in 1..of.len() {
            let shot = of[i];
            let (a, b) = (self.stage.ticks[start + i - 1], self.stage.ticks[start + i]);
            let hero = self.takes[shot.take].replay.player_index(self.plan.hero).unwrap_or(0);
            let hit = self.takes[shot.take].replay.kills.iter().any(|k| {
                f64::from(k.tick) > a && f64::from(k.tick) <= b && (k.killer == Some(hero) || k.victim == hero)
            });
            if hit {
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
    /// Whether both are in the picture at all.
    shows: bool,
    /// Degrees between them.
    apart: f32,
}

/// Looks so that both are in the free part of the picture, as near as it can.
fn pair(eye: V3, a: V3, b: V3) -> Pair {
    let body = [0.0, 0.0, -30.0];
    // Shoulders and heads, seen from the camera.
    let (right, _) = across(unit(sub(a, eye)));
    let side = |p: V3, by: f32| add(add(p, [0.0, 0.0, -14.0]), scale(right, by));
    let top = |p: V3| add(p, [0.0, 0.0, 10.0]);
    let points = [top(a), add(a, body), side(a, 15.0), side(a, -15.0), top(b), add(b, scale(body, 1.6)), side(b, 15.0), side(b, -15.0)].map(|p| unit(sub(p, eye)));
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
        let wide = (high[0] - low[0]) / (2.0 * (1.0 - 2.0 * SIDE)) / TALL;
        let tall = (high[1] - low[1]) / (2.0 * (1.0 - COVERED_TOP - COVERED_BOTTOM));
        fov = 2.0 * wide.max(tall).atan().to_degrees();
        fov = fov.clamp(34.0, 82.0);
        let half = (fov / 2.0).to_radians().tan();
        let shift = [(low[0] + high[0]) / 2.0, (low[1] + high[1]) / 2.0 - half * (COVERED_BOTTOM - COVERED_TOP)];
        aim = unit(add(aim, add(scale(right, shift[0]), scale(up, shift[1]))));
    }
    let camera = Camera { eye, target: add(eye, scale(aim, 100.0)), roll: 0.0, fov };
    let shows = [a, b].iter().all(|p| on_screen(&camera, *p).is_some_and(|[x, y]| (0.02..=0.98).contains(&x) && (0.03..=0.97).contains(&y)));
    Pair { aim, fov, shows, fits: [a, b].iter().all(|p| free(on_screen(&camera, *p))), apart }
}

/// Looks at one player: from behind, a little past them.
fn alone(eye: V3, at: V3, view: View) -> (V3, f32) {
    let to = sub(at, eye);
    match view {
        View::Portrait => (add(to, [0.0, 0.0, -14.0]), 52.0),
        _ => {
            let flat = unit([to[0], to[1], 0.0]);
            (add(to, add(scale(flat, 110.0), [0.0, 0.0, -30.0])), 66.0)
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
    let (x, y) = (dot(to, right) / deep / half / TALL, dot(to, up) / deep / half);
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

/// Smooths directions until none turns by more than `most` degrees a frame.
fn calm_aims(of: &[V3], mut width: f32, most: f32) -> Vec<V3> {
    let of: Vec<V3> = of.iter().map(|a| unit(*a)).collect();
    loop {
        let soft = smooth_points(&of, width);
        let slowest = soft.windows(2).map(|w| dot(unit(w[0]), unit(w[1]))).fold(1.0, f32::min);
        if slowest >= most.to_radians().cos() || width > 45.0 {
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
#[derive(Debug, Clone, Default, Serialize)]
pub struct Checks {
    pub frames: usize,
    pub inside: usize,
    pub too_close: usize,
    /// Frames on which no part of the hero, or of the one fought, is seen
    /// although the shot is about them.
    pub hero_hidden: usize,
    /// Frames that show an enemy while the hero is out of sight, on purpose.
    pub enemy_alone: usize,
    pub longest_hidden: usize,
    pub other_hidden: usize,
    /// Frames on which their head is in sight but not in the free part of the picture.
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
    /// Frames on which the player the camera hangs on fills the picture.
    pub cramped: usize,
    /// Frames that move faster than 600 units per second.
    pub too_fast: usize,
    /// The hero's kills on film, those with a clear line to the victim, and
    /// of these the ones with the victim in the picture and in sight; and the
    /// same over the frames of the half second before.
    pub kills: usize,
    pub kills_open: usize,
    pub kills_shown: usize,
    pub before_open: usize,
    pub before_shown: usize,
    /// Film seconds of the kills that are not shown although they could be.
    pub kills_missed: Vec<f32>,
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
            let waits = shot.view == View::Reveal && !sees;
            out.enemy_alone += usize::from(waits);
            let sees = sees || waits || !stage.alive[frame][usize::from(hero)];
            hidden = if sees { 0 } else { hidden + 1 };
            out.hero_hidden += usize::from(!sees);
            out.longest_hidden = out.longest_hidden.max(hidden);
            out.hero_outside += usize::from(!inside && !waits && stage.alive[frame][usize::from(hero)]);
            if let Some(other) = shot.with.filter(|w| *w != hero).or((shot.on != hero).then_some(shot.on)) {
                let (sees, inside) = subject(other).unwrap_or((true, true));
                out.other_hidden += usize::from(!sees);
                out.other_outside += usize::from(sees && !inside);
            }
            for (p, pose) in stage.poses[frame].iter().enumerate() {
                if let Some(pose) = pose.as_ref().filter(|_| stage.alive[frame][p]) {
                    out.nearest_body = out.nearest_body.min(length(sub(chest(pose), camera.eye)));
                }
            }
            out.cramped += usize::from(stage.pose(frame, shot.on).is_some_and(|p| length(sub(head(p), camera.eye)) < 65.0));
            let turned = |a: &Camera, b: &Camera| {
                dot(unit(sub(a.target, a.eye)), unit(sub(b.target, b.eye))).clamp(-1.0, 1.0).acos().to_degrees()
            };
            let turn = before.map_or(0.0, |(b, _)| turned(&b, &camera));
            if let Some((b, last)) = before {
                out.fastest_move = out.fastest_move.max(length(sub(camera.eye, b.eye)) * FPS as f32);
                out.too_fast += usize::from(length(sub(camera.eye, b.eye)) * FPS as f32 > 600.0);
                out.fastest_turn = out.fastest_turn.max(turn * FPS as f32);
                out.jolt = out.jolt.max((turn - last).abs());
            }
            before = Some((camera, turn));
        }
    }
    for fight in stage.fights.iter().filter(|f| f.won) {
        let Some(hero) = takes[plan.scenes[stage.scenes[fight.frame]].take].replay.player_index(plan.hero) else { continue };
        let open = |f: usize| stage.scenes[f] == stage.scenes[fight.frame] && meet(world, &stage, f, hero, fight.other);
        let shown = |f: usize| {
            let camera = &filmed.cameras[f];
            let inside = |at: V3| on_screen(camera, at).is_some_and(|[x, y]| (0.0..=1.0).contains(&x) && (0.0..=1.0).contains(&y));
            stage.pose(f, fight.other).is_some_and(|p| [head(p), chest(p)].iter().any(|at| inside(*at) && world.sees(camera.eye, *at)))
        };
        let last = fight.frame - 1;
        out.kills += 1;
        out.kills_open += usize::from(open(last));
        out.kills_shown += usize::from(open(last) && shown(last));
        if open(last) && !shown(last) {
            out.kills_missed.push(last as f32 / FPS as f32);
        }
        for f in (last.saturating_sub(seconds(0.5))..last).filter(|&f| open(f)) {
            out.before_open += 1;
            out.before_shown += usize::from(shown(f));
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
