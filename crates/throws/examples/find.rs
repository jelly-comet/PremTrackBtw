//! Searches a map for throws: `find CSGO_FOLDER MAP THREADS OUT [WAY,WAY...]`,
//! with the places of the ways in `search::WAYS` and then `search::MORE`: all of
//! `WAYS` if none are given. Writes
//! the standing spots as OUT.spots (x y z hold, as f32) and the throws as
//! OUT-smoke.bin, OUT-flash.bin and OUT-fire.bin:
//! spot u32, yaw f32, x y z i16, ticks u16, pitch i16 in tenths, loose u16 in
//! tenths, way u8 (its highest bit if a door or window is in
//! the way), bounces u8, 22 bytes each, little endian.
use std::collections::HashMap;
use std::io::Write;
use std::sync::Mutex;

use anyhow::{Context, Result, bail};
use cs2_throws::Vec3;
use cs2_throws::flight::{self, Kind};
use cs2_throws::search::{self, Field, Found, MORE, WAYS, Way};
use cs2_throws::spots::{self, Body, Hold};
use cs2_throws::world::{Shapes, there};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [csgo, map, threads, out, which @ ..] = &args[..] else { bail!("find CSGO_FOLDER MAP THREADS OUT [WAY,WAY...]") };
    let known: Vec<Way> = WAYS.into_iter().chain(MORE).collect();
    let which: Vec<u8> = match which.first() {
        Some(list) => list.split(',').map(str::parse).collect::<Result<_, _>>()?,
        None => (0..WAYS.len() as u8).collect(),
    };
    let ways: Vec<Way> = which.iter().map(|w| known.get(usize::from(*w)).copied().context("no such way")).collect::<Result<_>>()?;
    let start = std::time::Instant::now();
    let shapes = Shapes::load(csgo.as_ref(), map)?;
    let fresh = shapes.tree(flight::HALF, |p| there(p) && flight::stops(p));
    let tree = shapes.tree(flight::HALF, |p| there(p) && !p.breaks && p.class != "prop_door_rotating" && flight::stops(p));
    let body = Body::new(&shapes, |p| there(p) && !p.breaks && p.class != "prop_door_rotating");
    let all = spots::find(&spots::nav(csgo.as_ref(), map)?, &body);
    let spots = spots::thin(&all, 28.0);
    println!("{map}: {} places to stand, {} looked at, {:?}", all.len(), spots.len(), start.elapsed());

    // A landing is of use where players walk, or close enough for its cloud
    // or fire to reach them. A flash is seen from further below: real ones go
    // off up to a thousand units over their thrower.
    let mut near: HashMap<[i32; 2], Vec<Vec3>> = HashMap::new();
    let cell = |x: f64| (x / 128.0).floor() as i32;
    for s in all.iter().filter(|s| s.hold == Hold::Open) {
        near.entry([cell(s.at[0]), cell(s.at[1])]).or_default().push(s.at);
    }
    let wanted = |kind: usize, at: Vec3| {
        let (i, j) = (cell(at[0]), cell(at[1]));
        let up = (i - 1..=i + 1)
            .flat_map(|i| (j - 1..=j + 1).map(move |j| [i, j]))
            .filter_map(|c| near.get(&c))
            .flatten()
            .filter(|s| (at[0] - s[0]).hypot(at[1] - s[1]) < 128.0)
            .map(|s| at[2] - s[2])
            .filter(|up| *up >= -100.0)
            .min_by(f64::total_cmp)?;
        match up {
            ..200.0 => Some(search::PLACE),
            ..1100.0 if search::KINDS[kind] == Kind::Timed => Some(search::PLACE * 1.5),
            _ => None,
        }
    };
    let mut places = std::io::BufWriter::new(std::fs::File::create(format!("{out}.spots"))?);
    for s in &spots {
        for v in [s.at[0], s.at[1], s.at[2], f64::from(s.hold as u8)] {
            places.write_all(&(v as f32).to_le_bytes())?;
        }
    }
    places.flush()?;
    let files = ["smoke", "flash", "fire"].map(|kind| std::fs::File::create(format!("{out}-{kind}.bin")).map(|f| Mutex::new((f, 0))));
    let files: Vec<_> = files.into_iter().collect::<Result<_, _>>()?;
    let start = std::time::Instant::now();
    let told = |done: usize, all: usize| {
        if done.is_multiple_of((all / 10).max(1)) {
            println!("{done} of {all} zones, {:?}", start.elapsed());
        }
    };
    let found = |kind: usize, list: &[Found]| {
        let mut bytes = Vec::with_capacity(list.len() * 22);
        for f in list {
            bytes.extend(f.spot.to_le_bytes());
            bytes.extend(f.yaw.to_le_bytes());
            f.at.iter().for_each(|v| bytes.extend((v.round() as i16).to_le_bytes()));
            bytes.extend(f.ticks.to_le_bytes());
            bytes.extend(((f.pitch * 10.0).round() as i16).to_le_bytes());
            bytes.extend(((f.loose * 10.0).round() as u16).to_le_bytes());
            bytes.extend([which[usize::from(f.way)] | u8::from(!f.free) << 7, f.bounces]);
        }
        let mut file = files[kind].lock().unwrap();
        file.0.write_all(&bytes).expect("writing what was found");
        file.1 += list.len();
    };
    search::find(&Field { tree: &tree, fresh: &fresh, body: &body }, &spots, &ways, wanted, threads.parse()?, found, told);
    for (kind, file) in ["smokes", "flashes", "fires"].iter().zip(files) {
        println!("{} {kind}", file.into_inner().unwrap().1);
    }
    println!("{:?}", start.elapsed());
    Ok(())
}
