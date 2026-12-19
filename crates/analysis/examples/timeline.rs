//! Print a demo's rounds and deaths as JSON, and the bomb events it has.
//!
//!     cargo run --release -p cs2-analysis --example timeline -- match.dem [maps dir]

use std::path::Path;

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    let demo = args.next().expect("usage: timeline <demo> [maps dir]");
    let maps = args.next();
    let report = cs2_analysis::analyze(Path::new(&demo), maps.as_deref().map(Path::new))?;
    println!("{}", serde_json::to_string_pretty(&report.timeline)?);
    Ok(())
}
