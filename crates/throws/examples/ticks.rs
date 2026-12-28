//! Checks the flight one tick at a time: from where each grenade in a throw
//! dump really was, where should it be a tick later? Writes a line for each
//! tick with a bounce, seen or expected: `ticks CSGO_FOLDER OUT.csv DUMP...`.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};

use anyhow::{Context, Result};
use cs2_throws::flight::{self, State};
use cs2_throws::world::{Part, Shapes};
use serde_json::Value;

fn column(t: &Value, name: &str, n: usize) -> Vec<f64> {
    match &t[name] {
        Value::Array(a) => a.iter().map(|v| v.as_f64().unwrap_or(f64::NAN)).collect(),
        v => vec![v.as_f64().unwrap_or(f64::NAN); n],
    }
}

/// An entity or kind of surface in a few words.
fn describe(p: &Part) -> String {
    let name = p.model.rsplit('/').next().unwrap_or("");
    format!("{} {name} {} solid={} off={} {} -{}", p.class, p.name, p.solid.unwrap_or(-1), p.starts_off, p.acts_as.replace(',', "+"), p.excludes.replace(',', "+"))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (csgo, out, dumps) = (&args[0], &args[1], &args[2..]);
    let mut out = std::io::BufWriter::new(std::fs::File::create(out)?);
    writeln!(out, "dump,map,kind,throw,tick,since,x,y,z,vx,vy,vz,ax,ay,az,wx,wy,wz,px,py,pz,qx,qy,qz,hits,nx,ny,nz,at,class,acts,surface,seen,free,off,hx,hy,hz,other,part,ox,oy,oz,oat")?;
    let mut trees = HashMap::new();
    for dump in dumps {
        let mut lines = BufReader::new(std::fs::File::open(dump)?).lines();
        let head: Value = serde_json::from_str(&lines.next().context("empty")??)?;
        let map = head["map"].as_str().context("no map")?.to_string();
        if !trees.contains_key(&map) {
            let shapes = Shapes::load(csgo.as_ref(), &map)?;
            let tree = shapes.tree(flight::HALF, |p| p.entity.is_none() && flight::stops(p));
            let rest = shapes.tree(flight::HALF, |p| !(p.entity.is_none() && flight::stops(p)));
            trees.insert(map.clone(), (shapes, tree, rest));
        }
        let (shapes, tree, rest) = &trees[&map];
        for (number, line) in lines.enumerate() {
            let t: Value = serde_json::from_str(&line?)?;
            let p = &t["path"];
            let n = p["tick"].as_array().map_or(0, Vec::len);
            let c: Vec<Vec<f64>> = ["tick", "x", "y", "z", "vx", "vy", "vz", "bounces"].iter().map(|k| column(p, k, n)).collect();
            // Afterwards it stays where it went off.
            let end = t["events"].as_array().into_iter().flatten().filter(|e| e["name"] != "weapon_fire").filter_map(|e| e["tick"].as_f64()).fold(f64::INFINITY, f64::min);
            for i in 0..n.saturating_sub(1) {
                if c[0][i + 1] >= end {
                    break;
                }
                if c[0][i + 1] != c[0][i] + 1.0 || (c[4][i], c[5][i], c[6][i]) == (0.0, 0.0, 0.0) {
                    continue;
                }
                let from = State { at: [c[1][i], c[2][i], c[3][i]], speed: [c[4][i], c[5][i], c[6][i]] };
                let mut s = from;
                let (mut count, mut first) = (0, None);
                flight::step(tree, &mut s, |_| true, |h, b, _| {
                    count += 1;
                    first = first.or(Some((*h, b.at)));
                });
                let real = [c[1][i + 1], c[2][i + 1], c[3][i + 1], c[4][i + 1], c[5][i + 1], c[6][i + 1]];
                let error = |s: &State| (0..3).map(|k| (s.at[k] - real[k]).abs().max((s.speed[k] - real[3 + k]).abs() / 64.0)).fold(0.0, f64::max);
                // Positions are rounded, which can decide whether something is hit.
                let mut best = error(&s);
                for nudge in 0..125 {
                    if best < 0.1 {
                        break;
                    }
                    let mut s = State { at: std::array::from_fn(|k| from.at[k] + f64::from(nudge / 5i32.pow(k as u32) % 5 - 2) / 64.0), ..from };
                    flight::step(tree, &mut s, |_| true, |_, _, _| {});
                    best = best.min(error(&s));
                }
                // What else is there that a grenade is thought to pass.
                let by = from.speed.map(|v| v * flight::TICK);
                let other = if best < 0.1 { None } else { rest.sweep(from.at, by, |_| true) };
                let other = other.map_or(",,,,,".to_string(), |h| {
                    let part = &shapes.parts[usize::from(h.tag)];
                    format!("{},{},{},{},{},{}", describe(part), h.tag, h.normal[0], h.normal[1], h.normal[2], h.at)
                });
                let seen = c[7][i + 1] - c[7][i];
                let free = [c[4][i] - c[4][i + 1], c[5][i] - c[5][i + 1], c[6][i] - 5.0 - c[6][i + 1]].iter().all(|d| d.abs() < 0.05);
                if count == 0 && seen == 0.0 && free {
                    continue;
                }
                let h = first.map(|(h, at)| (h, &shapes.parts[usize::from(h.tag)], at));
                let v = |a: [f64; 3]| format!("{},{},{}", a[0], a[1], a[2]);
                writeln!(
                    out,
                    "{dump},{map},{},{number},{},{},{},{},{},{},{},{},{count},{},{},{},{},{},{seen},{free},{best:.3},{},{}",
                    t["kind"].as_str().unwrap_or(""),
                    c[0][i],
                    c[0][i] - c[0][0],
                    v(from.at),
                    v(from.speed),
                    v([c[1][i + 1], c[2][i + 1], c[3][i + 1]]),
                    v([c[4][i + 1], c[5][i + 1], c[6][i + 1]]),
                    v(s.at),
                    v(s.speed),
                    v(h.map_or([f64::NAN; 3], |h| h.0.normal)),
                    h.map_or(f64::NAN, |h| h.0.at),
                    h.map_or("", |h| &h.1.class),
                    h.map_or(String::new(), |h| h.1.acts_as.replace(',', "+")),
                    h.map_or(0, |h| h.1.surface),
                    v(h.map_or([f64::NAN; 3], |h| h.2)),
                    other,
                )?;
            }
        }
    }
    Ok(())
}
