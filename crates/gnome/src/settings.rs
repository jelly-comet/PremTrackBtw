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
    /// Skills: how many recent matches to rank.
    pub skills_last: usize,
    /// Compare: lobbies or player.
    pub compare_mode: String,
    pub compare_vs: Option<u64>,
    pub compare_last: usize,
    /// Maps: the map picked.
    pub maps_map: Option<String>,
    /// AI review: the model picked (as `cs2a review --model` takes it), or
    /// `None` for the default.
    pub review_model: Option<String>,
    /// The note about leftover FACEIT demos has been shown.
    pub told_about_faceit_demos: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            player: None,
            tab: "overview".into(),
            width: 1180,
            height: 820,
            skills_last: 10,
            compare_mode: "lobbies".into(),
            compare_vs: None,
            compare_last: 10,
            maps_map: None,
            review_model: None,
            told_about_faceit_demos: false,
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
