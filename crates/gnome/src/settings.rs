//! What the app remembers between runs, in ~/.config/prem-track-btw/app.json.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// The player an earlier version had picked in the app and showed. Read
    /// once, to carry that choice over (see `carry_over_player`), and never
    /// written: the app shows your own account now.
    #[serde(skip_serializing)]
    pub player: Option<u64>,
    pub tab: String,
    pub width: i32,
    pub height: i32,
    /// How many recent matches the Overview and the skill area pages count.
    #[serde(alias = "skills_last")]
    pub last: usize,
    /// How many recent matches Compare counts.
    pub compare_last: usize,
    /// Maps: the map picked.
    pub maps_map: Option<String>,
    /// Weapons: the guns whose sprays are shown (short names).
    pub weapons_sprays: Vec<String>,
    /// The note about leftover FACEIT demos has been shown.
    pub told_about_faceit_demos: bool,
    /// The setup was finished, or there were matches already: it isn't
    /// offered again until there is a new database.
    pub setup_done: bool,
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
            compare_last: 10,
            maps_map: None,
            weapons_sprays: Vec::new(),
            told_about_faceit_demos: false,
            setup_done: false,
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
            .and_then(|s| Self::parse(&s).ok())
            .unwrap_or_default()
    }

    fn parse(json: &str) -> serde_json::Result<Self> {
        let mut settings: Settings = serde_json::from_str(json)?;
        // The report, questions and profile were one tab in an earlier version.
        if settings.tab == "coaching" {
            settings.tab = "report".into();
        }
        Ok(settings)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_player_of_an_earlier_version_once() {
        let old = r#"{"player": 76561198000000001, "compare_mode": "player", "tab": "matches"}"#;
        let settings: Settings = serde_json::from_str(old).unwrap();
        assert_eq!((settings.player, settings.tab.as_str()), (Some(76561198000000001), "matches"));
        assert!(!serde_json::to_string(&settings).unwrap().contains("player"), "gone with the next save");
    }

    #[test]
    fn opens_the_report_where_an_earlier_version_had_coaching() {
        assert_eq!(Settings::parse(r#"{"tab": "coaching"}"#).unwrap().tab, "report");
        assert_eq!(Settings::parse(r#"{"tab": "ask"}"#).unwrap().tab, "ask");
    }
}
