//! A made-up match with one of everything that makes a sound, for the sound's
//! example and tests.

use cs2_analysis::replay::{Area, Bomb, BombAction, Frame, Grenade, GrenadeKind, Kill, Player, Replay, Shot, Side, Timers};
use cs2_film::plan::{Camera, FPS, Line, Part, Plan, Scene};
use cs2_film::take::{Blinded, Hit, Instant, Pose, Take};

pub const HERO: u64 = 7;
pub const RATE: i32 = 64;

/// Three kills by the hero, at these ticks of the best round.
pub const KILLS: [i32; 3] = [640, 1120, 1600];
/// When the hero dies in the other round.
pub const DEATH: i32 = 960;

fn pose(player: u8, tick: i32) -> Pose {
    // The hero runs and stops by turns; the enemies stand around him.
    let runs = (tick / 128) % 2 == 0;
    let x = tick as f32 * 1.9;
    let (at, yaw, weapon) = match player {
        0 => ([x, 0.0, 0.0], 0.0, if tick < 1300 { "ak47" } else { "awp" }),
        1 => ([x + 700.0, 350.0, 0.0], 207.0, "m4a1_silencer"),
        2 => ([x + 900.0, -500.0, 0.0], 151.0, "usp_silencer"),
        _ => ([x + 1500.0, 100.0, 0.0], 184.0, "mp9"),
    };
    let velocity = [if runs && player == 0 { 215.0 } else { 0.0 }, 0.0, 0.0];
    Pose { player, at, velocity, yaw, on_ground: true, health: 100, weapon: Some(weapon), ..Pose::default() }
}

fn take(round: i32, kills: Vec<Kill>, shots: Vec<Shot>, hits: Vec<Hit>) -> Take {
    let player = |id, side| Player { steamid: id, name: String::new(), side };
    let area = |start, end, x| Area { start, end, x, y: 200.0, z: 0.0, side: Some(Side::T) };
    let throw = |kind, start: i32, x: f32| Grenade {
        kind,
        thrower: Some(0),
        path: (0..48).map(|i| (start + 2 * i, x + 8.0 * i as f32, 100.0, 60.0 + 200.0 * ((i % 24) as f32 / 24.0) * (1.0 - (i % 24) as f32 / 24.0))).collect(),
    };
    let replay = Replay {
        map: "de_test".into(),
        tickrate: RATE as f32,
        round,
        live_tick: 0,
        timers: Timers::default(),
        first_tick: 0,
        last_tick: 2560,
        end_tick: 2400,
        winner: Some(Side::T),
        players: vec![player(HERO, Side::T), player(8, Side::Ct), player(9, Side::Ct), player(10, Side::Ct)],
        frames: (0..2560).step_by(2).map(|tick| Frame { tick, states: vec![] }).collect(),
        shots,
        kills,
        grenades: vec![throw(GrenadeKind::Smoke, 200, 500.0), throw(GrenadeKind::Flash, 420, 900.0), throw(GrenadeKind::He, 1300, 2500.0), throw(GrenadeKind::Fire, 1700, 3300.0)],
        smokes: vec![area(296, 1400, 900.0)],
        fires: vec![area(1796, 2200, 3700.0)],
        bomb: vec![Bomb { tick: 1750, action: BombAction::Planted, x: 3400.0, y: 0.0, z: 0.0 }],
    };
    let instants = (0..2560).map(|tick| Instant { tick, poses: (0..4).map(|p| pose(p, tick)).collect() }).collect();
    Take { replay, instants, places: vec![], hits, blinded: vec![Blinded { tick: 514, by: None, who: 0, seconds: 1.4 }] }
}

pub fn takes() -> Vec<Take> {
    let kill = |tick, killer, victim| Kill { tick, killer: Some(killer), victim, weapon: "ak47".into(), headshot: tick != 1120, x: 0.0, y: 0.0, z: 0.0 };
    let burst = |end: i32, player: u8, n: i32| (0..n).map(move |i| Shot { tick: end - 6 * i, player });
    let hit = |tick, by, who| Hit { tick, by: Some(by), who, damage: 100, weapon: "ak47".into(), hitgroup: "head".into() };
    let mut shots: Vec<Shot> = burst(640, 0, 4).chain(burst(600, 1, 3)).chain(burst(1120, 0, 9)).chain(burst(1090, 2, 2)).chain(burst(1600, 0, 1)).collect();
    shots.sort_by_key(|s| s.tick);
    let best = take(4, KILLS.iter().zip(1..).map(|(&t, v)| kill(t, 0, v)).collect(), shots, KILLS.iter().zip(1..).map(|(&t, v)| hit(t, 0, v)).collect());
    let mut shots: Vec<Shot> = burst(930, 0, 5).chain(burst(DEATH, 3, 8)).collect();
    shots.sort_by_key(|s| s.tick);
    let worst = take(9, vec![kill(DEATH, 3, 0)], shots, vec![hit(DEATH, 3, 0)]);
    vec![best, worst]
}

/// 48 seconds: a hook, the round with its last kill in slow motion, the
/// mistake with a stop at the death, and an outro.
pub fn plan() -> Plan {
    let scene = |part, take, time: &[(f32, f64)]| Scene { part, take, start: time[0].0, end: time[time.len() - 1].0, time: time.to_vec() };
    let line = |part, start: f32, end: f32| Line { part_of: Some(part), start, end, ..Line::default() };
    Plan {
        shape: Default::default(),
        hero: HERO,
        map: "de_test".into(),
        scenes: vec![
            scene(Part::Hook, 0, &[(0.0, 1560.0), (0.7, 1600.0), (3.0, 1640.0)]),
            scene(Part::Best, 0, &[(3.0, 192.0), (16.5, 1056.0), (19.5, 1248.0), (22.0, 1568.0), (24.0, 1610.0), (29.0, 1930.0)]),
            scene(Part::Mistake, 1, &[(29.0, 400.0), (37.0, 912.0), (38.0, 965.0), (40.0, 965.0), (42.0, 1080.0)]),
            scene(Part::Outro, 0, &[(42.0, 1930.0), (48.0, 2300.0)]),
        ],
        lines: vec![
            line(Part::Hook, 0.5, 2.7),
            line(Part::Best, 3.6, 8.0),
            line(Part::Best, 10.6, 14.8),
            line(Part::Best, 17.6, 21.6),
            line(Part::Mistake, 29.6, 34.6),
            line(Part::Mistake, 38.2, 41.8),
            line(Part::Outro, 42.6, 46.4),
        ],
        seconds: 48.0,
    }
}

/// Follows the hero from behind, from another side every four seconds.
pub fn cameras(plan: &Plan, takes: &[Take]) -> Vec<Camera> {
    let mut last = [0.0; 3];
    (0..plan.frames())
        .map(|frame| {
            let second = frame as f32 / FPS as f32;
            if let Some((scene, tick)) = plan.at(second) {
                let take = &takes[scene.take];
                let hero = take.replay.player_index(plan.hero);
                last = hero.and_then(|h| take.pose_at(h, tick)).map_or(last, |p| p.at);
            }
            let side = [-1.0, 0.6, -0.3, 1.0][(second / 4.0) as usize % 4];
            Camera { eye: [last[0] - 180.0, last[1] + 170.0 * side, last[2] + 110.0], target: [last[0] + 200.0, last[1], last[2] + 50.0], roll: 0.0, fov: 70.0 }
        })
        .collect()
}
