//! Things found on this machine: the Steam folder, CS2's replays folder and
//! the logged-in Steam account.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};

/// Steam's own folder, with its settings and its first library.
#[cfg(not(windows))]
pub fn steam_dir() -> Option<PathBuf> {
    let home = PathBuf::from(std::env::var_os("HOME")?);
    [".local/share/Steam", ".steam/steam"]
        .iter()
        .map(|d| home.join(d))
        .find(|d| d.is_dir())
}

/// Steam's own folder, with its settings and its first library: where the
/// registry says it is, else where it is installed by default.
#[cfg(windows)]
pub fn steam_dir() -> Option<PathBuf> {
    use windows_registry::{CURRENT_USER, Key, LOCAL_MACHINE};
    let registered = |root: &Key, key: &str, value: &str| root.open(key).ok()?.get_string(value).ok().map(PathBuf::from);
    [
        registered(CURRENT_USER, r"Software\Valve\Steam", "SteamPath"),
        registered(LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Valve\Steam", "InstallPath"),
        std::env::var_os("ProgramFiles(x86)").map(|d| PathBuf::from(d).join("Steam")),
    ]
    .into_iter()
    .flatten()
    .find(|d| d.is_dir())
}

/// The `csgo` folder of the CS2 installed through Steam, or where it would be.
pub fn cs2_game_dir() -> Option<PathBuf> {
    Some(cs2_game_dir_in(&steam_dir()?))
}

/// The resolution (width and height) an account last played CS2 at on this
/// computer, from the video settings the game keeps for it.
pub fn cs2_resolution(steamid: u64) -> Option<[u32; 2]> {
    // Steam names the folder by the lower half of the SteamID64.
    let settings = format!("userdata/{}/730/local/cfg/cs2_video.txt", steamid as u32);
    resolution_in_vdf(&std::fs::read_to_string(steam_dir()?.join(settings)).ok()?)
}

fn resolution_in_vdf(text: &str) -> Option<[u32; 2]> {
    let setting = |name: &str| {
        let value = |line: &str| line.trim().strip_prefix(name)?.trim().trim_matches('"').parse().ok();
        // What no screen has would be another setting than it seems.
        text.lines().find_map(value).filter(|n| (400..=16_000).contains(n))
    };
    Some([setting("\"setting.defaultres\"")?, setting("\"setting.defaultresheight\"")?])
}

/// CS2's folder in the Steam library it is installed in, which can be on
/// another drive; in Steam's own folder if no library has it.
fn cs2_game_dir_in(steam: &Path) -> PathBuf {
    // 730 is CS2's app ID. A library it was moved away from can still have
    // its folder, but not this file.
    let has_cs2 = |library: &PathBuf| library.join("steamapps/appmanifest_730.acf").is_file();
    std::fs::read_to_string(steam.join("steamapps/libraryfolders.vdf"))
        .ok()
        .and_then(|text| libraries_in_vdf(&text).into_iter().find(has_cs2))
        .unwrap_or_else(|| steam.to_path_buf())
        .join("steamapps/common/Counter-Strike Global Offensive/game/csgo")
}

/// The library folders in Steam's `libraryfolders.vdf`, which writes a
/// backslash as two.
fn libraries_in_vdf(text: &str) -> Vec<PathBuf> {
    text.lines()
        .filter_map(|l| l.trim().strip_prefix("\"path\"")?.trim().strip_prefix('"')?.strip_suffix('"'))
        .map(|path| PathBuf::from(path.replace(r"\\", r"\")))
        .collect()
}

/// Whether the app runs in its Flatpak's sandbox, which hides the computer's
/// processes and programs.
fn in_flatpak() -> bool {
    cfg!(target_os = "linux") && Path::new("/.flatpak-info").exists()
}

/// A command run on the computer itself, outside the sandbox if there is one.
fn host_command(program: &str) -> std::process::Command {
    if !in_flatpak() {
        return std::process::Command::new(program);
    }
    let mut command = std::process::Command::new("flatpak-spawn");
    command.args(["--host", program]);
    command
}

/// Whether CS2 is running on this machine.
#[cfg(not(windows))]
pub fn cs2_running() -> bool {
    if in_flatpak() {
        // It fails on the processes of other users, and still lists the rest.
        let programs = host_command("sh").args(["-c", "readlink /proc/[0-9]*/exe"]).output();
        return programs.is_ok_and(|out| String::from_utf8_lossy(&out.stdout).lines().any(|exe| is_cs2(Path::new(exe))));
    }
    let Ok(procs) = std::fs::read_dir("/proc") else { return false };
    procs.filter_map(|p| p.ok()).any(|p| std::fs::read_link(p.path().join("exe")).is_ok_and(|exe| is_cs2(&exe)))
}

/// Whether `exe`, a running program, is CS2.
#[cfg(not(windows))]
fn is_cs2(exe: &Path) -> bool {
    exe.file_name().is_some_and(|n| n == "cs2") && exe.to_string_lossy().contains("Counter-Strike")
}

/// Whether CS2 is running on this machine.
#[cfg(windows)]
pub fn cs2_running() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
    };
    let is_cs2 = |process: &PROCESSENTRY32W| {
        let name = process.szExeFile.split(|c| *c == 0).next().unwrap_or_default();
        String::from_utf16_lossy(name).eq_ignore_ascii_case("cs2.exe")
    };
    let mut process = PROCESSENTRY32W { dwSize: size_of::<PROCESSENTRY32W>() as u32, ..Default::default() };
    // SAFETY: the snapshot is checked before use and closed once, and
    // `process` is a valid entry with its size set, as the calls require.
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snapshot == INVALID_HANDLE_VALUE {
            return false;
        }
        let mut found = Process32FirstW(snapshot, &mut process) != 0;
        while found && !is_cs2(&process) {
            found = Process32NextW(snapshot, &mut process) != 0;
        }
        CloseHandle(snapshot);
        found
    }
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

/// The folder this app keeps its things in, under `~/.local/share` (data)
/// and `~/.config` (settings).
pub const DIR_NAME: &str = "prem-track-btw";
/// [`DIR_NAME`] before the app was named PremTrackBtw.
const OLD_DIR_NAME: &str = "cs2-demo";

/// `~/.local/share/prem-track-btw`: the match database, demos, maps, models.
pub fn data_dir() -> Result<PathBuf> {
    Ok(dirs::data_dir().context("no data folder found")?.join(DIR_NAME))
}

/// `~/.config/prem-track-btw`: the settings.
pub fn config_dir() -> Result<PathBuf> {
    Ok(dirs::config_dir().context("no config folder found")?.join(DIR_NAME))
}

/// Moves the folders of the app's old name (`cs2-demo`) to [`DIR_NAME`],
/// once: only while the new ones don't exist yet. Saved matches and added
/// model files keep absolute paths, so those that pointed into the old
/// data folder are pointed at the new one.
pub fn move_old_folders() -> Result<()> {
    let (Some(data), Some(config)) = (dirs::data_dir(), dirs::config_dir()) else { return Ok(()) };
    move_old_folders_in(&data, &config)
}

fn move_old_folders_in(data: &Path, config: &Path) -> Result<()> {
    let (old_data, new_data) = (data.join(OLD_DIR_NAME), data.join(DIR_NAME));
    if old_data.is_dir() && !new_data.exists() {
        std::fs::rename(&old_data, &new_data)
            .with_context(|| format!("moving {} to {}", old_data.display(), new_data.display()))?;
        let db = new_data.join("matches.db");
        if db.exists() {
            cs2_store::Store::open(&db)?.move_demo_folder(&old_data, &new_data)?;
        }
    }
    let (old_config, new_config) = (config.join(OLD_DIR_NAME), config.join(DIR_NAME));
    if old_config.is_dir() && !new_config.exists() {
        std::fs::rename(&old_config, &new_config)
            .with_context(|| format!("moving {} to {}", old_config.display(), new_config.display()))?;
        let ai = new_config.join("ai.toml");
        if let Ok(text) = std::fs::read_to_string(&ai) {
            let (from, to) = (format!("{}/", old_data.display()), format!("{}/", new_data.display()));
            if text.contains(&from) {
                std::fs::write(&ai, text.replace(&from, &to)).with_context(|| format!("writing {}", ai.display()))?;
            }
        }
    }
    Ok(())
}

/// How much the files in `dir` take up, in bytes, at any depth; links
/// aren't followed. 0 for a folder that isn't there.
pub fn folder_size(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .filter_map(|e| e.ok())
        .map(|e| match e.metadata() {
            Ok(m) if m.is_dir() => folder_size(&e.path()),
            Ok(m) if m.is_file() => m.len(),
            _ => 0,
        })
        .sum()
}

/// Where `prem-track-btw fetch` saves demos.
pub fn fetched_demos_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("demos"))
}

/// What films of matches need and is downloaded once: the coach's voice and
/// the video encoder.
pub fn film_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("film"))
}

/// Where films of matches are saved: with your videos, or with the rest of the
/// app's data where there is no folder for those.
pub fn films_dir() -> Result<PathBuf> {
    match dirs::video_dir() {
        Some(videos) => Ok(videos.join("PremTrackBtw")),
        None => Ok(data_dir()?.join("films")),
    }
}

/// Where FACEIT demos were unpacked to while they could be imported, if the
/// folder is still there: nothing uses it any more, and it can be large.
pub fn leftover_faceit_demos() -> Option<PathBuf> {
    data_dir().ok().map(|dir| dir.join("faceit")).filter(|dir| dir.is_dir())
}

/// Files `prem-track-btw fetch` reads and writes.
pub fn fetch_paths() -> Result<cs2_fetch::Paths> {
    let data = data_dir()?;
    Ok(cs2_fetch::Paths {
        config: config_dir()?.join("fetch.toml"),
        state: data.join("fetch-state.json"),
        demos: fetched_demos_dir()?,
        login: cs2_fetch::gc::LoginFiles {
            token: data.join("steam-login.json"),
            guard: data.join("steam-guard.json"),
        },
        steam_inf: || cs2_game_dir().map(|d| d.join("steam.inf")).filter(|p| p.exists()),
    })
}

/// Where the match database lives by default.
pub fn default_db_path() -> Result<PathBuf> {
    Ok(data_dir().context("pass --db")?.join("matches.db"))
}

/// Coaching knowledge (`.md` and `.txt` files) the model reads with every
/// match it reviews in full.
pub fn knowledge_dir() -> Result<PathBuf> {
    Ok(data_dir()?.join("knowledge"))
}

/// Where models for `prem-track-btw review` live: the folder set in the AI
/// settings, else [`default_models_dir`]. Unreadable settings leave the default.
pub fn models_dir() -> Result<PathBuf> {
    crate::ai::Config::load().unwrap_or_default().models_dir()
}

/// The models folder unless another is set: `~/.local/share/prem-track-btw/models`.
pub fn default_models_dir() -> Result<PathBuf> {
    Ok(data_dir().context("pass --model")?.join("models"))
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
/// NVIDIA cards through `nvidia-smi`, others as [`system_gpus`] finds them.
pub fn gpu() -> Option<Gpu> {
    let mut found = Vec::new();
    let mut nvidia_smi = host_command("nvidia-smi");
    nvidia_smi.args(["--query-gpu=name,memory.total", "--format=csv,noheader,nounits"]);
    // Without this, the app would flash a console window.
    #[cfg(windows)]
    std::os::windows::process::CommandExt::creation_flags(
        &mut nvidia_smi,
        windows_sys::Win32::System::Threading::CREATE_NO_WINDOW,
    );
    if let Ok(out) = nvidia_smi.output()
        && out.status.success()
    {
        found.extend(nvidia_gpus(&String::from_utf8_lossy(&out.stdout)));
    }
    found.extend(system_gpus());
    found.into_iter().max_by_key(|g| g.memory)
}

/// AMD cards, from the kernel's sysfs.
#[cfg(not(windows))]
fn system_gpus() -> Vec<Gpu> {
    let Ok(cards) = std::fs::read_dir("/sys/class/drm") else { return Vec::new() };
    cards
        .filter_map(|card| {
            let device = card.ok()?.path().join("device");
            let memory = std::fs::read_to_string(device.join("mem_info_vram_total")).ok()?;
            let memory = memory.trim().parse().ok().filter(|m| *m > 0)?;
            let name = std::fs::read_to_string(device.join("product_name"))
                .ok()
                .map(|n| n.trim().to_string())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "AMD graphics card".into());
            Some(Gpu { name, memory })
        })
        .collect()
}

/// Cards of any make, from what their drivers put in the registry. It keeps
/// the entries of cards since taken out, so only those Windows lists as
/// present are read.
#[cfg(windows)]
fn system_gpus() -> Vec<Gpu> {
    let Ok(drivers) = windows_registry::LOCAL_MACHINE.open(r"SYSTEM\CurrentControlSet\Control\Class") else {
        return Vec::new();
    };
    present_display_drivers()
        .iter()
        .filter_map(|driver| {
            let driver = drivers.open(driver).ok()?;
            // The value without `qw` has 32 bits: too few for 4 GB or more.
            let memory = driver.get_u64("HardwareInformation.qwMemorySize").ok().filter(|m| *m > 0)?;
            let name = driver.get_string("DriverDesc").unwrap_or_else(|_| "Graphics card".into());
            Some(Gpu { name, memory })
        })
        .collect()
}

/// The registry keys of the drivers of the graphics cards in this machine,
/// below `Control\Class`: `{4d36e968-e325-11ce-bfc1-08002be10318}\0000`, say.
#[cfg(windows)]
fn present_display_drivers() -> Vec<String> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::{
        DIGCF_PRESENT, GUID_DEVCLASS_DISPLAY, SP_DEVINFO_DATA, SPDRP_DRIVER, SetupDiDestroyDeviceInfoList,
        SetupDiEnumDeviceInfo, SetupDiGetClassDevsW, SetupDiGetDeviceRegistryPropertyW,
    };
    use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
    let mut drivers = Vec::new();
    let mut device = SP_DEVINFO_DATA { cbSize: size_of::<SP_DEVINFO_DATA>() as u32, ..Default::default() };
    // SAFETY: the list is checked before use and freed once, `device` has its
    // size set, and `key` is passed with its size in bytes, as the calls require.
    unsafe {
        let devices =
            SetupDiGetClassDevsW(&GUID_DEVCLASS_DISPLAY, std::ptr::null(), std::ptr::null_mut(), DIGCF_PRESENT);
        if devices == INVALID_HANDLE_VALUE as isize {
            return drivers;
        }
        let mut index = 0;
        while SetupDiEnumDeviceInfo(devices, index, &mut device) != 0 {
            index += 1;
            let mut key = [0u16; 128];
            let read = SetupDiGetDeviceRegistryPropertyW(
                devices,
                &device,
                SPDRP_DRIVER,
                std::ptr::null_mut(),
                key.as_mut_ptr().cast(),
                size_of_val(&key) as u32,
                std::ptr::null_mut(),
            );
            if read != 0 {
                drivers.push(String::from_utf16_lossy(key.split(|c| *c == 0).next().unwrap_or_default()));
            }
        }
        SetupDiDestroyDeviceInfoList(devices);
    }
    drivers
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
pub fn local_steamid() -> Option<u64> {
    steamids_in_vdf(&login_users()?).ok()?.parse().ok()
}

/// Steam's list of the accounts it remembers on this machine.
fn login_users() -> Option<String> {
    std::fs::read_to_string(steam_dir()?.join("config/loginusers.vdf")).ok()
}

/// The Steam accounts remembered on this machine: SteamID64 and login name.
pub fn steam_accounts() -> Vec<(u64, String)> {
    login_users().map(|text| accounts_in_vdf(&text)).unwrap_or_default()
}

fn accounts_in_vdf(text: &str) -> Vec<(u64, String)> {
    users_in_vdf(text, "AccountName").map(|(id, name)| (id, name.to_string())).collect()
}

/// The SteamID64 that logged in to Steam last on this machine.
fn last_login_in_vdf(text: &str) -> Option<u64> {
    let logins = users_in_vdf(text, "Timestamp").filter_map(|(id, at)| Some((at.parse::<u64>().ok()?, id)));
    logins.max().map(|(_, id)| id)
}

/// Each account's SteamID64 and `field`, for those that have it. Steam has
/// written the fields' names in more than one case.
fn users_in_vdf<'a>(text: &'a str, field: &'a str) -> impl Iterator<Item = (u64, &'a str)> {
    let mut id = None;
    text.lines().filter_map(move |line| {
        let mut quoted = line.split('"').skip(1).step_by(2);
        let key = quoted.next()?;
        if is_steamid64(key) {
            id = key.parse().ok();
        }
        id.zip(quoted.next().filter(|_| key.eq_ignore_ascii_case(field)))
    })
}

/// Whose matches the app and the commands show: the SteamID64 in
/// `fetch.toml` (the one under Preferences → Steam), as Sync uses it, else
/// the account Sync is logged in with, else the one logged in to Steam on
/// this machine.
pub fn my_steamid() -> Option<u64> {
    let for_sync = || {
        let paths = fetch_paths().ok()?;
        let config = cs2_fetch::config::Config::read(&paths.config).ok()?;
        config.steam_id.or_else(|| login_steamid(&paths, &config))
    };
    for_sync().or_else(local_steamid)
}

/// The SteamID64 of the account Sync logs in with.
fn login_steamid(paths: &cs2_fetch::Paths, config: &cs2_fetch::config::Config) -> Option<u64> {
    let login = cs2_fetch::gc::saved_login(&paths.login)?;
    login.steam_id.filter(|_| login.account_name == config.account_name)
}

/// Whether Sync logs in with a second account, not the one played on: then
/// fetching can't drop a running game from its match. `mine` is [`my_steamid`].
pub fn login_is_second_account(mine: Option<u64>) -> bool {
    let login = || {
        let paths = fetch_paths().ok()?;
        login_steamid(&paths, &cs2_fetch::config::Config::read(&paths.config).ok()?)
    };
    let playing = login_users().and_then(|text| last_login_in_vdf(&text));
    is_second_account(login(), mine, playing)
}

/// Whether `login` is another account than `mine`, whose matches are shown,
/// and than `playing`, the one logged in to Steam here: it may be `mine` that
/// is someone else's. If Steam doesn't say who plays, it may be `login`.
fn is_second_account(login: Option<u64>, mine: Option<u64>, playing: Option<u64>) -> bool {
    login.is_some() && login != mine && playing.is_some() && login != playing
}

/// Have [`my_steamid`] give `steamid`, by writing it to `fetch.toml` as
/// Preferences → Steam does.
pub fn set_my_steamid(steamid: u64) -> Result<()> {
    let path = fetch_paths()?.config;
    let mut config = cs2_fetch::config::Config::read(&path)?;
    config.steam_id = Some(steamid);
    config.save(&path)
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

    #[cfg(not(windows))]
    #[test]
    fn cs2_is_known_by_its_program() {
        let linux = "/mnt/games/steamapps/common/Counter-Strike Global Offensive/game/bin/linuxsteamrt64/cs2";
        assert!(is_cs2(Path::new(linux)));
        assert!(!is_cs2(Path::new("/usr/bin/cs2")));
        assert!(!is_cs2(Path::new("/mnt/Counter-Strike Global Offensive/game/cs2.sh")));
    }

    #[test]
    fn folder_size_counts_files_at_any_depth() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-folder-size-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("inner"))?;
        std::fs::write(dir.join("a.dem"), [0; 300])?;
        std::fs::write(dir.join("inner/b.dem.info"), [0; 20])?;
        assert_eq!(folder_size(&dir), 320);
        assert_eq!(folder_size(&dir.join("missing")), 0);
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn reads_the_resolution_from_cs2_s_video_settings() {
        let settings = "\"video.cfg\"\n{\n\t\"Version\"\t\t\"16\"\n\t\"setting.defaultres\"\t\t\"1280\"\n\t\"setting.defaultresheight\"\t\t\"960\"\n\t\"setting.fullscreen\"\t\t\"1\"\n}\n";
        assert_eq!(resolution_in_vdf(settings), Some([1280, 960]));
        assert_eq!(resolution_in_vdf(&settings.replace("960", "0")), None);
        assert_eq!(resolution_in_vdf("\"video.cfg\"\n{\n}\n"), None);
    }

    #[test]
    fn reads_single_steamid_from_vdf() {
        let vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AutoLogin\"\t\t\"1\"\n\t}\n}\n";
        assert_eq!(steamids_in_vdf(vdf), Ok("76561198000000001".into()));
    }

    #[test]
    fn reads_the_accounts_from_vdf() {
        let vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AccountName\"\t\t\"me\"\n\t\t\"PersonaName\"\t\t\"Me!\"\n\t}\n\
                   \t\"76561198000000002\"\n\t{\n\t\t\"AccountName\"\t\t\"other\"\n\t}\n}\n";
        assert_eq!(accounts_in_vdf(vdf), [(76561198000000001, "me".into()), (76561198000000002, "other".into())]);
        assert_eq!(accounts_in_vdf(""), []);
    }

    #[test]
    fn the_account_playing_is_the_last_one_logged_in() {
        let vdf = "\"users\"\n{\n\t\"76561198000000001\"\n\t{\n\t\t\"AccountName\"\t\t\"me\"\n\t\t\"timestamp\"\t\t\"200\"\n\t}\n\
                   \t\"76561198000000002\"\n\t{\n\t\t\"Timestamp\"\t\t\"100\"\n\t}\n}\n";
        assert_eq!(last_login_in_vdf(vdf), Some(76561198000000001));
        assert_eq!(last_login_in_vdf(""), None);
    }

    #[test]
    fn only_a_second_account_can_log_in_during_a_game() {
        let (main, second, friend) = (Some(1), Some(2), Some(3));
        assert!(is_second_account(second, main, main));
        assert!(!is_second_account(second, main, None), "Steam doesn't say who plays here");
        assert!(!is_second_account(main, main, main));
        assert!(!is_second_account(main, friend, main), "a friend's matches, but the login is the account playing");
        assert!(!is_second_account(second, main, second), "playing on the second account");
        assert!(!is_second_account(None, main, main), "not logged in");
    }

    #[test]
    fn reads_the_libraries_from_vdf() {
        let vdf = "\"libraryfolders\"\n{\n\t\"0\"\n\t{\n\t\t\"path\"\t\t\"C:\\\\Program Files (x86)\\\\Steam\"\n\t\t\"label\"\t\t\"\"\n\t}\n\
                   \t\"1\"\n\t{\n\t\t\"path\"\t\t\"/mnt/games\"\n\t}\n}\n";
        assert_eq!(libraries_in_vdf(vdf), [PathBuf::from(r"C:\Program Files (x86)\Steam"), "/mnt/games".into()]);
        assert!(libraries_in_vdf("").is_empty());
    }

    #[test]
    fn finds_cs2_in_the_library_it_is_installed_in() -> Result<()> {
        let root = std::env::temp_dir().join(format!("prem-track-steam-{}", std::process::id()));
        let (steam, other) = (root.join("steam"), root.join("other"));
        let game = "steamapps/common/Counter-Strike Global Offensive/game/csgo";
        // Left behind in Steam's own folder when CS2 was moved.
        std::fs::create_dir_all(steam.join(game))?;
        std::fs::create_dir_all(other.join("steamapps"))?;
        assert_eq!(cs2_game_dir_in(&steam), steam.join(game));

        let path = |p: &Path| p.display().to_string().replace('\\', r"\\");
        let vdf = format!("\"path\"\t\t\"{}\"\n\"path\"\t\t\"{}\"\n", path(&steam), path(&other));
        std::fs::write(steam.join("steamapps/libraryfolders.vdf"), vdf)?;
        assert_eq!(cs2_game_dir_in(&steam), steam.join(game));
        std::fs::write(other.join("steamapps/appmanifest_730.acf"), "")?;
        assert_eq!(cs2_game_dir_in(&steam), other.join(game));
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn reads_nvidia_smi() {
        let gpus = nvidia_gpus("NVIDIA GeForce RTX 4080, 16376\nbroken line\n");
        assert_eq!(gpus, [Gpu { name: "NVIDIA GeForce RTX 4080".into(), memory: 16376 << 20 }]);
    }

    #[test]
    fn moves_old_folders_once() -> Result<()> {
        let root = std::env::temp_dir().join(format!("prem-track-move-{}", std::process::id()));
        let (data, config) = (root.join("share"), root.join("config"));
        let old_data = data.join(OLD_DIR_NAME);
        std::fs::create_dir_all(old_data.join("models"))?;
        std::fs::create_dir_all(config.join(OLD_DIR_NAME))?;
        let added = old_data.join("models/mine.gguf");
        std::fs::write(config.join(OLD_DIR_NAME).join("ai.toml"), format!("added = [\"{}\"]\n", added.display()))?;

        move_old_folders_in(&data, &config)?;
        assert!(!old_data.exists() && data.join(DIR_NAME).join("models").is_dir());
        let ai = std::fs::read_to_string(config.join(DIR_NAME).join("ai.toml"))?;
        assert_eq!(ai, format!("added = [\"{}\"]\n", data.join(DIR_NAME).join("models/mine.gguf").display()));

        // A folder of the old name made again later is left alone.
        std::fs::create_dir_all(&old_data)?;
        move_old_folders_in(&data, &config)?;
        assert!(old_data.is_dir());
        std::fs::remove_dir_all(&root)?;
        Ok(())
    }

    #[test]
    fn ambiguous_vdf_gives_no_steamid() {
        let vdf = "\"76561198000000001\"\n\"76561198000000002\"\n";
        assert!(steamids_in_vdf(vdf).is_err());
    }
}
