//! Map data from awpy's data releases (github.com/pnxenopoulos/awpy-data):
//! collision meshes for line-of-sight checks, and radar images with the
//! numbers that place game positions on them, for 2D replays.

use std::collections::HashMap;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::Deserialize;

const LATEST_RELEASE: &str = "https://api.github.com/repos/pnxenopoulos/awpy-data/releases/latest";
const ASSET: &str = "geometry.zip";
const RADAR_IMAGES: &str = "images.zip";
const RADAR_DATA: &str = "map_data.json";
const USER_AGENT: &str = "cs2-demo-analyzer";
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
const RELEASE_FILE: &str = "release.txt";
/// Radars live in their own folder with their own release file, so they can
/// be fetched without the much larger meshes.
const RADARS: &str = "radars";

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

impl Release {
    fn latest() -> Result<Self> {
        Ok(ureq::get(LATEST_RELEASE)
            .header("User-Agent", USER_AGENT)
            .call()
            .context("asking GitHub for the latest awpy-data release")?
            .body_mut()
            .read_json()?)
    }

    fn asset(&self, name: &str) -> Result<&Asset> {
        self.assets
            .iter()
            .find(|a| a.name == name)
            .with_context(|| format!("awpy-data release {} has no {name}", self.tag_name))
    }
}

impl Asset {
    fn download(&self) -> Result<Vec<u8>> {
        Ok(ureq::get(&self.browser_download_url)
            .header("User-Agent", USER_AGENT)
            .call()
            .with_context(|| format!("downloading {}", self.browser_download_url))?
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD_BYTES)
            .read_to_vec()?)
    }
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

/// Download the latest meshes and radars into `dir`, unless they are already current.
pub fn update(dir: &Path, force: bool) -> Result<()> {
    let release = Release::latest()?;
    if !force && installed_release(dir).as_deref() == Some(release.tag_name.as_str()) {
        println!("Map meshes are up to date (awpy-data release {}).", release.tag_name);
    } else {
        let asset = release.asset(ASSET)?;
        println!(
            "Downloading {ASSET} ({:.0} MB) from awpy-data release {}…",
            asset.size as f64 / 1e6,
            release.tag_name
        );
        let count = extract(&asset.download()?, dir, "mesh")?;
        if count == 0 {
            bail!("{ASSET} contained no .mesh files");
        }
        std::fs::write(dir.join(RELEASE_FILE), &release.tag_name)?;
        println!("Installed {count} map meshes into {}", dir.display());
    }
    if !force && installed_release(&dir.join(RADARS)).as_deref() == Some(release.tag_name.as_str()) {
        println!("Radar images are up to date.");
    } else {
        let count = install_radars(&release, dir)?;
        println!("Installed {count} radar images into {}", dir.join(RADARS).display());
    }
    Ok(())
}

/// Download the radar images into `dir` if there are none yet, for 2D replays.
pub fn ensure_radars(dir: &Path) -> Result<()> {
    if installed_release(&dir.join(RADARS)).is_none() {
        install_radars(&Release::latest()?, dir)?;
    }
    Ok(())
}

fn install_radars(release: &Release, dir: &Path) -> Result<usize> {
    let radars = dir.join(RADARS);
    let count = extract(&release.asset(RADAR_IMAGES)?.download()?, &radars, "png")?;
    if count == 0 {
        bail!("{RADAR_IMAGES} contained no radar images");
    }
    let data = release.asset(RADAR_DATA)?.download()?;
    serde_json::from_slice::<HashMap<String, MapData>>(&data).with_context(|| format!("reading {RADAR_DATA}"))?;
    std::fs::write(radars.join(RADAR_DATA), data)?;
    std::fs::write(radars.join(RELEASE_FILE), &release.tag_name)?;
    Ok(count)
}

/// A map's radar image and where game positions land on it.
#[derive(Debug, Clone)]
pub struct Radar {
    pub image: PathBuf,
    /// The lower level's radar (Nuke, Train, Vertigo) and the height below
    /// which a player is on it.
    pub lower: Option<(PathBuf, f32)>,
    /// Game coordinates of the image's top-left corner.
    pub pos_x: f32,
    pub pos_y: f32,
    /// Game units per image pixel.
    pub scale: f32,
}

impl Radar {
    /// Pixel position on the radar image of a game position.
    pub fn to_image(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.pos_x) / self.scale, (self.pos_y - y) / self.scale)
    }
}

#[derive(Deserialize)]
struct MapData {
    pos_x: f32,
    pos_y: f32,
    scale: f32,
    #[serde(default, rename = "verticalsections")]
    sections: HashMap<String, Section>,
}

#[derive(Deserialize)]
struct Section {
    #[serde(rename = "AltitudeMax")]
    max: String,
}

/// The installed radar for `map`, if there is one.
pub fn radar(dir: &Path, map: &str) -> Option<Radar> {
    let radars = dir.join(RADARS);
    let all: HashMap<String, MapData> =
        serde_json::from_slice(&std::fs::read(radars.join(RADAR_DATA)).ok()?).ok()?;
    let data = all.get(map)?;
    let image = radars.join(format!("{map}.png"));
    if !image.exists() {
        return None;
    }
    let lower_image = radars.join(format!("{map}_lower.png"));
    let lower = data
        .sections
        .get("lower")
        .and_then(|s| s.max.trim().parse::<f32>().ok())
        .filter(|_| lower_image.exists())
        .map(|split| (lower_image, split));
    Some(Radar { image, lower, pos_x: data.pos_x, pos_y: data.pos_y, scale: data.scale })
}

/// Unpack only `*.<extension>` files, flattened to their file names, so
/// nothing in the archive can write outside `dir`.
fn extract(zip_bytes: &[u8], dir: &Path, extension: &str) -> Result<usize> {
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
        if entry.is_dir() || Path::new(&name).extension().is_none_or(|e| e != extension) {
            continue;
        }
        let mut data = Vec::new();
        entry.read_to_end(&mut data)?;
        let target = dir.join(&name);
        let tmp = target.with_extension(format!("{extension}.part"));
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
        let count = extract(buf.get_ref(), &dir, "mesh")?;
        assert_eq!(count, 1);
        assert_eq!(std::fs::read(dir.join("de_mirage.mesh"))?, b"AWMH");
        assert!(!dir.join("README.txt").exists());
        assert!(!dir.parent().unwrap().join("escape.mesh").exists());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn radars_place_positions_and_know_their_lower_level() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-radars-test-{}", std::process::id()));
        let radars = dir.join(RADARS);
        std::fs::create_dir_all(&radars)?;
        std::fs::write(
            radars.join(RADAR_DATA),
            r#"{"de_nuke": {"pos_x": -3453.0, "pos_y": 2887.0, "scale": 7.0, "rotate": null,
                "verticalsections": {"default": {"AltitudeMax": "10000", "AltitudeMin": "-495"},
                                     "lower": {"AltitudeMax": "-495", "AltitudeMin": "-10000"}}},
                "de_mirage": {"pos_x": -3230.0, "pos_y": 1713.0, "scale": 5.0}}"#,
        )?;
        for name in ["de_nuke.png", "de_nuke_lower.png", "de_mirage.png"] {
            std::fs::write(radars.join(name), b"png")?;
        }
        let nuke = radar(&dir, "de_nuke").context("nuke radar")?;
        assert_eq!(nuke.lower.as_ref().map(|l| l.1), Some(-495.0));
        assert_eq!(nuke.to_image(-3453.0 + 70.0, 2887.0 - 700.0), (10.0, 100.0));
        assert!(radar(&dir, "de_mirage").context("mirage radar")?.lower.is_none());
        assert!(radar(&dir, "de_dust2").is_none());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
