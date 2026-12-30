//! The voice's files: which ones, and downloading them once.
//!
//! Each is pinned to one revision of its Hugging Face repository, so the
//! size and checksum here always describe the file that gets downloaded.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, bail};
use sha2::{Digest, Sha256};

const USER_AGENT: &str = "prem-track-btw";
/// How long one file may take.
const TIMEOUT: Duration = Duration::from_secs(30 * 60);

struct File {
    name: &'static str,
    url: &'static str,
    size: u64,
    sha256: &'static str,
}

macro_rules! model {
    ($file:literal) => {
        concat!("https://huggingface.co/gradium/phonon-31m-en/resolve/a924866d9e6e2ad91fc3c797d3ef28587f021026/", $file)
    };
}

macro_rules! voice {
    ($file:literal) => {
        concat!("https://huggingface.co/gradium/phonon-voices/resolve/48cc4f312168a83651a71485b58640f09ad4bc36/voices/", $file)
    };
}

pub(super) const CONFIG: &str = "config.json";
pub(super) const TOKENIZER: &str = "tokenizer.json";
pub(super) const WEIGHTS: &str = "model.q8.gguf";

/// Phonon 31m English and the coaches' voices, by Gradium: Apache-2.0, all
/// of it.
static FILES: &[File] = &[
    File {
        name: CONFIG,
        url: model!("config.json"),
        size: 4_634,
        sha256: "b5d0f88353638370d94035b7d73d7d6577c0554d78f8d7ecfd40490aae39ae85",
    },
    File {
        name: TOKENIZER,
        url: model!("tokenizer.json"),
        size: 277_967,
        sha256: "691a00068fa7b989f2f3e5ae5daa2d1a5bb319f2d5360deafcfb19a8bb6e7936",
    },
    File {
        name: WEIGHTS,
        url: model!("model.q8.gguf"),
        size: 64_512_352,
        sha256: "a7d9aad2cd6dc66473f24a08bc6d2939030ef4d751ef82349361fbef3272dbae",
    },
    File {
        name: "russell.safetensors",
        url: voice!("_6Aslh2DxfmnRLmP.safetensors"),
        size: 256_136,
        sha256: "beae9e4030efce0a935fcb0f807dc0784d598bcaa87ad4aacb047436b1eaa411",
    },
    File {
        name: "harper.safetensors",
        url: voice!("4SZHfMpw-p46Ywgs.safetensors"),
        size: 256_136,
        sha256: "6b3da6e2d796a20c51af892c482bd6509fb88267a221aff83c870843dee2a123",
    },
    File {
        name: "alfie.safetensors",
        url: voice!("X6NceqF285Gr04gb.safetensors"),
        size: 256_136,
        sha256: "4de75497fff3030168e8aa6dca23ffeb332b1bc8c25d0bf3507ceadac953ae9c",
    },
];

impl File {
    fn path(&self, dir: &Path) -> PathBuf {
        dir.join(self.name)
    }

    /// Whether the whole file is in `dir`. It only gets its name once its
    /// checksum was right.
    fn installed(&self, dir: &Path) -> bool {
        std::fs::metadata(self.path(dir)).is_ok_and(|m| m.len() == self.size)
    }

    /// Download it, telling `progress` of each piece's size.
    fn download(&self, dir: &Path, mut progress: impl FnMut(u64)) -> Result<()> {
        let mut response = ureq::get(self.url)
            .config()
            .timeout_global(Some(TIMEOUT))
            .build()
            .header("User-Agent", USER_AGENT)
            .call()
            .with_context(|| format!("downloading {}", self.url))?;
        // One byte more than it should have, to notice a file too long.
        let mut body = response.body_mut().with_config().limit(self.size + 1).reader();
        let (mut data, mut buffer) = (Vec::with_capacity(self.size as usize), vec![0; 1 << 18]);
        loop {
            match body.read(&mut buffer).context("the voice's download broke off; run it again")? {
                0 => break,
                n => {
                    data.extend_from_slice(&buffer[..n]);
                    progress(n as u64);
                }
            }
        }
        self.save(dir, &data)
    }

    /// Keep `data` as this file if it is what was asked for.
    fn save(&self, dir: &Path, data: &[u8]) -> Result<()> {
        let sha256: String = Sha256::digest(data).iter().map(|b| format!("{b:02x}")).collect();
        if sha256 != self.sha256 {
            bail!("the voice's {} came damaged (wrong checksum); run it again", self.name);
        }
        let part = dir.join(format!("{}.part", self.name));
        std::fs::write(&part, data).with_context(|| format!("writing {}", part.display()))?;
        std::fs::rename(&part, self.path(dir)).with_context(|| format!("writing {}", self.path(dir).display()))
    }
}

/// Whether everything the voice needs is in `dir`.
pub fn installed(dir: &Path) -> bool {
    FILES.iter().all(|f| f.installed(dir))
}

/// Download what `dir` lacks of the voice (66 MB in all) and check it.
/// `progress` is told the bytes done and the bytes to do.
pub fn fetch(dir: &Path, mut progress: impl FnMut(u64, u64)) -> Result<()> {
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    let missing: Vec<&File> = FILES.iter().filter(|f| !f.installed(dir)).collect();
    let (mut done, total) = (0, missing.iter().map(|f| f.size).sum());
    for file in missing {
        file.download(dir, |n| {
            done += n;
            progress(done, total);
        })?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_damaged_file_is_refused_and_never_looks_installed() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-voice-files-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        let file = File {
            name: "abc.bin",
            url: "",
            size: 3,
            sha256: "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
        };
        assert!(file.save(&dir, b"abd").is_err());
        assert!(!file.installed(&dir));
        file.save(&dir, b"abc")?;
        assert!(file.installed(&dir));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn every_file_is_pinned_to_a_revision() {
        for file in FILES {
            let revision = file.url.split("/resolve/").nth(1).and_then(|r| r.split('/').next()).unwrap_or_default();
            assert_eq!(revision.len(), 40, "{}", file.url);
            assert_eq!(file.sha256.len(), 64, "{}", file.name);
        }
    }
}
