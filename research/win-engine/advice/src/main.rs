//! Better-move advice from what a player's team could have known. See METHOD.md.
//!
//!     advice learn   ROWS_DIR LIST TABLES          what players usually do, from the engine's training matches
//!     advice belief  ROWS_DIR LIST TABLES          how good the guess of unseen enemies is
//!     advice guesses ROWS_DIR LIST TABLES SHARE OUT   training rows for guess.py, which writes GUESS
//!     advice advise  ROWS_DIR LIST TABLES GUESS OUT_DIR SECONDS   one row per decision; matches already done are kept
//!     advice compare ROWS_DIR LIST TABLES          the fast way of asking the engine against the engine
//!
//! ROWS_DIR is written by prep.py, LIST names files in it, one per line.

mod advise;
mod belief;
mod data;
mod fast;
mod guess;
mod tables;
mod trees;

use std::sync::atomic::{AtomicUsize, Ordering};

/// Runs `job` over all files on every core, in no particular order.
pub fn each<T: Send>(files: &[String], job: impl Fn(usize, &str) -> T + Sync) -> Vec<T> {
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    std::thread::scope(|s| {
        let work = || {
            let mut done = vec![];
            loop {
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(file) = files.get(i) else { return done };
                done.push(job(i, file));
            }
        };
        let jobs: Vec<_> = (0..threads).map(|_| s.spawn(work)).collect();
        jobs.into_iter().flat_map(|j| j.join().unwrap()).collect()
    })
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let list = |path: &str| -> Vec<String> { std::fs::read_to_string(path).unwrap().lines().map(String::from).collect() };
    match args.as_slice() {
        ["learn", rows, files, out] => tables::learn(rows, &list(files), out),
        ["belief", rows, files, tables] => belief::judge(rows, &list(files), tables),
        ["guesses", rows, files, tables, share, out] => guess::rows(rows, &list(files), tables, share.parse().unwrap(), out),
        ["advise", rows, files, tables, model, out, seconds] => advise::run(rows, &list(files), tables, model, out, seconds.parse().unwrap()),
        ["compare", rows, files, tables] => advise::compare(rows, &list(files), tables),
        _ => panic!("see the top of main.rs"),
    }
}
