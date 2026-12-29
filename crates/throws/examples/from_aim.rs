//! Like `landing`, but every grenade starts from what its thrower did: where
//! they were, how they moved, where they looked and which keys they held.
//! `from_aim CSGO_FOLDER OUT.csv DUMP...`. The projectile's own fields are only
//! compared with. px, py, pz is where it lands from the aim in the world as it
//! was, with its doors, windows, players and fires; bx from the aim on the bare
//! map; qx from the recorded release in the world as it was.
use std::collections::HashMap;
use std::io::{BufRead, BufReader, Write};

use anyhow::{Context, Result};
use cs2_throws::flight::{self, Kind, State};
use cs2_throws::release::{self, NOTE_KEPT, NOTED, Technique, Thrower};
use cs2_throws::solid::Tree;
use cs2_throws::replay::{Fires, Moment, Things, burst, column, vector};
use cs2_throws::world::{Shapes, there};
use serde_json::Value;

const JUMP: u64 = 1 << 1;
const FORWARD: u64 = 1 << 3;
const BACK: u64 = 1 << 4;
const LEFT: u64 = 1 << 9;
const RIGHT: u64 = 1 << 10;
const WALK: u64 = 1 << 16;
const MOVES: u64 = JUMP | 1 << 2 | FORWARD | BACK | LEFT | RIGHT | WALK;

/// A table of a dump, whose columns are lists or, if always the same, one value.
struct Table<'a>(&'a Value);

impl Table<'_> {
    fn get(&self, column: &str, row: usize) -> f64 {
        let v = &self.0[column];
        let v = if let Value::Array(a) = v { a.get(row).unwrap_or(&Value::Null) } else { v };
        v.as_f64().or(v.as_bool().map(f64::from)).unwrap_or(f64::NAN)
    }

    fn rows(&self, by: &str) -> usize {
        self.0[by].as_array().map_or(0, Vec::len)
    }

    fn at_tick(&self, tick: f64) -> Option<usize> {
        (0..self.rows("tick")).rev().find(|&i| self.get("tick", i) == tick)
    }

    fn thrower(&self, row: usize) -> Thrower {
        let g = |c: &str| self.get(c, row);
        Thrower { feet: [g("x"), g("y"), g("z")], eye: g("view_z"), speed: [g("vx"), g("vy"), g("vz")], pitch: g("pitch"), yaw: g("yaw") }
    }
}

/// When in a tick a key changed, which, and whether it was pressed.
type Change = (f64, u64, bool);

/// The keys that are down at the start of a tick's command, and how they
/// change in it.
fn keys(t: &Value, tick: f64) -> Option<(u64, Vec<Change>)> {
    let (commands, steps) = (Table(&t["commands"]), Table(&t["steps"]));
    let row = commands.at_tick(tick)?;
    let mut changes: Vec<Change> = (0..steps.rows("command"))
        .filter(|&i| steps.get("command", i) == row as f64)
        .map(|i| (steps.get("when", i).max(0.0), steps.get("button", i) as u64, steps.get("pressed", i) == 1.0))
        .collect();
    changes.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some((commands.get("held", row.checked_sub(1)?) as u64, changes))
}

fn ahead(held: u64) -> [f64; 2] {
    let way = |a: u64, b: u64| f64::from(u8::from(held & a != 0)) - f64::from(u8::from(held & b != 0));
    [way(FORWARD, BACK), way(LEFT, RIGHT)]
}

/// What the thrower did, and how the grenade leaves their hand for it.
struct Done {
    /// The tick the grenade is there first.
    tick: f64,
    how: &'static str,
    strength: f64,
    thrower: Thrower,
    /// For a jump throw, the tick its place and aim were noted in.
    noted: Option<f64>,
    /// When the player jumped, if this is a jump throw.
    jumped: f64,
}

fn done(t: &Value, offset: f64) -> Option<Done> {
    let state = Table(&t["state"]);
    let n = state.rows("tick");
    let last = |column: &str| (0..n).rev().find(|&i| state.get(column, i) > 0.0);
    let held = last("throw_time")?;
    // The dump has the shortest number that means the game's 32 bits.
    let time = |column: &str, row: usize| f64::from(state.get(column, row) as f32) * 64.0 - offset;
    // Out in the first tick that begins after its time.
    let tick = time("throw_time", held).floor() + 1.0;
    let row = state.at_tick(tick)?;
    let strength = release::strength(state.get("throw_strength", held));
    let note = last("stash_grenade_parameter_when").map(|i| time("stash_grenade_parameter_when", i));
    let fresh = note.filter(|w| (tick - w) / 64.0 < NOTE_KEPT && *w <= tick);
    if let Some(when) = fresh.filter(|_| state.get("jump_throw", held) == 1.0) {
        let noted = (when - 0.001).ceil();
        let before = state.at_tick(noted - 1.0)?;
        let mut thrower = state.thrower(before);
        let after = state.at_tick(noted)?;
        let eye = thrower.eye;
        let (mut held, changes) = keys(t, noted)?;
        let (mut at, end) = (0.0, when - (noted - 1.0));
        let feet = thrower.feet[2];
        // Where the player doesn't get faster, something is in their way.
        let slides = (0..2).all(|i| (state.thrower(after).speed[i] - thrower.speed[i]).abs() < 0.1);
        for (when, button, pressed) in changes.into_iter().filter(|c| c.0 < end).chain([(end, 0, false)]) {
            thrower = thrower.in_the_air((when - at) / 64.0, if slides { [0.0; 2] } else { ahead(held) });
            at = when;
            held = if pressed { held | button } else { held & !button };
        }
        // The eye comes up again by half of what the feet do.
        if state.get("duck", before) == 0.0 && state.get("duck", after) == 0.0 && state.get("view_z", after) > eye {
            thrower.eye = (eye + (thrower.feet[2] - feet) / 2.0).min(state.get("view_z", after));
        }
        return Some(Done { tick, how: "jump", strength, thrower, noted: Some(noted), jumped: when - NOTED * 64.0 });
    }
    let thrower = state.thrower(row);
    let fast = thrower.speed[0].hypot(thrower.speed[1]);
    let how = if thrower.speed[2] != 0.0 {
        "air"
    } else if state.get("duck", row) > 0.0 {
        "duck"
    } else if fast == 0.0 {
        "stand"
    } else if fast < 130.0 {
        "slow"
    } else {
        "run"
    };
    Some(Done { tick, how, strength, thrower, noted: None, jumped: f64::NAN })
}

/// The line-up this throw was, if it was one: a [`Technique`] from a place the
/// thrower stood still at, and what it promises for their aim.
fn line_up(t: &Value, d: &Done, tree: &Tree) -> Option<(Technique, Thrower)> {
    let state = Table(&t["state"]);
    let still = |i: usize| ["vx", "vy", "vz"].iter().all(|c| state.get(c, i) == 0.0);
    let counts = state.at_tick(d.noted.unwrap_or(d.tick))?;
    let from = if d.jumped.is_nan() { counts } else { state.at_tick(d.jumped.floor())? };
    let spot = (0..=from).rev().find(|&i| still(i))?;
    let begun = state.get("tick", spot);
    // The keys used from there on.
    let (steps, commands) = (Table(&t["steps"]), Table(&t["commands"]));
    let mut moves = Vec::new();
    for i in 0..steps.rows("command") {
        let tick = commands.get("tick", steps.get("command", i) as usize);
        let (button, when) = (steps.get("button", i) as u64, tick - 1.0 + steps.get("when", i).max(0.0));
        if button & MOVES != 0 && when > begun - 0.01 && when < d.noted.unwrap_or(d.tick) {
            moves.push((when, button, steps.get("pressed", i) == 1.0));
        }
    }
    moves.sort_by(|a, b| a.0.total_cmp(&b.0));
    let held = keys(t, begun + 1.0)?.0 & MOVES & !JUMP;
    // Forward, a side or both, pressed within two ticks and held.
    let to = |m: &&(f64, u64, bool)| m.2 && [FORWARD, LEFT, RIGHT].contains(&m.1);
    let forward = moves.iter().find(to).map(|m| m.0);
    let others = moves.iter().any(|m| !(m.1 == JUMP || to(&m) && forward.is_some_and(|f| m.0 <= f + 2.0)));
    let side = match moves.iter().filter(to).fold(0, |keys, m| keys | m.1) {
        0 | FORWARD => 0,
        LEFT => 90,
        RIGHT => -90,
        k if k == FORWARD | LEFT => 45,
        k if k == FORWARD | RIGHT => -45,
        _ => return None,
    };
    let ducked = state.get("duck", spot) == 1.0;
    let ticks = |to: f64| Some((to - forward?).round().max(0.0) as u32);
    // The button is let go 0.1 seconds before the grenade is out.
    let technique = match (d.noted, forward) {
        _ if others || state.get("duck", spot) > 0.0 && !ducked => return None,
        (Some(_), None) if held == 0 => Technique::Jump,
        (Some(_), Some(_)) if held == 0 && side != 0 => Technique::RunJumpTo(ticks(d.jumped)?, side),
        (Some(_), Some(_)) if held == 0 => Technique::RunJump(ticks(d.jumped)?),
        (None, None) if ducked && still(counts) => Technique::Crouch,
        (None, None) if still(counts) => Technique::Stand,
        (None, Some(_)) if held == 0 && side != 0 => Technique::RunTo(ticks(d.tick)?.checked_sub(7)?, side),
        (None, Some(_)) if held == 0 => Technique::Run(ticks(d.tick)?.checked_sub(7)?),
        (None, Some(_)) if held == WALK && side == 0 => Technique::Walk(ticks(d.tick)?.checked_sub(7)?),
        _ => return None,
    };
    if ducked != (technique == Technique::Crouch) {
        return None;
    }
    let feet = state.thrower(spot).feet;
    // The ground right under the feet, by a box as small as there is.
    let dip = tree.sweep([feet[0], feet[1], feet[2] + 20.0], [0.0, 0.0, -80.0], |_| true).map_or(60.0, |h| h.at * 80.0 - 18.0);
    Some((technique, technique.thrower(feet, dip, d.thrower.pitch, d.thrower.yaw)))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (csgo, out, dumps) = (&args[0], &args[1], &args[2..]);
    let mut out = std::io::BufWriter::new(std::fs::File::create(out)?);
    writeln!(
        out,
        "dump,map,build,kind,throw,late,how,strength,place_off,aim_off,speed_off,room,end,rx,ry,rz,px,py,pz,bx,by,bz,qx,qy,qz,line_up,ticks,line_place_off,line_aim_off,line_speed_off,lx,ly,lz"
    )?;
    let mut trees = HashMap::new();
    let mut left_out: HashMap<&str, u32> = HashMap::new();
    for dump in dumps {
        let mut lines = BufReader::new(std::fs::File::open(dump)?).lines();
        let head: Value = serde_json::from_str(&lines.next().context("empty")??)?;
        let map = head["map"].as_str().context("no map")?.to_string();
        let Some(offset) = head["server_tick_offset"].as_f64() else { continue };
        if !trees.contains_key(&map) {
            let shapes = Shapes::load(csgo.as_ref(), &map)?;
            let bare = shapes.tree(flight::HALF, |p| p.entity.is_none() && flight::stops(p));
            // Doors are apart, as they may be open.
            let full = shapes.tree(flight::HALF, |p| there(p) && p.class != "prop_door_rotating" && flight::stops(p));
            let thin = shapes.tree([0.0; 3], |p| there(p) && flight::stops(p));
            trees.insert(map.clone(), (shapes, bare, full, thin));
        }
        let (shapes, tree, full, thin) = &trees[&map];
        let throws: Vec<Value> = lines.map(|l| Ok(serde_json::from_str(&l?)?)).collect::<Result<_>>()?;
        let (things, fires) = (Things::new(&head, shapes, thin), Fires::new(&head, &throws));
        for (number, t) in throws.iter().enumerate() {
            let kind = match t["kind"].as_str() {
                Some("smoke") => Kind::Smoke,
                Some("flash" | "he") => Kind::Timed,
                Some("molotov" | "incendiary") => Kind::Fire,
                _ => continue,
            };
            if t["cut"] == true {
                continue;
            }
            let (Some(at), Some(speed)) = (vector(&t["fields"]["m_vInitialPosition"]), vector(&t["fields"]["m_vInitialVelocity"])) else { continue };
            let real = State { at, speed };
            let Some(d) = done(t, offset) else {
                *left_out.entry("the thrower's state or keys are missing").or_default() += 1;
                continue;
            };
            let mine = d.thrower.release(d.strength);
            let Some(around) = Moment::new(&things, &fires, t) else {
                *left_out.entry("the players are missing").or_default() += 1;
                continue;
            };
            let events = t["events"].as_array().cloned().unwrap_or_default();
            let event = |name: &str| events.iter().find(|e| e["name"].as_str().is_some_and(|x| x.ends_with(name)));
            let p = Table(&t["path"]);
            let n = p.rows("tick");
            let moving = |i: usize| ["vx", "vy", "vz"].iter().any(|c| p.get(c, i) != 0.0);
            let (end, how) = match kind {
                Kind::Smoke => match event("smokegrenade_detonate") {
                    Some(e) => {
                        let i = (0..n).rev().find(|&i| p.get("tick", i) <= e["tick"].as_f64().unwrap_or(0.0)).unwrap_or(0);
                        (vector(&e["at"]), if moving(i) { "fire" } else { "rest" })
                    }
                    None => (None, "none"),
                },
                Kind::Timed => (event("detonate").and_then(|e| vector(&e["at"])), "timer"),
                // Where the bottle burst, not where the fire was put.
                Kind::Fire => {
                    let c: Vec<Vec<f64>> = ["tick", "x", "y", "z", "vx", "vy", "vz", "bounces"].iter().map(|k| column(&t["path"], k, n)).collect();
                    let Some(i) = n.checked_sub(1) else { continue };
                    let end = [c[1][i], c[2][i], c[3][i]];
                    let late = c[0][i] - c[0][0] + 1.0 == f64::from(flight::FIRE_FUSE);
                    let ground = if late { None } else { burst(full, &around, &c, n) };
                    (Some(ground.unwrap_or(end)), if ground.is_some() { "ground" } else { "air" })
                }
            };
            let v = |a: [f64; 3]| format!("{},{},{}", a[0], a[1], a[2]);
            let nan = [f64::NAN; 3];
            let land = |s: State| flight::fly(tree, kind, s, |_| true, |_, _| {}).at;
            let land_among = |s: State| flight::fly_among(full, &around, kind, s, |_, _| {}).at;
            let off = |s: State| {
                let size = |a: [f64; 3]| a.iter().map(|x| x * x).sum::<f64>().sqrt();
                let apart = |a: [f64; 3], b: [f64; 3]| size([a[0] - b[0], a[1] - b[1], a[2] - b[2]]);
                let (a, b) = (size(s.speed), size(real.speed));
                let unit = |v: [f64; 3], l: f64| v.map(|x| x / l);
                // For small angles, more exact than by the cosine.
                let turn = 2.0 * (apart(unit(s.speed, a), unit(real.speed, b)) / 2.0).min(1.0).asin().to_degrees();
                format!("{},{turn},{}", apart(s.at, real.at), a - b)
            };
            let line = line_up(t, &d, tree);
            let (name, ticks) = match line.map(|l| l.0) {
                None => (String::new(), 0),
                Some(Technique::Stand) => ("stand".into(), 0),
                Some(Technique::Crouch) => ("crouch".into(), 0),
                Some(Technique::Jump) => ("jump".into(), 0),
                Some(Technique::Run(n)) => ("run".into(), n),
                Some(Technique::Walk(n)) => ("walk".into(), n),
                Some(Technique::RunJump(n)) => ("run jump".into(), n),
                Some(Technique::RunTo(n, side)) => (format!("run {side}"), n),
                Some(Technique::RunJumpTo(n, side)) => (format!("run jump {side}"), n),
            };
            let promised = line.map(|l| l.1.release(d.strength));
            writeln!(
                out,
                "{dump},{map},{},{},{number},{},{},{},{},{},{how},{},{},{},{},{name},{ticks},{},{}",
                head["build"],
                t["kind"].as_str().unwrap_or(""),
                d.tick - t["start"].as_f64().unwrap_or(f64::NAN),
                d.how,
                d.strength,
                off(mine),
                d.thrower.has_room(d.strength, tree),
                v(end.unwrap_or(nan)),
                v(land_among(mine)),
                v(land(mine)),
                v(land_among(real)),
                promised.map_or("NaN,NaN,NaN".into(), off),
                v(promised.map_or(nan, land)),
            )?;
        }
    }
    eprintln!("left out: {left_out:?}");
    Ok(())
}
