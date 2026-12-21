//! What a coach knows about each map: what its places are, how each side
//! usually plays them, and the angles that cover them. Keyed by the map's own
//! place names (`m_szLastPlaceName`), the names demos give for where a player
//! stood, so a death looks its place up exactly. And about each automatic
//! gun: how its spray moves and how to control it.
//!
//! The guides are written by hand in `knowledge/<map>.toml` and
//! `knowledge/sprays.toml` and built into the binary. They hold no numbers, so a review can't quote one that isn't in the
//! match's facts. To find a new map's place names and where each one is, run
//! `cargo run --release -p cs2-analysis --example places -- --map de_<map> <demos>`.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use serde::Deserialize;

/// The maps with a guide: the Active Duty pool as of December 2026.
const GUIDES: &[(&str, &str)] = &[
    ("de_ancient", include_str!("../knowledge/de_ancient.toml")),
    ("de_anubis", include_str!("../knowledge/de_anubis.toml")),
    ("de_cache", include_str!("../knowledge/de_cache.toml")),
    ("de_dust2", include_str!("../knowledge/de_dust2.toml")),
    ("de_inferno", include_str!("../knowledge/de_inferno.toml")),
    ("de_mirage", include_str!("../knowledge/de_mirage.toml")),
    ("de_nuke", include_str!("../knowledge/de_nuke.toml")),
];

/// How each automatic gun sprays, by the game's short weapon name (`ak47`).
const SPRAYS: &str = include_str!("../knowledge/sprays.toml");

/// How one gun's spray moves and how to control it.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SprayGuide {
    /// Where the bullets go over a full magazine, as they would hit a wall.
    pub pattern: String,
    /// The mouse movement that holds the spray on target, and when to stop.
    pub control: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SprayGuides {
    guns: BTreeMap<String, SprayGuide>,
}

fn spray_guides() -> SprayGuides {
    toml::from_str(SPRAYS).expect("the built-in spray guides are checked by the tests")
}

/// The spray guide for `weapon` (a short name, as `ak47` or `m4a1_silencer`).
pub fn spray(weapon: &str) -> Option<SprayGuide> {
    spray_guides().guns.remove(weapon)
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MapGuide {
    /// One or two sentences on how the map is played.
    pub summary: String,
    pub places: BTreeMap<String, Place>,
    #[serde(default)]
    pub angles: Vec<Angle>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    /// Where it is and what it is for.
    pub what: String,
    /// How to play it, and the usual mistake, for a player on each side.
    pub t: Option<String>,
    pub ct: Option<String>,
}

/// A line of fire between two places worth knowing about.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Angle {
    /// Where the shooter stands.
    pub from: String,
    /// Where the player shot stands.
    pub to: String,
    /// What it means for the player shot.
    pub note: String,
}

impl MapGuide {
    /// The advice for a player of `side` (`T` or `CT`) in `place`.
    pub fn advice(&self, place: &str, side: &str) -> Option<&str> {
        let place = self.places.get(place)?;
        match side {
            "T" => place.t.as_deref(),
            "CT" => place.ct.as_deref(),
            _ => None,
        }
    }

    /// What it means to be shot in `to` from `from`.
    pub fn angle(&self, from: &str, to: &str) -> Option<&str> {
        self.angles.iter().find(|a| a.from == from && a.to == to).map(|a| a.note.as_str())
    }
}

/// The guide for `map` (as demos name it, e.g. `de_mirage`), if one is written.
pub fn guide(map: &str) -> Option<MapGuide> {
    let (_, text) = GUIDES.iter().find(|(name, _)| *name == map)?;
    Some(toml::from_str(text).expect("the built-in map guides are checked by the tests"))
}

/// Your own notes beyond this many bytes are left out: far more than any
/// context holds. The review cuts them further to what fits.
const MAX_NOTES_BYTES: usize = 1_000_000;

/// The `.md` and `.txt` files in `dir`, in name order: coaching knowledge
/// of your own.
pub fn note_files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .map(|d| d.filter_map(|e| Some(e.ok()?.path())).collect())
        .unwrap_or_default();
    files.retain(|p| p.extension().is_some_and(|e| e == "md" || e == "txt"));
    files.sort();
    files
}

/// The [`note_files`] in `dir` as one text, which the model reads next to
/// the match. `None` if there is none.
pub fn notes(dir: &Path) -> Option<String> {
    let mut out = String::new();
    for file in note_files(dir) {
        let Ok(text) = std::fs::read_to_string(&file) else { continue };
        let name = file.file_name().unwrap_or_default().to_string_lossy();
        out.push_str(&format!("## {name}\n\n{}\n\n", text.trim()));
        if out.len() > MAX_NOTES_BYTES {
            out.truncate(out.floor_char_boundary(MAX_NOTES_BYTES));
            break;
        }
    }
    (!out.trim().is_empty()).then_some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gathers_note_files_in_order() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-knowledge-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        assert_eq!(notes(&dir), None);
        std::fs::write(dir.join("b-utility.md"), "Flash before you peek.")?;
        std::fs::write(dir.join("a-trading.md"), "Stay within a trade's reach.\n")?;
        std::fs::write(dir.join("notes.json"), "{}")?;
        let text = notes(&dir).expect("notes");
        assert!(text.find("a-trading.md").unwrap() < text.find("b-utility.md").unwrap());
        assert!(text.contains("Flash before you peek.") && !text.contains("notes.json"));
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    fn all() -> impl Iterator<Item = (&'static str, MapGuide)> {
        GUIDES.iter().map(|(map, text)| {
            let guide = toml::from_str(text).unwrap_or_else(|e| panic!("{map}: {e}"));
            (*map, guide)
        })
    }

    #[test]
    fn guides_parse_and_angles_name_known_places() {
        for (map, guide) in all() {
            for a in &guide.angles {
                for place in [&a.from, &a.to] {
                    assert!(guide.places.contains_key(place), "{map}: angle names unknown place {place}");
                }
            }
        }
    }

    /// A number in a guide would pass the review's check for made-up numbers
    /// only if the match happened to contain it, and would mislead either way.
    #[test]
    fn guides_hold_no_numbers() {
        for (map, guide) in all() {
            let place_texts = guide.places.values().flat_map(|p| [Some(&p.what), p.t.as_ref(), p.ct.as_ref()]).flatten();
            let texts = [&guide.summary].into_iter().chain(place_texts).chain(guide.angles.iter().map(|a| &a.note));
            for text in texts {
                assert!(!text.chars().any(|c| c.is_ascii_digit()), "{map}: number in {text:?}");
            }
        }
    }

    #[test]
    fn every_automatic_gun_has_a_spray_guide_without_numbers() {
        use cs2_analysis::weapons::{AUTOMATIC, display_name};
        let guides = spray_guides();
        for gun in AUTOMATIC {
            let g = guides.guns.get(gun).unwrap_or_else(|| panic!("no spray guide for {gun}"));
            for text in [&g.pattern, &g.control] {
                // Gun names may hold digits: a review's facts name the gun too.
                let words = AUTOMATIC.iter().fold(text.clone(), |t, gun| t.replace(&display_name(gun), ""));
                assert!(!words.chars().any(|c| c.is_ascii_digit()), "{gun}: number in {text:?}");
            }
        }
        assert!(guides.guns.keys().all(|gun| cs2_analysis::weapons::is_automatic(gun)), "a guide for a gun that doesn't spray");
        assert!(spray("ak47").is_some() && spray("awp").is_none());
    }

    #[test]
    fn looks_up_by_side_and_angle() {
        let mirage = guide("de_mirage").unwrap();
        assert!(mirage.advice("Palace Interior", "T").is_some());
        assert!(mirage.advice("Palace Interior", "spectator").is_none());
        assert!(mirage.angle("Snipers Nest", "Top of Mid").is_some());
        assert!(mirage.angle("Top of Mid", "TSpawn").is_none());
        assert!(guide("de_nowhere").is_none());
        for map in ["de_ancient", "de_anubis", "de_cache", "de_dust2", "de_inferno", "de_nuke"] {
            assert!(guide(map).is_some_and(|g| g.places.contains_key("Bombsite A")), "{map}");
        }
    }
}
