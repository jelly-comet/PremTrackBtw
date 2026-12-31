//! What one frame shows: who stands where and how they hold themselves, and
//! everything that flies, burns or lights up.
//!
//! [`Stage`] looks over a whole round once, so that every step a player takes
//! lands on one spot of the ground and stays there until the foot lifts.
//! [`Stage::moment`] then answers for any tick.

use std::collections::HashMap;

use cs2_analysis::replay::{BombAction, GrenadeKind, Side};

use crate::take::{Pose, Take};
use crate::world::{V3, add, dot, length, scale, sub};

/// What is held, as far as it shows from outside.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Hold {
    #[default]
    Rifle,
    /// An AK: wood instead of black.
    Wooden,
    Sniper,
    Smg,
    Shotgun,
    Heavy,
    Pistol,
    Knife,
    Grenade,
    Bomb,
}

impl Hold {
    /// From a weapon's name, as `ak47`, `weapon_ak47` or `AK-47`.
    pub fn of(weapon: Option<&str>) -> Hold {
        let name: String = weapon.unwrap_or("knife").to_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
        let is = |names: &[&str]| names.iter().any(|n| name.contains(n));
        if is(&["awp", "ssg", "scar", "g3sg", "scout"]) {
            Hold::Sniper
        } else if is(&["ak47", "galil"]) {
            Hold::Wooden
        } else if is(&["mac10", "mp9", "mp7", "mp5", "ump", "p90", "bizon"]) {
            Hold::Smg
        } else if is(&["nova", "xm1014", "sawed", "mag7"]) {
            Hold::Shotgun
        } else if is(&["negev", "m249"]) {
            Hold::Heavy
        } else if is(&["glock", "usp", "p2000", "p250", "deagle", "desert", "fiveseven", "tec9", "cz75", "elite", "berettas", "revolver", "r8", "taser", "zeus", "hkp"]) {
            Hold::Pistol
        } else if is(&["c4", "bomb"]) {
            Hold::Bomb
        } else if is(&["grenade", "flash", "smoke", "molotov", "incendiary", "decoy", "inferno"]) {
            Hold::Grenade
        } else if is(&["m4", "famas", "aug", "sg55", "sg553", "rifle"]) {
            Hold::Rifle
        } else {
            Hold::Knife
        }
    }

    pub fn is_gun(self) -> bool {
        !matches!(self, Hold::Knife | Hold::Grenade | Hold::Bomb)
    }
}

/// A foot: where its middle touches or hangs, which way it points, and how
/// far the heel is up, both angles in degrees.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Foot {
    pub at: V3,
    pub yaw: f32,
    pub heel: f32,
}

/// One person in the picture.
#[derive(Debug, Clone)]
pub struct Figure {
    pub player: u8,
    pub side: Side,
    pub hero: bool,
    /// Between the feet, exactly as the demo has it.
    pub at: V3,
    pub velocity: V3,
    /// Where they aim, and where their hips point, in degrees.
    pub yaw: f32,
    pub pitch: f32,
    pub hips: f32,
    pub crouch: f32,
    /// 1 while in the air.
    pub air: f32,
    /// How deep the knees give after landing, in game units.
    pub dip: f32,
    /// Up and down with the steps, in game units.
    pub bob: f32,
    /// How fast they speed up, in units per second per second, smoothed.
    pub push: V3,
    /// Left and right.
    pub feet: [Foot; 2],
    pub hold: Hold,
    /// 1 at the moment of a shot, fading to 0.
    pub recoil: f32,
    /// 1 at the moment of being hit, fading to 0.
    pub hurt: f32,
    pub scoped: bool,
    pub blinded: bool,
    pub helmet: bool,
    pub carries_bomb: bool,
    /// For the dead: seconds since, and which way (yaw) they fall.
    pub fallen: Option<(f32, f32)>,
}

impl Default for Figure {
    fn default() -> Figure {
        Figure {
            player: 0,
            side: Side::T,
            hero: false,
            at: [0.0; 3],
            velocity: [0.0; 3],
            yaw: 0.0,
            pitch: 0.0,
            hips: 0.0,
            crouch: 0.0,
            air: 0.0,
            dip: 0.0,
            bob: 0.0,
            push: [0.0; 3],
            feet: [Foot::default(); 2],
            hold: Hold::Rifle,
            recoil: 0.0,
            hurt: 0.0,
            scoped: false,
            blinded: false,
            helmet: true,
            carries_bomb: false,
            fallen: None,
        }
    }
}

/// A shot's streak. Where it stops is found by the renderer, which knows
/// the walls.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tracer {
    pub player: u8,
    pub yaw: f32,
    pub pitch: f32,
    /// Seconds since the shot.
    pub age: f32,
    /// Whom it hit, and where they were.
    pub hit: Option<V3>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Thrown {
    pub kind: GrenadeKind,
    pub at: V3,
    /// Where it was a moment ago, newest first.
    pub trail: Vec<V3>,
}

/// A smoke cloud: `grown` goes from 0 to 1 in its first second, `left` from
/// 1 to 0 in its last two.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cloud {
    pub at: V3,
    pub age: f32,
    pub grown: f32,
    pub left: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fire {
    pub at: V3,
    pub age: f32,
    pub grown: f32,
    pub left: f32,
}

/// A flashbang or a high-explosive grenade going off.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Burst {
    pub at: V3,
    pub age: f32,
    pub flash: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlantedBomb {
    pub at: V3,
    /// How bright its light is now, from 0 to 1.
    pub light: f32,
    /// Seconds since it went off.
    pub exploded: Option<f32>,
}

#[derive(Debug, Clone, Default)]
pub struct Moment {
    /// Seconds into the film, for what moves even while the round stands still.
    pub second: f32,
    /// Seconds into the round.
    pub seconds: f32,
    pub figures: Vec<Figure>,
    pub tracers: Vec<Tracer>,
    pub thrown: Vec<Thrown>,
    pub clouds: Vec<Cloud>,
    pub fires: Vec<Fire>,
    pub bursts: Vec<Burst>,
    pub bomb: Option<PlantedBomb>,
}

/// One player at one recorded tick, with what the ticks around it tell.
#[derive(Debug, Clone, Copy, Default)]
struct Beat {
    at: V3,
    velocity: V3,
    speed: f32,
    /// Steps taken so far; a whole number is one left and one right step.
    steps: f32,
    /// 1 when on the move, 0 when standing.
    going: f32,
    hips: f32,
    /// Where the feet of someone standing still point.
    stance: f32,
    air: f32,
    dip: f32,
    push: V3,
}

struct Track {
    /// The first recorded tick's place in the take's instants.
    first: usize,
    beats: Vec<Beat>,
}

/// A whole round, ready to be asked about any tick.
pub struct Stage {
    tracks: HashMap<u8, Track>,
    tick_seconds: f32,
}

fn mix(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}
fn mix3(a: V3, b: V3, t: f32) -> V3 {
    add(a, scale(sub(b, a), t))
}
/// The short way from one angle to another, in degrees.
fn turn(from: f32, to: f32) -> f32 {
    (to - from + 180.0).rem_euclid(360.0) - 180.0
}
fn soft(t: f32) -> f32 {
    let t = t.clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
/// Along the ground, 1 long: ahead and to the left of a yaw.
pub fn ahead(yaw: f32) -> V3 {
    let (sin, cos) = yaw.to_radians().sin_cos();
    [cos, sin, 0.0]
}
pub fn left_of(yaw: f32) -> V3 {
    let (sin, cos) = yaw.to_radians().sin_cos();
    [-sin, cos, 0.0]
}

/// How long one left and one right step are together at a speed.
fn stride(speed: f32, crouch: f32) -> f32 {
    let upright = 46.0 + 0.40 * speed;
    mix(upright, 34.0 + 0.32 * speed, crouch)
}
/// The share of its stride a foot is on the ground.
fn on_ground_share(speed: f32) -> f32 {
    mix(0.62, 0.36, ((speed - 60.0) / 190.0).clamp(0.0, 1.0))
}
/// Half the space between the feet of someone standing.
const STANCE: f32 = 5.6;

impl Stage {
    pub fn new(take: &Take) -> Stage {
        let tick_seconds = 1.0 / if take.replay.tickrate > 0.0 { take.replay.tickrate } else { 64.0 };
        let mut poses: HashMap<u8, (usize, Vec<Pose>)> = HashMap::new();
        for (i, instant) in take.instants.iter().enumerate() {
            for pose in &instant.poses {
                let (first, list) = poses.entry(pose.player).or_insert((i, Vec::new()));
                // Someone missing for a tick stands still meanwhile.
                while *first + list.len() < i {
                    let last = list.last().cloned().unwrap_or_else(|| pose.clone());
                    list.push(last);
                }
                list.push(pose.clone());
            }
        }
        let ticks: Vec<i32> = take.instants.iter().map(|i| i.tick).collect();
        let tracks = poses
            .into_iter()
            .map(|(player, (first, poses))| {
                let times: Vec<f32> = (0..poses.len()).map(|i| (ticks[first + i] - ticks[first]) as f32 * tick_seconds).collect();
                (player, Track { first, beats: walk(&poses, &times) })
            })
            .collect();
        Stage { tracks, tick_seconds }
    }

    /// Everything to see at a tick, between recorded ticks too. `hero` is the
    /// film's player, `second` the film's own clock.
    pub fn moment(&self, take: &Take, tick: f64, hero: u8, second: f32) -> Moment {
        let replay = &take.replay;
        let since = |t: i32| ((tick - f64::from(t)) as f32) * self.tick_seconds;
        let seconds = since(replay.live_tick);
        let i = take.instants.partition_point(|i| f64::from(i.tick) <= tick).saturating_sub(1);
        let mut out = Moment { second, seconds, ..Moment::default() };
        let Some(now) = take.instants.get(i) else { return out };
        let next = take.instants.get(i + 1).unwrap_or(now);
        let t = if next.tick > now.tick { ((tick - f64::from(now.tick)) / f64::from(next.tick - now.tick)).clamp(0.0, 1.0) as f32 } else { 0.0 };

        let side_of = |p: u8| replay.players.get(p as usize).map_or(Side::T, |p| p.side);
        let gear = |p: u8| {
            let frame = replay.frames.partition_point(|f| f64::from(f.tick) <= tick).saturating_sub(1);
            replay.frames.get(frame).and_then(|f| f.states.iter().find(|s| s.player == p)).map(|s| s.gear)
        };
        // The last tick of a match can come before its last kill is noted.
        let fell = |p: &&Pose| replay.kills.iter().any(|k| k.victim == p.player && f64::from(k.tick) <= tick);
        for pose in now.poses.iter().filter(|p| !fell(p)) {
            let after = next.poses.iter().find(|p| p.player == pose.player).unwrap_or(pose);
            let mut figure = self.figure(pose, after, i, t);
            figure.side = side_of(pose.player);
            figure.hero = pose.player == hero;
            if let Some(gear) = gear(pose.player) {
                figure.helmet = gear.helmet;
                figure.carries_bomb = gear.bomb;
            }
            let last_shot = replay.shots.iter().filter(|s| s.player == pose.player && f64::from(s.tick) <= tick).map(|s| s.tick).max();
            if let Some(age) = last_shot.map(since).filter(|_| figure.hold.is_gun()) {
                figure.recoil = (-age * 14.0).exp();
            }
            let last_hit = take.hits.iter().filter(|h| h.who == pose.player && f64::from(h.tick) <= tick).map(|h| h.tick).max();
            if let Some(age) = last_hit.map(since) {
                figure.hurt = (-age * 7.0).exp();
            }
            out.figures.push(figure);
        }
        self.dead(take, tick, hero, &mut out);
        self.happenings(take, tick, &mut out);
        out
    }

    fn figure(&self, pose: &Pose, after: &Pose, i: usize, t: f32) -> Figure {
        let track = &self.tracks[&pose.player];
        let n = i - track.first;
        let (a, b) = (track.beats[n], *track.beats.get(n + 1).unwrap_or(&track.beats[n]));
        let (air, going) = (mix(a.air, b.air, t), mix(a.going, b.going, t));
        let at = mix3(pose.at, after.at, t);
        let steps = mix(a.steps, b.steps, t);
        let hips = a.hips + turn(a.hips, b.hips) * t;
        let mut figure = Figure {
            player: pose.player,
            at,
            velocity: mix3(a.velocity, b.velocity, t),
            yaw: pose.yaw + turn(pose.yaw, after.yaw) * t,
            pitch: mix(pose.pitch, after.pitch, t),
            hips,
            crouch: mix(pose.crouch, after.crouch, t),
            air,
            dip: mix(a.dip, b.dip, t),
            push: mix3(a.push, b.push, t),
            hold: Hold::of(pose.weapon),
            scoped: pose.scoped,
            blinded: pose.blinded,
            ..Figure::default()
        };
        let speed = mix(a.speed, b.speed, t);
        figure.bob = going * (1.0 - air) * (speed / 250.0).min(1.0) * 1.5 * (steps * 2.0 * std::f32::consts::TAU).cos();
        let stance = a.stance + turn(a.stance, b.stance) * t;
        figure.feet = [0, 1].map(|side| track.foot(side, n, steps, at, stance, speed, going, air, figure.crouch));
        figure
    }

    /// The dead lie where they fell, until the film's round is over.
    fn dead(&self, take: &Take, tick: f64, hero: u8, out: &mut Moment) {
        let replay = &take.replay;
        for kill in replay.kills.iter().filter(|k| f64::from(k.tick) <= tick) {
            if out.figures.iter().any(|f| f.player == kill.victim) {
                continue;
            }
            let Some(track) = self.tracks.get(&kill.victim) else { continue };
            let n = track.beats.len() - 1;
            let i = track.first + n;
            let Some(pose) = take.instants[i].poses.iter().find(|p| p.player == kill.victim) else { continue };
            let mut figure = self.figure(pose, pose, i, 0.0);
            figure.at = [kill.x, kill.y, kill.z];
            if length(sub(figure.at, pose.at)) > 200.0 {
                figure.at = pose.at;
            }
            let shift = sub(figure.at, pose.at);
            figure.feet.iter_mut().for_each(|f| f.at = add(f.at, shift));
            figure.side = replay.players.get(kill.victim as usize).map_or(Side::T, |p| p.side);
            figure.hero = kill.victim == hero;
            // They fall the way the shot pushes them; without a killer near,
            // the way they were running.
            let killer = kill.killer.and_then(|k| take.instants[i].poses.iter().find(|p| p.player == k));
            let push = killer.map_or(figure.velocity, |k| sub(pose.at, k.at));
            let push = add(scale(push, 1.0 / length(push).max(1.0)), scale(figure.velocity, 0.004));
            let way = if push[0].hypot(push[1]) < 0.05 { figure.yaw + 180.0 } else { push[1].atan2(push[0]).to_degrees() };
            let age = (tick - f64::from(kill.tick)) as f32 * self.tick_seconds;
            figure.fallen = Some((age, way + (f32::from(kill.victim) * 37.0) % 40.0 - 20.0));
            out.figures.push(figure);
        }
    }

    fn happenings(&self, take: &Take, tick: f64, out: &mut Moment) {
        let replay = &take.replay;
        let since = |t: i32| ((tick - f64::from(t)) as f32) * self.tick_seconds;
        for shot in replay.shots.iter().filter(|s| (0.0..0.16).contains(&since(s.tick))) {
            let i = take.instants.partition_point(|i| i.tick < shot.tick).min(take.instants.len().saturating_sub(1));
            let Some(pose) = take.instants[i].poses.iter().find(|p| p.player == shot.player) else { continue };
            if !Hold::of(pose.weapon).is_gun() {
                continue;
            }
            let hit = take.hits.iter().find(|h| h.by == Some(shot.player) && (h.tick - shot.tick).abs() <= 1);
            let hit = hit.and_then(|h| take.instants[i].poses.iter().find(|p| p.player == h.who).map(|p| (h, p)));
            let hit = hit.map(|(h, p)| add(p.at, [0.0, 0.0, mix(1.0, 0.72, p.crouch) * if h.hitgroup.contains("head") { 64.0 } else { 46.0 }]));
            out.tracers.push(Tracer { player: shot.player, yaw: pose.yaw, pitch: pose.pitch, age: since(shot.tick), hit });
        }
        for grenade in &replay.grenades {
            let (Some(first), Some(last)) = (grenade.path.first(), grenade.path.last()) else { continue };
            let place = |tick: f64| -> V3 {
                let i = grenade.path.partition_point(|p| f64::from(p.0) <= tick).clamp(1, grenade.path.len().max(2) - 1);
                let (a, b) = (grenade.path[i - 1], *grenade.path.get(i).unwrap_or(last));
                let t = if b.0 > a.0 { ((tick - f64::from(a.0)) / f64::from(b.0 - a.0)).clamp(0.0, 1.0) as f32 } else { 0.0 };
                mix3([a.1, a.2, a.3], [b.1, b.2, b.3], t)
            };
            if tick >= f64::from(first.0) && tick <= f64::from(last.0) {
                let trail = (0..14).map(|i| place((tick - f64::from(i) * 1.5).max(f64::from(first.0)))).collect();
                out.thrown.push(Thrown { kind: grenade.kind, at: place(tick), trail });
            }
            let age = since(last.0);
            if matches!(grenade.kind, GrenadeKind::Flash | GrenadeKind::He) && (0.0..1.2).contains(&age) {
                out.bursts.push(Burst { at: [last.1, last.2, last.3], age, flash: grenade.kind == GrenadeKind::Flash });
            }
        }
        let area = |start: i32, end: i32, grow: f32, fade: f32| {
            let (age, left) = (since(start), -since(end));
            (age >= 0.0 && left > 0.0).then(|| (age, soft(age / grow), (left / fade).min(1.0)))
        };
        for a in &replay.smokes {
            if let Some((age, grown, left)) = area(a.start, a.end, 1.0, 2.5) {
                out.clouds.push(Cloud { at: [a.x, a.y, a.z], age, grown, left });
            }
        }
        for a in &replay.fires {
            if let Some((age, grown, left)) = area(a.start, a.end, 0.8, 0.8) {
                out.fires.push(Fire { at: [a.x, a.y, a.z], age, grown, left });
            }
        }
        let planted = replay.bomb.iter().rfind(|b| b.action == BombAction::Planted && f64::from(b.tick) <= tick);
        if let Some(plant) = planted {
            let after = |action| replay.bomb.iter().find(|b| b.action == action && b.tick >= plant.tick && f64::from(b.tick) <= tick);
            let defused = after(BombAction::Defused).is_some();
            let exploded = Some(since(plant.tick) - replay.timers.bomb_seconds).filter(|&age| age >= 0.0 && !defused);
            // It blinks faster and faster, as its beeps do.
            let gone = (since(plant.tick) / replay.timers.bomb_seconds.max(1.0)).clamp(0.0, 1.0);
            let beats = since(plant.tick) * 1.0 + 3.5 * gone * gone * since(plant.tick);
            let light = if defused { 0.0 } else { (-(beats.fract()) * 6.0).exp() };
            out.bomb = Some(PlantedBomb { at: [plant.x, plant.y, plant.z], light, exploded });
        }
    }
}

/// The mean of the values within `reach` seconds of each one.
fn even_out<T: Copy>(times: &[f32], values: &[T], reach: f32, zero: T, plus: impl Fn(T, T) -> T, over: impl Fn(T, f32) -> T) -> Vec<T> {
    let (mut first, mut last) = (0, 0);
    (0..values.len())
        .map(|i| {
            while times[first] < times[i] - reach {
                first += 1;
            }
            while last < values.len() && times[last] <= times[i] + reach {
                last += 1;
            }
            // As many before as after, so that nothing runs ahead of itself.
            let each = (i - first).min(last - 1 - i);
            let sum = values[i - each..=i + each].iter().fold(zero, |a, &b| plus(a, b));
            over(sum, (2 * each + 1) as f32)
        })
        .collect()
}

/// Works out steps, hips and jumps from a player's recorded places.
fn walk(poses: &[Pose], times: &[f32]) -> Vec<Beat> {
    let count = poses.len();
    let numbers = |v: &[f32], reach: f32| even_out(times, v, reach, 0.0, |a, b| a + b, |a, n| a / n);
    let vectors = |v: &[V3], reach: f32| even_out(times, v, reach, [0.0; 3], add, |a, n| scale(a, 1.0 / n));
    let raw: Vec<V3> = (0..count)
        .map(|i| {
            let (a, b) = (i.saturating_sub(1), (i + 1).min(count - 1));
            if times[b] > times[a] { scale(sub(poses[b].at, poses[a].at), 1.0 / (times[b] - times[a])) } else { [0.0; 3] }
        })
        .collect();
    let velocity = vectors(&raw, 0.05);
    let flat: Vec<V3> = velocity.iter().map(|v| [v[0], v[1], 0.0]).collect();
    let speed: Vec<f32> = flat.iter().map(|&v| length(v)).collect();
    let push: Vec<V3> = (0..count)
        .map(|i| {
            let (a, b) = (i.saturating_sub(3), (i + 3).min(count - 1));
            if times[b] > times[a] { scale(sub(flat[b], flat[a]), 1.0 / (times[b] - times[a])) } else { [0.0; 3] }
        })
        .collect();
    let push = vectors(&push, 0.09);
    let going: Vec<f32> = numbers(&speed.iter().map(|&s| soft((s - 14.0) / 30.0)).collect::<Vec<_>>(), 0.10);
    let air = numbers(&poses.iter().map(|p| if p.on_ground { 0.0 } else { 1.0 }).collect::<Vec<_>>(), 0.07);

    // How far the hips turn from the aim towards the way one runs. Running
    // backwards, the hips point the other way.
    let bend: Vec<V3> = (0..count)
        .map(|i| {
            if speed[i] < 20.0 {
                return [0.0; 3];
            }
            let way = turn(poses[i].yaw, flat[i][1].atan2(flat[i][0]).to_degrees());
            let way = if way.abs() > 100.0 { turn(180.0, way) } else { way };
            [way.clamp(-75.0, 75.0) * going[i], 0.0, 0.0]
        })
        .collect();
    let bend = vectors(&bend, 0.12);

    let mut beats: Vec<Beat> = Vec::with_capacity(count);
    let (mut steps, mut stance, mut from, mut to, mut since) = (0.0f32, poses[0].yaw, poses[0].yaw, poses[0].yaw, 1.0f32);
    let (mut fall, mut landed, mut depth) = (0.0f32, 9.0f32, 0.0f32);
    for i in 0..count {
        let step = if i > 0 { times[i] - times[i - 1] } else { 0.0 };
        steps += step * speed[i] / stride(speed[i], poses[i].crouch) * going[i].max(0.2);
        // Someone who stands still and looks around moves the feet once the
        // aim is far to the side.
        since += step / 0.28;
        if going[i] > 0.5 {
            (from, to, since) = (poses[i].yaw + bend[i][0], poses[i].yaw + bend[i][0], 1.0);
        } else if since >= 1.0 && turn(to, poses[i].yaw).abs() > 38.0 {
            (from, to, since) = (stance, poses[i].yaw, 0.0);
        }
        stance = from + turn(from, to) * soft(since);
        landed += step;
        if i > 0 && poses[i].on_ground && !poses[i - 1].on_ground {
            (landed, depth) = (0.0, (fall * 0.022).clamp(0.0, 9.0));
        }
        fall = if poses[i].on_ground { 0.0 } else { fall.max(-velocity[i][2]) };
        let dip = if landed < 0.45 { depth * (landed / 0.07).min(1.0) * (1.0 - soft((landed - 0.07) / 0.38)) } else { 0.0 };
        let hips = mix(poses[i].yaw + turn(poses[i].yaw, stance) * 0.6, poses[i].yaw + bend[i][0], going[i]);
        beats.push(Beat { at: poses[i].at, velocity: velocity[i], speed: speed[i], steps, going: going[i], hips, stance, air: air[i], dip, push: push[i] });
    }
    beats
}

impl Track {
    /// Where someone's middle was, and their hips, when they had taken so
    /// many steps.
    fn when(&self, near: usize, steps: f32) -> (V3, f32, usize) {
        // Steps never go back, so look outward from the beat we are at.
        let mut n = near;
        while n + 1 < self.beats.len() && self.beats[n + 1].steps < steps {
            n += 1;
        }
        while n > 0 && self.beats[n].steps > steps {
            n -= 1;
        }
        let (a, b) = (&self.beats[n], self.beats.get(n + 1).unwrap_or(&self.beats[n]));
        let t = if b.steps > a.steps { ((steps - a.steps) / (b.steps - a.steps)).clamp(0.0, 1.0) } else { 0.0 };
        (mix3(a.at, b.at, t), a.hips + turn(a.hips, b.hips) * t, n)
    }

    #[allow(clippy::too_many_arguments)]
    fn foot(&self, side: usize, n: usize, steps: f32, at: V3, stance: f32, speed: f32, going: f32, air: f32, crouch: f32) -> Foot {
        let sign = if side == 0 { 1.0 } else { -1.0 };
        let share = on_ground_share(speed);
        let phase = steps + side as f32 * 0.5;
        let (step, part) = (phase.floor(), phase - phase.floor());
        // The feet come nearer to the middle line when running.
        let apart = mix(STANCE, 3.2, (speed / 220.0).min(1.0));
        let plant = |step: f32| -> Foot {
            // A foot stands where the body passes over it half-way through.
            let (body, hips, _) = self.when(n, step + share / 2.0 - side as f32 * 0.5);
            Foot { at: add(body, scale(left_of(hips), sign * apart)), yaw: hips + sign * 6.0, heel: 0.0 }
        };
        let here = plant(step);
        let fast = (speed / 250.0).min(1.0);
        let mut foot = if part < share {
            let late = ((part / share - 0.55) / 0.45).max(0.0);
            Foot { heel: late * late * mix(18.0, 48.0, fast), ..here }
        } else {
            let there = plant(step + 1.0);
            let t = (part - share) / (1.0 - share);
            let mut at = mix3(here.at, there.at, soft(t) * 0.75 + t * 0.25);
            at[2] += (std::f32::consts::PI * t.powf(0.8)).sin() * mix(3.0, 11.0, fast);
            let heel = mix(mix(18.0, 48.0, fast), 0.0, t) + (std::f32::consts::PI * (t * 1.25).min(1.0)).sin() * mix(10.0, 38.0, fast) - 14.0 * fast * soft(t * 2.0 - 1.0);
            Foot { at, yaw: here.yaw + turn(here.yaw, there.yaw) * t, heel }
        };
        // Standing: both feet beside the middle, one a little ahead. One
        // foot gets there after the other.
        let still = {
            let ahead_ = ahead(stance);
            let place = add(scale(left_of(stance), sign * mix(STANCE, 6.5, crouch)), scale(ahead_, sign * mix(3.2, 6.0, crouch)));
            Foot { at: add(at, place), yaw: stance + sign * 14.0 - 6.0, heel: if side == 1 { 34.0 * crouch } else { 0.0 } }
        };
        let rest = 1.0 - going;
        let rest = if side == 0 { soft(rest * 1.6) } else { soft(rest * 1.6 - 0.6) };
        let mut settled = mix3(foot.at, still.at, rest);
        settled[2] += 10.0 * rest * (1.0 - rest) * (length(sub(foot.at, still.at)) / 12.0).min(1.0);
        foot = Foot { at: settled, yaw: foot.yaw + turn(foot.yaw, still.yaw) * rest, heel: mix(foot.heel, still.heel, rest) };
        // Someone who turns on the spot or changes sides steps after it: no
        // leg reaches farther to the side, or across the other, than legs do.
        let hips = self.beats[n].hips;
        let aside = dot(sub(foot.at, at), left_of(hips)) * sign;
        foot.at = add(foot.at, scale(left_of(hips), sign * (aside.clamp(-4.0, 13.0) - aside)));
        // Nor do they stay spread out in a stride when someone stops short.
        let along = dot(sub(foot.at, at), ahead(hips));
        let most = mix(9.0, 20.0 + 14.0 * fast, going);
        foot.at = add(foot.at, scale(ahead(hips), along.clamp(-most, most) - along));
        if air > 0.0 {
            // In the air the legs hang from the body, one ahead of the other.
            let mut hang = add(at, add(scale(left_of(hips), sign * 4.6), scale(ahead(hips), if side == 0 { 7.0 } else { -8.0 } * fast.max(0.35))));
            hang[2] += if side == 0 { 7.0 } else { 3.0 };
            foot = Foot { at: mix3(foot.at, hang, air), yaw: foot.yaw + turn(foot.yaw, hips) * air, heel: mix(foot.heel, if side == 0 { 12.0 } else { 40.0 }, air) };
        }
        foot
    }
}

#[cfg(test)]
mod tests {
    use cs2_analysis::replay::{Player, Replay, Timers};

    use super::*;
    use crate::take::Instant;

    /// One player who runs along x for two seconds, stands for one, and looks
    /// ahead all the time.
    fn run() -> Take {
        let replay = Replay {
            map: "de_test".into(),
            tickrate: 64.0,
            round: 1,
            live_tick: 0,
            timers: Timers::default(),
            first_tick: 0,
            last_tick: 192,
            end_tick: 192,
            winner: None,
            players: vec![Player { steamid: 1, name: "a".into(), side: Side::Ct }],
            frames: vec![],
            shots: vec![],
            kills: vec![],
            grenades: vec![],
            smokes: vec![],
            fires: vec![],
            bomb: vec![],
        };
        let instants = (0..192)
            .map(|tick| {
                let x = tick.min(128) as f32 * 250.0 / 64.0;
                Instant { tick, poses: vec![Pose { at: [x, 0.0, 0.0], on_ground: true, health: 100, ..Pose::default() }] }
            })
            .collect();
        Take { replay, instants, places: vec![], hits: vec![], blinded: vec![] }
    }

    fn at(tick: f64) -> Figure {
        let take = run();
        Stage::new(&take).moment(&take, tick, 0, 0.0).figures[0].clone()
    }

    #[test]
    fn a_foot_on_the_ground_stays_where_it_is() {
        let mut planted = 0;
        for i in 40..220 {
            let (a, b) = (at(f64::from(i) * 0.5), at(f64::from(i) * 0.5 + 0.5));
            for (a, b) in a.feet.iter().zip(&b.feet) {
                if a.at[2] == 0.0 && b.at[2] == 0.0 {
                    planted += 1;
                    assert!(length(sub(a.at, b.at)) < 0.01, "{a:?} {b:?}");
                }
            }
        }
        assert!(planted > 80, "{planted}");
    }

    #[test]
    fn someone_standing_has_their_place_between_the_feet() {
        let f = at(185.0);
        let middle = scale(add(f.feet[0].at, f.feet[1].at), 0.5);
        assert!(length(sub(middle, f.at)) < 0.01, "{:?} {:?}", f.feet, f.at);
        assert_eq!(f.at, [500.0, 0.0, 0.0]);
    }

    #[test]
    fn someone_running_has_their_place_between_the_feet_on_average() {
        let ticks: Vec<f64> = (0..400).map(|i| 30.0 + f64::from(i) * 0.2).collect();
        let off: f32 = ticks.iter().map(|&t| at(t)).map(|f| (f.feet[0].at[0] + f.feet[1].at[0]) / 2.0 - f.at[0]).sum::<f32>() / 400.0;
        assert!(off.abs() < 1.0, "{off}");
    }

    #[test]
    fn weapons_are_told_apart() {
        for (name, hold) in [
            ("AK-47", Hold::Wooden), ("m4a1_silencer", Hold::Rifle), ("AWP", Hold::Sniper), ("weapon_usp_silencer", Hold::Pistol),
            ("Smoke Grenade", Hold::Grenade), ("C4 Explosive", Hold::Bomb), ("MP9", Hold::Smg), ("knife_t", Hold::Knife), ("Flashbang", Hold::Grenade),
        ] {
            assert_eq!(Hold::of(Some(name)), hold, "{name}");
        }
    }
}
