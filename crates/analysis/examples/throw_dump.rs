//! Writes everything a demo knows about its grenades as JSON lines: first a
//! header, then one line per grenade. See [`cs2_analysis::throws`]. A table is
//! an object of columns: a list, or a single value where it never changes.
//! usage: throw_dump <demo.dem> <out.jsonl>
use std::io::Write;
use std::path::Path;

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let [_, demo, out] = &a[..] else { anyhow::bail!("usage: throw_dump <demo.dem> <out.jsonl>") };
    let dump = cs2_analysis::throws::read(Path::new(demo))?;
    let mut out = std::io::BufWriter::new(std::fs::File::create(out)?);
    serde_json::to_writer(&mut out, &dump.header)?;
    for throw in &dump.throws {
        out.write_all(b"\n")?;
        serde_json::to_writer(&mut out, throw)?;
    }
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}
