//! Flies every grenade of throw dumps again from its recorded release, and
//! compares: `landing CSGO_FOLDER OUT.csv WORLD DUMP...`. WORLD is `map` for
//! the bare map, `fresh` for one with its closed doors and whole windows, or
//! `real` for everything as it was, with the players and fires.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};

use anyhow::{Context, Result};
use cs2_throws::flight::{self, Kind, State};
use cs2_throws::replay::{Fires, Moment, Things, burst, column, vector};
use cs2_throws::world::{Shapes, there};
use serde_json::Value;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (csgo, out, world, dumps) = (&args[0], &args[1], args[2].as_str(), &args[3..]);
    let mut out = std::io::BufWriter::new(std::fs::File::create(out)?);
    writeln!(out, "dump,map,build,kind,throw,start,sx,sy,sz,vx,vy,vz,rx,ry,rz,rticks,px,py,pz,pticks,settled,bounces,seen,off_tick,off_x,off_y,off_z,off_vx,off_vy,off_vz,off_wx,off_wy,off_wz,fx,fy,fz,how")?;
    let mut trees = HashMap::new();
    for dump in dumps {
        let mut lines = BufReader::new(std::fs::File::open(dump)?).lines();
        let head: Value = serde_json::from_str(&lines.next().context("empty")??)?;
        let map = head["map"].as_str().context("no map")?.to_string();
        if !trees.contains_key(&map) {
            let shapes = Shapes::load(csgo.as_ref(), &map)?;
            // In a real round the doors are apart, as they may be open.
            let tree = shapes.tree(flight::HALF, |p| {
                flight::stops(p) && if world == "map" { p.entity.is_none() } else { there(p) && (world != "real" || p.class != "prop_door_rotating") }
            });
            let thin = shapes.tree([0.0; 3], |p| flight::stops(p) && there(p));
            trees.insert(map.clone(), (shapes, tree, thin));
        }
        let (shapes, tree, thin) = &trees[&map];
        let throws: Vec<Value> = lines.map(|l| Ok(serde_json::from_str(&l?)?)).collect::<Result<_>>()?;
        let (things, fires) = (Things::new(&head, shapes, thin), Fires::new(&head, &throws));
        for (number, t) in throws.iter().enumerate() {
            let kind = match t["kind"].as_str() {
                Some("smoke") => Kind::Smoke,
                Some("flash" | "he") => Kind::Timed,
                Some("molotov" | "incendiary") => Kind::Fire,
                _ => continue,
            };
            let (Some(at), Some(speed)) = (vector(&t["fields"]["m_vInitialPosition"]), vector(&t["fields"]["m_vInitialVelocity"])) else { continue };
            let p = &t["path"];
            let n = p["tick"].as_array().map_or(0, Vec::len);
            if n < 2 {
                continue;
            }
            let c: Vec<Vec<f64>> = ["tick", "x", "y", "z", "vx", "vy", "vz", "bounces"].iter().map(|k| column(p, k, n)).collect();
            let start = c[0][0];
            // Left over from before the recording started.
            if (c[1][0] - at[0] - speed[0] / 64.0).abs() > 1.0 || c[7][0] > 0.0 {
                continue;
            }
            let events = t["events"].as_array().cloned().unwrap_or_default();
            let event = |name: &str| events.iter().find(|e| e["name"].as_str().is_some_and(|x| x.ends_with(name)));
            let (real, how, ticks) = match kind {
                Kind::Smoke => {
                    let Some(e) = event("smokegrenade_detonate") else { continue };
                    // It went off without having come to rest: in a fire.
                    let i = c[0].iter().rposition(|k| *k <= e["tick"].as_f64().unwrap_or(0.0)).unwrap_or(0);
                    let moving = (c[4][i], c[5][i], c[6][i]) != (0.0, 0.0, 0.0);
                    let rest = (0..n).find(|&i| (c[4][i], c[5][i], c[6][i]) == (0.0, 0.0, 0.0)).map_or(f64::NAN, |i| c[0][i] - start + 1.0);
                    (vector(&e["at"]), if moving { "fire" } else { "rest" }, rest)
                }
                Kind::Timed => {
                    let Some(e) = event("detonate") else { continue };
                    (vector(&e["at"]), "timer", e["tick"].as_f64().unwrap_or(f64::NAN) - start)
                }
                Kind::Fire => match t["fire"]["at"].as_array() {
                    Some(_) => (vector(&t["fire"]["at"]), "ground", t["fire"]["start"].as_f64().unwrap_or(f64::NAN) - start),
                    None => (Some([c[1][n - 1], c[2][n - 1], c[3][n - 1]]), "air", c[0][n - 1] - start + 1.0),
                },
            };
            let Some(real) = real else { continue };
            // The first tick the flight is more than a unit off the real one.
            let (mut off, mut before) = (None, State { at, speed });
            let each = |tick: u32, s: &State| {
                let i = tick as usize - 1;
                if off.is_none() && i < n && c[0][i] == start + f64::from(tick) - 1.0 {
                    let d = (0..3).map(|k| (c[1 + k][i] - s.at[k]).abs()).fold(0.0, f64::max);
                    let still = i > 0 && (1..4).all(|k| c[k][i] == c[k][i - 1]);
                    if d > 1.0 && !still {
                        off = Some((tick, before, [c[4][i], c[5][i], c[6][i]]));
                    }
                }
                before = *s;
            };
            let Some(around) = Moment::new(&things, &fires, t) else { continue };
            let nan = [f64::NAN; 3];
            // A fire is put up to 35 units from where the bottle burst, into free
            // space or on the ground below it. What counts is the bottle: where
            // its path ends, flown on to the ground unless its time was up.
            let fire = if kind == Kind::Fire { real } else { nan };
            let real = if kind == Kind::Fire {
                let end = [c[1][n - 1], c[2][n - 1], c[3][n - 1]];
                let late = c[0][n - 1] - start + 1.0 == f64::from(flight::FIRE_FUSE);
                if late { end } else { burst(tree, &around, &c, n).unwrap_or(end) }
            } else {
                real
            };
            let landing = if world == "real" {
                flight::fly_among(tree, &around, kind, State { at, speed }, each)
            } else {
                flight::fly(tree, kind, State { at, speed }, |_| true, each)
            };
            let v = |a: [f64; 3]| format!("{},{},{}", a[0], a[1], a[2]);
            writeln!(
                out,
                "{dump},{map},{},{},{number},{start},{},{},{},{ticks},{},{},{},{},{},{},{},{},{},{},{how}",
                head["build"],
                t["kind"].as_str().unwrap_or(""),
                v(at),
                v(speed),
                v(real),
                v(landing.at),
                landing.ticks,
                landing.settled,
                landing.bounces,
                c[7].iter().copied().fold(0.0, f64::max),
                off.map_or(0, |o| o.0),
                v(off.map_or(nan, |o| o.1.at)),
                v(off.map_or(nan, |o| o.1.speed)),
                v(off.map_or(nan, |o| o.2)),
                v(fire),
            )?;
        }
    }
    Ok(())
}
