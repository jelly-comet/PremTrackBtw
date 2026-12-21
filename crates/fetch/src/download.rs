//! Downloading a Valve demo (`.dem.bz2`) and saving it with its match info.

use std::fs::File;
use std::io::{BufWriter, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use bzip2::read::MultiBzDecoder;
use steam_vent_proto::protobuf::Message;

use crate::gc::MatchInfo;

/// Demos are 100–300 MB unpacked; refuse anything absurdly large.
const MAX_DEMO_BYTES: u64 = 2 * 1024 * 1024 * 1024;

/// How the error for a demo Valve has deleted starts; see [`is_expired`].
const EXPIRED: &str = "Valve no longer has this demo";

/// Whether a failed [`download`] (its error, printed with `{:#}`) was for a
/// demo Valve has deleted: trying again won't bring it back.
pub fn is_expired(reason: &str) -> bool {
    reason.contains(EXPIRED)
}

/// `match730_<replay file name>.dem`, the same naming CS2 uses for downloads.
pub fn demo_file_name(url: &str) -> Result<String> {
    let name = url
        .rsplit('/')
        .next()
        .and_then(|n| n.strip_suffix(".dem.bz2"))
        .filter(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_'))
        .with_context(|| format!("unexpected replay link {url}"))?;
    Ok(format!("match730_{name}.dem"))
}

/// Download and unpack a demo into `dir`, next to a `.dem.info` holding the
/// match info (as Valve does), so analysis can read the match time.
/// Returns the demo's path.
pub fn download(url: &str, info: &MatchInfo, dir: &Path) -> Result<PathBuf> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let path = dir.join(demo_file_name(url)?);
    if path.exists() {
        return Ok(path);
    }

    let response = ureq::get(url)
        .config()
        .http_status_as_error(false)
        .build()
        .call()
        .with_context(|| format!("downloading {url}"))?;
    match response.status().as_u16() {
        200 => {}
        404 => bail!("{EXPIRED} (they are kept for about a month)"),
        status => bail!("downloading {url} failed with HTTP {status}"),
    }
    let reader = response.into_body().into_with_config().limit(MAX_DEMO_BYTES).reader();
    let part = path.with_extension("dem.part");
    unpack(reader, &part).with_context(|| format!("unpacking {url}"))?;
    std::fs::rename(&part, &path)?;

    std::fs::write(info_path(&path), info.write_to_bytes()?)?;
    Ok(path)
}

/// Where a downloaded demo's match info is: `<demo>.info`.
pub fn info_path(demo: &Path) -> PathBuf {
    let mut info = demo.as_os_str().to_owned();
    info.push(".info");
    info.into()
}

fn unpack(compressed: impl Read, to: &Path) -> Result<u64> {
    let mut decoder = MultiBzDecoder::new(compressed).take(MAX_DEMO_BYTES);
    let mut out = BufWriter::new(File::create(to)?);
    let n = std::io::copy(&mut decoder, &mut out)?;
    out.into_inner().map_err(|e| e.into_error())?.sync_all()?;
    if n == MAX_DEMO_BYTES {
        bail!("demo is larger than {MAX_DEMO_BYTES} bytes");
    }
    Ok(n)
}

#[cfg(test)]
mod tests {
    use super::*;
    use bzip2::Compression;
    use bzip2::write::BzEncoder;
    use std::io::Write;

    #[test]
    fn names_demos_like_cs2_does() {
        let url = "http://replay273.valve.net/730/003842714680762040845_1425530865.dem.bz2";
        assert_eq!(demo_file_name(url).unwrap(), "match730_003842714680762040845_1425530865.dem");
        // Only the last path segment is used, so no link can point outside the folder.
        assert_eq!(demo_file_name("http://x/../../etc.dem.bz2").unwrap(), "match730_etc.dem");
        assert!(demo_file_name("http://x/730/...dem.bz2").is_err());
        assert!(demo_file_name("http://x/730/a.zip").is_err());
    }

    #[test]
    fn knows_an_expired_demo_by_its_error() {
        assert!(is_expired(&format!("{EXPIRED} (they are kept for about a month)")));
        assert!(!is_expired("downloading http://x failed with HTTP 500"));
    }

    #[test]
    fn unpacks_bz2() {
        let mut enc = BzEncoder::new(Vec::new(), Compression::fast());
        enc.write_all(b"PBDEMS2\0 demo bytes").unwrap();
        let compressed = enc.finish().unwrap();
        let to = std::env::temp_dir().join(format!("cs2-fetch-unpack-{}", std::process::id()));
        assert_eq!(unpack(&compressed[..], &to).unwrap(), 19);
        assert_eq!(std::fs::read(&to).unwrap(), b"PBDEMS2\0 demo bytes");
        std::fs::remove_file(to).unwrap();
    }
}
