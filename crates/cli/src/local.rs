//! Things found on this machine: the Steam folder, CS2's replays folder and
//! the logged-in Steam account.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

pub fn steam_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    [".local/share/Steam", ".steam/steam"]
        .iter()
        .map(|d| home.join(d))
        .find(|d| d.is_dir())
}

fn cs2_game_dir() -> Option<PathBuf> {
    Some(steam_dir()?.join("steamapps/common/Counter-Strike Global Offensive/game/csgo"))
}

/// Whether CS2 is running on this machine.
pub fn cs2_running() -> bool {
    let Ok(procs) = std::fs::read_dir("/proc") else { return false };
    procs.filter_map(|p| p.ok()).any(|p| {
        std::fs::read_link(p.path().join("exe")).is_ok_and(|exe| {
            exe.file_name().is_some_and(|n| n == "cs2") && exe.to_string_lossy().contains("Counter-Strike")
        })
    })
}

/// CS2's replays folder, where demos downloaded in-game land.
pub fn replays_dir() -> Result<PathBuf> {
    Ok(cs2_game_dir()
        .context("no Steam folder found; pass a demo path")?
        .join("replays"))
}

/// The newest `.dem` in CS2's replays folder.
pub fn newest_local_demo() -> Result<PathBuf> {
    let dir = replays_dir()?;
    let newest = find_demos(std::slice::from_ref(&dir))?
        .into_iter()
        .max_by_key(|p| p.metadata().and_then(|m| m.modified()).ok());
    match newest {
        Some(p) => Ok(p),
        None => bail!("no demos in {}; pass a demo path", dir.display()),
    }
}

/// Every `.dem` file among `paths`, searching folders recursively, sorted.
pub fn find_demos(paths: &[PathBuf]) -> Result<Vec<PathBuf>> {
    fn walk(path: &Path, out: &mut Vec<PathBuf>) -> Result<()> {
        if path.is_dir() {
            for entry in std::fs::read_dir(path).with_context(|| format!("reading {}", path.display()))? {
                walk(&entry?.path(), out)?;
            }
        } else if path.extension().is_some_and(|x| x == "dem") {
            out.push(path.to_path_buf());
        }
        Ok(())
    }
    let mut out = Vec::new();
    for p in paths {
        if !p.exists() {
            bail!("{} does not exist", p.display());
        }
        walk(p, &mut out)?;
    }
    out.sort();
    out.dedup();
    Ok(out)
}

fn data_dir() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("no data folder found")?.join("cs2-demo"))
}

/// Where `cs2a fetch` saves demos.
pub fn fetched_demos_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("demos"))
}

/// Where FACEIT demos were unpacked to while they could be imported, if the
/// folder is still there: nothing uses it any more, and it can be large.
pub fn leftover_faceit_demos() -> Option<PathBuf> {
    data_dir().ok().map(|dir| dir.join("faceit")).filter(|dir| dir.is_dir())
}

/// Files `cs2a fetch` reads and writes.
pub fn fetch_paths() -> Result<cs2_fetch::Paths> {
    let data = data_dir()?;
    Ok(cs2_fetch::Paths {
        config: dirs::config_dir()
            .context("no config folder found")?
            .join("cs2-demo/fetch.toml"),
        state: data.join("fetch-state.json"),
        demos: fetched_demos_dir()?,
        login: cs2_fetch::gc::LoginFiles {
            token: data.join("steam-login.json"),
            guard: data.join("steam-guard.json"),
        },
        steam_inf: cs2_game_dir().map(|d| d.join("steam.inf")).filter(|p| p.exists()),
    })
}

/// Where the match database lives by default.
pub fn default_db_path() -> Result<PathBuf> {
    Ok(dirs::data_dir()
        .context("no data folder found; pass --db")?
        .join("cs2-demo/matches.db"))
}

/// Coaching knowledge (`.md` and `.txt` files) the model reads with every
/// match it reviews in full.
pub fn knowledge_dir() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("no data folder found")?.join("cs2-demo/knowledge"))
}

/// Where models for `cs2a review` live.
pub fn models_dir() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("no data folder found; pass --model")?.join("cs2-demo/models"))
}

/// A graphics card and its video memory, in bytes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Gpu {
    pub name: String,
    pub memory: u64,
}

impl Gpu {
    /// Its video memory in GB (2^30 bytes).
    pub fn gigabytes(&self) -> f64 {
        self.memory as f64 / (1u64 << 30) as f64
    }
}

/// The graphics card with the most video memory, if one can be found:
/// NVIDIA cards through `nvidia-smi`, AMD ones through the kernel's sysfs.
pub fn gpu() -> Option<Gpu> {
    let mut found = Vec::new();
    if let Ok(out) = std::process::Command::new("nvidia-smi")
        .args(["--query-gpu=name,memory.total", "--format=csv,noheader,nounits"])
        .output()
        && out.status.success()
    {
        found.extend(nvidia_gpus(&String::from_utf8_lossy(&out.stdout)));
    }
    if let Ok(cards) = std::fs::read_dir("/sys/class/drm") {
        for card in cards.filter_map(|c| c.ok()) {
            let device = card.path().join("device");
            let Some(memory) = std::fs::read_to_string(device.join("mem_info_vram_total"))
                .ok()
                .and_then(|m| m.trim().parse::<u64>().ok())
                .filter(|m| *m > 0)
            else {
                continue;
            };
            let name = std::fs::read_to_string(device.join("product_name"))
                .ok()
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "AMD graphics card".into());
            found.push(Gpu { name, memory });
        }
    }
    found.into_iter().max_by_key(|g| g.memory)
}

/// `nvidia-smi`'s CSV of names and memory in MiB.
fn nvidia_gpus(csv: &str) -> Vec<Gpu> {
    csv.lines()
        .filter_map(|line| {
            let (name, mib) = line.rsplit_once(',')?;
            Some(Gpu { name: name.trim().to_string(), memory: mib.trim().parse::<u64>().ok()? << 20 })
        })
        .collect()
}

/// Whether `text` looks like a SteamID64: 17 digits starting with 7656.
pub fn is_steamid64(text: &str) -> bool {
    text.len() == 17 && text.starts_with("7656") && text.bytes().all(|b| b.is_ascii_digit())
}

/// The SteamID64 logged in on this machine, if exactly one account is
/// remembered in `loginusers.vdf`.
pub fn local_steamid() -> Option<String> {
    let text = std::fs::read_to_string(steam_dir()?.join("config/loginusers.vdf")).ok()?;
    steamids_in_vdf(&text).ok()
}

fn steamids_in_vdf(text: &str) -> Result<String, ()> {
    let ids: Vec<&str> = text
        .lines()
        .map(|l| l.trim().trim_matches('"'))
        .filter(|l| is_steamid64(l))
        .collect();
    match ids.as_slice() {
        [one] => Ok(one.to_string()),
        _ => Err(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_single_steamid_from_vdf() {
        let vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AutoLogin\"\t\t\"1\"\n\t}\n}\n";
        assert_eq!(steamids_in_vdf(vdf), Ok("76561198000000001".into()));
    }

    #[test]
    fn reads_nvidia_smi() {
        let gpus = nvidia_gpus("NVIDIA GeForce RTX 4080, 16376\nbroken line\n");
        assert_eq!(gpus, [Gpu { name: "NVIDIA GeForce RTX 4080".into(), memory: 16376 << 20 }]);
    }

    #[test]
    fn ambiguous_vdf_gives_no_steamid() {
        let vdf = "\"76561198000000001\"\n\"76561198000000002\"\n";
        assert!(steamids_in_vdf(vdf).is_err());
    }
}
