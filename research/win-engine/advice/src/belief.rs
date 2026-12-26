//! Where unseen enemies probably are, from what a team could know.
//!
//! Each living enemy has a chance for every cell and for having just moved or not. It starts where
//! that side usually is, moves the way players move, jumps to the spot when a teammate sees them,
//! and loses the cells teammates watch without seeing them.

use cs2_engine::training::Map;
use cs2_engine::{Bomb, Point};

use crate::data::{Frame, load};
use crate::each;
use crate::tables::{Cells, Side, Tables, clock, maps, range, read};

const VIEW_COS: f32 = std::f32::consts::FRAC_1_SQRT_2;
const EYES: f32 = 60.0;
const SMOKE: f32 = 144.0;
/// The share of a belief that stays spread over everywhere the side usually is.
const DOUBT: f32 = 0.002;
/// Watching a place counts this many times the chance to spot someone there. Chosen on tuning matches.
const KEEN: f32 = 2.0;

fn off_line(p: Point, a: Point, b: Point) -> f32 {
    let line = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let to = [p[0] - a[0], p[1] - a[1], p[2] - a[2]];
    let dot = |x: [f32; 3], y: [f32; 3]| x[0] * y[0] + x[1] * y[1] + x[2] * y[2];
    let along = (dot(to, line) / dot(line, line).max(1.0)).clamp(0.0, 1.0);
    let gap = [0, 1, 2].map(|i| to[i] - along * line[i]);
    dot(gap, gap).sqrt()
}

/// The cells a side (0 T, 1 CT) has in view, with the distance to the nearest one watching.
pub fn watched(f: &Frame, side: usize, map: &Map, cells: &mut Cells) -> Vec<Option<f32>> {
    let mut view = vec![None; map.cells.len()];
    for slot in (side * 5..side * 5 + 5).filter(|s| f.alive(*s)) {
        let p = &f.now.players[slot];
        if p.blinded {
            continue;
        }
        let (cell, (y, x)) = (cells.of(map, p.at), p.yaw.to_radians().sin_cos());
        let eye = [p.at[0], p.at[1], p.at[2] + EYES];
        for (k, view) in view.iter_mut().enumerate() {
            let c = map.cells[k];
            let (dx, dy) = (c[0] - p.at[0], c[1] - p.at[1]);
            let d = dx.hypot(dy);
            if !map.sees(cell, k) || (x * dx + y * dy < VIEW_COS * d && d > 60.0) || view.is_some_and(|v: f32| v <= d) {
                continue;
            }
            let to = [c[0], c[1], c[2] + EYES];
            if f.now.smokes.iter().all(|s| off_line([s[0], s[1], s[2] + 60.0], eye, to) > SMOKE) {
                *view = Some(d);
            }
        }
    }
    view
}

/// What one team believes about one enemy: chances of standing in each cell, then of having just moved there.
#[derive(Clone)]
pub struct Belief(pub Vec<f32>);

impl Belief {
    pub fn usual(side: &Side, seconds: f32) -> Belief {
        let n = side.yaw.len();
        let row = &side.usual[clock(seconds) * n..][..n];
        Belief(row.iter().map(|v| v * 0.5).chain(row.iter().map(|v| v * 0.5)).collect())
    }

    pub fn at(n: usize, cell: usize, moving: bool) -> Belief {
        let mut b = vec![0.0; 2 * n];
        b[cell + if moving { n } else { 0 }] = 1.0;
        Belief(b)
    }

    /// One second passes.
    pub fn step(&mut self, side: &Side, seconds: f32) {
        self.0 = side.walk(&self.0, seconds);
        self.level();
    }

    /// Nobody was seen in the cells in view.
    pub fn clear(&mut self, view: &[Option<f32>], spot: &[f32; 4], side: &Side, seconds: f32) {
        let n = view.len();
        let usual = &side.usual[clock(seconds) * n..][..n];
        for (c, d) in view.iter().enumerate() {
            let keep = d.map_or(1.0, |d| 1.0 - KEEN * spot[range(d)]);
            for s in [c, c + n] {
                self.0[s] = (self.0[s] * (1.0 - DOUBT) + 0.5 * DOUBT * usual[c]) * keep;
            }
        }
        self.level();
    }

    fn level(&mut self) {
        let sum: f32 = self.0.iter().sum();
        self.0.iter_mut().for_each(|v| *v /= sum.max(1e-30));
    }

    pub fn cell(&self, c: usize) -> f32 {
        self.0[c] + self.0[c + self.0.len() / 2]
    }
}

/// What a side (0 T, 1 CT) believes about the five on the other side, frame by frame.
pub struct Team<'a> {
    side: usize,
    map: &'a Map,
    tables: &'a Tables,
    foes: &'a Side,
    pub beliefs: Vec<Belief>,
    /// Leaves out what watching without seeing tells, for comparison.
    blind: bool,
    frames: usize,
}

impl<'a> Team<'a> {
    pub fn new(side: usize, k: usize, map: &'a Map, tables: &'a Tables, blind: bool) -> Team<'a> {
        let foes = &tables.sides[k][1 - side];
        Team { side, map, tables, foes, beliefs: vec![Belief::usual(foes, 0.0); 5], blind, frames: 0 }
    }

    pub fn see(&mut self, f: &Frame, cells: &mut Cells) {
        let t = f.now.seconds;
        if self.frames > 0 && self.frames % 2 == 0 {
            self.beliefs.iter_mut().for_each(|b| b.step(self.foes, t));
        }
        self.frames += 1;
        let view = if self.blind { vec![] } else { watched(f, self.side, self.map, cells) };
        for (i, b) in self.beliefs.iter_mut().enumerate() {
            let slot = (1 - self.side) * 5 + i;
            if !f.alive(slot) {
                continue;
            }
            if f.seen[slot] {
                let v = f.now.players[slot].velocity;
                *b = Belief::at(self.map.cells.len(), cells.of(self.map, f.at(slot)), v[0].hypot(v[1]) > 60.0);
            } else if !self.blind {
                b.clear(&view, &self.tables.spot, self.foes, t);
            }
        }
    }
}

/// Prints how well the true places of unseen enemies were guessed. Outcomes of rounds are not involved.
pub fn judge(rows: &str, files: &[String], tables: &str) {
    let maps = maps();
    let tables = read(tables, &maps);
    // Per age of the last sight: count, then log loss of cell for three guesses, then of the region.
    let parts = each(files, |_, file| {
        let m = load(&format!("{rows}/{file}"));
        let k = maps.iter().position(|x| x.name == m.frames[0].now.map).unwrap();
        let (map, n) = (&maps[k], maps[k].cells.len());
        let mut cells = Cells::new();
        let mut sums = [[0.0f64; 9]; 5];
        for r in m.rounds.iter().filter(|r| r.full) {
            for side in 0..2 {
                let mut full = Team::new(side, k, map, &tables, false);
                let mut blind = Team::new(side, k, map, &tables, true);
                let mut age = [999.0f32; 5];
                for (i, f) in m.frames[r.frames.clone()].iter().enumerate() {
                    if f.over || matches!(f.now.bomb, Bomb::Planted { .. }) {
                        break;
                    }
                    full.see(f, &mut cells);
                    blind.see(f, &mut cells);
                    for j in 0..5 {
                        let slot = (1 - side) * 5 + j;
                        age[j] = if f.seen[slot] { 0.0 } else { age[j] + 0.5 };
                        if f.now.seconds < 10.0 || i % 16 != 0 || !f.alive(slot) || f.seen[slot] {
                            continue;
                        }
                        let c = cells.of(map, f.at(slot));
                        let usual = Belief::usual(&tables.sides[k][1 - side], f.now.seconds);
                        let s = &mut sums[if age[j] > 900.0 { 4 } else { [3.0, 8.0, 20.0].iter().filter(|a| age[j] > **a).count() }];
                        s[0] += 1.0;
                        for (g, b) in [&usual, &blind.beliefs[j], &full.beliefs[j]].into_iter().enumerate() {
                            let floor = 1e-3;
                            s[1 + g] -= f64::from((b.cell(c) * (1.0 - floor) + floor / n as f32).ln());
                            let region: f32 = (0..n).filter(|x| map.regions[*x] == map.regions[c]).map(|x| b.cell(x)).sum();
                            s[4 + g] -= f64::from((region * (1.0 - floor) + floor / 24.0).ln());
                        }
                        // How far off the guess is on average, in seconds of walking.
                        s[7] += f64::from((0..n).map(|x| usual.cell(x) * map.time(x, c)).sum::<f32>());
                        s[8] += f64::from((0..n).map(|x| full.beliefs[j].cell(x) * map.time(x, c)).sum::<f32>());
                    }
                }
            }
        }
        sums
    });
    println!("last seen       count | log loss of the cell: side and time only, with moves, with watched places too | of the region: the same | mean walk to the true place, s: first, last");
    let mut all = [0.0; 9];
    let show = |name: &str, s: &[f64; 9]| {
        let v: Vec<String> = s[1..].iter().map(|v| format!("{:.3}", v / s[0])).collect();
        println!("{name:<12} {:>8} | {}", s[0], v.join("  "));
    };
    for (i, name) in ["up to 3 s", "3 to 8 s", "8 to 20 s", "over 20 s", "never"].iter().enumerate() {
        let mut s = [0.0; 9];
        parts.iter().for_each(|p| s.iter_mut().zip(p[i]).for_each(|(a, b)| *a += b));
        show(name, &s);
        all.iter_mut().zip(s).for_each(|(a, b)| *a += b);
    }
    show("all", &all);
}
