//! How a player's rifle sprays drift: what the hand leaves of the recoil from
//! bullet to bullet.
//!
//! A bullet flies along the view plus the gun's recoil, and in held fire the
//! recoil is the same every time. So how far each bullet lands above or below
//! the one before is known exactly, but for the gun's random spread: it is
//! the view's movement plus the recoil's. In a perfect spray that is 0.
//!
//! Held fire has a bullet every 0.1 seconds (0.09 for some guns) from the
//! moment the trigger was pulled, between ticks as a rule. The view then lies
//! between two of the player's frames, which their commands have. The view of
//! the tick is some tenths of a degree off, as much as what is measured here.
//!
//! `research/hand-coach/sprays.py` holds the same reading and the numbers' tests.

use std::ops::AddAssign;

use serde::{Deserialize, Serialize};

use super::Player;
use crate::engagements::{Frame, Pawn, wrap_degrees};
use crate::inputs::Moment;
use crate::weapons;

/// Shorter sprays aren't followed: recoil has barely started.
pub const MIN_BULLETS: usize = 5;
/// The bullets followed. Few sprays are longer.
pub const MAX_BULLETS: usize = 10;
/// The seconds without a shot after which the recoil is back at its start (48 ticks).
pub const REST_SECONDS: f32 = 0.75;
/// The seconds between where the server has an enemy and where the shooter
/// sees them (7 ticks): with this, hits line up best with the enemy.
const LAG_SECONDS: f32 = 7.0 / 64.0;
/// A turn further than this between two bullets, in degrees, is to someone else.
const TURN_DEGREES: f32 = 8.0;
/// Without a hit, the spray is at the nearest enemy, if its first bullets are
/// this close to them on average, in degrees.
const NEAR_DEGREES: f32 = 4.0;
/// A bullet this close to an enemy, in degrees, is still meant for them.
const AT_DEGREES: f32 = 1.5;

/// A rifle's recoil in held fire: how far each bullet flies off the view, in
/// degrees (pitch, where up is negative, and yaw, where left is positive).
/// These are the medians of the punch the game reports with every hit. All
/// but a few hits agree to a hundredth of a degree.
pub fn recoil(gun: &str) -> Option<[[f32; 2]; MAX_BULLETS]> {
    Some(match gun {
        "ak47" => [[0.00, 0.00], [-0.21, -0.11], [-1.30, 0.00], [-2.91, -0.15], [-4.67, -0.20], [-6.31, 0.46], [-7.79, 0.90], [-8.89, 1.61], [-9.74, 0.80], [-9.53, -1.51]],
        "m4a1" => [[0.00, 0.00], [-0.19, 0.04], [-0.76, 0.07], [-1.71, -0.20], [-2.92, 0.09], [-4.22, -0.31], [-5.48, -0.56], [-6.37, 0.27], [-7.14, 0.84], [-7.32, 2.05]],
        "m4a1_silencer" => [[0.00, 0.00], [-0.16, 0.03], [-0.41, 0.04], [-1.09, -0.13], [-2.05, 0.08], [-3.09, -0.25], [-4.10, -0.42], [-4.78, 0.29], [-5.37, 0.69], [-5.47, 1.62]],
        "galilar" => [[0.00, 0.00], [-0.13, 0.12], [-0.29, 0.06], [-0.96, 0.39], [-1.82, 1.07], [-3.00, 1.07], [-4.21, 1.12], [-5.17, 1.46], [-5.76, 2.05], [-6.41, 1.82]],
        "famas" => [[0.00, 0.00], [-0.12, -0.11], [-0.25, -0.09], [-0.92, -0.47], [-1.91, -0.56], [-3.09, -0.55], [-3.95, 0.19], [-4.60, 1.06], [-5.33, 0.79], [-5.67, -0.29]],
        _ => return None,
    })
}

/// The [`recoil`] of a whole magazine: 30 bullets for the AK-47 and the M4A4,
/// 35 for the Galil AR, 25 for the FAMAS and 20 for the M4A1-S.
///
/// Too few hits come from the bullets after the tenth to measure them, so they
/// are calculated the way the game does it: from the gun's recoil seed (223,
/// 38965, 51191, 39623 and 38965 again), magnitude and angle variance, with
/// the punch moved on in steps of 1/128 second. Calculated like that, the first
/// ten are within 0.08 degrees of the measured ones for each gun. The rest of
/// the AK-47, M4A4 and M4A1-S agrees with what others measured in the game
/// (<https://imbaboost.com/tools/cs2-recoil-patterns>).
pub fn magazine(gun: &str) -> Option<Vec<[f32; 2]>> {
    let rest: &[[f32; 2]] = match gun {
        "ak47" => &[
            [-9.73, -2.71], [-10.26, -2.03], [-10.34, -2.87], [-9.99, -4.23], [-10.22, -4.43], [-10.44, -2.40], [-10.78, -1.27], [-11.10, -0.47],
            [-11.12, 0.93], [-10.64, 2.79], [-10.68, 1.72], [-10.80, 2.00], [-11.08, 1.60], [-11.36, 1.16], [-11.18, 2.18], [-11.26, 2.49],
            [-11.38, 1.41], [-11.21, -0.40], [-10.34, -2.76], [-10.29, -3.62],
        ],
        "m4a1" => &[
            [-7.77, 1.77], [-8.16, 0.86], [-8.07, -0.73], [-7.91, -2.09], [-7.54, -3.39], [-7.81, -3.45], [-8.20, -3.04], [-8.11, -3.59],
            [-7.87, -4.30], [-8.06, -4.21], [-8.19, -2.45], [-8.42, -1.80], [-8.46, -0.39], [-8.66, 0.11], [-8.81, 0.74], [-8.92, 0.17],
            [-9.02, 0.46], [-9.15, 0.65], [-9.26, 0.82], [-9.33, 1.07],
        ],
        "m4a1_silencer" => &[
            [-5.81, 1.25], [-6.08, 0.48], [-5.96, -0.76], [-5.85, -1.72], [-5.59, -2.64], [-5.83, -2.50], [-6.13, -2.09], [-6.03, -2.55],
            [-5.85, -3.09], [-6.02, -2.93],
        ],
        "galilar" => &[
            [-6.78, 0.64], [-6.64, -0.98], [-6.15, -2.55], [-6.40, -3.06], [-6.47, -3.64], [-6.54, -4.01], [-6.70, -4.11], [-7.01, -3.80],
            [-7.28, -2.45], [-7.54, -1.72], [-7.49, -0.42], [-6.89, 1.34], [-6.98, 1.57], [-7.27, 0.97], [-7.28, 1.64], [-7.32, 2.23],
            [-7.03, 3.11], [-7.17, 2.55], [-6.95, 0.85], [-6.91, -0.48], [-7.08, -1.28], [-7.41, -0.91], [-7.30, -1.67], [-6.67, -2.95],
            [-6.48, -3.72],
        ],
        "famas" => &[
            [-5.88, -1.17], [-6.03, -1.89], [-6.44, -1.68], [-6.54, -0.37], [-6.74, 0.19], [-6.67, 1.24], [-6.83, 1.59], [-6.71, 2.40],
            [-6.90, 2.51], [-7.13, 2.31], [-7.16, 1.01], [-7.20, 0.83], [-7.08, 1.37], [-6.83, 2.19], [-6.37, 3.07],
        ],
        _ => return None,
    };
    Some([&recoil(gun)?, rest].concat())
}

/// The seconds between two bullets of held fire.
pub fn cycle(gun: &str) -> f64 {
    match gun {
        "ak47" | "m4a1_silencer" => 0.1,
        _ => 0.09,
    }
}

/// One spray, up to its tenth bullet or until the player turned to someone else.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Spray {
    /// The tick of its first bullet.
    pub tick: i32,
    /// The gun's short name.
    pub gun: String,
    pub bullets: u32,
    /// How far bullets landed above the one before, in degrees, added up:
    /// the recoil got ahead of the hand.
    pub up: f32,
    /// And below: the hand got ahead of the recoil.
    pub down: f32,
}

/// Sums over sprays, which add up across matches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Sums {
    pub sprays: u32,
    /// The bullets after each spray's first.
    pub steps: u32,
    /// [`Spray::up`] and [`Spray::down`], added up.
    pub up: f32,
    pub down: f32,
}

impl Sums {
    pub fn of(sprays: &[Spray]) -> Self {
        let mut sums = Self::default();
        for s in sprays {
            sums += Self { sprays: 1, steps: s.bullets - 1, up: s.up, down: s.down };
        }
        sums
    }

    /// One spray, from how high each of its bullets lands, in degrees.
    pub fn of_heights(heights: &[f32]) -> Self {
        let rises = heights.windows(2).map(|h| h[1] - h[0]);
        let up = rises.clone().map(|r| r.max(0.0)).sum();
        let down = rises.clone().map(|r| (-r).max(0.0)).sum();
        Self { sprays: 1, steps: rises.len() as u32, up, down }
    }

    /// How far each bullet lands above or below the one before, in degrees.
    pub fn uneven(&self) -> Option<f32> {
        self.per_step(self.up + self.down)
    }

    /// How far sprays climb with each bullet, in degrees. Negative: they sink,
    /// the player pulls too much.
    pub fn climb(&self) -> Option<f32> {
        self.per_step(self.up - self.down)
    }

    fn per_step(&self, sum: f32) -> Option<f32> {
        (self.steps > 0).then(|| sum / self.steps as f32)
    }
}

impl AddAssign for Sums {
    fn add_assign(&mut self, o: Self) {
        self.sprays += o.sprays;
        self.steps += o.steps;
        self.up += o.up;
        self.down += o.down;
    }
}

/// The player's rifle sprays, in tick order. `frames` are
/// everyone's positions, in tick order.
pub fn read(player: &Player, frames: &[Frame]) -> Vec<Spray> {
    paths(player, frames).into_iter().map(|s| s.0).collect()
}

/// [`read`], each with where its bullets flew but for the gun's spread: pitch
/// and yaw, in degrees.
pub fn paths(player: &Player, frames: &[Frame]) -> Vec<(Spray, Vec<[f32; 2]>)> {
    follow(player, frames, |run, cycle| views(player, run, cycle))
}

/// [`paths`], where `views` gives the view (pitch and yaw) at each bullet of a run of shots.
fn follow(player: &Player, frames: &[Frame], views: impl Fn(&[(i32, &str)], f64) -> Option<Vec<[f32; 2]>>) -> Vec<(Spray, Vec<[f32; 2]>)> {
    let ticks = |seconds: f32| (seconds * player.tickrate).round() as i32;
    let shots: Vec<(i32, &str)> = player.shots.iter().map(|s| (s.tick, weapons::short_name(&s.weapon))).collect();
    let mut sprays = Vec::new();
    let mut end = 0;
    while end < shots.len() {
        let start = end;
        let (first, gun) = shots[start];
        let cycle = cycle(gun) * f64::from(player.tickrate);
        end += 1;
        // A shot's tick is the one its moment falls in.
        while end < shots.len() && shots[end].1 == gun && (f64::from(shots[end].0 - first) - (end - start) as f64 * cycle).abs() < 1.0 {
            end += 1;
        }
        let rested = start == 0 || first - shots[start - 1].0 >= ticks(REST_SECONDS);
        let live = player.live_windows.iter().any(|&(a, b)| a <= first && shots[end - 1].0 <= b);
        let run = &shots[start..end.min(start + MAX_BULLETS)];
        let Some(recoil) = recoil(gun).filter(|_| rested && live && run.len() >= MIN_BULLETS) else { continue };
        let Some(views) = views(run, cycle) else { continue };
        // Where each bullet flew, but for the gun's spread.
        let path: Vec<(i32, [f32; 2])> = run.iter().zip(&views).zip(recoil).map(|((s, v), r)| (s.0, [v[0] + r[0], v[1] + r[1]])).collect();
        let turn = views.windows(2).position(|w| (w[1][0] - w[0][0]).hypot(wrap_degrees(w[1][1] - w[0][1])) > TURN_DEGREES);
        let bullets = turn.map_or(run.len(), |i| i + 1).min(on_target(player, frames, &path, ticks(LAG_SECONDS)));
        if bullets < MIN_BULLETS {
            continue;
        }
        let heights: Vec<f32> = path[..bullets].iter().map(|b| -b.1[0]).collect();
        let Sums { up, down, .. } = Sums::of_heights(&heights);
        let spray = Spray { tick: first, gun: gun.to_string(), bullets: bullets as u32, up, down };
        sprays.push((spray, path[..bullets].iter().map(|b| b.1).collect()));
    }
    sprays
}

/// Where the player looked (pitch and yaw) as each bullet of a spray was
/// fired: one every `cycle` ticks from the trigger pull. `None` without the
/// commands that say.
fn views(player: &Player, run: &[(i32, &str)], cycle: f64) -> Option<Vec<[f32; 2]>> {
    let first = run[0].0;
    // The player's own clock runs some ticks off the demo's.
    let from = player.commands.partition_point(|c| c.tick < first - 16);
    let to = player.commands.partition_point(|c| c.tick <= run[run.len() - 1].0 + 16);
    let commands = &player.commands[from..to];
    let clock = |m: &Moment| f64::from(m.player_tick) + f64::from(m.player_fraction);
    let pull = [first, first - 1].into_iter().find_map(|tick| {
        let c = commands.iter().rfind(|c| c.tick == tick && c.attack >= 0)?;
        let moments = player.seat.moments(c);
        moments.get(c.attack as usize).or(moments.last()).map(clock)
    })?;
    let mut frames: Vec<(f64, [f32; 2])> = commands.iter().flat_map(|c| player.seat.moments(c)).map(|m| (clock(m), [m.pitch, m.yaw])).collect();
    frames.sort_by(|a, b| a.0.total_cmp(&b.0));
    (0..run.len()).map(|bullet| view_at(&frames, pull + bullet as f64 * cycle)).collect()
}

/// The view at a moment, on the way from the frame before to the one after.
fn view_at(frames: &[(f64, [f32; 2])], when: f64) -> Option<[f32; 2]> {
    let next = frames.partition_point(|f| f.0 <= when);
    let (before, a) = frames[next.checked_sub(1)?];
    let Some(&(after, b)) = frames.get(next) else { return Some(a) };
    let share = ((when - before) / (after - before)) as f32;
    Some([a[0] + (b[0] - a[0]) * share, a[1] + wrap_degrees(b[1] - a[1]) * share])
}

/// How many bullets of a spray were meant for the enemy it began at: until
/// they died, or two bullets in a row flew closer to another enemy. All of
/// them if it began at nobody.
fn on_target(player: &Player, frames: &[Frame], path: &[(i32, [f32; 2])], lag: i32) -> usize {
    let first = path[0].0;
    let Some(me) = pawn(frames, player.steamid, first) else { return path.len() };
    let i = frames.partition_point(|f| f.tick <= first) - 1;
    // Also one the first bullet killed: the rest of the spray was at nobody.
    let enemies = frames[i].pawns.iter().filter(|p| p.team != me.team);
    // How far each bullet is from each enemy, in degrees. NaN when they are dead.
    let mut foes: Vec<(u64, Vec<f32>)> = Vec::new();
    for enemy in enemies {
        let miss = path.iter().map(|&(tick, bullet)| {
            let me = pawn(frames, player.steamid, tick)?;
            pawn(frames, enemy.steamid, tick)?;
            Some(miss(me.eye, bullet, &pawn(frames, enemy.steamid, tick - lag)?))
        });
        foes.push((enemy.steamid, miss.map(|m| m.unwrap_or(f32::NAN)).collect()));
    }
    // Whom they hit most, the first of them if there are several.
    let mut hits: Vec<(usize, u32)> = Vec::new();
    for d in player.hits.iter().filter(|d| path.iter().any(|p| p.0 == d.tick)) {
        let Some(foe) = foes.iter().position(|f| Some(f.0) == d.victim_steamid) else { continue };
        match hits.iter_mut().find(|h| h.0 == foe) {
            Some(h) => h.1 += 1,
            None => hits.push((foe, 1)),
        }
    }
    let most = hits.iter().map(|h| h.1).max();
    let hit = hits.iter().find(|h| Some(h.1) == most).map(|h| h.0);
    let start = |f: &[f32]| f[..4].iter().sum::<f32>() / 4.0;
    let near = || {
        let near = foes.iter().enumerate().map(|(i, f)| (i, start(&f.1))).filter(|(_, miss)| *miss < NEAR_DEGREES);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    };
    let Some(target) = hit.or_else(near) else { return path.len() };
    let miss = &foes[target].1;
    let away = |b: usize| miss[b] > AT_DEGREES && foes.iter().enumerate().any(|(i, f)| i != target && f.1[b] < miss[b]);
    (0..path.len()).find(|&b| miss[b].is_nan() || away(b) && (b + 1 == path.len() || away(b + 1))).unwrap_or(path.len())
}

/// How far a bullet flying from `eye` along `bullet` (pitch and yaw) is from
/// an enemy between their chest and head, in degrees.
fn miss(eye: [f32; 3], bullet: [f32; 2], enemy: &Pawn) -> f32 {
    let (dx, dy) = (enemy.eye[0] - eye[0], enemy.eye[1] - eye[1]);
    let pitch = |z: f32| -(z - eye[2]).atan2(dx.hypot(dy)).to_degrees();
    let side = wrap_degrees(bullet[1] - dy.atan2(dx).to_degrees()) * bullet[0].to_radians().cos();
    side.hypot(bullet[0] - bullet[0].clamp(pitch(enemy.eye[2]), pitch(enemy.chest[2])))
}

/// A living player at `tick`: between two frames, halfway.
fn pawn(frames: &[Frame], steamid: u64, tick: i32) -> Option<Pawn> {
    let i = frames.partition_point(|f| f.tick <= tick).checked_sub(1)?;
    let find = |f: &Frame| f.pawns.iter().find(|p| p.steamid == steamid && p.alive).copied();
    let mut pawn = find(&frames[i])?;
    if frames[i].tick < tick
        && let Some(next) = frames.get(i + 1).and_then(find)
    {
        for axis in 0..3 {
            pawn.eye[axis] = (pawn.eye[axis] + next.eye[axis]) / 2.0;
            pawn.chest[axis] = (pawn.chest[axis] + next.chest[axis]) / 2.0;
        }
    }
    Some(pawn)
}

#[cfg(test)]
mod tests {
    use awpy::{Damage, Shot};

    use super::*;
    use crate::inputs::Seat;

    const ME: u64 = 1;

    /// The tick of a bullet in held fire from tick 100 on.
    fn tick(gun: &str, bullet: usize) -> i32 {
        (100.5 + bullet as f64 * cycle(gun) * 64.0) as i32
    }

    /// A spray whose bullets land `off` (up, left) degrees from its first.
    fn spray(gun: &str, off: &[[f32; 2]]) -> Vec<Shot> {
        let recoil = recoil(gun).unwrap();
        let shot = |(i, o): (usize, &[f32; 2])| Shot {
            tick: tick(gun, i),
            weapon: format!("weapon_{gun}"),
            pitch: Some(-o[0] - recoil[i][0]),
            yaw: Some(wrap_degrees(o[1] - recoil[i][1])),
            ..Default::default()
        };
        off.iter().enumerate().map(shot).collect()
    }

    fn check(shots: &[Shot], hits: &[Damage], frames: &[Frame]) -> Vec<Spray> {
        let seat = Seat::default();
        let (shots, hits) = (shots.iter().collect(), hits.iter().collect());
        let player = Player { steamid: ME, tickrate: 64.0, seat: &seat, commands: &[], shots, hits, live_windows: &[(0, 1000)] };
        // The shots' own angles stand in for the commands'.
        let view = |tick: i32| player.shots.iter().find(|s| s.tick == tick).map(|s| [s.pitch.unwrap(), s.yaw.unwrap()]);
        follow(&player, frames, |run, _| run.iter().map(|r| view(r.0)).collect()).into_iter().map(|s| s.0).collect()
    }

    /// The player at the origin and enemies 1000 units ahead, `yaw` degrees to the left, alive until a tick.
    fn frames(enemies: &[(u64, f32, i32)]) -> Vec<Frame> {
        let person = |steamid, team, [x, y]: [f32; 2], alive| Pawn {
            steamid, team, alive, eye: [x, y, 64.0], chest: [x, y, 45.0], pitch: 0.0, yaw: 0.0, place: 0,
        };
        let frame = |tick| {
            let mut pawns = vec![person(ME, 2, [0.0, 0.0], true)];
            for &(id, yaw, until) in enemies {
                let (y, x) = yaw.to_radians().sin_cos();
                pawns.push(person(id, 3, [1000.0 * x, 1000.0 * y], tick < until));
            }
            Frame { tick, pawns }
        };
        (0..100).map(|i| frame(i * 2)).collect()
    }

    #[test]
    fn a_perfect_spray_has_nothing_left_of_the_recoil() {
        for gun in ["ak47", "m4a1", "m4a1_silencer", "galilar", "famas"] {
            let sprays = check(&spray(gun, &[[0.0, 0.0]; 7]), &[], &[]);
            let sums = Sums::of(&sprays);
            assert_eq!((sums.sprays, sums.steps, sprays[0].tick, sprays[0].bullets), (1, 6, 100, 7));
            assert!(sums.uneven().unwrap() < 1e-5, "{gun}");
        }
    }

    #[test]
    fn rises_and_falls_add_up_apart() {
        let off = [[0.0, 0.0], [1.0, 0.0], [0.5, 3.0], [0.5, 0.0], [2.0, 0.0]];
        let sprays = check(&spray("ak47", &off), &[], &[]);
        let sums = Sums::of(&sprays);
        assert!((sums.up - 2.5).abs() < 1e-4 && (sums.down - 0.5).abs() < 1e-4, "{sums:?}");
        assert!((sums.uneven().unwrap() - 0.75).abs() < 1e-4);
        assert!((sums.climb().unwrap() - 0.5).abs() < 1e-4);
        let mut two = sums;
        two += sums;
        assert_eq!((two.sprays, two.steps, two.up), (2, 8, 2.0 * sums.up));
    }

    #[test]
    fn short_sprays_other_guns_and_unrested_recoil_are_left_out() {
        assert!(check(&spray("ak47", &[[0.0, 0.0]; 4]), &[], &[]).is_empty());
        let shots = spray("ak47", &[[0.0, 0.0]; 5]);
        let mp9: Vec<Shot> = shots.iter().map(|s| Shot { weapon: "weapon_mp9".into(), ..s.clone() }).collect();
        assert!(check(&mp9, &[], &[]).is_empty());
        let tap = |tick| Shot { tick, ..shots[0].clone() };
        let after = |tick| [&[tap(tick)], &shots[..]].concat();
        assert!(check(&after(60), &[], &[]).is_empty(), "40 ticks after a shot");
        assert_eq!(check(&after(50), &[], &[]).len(), 1);
        // A pause splits a spray.
        let mut paused = shots.clone();
        paused[4].tick += 3;
        assert!(check(&paused, &[], &[]).is_empty());
    }

    #[test]
    fn a_magazine_goes_on_from_the_measured_bullets() {
        for (gun, bullets) in [("ak47", 30), ("m4a1", 30), ("m4a1_silencer", 20), ("galilar", 35), ("famas", 25)] {
            let all = magazine(gun).unwrap();
            assert_eq!((all.len(), &all[..MAX_BULLETS]), (bullets, &recoil(gun).unwrap()[..]), "{gun}");
            // No bullet is far from the one before.
            assert!(all.windows(2).all(|b| (b[1][0] - b[0][0]).hypot(b[1][1] - b[0][1]) < 2.7), "{gun}");
        }
        assert!(magazine("awp").is_none());
    }

    #[test]
    fn a_spray_ends_at_its_tenth_bullet() {
        let mut shots = spray("ak47", &[[0.0, 0.0]; 10]);
        for i in 10..14 {
            shots.push(Shot { tick: tick("ak47", i), ..shots[9].clone() });
        }
        assert_eq!(check(&shots, &[], &[])[0].bullets, 10);
    }

    #[test]
    fn a_spray_ends_with_its_enemy_or_on_the_way_to_another() {
        let still = spray("ak47", &[[0.0, 0.0]; 8]);
        assert_eq!(check(&still, &[], &frames(&[(7, 0.0, 999)]))[0].bullets, 8);
        // Dead at the tick of the sixth bullet.
        assert_eq!(check(&still, &[], &frames(&[(7, 0.0, tick("ak47", 5))]))[0].bullets, 5);
        // The first bullet killed them.
        let hit = Damage { tick: 100, victim_steamid: Some(7), ..Default::default() };
        assert!(check(&still, &[hit], &frames(&[(7, 0.0, 100)])).is_empty());
        // From the sixth bullet on nearer to the other enemy.
        let mut off = [[0.0, 0.0]; 8];
        off[5..].fill([0.0, 5.0]);
        let turned = spray("ak47", &off);
        let two = frames(&[(7, 0.0, 999), (8, 6.0, 999)]);
        assert_eq!(check(&turned, &[], &two)[0].bullets, 5);
        // The spray was at the other one all along: they are the one hit.
        let hit = Damage { tick: 100, victim_steamid: Some(8), ..Default::default() };
        assert!(check(&turned, &[hit], &two).is_empty());
        // Without anyone near, only a sudden turn ends it.
        assert_eq!(check(&turned, &[], &[])[0].bullets, 8);
        off[5..].fill([0.0, 20.0]);
        assert_eq!(check(&spray("ak47", &off), &[], &[])[0].bullets, 5);
    }

    #[test]
    fn a_view_lies_between_two_frames() {
        let frames = [(1.0, [0.0, 179.0]), (1.5, [1.0, -179.0]), (2.0, [1.0, -179.0])];
        assert_eq!(view_at(&frames, 1.25), Some([0.5, 180.0]));
        assert_eq!(view_at(&frames, 1.5), Some([1.0, -179.0]));
        assert_eq!(view_at(&frames, 3.0), Some([1.0, -179.0]), "after the last frame");
        assert_eq!(view_at(&frames, 0.5), None);
    }

    #[test]
    fn between_frames_a_player_is_halfway() {
        let mut f = frames(&[(7, 0.0, 999)]);
        f[1].pawns[1].eye[1] = 10.0;
        assert_eq!(pawn(&f, 7, 1).unwrap().eye[1], 5.0);
        assert_eq!(pawn(&f, 7, 2).unwrap().eye[1], 10.0);
        assert!(pawn(&f, 9, 2).is_none() && pawn(&f, 7, -1).is_none());
    }
}
