//! Map data from awpy's data releases (github.com/pnxenopoulos/awpy-data):
//! collision meshes for line-of-sight checks, and radar images with the
//! numbers that place game positions on them, for 2D replays.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use anyhow::{Context, Result, bail};
use serde::Deserialize;

const LATEST_RELEASE: &str = "https://api.github.com/repos/pnxenopoulos/awpy-data/releases/latest";
const ASSET: &str = "geometry.zip";
const RADAR_IMAGES: &str = "images.zip";
const RADAR_DATA: &str = "map_data.json";
const USER_AGENT: &str = "prem-track-btw";
const MAX_DOWNLOAD_BYTES: u64 = 512 * 1024 * 1024;
/// How long one request may take: a sync waits for it.
const TIMEOUT: Duration = Duration::from_secs(60);
/// The end of a zip archive read first, for its index: larger than any here.
const INDEX_BYTES: u64 = 64 * 1024;
/// How much of an archive's file is read at a time.
const CHUNK_BYTES: u64 = 4 * 1024 * 1024;
/// How long a sync leaves the map data alone after checking it.
const CHECK_EVERY: Duration = Duration::from_secs(24 * 60 * 60);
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

fn get(url: &str) -> ureq::RequestBuilder<ureq::typestate::WithoutBody> {
    // One for all requests, so the parts of an archive share a connection.
    static AGENT: LazyLock<ureq::Agent> =
        LazyLock::new(|| ureq::Agent::config_builder().timeout_global(Some(TIMEOUT)).user_agent(USER_AGENT).build().into());
    AGENT.get(url)
}

/// Whether `error` is of a request that got no answer at all, as without a
/// network, rather than one the server refused or cut short.
pub fn unreachable(error: &anyhow::Error) -> bool {
    use ureq::Error::{ConnectionFailed, HostNotFound, Io, Timeout};
    error
        .chain()
        .filter_map(|e| e.downcast_ref::<ureq::Error>())
        .any(|e| matches!(e, Io(_) | HostNotFound | ConnectionFailed | Timeout(_)))
}

impl Release {
    fn latest() -> Result<Self> {
        Ok(get(LATEST_RELEASE)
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
        Ok(get(&self.browser_download_url)
            .call()
            .with_context(|| format!("downloading {}", self.browser_download_url))?
            .body_mut()
            .with_config()
            .limit(MAX_DOWNLOAD_BYTES)
            .read_to_vec()?)
    }

    /// The asset as a file to read parts of, without downloading the rest.
    fn open(&self) -> Remote<impl Fn(u64, u64) -> Result<Vec<u8>>> {
        let url = self.browser_download_url.clone();
        Remote::new(self.size, move |start, end| {
            let mut response = get(&url)
                .header("Range", format!("bytes={start}-{}", end - 1))
                .call()
                .with_context(|| format!("downloading {url}"))?;
            if response.status() != 206 {
                bail!("downloading {url}: the server sent all of it instead of a part");
            }
            Ok(response.body_mut().with_config().limit(end - start).read_to_vec()?)
        })
    }
}

/// A file somewhere else, read in chunks through `fetch(start, end)`.
struct Remote<F> {
    size: u64,
    at: u64,
    /// The chunk read last, and where it starts.
    start: u64,
    chunk: Vec<u8>,
    fetch: F,
}

impl<F: Fn(u64, u64) -> Result<Vec<u8>>> Remote<F> {
    fn new(size: u64, fetch: F) -> Self {
        Remote { size, at: 0, start: 0, chunk: Vec::new(), fetch }
    }
}

impl<F: Fn(u64, u64) -> Result<Vec<u8>>> Read for Remote<F> {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        if self.at >= self.size || buf.is_empty() {
            return Ok(0);
        }
        if self.at < self.start || self.at >= self.start + self.chunk.len() as u64 {
            let index = self.size.saturating_sub(INDEX_BYTES);
            let (start, end) =
                if self.at >= index { (index, self.size) } else { (self.at, (self.at + CHUNK_BYTES).min(self.size)) };
            let chunk = (self.fetch)(start, end).map_err(std::io::Error::other)?;
            if chunk.len() as u64 != end - start {
                return Err(std::io::Error::other("the download was cut short"));
            }
            (self.start, self.chunk) = (start, chunk);
        }
        let chunk = &self.chunk[(self.at - self.start) as usize..];
        let n = chunk.len().min(buf.len());
        buf[..n].copy_from_slice(&chunk[..n]);
        self.at += n as u64;
        Ok(n)
    }
}

impl<F> Seek for Remote<F> {
    fn seek(&mut self, to: SeekFrom) -> std::io::Result<u64> {
        let at = match to {
            SeekFrom::Start(n) => Some(n),
            SeekFrom::End(n) => self.size.checked_add_signed(n),
            SeekFrom::Current(n) => self.at.checked_add_signed(n),
        };
        self.at = at.ok_or(std::io::ErrorKind::InvalidInput)?;
        Ok(self.at)
    }
}

/// Where map meshes are kept by default.
pub fn default_dir() -> Result<PathBuf> {
    Ok(crate::local::data_dir().context("pass --maps")?.join("maps"))
}

/// The awpy-data release the meshes in `dir` came from.
pub fn installed_release(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join(RELEASE_FILE))
        .ok()
        .map(|s| s.trim().to_string())
}

/// Bring the meshes and radars in `dir` up to the latest release. There is
/// one for about every CS2 update, few of which touch a map: only the files
/// that differ are downloaded. `force` compares them even when this release
/// is the one installed. `adding` is called with a map just before its first
/// mesh is there, and `progress` with how many of the files to download are
/// done. Returns the maps something was downloaded for (`de_mirage`), in
/// order.
pub fn update(
    dir: &Path,
    force: bool,
    adding: impl FnMut(&str) -> Result<()>,
    progress: impl Fn(usize, usize),
) -> Result<Vec<String>> {
    let release = Release::latest()?;
    let current = |dir: &Path| !force && installed_release(dir).as_deref() == Some(release.tag_name.as_str());
    let mut maps = Vec::new();
    if !current(dir) {
        maps = download_changed(release.asset(ASSET)?.open(), dir, "mesh", adding, &progress)?;
        std::fs::write(dir.join(RELEASE_FILE), &release.tag_name)?;
    }
    if !current(&dir.join(RADARS)) {
        let radars = install_radars(&release, dir, &progress)?;
        maps.extend(radars.iter().map(|m| m.strip_suffix("_lower").unwrap_or(m).to_string()));
    }
    // Both written again, for their dates: see `checked_lately`.
    for dir in [dir, &dir.join(RADARS)] {
        std::fs::write(dir.join(RELEASE_FILE), &release.tag_name)?;
    }
    maps.sort_unstable();
    maps.dedup();
    Ok(maps)
}

/// Whether an [`update`] of `dir` went through within the last day. A sync
/// doesn't ask again that soon: GitHub answers 60 such questions an hour
/// from one address, which may be shared, and map data changes far less
/// often. One that failed half way doesn't count.
pub fn checked_lately(dir: &Path) -> bool {
    let lately = |dir: &Path| {
        let checked = std::fs::metadata(dir.join(RELEASE_FILE)).and_then(|m| m.modified());
        checked.is_ok_and(|at| at.elapsed().is_ok_and(|age| age < CHECK_EVERY))
    };
    lately(dir) && lately(&dir.join(RADARS))
}

/// Download the radar images into `dir` if there are none yet, for 2D replays.
pub fn ensure_radars(dir: &Path) -> Result<()> {
    if installed_release(&dir.join(RADARS)).is_none() {
        install_radars(&Release::latest()?, dir, |_, _| ())?;
    }
    Ok(())
}

fn install_radars(release: &Release, dir: &Path, progress: impl Fn(usize, usize)) -> Result<Vec<String>> {
    let radars = dir.join(RADARS);
    let files = download_changed(release.asset(RADAR_IMAGES)?.open(), &radars, "png", |_| Ok(()), progress)?;
    let data = release.asset(RADAR_DATA)?.download()?;
    serde_json::from_slice::<HashMap<String, MapData>>(&data).with_context(|| format!("reading {RADAR_DATA}"))?;
    replace(&radars.join(RADAR_DATA), &data)?;
    std::fs::write(radars.join(RELEASE_FILE), &release.tag_name)?;
    Ok(files)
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
    /// The height between the levels of a map that has two.
    pub fn split(&self) -> Option<f64> {
        self.lower.as_ref().map(|(_, split)| f64::from(*split))
    }

    /// Pixel position on the radar image of a game position.
    pub fn to_image(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.pos_x) / self.scale, (self.pos_y - y) / self.scale)
    }

    /// The game position under a pixel of the radar image.
    pub fn to_game(&self, x: f32, y: f32) -> (f32, f32) {
        (self.pos_x + x * self.scale, self.pos_y - y * self.scale)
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

/// Unpack the `*.<extension>` files that `dir` doesn't have as they are in
/// the zip archive, going by the checksums in its index. Flattened to their
/// file names, so nothing in the archive can write outside `dir`. Files of
/// maps that are gone from the archive stay: old matches use them. `adding`
/// is called with the name of a file `dir` doesn't have yet, before it does.
/// Returns the names of the files written; names go without the extension.
fn download_changed(
    zip: impl Read + Seek,
    dir: &Path,
    extension: &str,
    mut adding: impl FnMut(&str) -> Result<()>,
    progress: impl Fn(usize, usize),
) -> Result<Vec<String>> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let mut archive = zip::ZipArchive::new(zip).context("reading zip")?;
    let (mut found, mut wanted) = (0, Vec::new());
    for i in 0..archive.len() {
        // From the index: nothing of the file itself is read.
        let entry = archive.by_index_data(i)?;
        let Some(name) = entry.enclosed_name().and_then(|p| Some(p.file_name()?.to_str()?.to_owned())) else { continue };
        if entry.is_dir() || Path::new(&name).extension().is_none_or(|e| e != extension) {
            continue;
        }
        found += 1;
        if entry.size() > MAX_DOWNLOAD_BYTES {
            bail!("{name} is too large");
        }
        let target = dir.join(&name);
        if !target.exists() || checksum(&target)? != entry.crc32() {
            wanted.push((i, target));
        }
    }
    if found == 0 {
        bail!("the archive has no .{extension} files");
    }
    let mut written = Vec::new();
    let total = wanted.len();
    for (done, (i, target)) in wanted.into_iter().enumerate() {
        progress(done, total);
        let mut data = Vec::new();
        archive.by_index(i)?.read_to_end(&mut data)?;
        let name = target.file_stem().unwrap_or_default().to_string_lossy().into_owned();
        if !target.exists() {
            adding(&name)?;
        }
        replace(&target, &data)?;
        written.push(name);
    }
    Ok(written)
}

/// Write `path` in one go: whoever reads it gets the old file or the new one.
fn replace(path: &Path, data: &[u8]) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".part");
    std::fs::write(&tmp, data).with_context(|| format!("writing {}", path.display()))?;
    std::fs::rename(&tmp, path).with_context(|| format!("writing {}", path.display()))
}

/// A file's CRC-32, as zip archives have it.
fn checksum(path: &Path) -> Result<u32> {
    let mut file = std::fs::File::open(path).with_context(|| format!("reading {}", path.display()))?;
    let (mut hasher, mut buf) = (crc32fast::Hasher::new(), vec![0; 1 << 20]);
    loop {
        match file.read(&mut buf)? {
            0 => return Ok(hasher.finalize()),
            n => hasher.update(&buf[..n]),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::io::{Cursor, Write};

    fn zip(files: &[(&str, &[u8])]) -> Result<Vec<u8>> {
        let mut buf = Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut buf);
        for (name, data) in files {
            w.start_file(*name, zip::write::SimpleFileOptions::default())?;
            w.write_all(data)?;
        }
        w.finish()?;
        Ok(buf.into_inner())
    }

    #[test]
    fn no_answer_is_told_from_a_refusal() {
        let asked = |e: ureq::Error| anyhow::Error::from(e).context("asking GitHub");
        assert!(unreachable(&asked(ureq::Error::HostNotFound)));
        assert!(unreachable(&asked(ureq::Error::ConnectionFailed)));
        assert!(!unreachable(&asked(ureq::Error::StatusCode(403))));
        assert!(!unreachable(&anyhow::anyhow!("the archive has no .mesh files")));
    }

    #[test]
    fn a_check_counts_for_a_day_once_both_parts_went_through() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-maps-checked-{}", std::process::id()));
        let radars = dir.join(RADARS);
        std::fs::create_dir_all(&radars)?;
        assert!(!checked_lately(&dir), "never");
        std::fs::write(dir.join(RELEASE_FILE), "v1")?;
        assert!(!checked_lately(&dir), "the radars failed");
        std::fs::write(radars.join(RELEASE_FILE), "v1")?;
        assert!(checked_lately(&dir));
        let long_ago = std::time::SystemTime::now() - CHECK_EVERY - Duration::from_secs(60);
        std::fs::File::options().write(true).open(dir.join(RELEASE_FILE))?.set_modified(long_ago)?;
        assert!(!checked_lately(&dir), "over a day ago");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn extracts_only_mesh_files_flattened() -> Result<()> {
        let archive = zip(&[("geometry/de_mirage.mesh", b"AWMH"), ("README.txt", b"hi"), ("../escape.mesh", b"bad")])?;
        let dir = std::env::temp_dir().join(format!("cs2-maps-test-{}", std::process::id()));
        let files = download_changed(Cursor::new(archive), &dir, "mesh", |_| Ok(()), |_, _| ())?;
        assert_eq!(files, ["de_mirage"]);
        assert_eq!(std::fs::read(dir.join("de_mirage.mesh"))?, b"AWMH");
        assert!(!dir.join("README.txt").exists());
        assert!(!dir.parent().unwrap().join("escape.mesh").exists());
        assert!(download_changed(Cursor::new(zip(&[("a.txt", b"hi")])?), &dir, "mesh", |_| Ok(()), |_, _| ()).is_err());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn downloads_only_the_maps_that_changed() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-maps-changed-{}", std::process::id()));
        // Doesn't compress, and is larger than what is read for the index.
        let noise = |seed: u32| -> Vec<u8> {
            let mut x = seed;
            let step = |_| {
                x = x.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                (x >> 24) as u8
            };
            (0..5 << 20).map(step).collect()
        };
        let (cache, nuke, reworked, train) = (noise(1), noise(2), noise(3), noise(4));
        // The files written, those of them that weren't there, and how much was read.
        let run = |files: &[(&str, &[u8])]| -> Result<(Vec<String>, Vec<String>, u64)> {
            let archive = zip(files)?;
            let read = RefCell::new(0);
            let remote = Remote::new(archive.len() as u64, |start, end| {
                *read.borrow_mut() += end - start;
                Ok(archive[start as usize..end as usize].to_vec())
            });
            let mut told = Vec::new();
            let adding = |map: &str| {
                assert!(!dir.join(format!("{map}.mesh")).exists(), "told before it is there");
                told.push(map.to_string());
                Ok(())
            };
            let written = download_changed(remote, &dir, "mesh", adding, |_, _| ())?;
            Ok((written, told, read.into_inner()))
        };
        let (written, added, _) = run(&[("de_cache.mesh", &cache), ("de_nuke.mesh", &nuke)])?;
        assert_eq!(written, ["de_cache", "de_nuke"]);
        assert_eq!(added, written);
        assert_eq!(std::fs::read(dir.join("de_nuke.mesh"))?, nuke);

        let (written, _, read) = run(&[("de_cache.mesh", &cache), ("de_nuke.mesh", &nuke)])?;
        assert!(written.is_empty());
        assert_eq!(read, INDEX_BYTES, "only the index");

        // Cache is gone, Nuke is another one, and Train is new.
        let (written, added, _) = run(&[("de_nuke.mesh", &reworked), ("de_train.mesh", &train)])?;
        assert_eq!(written, ["de_nuke", "de_train"]);
        assert_eq!(added, ["de_train"]);
        assert_eq!(std::fs::read(dir.join("de_nuke.mesh"))?, reworked);
        assert_eq!(std::fs::read(dir.join("de_train.mesh"))?, train);
        assert_eq!(std::fs::read(dir.join("de_cache.mesh"))?, cache, "old matches still use it");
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
