//! What the app remembers between runs, in ~/.config/prem-track-btw/app.json.

use std::path::PathBuf;

use cs2_drills::{Graphics, Volume};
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
    /// Maps: what is shown of it.
    pub maps_tab: MapsTab,
    /// A match: what the next film is to be about.
    pub film_show: FilmShow,
    /// Weapons: the guns whose sprays are shown (short names).
    pub weapons_sprays: Vec<String>,
    pub trainer: Trainer,
    /// The note about leftover FACEIT demos has been shown.
    pub told_about_faceit_demos: bool,
    /// The setup was finished, or there were matches already: it isn't
    /// offered again until there is a new database.
    pub setup_done: bool,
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
            maps_tab: MapsTab::default(),
            film_show: FilmShow::default(),
            weapons_sprays: Vec::new(),
            trainer: Trainer::default(),
            told_about_faceit_demos: false,
            setup_done: false,
        }
    }
}

/// The tabs of a map on the Maps page.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MapsTab {
    #[default]
    Numbers,
    Guide,
    Throws,
}

/// What a film is about.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FilmShow {
    #[default]
    Mistakes,
    Good,
    Both,
}

/// The trainer's settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trainer {
    /// The gun to spray with (short name).
    pub gun: String,
    /// The sensitivity to train with, instead of that of the newest match.
    pub sensitivity: Option<f64>,
    pub resolution: Resolution,
    /// As in [`Graphics`].
    pub black_bars: bool,
    pub smooth: bool,
    pub vsync: bool,
    /// How loud hits sound.
    pub volume: Volume,
}

/// The resolution to train at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resolution {
    /// The one CS2 is played at; the screen's where that isn't known.
    Game,
    Screen,
    Fixed([u32; 2]),
}

/// The resolutions to pick from: 4:3 and 5:4 first, which are played
/// stretched, then 16:10 and 16:9.
pub const RESOLUTIONS: [[u32; 2]; 21] = [
    [640, 480], [800, 600], [1024, 768], [1152, 864], [1280, 960], [1440, 1080], [1600, 1200], [1920, 1440],
    [1280, 1024], [1350, 1080],
    [1280, 800], [1440, 900], [1680, 1050], [1728, 1080], [1920, 1200], [2560, 1600],
    [1280, 720], [1600, 900], [1920, 1080], [2560, 1440], [3840, 2160],
];

impl Default for Trainer {
    fn default() -> Self {
        let Graphics { black_bars, smooth, vsync, .. } = Graphics::default();
        Trainer { gun: cs2_drills::GUNS[0].into(), sensitivity: None, resolution: Resolution::Game, black_bars, smooth, vsync, volume: Volume::default() }
    }
}

impl Trainer {
    /// What the trainer draws with, given the resolution CS2 is played at.
    pub fn graphics(&self, game: Option<[u32; 2]>) -> Graphics {
        let resolution = match self.resolution {
            Resolution::Game => game,
            Resolution::Screen => None,
            Resolution::Fixed(size) => Some(size),
        };
        Graphics { resolution, black_bars: self.black_bars, smooth: self.smooth, vsync: self.vsync }
    }
}

/// "1280 × 960 (4:3)", with the name of its format if it has one.
pub fn resolution_name([width, height]: [u32; 2]) -> String {
    let shape = f64::from(width) / f64::from(height.max(1));
    let formats = [("4:3", 4.0 / 3.0), ("5:4", 5.0 / 4.0), ("16:10", 1.6), ("16:9", 16.0 / 9.0), ("21:9", 64.0 / 27.0)];
    let format = formats.iter().find(|(_, of)| (shape / of - 1.0).abs() < 0.01);
    format.map_or(format!("{width} × {height}"), |(name, _)| format!("{width} × {height} ({name})"))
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
    fn the_trainer_is_drawn_as_the_game_is_unless_told_otherwise() {
        let game = Some([1280, 960]);
        let mut trainer = Settings::parse("{}").unwrap().trainer;
        assert_eq!(trainer.graphics(game), Graphics { resolution: game, ..Default::default() });
        assert_eq!(trainer.graphics(None).resolution, None);
        trainer.resolution = Resolution::Screen;
        assert_eq!(trainer.graphics(game).resolution, None);
        assert_eq!(trainer.sensitivity, None, "that of the newest match");
        trainer.sensitivity = Some(0.85);
        (trainer.resolution, trainer.black_bars) = (Resolution::Fixed([1024, 768]), true);
        let saved = serde_json::to_string(&Settings { trainer: trainer.clone(), ..Default::default() }).unwrap();
        assert_eq!(Settings::parse(&saved).unwrap().trainer, trainer);
        assert_eq!(trainer.graphics(game).resolution, Some([1024, 768]));
    }

    #[test]
    fn resolutions_are_named_with_their_format() {
        assert_eq!(resolution_name([1280, 960]), "1280 × 960 (4:3)");
        assert_eq!(resolution_name([1350, 1080]), "1350 × 1080 (5:4)");
        assert_eq!(resolution_name([3440, 1440]), "3440 × 1440 (21:9)");
        assert_eq!(resolution_name([1000, 1000]), "1000 × 1000");
        assert!(RESOLUTIONS.iter().all(|r| resolution_name(*r).ends_with(')')));
    }

    #[test]
    fn opens_the_report_where_an_earlier_version_had_coaching() {
        assert_eq!(Settings::parse(r#"{"tab": "coaching"}"#).unwrap().tab, "report");
        assert_eq!(Settings::parse(r#"{"tab": "ask"}"#).unwrap().tab, "ask");
    }
}
