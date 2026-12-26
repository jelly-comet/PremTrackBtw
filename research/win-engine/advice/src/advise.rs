//! One row per decision: the situation, the options, what the engine thinks of each, and what the player did.

use cs2_engine::training::{Features, Map, placed, plain};
use cs2_engine::{Bomb, Engine, Player, Primary, Snapshot};

use crate::belief::watched;
use crate::data::{Match, load};
use crate::fast::{Fast, Seat, check};
use crate::guess::{Dice, Known, draw, moments};
use crate::tables::{Cells, LENGTHS, Side, Tables, maps, read};
use crate::{each, trees::Trees};

const WORLDS: usize = 12;
const OPTIONS: usize = 7;
const COLUMNS: usize = 11;
/// Places closer than this, in seconds of walking, are one option.
const SAME: f32 = 1.5;
const RARE: f32 = 0.03;
/// How long a player has to set off, and the share of running speed that counts as going.
const SET_OFF: f32 = 3.0;
const GOING: f32 = 1.0 / 3.0;
const SPEED: f32 = 225.0;

/// Where players of a side go from a cell, most common first, with their shares. Staying is the cell itself.
fn options(map: &Map, side: &Side, length: usize, from: usize) -> Vec<(usize, f32)> {
    let mut left: Vec<(usize, f32)> = side.moves[length * map.cells.len() + from].iter().map(|(c, v)| (usize::from(*c), *v)).collect();
    let mut found = vec![];
    let mut next = Some(from);
    while found.len() < 4 * OPTIONS {
        // The next place is the one with the most traffic around it that is still free.
        let around = |c: usize, l: &[(usize, f32)]| l.iter().filter(|x| map.time(c, x.0) < SAME).map(|x| x.1).sum::<f32>();
        let Some(c) = next.take().or_else(|| left.iter().map(|x| x.0).max_by(|a, b| around(*a, &left).total_cmp(&around(*b, &left)))) else { break };
        let share = around(c, &left);
        left.retain(|x| map.time(c, x.0) >= SAME && x.0 != c);
        if share < RARE {
            if c == from {
                continue;
            }
            break;
        }
        found.push((c, share));
    }
    found.sort_by(|a, b| b.1.total_cmp(&a.1));
    found.truncate(OPTIONS);
    found
}

/// An enemy as a player would imagine them: healthy, with what their side can usually afford.
fn imagined(p: &Player, map: &Map, side: &Side, cell: usize, worth: f32, bomb: bool) -> Player {
    let full = worth > 3300.0;
    Player {
        health: 100.0,
        armor: if worth > 1200.0 { 100.0 } else { 0.0 },
        helmet: worth > 2200.0,
        kit: false,
        equipment: worth,
        primary: if full { Primary::Rifle } else if worth > 1800.0 { Primary::Close } else { Primary::None },
        smoke: u8::from(full),
        flash: u8::from(full),
        he: 0,
        fire: u8::from(full),
        bomb,
        blinded: false,
        scoped: false,
        defusing: false,
        at: map.cells[cell],
        yaw: side.yaw[cell],
        velocity: [0.0; 2],
        ..p.clone()
    }
}

struct World {
    now: Snapshot,
    seats: [Seat; 10],
    plain: Vec<f32>,
}

struct Job<'a> {
    engine: &'a Engine,
    fast: &'a Fast,
    model: &'a Trees,
    maps: &'a [Map],
    tables: &'a Tables,
    k: usize,
    m: &'a Match,
    seconds: usize,
}

impl Job<'_> {
    /// The guessed worlds half the move from now and at its end, as one team would imagine them.
    fn worlds(&self, known: &Known, seats: &[Seat; 10], side: usize, i: usize, economy: usize, dice: &mut Dice, cells: &mut Cells) -> Vec<[World; 2]> {
        let (map, f) = (&self.maps[self.k], &self.m.frames[i]);
        let foes = &self.tables.sides[self.k][1 - side];
        let n = map.cells.len();
        let worth = self.tables.worth[usize::from(self.m.cs2)][economy] / 5.0;
        // A side knows where the bomb is only as T, or while it has the dropped bomb in view.
        let bomb_seen = match f.now.bomb {
            Bomb::Dropped { at } => side == 0 || watched(f, side, map, cells)[map.cell(at)].is_some(),
            _ => side == 0,
        };
        let guesses = known.worlds(self.model, f, WORLDS, dice);
        (guesses.into_iter())
            .map(|placed| {
                let carrier = (side == 1 && !bomb_seen).then(|| placed[(dice.roll() * placed.len() as f32) as usize % placed.len()].0);
                let mut now = [self.imagine(f, 0), self.imagine(f, self.seconds)];
                let mut sit = [*seats; 2];
                if carrier.is_some() {
                    now.iter_mut().for_each(|w| w.bomb = Bomb::Carried);
                }
                for (slot, cell) in placed {
                    let b = &known.team.beliefs[slot % 5].0;
                    let moving = dice.roll() * b[cell].max(1e-9).max(b[cell] + b[cell + n]) >= b[cell];
                    let mut state = cell + if moving { n } else { 0 };
                    for s in 0..self.seconds {
                        let t = f.now.seconds + s as f32;
                        let list = &foes.steps[crate::tables::phase(t) * 2 * n + state];
                        let c = state % n;
                        let u = dice.roll();
                        if !list.is_empty() {
                            let chances: Vec<f32> = list.iter().map(|x| x.1).collect();
                            let to = usize::from(list[draw(&chances, u)].0);
                            state = to + if to == c { 0 } else { n };
                        }
                        for ((w, sit), at) in now.iter_mut().zip(&mut sit).zip([self.seconds / 2, self.seconds]) {
                            if s + 1 == at {
                                sit[slot] = self.fast.usual[1 - side][state % n];
                                w.players[slot] = imagined(&f.now.players[slot], map, foes, state % n, worth, carrier == Some(slot));
                            }
                        }
                    }
                }
                let mut sit = sit.into_iter();
                now.map(|now| self.world(now, sit.next().unwrap()))
            })
            .collect()
    }

    fn imagine(&self, f: &crate::data::Frame, wait: usize) -> Snapshot {
        let mut now = f.now.clone();
        now.seconds += if wait == 0 { self.seconds as f32 / 2.0 } else { wait as f32 };
        now
    }

    fn world(&self, now: Snapshot, seats: [Seat; 10]) -> World {
        World { plain: Fast::plain(&now, self.m.cs2, self.maps), now, seats }
    }

    fn own(&self, w: &World, side: usize, room: &mut Vec<f32>) -> f32 {
        let t = self.fast.t_chance(&w.now, &w.seats, &self.maps[self.k], room, &w.plain);
        if side == 0 { t } else { 1.0 - t }
    }

    /// The chance with a player at two places, halfway and at the end.
    fn value(&self, worlds: &mut [World; 2], side: usize, slot: usize, places: [usize; 2], room: &mut Vec<f32>) -> f32 {
        let map = &self.maps[self.k];
        let mut sum = 0.0;
        for (w, cell) in worlds.iter_mut().zip(places) {
            let was = (w.now.players[slot].clone(), w.seats[slot]);
            w.seats[slot] = self.fast.usual[side][cell];
            let p = &mut w.now.players[slot];
            (p.at, p.yaw, p.velocity) = (map.cells[cell], self.tables.sides[self.k][side].yaw[cell], [0.0; 2]);
            sum += self.own(w, side, room);
            (w.now.players[slot], w.seats[slot]) = was;
        }
        sum / 2.0
    }

    fn rows(&self, out: &mut Vec<f32>) -> usize {
        let map = &self.maps[self.k];
        let n = map.cells.len();
        let length = LENGTHS.iter().position(|l| *l == self.seconds).unwrap();
        let sites = map.sites.map(|s| map.cell(s));
        let mut width = 0;
        let mut dice = Dice(self.m.frames.len() as u64);
        let mut room = vec![];
        moments(self.m, self.k, self.maps, self.tables, |q, i, both, cells| {
            let (r, f) = (&self.m.rounds[q], &self.m.frames[i]);
            let frames = &self.m.frames[i..r.frames.end];
            let t = f.now.seconds;
            let mut all = Features::default();
            plain(&f.now, self.m.cs2, self.maps, &mut all);
            placed(&f.now, map, &mut all);
            let after = |s: f32| frames.iter().position(|x| x.now.seconds > t + s + 0.3).unwrap_or(frames.len()) - 1;
            // When anyone first dies; news from then on must not count as setting off.
            let alive = |x: &crate::data::Frame| (0..10).filter(|s| x.alive(*s)).count();
            let quiet = (1..=after(SET_OFF)).find(|j| alive(&frames[*j]) < alive(f)).map_or(after(SET_OFF), |j| j - 1);
            let seats: [Seat; 10] = std::array::from_fn(|s| Seat::new(map, map.cell(f.at(s)), f.at(s), f.now.players[s].yaw));
            let t_now = self.engine.t_chance(&f.now);
            for side in 0..2 {
                let mut worlds = self.worlds(&both[side], &seats, side, i, r.economy[1 - side], &mut dice, cells);
                let mut truth = [0, self.seconds].map(|w| self.world(self.imagine(f, w), seats));
                let foes: Vec<usize> = (0..5).map(|j| (1 - side) * 5 + j).filter(|s| f.alive(*s)).collect();
                for slot in (side * 5..side * 5 + 5).filter(|s| f.alive(*s)) {
                    let p = &f.now.players[slot];
                    let start = cells.of(map, p.at);
                    let choice = options(map, &self.tables.sides[self.k][side], length, start);
                    if choice.len() < 2 {
                        continue;
                    }
                    let total: f32 = choice.iter().map(|c| c.1).sum();
                    let ways: Vec<[usize; 2]> = choice.iter().map(|(to, _)| {
                        let half = map.time(start, *to).min(self.seconds as f32 / 2.0);
                        let off = |k: usize| map.time(start, k) + map.time(k, *to) + 2.0 * (map.time(start, k) - half).abs();
                        [(0..n).min_by(|a, b| off(*a).total_cmp(&off(*b))).unwrap(), *to]
                    }).collect();
                    let mean = |v: &[f32]| v.iter().zip(&choice).map(|(v, c)| v * c.1).sum::<f32>() / total;
                    let mut gains = vec![vec![0.0; choice.len()]; 0];
                    let mut hope = 0.0;
                    for w in &mut worlds {
                        let v: Vec<f32> = ways.iter().map(|x| self.value(w, side, slot, *x, &mut room)).collect();
                        let m = mean(&v);
                        hope += m / WORLDS as f32;
                        gains.push(v.iter().map(|v| v - m).collect());
                    }
                    let real: Vec<f32> = ways.iter().map(|x| self.value(&mut truth, side, slot, *x, &mut room)).collect();
                    let real_mean = mean(&real);

                    // What the player did.
                    let last = |to: usize| {
                        let j = (0..=to).rev().find(|j| frames[*j].alive(slot)).unwrap();
                        let (x, left) = (&frames[j].now.players[slot], frames[to].now.seconds - frames[j].now.seconds);
                        (x.at, x.velocity, left)
                    };
                    let (at, v, mut left) = last(after(self.seconds as f32));
                    left += (t + self.seconds as f32 - 0.5 - frames[after(self.seconds as f32)].now.seconds).max(0.0);
                    let end = cells.of(map, [at[0] + v[0] * left, at[1] + v[1] * left, at[2]]);
                    let reached = (0..choice.len()).min_by(|a, b| map.time(end, choice[*a].0).total_cmp(&map.time(end, choice[*b].0))).unwrap();
                    let reached = (map.time(end, choice[reached].0) < SAME).then_some(reached);
                    let spent = frames[quiet].now.seconds - t;
                    let (then, spent) = if spent < 1.0 {
                        ([p.at[0] + p.velocity[0], p.at[1] + p.velocity[1], p.at[2]], 1.0)
                    } else {
                        (frames[quiet].at(slot), spent)
                    };
                    let moved = (then[0] - p.at[0]).hypot(then[1] - p.at[1]) / SPEED;
                    let there = cells.of(map, then);

                    let from = out.len();
                    out.extend([q as f32, i as f32, slot as f32, side as f32, f32::from(u8::from(r.t_won == (side == 0))), t, choice.len() as f32, spent,
                        f32::from(u8::from(alive(&frames[after(self.seconds as f32)]) < alive(f))), if side == 0 { t_now } else { 1.0 - t_now }, hope, real_mean]);
                    out.extend([r.score[side], r.score[1 - side], r.economy[side] as f32, r.economy[1 - side] as f32, r.equipment[side], r.equipment[1 - side]]);
                    let sorted = |mut v: Vec<f32>| { v.sort_by(f32::total_cmp); v };
                    let mates = sorted((side * 5..side * 5 + 5).filter(|s| *s != slot && f.alive(*s)).map(|s| map.time(start, cells.of(map, f.at(s)))).collect());
                    let threats = sorted(foes.iter().map(|s| map.time(start, cells.of(map, f.at(*s)))).collect());
                    let straight = foes.iter().map(|s| (f.at(*s)[0] - p.at[0]).hypot(f.at(*s)[1] - p.at[1])).fold(9e3, f32::min);
                    let in_sight = foes.iter().filter(|s| map.sees(start, cells.of(map, f.at(**s)))).count();
                    let (y, x) = p.yaw.to_radians().sin_cos();
                    let get = |v: &[f32], j: usize| v.get(j).copied().unwrap_or(60.0);
                    out.extend([p.at[0], p.at[1], p.at[2], p.health, p.armor, p.equipment, p.primary as u8 as f32, f32::from(p.smoke + p.flash + p.he + p.fire),
                        f32::from(u8::from(p.bomb)), f32::from(u8::from(p.blinded)), f32::from(u8::from(p.scoped)), p.velocity[0], p.velocity[1], y, x,
                        f32::from(u8::from(f.seen[slot])), map.time(start, sites[0]), map.time(start, sites[1]), get(&mates, 0), get(&mates, 1),
                        get(&threats, 0), get(&threats, 1), straight, in_sight as f32, foes.iter().filter(|s| f.seen[**s]).count() as f32]);
                    for o in 0..OPTIONS {
                        let Some(&(to, share)) = choice.get(o) else {
                            out.extend([-1.0; COLUMNS]);
                            continue;
                        };
                        let g: Vec<f32> = gains.iter().map(|g| g[o]).collect();
                        let mean = g.iter().sum::<f32>() / WORLDS as f32;
                        let spread = (g.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / WORLDS as f32).sqrt();
                        let (stay, far) = (to == start, map.time(start, to));
                        let step = map.cells[ways[o][0]];
                        let line = [step[0] - p.at[0], step[1] - p.at[1]];
                        let along = (p.velocity[0] * line[0] + p.velocity[1] * line[1]) / line[0].hypot(line[1]).max(50.0);
                        let went = if stay { moved < GOING * spent } else { far - map.time(there, to) >= (GOING * spent).min(far * 0.67) && moved >= 0.2 * spent };
                        out.extend([to as f32, share, mean, spread, real[o] - real_mean, far, along, f32::from(u8::from(went)),
                            f32::from(u8::from(reached == Some(o))), map.time(to, sites[0]) - map.time(start, sites[0]), map.time(to, sites[1]) - map.time(start, sites[1])]);
                    }
                    out.extend(&all.values);
                    width = out.len() - from;
                }
            }
        });
        width
    }
}

pub fn run(rows: &str, files: &[String], tables: &str, model: &str, out: &str, seconds: usize) {
    let maps = maps();
    let tables = read(tables, &maps);
    let model = Trees::read(&std::fs::read(model).unwrap());
    let engines = [Engine::for_csgo(), Engine::load()];
    std::fs::create_dir_all(out).unwrap();
    let start = std::time::Instant::now();
    let left: Vec<String> = files.iter().filter(|f| !std::path::Path::new(&format!("{out}/{f}")).exists()).cloned().collect();
    let done = std::sync::atomic::AtomicUsize::new(files.len() - left.len());
    let fast: Vec<Fast> = maps.iter().zip(&tables.sides).map(|(m, s)| Fast::new(m, [&s[0].yaw, &s[1].yaw])).collect();
    each(&left, |_, file| {
        let m = load(&format!("{rows}/{file}"));
        let k = maps.iter().position(|x| x.name == m.frames[0].now.map).unwrap();
        let mut v = vec![];
        let job = Job { engine: &engines[usize::from(m.cs2)], fast: &fast[k], model: &model, maps: &maps, tables: &tables, k, m: &m, seconds };
        let width = job.rows(&mut v);
        let bytes: Vec<u8> = (width as f32).to_le_bytes().into_iter().chain(v.iter().flat_map(|x| x.to_le_bytes())).collect();
        std::fs::write(format!("{out}/{file}.tmp"), bytes).unwrap();
        std::fs::rename(format!("{out}/{file}.tmp"), format!("{out}/{file}")).unwrap();
        let n = done.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        if n % 20 == 0 || n == files.len() {
            println!("{n} of {} matches, {:.0} s", files.len(), start.elapsed().as_secs_f32());
        }
    });
}

/// Compares the fast way of asking the engine with the engine itself on real moments.
pub fn compare(rows: &str, files: &[String], tables: &str) {
    let maps = maps();
    let tables = read(tables, &maps);
    let engines = [Engine::for_csgo(), Engine::load()];
    let off = each(files, |_, file| {
        let m = load(&format!("{rows}/{file}"));
        let k = maps.iter().position(|x| x.name == m.frames[0].now.map).unwrap();
        let fast = Fast::new(&maps[k], [0, 1].map(|s| &tables.sides[k][s].yaw[..]));
        let open = |f: &&crate::data::Frame| !matches!(f.now.bomb, Bomb::Planted { .. }) && (0..5).any(|s| f.alive(s)) && (5..10).any(|s| f.alive(s));
        m.frames.iter().step_by(23).filter(open).map(|f| check(&engines[usize::from(m.cs2)], &fast, &f.now, m.cs2, &maps[k], &maps)).collect::<Vec<f32>>()
    });
    let mut all: Vec<f32> = off.into_iter().flatten().collect();
    all.sort_by(f32::total_cmp);
    println!("{} moments; difference: largest {}, above 0.001 in {}", all.len(), all.last().unwrap(), all.iter().filter(|x| **x > 0.001).count());
}
