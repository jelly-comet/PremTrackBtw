//! Finds throws by trying them: from every place to stand, every technique,
//! all around. A flight that has nothing near it is crossed in one go, which
//! makes the search several times faster and ends in the same place.

use std::collections::HashMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::Vec3;
use crate::flight::{self, FIRE_FUSE, FUSE, GRAVITY, Kind, Landing, State, TICK};
use crate::solid::Tree;
use crate::release::Technique;
use crate::spots::{Body, Hold, Spot};

/// Lets `ticks` go by with nothing in the way.
fn pass(s: &mut State, ticks: f64) {
    let t = ticks * TICK;
    s.at = [s.at[0] + s.speed[0] * t, s.at[1] + s.speed[1] * t, s.at[2] + s.speed[2] * t - GRAVITY / 2.0 * t * t];
    s.speed[2] -= GRAVITY * t;
}

/// [`flight::fly`] past everything the tree holds, several times faster.
pub fn fly(tree: &Tree, kind: Kind, start: State) -> Landing {
    let mut s = start;
    let (mut tick, mut bounces) = (0, 0);
    let end = match kind {
        Kind::Smoke => 64 * 20,
        Kind::Timed => FUSE,
        Kind::Fire => FIRE_FUSE,
    };
    let bottom = tree.bounds().map_or(f64::INFINITY, |(min, _)| f64::from(min[2]) - 100.0);
    while tick < end {
        // Within a tick the game moves along straight lines, up to 0.0024
        // beside the curve.
        let clear = tree.clear(s.at, s.speed, GRAVITY, 0.01, f64::from((end - tick).min(32)) * TICK);
        let n = (clear / TICK).floor();
        if n >= 1.0 {
            pass(&mut s, n);
            tick += n as u32;
        } else {
            let mut burst = false;
            flight::step(tree, &mut s, |_| true, |hit, _, _| {
                bounces += 1;
                burst |= hit.normal[2] >= flight::FIRE_GROUND;
            });
            tick += 1;
            if s.speed == [0.0; 3] && kind == Kind::Smoke || burst && kind == Kind::Fire {
                return Landing { at: s.at, ticks: tick, bounces, settled: true };
            }
        }
        if s.at[2] < bottom {
            return Landing { at: s.at, ticks: tick, bounces, settled: false };
        }
    }
    Landing { at: s.at, ticks: tick, bounces, settled: kind != Kind::Smoke }
}

/// What the player does and how hard they throw.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Way {
    pub technique: Technique,
    /// 1 with the left button, 0 with the right one, a half with both.
    pub strength: f64,
}

/// The ways the search tries. Together they are what players use, except for
/// running backwards or sideways: 97 of 100 throws on the move go forward.
pub const WAYS: [Way; 10] = [
    Way { technique: Technique::Stand, strength: 1.0 },
    Way { technique: Technique::Stand, strength: 0.5 },
    Way { technique: Technique::Stand, strength: 0.0 },
    Way { technique: Technique::Crouch, strength: 1.0 },
    Way { technique: Technique::Jump, strength: 1.0 },
    Way { technique: Technique::Run(0), strength: 1.0 },
    Way { technique: Technique::Run(40), strength: 1.0 },
    Way { technique: Technique::Run(40), strength: 0.0 },
    Way { technique: Technique::RunJump(0), strength: 1.0 },
    Way { technique: Technique::RunJump(40), strength: 1.0 },
];

/// A map to search.
pub struct Field<'a> {
    /// What stops grenades.
    pub tree: &'a Tree,
    pub body: &'a Body,
}

impl Field<'_> {
    /// The grenade as it leaves the hand of a player who starts at `spot`, or
    /// nothing if it can't be thrown like that there.
    pub fn release(&self, spot: &Spot, way: Way, yaw: f64, pitch: f64) -> Option<State> {
        let (far, _) = way.technique.walks();
        let mut from = spot.at;
        if far > 0.0 {
            // The height at the end counts, the way there is level.
            from[2] = self.body.run(spot.at, yaw, far)?[2];
        }
        self.leave(spot, from, way, yaw, pitch)
    }

    fn leave(&self, spot: &Spot, from: Vec3, way: Way, yaw: f64, pitch: f64) -> Option<State> {
        let thrower = way.technique.thrower(from, spot.dip, pitch, yaw);
        thrower.has_room(way.strength, self.tree).then(|| thrower.release(way.strength))
    }
}

/// How far apart the tried aims are, in degrees.
pub const APART: f64 = 1.5;
/// Aims tried go from almost straight up to somewhat down.
const PITCHES: (f64, f64) = (-88.5, 31.5);
/// Landings this close together are one place, as are standing spots within a
/// zone.
pub const PLACE: f64 = 32.0;
pub const ZONE: f64 = 64.0;
/// How far the aim is moved to see how exact it has to be, in degrees.
const NUDGE: f64 = 0.25;

/// Directions a run is looked up for.
const WAYS_ROUND: usize = 120;

/// A throw the search found.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Found {
    /// Which of the spots and ways given to [`find`].
    pub spot: u32,
    pub way: u8,
    pub yaw: f32,
    pub pitch: f32,
    pub at: [f32; 3],
    pub ticks: u16,
    pub bounces: u8,
    /// How far it lands off, in units, if the aim is a quarter of a degree off:
    /// the worst of four directions.
    pub loose: f32,
}

/// The aims to try, row by row; a row is one pitch, with as many yaws as keep
/// them [`APART`].
fn rows() -> Vec<(f64, usize)> {
    let n = ((PITCHES.1 - PITCHES.0) / APART).round() as usize;
    (0..=n)
        .map(|i| {
            let pitch = PITCHES.0 + i as f64 * APART;
            (pitch, ((360.0 / APART * pitch.to_radians().cos()).ceil() as usize).max(8))
        })
        .collect()
}

fn away(a: Vec3, b: Vec3) -> f64 {
    crate::length(crate::sub(a, b))
}

/// How good a throw is to have, lower is better: one that forgives, from a
/// place that is easy to find again, and that arrives soon.
fn cost(hold: Hold, loose: f64, landing: &Landing) -> f64 {
    let place = match hold {
        Hold::Corner => 0.0,
        Hold::Wall => 15.0,
        Hold::Open => 30.0,
    };
    place + loose.min(200.0) + f64::from(landing.ticks) * TICK * 4.0 + f64::from(landing.bounces) * 3.0
}

/// Tries every way from every spot, and keeps for each zone of standing spots,
/// way and landing place the best throw. `wanted` says which
/// landings are of use. Runs on `threads` threads; `told` hears how many zones
/// of how many are done.
pub fn find(
    field: &Field,
    kind: Kind,
    spots: &[Spot],
    ways: &[Way],
    wanted: impl Fn(Vec3) -> bool + Sync,
    threads: usize,
    told: impl Fn(usize, usize) + Sync,
) -> Vec<Found> {
    let cell = |x: f64, width: f64| (x / width).floor() as i32;
    let mut zones: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, s) in spots.iter().enumerate() {
        zones.entry(s.at.map(|x| cell(x, ZONE))).or_default().push(i as u32);
    }
    let mut zones: Vec<_> = zones.into_iter().collect();
    zones.sort_unstable();
    let rows = rows();
    let (next, done, out) = (AtomicUsize::new(0), AtomicUsize::new(0), Mutex::new(Vec::new()));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut grid: Vec<Vec<Option<Landing>>> = rows.iter().map(|(_, n)| vec![None; *n]).collect();
                while let Some((_, zone)) = zones.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut found = Vec::new();
                    for (w, way) in ways.iter().enumerate() {
                        let mut best: HashMap<[i32; 3], (f64, Found)> = HashMap::new();
                        for &spot in zone {
                            let stand = &spots[spot as usize];
                            // Where each direction leads, looked up only once.
                            let (far, _) = way.technique.walks();
                            let ends: Vec<Option<Vec3>> = (0..if far > 0.0 { WAYS_ROUND } else { 0 })
                                .map(|i| field.body.run(stand.at, i as f64 * 360.0 / WAYS_ROUND as f64, far))
                                .collect();
                            let land = |yaw: f64, pitch: f64| {
                                let mut from = stand.at;
                                if far > 0.0 {
                                    from[2] = ends[(yaw / 360.0 * WAYS_ROUND as f64).round() as usize % WAYS_ROUND]?[2];
                                }
                                let l = fly(field.tree, kind, field.leave(stand, from, *way, yaw, pitch)?);
                                l.settled.then_some(l)
                            };
                            for (row, (pitch, n)) in grid.iter_mut().zip(&rows) {
                                for (i, place) in row.iter_mut().enumerate() {
                                    *place = land(360.0 * i as f64 / *n as f64, *pitch);
                                }
                            }
                            for (r, (pitch, n)) in rows.iter().enumerate() {
                                for i in 0..*n {
                                    let Some(l) = grid[r][i].filter(|l| wanted(l.at)) else { continue };
                                    // The aims around it, on its row and the two next to it.
                                    let beside = |row: usize| {
                                        let m = rows[row].1;
                                        grid[row][((i as f64 / *n as f64 * m as f64).round() as usize) % m]
                                    };
                                    let around = [
                                        grid[r][(i + 1) % n],
                                        grid[r][(i + n - 1) % n],
                                        r.checked_sub(1).and_then(beside),
                                        (r + 1 < rows.len()).then(|| beside(r + 1)).flatten(),
                                    ];
                                    let mut off = around.map(|a| a.map_or(200.0, |a| away(a.at, l.at)));
                                    off.sort_unstable_by(f64::total_cmp);
                                    // As far as it would be for a nudge, going by the middle two.
                                    let loose = (off[1] + off[2]) / 2.0 * NUDGE / APART;
                                    let cost = cost(stand.hold, loose, &l);
                                    let place = l.at.map(|x| cell(x, PLACE));
                                    if best.get(&place).is_some_and(|b| b.0 <= cost) {
                                        continue;
                                    }
                                    let yaw = 360.0 * i as f64 / *n as f64;
                                    best.insert(
                                        place,
                                        (
                                            cost,
                                            Found {
                                                spot,
                                                way: w as u8,
                                                yaw: yaw as f32,
                                                pitch: *pitch as f32,
                                                at: l.at.map(|x| x as f32),
                                                ticks: l.ticks as u16,
                                                bounces: l.bounces.min(255) as u8,
                                                loose: 0.0,
                                            },
                                        ),
                                    );
                                }
                            }
                        }
                        for (_, mut f) in best.into_values() {
                            f.loose = loose(field, kind, *way, &spots[f.spot as usize], &f);
                            found.push(f);
                        }
                    }
                    out.lock().unwrap().append(&mut found);
                    told(done.fetch_add(1, Ordering::Relaxed) + 1, zones.len());
                }
            });
        }
    });
    let mut out = out.into_inner().unwrap();
    out.sort_unstable_by_key(|f| (f.spot, f.way, (f.yaw * 1000.0) as i32, (f.pitch * 1000.0) as i32));
    out
}

/// How far off a throw lands if the aim is a little off.
fn loose(field: &Field, kind: Kind, way: Way, spot: &Spot, f: &Found) -> f32 {
    let (yaw, pitch) = (f64::from(f.yaw), f64::from(f.pitch));
    let sideways = NUDGE / pitch.to_radians().cos().max(0.05);
    let at = f.at.map(f64::from);
    [(sideways, 0.0), (-sideways, 0.0), (0.0, NUDGE), (0.0, -NUDGE)]
        .into_iter()
        .map(|(dy, dp)| {
            let l = field.release(spot, way, yaw + dy, pitch + dp).map(|s| fly(field.tree, kind, s));
            l.filter(|l| l.settled).map_or(999.0, |l| away(l.at, at))
        })
        .fold(0.0, f64::max) as f32
}
