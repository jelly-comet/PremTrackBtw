//! Searches a map for throws: `find CSGO_FOLDER MAP KIND THREADS OUT`. Writes
//! the standing spots as OUT.spots (x y z hold, as f32) and the throws as OUT:
//! spot u32, yaw f32, x y z i16, ticks u16, pitch i16 in tenths, loose u16 in
//! tenths, way u8, bounces u8, 20 bytes each, little endian.
use std::collections::HashMap;
use std::io::Write;

use anyhow::{Result, bail};
use cs2_throws::Vec3;
use cs2_throws::flight::{self, Kind};
use cs2_throws::search::{self, Field, WAYS};
use cs2_throws::spots::{self, Body, Hold};
use cs2_throws::world::Shapes;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [csgo, map, kind, threads, out] = &args[..] else { bail!("find CSGO_FOLDER MAP KIND THREADS OUT") };
    let kind = match kind.as_str() {
        "smoke" => Kind::Smoke,
        "flash" => Kind::Timed,
        "fire" => Kind::Fire,
        _ => bail!("no such grenade: {kind}"),
    };
    let start = std::time::Instant::now();
    let shapes = Shapes::load(csgo.as_ref(), map)?;
    let tree = shapes.tree(flight::HALF, |p| p.entity.is_none() && flight::stops(p));
    let body = Body::new(&shapes, |p| p.entity.is_none());
    let all = spots::find(&spots::nav(csgo.as_ref(), map)?, &body);
    let spots = spots::thin(&all, 28.0);
    println!("{map}: {} places to stand, {} looked at, {:?}", all.len(), spots.len(), start.elapsed());

    // A landing is of use where players walk, or close enough for its cloud
    // or fire to reach them.
    let mut near: HashMap<[i32; 2], Vec<Vec3>> = HashMap::new();
    let cell = |x: f64| (x / 128.0).floor() as i32;
    for s in all.iter().filter(|s| s.hold == Hold::Open) {
        near.entry([cell(s.at[0]), cell(s.at[1])]).or_default().push(s.at);
    }
    let wanted = |at: Vec3| {
        let (i, j) = (cell(at[0]), cell(at[1]));
        (i - 1..=i + 1).flat_map(|i| (j - 1..=j + 1).map(move |j| [i, j])).filter_map(|c| near.get(&c)).flatten().any(|s| {
            let up = at[2] - s[2];
            (at[0] - s[0]).hypot(at[1] - s[1]) < 128.0 && (-100.0..200.0).contains(&up)
        })
    };
    let start = std::time::Instant::now();
    let found = search::find(&Field { tree: &tree, body: &body }, kind, &spots, &WAYS, wanted, threads.parse()?, |done, all| {
        if done % (all / 10).max(1) == 0 {
            println!("{done} of {all} zones, {:?}", start.elapsed());
        }
    });
    println!("{} throws, {:?}", found.len(), start.elapsed());
    let mut places = std::io::BufWriter::new(std::fs::File::create(format!("{out}.spots"))?);
    for s in &spots {
        for v in [s.at[0], s.at[1], s.at[2], f64::from(s.hold as u8)] {
            places.write_all(&(v as f32).to_le_bytes())?;
        }
    }
    let mut out = std::io::BufWriter::new(std::fs::File::create(out)?);
    for f in found {
        out.write_all(&f.spot.to_le_bytes())?;
        out.write_all(&f.yaw.to_le_bytes())?;
        for v in f.at {
            out.write_all(&(v.round() as i16).to_le_bytes())?;
        }
        out.write_all(&f.ticks.to_le_bytes())?;
        out.write_all(&((f.pitch * 10.0).round() as i16).to_le_bytes())?;
        out.write_all(&((f.loose * 10.0).round() as u16).to_le_bytes())?;
        out.write_all(&[f.way, f.bounces])?;
    }
    Ok(())
}
