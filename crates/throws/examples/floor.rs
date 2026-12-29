//! The map's walkable areas as CSV: `floor CSGO_FOLDER MAP`, a line for each
//! area with its corners x,y,z one after the other.
use anyhow::Result;
use cs2_throws::spots;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    for area in &spots::nav(args[0].as_ref(), &args[1])?.areas {
        let corners: Vec<String> = area.corners.iter().map(|c| format!("{:.1},{:.1},{:.1}", c[0], c[1], c[2])).collect();
        println!("{}", corners.join(","));
    }
    Ok(())
}
