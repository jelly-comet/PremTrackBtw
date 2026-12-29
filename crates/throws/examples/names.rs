//! The map's own names for places: `names CSGO_FOLDER MAP < x,y,z lines`.
use anyhow::Result;
use cs2_throws::world::Shapes;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let shapes = Shapes::load(args[0].as_ref(), &args[1])?;
    for line in std::io::stdin().lines() {
        let p: Vec<f64> = line?.split(',').filter_map(|n| n.parse().ok()).collect();
        if let [x, y, z] = p[..] {
            println!("{}", shapes.callouts.name([x, y, z + 36.0], 200.0).unwrap_or("-"));
        }
    }
    Ok(())
}
