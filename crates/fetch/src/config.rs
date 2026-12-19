//! `fetch.toml` (your keys, written by you) and the fetch state (which
//! share codes are done, written by the tool).

use std::fs::{self, OpenOptions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize};

use crate::sharecode::ShareCode;

const TEMPLATE: &str = r#"# cs2a fetch settings. Keep this file private: it holds keys to your account.

# Steam Web API key: https://steamcommunity.com/dev/apikey
steam_api_key = ""

# Match history authentication code (looks like ABCD-EFGHI-JKLM):
# https://help.steampowered.com/en/wizard/HelpWithGameIssue/?appid=730&issueid=128
auth_code = ""

# The share code of one recent match of yours (CSGO-xxxxx-xxxxx-xxxxx-xxxxx-xxxxx),
# from the same page as the auth code. Fetching starts from this match.
known_share_code = ""

# Steam login name used to ask CS2's Game Coordinator for download links.
# You type its password once when fetching; after that a login token is reused.
account_name = ""

# Your SteamID64. Leave commented out to use the account logged in on this machine.
# steam_id = 76561198000000000

# FACEIT Data API key, for `cs2a faceit` (skill levels of players in FACEIT demos).
# Create a server-side key at https://developers.faceit.com (App Studio -> API Keys).
# faceit_api_key = ""

# Leetify public API key, for `cs2a leetify sync` (https://leetify.com/app/developer).
# leetify_api_key = ""
"#;

#[derive(Debug, Deserialize)]
pub struct Config {
    pub steam_api_key: String,
    pub auth_code: String,
    pub known_share_code: String,
    pub account_name: String,
    pub steam_id: Option<u64>,
}

impl Config {
    /// Load the config, or create a template at `path` and explain what to fill in.
    pub fn load_or_create(path: &Path) -> Result<Config> {
        if !path.exists() {
            write_private(path, TEMPLATE.as_bytes())?;
            bail!(
                "created {}. Fill in your Steam Web API key, auth code, a recent share code and \
                 your Steam login name, then run `cs2a fetch` again.",
                path.display()
            );
        }
        warn_if_readable_by_others(path);
        let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        let config: Config =
            toml::from_str(&text).with_context(|| format!("reading {}", path.display()))?;
        let missing: Vec<&str> = [
            ("steam_api_key", &config.steam_api_key),
            ("auth_code", &config.auth_code),
            ("known_share_code", &config.known_share_code),
            ("account_name", &config.account_name),
        ]
        .into_iter()
        .filter(|(_, v)| v.trim().is_empty())
        .map(|(k, _)| k)
        .collect();
        if !missing.is_empty() {
            bail!("fill in {} in {}", missing.join(", "), path.display());
        }
        ShareCode::parse(&config.known_share_code).context("known_share_code in fetch.toml")?;
        Ok(config)
    }
}

#[derive(Deserialize)]
struct FaceitOnly {
    faceit_api_key: Option<String>,
}

#[derive(Deserialize)]
struct LeetifyOnly {
    leetify_api_key: Option<String>,
}

/// The Leetify API key: `LEETIFY_API_KEY` if set, else `leetify_api_key`
/// in the config file.
pub fn leetify_api_key(config_path: &Path) -> Result<Option<String>> {
    if let Some(key) = std::env::var("LEETIFY_API_KEY").ok().filter(|k| !k.trim().is_empty()) {
        return Ok(Some(key.trim().to_string()));
    }
    let text = match fs::read_to_string(config_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("reading {}", config_path.display())),
    };
    let config: LeetifyOnly =
        toml::from_str(&text).with_context(|| format!("reading {}", config_path.display()))?;
    Ok(config.leetify_api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()))
}

/// The FACEIT Data API key: `FACEIT_API_KEY` if set, else `faceit_api_key`
/// in the config file.
pub fn faceit_api_key(config_path: &Path) -> Result<Option<String>> {
    if let Some(key) = std::env::var("FACEIT_API_KEY").ok().filter(|k| !k.trim().is_empty()) {
        return Ok(Some(key.trim().to_string()));
    }
    let text = match fs::read_to_string(config_path) {
        Ok(t) => t,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e).with_context(|| format!("reading {}", config_path.display())),
    };
    warn_if_readable_by_others(config_path);
    let config: FaceitOnly =
        toml::from_str(&text).with_context(|| format!("reading {}", config_path.display()))?;
    Ok(config.faceit_api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty()))
}

/// Progress between runs.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    /// The newest share code already walked to.
    pub last_share_code: Option<String>,
    /// Matches found but not downloaded yet. Failed attempts are retried on
    /// later runs, up to [`MAX_ATTEMPTS`] times.
    pub pending: Vec<Pending>,
}

pub const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub share_code: String,
    pub attempts: u32,
}

impl State {
    /// Queue a share code unless it is already queued.
    pub fn enqueue(&mut self, share_code: &str) {
        if !self.pending.iter().any(|p| p.share_code == share_code) {
            self.pending.push(Pending { share_code: share_code.into(), attempts: 0 });
        }
    }
}

impl State {
    pub fn load(path: &Path) -> Result<State> {
        match fs::read_to_string(path) {
            Ok(text) => serde_json::from_str(&text).with_context(|| format!("reading {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(State::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("json.part");
        fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// Write a file only the current user can read.
pub fn write_private(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    }
    let tmp: PathBuf = path.with_extension("part");
    {
        let mut options = OpenOptions::new();
        options.write(true).create(true).truncate(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&tmp).with_context(|| format!("writing {}", tmp.display()))?;
        file.write_all(bytes)?;
    }
    fs::rename(&tmp, path)?;
    Ok(())
}

fn warn_if_readable_by_others(path: &Path) {
    #[cfg(unix)]
    if let Ok(meta) = fs::metadata(path)
        && meta.permissions().mode() & 0o077 != 0
    {
        eprintln!(
            "warning: {} can be read by other users; run `chmod 600 {}`",
            path.display(),
            path.display()
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("cs2-fetch-{}-{name}", std::process::id()))
    }

    #[test]
    fn missing_config_creates_a_private_template() {
        let path = temp("fetch.toml");
        let err = Config::load_or_create(&path).unwrap_err().to_string();
        assert!(err.contains("Fill in"), "{err}");
        #[cfg(unix)]
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);
        // The untouched template names every empty field.
        let err = Config::load_or_create(&path).unwrap_err().to_string();
        assert!(err.contains("steam_api_key, auth_code, known_share_code, account_name"), "{err}");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn complete_config_loads() {
        let path = temp("ok.toml");
        write_private(&path, br#"
            steam_api_key = "k"
            auth_code = "ABCD-EFGHI-JKLM"
            known_share_code = "CSGO-GADqf-jjyJ8-cSP2r-smZRo-TO2xK"
            account_name = "me"
            steam_id = 76561198000000001
        "#).unwrap();
        let c = Config::load_or_create(&path).unwrap();
        assert_eq!(c.steam_id, Some(76561198000000001));
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn faceit_key_is_optional_and_independent_of_steam_fields() {
        let path = temp("faceit.toml");
        write_private(&path, b"faceit_api_key = \" abc \"\n").unwrap();
        assert_eq!(faceit_api_key(&path).unwrap().as_deref(), Some("abc"));
        write_private(&path, b"steam_api_key = \"x\"\n# faceit_api_key = \"\"\n").unwrap();
        assert_eq!(faceit_api_key(&path).unwrap(), None);
        fs::remove_file(path).unwrap();
        assert_eq!(faceit_api_key(&temp("missing.toml")).unwrap(), None);
    }

    #[test]
    fn state_round_trips_and_defaults_when_missing() {
        let path = temp("state.json");
        assert!(State::load(&path).unwrap().last_share_code.is_none());
        let mut state = State { last_share_code: Some("CSGO-x".into()), pending: vec![] };
        state.enqueue("CSGO-y");
        state.enqueue("CSGO-y");
        state.save(&path).unwrap();
        let back = State::load(&path).unwrap();
        assert_eq!(back.pending, [Pending { share_code: "CSGO-y".into(), attempts: 0 }]);
        fs::remove_file(path).unwrap();
    }
}
