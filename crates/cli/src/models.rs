//! Models for `cs2a review`: the ones we know work, and downloading them.
//!
//! Each is pinned to one revision of its Hugging Face repository, so the
//! size and checksum here always describe the file that gets downloaded.

use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cs2_coach::Depth;
use sha2::{Digest, Sha256};

const USER_AGENT: &str = "cs2-demo-analyzer";

pub struct Model {
    /// Short name used on the command line.
    pub name: &'static str,
    pub title: &'static str,
    pub note: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// The review it writes: a full one, like Claude's, needs a model this
    /// strong. Model files of your own get the brief one.
    pub depth: Depth,
}

/// Known models, best first: the first one installed is the default.
pub static MODELS: &[Model] = &[
    Model {
        name: "gemma-12b",
        title: "Gemma 4 12B (4-bit)",
        note: "Best reviews, as full as Claude's; about 8 GB of video memory, 25 s a review on an RTX 4080",
        file: "gemma-4-12B-it-qat-UD-Q4_K_XL.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-12B-it-qat-GGUF/resolve/\
              980b060c40a8539ac159e0501a3e0f66a6365af3/gemma-4-12B-it-qat-UD-Q4_K_XL.gguf",
        size: 6_716_356_800,
        sha256: "90fd44e29e0d7cffeb0fd00dc73cfdab9ed0b0e95306ecf7821ea634c940c370",
        depth: Depth::Full,
    },
    Model {
        name: "nemotron-4b",
        title: "Nemotron 3.5 Bolt E4B (4-bit)",
        note: "Smaller and faster, but its reviews are brief and mostly repeat the numbers",
        file: "NVIDIA-Nemotron-3.5-Bolt-E4B-UD-Q4_K_XL.gguf",
        url: "https://huggingface.co/unsloth/NVIDIA-Nemotron-3.5-Bolt-E4B-GGUF/resolve/\
              b738967d6da3441a7d1c71fcec15e49e32e16ecd/NVIDIA-Nemotron-3.5-Bolt-E4B-UD-Q4_K_XL.gguf",
        size: 5_060_482_240,
        sha256: "84ff34f5834b929043f5ae74799e8d562d4056998f6a5923ceb44831e8ad84d6",
        depth: Depth::Brief,
    },
];

pub fn find(name: &str) -> Result<&'static Model> {
    MODELS.iter().find(|m| m.name.eq_ignore_ascii_case(name)).with_context(|| {
        let names: Vec<_> = MODELS.iter().map(|m| m.name).collect();
        format!("unknown model {name:?}: use {}", names.join(" or "))
    })
}

/// The known model saved as `file`, a file name without its folder.
pub fn by_file(file: &str) -> Option<&'static Model> {
    MODELS.iter().find(|m| m.file == file)
}

impl Model {
    pub fn path(&self, dir: &Path) -> PathBuf {
        dir.join(self.file)
    }

    /// Whether the whole file is in `dir`. A download in progress lives in a
    /// `.part` file, so a file with this name has already been checked.
    pub fn installed(&self, dir: &Path) -> bool {
        std::fs::metadata(self.path(dir)).is_ok_and(|m| m.len() == self.size)
    }

    fn part(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.part", self.file))
    }
}

/// Other model files in `dir`: ones you put there yourself.
pub fn others(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| Some(e.ok()?.path())).collect())
        .unwrap_or_default();
    found.retain(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        // An mmproj file is a model's vision part, not a model.
        p.extension().is_some_and(|e| e == "gguf")
            && !name.starts_with("mmproj")
            && by_file(&name).is_none()
    });
    found.sort();
    found
}

/// The model `cs2a review` uses when none is named: the best known model
/// that is installed, else the only other model file in `dir`.
pub fn default_model(dir: &Path) -> Result<PathBuf> {
    if let Some(model) = MODELS.iter().find(|m| m.installed(dir)) {
        return Ok(model.path(dir));
    }
    match others(dir).as_slice() {
        [one] => Ok(one.clone()),
        [] => bail!("no model installed: run `cs2a model pull`, or pass a .gguf file with --model"),
        many => bail!("{} models in {}; pick one with --model or CS2A_MODEL", many.len(), dir.display()),
    }
}

/// The model file for `--model`: a known model's name, or a path.
pub fn resolve(dir: &Path, model: &str) -> Result<PathBuf> {
    let Ok(known) = find(model) else {
        return Ok(PathBuf::from(model));
    };
    if !known.installed(dir) {
        bail!("{} isn't installed: run `cs2a model pull {}`", known.title, known.name);
    }
    Ok(known.path(dir))
}

/// What [`pull`] is doing, in bytes done of the file's size.
pub enum Progress {
    Downloading(u64),
    Checking(u64),
}

/// Download `model` into `dir`, picking up where an earlier try stopped, and
/// check it against its checksum. Does nothing if it is already there.
pub fn pull(dir: &Path, model: &Model, mut progress: impl FnMut(Progress)) -> Result<PathBuf> {
    let (target, part) = (model.path(dir), model.part(dir));
    if model.installed(dir) {
        return Ok(target);
    }
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;

    let mut have = std::fs::metadata(&part).map_or(0, |m| m.len());
    if have > model.size {
        have = 0;
    }
    if have < model.size {
        let mut request = ureq::get(model.url).header("User-Agent", USER_AGENT);
        if have > 0 {
            request = request.header("Range", format!("bytes={have}-"));
        }
        let mut response = request.call().with_context(|| format!("downloading {}", model.url))?;
        // 206 continues from `have`; a plain 200 means the server sent the whole file again.
        if response.status().as_u16() != 206 {
            have = 0;
        }
        File::options().create(true).truncate(false).write(true).open(&part)?.set_len(have)?;
        let mut file = File::options().append(true).open(&part)?;
        let mut body = response.body_mut().with_config().limit(model.size - have).reader();
        let mut buffer = vec![0u8; 1 << 20];
        loop {
            let n = body.read(&mut buffer).context("the download broke off; run it again to continue")?;
            if n == 0 {
                break;
            }
            file.write_all(&buffer[..n])?;
            have += n as u64;
            progress(Progress::Downloading(have));
        }
        file.sync_all()?;
        if have != model.size {
            bail!("the download stopped at {have} of {} bytes; run it again to continue", model.size);
        }
    }

    let mut hasher = Sha256::new();
    let mut reader = BufReader::with_capacity(1 << 20, File::open(&part)?);
    let mut buffer = vec![0u8; 1 << 20];
    let mut checked = 0;
    loop {
        let n = reader.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
        checked += n as u64;
        progress(Progress::Checking(checked));
    }
    let sha256: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if sha256 != model.sha256 {
        std::fs::remove_file(&part)?;
        bail!("the downloaded file is damaged (wrong checksum) and was deleted; run it again");
    }
    std::fs::rename(&part, &target)?;
    Ok(target)
}

/// Delete `model` and any unfinished download of it. Returns the bytes freed.
pub fn remove(dir: &Path, model: &Model) -> Result<u64> {
    let mut freed = 0;
    for path in [model.path(dir), model.part(dir)] {
        if let Ok(meta) = std::fs::metadata(&path) {
            std::fs::remove_file(&path).with_context(|| format!("deleting {}", path.display()))?;
            freed += meta.len();
        }
    }
    Ok(freed)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("cs2-models-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A file of the right length without writing gigabytes.
    fn fake(dir: &Path, model: &Model) {
        File::create(model.path(dir)).unwrap().set_len(model.size).unwrap();
    }

    #[test]
    fn default_prefers_the_best_installed_model() -> Result<()> {
        let dir = temp_dir("default");
        assert!(default_model(&dir).is_err(), "nothing installed");

        std::fs::write(dir.join("mine.gguf"), b"x")?;
        std::fs::write(dir.join("mmproj-mine.gguf"), b"x")?;
        assert_eq!(default_model(&dir)?, dir.join("mine.gguf"), "the only model, ignoring mmproj");

        fake(&dir, &MODELS[1]);
        assert_eq!(default_model(&dir)?, MODELS[1].path(&dir), "a known model beats an unknown one");
        fake(&dir, &MODELS[0]);
        assert_eq!(default_model(&dir)?, MODELS[0].path(&dir));

        // A cut-off file under the final name doesn't count.
        File::create(MODELS[0].path(&dir))?.set_len(10)?;
        assert_eq!(default_model(&dir)?, MODELS[1].path(&dir));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn resolves_names_and_paths() -> Result<()> {
        let dir = temp_dir("resolve");
        assert_eq!(resolve(&dir, "/tmp/some.gguf")?, PathBuf::from("/tmp/some.gguf"));
        assert!(resolve(&dir, "gemma-12b").is_err(), "known but not installed");
        fake(&dir, &MODELS[0]);
        assert_eq!(resolve(&dir, "Gemma-12B")?, MODELS[0].path(&dir));
        assert_eq!(remove(&dir, &MODELS[0])?, MODELS[0].size);
        assert!(!MODELS[0].installed(&dir));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn registry_is_well_formed() {
        for m in MODELS {
            assert_eq!(m.sha256.len(), 64, "{}", m.name);
            assert!(m.url.ends_with(m.file), "{}", m.name);
            assert!(!m.url.contains(' '), "{}: line continuation left a space in the URL", m.name);
        }
    }
}
