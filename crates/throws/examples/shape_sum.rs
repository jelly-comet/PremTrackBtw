//! The checksum of a map's walls: `shape_sum CSGO MAP`.
fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    println!("{}", cs2_throws::world::version(args[0].as_ref(), &args[1])?);
    Ok(())
}
