//! T chances for flat rows (the layout of `rows.rs`): 32-bit floats in on stdin, one 32-bit float per row out.
//! Copy to crates/engine/examples/ to build.

use std::io::{Read, Write};

use cs2_engine::training::{ROW, read};
use cs2_engine::Engine;

fn main() {
    let engine = Engine::load();
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    let mut bytes = vec![0u8; ROW * 4 * 4096 * threads];
    loop {
        let mut n = 0;
        while n < bytes.len() {
            match std::io::stdin().read(&mut bytes[n..]).unwrap() {
                0 => break,
                k => n += k,
            }
        }
        if n == 0 {
            break;
        }
        let numbers: Vec<f32> = bytes[..n].chunks(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        let parts: Vec<Vec<u8>> = std::thread::scope(|s| {
            let jobs: Vec<_> = numbers
                .chunks(ROW * 4096)
                .map(|part| s.spawn(|| part.chunks(ROW).map(|r| engine.t_chance(&read(r))).flat_map(f32::to_le_bytes).collect()))
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        parts.iter().for_each(|p| std::io::stdout().write_all(p).unwrap());
    }
}
