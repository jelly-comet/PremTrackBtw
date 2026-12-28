//! Which views smokes take away: `covers CSGO_FOLDER MAP THREADS < x,y,z lines`
//! of places where they rest. For each a line of `share:place:place` for the
//! pairs of the map's named places it closes most, by the share of the views
//! between them, and how many of all views it closes.
//! With `flash` after THREADS it takes `x,y,z,sx,sy,sz` lines, where a
//! flashbang goes off and where its thrower stands, and says whether the
//! thrower sees it and in which places most of those standing do.
use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::Result;
use cs2_throws::smoke::{self, Filler, Views};
use cs2_throws::spots::{self, Body, Hold};
use cs2_throws::world::{Shapes, there};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let threads: usize = args[2].parse()?;
    let shapes = Shapes::load(args[0].as_ref(), &args[1])?;
    let steady = |p: &cs2_throws::world::Part| there(p) && !p.breaks && p.class != "prop_door_rotating";
    let walls = shapes.tree([smoke::VOXEL / 2.0; 3], |p| steady(p) && smoke::stops(p));
    let sight = shapes.tree([0.05; 3], |p| steady(p) && p.acts_as.is_empty());
    let body = Body::new(&shapes, steady);
    let mut open = spots::find(&spots::nav(args[0].as_ref(), &args[1])?, &body);
    open.retain(|s| s.hold == Hold::Open);
    let places: Vec<_> = spots::thin(&open, 96.0).iter().map(|s| s.at).collect();
    let names: Vec<&str> = places.iter().map(|p| shapes.callout([p[0], p[1], p[2] + 36.0], 200.0).unwrap_or("-")).collect();
    let clear = |a: [f64; 3], b: [f64; 3]| sight.sweep(a, std::array::from_fn(|i| b[i] - a[i]), |_| true).is_none();
    if args.get(3).is_some_and(|a| a == "flash") {
        return flashes(&places, &names, clear, threads);
    }
    let views = Views::new(places, 3500.0, threads, clear);
    let pair = |i: u32| {
        let v = &views.views[i as usize];
        let (a, b) = (names[v.a as usize], names[v.b as usize]);
        if a <= b { (a, b) } else { (b, a) }
    };
    let mut all: HashMap<(&str, &str), u32> = HashMap::new();
    (0..views.views.len() as u32).for_each(|i| *all.entry(pair(i)).or_default() += 1);
    let rests: Vec<[f64; 3]> = std::io::stdin()
        .lines()
        .filter_map(|l| l.ok()?.split(',').filter_map(|n| n.parse().ok()).collect::<Vec<f64>>().try_into().ok())
        .collect();
    let next = AtomicUsize::new(0);
    let look = || {
        let (mut filler, mut out) = (Filler::default(), Vec::new());
        while let Some(at) = rests.get(next.fetch_add(1, Ordering::Relaxed)).copied() {
            let cloud = filler.fill(at, |m| smoke::solid(&walls, m));
            let covered = views.covered(&cloud);
            let mut closed: HashMap<(&str, &str), u32> = HashMap::new();
            covered.iter().for_each(|v| *closed.entry(pair(*v)).or_default() += 1);
            let mut best: Vec<_> = closed.into_iter().filter(|(p, n)| p.0 != p.1 && p.0 != "-" && *n >= 4).map(|(p, n)| (100 * n / all[&p], n, p)).filter(|b| b.0 >= 15).collect();
            best.sort_unstable_by_key(|b| std::cmp::Reverse((b.0 * b.1.min(40), b.2)));
            let text: Vec<String> = best.iter().take(4).map(|(share, _, (a, b))| format!("{share}:{a}:{b}")).collect();
            out.push((at, format!("{} {}", covered.len(), text.join(" "))));
        }
        out
    };
    let mut lines: HashMap<[u64; 3], String> = HashMap::new();
    std::thread::scope(|scope| {
        let all: Vec<_> = (0..threads).map(|_| scope.spawn(look)).collect();
        for t in all {
            lines.extend(t.join().unwrap().into_iter().map(|(at, text)| (at.map(f64::to_bits), text)));
        }
    });
    rests.iter().for_each(|at| println!("{}", lines[&at.map(f64::to_bits)]));
    Ok(())
}

/// How far a flashbang still blinds for two seconds who looks at it.
const BRIGHT: f64 = 1800.0;

fn flashes(places: &[[f64; 3]], names: &[&str], clear: impl Fn([f64; 3], [f64; 3]) -> bool + Sync, threads: usize) -> Result<()> {
    let lines: Vec<Vec<f64>> = std::io::stdin().lines().map(|l| Ok(l?.split(',').filter_map(|n| n.parse().ok()).collect())).collect::<Result<_>>()?;
    let eye = |p: [f64; 3]| [p[0], p[1], p[2] + smoke::EYE];
    let look = |l: &Vec<f64>| {
        let &[x, y, z, sx, sy, sz] = &l[..] else { return "-".to_string() };
        let at = [x, y, z];
        let mut seen: HashMap<&str, (u32, u32)> = HashMap::new();
        for (p, name) in places.iter().zip(names) {
            let far = p.iter().zip(at).map(|(a, b)| (a - b) * (a - b)).sum::<f64>().sqrt();
            let e = seen.entry(name).or_default();
            e.1 += 1;
            e.0 += u32::from(far < BRIGHT && clear(eye(*p), at));
        }
        let mut best: Vec<_> = seen.into_iter().filter(|(n, s)| *n != "-" && s.0 >= 2).map(|(n, s)| (100 * s.0 / s.1, s.0, n)).filter(|b| b.0 >= 30).collect();
        best.sort_unstable_by_key(|b| std::cmp::Reverse((b.0 * b.1.min(20), b.2)));
        let text: Vec<String> = best.iter().take(4).map(|(share, _, name)| format!("{share}:{name}")).collect();
        format!("{} {}", u8::from(clear(eye([sx, sy, sz]), at)), text.join(" "))
    };
    let size = lines.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let all: Vec<_> = lines.chunks(size).map(|part| scope.spawn(|| part.iter().map(look).collect::<Vec<_>>())).collect();
        all.into_iter().for_each(|t| t.join().unwrap().iter().for_each(|l| println!("{l}")));
    });
    Ok(())
}
