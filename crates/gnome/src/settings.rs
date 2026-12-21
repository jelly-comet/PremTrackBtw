//! What the app remembers between runs, in ~/.config/prem-track-btw/app.json.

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
    /// How many recent matches the Overview and the skill area pages count.
    #[serde(alias = "skills_last")]
    pub last: usize,
    /// Compare: lobbies or player.
    pub compare_mode: String,
    pub compare_vs: Option<u64>,
    pub compare_last: usize,
    /// Maps: the map picked.
    pub maps_map: Option<String>,
    /// Weapons: the guns whose sprays are shown (short names).
    pub weapons_sprays: Vec<String>,
    /// The note about leftover FACEIT demos has been shown.
    pub told_about_faceit_demos: bool,
    /// Light or dark, or as the system has it.
    pub style: Style,
}

/// The app's look: as the system has it, or always light or dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    #[default]
    System,
    Light,
    Dark,
}

impl Style {
    pub const ALL: [Style; 3] = [Style::System, Style::Light, Style::Dark];

    pub fn name(self) -> &'static str {
        match self {
            Style::System => "system",
            Style::Light => "light",
            Style::Dark => "dark",
        }
    }

    pub fn title(self) -> &'static str {
        match self {
            Style::System => "System",
            Style::Light => "Light",
            Style::Dark => "Dark",
        }
    }

    /// Show the app in this style.
    pub fn apply(self) {
        adw::StyleManager::default().set_color_scheme(match self {
            Style::System => adw::ColorScheme::Default,
            Style::Light => adw::ColorScheme::ForceLight,
            Style::Dark => adw::ColorScheme::ForceDark,
        });
    }
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            player: None,
            tab: "overview".into(),
            width: 1180,
            height: 820,
            last: 10,
            compare_mode: "lobbies".into(),
            compare_vs: None,
            compare_last: 10,
            maps_map: None,
            weapons_sprays: Vec::new(),
            told_about_faceit_demos: false,
            style: Style::default(),
        }
    }
}

fn path() -> Option<PathBuf> {
    Some(cs2_cli::local::config_dir().ok()?.join("app.json"))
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
