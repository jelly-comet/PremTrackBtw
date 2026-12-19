//! What the app remembers between runs, in ~/.config/cs2-demo/app.json.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// SteamID64 of the player shown.
    pub player: Option<u64>,
    pub tab: String,
    pub width: i32,
    pub height: i32,
    /// Skills: group id (lobbies, L1…L10, Elo band) and window size.
    pub skills_group: String,
    pub skills_last: usize,
    /// Compare: lobbies, levels, elo or player.
    pub compare_mode: String,
    pub compare_vs: Option<u64>,
    pub compare_last: usize,
    /// Trends: label of the reference line, if any.
    pub trend_reference: Option<String>,
    /// AI review: the model picked (as `cs2a review --model` takes it), or
    /// `None` for the default.
    pub review_model: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            player: None,
            tab: "overview".into(),
            width: 1180,
            height: 820,
            skills_group: "lobbies".into(),
            skills_last: 10,
            compare_mode: "lobbies".into(),
            compare_vs: None,
            compare_last: 10,
            trend_reference: None,
            review_model: None,
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(dirs::config_dir()?.join("cs2-demo/app.json"))
}

impl Settings {
    pub fn load() -> Self {
        path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) {
        let Some(path) = path() else { return };
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(json) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path, json);
        }
    }
}
