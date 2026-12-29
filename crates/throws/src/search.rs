//! Finds throws by trying them: from every place to stand, every technique,
//! all around. A flight that has nothing near it is crossed in one go, which
//! makes the search several times faster and ends in the same place.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use crate::{Vec3, away};
use crate::flight::{self, FIRE_FUSE, FUSE, GRAVITY, Kind, LONGEST, Landing, State, TICK};
use crate::solid::Tree;
use crate::release::Technique;
use crate::spots::{Body, Hold, Spot};
use crate::world::{Shapes, stays, there};

/// Lets `ticks` go by with nothing in the way.
fn pass(s: &mut State, ticks: f64) {
    let t = ticks * TICK;
    s.at = [s.at[0] + s.speed[0] * t, s.at[1] + s.speed[1] * t, s.at[2] + s.speed[2] * t - GRAVITY / 2.0 * t * t];
    s.speed[2] -= GRAVITY * t;
}

/// Goes on in one leap with nothing in the way, not past the tick `until`, or
/// else by one tick. Says where a bottle would have burst on the ground.
#[inline]
fn leap(tree: &Tree, s: &mut State, tick: &mut u32, bounces: &mut u32, until: u32) -> Option<Vec3> {
    // Within a tick the game moves along straight lines, up to 0.0024
    // beside the curve.
    let clear = tree.clear(s.at, s.speed, GRAVITY, 0.01, f64::from((until - *tick).min(32)) * TICK);
    let n = (clear / TICK).floor();
    if n >= 1.0 {
        pass(s, n);
        *tick += n as u32;
        return None;
    }
    let mut burst = None;
    flight::step(tree, s, |_| true, |hit, before| {
        *bounces += 1;
        if hit.normal[2] >= flight::FIRE_GROUND {
            burst = burst.or(Some(before.at));
        }
    });
    *tick += 1;
    burst
}

/// Below this, a grenade has left the map.
fn bottom(tree: &Tree) -> f64 {
    tree.bounds().map_or(f64::INFINITY, |(min, _)| f64::from(min[2]) - 100.0)
}

/// [`flight::fly`] past everything the tree holds, several times faster.
pub fn fly(tree: &Tree, kind: Kind, start: State) -> Landing {
    fly_while(tree, kind, start, |_, _| true)
}

/// [`fly`], given up in the air once `worth` says no to its ticks and bounces.
pub fn fly_while(tree: &Tree, kind: Kind, start: State, worth: impl Fn(u32, u32) -> bool) -> Landing {
    let mut s = start;
    let (mut tick, mut bounces) = (0, 0);
    let end = match kind {
        Kind::Smoke => LONGEST,
        Kind::Timed => FUSE,
        Kind::Fire => FIRE_FUSE,
    };
    let bottom = bottom(tree);
    while tick < end {
        let burst = leap(tree, &mut s, &mut tick, &mut bounces, end);
        if let Some(at) = burst.filter(|_| kind == Kind::Fire) {
            return Landing { at, ticks: tick, bounces, settled: true };
        }
        if s.speed == [0.0; 3] && kind == Kind::Smoke {
            return Landing { at: s.at, ticks: tick, bounces, settled: true };
        }
        if s.at[2] < bottom || !worth(tick, bounces) {
            return Landing { at: s.at, ticks: tick, bounces, settled: false };
        }
    }
    Landing { at: s.at, ticks: tick, bounces, settled: kind != Kind::Smoke }
}

/// The kinds of grenade, in the order [`fly_all`] gives their ends.
pub const KINDS: [Kind; 3] = [Kind::Smoke, Kind::Timed, Kind::Fire];

/// Where each kind of grenade ends that leaves the hand like this. All fly the
/// same until they go off, so one flight is enough.
pub fn fly_all(tree: &Tree, start: State) -> [Option<Landing>; 3] {
    let mut s = start;
    let (mut tick, mut bounces) = (0, 0);
    let (mut timed, mut fire) = (None, None);
    let bottom = bottom(tree);
    while tick < LONGEST {
        // Not past a moment in which one goes off.
        let next = [FUSE, FIRE_FUSE, LONGEST].into_iter().find(|t| *t > tick).unwrap_or(tick + 1);
        let burst = leap(tree, &mut s, &mut tick, &mut bounces, next);
        let here = Landing { at: s.at, ticks: tick, bounces, settled: true };
        if fire.is_none() && (burst.is_some() || tick >= FIRE_FUSE) {
            fire = Some(Landing { at: burst.unwrap_or(s.at), ..here });
        }
        let rests = s.speed == [0.0; 3];
        if timed.is_none() && (tick >= FUSE || rests) {
            timed = Some(Landing { ticks: FUSE, ..here });
        }
        if rests {
            return [Some(here), timed, fire];
        }
        if s.at[2] < bottom {
            break;
        }
    }
    [None, timed, fire]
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

/// Ways players use less often. The usual search leaves them out; a map can be
/// searched for them apart. Their places go on after those of [`WAYS`].
pub const MORE: [Way; 13] = [
    Way { technique: Technique::Jump, strength: 0.0 },
    Way { technique: Technique::Jump, strength: 0.5 },
    Way { technique: Technique::Run(0), strength: 0.5 },
    Way { technique: Technique::Run(40), strength: 0.5 },
    Way { technique: Technique::RunJump(40), strength: 0.0 },
    Way { technique: Technique::RunTo(40, 90), strength: 1.0 },
    Way { technique: Technique::RunTo(40, 90), strength: 0.5 },
    Way { technique: Technique::RunTo(40, 90), strength: 0.0 },
    Way { technique: Technique::RunTo(40, -90), strength: 1.0 },
    Way { technique: Technique::RunTo(40, -90), strength: 0.5 },
    Way { technique: Technique::RunTo(40, -90), strength: 0.0 },
    Way { technique: Technique::RunJumpTo(40, 45), strength: 0.0 },
    Way { technique: Technique::RunJumpTo(40, -45), strength: 0.0 },
];

/// The way with that number: its place in [`WAYS`] and then [`MORE`]. Lists of
/// throws are kept with these, so none may ever get another one.
pub fn way(number: u8) -> Option<Way> {
    WAYS.iter().chain(&MORE).nth(number.into()).copied()
}

/// What a [`Field`] looks at, made from a map.
pub struct Ready {
    tree: Tree,
    fresh: Tree,
    body: Body,
}

impl Ready {
    pub fn new(shapes: &Shapes) -> Self {
        let fresh = shapes.tree(flight::HALF, |p| there(p) && flight::stops(p));
        let tree = shapes.tree(flight::HALF, |p| stays(p) && flight::stops(p));
        Self { tree, fresh, body: Body::new(shapes, stays) }
    }

    pub fn field(&self) -> Field<'_> {
        Field { tree: &self.tree, fresh: &self.fresh, body: &self.body }
    }
}

/// A map to search.
pub struct Field<'a> {
    /// What always stops grenades: without doors, and without windows and other
    /// things that break.
    pub tree: &'a Tree,
    /// The same with closed doors and whole windows.
    pub fresh: &'a Tree,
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
            from[2] = self.body.run(spot.at, yaw + way.technique.side(), far)?[2];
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

/// A throw that lands this far off for a small slip, in units, is of no use to
/// anyone: how far exactly isn't worth the time.
pub const HOPELESS: f64 = 80.0;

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
    /// Whether it lands the same with doors closed and windows whole. Only
    /// known if `loose` is below [`HOPELESS`], else `false`.
    pub free: bool,
    /// How far it lands off, in units, if the aim is a quarter of a degree off:
    /// the worst of four directions. From [`HOPELESS`] on only roughly.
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
/// way and landing place the best throw of each kind. `wanted` says whether a
/// kind (its place in [`KINDS`]) is of use at a place, and how far apart, in units,
/// two such ends are different places, [`PLACE`] or more. Runs on `threads` threads. `found` gets the throws of a
/// kind, a zone at a time, and `told` how many zones of
/// how many are done.
pub fn find(
    field: &Field,
    spots: &[Spot],
    ways: &[Way],
    wanted: impl Fn(usize, Vec3) -> Option<f64> + Sync,
    threads: usize,
    found: impl Fn(usize, &[Found]) + Sync,
    told: impl Fn(usize, usize) + Sync,
) {
    let cell = |x: f64, width: f64| (x / width).floor() as i32;
    let mut zones: HashMap<[i32; 3], Vec<u32>> = HashMap::new();
    for (i, s) in spots.iter().enumerate() {
        zones.entry(s.at.map(|x| cell(x, ZONE))).or_default().push(i as u32);
    }
    let mut zones: Vec<_> = zones.into_iter().collect();
    zones.sort_unstable();
    let rows = rows();
    let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut grid: Vec<Vec<[Option<Landing>; 3]>> = rows.iter().map(|(_, n)| vec![[None; 3]; *n]).collect();
                while let Some((_, zone)) = zones.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let mut out: [Vec<Found>; 3] = Default::default();
                    for (w, way) in ways.iter().enumerate() {
                        let mut best: [HashMap<[i32; 4], (f64, Found)>; 3] = Default::default();
                        for &spot in zone {
                            try_all(field, &spots[spot as usize], *way, &rows, &mut grid);
                            for (kind, best) in best.iter_mut().enumerate() {
                                choose(&grid, &rows, kind, |yaw, pitch, l, loose| {
                                    let Some(apart) = wanted(kind, l.at) else { return };
                                    let cost = cost(spots[spot as usize].hold, loose, l);
                                    let [x, y, z] = l.at.map(|x| cell(x, apart));
                                    let place = [x, y, z, apart as i32];
                                    if best.get(&place).is_none_or(|b| b.0 > cost) {
                                        let f = Found {
                                            spot,
                                            way: w as u8,
                                            yaw: yaw as f32,
                                            pitch: pitch as f32,
                                            at: l.at.map(|x| x as f32),
                                            ticks: l.ticks as u16,
                                            bounces: l.bounces.min(255) as u8,
                                            free: false,
                                            loose: loose as f32,
                                        };
                                        best.insert(place, (cost, f));
                                    }
                                });
                            }
                        }
                        for (kind, best) in best.into_iter().enumerate() {
                            out[kind].extend(best.into_values().map(|(_, f)| {
                                let spot = &spots[f.spot as usize];
                                if f64::from(f.loose) >= HOPELESS {
                                    return f;
                                }
                                let loose = loose(field, KINDS[kind], *way, spot, &f);
                                let free = f64::from(loose) < HOPELESS && is_free(field, KINDS[kind], *way, spot, &f);
                                Found { free, loose, ..f }
                            }));
                        }
                    }
                    for (kind, list) in out.iter_mut().enumerate() {
                        list.sort_unstable_by(|a, b| (a.spot, a.way).cmp(&(b.spot, b.way)).then(a.yaw.total_cmp(&b.yaw)).then(a.pitch.total_cmp(&b.pitch)));
                        found(kind, list);
                    }
                    told(done.fetch_add(1, Ordering::Relaxed) + 1, zones.len());
                }
            });
        }
    });
}

/// One given throw, judged as [`find`] judges those it finds. `kind` is its place
/// in [`KINDS`], `number` that of the [`way`]. `None` if there is no such way, it
/// can't be thrown there or doesn't come to rest.
pub fn check(field: &Field, kind: usize, number: u8, spot: &Spot, yaw: f64, pitch: f64) -> Option<Found> {
    let technique = way(number)?;
    let l = fly(field.tree, KINDS[kind], field.release(spot, technique, yaw, pitch)?);
    let f = Found {
        spot: 0,
        way: number,
        yaw: yaw as f32,
        pitch: pitch as f32,
        at: l.at.map(|x| x as f32),
        ticks: l.ticks as u16,
        bounces: l.bounces.min(255) as u8,
        free: false,
        loose: 0.0,
    };
    l.settled.then(|| Found { free: is_free(field, KINDS[kind], technique, spot, &f), loose: loose(field, KINDS[kind], technique, spot, &f), ..f })
}

/// Throws in every direction from a spot, and writes down where it ends.
fn try_all(field: &Field, spot: &Spot, way: Way, rows: &[(f64, usize)], grid: &mut [Vec<[Option<Landing>; 3]>]) {
    // Where each direction leads, looked up only once.
    let (far, _) = way.technique.walks();
    let ends: Vec<Option<Vec3>> = (0..if far > 0.0 { WAYS_ROUND } else { 0 })
        .map(|i| field.body.run(spot.at, i as f64 * 360.0 / WAYS_ROUND as f64, far))
        .collect();
    for (row, (pitch, n)) in grid.iter_mut().zip(rows) {
        for (i, ends_at) in row.iter_mut().enumerate() {
            let yaw = 360.0 * i as f64 / *n as f64;
            let mut from = Some(spot.at);
            if far > 0.0 {
                let to = (yaw + way.technique.side()).rem_euclid(360.0);
                let end = ends[(to / 360.0 * WAYS_ROUND as f64).round() as usize % WAYS_ROUND];
                from = end.map(|e| [spot.at[0], spot.at[1], e[2]]);
            }
            let start = from.and_then(|from| field.leave(spot, from, way, yaw, *pitch));
            *ends_at = start.map_or([None; 3], |s| fly_all(field.tree, s));
        }
    }
}

/// Goes through the ends of one kind, each with its aim and about how far off
/// it lands for a nudge, going by the aims around it.
fn choose(grid: &[Vec<[Option<Landing>; 3]>], rows: &[(f64, usize)], kind: usize, mut take: impl FnMut(f64, f64, &Landing, f64)) {
    for (r, (pitch, n)) in rows.iter().enumerate() {
        for i in 0..*n {
            let Some(l) = &grid[r][i][kind] else { continue };
            // On its row and the two next to it.
            let beside = |row: usize| {
                let m = rows[row].1;
                grid[row][((i as f64 / *n as f64 * m as f64).round() as usize) % m][kind]
            };
            let around = [
                grid[r][(i + 1) % n][kind],
                grid[r][(i + n - 1) % n][kind],
                r.checked_sub(1).and_then(beside),
                (r + 1 < rows.len()).then(|| beside(r + 1)).flatten(),
            ];
            let mut off = around.map(|a| a.map_or(200.0, |a| away(a.at, l.at)));
            off.sort_unstable_by(f64::total_cmp);
            // The middle two: one odd neighbour doesn't count.
            take(360.0 * i as f64 / *n as f64, *pitch, l, (off[1] + off[2]) / 2.0 * NUDGE / APART);
        }
    }
}

/// Whether no door or window is in a throw's way.
fn is_free(field: &Field, kind: Kind, way: Way, spot: &Spot, f: &Found) -> bool {
    let start = field.release(spot, way, f.yaw.into(), f.pitch.into());
    start.is_some_and(|s| away(fly(field.fresh, kind, s).at, f.at.map(f64::from)) < 1.0)
}

/// How far off a throw lands if the aim is a little off.
fn loose(field: &Field, kind: Kind, way: Way, spot: &Spot, f: &Found) -> f32 {
    let (yaw, pitch) = (f64::from(f.yaw), f64::from(f.pitch));
    let sideways = NUDGE / pitch.to_radians().cos().max(0.05);
    let at = f.at.map(f64::from);
    let mut worst: f64 = 0.0;
    for (dy, dp) in [(sideways, 0.0), (-sideways, 0.0), (0.0, NUDGE), (0.0, -NUDGE)] {
        let l = field.release(spot, way, yaw + dy, pitch + dp).map(|s| fly(field.tree, kind, s));
        worst = worst.max(l.filter(|l| l.settled).map_or(999.0, |l| away(l.at, at)));
        if worst >= HOPELESS {
            break;
        }
    }
    worst as f32
}
