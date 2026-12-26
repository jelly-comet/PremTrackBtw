//! Scores snapshots: one JSON object per line in, one per line out.
//!
//!     cargo run --release -p cs2-engine --example score -- [--csgo] < snapshots.jsonl
//!
//! Each line stands on its own, in the same order:
//! `{"full": 0.61, "no_positions": 0.58}`, the T side's chance to win.

use std::io::{Read, Write};

use cs2_engine::{Engine, Snapshot};

fn main() {
    let engine = if std::env::args().any(|a| a == "--csgo") { Engine::for_csgo() } else { Engine::load() };
    let mut text = String::new();
    std::io::stdin().read_to_string(&mut text).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let score = |line: &&str| {
        let now: Snapshot = serde_json::from_str(line).unwrap();
        format!("{{\"full\": {}, \"no_positions\": {}}}\n", engine.t_chance(&now), engine.t_chance_without_positions(&now))
    };
    std::thread::scope(|s| {
        let jobs: Vec<_> = lines.chunks(lines.len().div_ceil(threads).max(1)).map(|part| s.spawn(move || part.iter().map(score).collect::<String>())).collect();
        jobs.into_iter().for_each(|j| std::io::stdout().write_all(j.join().unwrap().as_bytes()).unwrap());
    });
}
