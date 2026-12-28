//! Checks what [`cs2_throws::smoke`] says against demos: `smoke_check
//! CSGO_FOLDER DUMP_FOLDER LIST THREADS`. LIST has a line per demo, with tabs:
//! map, hash, path; its dump is `DUMP_FOLDER/MAP-HASH.jsonl` (`throw_dump`).
//!
//! Only give it demos that `research/grenades/seal.py` calls dev. A smoke's
//! limits were set without a third of them, by hash: "held out". The way to
//! model it was looked for in all of them, and the numbers for flashes and
//! fires come from all, so only sealed demos are a clean test. It compares the
//! app's ball, the smoke the demo has ("real") and the one predicted from the
//! resting place, with three truths: the lines between places players stand
//! that the real smoke blocks, the kills the game calls through smoke, and
//! whom the server says a player sees. It prints no player.
use std::collections::{HashMap, HashSet};
use std::io::{BufRead, BufReader};
use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use awpy::Parser;
use cs2_throws::Vec3;
use cs2_throws::flight;
use cs2_throws::smoke::{self, Cloud, Filler, Frame, Views};
use cs2_throws::solid::Tree;
use cs2_throws::spots::{self, Body, Hold};
use cs2_throws::world::{Part, Shapes};
use serde_json::Value;

/// Ticks between two states of the players.
const STEP: i32 = 4;
/// The server looks who sees whom this often, in ticks.
const LOOKS: i32 = 32;
/// Lines that pass a smoke closer than this are near it.
const NEAR: f64 = 400.0;

/// What of a map's things is there for smoke, sight and flames.
fn there(p: &Part) -> bool {
    match p.class.as_str() {
        "" => true,
        "func_brush" => p.solid != Some(1) && (p.solid == Some(2) || !p.starts_off),
        "prop_dynamic" | "prop_dynamic_override" => p.solid != Some(0) && !p.starts_off,
        "prop_physics" | "prop_physics_multiplayer" => true,
        _ => false,
    }
}

struct Map {
    smoke: Tree,
    sight: Tree,
    ground: Tree,
    views: Views,
}

impl Map {
    fn load(csgo: &Path, name: &str, threads: usize) -> Result<Self> {
        let shapes = Shapes::load(csgo, name)?;
        let sight = shapes.tree([0.05; 3], |p| there(p) && p.acts_as.is_empty());
        let body = Body::new(&shapes, |p| p.entity.is_none());
        let open: Vec<_> = spots::find(&spots::nav(csgo, name)?, &body).into_iter().filter(|s| s.hold == Hold::Open).collect();
        let places: Vec<Vec3> = spots::thin(&open, 96.0).iter().map(|s| s.at).collect();
        let (start, n) = (Instant::now(), places.len());
        let views = Views::new(places, 3000.0, threads, |a, b| clear(&sight, a, b));
        println!("{name}: {n} places, {} views between them, {:.1?}", views.views.len(), start.elapsed());
        Ok(Self { smoke: shapes.tree(smoke::HALF, |p| there(p) && smoke::stops(p)), sight, ground: shapes.tree(flight::HALF, |p| there(p) && flight::stops(p)), views })
    }
}

fn clear(tree: &Tree, a: Vec3, b: Vec3) -> bool {
    tree.sweep(a, minus(b, a), |_| true).is_none()
}

fn minus(a: Vec3, b: Vec3) -> Vec3 {
    std::array::from_fn(|i| a[i] - b[i])
}

fn dot(a: Vec3, b: Vec3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn up(a: Vec3, by: f64) -> Vec3 {
    [a[0], a[1], a[2] + by]
}

/// How close the line from `a` to `b` gets to `p`.
fn miss(a: Vec3, b: Vec3, p: Vec3) -> f64 {
    let (way, to) = (minus(b, a), minus(p, a));
    let along = (dot(way, to) / dot(way, way).max(1e-9)).clamp(0.0, 1.0);
    let d: Vec3 = std::array::from_fn(|i| to[i] - way[i] * along);
    dot(d, d).sqrt()
}

/// The ball the app takes a smoke for.
fn ball(at: Vec3, a: Vec3, b: Vec3) -> bool {
    miss(a, b, up(at, 60.0)) < 140.0
}

/// Of those that are so and of those that aren't, how many were called right.
#[derive(Default, Clone, Copy)]
struct Tally([[usize; 2]; 2]);

impl Tally {
    fn add(&mut self, truth: bool, said: bool) {
        self.0[usize::from(truth)][usize::from(truth == said)] += 1;
    }

    fn show(&self, name: &str) {
        let share = |[wrong, right]: [usize; 2]| 100.0 * right as f64 / (wrong + right).max(1) as f64;
        let [no, yes] = self.0;
        println!(
            "    {name:<26} agree {:5.1}%   of {:7} blocked {:5.1}%   of {:8} open {:5.1}%",
            share([no[0] + yes[0], no[1] + yes[1]]),
            yes[0] + yes[1],
            share(yes),
            no[0] + no[1],
            share(no)
        );
    }
}

/// Everything counted, for the demos used to set the numbers and the others.
#[derive(Default, Clone)]
struct Sums {
    /// Voxels: solid in the demo or not, against the map.
    solid: Tally,
    /// By map: ball and predicted against real, on lines between places.
    lines: HashMap<String, [Tally; 2]>,
    volumes: Vec<[f64; 2]>,
    overlap: Vec<f64>,
    /// Ball, real, predicted against `thrusmoke`, and against the server's sight.
    kills: [Tally; 3],
    sight: [Tally; 3],
    /// Kills not through smoke whose victim the real smoke, the predicted one and the ball hide.
    hidden: [usize; 3],
    unclear: usize,
    /// Of clear views without any smoke near, how many the server calls so.
    baseline: Tally,
    flash: Vec<f64>,
    unflashed: usize,
    /// Shares of flames in the predicted area, and of the area near a flame.
    fires: Vec<[f64; 2]>,
    filling: Duration,
    covering: Duration,
    smokes: usize,
    covered: usize,
}

impl Sums {
    fn join(&mut self, o: Sums) {
        let tally = |a: &mut Tally, b: Tally| (0..2).for_each(|i| (0..2).for_each(|j| a.0[i][j] += b.0[i][j]));
        tally(&mut self.solid, o.solid);
        tally(&mut self.baseline, o.baseline);
        for (map, t) in o.lines {
            let mine = self.lines.entry(map).or_default();
            (0..2).for_each(|i| tally(&mut mine[i], t[i]));
        }
        (0..3).for_each(|i| tally(&mut self.kills[i], o.kills[i]));
        (0..3).for_each(|i| tally(&mut self.sight[i], o.sight[i]));
        (0..3).for_each(|i| self.hidden[i] += o.hidden[i]);
        self.volumes.extend(o.volumes);
        self.overlap.extend(o.overlap);
        self.flash.extend(o.flash);
        self.fires.extend(o.fires);
        self.unclear += o.unclear;
        self.unflashed += o.unflashed;
        self.filling += o.filling;
        self.covering += o.covering;
        self.smokes += o.smokes;
        self.covered += o.covered;
    }

    fn show(&self) {
        let middle = |v: &mut Vec<f64>, at: f64| {
            v.sort_by(f64::total_cmp);
            v.get(((v.len() as f64 - 1.0).max(0.0) * at) as usize).copied().unwrap_or(f64::NAN)
        };
        println!("  voxels the demos call solid or open, by the map's shapes alone:");
        self.solid.show("map");
        let mut real: Vec<f64> = self.volumes.iter().map(|v| v[0] / 1e6).collect();
        let mut told: Vec<f64> = self.volumes.iter().map(|v| v[1] / 1e6).collect();
        for (name, v) in [("real", &mut real), ("predicted", &mut told)] {
            println!("  {name} volume in million units³: {:.2} ({:.2} to {:.2} for 90%)", middle(v, 0.5), middle(v, 0.05), middle(v, 0.95));
        }
        println!("  shared by both: {:.2} of what either has (median)", middle(&mut self.overlap.clone(), 0.5));
        println!("  open lines between places that pass within {NEAR} units, real smoke as the truth:");
        let mut maps: Vec<_> = self.lines.iter().collect();
        maps.sort_by_key(|m| m.0);
        let mut all = [Tally::default(); 2];
        for (map, t) in maps {
            t[0].show(&format!("{map} ball"));
            t[1].show(&format!("{map} predicted"));
            (0..2).for_each(|k| (0..2).for_each(|i| (0..2).for_each(|j| all[k].0[i][j] += t[k].0[i][j])));
        }
        all[0].show("all ball");
        all[1].show("all predicted");
        println!("  kills near a full smoke ({} more while one grew or faded), thrusmoke as the truth:", self.unclear);
        for (t, name) in self.kills.iter().zip(["ball", "real", "predicted"]) {
            t.show(name);
        }
        println!("  of the kills not through smoke, hidden by the real smoke {}, by the predicted {}, by the ball {}", self.hidden[0], self.hidden[1], self.hidden[2]);
        println!("  whom the server says a player doesn't see, though the map leaves the view open:");
        for (t, name) in self.sight.iter().zip(["ball", "real", "predicted"]) {
            t.show(name);
        }
        self.baseline.show("(no smoke near)");
        let within = |by: f64| 100.0 * self.flash.iter().filter(|d| **d < by).count() as f64 / self.flash.len().max(1) as f64;
        println!("  blinded with a clear view of the flash: {}, within 0.1 s {:.1}%, within 0.3 s {:.1}%; not blinded: {}", self.flash.len(), within(0.1), within(0.3), self.unflashed);
        let share = |k: usize| 100.0 * self.fires.iter().map(|f| f[k]).sum::<f64>() / self.fires.len().max(1) as f64;
        println!("  fires: {}, flames in the predicted area {:.1}%, area within 40 units of a flame {:.1}%", self.fires.len(), share(0), share(1));
        let each = |d: Duration| d.as_secs_f64() * 1e6 / self.smokes.max(1) as f64;
        println!("  a smoke takes {:.0} µs to fill and {:.0} µs to look up what it covers; it covers {} views (mean)", each(self.filling), each(self.covering), self.covered / self.smokes.max(1));
    }
}

struct Smoke {
    at: Vec3,
    start: i32,
    end: i32,
    frames: Vec<Frame>,
    told: Cloud,
}

fn vector(v: &Value) -> Option<Vec3> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}

fn base64(text: &str) -> Vec<u8> {
    let value = |c: u8| match c {
        b'A'..=b'Z' => Some(c - b'A'),
        b'a'..=b'z' => Some(c - b'a' + 26),
        b'0'..=b'9' => Some(c - b'0' + 52),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    };
    let (mut held, mut bits, mut out) = (0u32, 0, Vec::with_capacity(text.len() / 4 * 3));
    for v in text.bytes().filter_map(value) {
        held = held << 6 | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((held >> bits) as u8);
        }
    }
    out
}

/// A living player at a tick.
#[derive(Clone, Copy)]
struct Player {
    side: i64,
    eye: Vec3,
    pitch: f64,
    yaw: f64,
    flashed: bool,
    seen_by: u32,
}

impl Player {
    fn view(&self) -> Vec3 {
        let ((sp, cp), (sy, cy)) = (self.pitch.to_radians().sin_cos(), self.yaw.to_radians().sin_cos());
        [cp * cy, cp * sy, -sp]
    }

    /// Whether `p` is well within the screen.
    fn faces(&self, p: Vec3) -> bool {
        let to = minus(p, self.eye);
        let yaw = to[1].atan2(to[0]).to_degrees() - self.yaw;
        let pitch = -to[2].atan2(to[0].hypot(to[1])).to_degrees() - self.pitch;
        (yaw + 540.0).rem_euclid(360.0) - 180.0 < 35.0 && (yaw + 540.0).rem_euclid(360.0) - 180.0 > -35.0 && pitch.abs() < 25.0
    }
}

struct Event {
    name: String,
    tick: i32,
    keys: HashMap<String, String>,
}

impl Event {
    fn slot(&self, key: &str) -> Option<i32> {
        self.keys.get(key)?.parse::<i32>().ok().filter(|v| *v != 65535).map(|v| v & 255)
    }

    fn number(&self, key: &str) -> Option<f64> {
        self.keys.get(key)?.parse().ok()
    }
}

/// The living players by tick and slot.
type States = HashMap<i32, HashMap<i32, Player>>;

/// The players every [`STEP`] ticks and right before a death, and the events.
fn players(path: &Path) -> Result<(States, Vec<Event>)> {
    let parser = Parser::from_file(path)?;
    let mut events = Vec::new();
    for e in parser.events_shared()?.iter() {
        if ["player_death", "player_blind", "flashbang_detonate"].contains(&e.name.as_str()) {
            // Only what is needed: names and accounts stay in the demo.
            let keep = ["userid", "attacker", "thrusmoke", "weapon", "entityid", "blind_duration", "x", "y", "z"];
            let keys = e.keys.iter().filter(|(k, _)| keep.contains(&k.as_str())).map(|(k, v)| (k.to_string(), v.to_string())).collect();
            events.push(Event { name: e.name.to_string(), tick: e.tick, keys });
        }
    }
    let deaths: HashSet<i32> = events.iter().filter(|e| e.name == "player_death").map(|e| e.tick - 1).collect();
    const ORIGIN: &str = "CBodyComponent.m_skeletonInstance.m_vecOrigin";
    let names = [
        "m_hController", "m_iTeamNum", "m_iHealth", "m_lifeState", "m_angEyeAngles", "m_vecViewOffset.m_vecZ", "m_flFlashDuration",
        "m_entitySpottedState.m_bSpottedByMask.0",
    ]
    .map(String::from);
    let place = ["m_cellX", "m_cellY", "m_cellZ", "m_vecX", "m_vecY", "m_vecZ"].map(|n| format!("{ORIGIN}.{n}"));
    let mut keys = None;
    let mut out = States::new();
    parser.run_to_end(|ctx| {
        let tick = ctx.tick();
        if tick % STEP != 0 && !deaths.contains(&tick) {
            return;
        }
        let Some(fields) = ctx.serializers().get("CCSPlayerPawn") else { return };
        let (k, p) = keys.get_or_insert_with(|| (names.clone().map(|n| fields.resolve_field_key(&n)), place.clone().map(|n| fields.resolve_field_key(&n))));
        for (_, e) in ctx.entities().iter() {
            if !e.active || e.class_name.as_ref() != "CCSPlayerPawn" || e.get_i64(k[3]) != 0 || e.get_i64(k[2]) <= 0 {
                continue;
            }
            let Some(slot) = e.get_handle(k[0]).and_then(|h| ctx.entities().get_by_handle(h)).map(|c| c.index - 1) else { continue };
            let at: Vec3 = std::array::from_fn(|i| awpy::cell_to_world(e.get_i64(p[i]) as i32, e.get_f32(p[i + 3])).into());
            let angles = e.get_qangle(k[4]);
            let player = Player {
                side: e.get_i64(k[1]),
                eye: up(at, e.get_f32(k[5]).into()),
                pitch: angles[0].into(),
                yaw: angles[1].into(),
                flashed: e.get_f32(k[6]) > 0.0,
                seen_by: e.get_i64(k[7]) as u32,
            };
            out.entry(tick).or_default().insert(slot, player);
        }
    })?;
    Ok((out, events))
}

fn check(map: &Map, name: &str, dump: &Path, demo: &Path) -> Result<Sums> {
    let mut out = Sums::default();
    let mut filler = Filler::default();
    let mut smokes = Vec::new();
    let mut lines = BufReader::new(std::fs::File::open(dump)?).lines();
    lines.next().context("empty dump")??;
    for line in lines {
        let line = line?;
        // Flashes and explosives are most of a dump's bytes.
        if !["smoke", "molotov", "incendiary"].iter().any(|k| line.starts_with(&format!("{{\"kind\":\"{k}\""))) {
            continue;
        }
        let t: Value = serde_json::from_str(&line)?;
        if t["kind"] != "smoke" {
            fire(map, &t, &mut out);
            continue;
        }
        let Some(data) = t["voxels"]["data"].as_str().filter(|_| t["cut"] == false) else { continue };
        let changes = t["changes"].as_array().context("no changes")?;
        let Some(at) = changes.iter().find(|c| c[1] == "m_vSmokeDetonationPos").and_then(|c| vector(&c[2])) else { continue };
        let frames = smoke::decode(&base64(data))?;
        let start = t["voxels"]["updates"][0][0].as_i64().context("no update")? as i32;
        for (cell, solid) in frames.iter().flat_map(|f| &f.tiles).flat_map(smoke::Tile::voxels) {
            out.solid.add(solid, smoke::solid(&map.smoke, smoke::middle(at, cell)));
        }

        let begun = Instant::now();
        let told = filler.fill(at, |p| smoke::solid(&map.smoke, p));
        out.filling += begun.elapsed();
        let begun = Instant::now();
        out.covered += map.views.covered(&told).len();
        out.covering += begun.elapsed();
        out.smokes += 1;

        // Halfway through its life.
        let real = Cloud::seen_in(&mut filler, at, until(&frames, 640));
        out.volumes.push([real.volume(), told.volume()]);
        let (mut both, mut either) = (0, 0);
        for i in 0..smoke::SIDE.pow(3) {
            let p = smoke::middle(at, [i % smoke::SIDE, i / smoke::SIDE % smoke::SIDE, i / smoke::SIDE.pow(2)]);
            let (a, b) = (real.holds(p), told.holds(p));
            both += usize::from(a && b);
            either += usize::from(a || b);
        }
        out.overlap.push(both as f64 / either.max(1) as f64);
        let tallies = out.lines.entry(name.to_string()).or_default();
        for v in map.views.views.iter().filter(|v| v.head) {
            let (a, b) = (up(map.views.place(v.a), smoke::EYE), up(map.views.place(v.b), smoke::EYE));
            if miss(a, b, at) < NEAR {
                let truth = real.blocks(a, b);
                tallies[0].add(truth, ball(at, a, b));
                tallies[1].add(truth, told.blocks(a, b));
            }
        }
        smokes.push(Smoke { at, start, end: t["end"].as_i64().context("no end")? as i32, frames, told });
    }

    let (players, events) = players(demo)?;
    let near = |a: Vec3, b: Vec3, tick: i32| -> Vec<&Smoke> {
        smokes.iter().filter(|s| (s.start..=s.end + 16).contains(&tick) && miss(a, b, s.at) < NEAR).collect()
    };
    let full = |s: &&Smoke, tick: i32| (smoke::FROM..=smoke::UNTIL).contains(&(tick - s.start));
    let mut flashes: HashMap<(i32, i32), Vec3> = HashMap::new();
    for e in &events {
        let Some(states) = players.get(&(e.tick - 1)).filter(|_| e.name == "player_death") else { continue };
        let (Some(a), Some(b)) = (e.slot("attacker").and_then(|s| states.get(&s)), e.slot("userid").and_then(|s| states.get(&s))) else { continue };
        let weapon = e.keys.get("weapon").map_or("", String::as_str);
        if a.side == b.side || ["grenade", "inferno", "molotov", "knife", "taser"].iter().any(|w| weapon.contains(w)) {
            continue;
        }
        let close = near(a.eye, b.eye, e.tick);
        if close.is_empty() {
            continue;
        }
        if !close.iter().all(|s| full(s, e.tick)) {
            out.unclear += 1;
            continue;
        }
        let truth = e.keys.get("thrusmoke").is_some_and(|v| v == "true");
        let real: Vec<Cloud> = close.iter().map(|s| Cloud::seen_in(&mut filler, s.at, until(&s.frames, e.tick - s.start))).collect();
        out.kills[0].add(truth, close.iter().any(|s| ball(s.at, a.eye, b.eye)));
        out.kills[1].add(truth, real.iter().any(|s| s.touches(a.eye, b.eye)));
        out.kills[2].add(truth, close.iter().any(|s| s.told.touches(a.eye, b.eye)));
        if !truth {
            out.hidden[2] += usize::from(close.iter().any(|s| ball(s.at, a.eye, b.eye)));
            out.hidden[0] += usize::from(real.iter().any(|s| s.blocks(a.eye, b.eye)));
            out.hidden[1] += usize::from(close.iter().any(|s| s.told.blocks(a.eye, b.eye)));
        }
    }

    // When a player's mask changes, the server has just looked who sees them,
    // and it looks again after [`LOOKS`] ticks.
    let mut looked: HashSet<(i32, i32)> = HashSet::new();
    for (tick, states) in &players {
        for (slot, p) in states {
            if tick % STEP == 0 && players.get(&(tick - STEP)).and_then(|s| s.get(slot)).is_some_and(|before| before.seen_by != p.seen_by) {
                looked.extend([(*tick, *slot), (tick + LOOKS, *slot)]);
            }
        }
    }
    for (tick, slot) in looked {
        let Some((states, b)) = players.get(&tick).and_then(|s| Some((s, s.get(&slot)?))) else { continue };
        for (viewer, a) in states.iter().filter(|(_, a)| a.side + b.side == 5) {
            let way = minus(b.eye, a.eye);
            let far = dot(way, way).sqrt();
            if a.flashed || !(50.0..4000.0).contains(&far) || !a.faces(b.eye) || !clear(&map.sight, a.eye, b.eye) || !clear(&map.sight, a.eye, up(b.eye, -20.0)) {
                continue;
            }
            let unseen = b.seen_by >> viewer & 1 == 0;
            match near(a.eye, b.eye, tick)[..] {
                [] => out.baseline.add(unseen, false),
                [s] if full(&s, tick) => {
                    out.sight[0].add(unseen, ball(s.at, a.eye, b.eye));
                    out.sight[1].add(unseen, Cloud::seen_in(&mut filler, s.at, until(&s.frames, tick - s.start)).blocks(a.eye, b.eye));
                    out.sight[2].add(unseen, s.told.blocks(a.eye, b.eye));
                }
                _ => {}
            }
        }
    }

    for e in events.iter().filter(|e| e.name == "flashbang_detonate") {
        if let (Some(id), Some(x), Some(y), Some(z)) = (e.slot("entityid").and(e.number("entityid")), e.number("x"), e.number("y"), e.number("z")) {
            flashes.insert((id as i32, e.tick), [x, y, z]);
        }
    }
    for ((id, tick), at) in flashes {
        let Some(states) = players.get(&(tick - tick % STEP)) else { continue };
        for (slot, p) in states {
            if !clear(&map.sight, p.eye, up(at, 2.0)) {
                continue;
            }
            let blind = events.iter().find(|e| e.name == "player_blind" && (e.tick - tick).abs() <= 1 && e.number("entityid") == Some(id.into()) && e.slot("userid") == Some(*slot));
            match blind.and_then(|e| e.number("blind_duration")) {
                Some(real) => out.flash.push((real - smoke::blinds(p.eye, p.view(), at)).abs()),
                None => out.unflashed += 1,
            }
        }
    }
    Ok(out)
}

/// The frames a smoke has `ticks` after it went off.
fn until(frames: &[Frame], ticks: i32) -> &[Frame] {
    &frames[..frames.partition_point(|f| i32::from(f.number) * 7 <= ticks)]
}

/// The flames of a fire against the ground it could burn.
fn fire(map: &Map, t: &Value, out: &mut Sums) {
    let fire = &t["fire"];
    let (Some(at), Some(lit), Some(all)) = (vector(&fire["at"]), fire["largest"]["burning"].as_array(), fire["largest"]["positions"].as_array()) else { return };
    let flames: Vec<Vec3> = all.iter().zip(lit).filter(|(_, b)| **b == true).filter_map(|(p, _)| vector(p)).collect();
    let far = if t["kind"] == "molotov" { smoke::MOLOTOV } else { smoke::INCENDIARY };
    let area = smoke::burns(up(at, 4.0), far, |from, by| map.ground.sweep(from, by, |_| true).map_or(1.0, |h| h.at));
    let close = |a: &Vec3, b: &Vec3, by: f64| (a[0] - b[0]).hypot(a[1] - b[1]) < by && (a[2] - b[2]).abs() < 40.0;
    if flames.is_empty() || area.is_empty() {
        return;
    }
    let share = |n: usize, of: usize| n as f64 / of as f64;
    out.fires.push([
        share(flames.iter().filter(|f| area.iter().any(|a| close(f, a, 0.75 * smoke::PATCH))).count(), flames.len()),
        share(area.iter().filter(|a| flames.iter().any(|f| close(f, a, 40.0))).count(), area.len()),
    ]);
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [csgo, dumps, list, threads] = &args[..] else { bail!("smoke_check CSGO_FOLDER DUMP_FOLDER LIST THREADS") };
    let threads: usize = threads.parse()?;
    let list = std::fs::read_to_string(list)?;
    let mut jobs: Vec<[&str; 3]> = list.lines().filter_map(|l| l.split('\t').collect::<Vec<_>>().try_into().ok()).collect();
    jobs.sort_unstable();
    let mut maps: HashMap<&str, OnceLock<Map>> = HashMap::new();
    for [map, ..] in &jobs {
        if !maps.contains_key(map) {
            maps.insert(map, OnceLock::from(Map::load(csgo.as_ref(), map, threads)?));
        }
    }
    let (next, sums) = (AtomicUsize::new(0), Mutex::new([Sums::default(), Sums::default()]));
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                while let Some([map, hash, demo]) = jobs.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let held = hash.get(..8).and_then(|h| u32::from_str_radix(h, 16).ok()).is_some_and(|h| h % 3 == 0);
                    let done = check(maps[map].get().expect("loaded"), map, &Path::new(dumps).join(format!("{map}-{hash}.jsonl")), demo.as_ref());
                    match done {
                        Ok(s) => sums.lock().expect("not poisoned")[usize::from(held)].join(s),
                        Err(e) => eprintln!("{map}-{hash}: {e:#}"),
                    }
                }
            });
        }
    });
    let sums = sums.into_inner().expect("not poisoned");
    for (s, name) in sums.iter().zip(["demos the numbers were set on", "held out"]) {
        println!("{name}: {} smokes", s.smokes);
        s.show();
    }
    Ok(())
}
