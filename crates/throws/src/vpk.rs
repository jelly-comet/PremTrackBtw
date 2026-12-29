//! Reads files from the game's VPK archives, without changing them.

use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

const SIGNATURE: u32 = 0x55aa_1234;
/// The archive number of files stored in the directory file itself.
const HERE: u16 = 0x7fff;

struct Entry {
    checksum: u32,
    archive: u16,
    offset: u32,
    length: u32,
    preload: Vec<u8>,
}

/// A VPK archive's index.
pub struct Vpk {
    path: PathBuf,
    /// Where the data in the directory file starts.
    data: u64,
    files: HashMap<String, Entry>,
}

impl Vpk {
    pub fn open(path: &Path) -> Result<Self> {
        let mut file = File::open(path).with_context(|| format!("opening {}", path.display()))?;
        let mut head = [0u8; 28];
        file.read_exact(&mut head[..12])?;
        let word = |i: usize| u32::from_le_bytes([head[i], head[i + 1], head[i + 2], head[i + 3]]);
        ensure!(word(0) == SIGNATURE, "{} is no VPK archive", path.display());
        let (version, tree) = (word(4), word(8));
        let header = match version {
            1 => 12,
            2 => 28,
            v => bail!("{}: VPK version {v} isn't known", path.display()),
        };
        file.seek(SeekFrom::Start(header))?;
        let mut index = Vec::new();
        file.take(tree.into()).read_to_end(&mut index)?;
        ensure!(index.len() == tree as usize, "{} is cut short", path.display());
        let files = entries(&index).with_context(|| format!("reading the index of {}", path.display()))?;
        Ok(Self { path: path.to_owned(), data: header + u64::from(tree), files })
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.files.keys().map(String::as_str)
    }

    pub fn contains(&self, name: &str) -> bool {
        self.files.contains_key(name)
    }

    /// The archive's own checksum of a file.
    pub fn checksum(&self, name: &str) -> Option<u32> {
        self.files.get(name).map(|e| e.checksum)
    }

    pub fn read(&self, name: &str) -> Result<Vec<u8>> {
        let e = self.files.get(name).with_context(|| format!("{} has no {name}", self.path.display()))?;
        let (path, start) = if e.archive == HERE {
            (self.path.clone(), self.data)
        } else {
            let base = self.path.to_string_lossy();
            let base = base.strip_suffix("_dir.vpk").context("only an archive ending in _dir.vpk has parts")?;
            (PathBuf::from(format!("{base}_{:03}.vpk", e.archive)), 0)
        };
        let mut out = e.preload.clone();
        let mut file = File::open(&path).with_context(|| format!("opening {}", path.display()))?;
        file.seek(SeekFrom::Start(start + u64::from(e.offset)))?;
        file.take(e.length.into()).read_to_end(&mut out)?;
        ensure!(out.len() == e.preload.len() + e.length as usize, "{name} is cut short");
        Ok(out)
    }
}

fn entries(index: &[u8]) -> Result<HashMap<String, Entry>> {
    let mut at = 0;
    let text = |at: &mut usize| -> Result<String> {
        let rest = index.get(*at..).context("cut short")?;
        let end = rest.iter().position(|b| *b == 0).context("cut short")?;
        *at += end + 1;
        Ok(String::from_utf8_lossy(&rest[..end]).into_owned())
    };
    let mut files = HashMap::new();
    loop {
        let extension = text(&mut at)?;
        if extension.is_empty() {
            return Ok(files);
        }
        loop {
            let folder = text(&mut at)?;
            if folder.is_empty() {
                break;
            }
            loop {
                let name = text(&mut at)?;
                if name.is_empty() {
                    break;
                }
                let e = index.get(at..at + 18).context("cut short")?;
                let half = |i: usize| u16::from_le_bytes([e[i], e[i + 1]]);
                let word = |i: usize| u32::from_le_bytes([e[i], e[i + 1], e[i + 2], e[i + 3]]);
                at += 18;
                let preload = index.get(at..at + usize::from(half(4))).context("cut short")?.to_vec();
                at += preload.len();
                let full = if folder == " " { format!("{name}.{extension}") } else { format!("{folder}/{name}.{extension}") };
                files.insert(full, Entry { checksum: word(0), archive: half(6), offset: word(8), length: word(12), preload });
            }
        }
    }
}

/// The blocks of a compiled resource (`*_c`), by their four letters.
pub fn blocks(file: &[u8]) -> Result<Vec<(String, &[u8])>> {
    let word = |i: usize| -> Result<usize> {
        let b = file.get(i..i + 4).context("the resource is cut short")?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
    };
    let (table, count) = (8 + word(8)?, word(12)?);
    let mut out = Vec::new();
    for i in 0..count {
        let at = table + 12 * i;
        let (offset, size) = (word(at + 4)?, word(at + 8)?);
        let start = at + 4 + offset;
        let data = file.get(start..start + size).context("a block of the resource is cut short")?;
        out.push((String::from_utf8_lossy(&file[at..at + 4]).into_owned(), data));
    }
    Ok(out)
}
