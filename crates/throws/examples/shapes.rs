//! Lists what a map's collision shapes are: `shapes CSGO_FOLDER MAP`.
use anyhow::{Context, Result};
use cs2_throws::world::Shapes;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let [_, csgo, map] = &args[..] else { anyhow::bail!("shapes CSGO_FOLDER MAP") };
    let start = std::time::Instant::now();
    let shapes = Shapes::load(csgo.as_ref(), map).with_context(|| map.clone())?;
    let read = start.elapsed();
    let mut kinds = std::collections::BTreeMap::<_, (usize, usize, usize)>::new();
    for (p, (h, t)) in shapes.parts.iter().zip(shapes.counts()) {
        let k = kinds.entry((&p.class, &p.group, &p.acts_as, &p.excludes, p.solid, p.starts_off, p.spawnflags)).or_default();
        *k = (k.0 + 1, k.1 + h, k.2 + t);
    }
    for (k, v) in kinds {
        println!("{k:?}: {} parts, {} hulls, {} triangles", v.0, v.1, v.2);
    }
    let start = std::time::Instant::now();
    let tree = shapes.tree([2.0; 3], |_| true);
    println!("{map}: read in {read:?}, {} solids in a tree in {:?}", tree.len(), start.elapsed());
    Ok(())
}
