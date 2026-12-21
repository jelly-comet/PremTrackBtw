//! Print the prompt and schema for facts read from stdin, as JSON: for
//! trying the same request on another model server.
//!
//!     prem-track-btw review --facts | cargo run -p cs2-coach --example request [full]

use cs2_coach::Depth;

fn main() -> anyhow::Result<()> {
    let depth = if std::env::args().nth(1).as_deref() == Some("full") { Depth::Full } else { Depth::Brief };
    let facts: serde_json::Value = serde_json::from_reader(std::io::stdin())?;
    let request = serde_json::json!({
        "prompt": cs2_coach::prompt(cs2_coach::instructions(depth), &facts, None)?,
        "schema": cs2_coach::schema(depth),
    });
    println!("{request}");
    Ok(())
}
