//! Checks the finder's lists against the installed CS2, to run after it changed
//! a map: how many of the throws still land where the list says, from the
//! place, aim and way that the app shows. `finder DB STEAMID [EVERY]`
use std::collections::BTreeMap;
use std::time::Instant;

use anyhow::{Context, Result};
use cs2_analysis::thrown::Kind;
use cs2_cli::{finder, local};
use cs2_store::Store;
use cs2_throws::flight;
use cs2_throws::search::{self, Field};
use cs2_throws::spots::Body;
use cs2_throws::world::{Shapes, there};

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let store = Store::open(args.first().context("a database")?.as_ref())?;
    let steamid = args.get(1).context("a SteamID64")?.parse()?;
    let every = args.get(2).map_or(Ok(50), |n| n.parse())?;
    let csgo = local::cs2_game_dir().context("CS2 isn't installed")?;
    for map in ["de_ancient", "de_anubis", "de_cache", "de_dust2", "de_inferno", "de_mirage", "de_nuke"] {
        let start = Instant::now();
        let list = finder::line_ups(&store, steamid, map)?.context("no list")?;
        println!("{map}: read in {} ms, map changed: {}", start.elapsed().as_millis(), list.changed);
        // As in `cs2-throws`'s `find`.
        let shapes = Shapes::load(&csgo, map)?;
        let stays = |p: &_| there(p) && !p.breaks && p.class != "prop_door_rotating";
        let fresh = shapes.tree(flight::HALF, |p| there(p) && flight::stops(p));
        let tree = shapes.tree(flight::HALF, |p| stays(p) && flight::stops(p));
        let body = Body::new(&shapes, stays);
        let field = Field { tree: &tree, fresh: &fresh, body: &body };
        for (k, kind) in [Kind::Smoke, Kind::Flash, Kind::Fire].into_iter().enumerate() {
            let all = list.all(kind);
            let (mut tried, mut lands, mut near) = (0, 0, 0);
            let mut missed: BTreeMap<u8, u32> = BTreeMap::new();
            for t in all.iter().step_by(every) {
                let found = search::check(&field, k, t.way, &body.spot(list.spot(t).feet), t.yaw, t.pitch);
                let off = found.map_or(f64::INFINITY, |f| (0..3).map(|i| (f64::from(f.at[i]) - t.at[i]).powi(2)).sum::<f64>().sqrt());
                tried += 1;
                lands += u32::from(off < 2.0);
                near += u32::from(off < 20.0);
                if off >= 20.0 {
                    *missed.entry(t.way).or_default() += 1;
                }
            }
            let share = |n: u32| 100.0 * f64::from(n) / f64::from(tried);
            let marked = all.iter().filter(|t| t.rounds > 0).count();
            println!("  {kind:?}: {}, {marked} thrown in your matches; of {tried} tried again {:.1}% within 2 units, {:.1}% within 20; the others by way: {missed:?}", all.len(), share(lands), share(near));
        }
    }
    Ok(())
}
