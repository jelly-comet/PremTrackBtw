//! Map collision meshes for line-of-sight checks, downloaded from awpy's
//! data releases (github.com/pnxenopoulos/awpy-data).

use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

const LATEST_RELEASE: &str = "https://api.github.com/repos/pnxenopoulos/awpy-data/releases/latest";
const ASSET: &str = "geometry.zip";
const USER_AGENT: &str = "cs2-demo-analyzer";
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
const RELEASE_FILE: &str = "release.txt";

#[derive(Deserialize)]
struct Release {
    tag_name: String,
    assets: Vec<Asset>,
}

#[derive(Deserialize)]
struct Asset {
    name: String,
    size: u64,
    browser_download_url: String,
}

/// Where map meshes are kept by default.
pub fn default_dir() -> Result<PathBuf> {
    Ok(dirs::data_dir()
        .context("no data folder found; pass --maps")?
        .join("cs2-demo/maps"))
}

/// The awpy-data release the meshes in `dir` came from.
pub fn installed_release(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(RELEASE_FILE))
        .ok()
        .map(|s| s.trim().to_string())
}

/// Download the latest meshes into `dir`, unless they are already current.
pub fn update(dir: &Path, force: bool) -> Result<()> {
    let release: Release = ureq::get(LATEST_RELEASE)
        .header("User-Agent", USER_AGENT)
        .call()
        .context("asking GitHub for the latest awpy-data release")?
        .body_mut()
        .read_json()?;
    if !force && installed_release(dir).as_deref() == Some(release.tag_name.as_str()) {
        println!("Map meshes are up to date (awpy-data release {}).", release.tag_name);
        return Ok(());
    }
    let asset = release
        .assets
        .iter()
        .find(|a| a.name == ASSET)
        .with_context(|| format!("release {} has no {ASSET}", release.tag_name))?;
    println!(
        "Downloading {ASSET} ({:.0} MB) from awpy-data release {}…",
        asset.size as f64 / 1e6,
        release.tag_name
    );
    let bytes = ureq::get(&asset.browser_download_url)
        .header("User-Agent", USER_AGENT)
        .call()
        .with_context(|| format!("downloading {}", asset.browser_download_url))?
        .body_mut()
        .with_config()
        .limit(MAX_DOWNLOAD_BYTES)
        .read_to_vec()?;

    let count = extract_meshes(&bytes, dir)?;
    if count == 0 {
        bail!("{ASSET} contained no .mesh files");
    }
    std::fs::write(dir.join(RELEASE_FILE), &release.tag_name)?;
    println!("Installed {count} map meshes into {}", dir.display());
    Ok(())
}

/// Unpack only `*.mesh` files, flattened to their file names, so nothing in
/// the archive can write outside `dir`.
fn extract_meshes(zip_bytes: &[u8], dir: &Path) -> Result<usize> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes)).context("reading zip")?;
    let mut count = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        let Some(name) = entry
            .enclosed_name()
            .and_then(|p| p.file_name().map(|n| n.to_owned()))
        else {
            continue;
        };
        if entry.is_dir() || Path::new(&name).extension().is_none_or(|e| e != "mesh") {
            continue;
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        let target = dir.join(&name);
        let tmp = target.with_extension("mesh.part");
        std::fs::write(&tmp, &data)?;
        std::fs::rename(&tmp, &target)?;
        count += 1;
    }
    Ok(count)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn extracts_only_mesh_files_flattened() -> Result<()> {
        let mut buf = Cursor::new(Vec::new());
        {
            let mut w = zip::ZipWriter::new(&mut buf);
            let opts = zip::write::SimpleFileOptions::default();
            w.start_file("geometry/de_mirage.mesh", opts)?;
            w.write_all(b"AWMH")?;
            w.start_file("README.txt", opts)?;
            w.write_all(b"hi")?;
            w.start_file("../escape.mesh", opts)?;
            w.write_all(b"bad")?;
            w.finish()?;
        }
        let dir = std::env::temp_dir().join(format!("cs2-maps-test-{}", std::process::id()));
        let count = extract_meshes(buf.get_ref(), &dir)?;
        assert_eq!(count, 1);
        assert_eq!(std::fs::read(dir.join("de_mirage.mesh"))?, b"AWMH");
        assert!(!dir.join("README.txt").exists());
        assert!(!dir.parent().unwrap().join("escape.mesh").exists());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
