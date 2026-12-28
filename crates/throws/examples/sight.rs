//! Whether two points see each other: `sight CSGO_FOLDER MAP THREADS < pairs`,
//! six f32 a pair, little endian; writes a byte for each.
use std::io::{Read, Write};

use anyhow::Result;
use cs2_throws::world::{Shapes, there};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let threads: usize = args[2].parse()?;
    let shapes = Shapes::load(args[0].as_ref(), &args[1])?;
    let tree = shapes.tree([0.05; 3], |p| there(p) && !p.breaks && p.class != "prop_door_rotating" && p.acts_as.is_empty());
    let mut bytes = Vec::new();
    std::io::stdin().read_to_end(&mut bytes)?;
    let mut out = vec![0u8; bytes.len() / 24];
    let part = out.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        for (out, pairs) in out.chunks_mut(part).zip(bytes.chunks(part * 24)) {
            let tree = &tree;
            scope.spawn(move || {
                for (o, p) in out.iter_mut().zip(pairs.as_chunks::<24>().0) {
                    let v: [f64; 6] = std::array::from_fn(|i| f32::from_le_bytes([p[4 * i], p[4 * i + 1], p[4 * i + 2], p[4 * i + 3]]).into());
                    let from = [v[0], v[1], v[2]];
                    *o = u8::from(tree.sweep(from, std::array::from_fn(|i| v[3 + i] - v[i]), |_| true).is_none());
                }
            });
        }
    });
    std::io::stdout().write_all(&out)?;
    Ok(())
}
