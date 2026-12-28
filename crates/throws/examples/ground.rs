//! How long a map takes to be made ready, and how much memory it is:
//! `ground CSGO_FOLDER MAP...`.
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let memory = || std::fs::read_to_string("/proc/self/statm").ok().and_then(|s| Some(s.split(' ').nth(1)?.parse::<u64>().ok()? * 4096 >> 20)).unwrap_or(0);
    for map in &args[1..] {
        let (start, before) = (std::time::Instant::now(), memory());
        let shapes = cs2_throws::world::Shapes::load(args[0].as_ref(), map)?;
        let read = start.elapsed();
        drop(shapes);
        let start = std::time::Instant::now();
        let ground = cs2_throws::ground::Ground::load(args[0].as_ref(), map)?;
        println!("{map}: {read:.1?} to read, {:.1?} in all, {} MB", start.elapsed(), memory() - before);
        println!("{:?}", ground.sizes());
        drop(ground);
    }
    Ok(())
}
