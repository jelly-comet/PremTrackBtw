//! What players usually do on each map, counted over the engine's training matches.

use std::collections::HashMap;

use cs2_engine::Point;
use cs2_engine::training::Map;

use crate::belief::watched;
use crate::data::{KEYS, Match, load};
use crate::each;

/// Lengths of a move, in seconds.
pub const LENGTHS: [usize; 2] = [4, 8];
/// Where the round's phases start, in seconds.
pub const PHASES: [f32; 4] = [0.0, 12.0, 30.0, 60.0];
/// Two-second steps of the clock.
pub const TIMES: usize = 60;
/// Distances up to which the chance to spot someone in view is counted apart.
const RANGES: [f32; 4] = [500.0, 1000.0, 2000.0, f32::INFINITY];

pub fn maps() -> Vec<Map> {
    Map::read(include_bytes!("../../../../crates/engine/model/maps.bin"))
}

pub fn phase(seconds: f32) -> usize {
    PHASES.iter().rposition(|p| seconds >= *p).unwrap_or(0)
}

pub fn clock(seconds: f32) -> usize {
    ((seconds.max(0.0) / 2.0) as usize).min(TIMES - 1)
}

/// The nearest cells of a grid of points, looked up instead of searched.
pub struct Cells(HashMap<[i32; 3], u16>);

impl Cells {
    pub fn new() -> Cells {
        Cells(HashMap::new())
    }

    pub fn of(&mut self, map: &Map, at: Point) -> usize {
        let key = [(at[0] / 24.0).round() as i32, (at[1] / 24.0).round() as i32, (at[2] / 24.0).round() as i32];
        usize::from(*self.0.entry(key).or_insert_with(|| map.cell(key.map(|k| k as f32 * 24.0)) as u16))
    }
}

/// One side on one map.
#[derive(Clone)]
pub struct Side {
    /// From each state (cell, and whether they changed cell in the last second) in each phase:
    /// the cells a second later and their chances.
    pub steps: Vec<Vec<(u16, f32)>>,
    /// How often each cell holds a player at each time.
    pub usual: Vec<f32>,
    /// Where they look from each cell, in degrees.
    pub yaw: Vec<f32>,
    /// Per length of move and cell, where they are then.
    pub moves: Vec<Vec<(u16, f32)>>,
}

impl Side {
    /// One second of walking for chances over states.
    pub fn walk(&self, from: &[f32], seconds: f32) -> Vec<f32> {
        let n = self.yaw.len();
        let start = phase(seconds) * 2 * n;
        let mut next = vec![0.0; 2 * n];
        for (s, &p) in from.iter().enumerate().filter(|x| *x.1 > 1e-7) {
            let c = s % n;
            let list = &self.steps[start + s];
            if list.is_empty() {
                next[c] += p;
            }
            for &(to, q) in list {
                next[usize::from(to) + if usize::from(to) == c { 0 } else { n }] += p * q;
            }
        }
        next
    }
}

pub struct Tables {
    pub sides: Vec<[Side; 2]>,
    /// The chance that a player in view, by distance, is spotted.
    pub spot: [f32; 4],
    /// Mean equipment of a side by its economy key, per game.
    pub worth: [[f32; KEYS]; 2],
}

pub fn range(d: f32) -> usize {
    RANGES.iter().position(|r| d < *r).unwrap_or(3)
}

struct Counts {
    steps: Vec<HashMap<(u32, u16), f32>>,
    usual: Vec<Vec<f32>>,
    look: Vec<Vec<[f32; 2]>>,
    moves: Vec<HashMap<(u32, u16), f32>>,
    spot: [[f32; 2]; 4],
    worth: [[[f32; 2]; KEYS]; 2],
}

impl Counts {
    fn new(maps: &[Map]) -> Counts {
        let n = |i: usize| maps[i / 2].cells.len();
        let k = 2 * maps.len();
        Counts {
            steps: vec![HashMap::new(); k],
            usual: (0..k).map(|i| vec![0.0; n(i) * TIMES]).collect(),
            look: (0..k).map(|i| vec![[0.0; 2]; n(i)]).collect(),
            moves: vec![HashMap::new(); k],
            spot: Default::default(),
            worth: [[[0.0; 2]; KEYS]; 2],
        }
    }

    fn add(&mut self, m: &Match, maps: &[Map]) {
        let name = &m.frames[0].now.map;
        let k = maps.iter().position(|m| m.name == *name).unwrap();
        let (map, n) = (&maps[k], maps[k].cells.len());
        let mut cells = Cells::new();
        for r in &m.rounds {
            for side in 0..2 {
                let w = &mut self.worth[usize::from(m.cs2)][r.economy[side]];
                w[0] += r.equipment[side];
                w[1] += 1.0;
            }
            let frames = &m.frames[r.frames.clone()];
            let open = frames.iter().take_while(|f| !f.over && !matches!(f.now.bomb, cs2_engine::Bomb::Planted { .. })).count();
            for slot in 0..10 {
                let s = 2 * k + slot / 5;
                let path: Vec<usize> = frames[..open].iter().take_while(|f| f.alive(slot)).map(|f| cells.of(map, f.at(slot))).collect();
                for (i, &c) in path.iter().enumerate() {
                    let t = frames[i].now.seconds;
                    self.usual[s][clock(t) * n + c] += 1.0;
                    let (y, x) = frames[i].now.players[slot].yaw.to_radians().sin_cos();
                    self.look[s][c][0] += x;
                    self.look[s][c][1] += y;
                    if let (Some(&to), true) = (path.get(i + 2), i >= 2) {
                        let moving = path[i - 2] != c;
                        let from = (phase(t) * 2 + usize::from(moving)) * n + c;
                        *self.steps[s].entry((from as u32, to as u16)).or_default() += 1.0;
                    }
                    for (l, seconds) in LENGTHS.iter().enumerate() {
                        if let (Some(&to), true) = (path.get(i + 2 * seconds), i % 2 == 0 && t >= 8.0) {
                            *self.moves[s].entry(((l * n + c) as u32, to as u16)).or_default() += 1.0;
                        }
                    }
                }
            }
            for f in frames[..open].iter().skip(10).step_by(8) {
                for side in 0..2 {
                    let view = watched(f, side, map, &mut cells);
                    for foe in (0..5).map(|i| (1 - side) * 5 + i).filter(|i| f.alive(*i)) {
                        if let Some(d) = view[cells.of(map, f.at(foe))] {
                            self.spot[range(d)][usize::from(f.seen[foe])] += 1.0;
                        }
                    }
                }
            }
        }
    }

    fn merge(&mut self, o: Counts) {
        let maps = |a: &mut Vec<HashMap<(u32, u16), f32>>, b: Vec<HashMap<(u32, u16), f32>>| {
            for (a, b) in a.iter_mut().zip(b) {
                b.into_iter().for_each(|(k, v)| *a.entry(k).or_default() += v);
            }
        };
        maps(&mut self.steps, o.steps);
        maps(&mut self.moves, o.moves);
        self.usual.iter_mut().flatten().zip(o.usual.iter().flatten()).for_each(|(a, b)| *a += b);
        self.look.iter_mut().flatten().flatten().zip(o.look.iter().flatten().flatten()).for_each(|(a, b)| *a += b);
        self.spot.iter_mut().flatten().zip(o.spot.iter().flatten()).for_each(|(a, b)| *a += b);
        self.worth.iter_mut().flatten().flatten().zip(o.worth.iter().flatten().flatten()).for_each(|(a, b)| *a += b);
    }
}

pub fn learn(rows: &str, files: &[String], out: &str) {
    let maps = maps();
    let chunks: Vec<String> = (0..16).map(|i| i.to_string()).collect();
    let parts = each(&chunks, |i, _| {
        let mut c = Counts::new(&maps);
        files.iter().skip(i).step_by(16).for_each(|f| c.add(&load(&format!("{rows}/{f}")), &maps));
        c
    });
    let mut all = Counts::new(&maps);
    parts.into_iter().for_each(|p| all.merge(p));
    let mut bytes: Vec<u8> = vec![];
    let mut put = |v: f32| bytes.extend(v.to_le_bytes());
    all.spot.iter().for_each(|[no, yes]| put(yes / (no + yes).max(1.0)));
    all.worth.iter().flatten().for_each(|[sum, n]| put(if *n > 0.0 { sum / n } else { 20000.0 }));
    for s in 0..2 * maps.len() {
        let n = maps[s / 2].cells.len();
        let lists = |counts: &HashMap<(u32, u16), f32>, states: usize| {
            let mut l = vec![vec![]; states];
            counts.iter().for_each(|((from, to), v)| l[*from as usize].push((*to, *v)));
            l.iter_mut().for_each(|l| l.sort_by_key(|x| x.0));
            l
        };
        for l in lists(&all.steps[s], 2 * PHASES.len() * n).into_iter().chain(lists(&all.moves[s], LENGTHS.len() * n)) {
            let sum: f32 = l.iter().map(|x| x.1).sum();
            put(l.len() as f32);
            l.iter().for_each(|(to, v)| {
                put(f32::from(*to));
                put(v / sum);
            });
        }
        for t in 0..TIMES {
            // A little of the neighbouring times, and of everywhere.
            let near = t.saturating_sub(1)..(t + 2).min(TIMES);
            let row: Vec<f32> = (0..n).map(|c| near.clone().map(|u| all.usual[s][u * n + c]).sum::<f32>() + 0.5).collect();
            let sum: f32 = row.iter().sum();
            row.iter().for_each(|v| put(v / sum));
        }
        all.look[s].iter().for_each(|[x, y]| put(y.atan2(*x).to_degrees()));
    }
    std::fs::write(out, bytes).unwrap();
    println!("spotted when in view, by distance: {:?}", all.spot.map(|[no, yes]| yes / (no + yes)));
    for (g, w) in ["csgo", "cs2"].iter().zip(&all.worth) {
        println!("{g} equipment by economy: {:?}", w.iter().enumerate().filter(|x| x.1[1] > 0.0).map(|(k, x)| (k, (x[0] / x[1]) as i32, x[1] as i32)).collect::<Vec<_>>());
    }
}

pub fn read(path: &str, maps: &[Map]) -> Tables {
    let bytes = std::fs::read(path).unwrap();
    let mut v = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    let mut take = || v.next().unwrap();
    let spot = std::array::from_fn(|_| take());
    let worth = std::array::from_fn(|_| std::array::from_fn(|_| take()));
    let sides = maps.iter().map(|m| {
        let n = m.cells.len();
        std::array::from_fn(|_| {
            let mut lists = |states: usize| -> Vec<Vec<(u16, f32)>> {
                (0..states).map(|_| (0..take() as usize).map(|_| (take() as u16, take())).collect()).collect()
            };
            let (steps, moves) = (lists(2 * PHASES.len() * n), lists(LENGTHS.len() * n));
            Side { steps, moves, usual: (0..TIMES * n).map(|_| take()).collect(), yaw: (0..n).map(|_| take()).collect() }
        })
    });
    let sides = sides.collect();
    Tables { sides, spot, worth }
}
