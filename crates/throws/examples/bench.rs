//! Whether the fast flight ends where the tick by tick one does, and how many
//! a second one core does: `bench CSGO_FOLDER MAP x,y,z;x,y,z`.
use anyhow::Result;
use cs2_throws::flight::{self, Kind, State};
use cs2_throws::search;
use cs2_throws::world::Shapes;
use std::time::Instant;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let shapes = Shapes::load(args[0].as_ref(), &args[1])?;
    let tree = shapes.tree(flight::HALF, |p| p.entity.is_none() && flight::stops(p));
    let mut starts = Vec::new();
    for spot in args[2].split(';') {
        let at: Vec<f64> = spot.split(',').map(str::parse).collect::<Result<_, _>>()?;
        for i in 0..90 * 28 {
            let (y, p) = (f64::from(i / 28 * 4).to_radians(), f64::from((i % 28 - 20) * 4).to_radians());
            let speed = [p.cos() * y.cos(), p.cos() * y.sin(), -p.sin()].map(|x| x * 675.0);
            starts.push(State { at: [at[0], at[1], at[2]], speed });
        }
    }
    for kind in [Kind::Smoke, Kind::Timed, Kind::Fire] {
        let t = Instant::now();
        let slow: Vec<_> = starts.iter().map(|s| flight::fly(&tree, kind, *s, |_| true, |_, _| ())).collect();
        let slow_time = t.elapsed().as_secs_f64();
        let t = Instant::now();
        let fast: Vec<_> = starts.iter().map(|s| search::fly(&tree, kind, *s)).collect();
        let fast_time = t.elapsed().as_secs_f64();
        let off = |(a, b): (&flight::Landing, &flight::Landing)| (0..3).map(|i| (a.at[i] - b.at[i]).abs()).fold(0.0, f64::max);
        // Below the map the fast one gives up early.
        let fallen = slow.iter().zip(&fast).filter(|(a, b)| a.settled && !b.settled).count();
        let other = slow.iter().zip(&fast).filter(|(a, b)| a.settled && b.settled && off((a, b)) > 0.5).count();
        let n = starts.len() as f64;
        println!("{kind:?}: {:.0} a second, tick by tick {:.0}; {other} of {n} land more than half a unit elsewhere, {fallen} fell out of the map", n / fast_time, n / slow_time);
    }
    // One flight for all kinds against three.
    let t = Instant::now();
    let all: Vec<_> = starts.iter().map(|s| search::fly_all(&tree, *s)).collect();
    println!("all kinds at once: {:.0} a second", starts.len() as f64 / t.elapsed().as_secs_f64());
    for (i, kind) in search::KINDS.into_iter().enumerate() {
        let other = starts.iter().zip(&all).filter(|(s, a)| {
            let one = search::fly(&tree, kind, **s);
            let same = a[i].is_some_and(|a| (0..3).all(|k| (a.at[k] - one.at[k]).abs() < 0.5));
            one.settled && !same
        });
        println!("{kind:?}: {} differ", other.count());
    }
    Ok(())
}
