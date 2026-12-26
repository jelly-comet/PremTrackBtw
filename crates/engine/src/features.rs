//! Turns a snapshot into the numbers the models take. Training reads them
//! from here too, so both always agree.

use crate::map::{FAR, Map, REGIONS, apart};
use crate::{Bomb, Player, Point, Primary, Side, Snapshot};

/// Seconds a planted bomb takes to go off, and to defuse without a kit and with one.
const FUSE: f32 = 40.0;
const DEFUSE: [f32; 2] = [10.0, 5.0];
/// How wide a smoke cloud is around its middle.
const SMOKE: f32 = 144.0;
/// What a player sees: 45 degrees to each side of the crosshair.
const VIEW_COS: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Eyes above the feet.
const EYES: f32 = 60.0;

/// Collects the numbers, and their names if someone asks.
#[derive(Default)]
pub struct Features {
    pub values: Vec<f32>,
    pub names: Option<Vec<String>>,
}

impl Features {
    fn add(&mut self, name: impl FnOnce() -> String, value: f32) {
        self.values.push(value);
        if let Some(names) = &mut self.names {
            names.push(name());
        }
    }

    /// The five values of a team, smallest first; `rest` stands for the dead.
    fn five(&mut self, name: &str, side: &str, mut values: Vec<f32>, rest: f32) {
        values.sort_by(f32::total_cmp);
        for i in 0..5 {
            self.add(|| format!("{side}.{name}.{i}"), values.get(i).copied().unwrap_or(rest));
        }
    }
}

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

/// Everything but where players, smokes and the bomb are, and where players look.
pub fn plain(now: &Snapshot, cs2: bool, maps: &[Map], out: &mut Features) {
    out.add(|| "cs2".into(), f32::from(u8::from(cs2)));
    for map in maps {
        out.add(|| map.name.clone(), f32::from(u8::from(map.name == now.map)));
    }
    let planted = matches!(now.bomb, Bomb::Planted { .. });
    out.add(|| "seconds".into(), now.seconds);
    out.add(|| "planted".into(), f32::from(u8::from(planted)));
    out.add(|| "dropped".into(), f32::from(u8::from(matches!(now.bomb, Bomb::Dropped { .. }))));
    out.add(|| "bomb left".into(), bomb_left(now));
    out.add(|| "smokes".into(), now.smokes.len() as f32);
    out.add(|| "fires".into(), now.fires.len() as f32);
    let mut totals = [[0.0; 4]; 2];
    for (i, (side, s)) in SIDES.into_iter().enumerate() {
        let team: Vec<&Player> = now.alive(side).collect();
        let mut add = |name: &str, value: f32| out.add(|| format!("{s}.{name}"), value);
        let long = |p: &Player| matches!(p.primary, Primary::Rifle | Primary::Sniper);
        totals[i] = [team.len() as f32, sum(&team, |p| p.health), sum(&team, |p| p.equipment), count(&team, long)];
        add("alive", totals[i][0]);
        add("health", totals[i][1]);
        add("equipment", totals[i][2]);
        add("rifles and snipers", totals[i][3]);
        add("armor", sum(&team, |p| p.armor));
        add("armored", count(&team, |p| p.armor > 0.0));
        add("helmets", count(&team, |p| p.helmet));
        add("kits", count(&team, |p| p.kit));
        add("no primary", count(&team, |p| p.primary == Primary::None));
        add("close", count(&team, |p| p.primary == Primary::Close));
        add("snipers", count(&team, |p| p.primary == Primary::Sniper));
        add("smoke", sum(&team, |p| f32::from(p.smoke)));
        add("flash", sum(&team, |p| f32::from(p.flash)));
        add("he", sum(&team, |p| f32::from(p.he)));
        add("fire", sum(&team, |p| f32::from(p.fire)));
        add("blinded", count(&team, |p| p.blinded));
        add("scoped", count(&team, |p| p.scoped));
        add("defusing", count(&team, |p| p.defusing));
        add("defusing with a kit", count(&team, |p| p.defusing && p.kit));
        out.five("health", s, team.iter().map(|p| p.health).collect(), 0.0);
        out.five("equipment", s, team.iter().map(|p| p.equipment).collect(), 0.0);
    }
    for (i, name) in ["alive", "health", "equipment", "rifles and snipers"].into_iter().enumerate() {
        let (t, ct) = (totals[0][i], totals[1][i]);
        out.add(|| format!("lead in {name}"), t - ct);
        out.add(|| format!("share of {name}"), if t + ct > 0.0 { t / (t + ct) } else { 0.5 });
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

/// Where everyone is and looks, and what that gives them.
pub fn placed(now: &Snapshot, map: &Map, out: &mut Features) {
    let teams = SIDES.map(|(side, _)| now.alive(side).collect::<Vec<&Player>>());
    let cells = [0, 1].map(|i| teams[i].iter().map(|p| map.cell(p.at)).collect::<Vec<usize>>());
    let sites = map.sites.map(|s| map.cell(s));
    let (bomb, down) = match now.bomb {
        Bomb::Planted { at, .. } | Bomb::Dropped { at } => (Some(at), true),
        Bomb::Carried => (teams[0].iter().find(|p| p.bomb).map(|p| p.at), false),
    };
    let bomb_cell = bomb.map(|at| map.cell(at));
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
    for (n, name) in duels.into_iter().zip(["nobody looks", "only T looks", "only CT looks", "both look"]) {
        out.add(|| format!("in sight, {name}"), n);
    }

    // How soon each team could be in every cell, and which it watches.
    let n = map.cells.len();
    let mut soon = [vec![255u8; n], vec![255u8; n]];
    let mut watched = [vec![false; n], vec![false; n]];
    for side in 0..2 {
        for (p, &cell) in teams[side].iter().zip(&cells[side]) {
            for (best, time) in soon[side].iter_mut().zip(map.times(cell)) {
                *best = (*best).min(*time);
            }
            let (y, x) = p.yaw.to_radians().sin_cos();
            for (k, watched) in watched[side].iter_mut().enumerate() {
                *watched = *watched || (map.sees(cell, k) && in_view([x, y], p.at, map.cells[k]));
            }
        }
    }
    let around = |centre: usize, k: usize| map.time(k, centre) < 4.0;
    let places: [(&str, Option<usize>); 4] = [("map", None), ("A", Some(sites[0])), ("B", Some(sites[1])), ("bomb", bomb_cell)];
    for (place, centre) in places {
        let mut sums = [0.0f32; 6];
        for k in (0..n).filter(|k| centre.is_none_or(|c| around(c, *k))) {
            let (t, ct) = (f32::from(soon[0][k]) / 10.0, f32::from(soon[1][k]) / 10.0);
            let (tw, cw) = (watched[0][k], watched[1][k]);
            let is = |b: bool| f32::from(u8::from(b));
            for (s, v) in sums.iter_mut().zip([1.0, is(t < ct), (ct - t).clamp(-8.0, 8.0), is(tw && !cw), is(cw && !tw), is(tw && cw)]) {
                *s += v;
            }
        }
        for (s, name) in sums[1..].iter().zip(["T is nearer", "T is sooner by", "only T watches", "only CT watches", "both watch"]) {
            out.add(|| format!("{place}: {name}"), s / sums[0].max(1.0));
        }
    }

    for (i, (_, s)) in SIDES.into_iter().enumerate() {
        let (team, at) = (&teams[i], &cells[i]);
        let (enemies, theirs) = (&teams[1 - i], &cells[1 - i]);
        let to = |cell: usize| at.iter().map(|c| map.time(*c, cell)).collect::<Vec<f32>>();
        for (site, name) in sites.into_iter().zip(["A", "B"]) {
            out.five(&format!("time to {name}"), s, to(site), FAR);
            out.add(|| format!("{s}.within 3 s of {name}"), to(site).iter().filter(|t| **t < 3.0).count() as f32);
            let snipers = team.iter().zip(to(site)).filter(|(p, _)| p.primary == Primary::Sniper).map(|(_, t)| t);
            out.add(|| format!("{s}.sniper to {name}"), snipers.fold(FAR, f32::min));
        }
        // Speed towards each site, along a straight line.
        for (site, name) in map.sites.into_iter().zip(["A", "B"]) {
            let towards = team.iter().map(|p| {
                let line = [site[0] - p.at[0], site[1] - p.at[1]];
                (p.velocity[0] * line[0] + p.velocity[1] * line[1]) / line[0].hypot(line[1]).max(1.0)
            });
            out.add(|| format!("{s}.speed to {name}"), towards.sum());
        }
        out.add(|| format!("{s}.running"), count(team, |p| p.velocity[0].hypot(p.velocity[1]) > 150.0));
        out.add(|| format!("{s}.still"), count(team, |p| p.velocity[0].hypot(p.velocity[1]) < 20.0));

        let to_bomb = bomb_cell.map(&to).unwrap_or_default();
        out.five("time to bomb", s, to_bomb.clone(), FAR);
        let sees_bomb = bomb_cell.map_or(0, |b| at.iter().filter(|c| map.sees(**c, b)).count());
        out.add(|| format!("{s}.see bomb"), if down { sees_bomb as f32 } else { -1.0 });
        if i == 1 {
            // Seconds to spare for each CT to walk to the bomb and defuse it.
            let planted = matches!(now.bomb, Bomb::Planted { .. });
            let spare = team.iter().zip(&to_bomb).map(|(p, t)| t + DEFUSE[usize::from(p.kit)] - bomb_left(now));
            out.five("late to defuse", s, if planted { spare.collect() } else { vec![-FUSE; 5] }, FUSE);
        }

        let nearest = |points: &[usize], from: usize, skip: Option<usize>| {
            let others = points.iter().enumerate().filter(|(j, _)| Some(*j) != skip);
            others.map(|(_, c)| map.time(from, *c)).fold(FAR, f32::min)
        };
        out.five("time to enemy", s, at.iter().map(|c| nearest(theirs, *c, None)).collect(), FAR);
        out.five("time to teammate", s, at.iter().enumerate().map(|(j, c)| nearest(at, *c, Some(j))).collect(), FAR);
        let straight = |p: &&Player| enemies.iter().map(|e| apart(p.at, e.at)).fold(9999.0, f32::min);
        out.five("distance to enemy", s, team.iter().map(straight).collect(), 9999.0);
        let aim = |(j, p): (usize, &&Player)| {
            let seen = enemies.iter().enumerate().filter(|(k, _)| sees(i, j, *k)).map(|(_, e)| turn(p, e.at));
            seen.fold(180.0, f32::min)
        };
        out.five("crosshair off an enemy in sight", s, team.iter().enumerate().map(aim).collect(), 180.0);
        let exposed = |j: usize| (0..enemies.len()).filter(|k| sees(i, j, *k)).count() as f32;
        out.add(|| format!("{s}.most enemies on one"), (0..team.len()).map(exposed).fold(0.0, f32::max));
        out.add(|| format!("{s}.in sight of an enemy"), (0..team.len()).filter(|j| exposed(*j) > 0.0).count() as f32);

        let middle = [0, 1, 2].map(|k| sum(team, |p| p.at[k]) / (team.len() as f32).max(1.0));
        for (v, axis) in middle.into_iter().zip(["x", "y", "z"]) {
            out.add(|| format!("{s}.middle {axis}"), v);
        }
        out.add(|| format!("{s}.spread"), sum(team, |p| apart(p.at, middle)) / (team.len() as f32).max(1.0));
        let mut regions = [0.0; REGIONS];
        at.iter().for_each(|c| regions[usize::from(map.regions[*c])] += 1.0);
        for (r, n) in regions.into_iter().enumerate() {
            out.add(|| format!("{s}.region {r}"), n);
        }
    }
    for (points, name, wide) in [(&now.smokes, "smokes", 900.0), (&now.fires, "fires", 700.0)] {
        for (site, s) in map.sites.into_iter().zip(["A", "B"]) {
            out.add(|| format!("{name} near {s}"), points.iter().filter(|p| apart(**p, site) < wide).count() as f32);
        }
        let near = |at: Point| points.iter().map(|p| apart(*p, at)).fold(9999.0, f32::min);
        out.add(|| format!("{name} to bomb"), if down { bomb.map_or(9999.0, near) } else { 9999.0 });
    }
    let bomb = bomb.unwrap_or_default();
    out.add(|| "bomb x".into(), bomb[0]);
    out.add(|| "bomb y".into(), bomb[1]);
}
