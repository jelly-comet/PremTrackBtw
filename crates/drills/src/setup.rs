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
    Angles,
    Moving,
    Many,
    Track,
    /// Not a drill of its own ([`ALL`](Self::ALL)): flicks at several sensitivities, to find the best.
    Finder,
}

impl Drill {
    pub const ALL: [Drill; 8] =
        [Drill::Spray, Drill::Fixes, Drill::Flicks, Drill::Strafes, Drill::Angles, Drill::Moving, Drill::Many, Drill::Track];

    pub fn title(self) -> &'static str {
        match self {
            Drill::Spray => "Spray control",
            Drill::Fixes => "Small fixes",
            Drill::Flicks => "Head-height flicks",
            Drill::Strafes => "Counter-strafing",
            Drill::Angles => "Holding an angle",
            Drill::Moving => "Strafing heads",
            Drill::Many => "Many heads",
            Drill::Track => "Tracking",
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
            Drill::Angles => "Hold the wall's bright edge and shoot the head of whoever swings out, before they are gone again.",
            Drill::Moving => "Shoot the head of a player who runs left and right.",
            Drill::Many => "Shoot the six heads in any order. A new one comes for each you hit.",
            Drill::Track => "Keep the crosshair on the head of a player who runs left and right. You don't have to shoot.",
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

    /// The drill that trains a skill area, by its key, if there is one. Most
    /// of what isn't aim can't be trained in an empty room.
    pub fn of_skill(key: &str) -> Option<Drill> {
        match key {
            "holding" | "reaction" => Some(Drill::Angles),
            "peeking" | "counter_strafing" => Some(Drill::Strafes),
            "headshots" | "flicks" => Some(Drill::Flicks),
            "first_bullet" => Some(Drill::Fixes),
            "spray" => Some(Drill::Spray),
            _ => None,
        }
    }
}

/// Drills to play one after the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Playlist {
    WarmUp,
    Training,
}

impl Playlist {
    pub const ALL: [Playlist; 2] = [Playlist::WarmUp, Playlist::Training];

    pub fn title(self) -> &'static str {
        match self {
            Playlist::WarmUp => "Warm-up",
            Playlist::Training => "Training",
        }
    }

    /// Its drills in order, with more of those `advised` to the player, most
    /// important first: two more of the first and one of each other.
    pub fn drills(self, advised: &[Drill]) -> Vec<Drill> {
        use Drill::*;
        match self {
            // From a slow hand to quick ones, then with the keys.
            Playlist::WarmUp => vec![Track, Many, Fixes, Flicks, Strafes],
            Playlist::Training => {
                let mut drills = vec![Track, Many, Fixes, Fixes, Flicks, Flicks, Moving, Moving, Angles, Angles, Strafes, Strafes, Spray, Spray];
                for (i, drill) in advised.iter().enumerate() {
                    let after = drills.iter().rposition(|d| d == drill).map_or(drills.len(), |last| last + 1);
                    drills.splice(after..after, std::iter::repeat_n(*drill, if i == 0 { 2 } else { 1 }));
                }
                drills
            }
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

/// How loud hits sound.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Volume {
    Off,
    Quiet,
    #[default]
    Medium,
    Loud,
}

impl Volume {
    pub const ALL: [Volume; 4] = [Volume::Off, Volume::Quiet, Volume::Medium, Volume::Loud];

    pub fn title(self) -> &'static str {
        match self {
            Volume::Off => "Off",
            Volume::Quiet => "Quiet",
            Volume::Medium => "Medium",
            Volume::Loud => "Loud",
        }
    }
}

/// What the app tells the trainer, as its one argument (JSON).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Setup {
    pub drill: Drill,
    /// Drills to play one after the other, instead of only that one.
    pub playlist: Vec<Drill>,
    /// The gun of [`Drill::Spray`], one of [`GUNS`].
    pub gun: String,
    /// The in-game sensitivity, and the degrees a count turns the view sideways at 1.
    pub sensitivity: f64,
    pub m_yaw: f64,
    /// The player's crosshair code.
    pub crosshair: Option<String>,
    pub graphics: Graphics,
    pub volume: Volume,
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
            playlist: Vec::new(),
            gun: GUNS[0].into(),
            sensitivity: 1.0,
            m_yaw: turn::UNIT,
            crosshair: None,
            graphics: Graphics::default(),
            volume: Volume::default(),
            sizes: Vec::new(),
            steamid: 0,
            db: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn training_has_every_drill_and_more_of_those_advised() {
        let count = |list: &[Drill], drill| list.iter().filter(|d| **d == drill).count();
        let plain = Playlist::Training.drills(&[]);
        assert!(Drill::ALL.iter().all(|d| plain.contains(d)) && !plain.contains(&Drill::Finder));
        let own = Playlist::Training.drills(&[Drill::Flicks, Drill::Angles]);
        assert_eq!((count(&plain, Drill::Flicks), count(&own, Drill::Flicks), own.len()), (2, 4, plain.len() + 3));
        assert_eq!(count(&own, Drill::Angles), 3);
        assert!(own.windows(4).any(|w| w == [Drill::Flicks; 4]), "one after the other");
        assert_eq!(Playlist::WarmUp.drills(&[Drill::Spray]), Playlist::WarmUp.drills(&[]));
    }
}
