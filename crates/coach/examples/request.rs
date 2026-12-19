//! Print the prompt and schema for facts read from stdin, as JSON: for
//! trying the same request on another model server.
//!
//!     cs2a review --facts | cargo run -p cs2-coach --example request

fn main() -> anyhow::Result<()> {
    let facts: serde_json::Value = serde_json::from_reader(std::io::stdin())?;
    let request = serde_json::json!({ "prompt": cs2_coach::prompt(&facts)?, "schema": cs2_coach::schema() });
    println!("{request}");
    Ok(())
}
