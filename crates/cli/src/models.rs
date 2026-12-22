//! Models for `prem-track-btw review`: the ones we know work, and downloading them.
//!
//! Each is pinned to one revision of its Hugging Face repository, so the
//! size and checksum here always describe the file that gets downloaded.

use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use cs2_coach::Depth;
use sha2::{Digest, Sha256};

const USER_AGENT: &str = "prem-track-btw";

pub struct Model {
    /// Short name used on the command line.
    pub name: &'static str,
    pub title: &'static str,
    pub note: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub size: u64,
    pub sha256: &'static str,
    /// The video memory it is suggested for, in GB: the model and a full
    /// review's context fit with room left for the desktop.
    pub video_memory: u64,
    /// The review it writes: a full one needs a model this strong. Model
    /// files of your own get the brief one unless you say otherwise.
    pub depth: Depth,
}

/// The models offered for download, best first.
pub static MODELS: &[Model] = &[
    Model {
        name: "gemma-12b",
        title: "Gemma 4 12B (4-bit)",
        note: "The best reviews; for graphics cards with 10 GB of video memory or more",
        file: "gemma-4-12B-it-qat-UD-Q4_K_XL.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-12B-it-qat-GGUF/resolve/\
              980b060c40a8539ac159e0501a3e0f66a6365af3/gemma-4-12B-it-qat-UD-Q4_K_XL.gguf",
        size: 6_716_356_800,
        sha256: "90fd44e29e0d7cffeb0fd00dc73cfdab9ed0b0e95306ecf7821ea634c940c370",
        video_memory: 10,
        depth: Depth::Full,
    },
    Model {
        name: "gemma-e4b",
        title: "Gemma 4 E4B (4-bit)",
        note: "A small model; for graphics cards with 6 to 9 GB of video memory",
        file: "gemma-4-E4B-it-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-E4B-it-GGUF/resolve/\
              bfc15c382204943c3a8fff0c750b94ae2364d7a3/gemma-4-E4B-it-Q4_K_M.gguf",
        size: 4_977_171_584,
        sha256: "85a896a047553e842f25297ee5b031d64ff30147d9c4af17b1e4b394cd1fab87",
        video_memory: 6,
        depth: Depth::Full,
    },
    Model {
        name: "gemma-e2b",
        title: "Gemma 4 E2B (4-bit)",
        note: "The smallest model; for graphics cards with less than 6 GB of video memory",
        file: "gemma-4-E2B-it-Q4_K_M.gguf",
        url: "https://huggingface.co/unsloth/gemma-4-E2B-it-GGUF/resolve/\
              0314792d7f1f7e229411f620751375812bb9faf2/gemma-4-E2B-it-Q4_K_M.gguf",
        size: 3_106_738_272,
        sha256: "740185b21d22ceb83a11c3aa62ad5842ef32c70f6096d756bbee85a1e4ec34b8",
        video_memory: 4,
        depth: Depth::Full,
    },
];

/// Models that were offered once. One that is still installed works as it
/// did (its name, its full reviews, the ones it wrote), but it is listed
/// with your own files and never suggested or downloaded.
static RETIRED: &[Model] = &[Model {
    name: "gemma-12b-q3",
    title: "Gemma 4 12B (3-bit)",
    note: "The same model, smaller; for graphics cards with 8 GB of video memory",
    file: "gemma-4-12b-it-UD-Q3_K_XL.gguf",
    url: "https://huggingface.co/unsloth/gemma-4-12b-it-GGUF/resolve/\
          fc034cfff751157913579611efad8462ac1be606/gemma-4-12b-it-UD-Q3_K_XL.gguf",
    size: 6_022_684_480,
    sha256: "30adc491834f9e57625331b5ae2a51d59a817458d6d9406eca4fd71ff88b9295",
    video_memory: 8,
    depth: Depth::Full,
}];

/// Every model we know, offered or retired.
fn known() -> impl Iterator<Item = &'static Model> {
    MODELS.iter().chain(RETIRED)
}

/// The model to suggest for `gpu`: the best one its video memory
/// fits. With less than any needs, or when there is no card, the smallest.
pub fn suggested(gpu: Option<&crate::local::Gpu>) -> &'static Model {
    let smallest = MODELS.iter().min_by_key(|m| m.video_memory).expect("known models");
    let Some(gpu) = gpu else { return smallest };
    // A card sold as 10 GB reports a little less.
    let gb = gpu.gigabytes().round() as u64;
    MODELS.iter().find(|m| m.video_memory <= gb).unwrap_or(smallest)
}

/// The offered model called `name`.
pub fn find(name: &str) -> Result<&'static Model> {
    MODELS.iter().find(|m| m.name.eq_ignore_ascii_case(name)).with_context(|| {
        let names: Vec<_> = MODELS.iter().map(|m| m.name).collect();
        format!("unknown model {name:?}: use {}", names.join(" or "))
    })
}

/// The known model saved as `file`, a file name without its folder.
pub fn by_file(file: &str) -> Option<&'static Model> {
    known().find(|m| m.file == file)
}

/// The review the model file at `path` writes: a known model's own, else the
/// one set for the file, else the brief one.
pub fn depth(path: &Path, config: &crate::ai::Config) -> Depth {
    match by_file(&path.file_name().unwrap_or_default().to_string_lossy()) {
        Some(known) => known.depth,
        None if config.custom(path).is_some_and(|m| m.full) => Depth::Full,
        None => Depth::Brief,
    }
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

/// Other model files in `dir`: ones you put there yourself, or whose model
/// is no longer offered. Model files
/// elsewhere are listed in the AI settings ([`crate::ai::Config::models`]).
pub fn others(dir: &Path) -> Vec<PathBuf> {
    let mut found: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| Some(e.ok()?.path())).collect())
        .unwrap_or_default();
    found.retain(|p| {
        let name = p.file_name().unwrap_or_default().to_string_lossy();
        // An mmproj file is a model's vision part, not a model.
        p.extension().is_some_and(|e| e == "gguf")
            && !name.starts_with("mmproj")
            && !MODELS.iter().any(|m| m.file == name)
    });
    found.sort();
    found
}

/// Model files of your own: the [`others`] in `dir`, then those added in the
/// settings, each once. Added files may be missing.
pub fn own(dir: &Path, config: &crate::ai::Config) -> Vec<PathBuf> {
    let mut files = others(dir);
    for custom in &config.models {
        if !files.contains(&custom.path) {
            files.push(custom.path.clone());
        }
    }
    files
}

/// The model `prem-track-btw review` uses when none is named and none is set as the
/// default: the best known model that is installed, else the only other
/// model file there is, in `dir` or added in the settings.
pub fn default_model(dir: &Path, config: &crate::ai::Config) -> Result<PathBuf> {
    // The better model is the one that needs more memory.
    if let Some(model) = known().filter(|m| m.installed(dir)).max_by_key(|m| m.video_memory) {
        return Ok(model.path(dir));
    }
    let mut files = own(dir, config);
    files.retain(|p| p.is_file());
    match files.as_slice() {
        [one] => Ok(one.clone()),
        [] => bail!("no model installed: run `prem-track-btw model pull`, or pass a .gguf file with --model"),
        many => bail!("{} model files; pick one with `prem-track-btw model default` or --model", many.len()),
    }
}

/// The model file for `--model`: a known model's name, or a path. A path
/// comes back absolute, as the settings keep added model files.
pub fn resolve(dir: &Path, model: &str) -> Result<PathBuf> {
    let Some(known) = known().find(|m| m.name.eq_ignore_ascii_case(model)) else {
        return Ok(std::path::absolute(model).unwrap_or_else(|_| PathBuf::from(model)));
    };
    if !known.installed(dir) {
        if find(known.name).is_err() {
            bail!("{} isn't installed, and is no longer offered: `prem-track-btw model list` shows the models that are", known.title);
        }
        bail!("{} isn't installed: run `prem-track-btw model pull {}`", known.title, known.name);
    }
    Ok(known.path(dir))
}

/// What [`test`] found.
pub struct Tested {
    /// Whether the model ran on the graphics card.
    pub gpu: bool,
    pub load_seconds: f64,
    pub answer_seconds: f64,
    /// The longest context the model was trained on, in tokens.
    pub trained_context: u32,
}

impl Tested {
    /// "loaded in 4.2 s on the graphics card, answered in 1.1 s"
    pub fn summary(&self) -> String {
        format!(
            "loaded in {:.1} s on the {}, answered in {:.1} s",
            self.load_seconds,
            if self.gpu { "graphics card" } else { "processor (slow)" },
            self.answer_seconds
        )
    }
}

/// Load the model file at `path` with this build's llama.cpp and have it
/// answer a tiny request, to show it works. Takes as long as loading it.
#[cfg(feature = "ai")]
pub fn test(path: &Path) -> Result<Tested> {
    use std::time::Instant;
    let started = Instant::now();
    let options = cs2_coach::Options { context: 4096, ..Default::default() };
    let coach = cs2_coach::Coach::load(path, options)?;
    let load_seconds = started.elapsed().as_secs_f64();
    let started = Instant::now();
    coach.smoke_test()?;
    Ok(Tested {
        gpu: coach.gpu(),
        load_seconds,
        answer_seconds: started.elapsed().as_secs_f64(),
        trained_context: coach.trained_context(),
    })
}

#[cfg(not(feature = "ai"))]
pub fn test(_: &Path) -> Result<Tested> {
    bail!("{}", crate::review::NO_LLAMA)
}

/// What [`pull`] is doing, in bytes done of the file's size.
pub enum Progress {
    Downloading(u64),
    Checking(u64),
}

/// Download `model` into `dir`, picking up where an earlier try stopped, and
/// check it against its checksum. Does nothing if it is already there.
/// Setting `cancel` stops it, keeping what was downloaded for the next try.
pub fn pull(
    dir: &Path,
    model: &Model,
    cancel: &std::sync::atomic::AtomicBool,
    mut progress: impl FnMut(Progress),
) -> Result<PathBuf> {
    use std::sync::atomic::Ordering;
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
            if cancel.load(Ordering::Relaxed) {
                file.sync_all()?;
                bail!("the download was stopped; it continues from here next time");
            }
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
        if cancel.load(Ordering::Relaxed) {
            bail!("the download was stopped before its checksum was checked");
        }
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

/// The model files in `dir` that go along when the models folder moves:
/// every `.gguf` file, mmproj files and unfinished downloads included.
/// Returns them with their sizes.
pub fn files_to_move(dir: &Path) -> Vec<(PathBuf, u64)> {
    let mut found: Vec<(PathBuf, u64)> = std::fs::read_dir(dir)
        .map(|d| {
            d.filter_map(|e| {
                let e = e.ok()?;
                let name = e.file_name().to_string_lossy().into_owned();
                let meta = e.metadata().ok().filter(|m| m.is_file())?;
                (name.ends_with(".gguf") || name.ends_with(".gguf.part")).then(|| (e.path(), meta.len()))
            })
            .collect()
        })
        .unwrap_or_default();
    found.sort();
    found
}

/// What [`move_files`] did.
#[derive(Debug, Default, PartialEq)]
pub struct Moved {
    /// The files moved: where each was, and where it is now.
    pub moved: Vec<(PathBuf, PathBuf)>,
    /// The files left where they were: one of the same name was there already.
    pub left: Vec<PathBuf>,
}

/// Move the model files in `from` ([`files_to_move`]) to `to`, which is
/// created if need be. A file of the same name already in `to` is left
/// where it is. Should one fail to move, those already moved are moved
/// back.
pub fn move_files(from: &Path, to: &Path) -> Result<Moved> {
    std::fs::create_dir_all(to).with_context(|| format!("creating {}", to.display()))?;
    let mut done = Moved::default();
    for (source, _) in files_to_move(from) {
        let Some(name) = source.file_name() else { continue };
        let target = to.join(name);
        if target.exists() {
            done.left.push(source);
            continue;
        }
        if let Err(e) = move_file(&source, &target) {
            move_back(&done.moved);
            return Err(e);
        }
        done.moved.push((source, target));
    }
    Ok(done)
}

/// Undo [`move_files`]: put the `moved` files back where they were, as far
/// as that works.
pub fn move_back(moved: &[(PathBuf, PathBuf)]) {
    for (source, target) in moved.iter().rev() {
        let _ = move_file(target, source);
    }
}

/// Rename `from` to `to`, or copy it and delete it when they are on
/// different file systems.
fn move_file(from: &Path, to: &Path) -> Result<()> {
    if std::fs::rename(from, to).is_ok() {
        return Ok(());
    }
    let copied = std::fs::copy(from, to).and_then(|_| std::fs::remove_file(from));
    if let Err(e) = copied {
        let _ = std::fs::remove_file(to);
        return Err(e).with_context(|| format!("moving {} to {}", from.display(), to.display()));
    }
    Ok(())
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

    /// Settings with `paths` added as model files.
    fn added(paths: &[&Path]) -> crate::ai::Config {
        let mut config = crate::ai::Config::default();
        for path in paths {
            config.add_model(path.to_path_buf(), false);
        }
        config
    }

    #[test]
    fn default_prefers_the_best_installed_model() -> Result<()> {
        let dir = temp_dir("default");
        let none = added(&[]);
        assert!(default_model(&dir, &none).is_err(), "nothing installed");

        std::fs::write(dir.join("mine.gguf"), b"x")?;
        std::fs::write(dir.join("mmproj-mine.gguf"), b"x")?;
        assert_eq!(default_model(&dir, &none)?, dir.join("mine.gguf"), "the only model, ignoring mmproj");
        let elsewhere = temp_dir("default-elsewhere").join("theirs.gguf");
        std::fs::write(&elsewhere, b"x")?;
        assert!(default_model(&dir, &added(&[&elsewhere])).is_err(), "two to pick from");
        assert!(default_model(&dir, &added(&[&dir.join("mine.gguf")])).is_ok(), "the same file counts once");

        fake(&dir, &MODELS[1]);
        assert_eq!(default_model(&dir, &added(&[&elsewhere]))?, MODELS[1].path(&dir), "a known model beats an unknown one");
        fake(&dir, &MODELS[0]);
        assert_eq!(default_model(&dir, &none)?, MODELS[0].path(&dir));

        // A cut-off file under the final name doesn't count.
        File::create(MODELS[0].path(&dir))?.set_len(10)?;
        assert_eq!(default_model(&dir, &none)?, MODELS[1].path(&dir));
        std::fs::remove_dir_all(elsewhere.parent().unwrap())?;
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
    fn a_retired_model_still_works_where_it_is_installed() -> Result<()> {
        let dir = temp_dir("retired");
        let (retired, none) = (&RETIRED[0], added(&[]));
        assert!(resolve(&dir, retired.name).is_err_and(|e| e.to_string().contains("no longer offered")));
        assert!(find(retired.name).is_err(), "not offered");

        fake(&dir, retired);
        fake(&dir, &MODELS[1]);
        std::fs::write(dir.join("mine.gguf"), b"x")?;
        assert_eq!(resolve(&dir, retired.name)?, retired.path(&dir));
        assert_eq!(default_model(&dir, &none)?, retired.path(&dir), "better than the small one");
        assert_eq!(others(&dir), [retired.path(&dir), dir.join("mine.gguf")], "listed with your own files");
        assert_eq!(depth(&retired.path(&dir), &none), Depth::Full);

        fake(&dir, &MODELS[0]);
        assert_eq!(default_model(&dir, &none)?, MODELS[0].path(&dir));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn suggests_the_best_model_the_card_fits() {
        const GB: u64 = 1 << 30;
        let card = |memory| suggested(Some(&crate::local::Gpu { name: "card".into(), memory })).name;
        assert_eq!(card(16 * GB), "gemma-12b");
        assert_eq!(card(10 * GB - (200 << 20)), "gemma-12b", "a 10 GB card reports a little less");
        assert_eq!(card(8 * GB), "gemma-e4b");
        assert_eq!(card(6 * GB), "gemma-e4b");
        assert_eq!(card(4 * GB), "gemma-e2b");
        assert_eq!(card(2 * GB), "gemma-e2b", "nothing fits: the smallest");
        assert_eq!(suggested(None).name, "gemma-e2b");
    }

    #[test]
    fn registry_is_well_formed() {
        for m in known() {
            assert_eq!(m.sha256.len(), 64, "{}", m.name);
            assert!(m.url.ends_with(m.file), "{}", m.name);
            assert!(!m.url.contains(' '), "{}: line continuation left a space in the URL", m.name);
        }
    }

    #[test]
    fn moves_model_files_and_leaves_the_rest() -> Result<()> {
        let (from, to) = (temp_dir("move-from"), temp_dir("move-to").join("models"));
        std::fs::write(from.join("mine.gguf"), b"model")?;
        std::fs::write(from.join("mmproj-mine.gguf"), b"vision")?;
        std::fs::write(from.join("big.gguf.part"), b"half")?;
        std::fs::write(from.join("notes.txt"), b"not a model")?;
        let sizes: Vec<u64> = files_to_move(&from).into_iter().map(|(_, size)| size).collect();
        assert_eq!(sizes, [4, 5, 6], "sorted by name, the text file left out");

        std::fs::create_dir_all(&to)?;
        std::fs::write(to.join("mine.gguf"), b"already here")?;
        let done = move_files(&from, &to)?;
        assert_eq!(done.moved.len(), 2);
        assert_eq!(done.left, [from.join("mine.gguf")], "the file already there isn't moved over");
        assert_eq!(std::fs::read(to.join("mine.gguf"))?, b"already here");
        assert!(from.join("mine.gguf").exists() && from.join("notes.txt").exists());
        assert_eq!(std::fs::read(to.join("big.gguf.part"))?, b"half");
        assert!(!from.join("big.gguf.part").exists() && !from.join("mmproj-mine.gguf").exists());
        move_back(&done.moved);
        assert!(from.join("big.gguf.part").exists() && !to.join("big.gguf.part").exists());
        std::fs::remove_dir_all(from)?;
        std::fs::remove_dir_all(to.parent().unwrap())?;
        Ok(())
    }
}
