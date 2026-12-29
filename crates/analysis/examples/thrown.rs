//! What is stored of a demo's throws, as JSON.
//!
//!     cargo run --release -p cs2-analysis --example thrown -- match.dem [maps dir]

use std::path::Path;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let demo = args.next().expect("usage: thrown <demo> [maps dir]");
    let maps = args.next();
    let report = cs2_analysis::analyze(Path::new(&demo), maps.as_deref().map(Path::new))?;
    println!("{}", serde_json::to_string(&report.throws)?);
    Ok(())
}
