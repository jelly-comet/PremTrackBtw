//! What a run of the trainer goes by.

use std::path::PathBuf;

use cs2_analysis::hand::turn;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drill {
    Spray,
    Fixes,
    Flicks,
    Strafes,
    /// Not a drill of its own ([`ALL`](Self::ALL)): flicks at several sensitivities, to find the best.
    Finder,
}

impl Drill {
    pub const ALL: [Drill; 4] = [Drill::Spray, Drill::Fixes, Drill::Flicks, Drill::Strafes];

    pub fn title(self) -> &'static str {
        match self {
            Drill::Spray => "Spray control",
            Drill::Fixes => "Small fixes",
            Drill::Flicks => "Head-height flicks",
            Drill::Strafes => "Counter-strafing",
            Drill::Finder => "Sensitivity finder",
        }
    }

    /// What to do in it.
    pub fn task(self) -> &'static str {
        match self {
            Drill::Spray => "Hold the trigger until the magazine is empty and pull against the recoil, so that every bullet lands where the first did.",
            Drill::Fixes => "Hit each head three times, then go on to the next one close by.",
            Drill::Flicks => "Flick to each player's head and shoot once you are on it.",
            Drill::Strafes => "Run out from behind the wall with A or D, stop with the opposite key, and shoot the head as you come to a stand.",
            Drill::Finder => "Shoot each player's head as fast as you can without missing, in short rounds at five sensitivities around yours.",
        }
    }

    /// The drill that trains one of the hand's numbers
    /// ([`cs2_analysis::hand::coach::NUMBERS`]), if there is one.
    pub fn of_number(key: &str) -> Option<Drill> {
        match key {
            "uneven" | "climb" => Some(Drill::Spray),
            "miss" => Some(Drill::Fixes),
            "low" => Some(Drill::Flicks),
            "fast" | "prompt" | "wait" | "late" => Some(Drill::Strafes),
            _ => None,
        }
    }
}

/// The guns whose recoil is known ([`cs2_analysis::hand::sprays::recoil`]), by short name.
pub const GUNS: [&str; 5] = ["ak47", "m4a1", "m4a1_silencer", "galilar", "famas"];

/// How the picture is drawn. The field of view isn't a setting: it is always CS2's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Graphics {
    /// Width and height in pixels; the screen's own without one.
    pub resolution: Option<[u32; 2]>,
    /// Black bars where another format leaves the screen empty, instead of
    /// stretching the picture over it.
    pub black_bars: bool,
    /// Smooth the edges of what is drawn.
    pub smooth: bool,
    /// Wait for the screen before drawing the next picture.
    pub vsync: bool,
}

impl Default for Graphics {
    fn default() -> Self {
        Graphics { resolution: None, black_bars: false, smooth: true, vsync: false }
    }
}

/// What the app tells the trainer, as its one argument (JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub drill: Drill,
    /// The gun of [`Drill::Spray`], one of [`GUNS`].
    pub gun: String,
    /// The in-game sensitivity, and the degrees a count turns the view sideways at 1.
    pub sensitivity: f64,
    pub m_yaw: f64,
    /// The player's crosshair code.
    pub crosshair: Option<String>,
    pub graphics: Graphics,
    /// The lengths of flicks to train, in degrees. Without any, all are.
    pub sizes: Vec<f32>,
    /// Whose run it is, and the database it is saved in. It isn't without one.
    pub steamid: u64,
    pub db: Option<PathBuf>,
}

impl Default for Setup {
    fn default() -> Self {
        Setup {
            drill: Drill::Spray,
            gun: GUNS[0].into(),
            sensitivity: 1.0,
            m_yaw: turn::UNIT,
            crosshair: None,
            graphics: Graphics::default(),
            sizes: Vec::new(),
            steamid: 0,
            db: None,
        }
    }
}
