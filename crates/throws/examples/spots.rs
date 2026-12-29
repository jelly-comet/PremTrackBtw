//! Counts the places to throw from: `spots CSGO_FOLDER MAP [x,y,z of someone who stood there]...`.
use anyhow::Result;
use cs2_throws::spots::{self, Body, Hold};
use cs2_throws::world::Shapes;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let start = std::time::Instant::now();
    let shapes = Shapes::load(args[0].as_ref(), &args[1])?;
    let nav = spots::nav(args[0].as_ref(), &args[1])?;
    let body = Body::new(&shapes, |p| p.entity.is_none());
    println!("{} areas, hulls {:?}", nav.areas.len(), nav.areas.iter().map(|a| a.hull_index).collect::<std::collections::BTreeSet<_>>());
    let spots = spots::find(&nav, &body);
    let count = |h: Hold| spots.iter().filter(|s| s.hold == h).count();
    println!("{}: {} corners, {} walls, {} open, {:?}", args[1], count(Hold::Corner), count(Hold::Wall), count(Hold::Open), start.elapsed());
    // How far real throwers were from the nearest place.
    let mut away: Vec<f64> = Vec::new();
    for line in std::io::stdin().lines() {
        let p: Vec<f64> = line?.split(',').filter_map(|n| n.parse().ok()).collect();
        if let [x, y, z] = p[..] {
            let d = spots.iter().filter(|s| (s.at[2] - z).abs() < 40.0).map(|s| (s.at[0] - x).hypot(s.at[1] - y)).fold(f64::INFINITY, f64::min);
            if d > 100.0 {
                println!("far: {x:.0} {y:.0} {z:.0} {d:.0}");
            }
            away.push(d);
        }
    }
    away.sort_by(f64::total_cmp);
    if !away.is_empty() {
        let at = |q: f64| away[((away.len() - 1) as f64 * q) as usize];
        println!("{} throwers: median {:.1}, 95% {:.1}, 99% {:.1}, most {:.1}", away.len(), at(0.5), at(0.95), at(0.99), at(1.0));
    }
    Ok(())
}
