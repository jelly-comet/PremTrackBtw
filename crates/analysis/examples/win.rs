//! The win chance through a demo's round, as the app's replay shows it, or
//! through rounds from elsewhere with the answers of other engines.
//!
//!     cargo run --release -p cs2-analysis --example win -- match.dem 11
//!     cargo run --release -p cs2-analysis --example win -- --json < rounds.json > curves.json
//!
//! With `STATES=file.jsonl`, also writes a state every 2 s with the result, in
//! the format `crates/engine` takes. With `--json`, reads `[Round]` as below
//! and writes, for each round and engine, the curve and where the round was
//! lost.

use std::collections::BTreeMap;
use std::io::Write as _;
use std::path::Path;

use cs2_analysis::replay::{Bomb, BombAction, Demo, Frame, Gear, Kill, Player, Replay, Side, State, Timers};
use cs2_analysis::win::{self, Curve, Engine, Formula};
use serde::{Deserialize, Serialize};

#[derive(Deserialize)]
struct Round {
    map: String,
    tickrate: f32,
    live_tick: i32,
    end_tick: i32,
    /// "T" or "CT".
    winner: String,
    /// Each player's name and side.
    players: Vec<(String, String)>,
    /// Each frame's tick, and the living players: index, x, y, z, yaw, health.
    frames: Vec<(i32, Vec<(u8, f32, f32, f32, f32, i32)>)>,
    /// Tick, killer, victim, and where.
    kills: Vec<(i32, Option<u8>, u8, f32, f32, f32)>,
    /// Tick and "plant" or "defuse".
    bomb: Vec<(i32, String)>,
    /// Each engine's chance for T, frame by frame.
    engines: BTreeMap<String, Vec<f64>>,
}

/// An engine's answers, worked out before.
struct Recorded<'a>(&'a [f64]);

impl Engine for Recorded<'_> {
    fn basis(&self) -> &str {
        "recorded answers"
    }

    fn t_chance(&self, replay: &Replay, tick: i32) -> f64 {
        self.0[replay.frames.partition_point(|f| f.tick <= tick).max(1) - 1]
    }
}

#[derive(Serialize)]
struct Out {
    /// Seconds into the round, and the T side's chance.
    points: Vec<(f64, f64)>,
    lost: Option<Lost>,
}

#[derive(Serialize)]
struct Lost {
    side: &'static str,
    at: f64,
    from: f64,
    to: f64,
    before: f64,
    after: f64,
    had_even: bool,
    what: String,
}

fn out(replay: &Replay, engine: &dyn Engine) -> Out {
    let curve = Curve::of(replay, engine);
    let hundredth = |v: f64| (v * 100.0).round() / 100.0;
    let seconds = |tick: i32| hundredth(replay.seconds_at(f64::from(tick)));
    let lost = curve.lost.map(|l| Lost {
        side: l.side.short(),
        at: seconds(l.tick),
        from: seconds(l.from),
        to: seconds(l.to),
        before: hundredth(l.before),
        after: hundredth(l.after),
        had_even: l.had_even,
        what: win::what_happened(replay, &l, |p| replay.players[usize::from(p)].name.clone()),
    });
    Out { points: curve.points.iter().map(|&(tick, t)| (seconds(tick), (t * 1000.0).round() / 1000.0)).collect(), lost }
}

fn replay(r: &Round) -> Replay {
    let side = |s: &str| Side::from_short(s).expect("T or CT");
    let state = |&(player, x, y, z, yaw, health): &(u8, f32, f32, f32, f32, i32)| State { player, x, y, z, yaw, health, blinded: false, weapon: None, gear: Gear::default() };
    Replay {
        map: r.map.clone(),
        tickrate: r.tickrate,
        round: 1,
        live_tick: r.live_tick,
        timers: Timers::default(),
        first_tick: r.live_tick,
        last_tick: r.end_tick,
        end_tick: r.end_tick,
        winner: Some(side(&r.winner)),
        players: r.players.iter().map(|(name, s)| Player { steamid: 0, name: name.clone(), side: side(s) }).collect(),
        frames: r.frames.iter().map(|(tick, states)| Frame { tick: *tick, states: states.iter().map(state).collect() }).collect(),
        shots: vec![],
        kills: r
            .kills
            .iter()
            .map(|&(tick, killer, victim, x, y, z)| Kill { tick, killer, victim, weapon: String::new(), headshot: false, x, y, z })
            .collect(),
        grenades: vec![],
        smokes: vec![],
        fires: vec![],
        bomb: r
            .bomb
            .iter()
            .map(|(tick, what)| Bomb { tick: *tick, action: if what == "defuse" { BombAction::Defused } else { BombAction::Planted }, x: 0.0, y: 0.0, z: 0.0 })
            .collect(),
    }
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let first = args.next().expect("usage: win <demo> <round> | win --json");
    if first == "--json" {
        let rounds: Vec<Round> = serde_json::from_reader(std::io::stdin().lock())?;
        let curves: Vec<BTreeMap<&str, Out>> = rounds
            .iter()
            .map(|r| {
                let played = replay(r);
                let recorded = r.engines.iter().map(|(name, answers)| (name.as_str(), out(&played, &Recorded(answers))));
                std::iter::once(("formula", out(&played, &Formula))).chain(recorded).collect()
            })
            .collect();
        serde_json::to_writer(std::io::stdout().lock(), &curves)?;
        return Ok(());
    }
    let demo = Demo::open(Path::new(&first))?;
    // Both engines on every state of the demo, to compare them.
    let mut error = [0.0; 2];
    let mut states = 0;
    let mut states_to = std::env::var_os("STATES").map(std::fs::File::create).transpose()?;
    let rounds = match args.next() {
        Some(round) => vec![round.parse()?],
        None => (1..=demo.rounds() as i32).collect(),
    };
    for number in rounds {
        let r = demo.round(number)?;
        let o = out(&r, win::engine());
        for tick in (r.first_tick..r.end_tick.min(r.last_tick)).step_by(2 * r.tickrate as usize) {
            for (error, engine) in error.iter_mut().zip([&Formula as &dyn Engine, win::engine()]) {
                let t = engine.t_chance(&r, tick).clamp(1e-4, 1.0 - 1e-4);
                *error -= if r.winner == Some(Side::T) { t.ln() } else { (1.0 - t).ln() };
            }
            states += 1;
            // For a closer look elsewhere: the states with their result.
            if let (Some(file), Some(now)) = (&mut states_to, win::snapshot(&r, tick)) {
                let line = serde_json::json!({ "round": number, "t_won": r.winner == Some(Side::T), "formula": Formula.t_chance(&r, tick), "snapshot": now });
                writeln!(file, "{line}")?;
            }
        }
        let swing: Vec<String> = o.points.chunk_by(|a, b| a.1 == b.1).map(|p| format!("{:.0}s {:.0}%", p[0].0, 100.0 * p[0].1)).collect();
        println!("round {number}, won by {}: T {}", r.winner.map_or("?", Side::short), swing.join(", "));
        if let Some(l) = o.lost {
            println!("  {} lost it at {:.1} s, {:.0}% to {:.0}%{}: {}", l.side, l.at, 100.0 * l.before, 100.0 * l.after, if l.had_even { "" } else { " (never even)" }, l.what);
        }
    }
    let [formula, shown] = error.map(|e| e / f64::from(states.max(1)));
    println!("log loss over {states} states: {formula:.3} the formula, {shown:.3} the app's engine");
    Ok(())
}
