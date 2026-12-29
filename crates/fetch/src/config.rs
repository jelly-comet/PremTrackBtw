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

const TEMPLATE: &str = r#"# prem-track-btw fetch settings. Keep this file private: it holds keys to your account.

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

# Your SteamID64. Leave commented out to use the account you log in with. Set it
# to log in with a second account: the codes above are then this account's.
# steam_id = 76561198000000000

"#;

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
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
                 your Steam login name (or do it in the app's Preferences), then fetch again.",
                path.display()
            );
        }
        let config = Self::read(path)?;
        let missing = config.missing();
        if !missing.is_empty() {
            bail!("fill in {} in {} (or in the app's Preferences)", missing.join(", "), path.display());
        }
        ShareCode::parse(&config.known_share_code).context("known_share_code in fetch.toml")?;
        Ok(config)
    }

    /// The config as it is, filled in or not; empty if there is no file yet.
    pub fn read(path: &Path) -> Result<Config> {
        if !path.exists() {
            return Ok(Config::default());
        }
        warn_if_readable_by_others(path);
        let text = fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
        toml::from_str(&text).with_context(|| format!("reading {}", path.display()))
    }

    /// The text settings by their names in fetch.toml: the Web API's three,
    /// then the login's.
    fn fields(&self) -> [(&'static str, &String); 4] {
        [
            ("steam_api_key", &self.steam_api_key),
            ("auth_code", &self.auth_code),
            ("known_share_code", &self.known_share_code),
            ("account_name", &self.account_name),
        ]
    }

    /// The settings fetching needs that are still empty.
    pub fn missing(&self) -> Vec<&'static str> {
        empty(&self.fields())
    }

    /// The settings the Steam Web API needs that are still empty.
    pub fn missing_for_web_api(&self) -> Vec<&'static str> {
        empty(&self.fields()[..3])
    }

    /// Write the config to `path`, readable only by you, with the template's
    /// explanations around the values.
    pub fn save(&self, path: &Path) -> Result<()> {
        let quote = |s: &str| toml::Value::String(s.trim().to_string()).to_string();
        let mut text = TEMPLATE.to_string();
        for (key, value) in self.fields() {
            text = text.replace(&format!("{key} = \"\""), &format!("{key} = {}", quote(value)));
        }
        if let Some(id) = self.steam_id {
            text = text.replace("# steam_id = 76561198000000000", &format!("steam_id = {id}"));
        }
        write_private(path, text.as_bytes())
    }
}

fn empty(fields: &[(&'static str, &String)]) -> Vec<&'static str> {
    fields.iter().filter(|(_, v)| v.trim().is_empty()).map(|(k, _)| *k).collect()
}

/// Progress between runs.
#[derive(Debug, Default, Serialize, Deserialize)]
pub struct State {
    /// The SteamID64 of the account all this is about; `None` if an earlier
    /// version wrote it. See [`State::for_account`].
    #[serde(default)]
    pub steam_id: Option<u64>,
    /// The newest share code already walked to.
    pub last_share_code: Option<String>,
    /// Matches found but not downloaded yet. Failed attempts are retried on
    /// later runs, up to [`MAX_ATTEMPTS`] times.
    pub pending: Vec<Pending>,
    /// Whether a first run got your recent matches.
    #[serde(default)]
    pub recent: Recent,
}

/// Where a first run is with the recent matches the Game Coordinator lists.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Recent {
    #[default]
    NotAsked,
    /// Wanted, but not listed yet: the next run asks, whatever is saved by
    /// then. `tries` have failed.
    Owed { tries: u32 },
    /// Listed and queued, or given up.
    Done,
}

pub const MAX_ATTEMPTS: u32 = 3;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pending {
    pub share_code: String,
    pub attempts: u32,
}

impl State {
    /// This progress if it is `steam_id`'s, else a new start: Steam accepts
    /// share codes from the account's own matches only. The new account's
    /// recent matches are owed even if the other's are saved. Progress that
    /// doesn't say whose it is counts as this account's.
    pub fn for_account(self, steam_id: u64) -> State {
        if self.steam_id.is_none_or(|id| id == steam_id) {
            return State { steam_id: Some(steam_id), ..self };
        }
        State { steam_id: Some(steam_id), recent: Recent::Owed { tries: 0 }, ..State::default() }
    }

    /// Queue a share code unless it is already queued.
    pub fn enqueue(&mut self, share_code: &str) {
        if !self.pending.iter().any(|p| p.share_code == share_code) {
            self.pending.push(Pending { share_code: share_code.into(), attempts: 0 });
        }
    }

    /// Whether to ask for the recent matches, and if so, note that they are
    /// owed until [`State::recent_asked`]. `none_known`: no fetched match is
    /// saved. Without `saves` that stays so, and they are asked for only once.
    pub fn owe_recent(&mut self, none_known: bool, saves: bool) -> bool {
        let start = match self.recent {
            Recent::Owed { .. } => return true,
            Recent::NotAsked => none_known,
            Recent::Done => none_known && saves,
        };
        if start {
            self.recent = Recent::Owed { tries: 0 };
        }
        start
    }

    /// The recent matches were asked for. Without the list they stay owed,
    /// for up to [`MAX_ATTEMPTS`] tries; one while the Game Coordinator
    /// answers nothing at all doesn't count.
    pub fn recent_asked(&mut self, listed: bool, gc_answers: bool) {
        self.recent = match self.recent {
            Recent::Owed { tries } if !listed && !gc_answers => Recent::Owed { tries },
            Recent::Owed { tries } if !listed && tries + 1 < MAX_ATTEMPTS => Recent::Owed { tries: tries + 1 },
            _ => Recent::Done,
        };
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
    fn saved_config_reads_back_and_keeps_the_explanations() {
        let path = temp("saved.toml");
        assert_eq!(Config::read(&path).unwrap(), Config::default(), "no file yet");
        let config = Config {
            steam_api_key: "k\"ey".into(),
            auth_code: " ABCD-EFGHI-JKLM ".into(),
            known_share_code: "CSGO-GADqf-jjyJ8-cSP2r-smZRo-TO2xK".into(),
            account_name: "me".into(),
            steam_id: Some(76561198000000001),
        };
        config.save(&path).unwrap();
        let back = Config::load_or_create(&path).unwrap();
        assert_eq!(back, Config { auth_code: "ABCD-EFGHI-JKLM".into(), ..config.clone() }, "trimmed");
        assert!(fs::read_to_string(&path).unwrap().contains("steamcommunity.com/dev/apikey"));
        #[cfg(unix)]
        assert_eq!(fs::metadata(&path).unwrap().permissions().mode() & 0o777, 0o600);

        Config { steam_id: None, account_name: String::new(), ..config }.save(&path).unwrap();
        let back = Config::read(&path).unwrap();
        assert_eq!((back.steam_id, back.missing()), (None, vec!["account_name"]));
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
    fn state_round_trips_and_defaults_when_missing() {
        let path = temp("state.json");
        assert!(State::load(&path).unwrap().last_share_code.is_none());
        let mut state = State { last_share_code: Some("CSGO-x".into()), recent: Recent::Owed { tries: 1 }, ..Default::default() };
        state.enqueue("CSGO-y");
        state.enqueue("CSGO-y");
        state.save(&path).unwrap();
        let back = State::load(&path).unwrap();
        assert_eq!(back.pending, [Pending { share_code: "CSGO-y".into(), attempts: 0 }]);
        assert_eq!(back.recent, Recent::Owed { tries: 1 });
        fs::write(&path, r#"{"last_share_code":null,"pending":[]}"#).unwrap();
        assert_eq!(State::load(&path).unwrap().recent, Recent::NotAsked, "written by an earlier version");
        fs::remove_file(path).unwrap();
    }

    #[test]
    fn another_account_starts_over() {
        let mut state = State { last_share_code: Some("CSGO-x".into()), recent: Recent::Done, ..Default::default() };
        state.enqueue("CSGO-y");
        let mine = state.for_account(1);
        assert_eq!((mine.steam_id, mine.last_share_code.as_deref(), mine.pending.len()), (Some(1), Some("CSGO-x"), 1), "an earlier version's");
        let mine = mine.for_account(1);
        assert_eq!((mine.last_share_code.as_deref(), mine.recent), (Some("CSGO-x"), Recent::Done));
        let mut other = mine.for_account(2);
        assert_eq!((other.steam_id, &other.last_share_code, other.pending.len()), (Some(2), &None, 0));
        assert!(other.owe_recent(false, true), "though the first account's matches are saved");
    }

    #[test]
    fn recent_matches_stay_owed_until_listed() {
        let mut state = State::default();
        assert!(!state.owe_recent(false, true), "matches are saved already");
        assert!(state.owe_recent(true, true));
        state.recent_asked(false, true);
        assert!(state.owe_recent(false, true), "still owed once another match is saved");
        state.recent_asked(false, false);
        assert_eq!(state.recent, Recent::Owed { tries: 1 }, "an outage doesn't count");
        state.recent_asked(true, true);
        assert!(!state.owe_recent(false, true));
        assert!(state.owe_recent(true, true), "a new database");
        for _ in 0..MAX_ATTEMPTS {
            state.recent_asked(false, true);
        }
        assert_eq!(state.recent, Recent::Done, "given up");
    }

    #[test]
    fn recent_matches_are_asked_for_once_when_nothing_is_saved() {
        let mut state = State::default();
        assert!(state.owe_recent(true, false));
        state.recent_asked(true, true);
        assert!(!state.owe_recent(true, false));
    }
}
