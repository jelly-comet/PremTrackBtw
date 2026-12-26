//! The engine's own numbers (crates/engine/src/features.rs), worked out faster for many worlds that
//! differ in one player: what each cell sees and reaches is kept. A test holds it to the engine's results.

use cs2_engine::training::{Features, Map, plain};
use cs2_engine::{Bomb, Engine, Player, Point, Primary, Side, Snapshot};

use crate::trees::Trees;

const FAR: f32 = 25.5;
const REGIONS: usize = 24;
const CELLS: usize = 448;
const WORDS: usize = CELLS.div_ceil(64);
type Bits = [u64; WORDS];

/// Where a player stands and what they have in view.
#[derive(Clone, Copy)]
pub struct Seat {
    pub cell: usize,
    view: Bits,
}

pub struct Fast {
    trees: Trees,
    /// Per cell, the cells within four seconds' walk to it.
    near: Vec<(Vec<u16>, Bits)>,
    /// Per side and cell, a player there who looks where that side usually does.
    pub usual: [Vec<Seat>; 2],
    pub sites: [usize; 2],
}

impl Fast {
    pub fn new(map: &Map, yaw: [&[f32]; 2]) -> Fast {
        assert!(map.cells.len() <= CELLS);
        let n = map.cells.len();
        let near = (0..n).map(|c| {
            let l: Vec<u16> = (0..n).filter(|k| map.time(*k, c) < 4.0).map(|k| k as u16).collect();
            let mut b = [0; WORDS];
            l.iter().for_each(|k| b[usize::from(*k) / 64] |= 1 << (k % 64));
            (l, b)
        });
        Fast {
            trees: Trees::read(include_bytes!("../../../../crates/engine/model/full.bin")),
            near: near.collect(),
            usual: yaw.map(|yaw| (0..n).map(|c| Seat::new(map, c, map.cells[c], yaw[c])).collect()),
            sites: map.sites.map(|s| map.cell(s)),
        }
    }

    /// The numbers that don't depend on where anyone is.
    pub fn plain(now: &Snapshot, cs2: bool, maps: &[Map]) -> Vec<f32> {
        let mut f = Features::default();
        plain(now, cs2, maps, &mut f);
        f.values
    }

    /// The same as the engine's `t_chance`, for a round that is still open and has no plant.
    pub fn t_chance(&self, now: &Snapshot, seats: &[Seat; 10], map: &Map, room: &mut Vec<f32>, plain: &[f32]) -> f32 {
        room.clear();
        room.extend(plain);
        placed(self, now, seats, map, room);
        1.0 / (1.0 + (-self.trees.score(room)).exp())
    }
}

impl Seat {
    pub fn new(map: &Map, cell: usize, at: Point, yaw: f32) -> Seat {
        let (y, x) = yaw.to_radians().sin_cos();
        let mut view = [0; WORDS];
        (0..map.cells.len()).filter(|k| map.sees(cell, *k) && in_view([x, y], at, map.cells[*k])).for_each(|k| view[k / 64] |= 1 << (k % 64));
        Seat { cell, view }
    }
}

/// The five values of a team, smallest first; `rest` stands for the dead.
fn five(out: &mut Vec<f32>, mut values: Vec<f32>, rest: f32) {
    values.sort_by(f32::total_cmp);
    out.extend((0..5).map(|i| values.get(i).copied().unwrap_or(rest)));
}

/// The largest difference between this and the engine over some snapshots of real matches.
pub fn check(engine: &Engine, fast: &Fast, now: &Snapshot, cs2: bool, map: &Map, maps: &[Map]) -> f32 {
    let seats = std::array::from_fn(|s| Seat::new(map, map.cell(now.players[s].at), now.players[s].at, now.players[s].yaw));
    (fast.t_chance(now, &seats, map, &mut vec![], &Fast::plain(now, cs2, maps)) - engine.t_chance(now)).abs()
}

/// Seconds a planted bomb takes to go off, and to defuse without a kit and with one.
const FUSE: f32 = 40.0;
const DEFUSE: [f32; 2] = [10.0, 5.0];
/// How wide a smoke cloud is around its middle.
const SMOKE: f32 = 144.0;
/// What a player sees: 45 degrees to each side of the crosshair.
const VIEW_COS: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Eyes above the feet.
const EYES: f32 = 60.0;

const SIDES: [(Side, &str); 2] = [(Side::T, "t"), (Side::Ct, "ct")];

fn count(players: &[&Player], what: impl Fn(&Player) -> bool) -> f32 {
    players.iter().filter(|p| what(p)).count() as f32
}

fn sum(players: &[&Player], what: impl Fn(&Player) -> f32) -> f32 {
    players.iter().map(|p| what(p)).sum()
}

fn bomb_left(now: &Snapshot) -> f32 {
    match now.bomb {
        Bomb::Planted { seconds, .. } => (FUSE - seconds).max(0.0),
        _ => FUSE,
    }
}

/// How far a point is from the line between two others.
fn off_line(p: Point, a: Point, b: Point) -> f32 {
    let line = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let to = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let dot = |x: [f32; 3], y: [f32; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    let along = (dot(to, line) / dot(line, line).max(1.0)).clamp(0.0, 1.0);
    let gap = [0, 1, 2].map(|i| to[i] - along * line[i]);
    dot(gap, gap).sqrt()
}

/// How many degrees a player's crosshair is off a point, on the flat.
fn turn(p: &Player, to: Point) -> f32 {
    let angle = (to[1] - p.at[1]).atan2(to[0] - p.at[0]).to_degrees();
    ((angle - p.yaw + 180.0).rem_euclid(360.0) - 180.0).abs()
}

/// Whether a point is in a player's view, walls aside.
fn looks_at(p: &Player, to: Point) -> bool {
    let (y, x) = p.yaw.to_radians().sin_cos();
    in_view([x, y], p.at, to)
}

fn in_view(look: [f32; 2], from: Point, to: Point) -> bool {
    let (x, y) = (to[0] - from[0], to[1] - from[1]);
    look[0] * x + look[1] * y >= VIEW_COS * x.hypot(y)
}

fn eyes(p: Point) -> Point {
    [p[0], p[1], p[2] + EYES]
}

/// Straight distance, with height counting double: another floor is far.
fn apart(a: Point, b: Point) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + 4.0 * (a[2] - b[2]).powi(2)).sqrt()
}

/// Where everyone is and looks, and what that gives them.
pub fn placed(fast: &Fast, now: &Snapshot, seats: &[Seat; 10], map: &Map, out: &mut Vec<f32>) {
    let teams = SIDES.map(|(side, _)| now.alive(side).collect::<Vec<&Player>>());
    let cells = [Side::T, Side::Ct].map(|s| now.players.iter().zip(seats).filter(|x| x.0.health > 0.0 && x.0.side == s).map(|x| x.1.cell).collect::<Vec<usize>>());
    let sites = fast.sites;
    let (bomb, down) = match now.bomb {
        Bomb::Planted { at, .. } | Bomb::Dropped { at } => (Some(at), true),
        Bomb::Carried => (teams[0].iter().find(|p| p.bomb).map(|p| p.at), false),
    };
    let bomb_cell = match now.bomb {
        Bomb::Carried => now.players.iter().zip(seats).find(|x| x.0.bomb && x.0.health > 0.0).map(|x| x.1.cell),
        _ => bomb.map(|at| map.cell(at)),
    };
    let clear = |a: Point, b: Point| now.smokes.iter().all(|s| off_line([s[0], s[1], s[2] + 60.0], eyes(a), eyes(b)) > SMOKE);

    // Who could see whom: T by CT.
    let sight: Vec<Vec<bool>> = (teams[0].iter().zip(&cells[0]))
        .map(|(t, tc)| teams[1].iter().zip(&cells[1]).map(|(c, cc)| map.sees(*tc, *cc) && clear(t.at, c.at)).collect())
        .collect();
    let sees = |side: usize, me: usize, other: usize| if side == 0 { sight[me][other] } else { sight[other][me] };
    let mut duels = [0.0; 4];
    for (i, t) in teams[0].iter().enumerate() {
        for (_, c) in teams[1].iter().enumerate().filter(|(j, _)| sight[i][*j]) {
            let (t_looks, ct_looks) = (looks_at(t, c.at), looks_at(c, t.at));
            duels[usize::from(t_looks) + 2 * usize::from(ct_looks)] += 1.0;
        }
    }
    out.extend(duels);

    // How soon each team could be in every cell, and which it watches.
    let mut soon = [[255u8; CELLS]; 2];
    let mut watched = [[0u64; WORDS]; 2];
    for (seat, p) in seats.iter().zip(&now.players).filter(|x| x.1.health > 0.0) {
        let side = usize::from(p.side == Side::Ct);
        for (best, time) in soon[side].iter_mut().zip(map.times(seat.cell)) {
            *best = (*best).min(*time);
        }
        watched[side].iter_mut().zip(&seat.view).for_each(|(w, v)| *w |= v);
    }
    let [t, ct] = &soon;
    let n = map.cells.len();
    let mut nearer = [0u8; CELLS];
    let mut lead = [0i16; CELLS];
    for k in 0..n {
        nearer[k] = u8::from(t[k] < ct[k]);
        lead[k] = (i16::from(ct[k]) - i16::from(t[k])).clamp(-80, 80);
    }
    let bomb_near = bomb_cell.map(|c| &fast.near[c]);
    for near in [None, Some(&fast.near[sites[0]]), Some(&fast.near[sites[1]]), bomb_near] {
        let (mut size, mut first, mut by) = (0i32, 0i32, 0i32);
        let mut watch = [0u32; 3];
        match near {
            None => {
                size = n as i32;
                first = nearer[..n].iter().map(|v| i32::from(*v)).sum();
                by = lead[..n].iter().map(|v| i32::from(*v)).sum();
            }
            Some(near) => for &k in &near.0 {
                let k = usize::from(k);
                size += 1;
                first += i32::from(nearer[k]);
                by += i32::from(lead[k]);
            },
        }
        for w in 0..WORDS {
            let m = near.map_or(u64::MAX, |x| x.1[w]);
            let (a, b) = (watched[0][w] & m, watched[1][w] & m);
            watch[0] += (a & !b).count_ones();
            watch[1] += (b & !a).count_ones();
            watch[2] += (a & b).count_ones();
        }
        let size = size.max(1) as f32;
        out.extend([first as f32 / size, by as f32 / 10.0 / size, watch[0] as f32 / size, watch[1] as f32 / size, watch[2] as f32 / size]);
    }

    for i in 0..2 {
        let (team, at) = (&teams[i], &cells[i]);
        let (enemies, theirs) = (&teams[1 - i], &cells[1 - i]);
        let to = |cell: usize| at.iter().map(|c| map.time(*c, cell)).collect::<Vec<f32>>();
        for site in sites {
            five(out, to(site), FAR);
            out.push(to(site).iter().filter(|t| **t < 3.0).count() as f32);
            let snipers = team.iter().zip(to(site)).filter(|(p, _)| p.primary == Primary::Sniper).map(|(_, t)| t);
            out.push(snipers.fold(FAR, f32::min));
        }
        // Speed towards each site, along a straight line.
        for site in map.sites {
            let towards = team.iter().map(|p| {
                let line = [site[0] - p.at[0], site[1] - p.at[1]];
                (p.velocity[0] * line[0] + p.velocity[1] * line[1]) / line[0].hypot(line[1]).max(1.0)
            });
            out.push(towards.sum());
        }
        out.push(count(team, |p| p.velocity[0].hypot(p.velocity[1]) > 150.0));
        out.push(count(team, |p| p.velocity[0].hypot(p.velocity[1]) < 20.0));

        let to_bomb = bomb_cell.map(&to).unwrap_or_default();
        five(out, to_bomb.clone(), FAR);
        let sees_bomb = bomb_cell.map_or(0, |b| at.iter().filter(|c| map.sees(**c, b)).count());
        out.push(if down { sees_bomb as f32 } else { -1.0 });
        if i == 1 {
            // Seconds to spare for each CT to walk to the bomb and defuse it.
            let planted = matches!(now.bomb, Bomb::Planted { .. });
            let spare = team.iter().zip(&to_bomb).map(|(p, t)| t + DEFUSE[usize::from(p.kit)] - bomb_left(now));
            five(out, if planted { spare.collect() } else { vec![-FUSE; 5] }, FUSE);
        }

        let nearest = |points: &[usize], from: usize, skip: Option<usize>| {
            let others = points.iter().enumerate().filter(|(j, _)| Some(*j) != skip);
            others.map(|(_, c)| map.time(from, *c)).fold(FAR, f32::min)
        };
        five(out, at.iter().map(|c| nearest(theirs, *c, None)).collect(), FAR);
        five(out, at.iter().enumerate().map(|(j, c)| nearest(at, *c, Some(j))).collect(), FAR);
        let straight = |p: &&Player| enemies.iter().map(|e| apart(p.at, e.at)).fold(9999.0, f32::min);
        five(out, team.iter().map(straight).collect(), 9999.0);
        let aim = |(j, p): (usize, &&Player)| {
            let seen = enemies.iter().enumerate().filter(|(k, _)| sees(i, j, *k)).map(|(_, e)| turn(p, e.at));
            seen.fold(180.0, f32::min)
        };
        five(out, team.iter().enumerate().map(aim).collect(), 180.0);
        let exposed = |j: usize| (0..enemies.len()).filter(|k| sees(i, j, *k)).count() as f32;
        out.push((0..team.len()).map(exposed).fold(0.0, f32::max));
        out.push((0..team.len()).filter(|j| exposed(*j) > 0.0).count() as f32);

        let middle = [0, 1, 2].map(|k| sum(team, |p| p.at[k]) / (team.len() as f32).max(1.0));
        out.extend(middle);
        out.push(sum(team, |p| apart(p.at, middle)) / (team.len() as f32).max(1.0));
        let mut regions = [0.0; REGIONS];
        at.iter().for_each(|c| regions[usize::from(map.regions[*c])] += 1.0);
        out.extend(regions);
    }
    for (points, wide) in [(&now.smokes, 900.0), (&now.fires, 700.0)] {
        for site in map.sites {
            out.push(points.iter().filter(|p| apart(**p, site) < wide).count() as f32);
        }
        let near = |at: Point| points.iter().map(|p| apart(*p, at)).fold(9999.0, f32::min);
        out.push(if down { bomb.map_or(9999.0, near) } else { 9999.0 });
    }
    let bomb = bomb.unwrap_or_default();
    out.push(bomb[0]);
    out.push(bomb[1]);
}
