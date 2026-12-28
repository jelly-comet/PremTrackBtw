//! Judges given throws as the search judges its own:
//! `recipe CSGO_FOLDER MAP KIND < x,y,z,way,yaw,pitch lines`, with the feet where
//! the throw begins, KIND 0 smoke, 1 flash or 2 fire, and `way` the place in
//! `search::WAYS` and then `search::MORE`. For each a line: how the place is held (0 corner, 1 wall, 2
//! open), x, y, z of the landing, ticks, bounces, how far off for a small slip of
//! the aim, and 1 if no door or window is in the way. `-` if it can't be thrown.
use anyhow::{Result, ensure};
use cs2_throws::flight;
use cs2_throws::search::{self, Field};
use cs2_throws::spots::Body;
use cs2_throws::world::{Shapes, there};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let kind: usize = args[2].parse()?;
    let shapes = Shapes::load(args[0].as_ref(), &args[1])?;
    // As in `find`.
    let fresh = shapes.tree(flight::HALF, |p| there(p) && flight::stops(p));
    let tree = shapes.tree(flight::HALF, |p| there(p) && !p.breaks && p.class != "prop_door_rotating" && flight::stops(p));
    let body = Body::new(&shapes, |p| there(p) && !p.breaks && p.class != "prop_door_rotating");
    let field = Field { tree: &tree, fresh: &fresh, body: &body };
    for line in std::io::stdin().lines() {
        let n: Vec<f64> = line?.split(',').map(|n| Ok(n.trim().parse()?)).collect::<Result<_>>()?;
        ensure!(n.len() == 6, "x,y,z,way,yaw,pitch");
        let spot = body.spot([n[0], n[1], n[2]]);
        match search::check(&field, kind, n[3] as u8, &spot, n[4], n[5]) {
            Some(f) => println!("{} {:.1} {:.1} {:.1} {} {} {:.1} {}", spot.hold as u8, f.at[0], f.at[1], f.at[2], f.ticks, f.bounces, f.loose, u8::from(f.free)),
            None => println!("-"),
        }
    }
    Ok(())
}
