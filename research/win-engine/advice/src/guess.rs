//! Guesses where all unseen enemies are together.
//!
//! The beliefs of `belief.rs` follow each enemy alone. Here a small model weighs the map's regions for
//! one enemy after the other, given everything the team knows and where the enemies before were placed,
//! so that a guessed world hangs together. Within a region the cells keep their beliefs.

use cs2_engine::training::{Map};
use cs2_engine::{Bomb, Point};

use crate::belief::{Belief, Team, watched};
use crate::data::{Frame, Match, load};
use crate::tables::{Cells, Tables, maps, read};
use crate::{each, trees::Trees};

const REGIONS: usize = 24;
pub const WIDTH: usize = 34;
const NEVER: f32 = 200.0;

/// A number generator that gives the same numbers for the same seed everywhere.
pub struct Dice(pub u64);

impl Dice {
    pub fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let mut z = self.0;
        z = (z ^ z >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ z >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ z >> 31) >> 40) as f32 / (1u64 << 24) as f32
    }
}

/// Everything one team knows during a round.
pub struct Known<'a> {
    pub team: Team<'a>,
    side: usize,
    k: usize,
    map: &'a Map,
    tables: &'a Tables,
    /// The cell in the middle of each region, and the cells in it.
    middle: Vec<usize>,
    members: Vec<Vec<usize>>,
    /// When most of each region was last in view.
    looked: Vec<f32>,
    /// Per enemy: cell and time of the last sight.
    last: [Option<(usize, f32)>; 5],
    /// Where and when players of the own side and the other died.
    deaths: [Vec<(usize, f32)>; 2],
    before: Option<([bool; 10], [usize; 10])>,
    economy: [usize; 2],
}

impl<'a> Known<'a> {
    pub fn new(side: usize, k: usize, map: &'a Map, tables: &'a Tables, economy: [usize; 2]) -> Known<'a> {
        let members: Vec<Vec<usize>> = (0..REGIONS).map(|r| (0..map.cells.len()).filter(|c| usize::from(map.regions[*c]) == r).collect()).collect();
        let far = |c: usize, m: &[usize]| m.iter().map(|x| map.time(c, *x)).sum::<f32>();
        let middle = members.iter().map(|m| *m.iter().min_by(|a, b| far(**a, m).total_cmp(&far(**b, m))).unwrap()).collect();
        Known {
            team: Team::new(side, k, map, tables, false),
            side, k, map, tables, middle, members,
            looked: vec![-NEVER; REGIONS],
            last: [None; 5],
            deaths: [vec![], vec![]],
            before: None,
            economy,
        }
    }

    pub fn see(&mut self, f: &Frame, cells: &mut Cells) {
        self.team.see(f, cells);
        let t = f.now.seconds;
        let view = watched(f, self.side, self.map, cells);
        for (r, m) in self.members.iter().enumerate() {
            if 2 * m.iter().filter(|c| view[**c].is_some()).count() > m.len() {
                self.looked[r] = t;
            }
        }
        let alive = std::array::from_fn(|s| f.alive(s));
        let at = std::array::from_fn(|s| if f.alive(s) { cells.of(self.map, f.at(s)) } else { 0 });
        if let Some((was, place)) = self.before {
            for s in (0..10).filter(|s| was[*s] && !alive[*s]) {
                self.deaths[usize::from(s / 5 != self.side)].push((place[s], t));
            }
        }
        self.before = Some((alive, at));
        for i in 0..5 {
            let s = (1 - self.side) * 5 + i;
            if f.seen[s] && alive[s] {
                self.last[i] = Some((at[s], t));
            }
        }
    }

    /// The model's numbers for enemy `i` in every region, [`WIDTH`] each, given where others were placed.
    pub fn numbers(&self, f: &Frame, i: usize, placed: &[usize], out: &mut Vec<f32>) {
        let (map, t, n) = (self.map, f.now.seconds, self.map.cells.len());
        let usual = Belief::usual(&self.tables.sides[self.k][1 - self.side], t);
        let mine = &self.team.beliefs[i];
        let own = |s: &usize| s / 5 == self.side;
        let (_, at) = self.before.as_ref().unwrap();
        let alive: Vec<usize> = (0..10).filter(|s| f.alive(*s)).collect();
        let mates: Vec<usize> = alive.iter().filter(|s| own(s)).map(|s| at[*s]).collect();
        let foes = alive.len() - mates.len();
        let bomb = match f.now.bomb {
            Bomb::Dropped { at } | Bomb::Planted { at, .. } if self.side == 0 => Some(map.cell(at)),
            _ if self.side == 0 => (0..5).find(|s| f.now.players[*s].bomb && f.alive(*s)).map(|s| at[s]),
            _ => None,
        };
        let near = |r: usize, l: &[(usize, f32)]| {
            let best = l.iter().map(|(c, when)| (map.time(*c, self.middle[r]), t - when)).min_by(|a, b| a.0.total_cmp(&b.0));
            best.map_or([60.0, NEVER], |b| [b.0, b.1])
        };
        let recent: Vec<(usize, f32)> = (0..5).filter(|j| *j != i && f.alive((1 - self.side) * 5 + j)).filter_map(|j| self.last[j]).filter(|l| t - l.1 < 20.0).collect();
        let sites = map.sites.map(|s| map.cell(s));
        let side = |b: &Belief, r: usize| self.members[r].iter().map(|c| b.cell(*c)).sum::<f32>();
        for r in 0..REGIONS {
            let m = self.middle[r];
            let mut to_mates: Vec<f32> = mates.iter().map(|c| map.time(*c, m)).collect();
            to_mates.sort_by(f32::total_cmp);
            let others: f32 = (0..5).filter(|j| *j != i && f.alive((1 - self.side) * 5 + j)).map(|j| side(&self.team.beliefs[j], r)).sum();
            let foe = near(r, &self.deaths[1]);
            let mate = near(r, &self.deaths[0]);
            let seen = near(r, &recent);
            let start = out.len();
            out.extend([
                side(&usual, r).max(1e-6).ln(),
                side(mine, r).max(1e-6).ln(),
                self.members[r].len() as f32 / n as f32,
                self.side as f32,
                t,
                mates.len() as f32,
                foes as f32,
                t - self.looked[r],
                to_mates.first().copied().unwrap_or(60.0),
                to_mates.get(1).copied().unwrap_or(60.0),
                to_mates.iter().filter(|x| **x < 3.0).count() as f32,
                others,
                0.0, 0.0, 0.0, 0.0, // see `put`
                seen[0], seen[1], foe[0], foe[1], mate[0], mate[1],
                map.time(m, sites[0]),
                map.time(m, sites[1]),
                self.last[i].map_or(60.0, |l| map.time(l.0, m)),
                self.last[i].map_or(NEVER, |l| t - l.1),
                (self.economy[1 - self.side] / 5) as f32,
                (self.economy[1 - self.side] % 5) as f32,
                bomb.map_or(60.0, |b| map.time(b, m)),
                f.now.smokes.iter().map(|s| apart(*s, map.cells[m])).fold(9999.0, f32::min),
                mates.iter().filter(|c| map.time(**c, sites[0]) < 4.0).count() as f32,
                mates.iter().filter(|c| map.time(**c, sites[1]) < 4.0).count() as f32,
                (self.k * 32 + r) as f32,
                mates.iter().filter(|c| map.sees(**c, m)).count() as f32,
            ]);
            self.put(&mut out[start..], r, placed);
        }
    }

    /// The four numbers about enemies already placed, in one region's row.
    fn put(&self, row: &mut [f32], r: usize, placed: &[usize]) {
        let (map, m) = (self.map, self.middle[r]);
        row[12] = placed.iter().filter(|c| usize::from(map.regions[**c]) == r).count() as f32;
        row[13] = placed.iter().map(|c| map.time(*c, m)).fold(60.0, f32::min);
        row[14] = placed.iter().filter(|c| map.time(**c, m) < 3.0).count() as f32;
        row[15] = placed.len() as f32;
    }

    /// Chances per region for one enemy, given their numbers with nobody placed.
    pub fn regions(&self, model: &Trees, base: &[f32], placed: &[usize], room: &mut Vec<f32>) -> Vec<f32> {
        room.clear();
        room.extend(base);
        for (r, row) in room.chunks_mut(WIDTH).enumerate() {
            self.put(row, r, placed);
        }
        let odds: Vec<f32> = room.chunks(WIDTH).map(|r| model.score(r)).collect();
        let top = odds.iter().copied().fold(f32::MIN, f32::max);
        let e: Vec<f32> = odds.iter().map(|o| (o - top).exp()).collect();
        let sum: f32 = e.iter().sum();
        e.iter().map(|v| v / sum).collect()
    }

    /// Chances per cell within a region.
    fn within(&self, f: &Frame, i: usize, r: usize) -> Vec<f32> {
        let usual = Belief::usual(&self.tables.sides[self.k][1 - self.side], f.now.seconds);
        let b = &self.team.beliefs[i];
        let m = &self.members[r];
        let (sb, su): (f32, f32) = (m.iter().map(|c| b.cell(*c)).sum(), m.iter().map(|c| usual.cell(*c)).sum());
        m.iter().map(|c| 0.8 * b.cell(*c) / sb.max(1e-12) + 0.2 * usual.cell(*c) / su.max(1e-12)).collect()
    }

    /// The enemies seen now, as slots with their true cells.
    pub fn seen(&self, f: &Frame) -> Vec<(usize, usize)> {
        let at = &self.before.as_ref().unwrap().1;
        (0..5).map(|i| (1 - self.side) * 5 + i).filter(|s| f.alive(*s) && f.seen[*s]).map(|s| (s, at[s])).collect()
    }

    /// Guessed worlds: each a cell for every living enemy, by slot.
    pub fn worlds(&self, model: &Trees, f: &Frame, count: usize, dice: &mut Dice) -> Vec<Vec<(usize, usize)>> {
        let slot = |i: usize| (1 - self.side) * 5 + i;
        let hidden: Vec<usize> = (0..5).filter(|i| f.alive(slot(*i)) && !f.seen[slot(*i)]).collect();
        let mut base = vec![vec![]; 5];
        hidden.iter().for_each(|i| self.numbers(f, *i, &[], &mut base[*i]));
        let within: Vec<Vec<Vec<f32>>> = (0..5).map(|i| if hidden.contains(&i) { (0..REGIONS).map(|r| self.within(f, i, r)).collect() } else { vec![] }).collect();
        let mut room = vec![];
        let world = |_| {
            let mut all = self.seen(f);
            let mut left = hidden.clone();
            while !left.is_empty() {
                let i = left.swap_remove((dice.roll() * left.len() as f32) as usize % left.len());
                let placed: Vec<usize> = all.iter().map(|x| x.1).collect();
                let r = draw(&self.regions(model, &base[i], &placed, &mut room), dice.roll());
                all.push((slot(i), self.members[r][draw(&within[i][r], dice.roll())]));
            }
            all
        };
        (0..count).map(world).collect()
    }
}

pub fn draw(chances: &[f32], u: f32) -> usize {
    let mut left = u * chances.iter().sum::<f32>();
    let found = chances.iter().position(|v| {
        left -= v;
        left < 0.0
    });
    found.unwrap_or(chances.len() - 1)
}

/// Runs both teams' knowledge through every round, and calls `at` every eight seconds from ten on.
pub fn moments(m: &Match, k: usize, maps: &[Map], tables: &Tables, mut at: impl FnMut(usize, usize, &[Known; 2], &mut Cells)) {
    let mut cells = Cells::new();
    for (q, r) in m.rounds.iter().enumerate().filter(|r| r.1.full) {
        let mut both = [0, 1].map(|s| Known::new(s, k, &maps[k], tables, r.economy));
        let mut next = 10.0;
        for i in r.frames.clone() {
            let f = &m.frames[i];
            let sides = [0, 1].map(|s| (0..5).filter(|j| f.alive(s * 5 + j)).count());
            if f.over || matches!(f.now.bomb, Bomb::Planted { .. }) || sides.contains(&0) {
                break;
            }
            both.iter_mut().for_each(|b| b.see(f, &mut cells));
            if f.now.seconds >= next {
                next += 8.0;
                at(q, i, &both, &mut cells);
            }
        }
    }
}

/// Training rows for the model: OUT gets the numbers, OUT.where the true region, the match and whether it was CS2.
pub fn rows(rows: &str, files: &[String], tables: &str, share: f32, out: &str) {
    let maps = maps();
    let tables = read(tables, &maps);
    let parts = each(files, |n, file| {
        let m = load(&format!("{rows}/{file}"));
        let k = maps.iter().position(|x| x.name == m.frames[0].now.map).unwrap();
        let (mut x, mut y, mut dice) = (vec![], vec![], Dice(n as u64));
        moments(&m, k, &maps, &tables, |_, i, both, _| {
            let f = &m.frames[i];
            for known in both {
                let seen: Vec<usize> = known.seen(f).iter().map(|x| x.1).collect();
                let mut hidden: Vec<usize> = (0..5).filter(|j| f.alive((1 - known.side) * 5 + j) && !f.seen[(1 - known.side) * 5 + j]).collect();
                if hidden.is_empty() || dice.roll() > share {
                    continue;
                }
                let at = &known.before.as_ref().unwrap().1;
                for j in (1..hidden.len()).rev() {
                    hidden.swap(j, (dice.roll() * (j + 1) as f32) as usize);
                }
                let mut placed = seen;
                for j in hidden {
                    let cell = at[(1 - known.side) * 5 + j];
                    known.numbers(f, j, &placed, &mut x);
                    y.extend([i32::from(maps[k].regions[cell]), n as i32, i32::from(m.cs2)]);
                    placed.push(cell);
                }
            }
        });
        (x, y)
    });
    let x: Vec<u8> = parts.iter().flat_map(|p| p.0.iter().flat_map(|v| v.to_le_bytes())).collect();
    let y: Vec<u8> = parts.iter().flat_map(|p| p.1.iter().flat_map(|v| v.to_le_bytes())).collect();
    std::fs::write(out, x).unwrap();
    std::fs::write(format!("{out}.where"), y).unwrap();
}

/// Straight distance, with height counting double, as the engine measures it.
fn apart(a: Point, b: Point) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + 4.0 * (a[2] - b[2]).powi(2)).sqrt()
}
