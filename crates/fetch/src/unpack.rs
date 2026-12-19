//! Unpacking demos downloaded by hand: FACEIT serves `.dem.zst` (older
//! demos `.dem.gz`), Valve `.dem.bz2`.

use std::fs::File;
use std::io::{BufRead, BufReader, BufWriter, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// Demos are 100–300 MB unpacked; refuse anything absurdly large.
const MAX_DEMO_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Packing {
    Plain,
    Zstd,
    Gzip,
    Bzip2,
}

fn packing(path: &Path) -> Option<Packing> {
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    if name.ends_with(".dem") {
        Some(Packing::Plain)
    } else if name.ends_with(".dem.zst") {
        Some(Packing::Zstd)
    } else if name.ends_with(".dem.gz") {
        Some(Packing::Gzip)
    } else if name.ends_with(".dem.bz2") {
        Some(Packing::Bzip2)
    } else {
        None
    }
}

/// Whether a file looks like a demo, packed or not.
pub fn is_demo(path: &Path) -> bool {
    packing(path).is_some()
}

/// The demo at `src` as a plain `.dem`: unpacked into `dest_dir` as
/// `<stem>.dem` if it's compressed (unless already there), or `src` itself.
pub fn unpacked(src: &Path, dest_dir: &Path, stem: &str) -> Result<PathBuf> {
    let Some(packing) = packing(src) else {
        bail!("{} isn't a demo (.dem, .dem.zst, .dem.gz or .dem.bz2)", src.display());
    };
    if packing == Packing::Plain {
        return Ok(src.to_path_buf());
    }
    std::fs::create_dir_all(dest_dir).with_context(|| format!("creating {}", dest_dir.display()))?;
    let dest = dest_dir.join(format!("{stem}.dem"));
    if dest.exists() {
        return Ok(dest);
    }
    let part = dest.with_extension("dem.part");
    let input = BufReader::new(File::open(src).with_context(|| format!("opening {}", src.display()))?);
    let result = (|| -> Result<()> {
        let mut out = BufWriter::new(File::create(&part)?);
        let written = match packing {
            Packing::Zstd => copy_zstd(input, &mut out)?,
            Packing::Gzip => copy_limited(flate2::bufread::MultiGzDecoder::new(input), &mut out)?,
            Packing::Bzip2 => copy_limited(bzip2::bufread::MultiBzDecoder::new(input), &mut out)?,
            Packing::Plain => unreachable!(),
        };
        if written >= MAX_DEMO_BYTES {
            bail!("unpacked demo is larger than {MAX_DEMO_BYTES} bytes");
        }
        out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
        Ok(())
    })();
    if let Err(e) = result {
        let _ = std::fs::remove_file(&part);
        return Err(e).with_context(|| format!("unpacking {}", src.display()));
    }
    std::fs::rename(&part, &dest)?;
    Ok(dest)
}

fn copy_limited(reader: impl Read, out: &mut impl Write) -> Result<u64> {
    Ok(std::io::copy(&mut reader.take(MAX_DEMO_BYTES), out)?)
}

/// zstd files can hold several frames; decode them one after another.
fn copy_zstd(mut input: impl BufRead, out: &mut impl Write) -> Result<u64> {
    let mut total = 0;
    while !input.fill_buf()?.is_empty() && total < MAX_DEMO_BYTES {
        let decoder = ruzstd::decoding::StreamingDecoder::new(&mut input)
            .map_err(|e| anyhow::anyhow!("invalid zstd data: {e}"))?;
        total += copy_limited(decoder, out)?;
    }
    Ok(total)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cs2-unpack-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    const DEMO: &[u8] = b"PBDEMS2\0 pretend demo bytes";

    #[test]
    fn unpacks_gzip_and_zstd_and_passes_plain_through() {
        let dir = temp_dir("all");

        let gz = dir.join("a.dem.gz");
        let mut enc = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
        enc.write_all(DEMO).unwrap();
        std::fs::write(&gz, enc.finish().unwrap()).unwrap();
        assert_eq!(std::fs::read(unpacked(&gz, &dir.join("out"), "a").unwrap()).unwrap(), DEMO);

        let zst = dir.join("b.dem.zst");
        let frame = ruzstd::encoding::compress_to_vec(DEMO, ruzstd::encoding::CompressionLevel::Fastest);
        // Two frames back to back decode to the data twice.
        std::fs::write(&zst, [frame.clone(), frame].concat()).unwrap();
        let out = std::fs::read(unpacked(&zst, &dir.join("out"), "b").unwrap()).unwrap();
        assert_eq!(out, [DEMO, DEMO].concat());

        let plain = dir.join("c.dem");
        std::fs::write(&plain, DEMO).unwrap();
        assert_eq!(unpacked(&plain, &dir.join("out"), "c").unwrap(), plain);

        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn corrupt_archives_leave_nothing_behind() {
        let dir = temp_dir("bad");
        let bad = dir.join("x.dem.zst");
        std::fs::write(&bad, b"not zstd at all").unwrap();
        assert!(unpacked(&bad, &dir.join("out"), "x").is_err());
        assert_eq!(std::fs::read_dir(dir.join("out")).unwrap().count(), 0);
        assert!(!is_demo(Path::new("notes.txt")));
        std::fs::remove_dir_all(dir).unwrap();
    }
}
