//! Checks line-of-sight sightings on a demo: timing, count, coverage of gun
//! kills, and the crosshair-angle distribution.
//! usage: sightings <demo.dem> <maps dir> [steamid]
use std::time::Instant;

use cs2_analysis::{engagements, weapons};

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let p = awpy::Parser::from_file(std::path::Path::new(&args[1]))?;
    let me: Option<u64> = args.get(3).and_then(|s| s.parse().ok());
    let map = p.file_header()?.map_name.unwrap_or_default();
    let t = Instant::now();
    let mesh = engagements::load_mesh(std::path::Path::new(&args[2]), &map)?.expect("mesh");
    println!("mesh {map}: {} triangles, loaded in {:.2?}", mesh.triangle_count(), t.elapsed());
    let t = Instant::now();
    let (frames, _) = engagements::frames(&p)?;
    println!("{} frames in {:.2?}", frames.len(), t.elapsed());
    let rounds = p.rounds()?;
    let starts: Vec<i32> = rounds.iter().filter_map(|r| r.start_tick).collect();
    let smokes = engagements::smokes(&p.events_shared()?, &starts);
    let live: Vec<(i32, i32)> = rounds.iter().map(|r| (r.freeze_end_tick.unwrap_or(r.end_tick), r.end_tick)).collect();
    let t = Instant::now();
    let s = engagements::sightings(&engagements::lines(&frames, &mesh, &smokes, &live), p.tickrate());
    println!("{} sightings in {:.2?} ({} smokes)", s.len(), t.elapsed(), smokes.len());

    let kills = p.kills()?;
    let gun: Vec<_> = kills.iter().filter(|k| weapons::kind(&k.weapon) == weapons::Kind::Gun).collect();
    let covered = gun.iter().filter(|k| s.iter().any(|x| Some(x.observer) == k.attacker_steamid
        && Some(x.target) == k.victim_steamid && x.tick <= k.tick && k.tick - x.tick < 64 * 10)).count();
    println!("gun kills preceded by a sighting of the victim (10 s): {covered}/{}", gun.len());
    for k in gun.iter().filter(|k| !s.iter().any(|x| Some(x.observer) == k.attacker_steamid
        && Some(x.target) == k.victim_steamid && x.tick <= k.tick && k.tick - x.tick < 64 * 10)) {
        let d = match (k.attacker_x, k.attacker_y, k.victim_x, k.victim_y) {
            (Some(ax), Some(ay), Some(vx), Some(vy)) => (ax - vx).hypot(ay - vy), _ => -1.0 };
        println!("  missed: tick {} {} penetrated={} thrusmoke={} dist={d:.0}", k.tick, k.weapon, k.penetrated, k.thrusmoke);
    }
    for (label, filter) in [("all players", None), ("you", me)] {
        let mut a: Vec<f32> = s.iter().filter(|x| filter.is_none_or(|m| x.observer == m)).map(|x| x.angle).collect();
        if a.is_empty() { continue; }
        a.sort_by(f32::total_cmp);
        let q = |f: f32| a[((a.len() - 1) as f32 * f) as usize];
        println!("{label}: n={} p25 {:.1}° median {:.1}° p75 {:.1}° p90 {:.1}° max {:.1}°", a.len(), q(0.25), q(0.5), q(0.75), q(0.9), q(1.0));
    }
    Ok(())
}
