//! The numbers the models take, for training.
//!
//!     cargo run --release -p cs2-engine --example features -- TABLES ROWS OUT
//!
//! ROWS is 32-bit floats in the layout of `rows.rs`. OUT gets one row of
//! 32-bit floats each, and OUT.names their names, with the number of those
//! that need no positions first.

use std::io::{BufWriter, Write};

use cs2_engine::training::{Features, Map, ROW, placed, plain, read};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [tables, rows, out] = args.as_slice() else { panic!("TABLES ROWS OUT") };
    let maps = Map::read(&std::fs::read(tables).unwrap());
    let numbers: Vec<f32> = std::fs::read(rows).unwrap().chunks(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
    let all = |row: &[f32], names| {
        let (now, cs2) = read(row);
        let mut f = Features { names, ..Default::default() };
        plain(&now, cs2, &maps, &mut f);
        let first = f.values.len();
        // Off the known maps only the plain numbers count; the rest is filler.
        placed(&now, maps.iter().find(|m| m.name == now.map).unwrap_or(&maps[0]), &mut f);
        (f, first)
    };
    let (f, first) = all(&numbers[..ROW], Some(vec![]));
    std::fs::write(format!("{out}.names"), format!("{first}\n{}\n", f.names.unwrap().join("\n"))).unwrap();
    let mut out = BufWriter::new(std::fs::File::create(out).unwrap());
    let threads = std::thread::available_parallelism().map_or(1, usize::from);
    for block in numbers.chunks(ROW * 4096 * threads) {
        let parts: Vec<Vec<u8>> = std::thread::scope(|s| {
            let jobs: Vec<_> = (block.chunks(ROW * 4096))
                .map(|part| s.spawn(|| part.chunks(ROW).flat_map(|r| all(r, None).0.values).flat_map(f32::to_le_bytes).collect()))
                .collect();
            jobs.into_iter().map(|j| j.join().unwrap()).collect()
        });
        parts.iter().for_each(|p| out.write_all(p).unwrap());
    }
}
