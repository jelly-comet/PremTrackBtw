//! What a coach knows about each map: what its places are, how each side
//! usually plays them, and the angles that cover them. Keyed by the map's own
//! place names (`m_szLastPlaceName`), the names demos give for where a player
//! stood, so a death looks its place up exactly. And about each automatic
//! gun: how its spray moves and how to control it. And about the game as a
//! whole: the economy, the roles in a team, tactics, and how angles work.
//!
//! The guides are written by hand in `knowledge/<map>.toml`,
//! `knowledge/sprays.toml` and `knowledge/game.toml` and built into the
//! binary. They hold no numbers, so a review can't quote one that isn't in the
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

/// How the game is played beyond any one map: the economy, the roles in a
/// team, tactics, and how angles work.
const GAME: &str = include_str!("../knowledge/game.toml");


/// One topic of the game guide: what it is, and how to play it.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Topic {
    what: String,
    /// For both sides.
    play: Option<String>,
    t: Option<String>,
    ct: Option<String>,
}

impl Topic {
    /// How to play it, each with what it is for: both sides, then each side.
    fn advice(&self) -> impl Iterator<Item = (&'static str, &String)> {
        [("Playing it", &self.play), ("As T", &self.t), ("As CT", &self.ct)]
            .into_iter()
            .filter_map(|(label, text)| Some((label, text.as_ref()?)))
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct GameGuide {
    economy: BTreeMap<String, Topic>,
    roles: BTreeMap<String, Topic>,
    tactics: BTreeMap<String, Topic>,
    angles: BTreeMap<String, Topic>,
}

impl GameGuide {
    /// Each part's heading and topics, in reading order.
    fn parts(&self) -> [(&'static str, &BTreeMap<String, Topic>); 4] {
        [("Economy", &self.economy), ("Roles", &self.roles), ("Tactics", &self.tactics), ("Angles", &self.angles)]
    }
}

/// The roles players take in a team, as the game guide names them, each with
/// what it is: for picking yours.
pub fn roles() -> impl Iterator<Item = (&'static str, &'static str)> {
    game_guide().roles.iter().map(|(name, topic)| (name.as_str(), topic.what.as_str()))
}

/// The names of the [`roles`].
pub fn role_names() -> impl Iterator<Item = &'static str> {
    roles().map(|(name, _)| name)
}

/// The maps with a guide, as demos name them (`de_mirage`).
pub fn guide_maps() -> impl Iterator<Item = &'static str> {
    GUIDES.iter().map(|(map, _)| *map)
}

/// The game guide, read once.
fn game_guide() -> &'static GameGuide {
    static GUIDE: std::sync::LazyLock<GameGuide> =
        std::sync::LazyLock::new(|| toml::from_str(GAME).expect("the built-in game guide is checked by the tests"));
    &GUIDE
}

/// Says what the game guide is for, ahead of it: it goes and stays with the guide.
const GAME_INTRO: &str = "How the game is played in general: the economy, the roles players take, \
the tactics teams use and how angles work. Use it for advice, but name a role or tactic for this match only where the \
facts show it (an entry fragger takes many opening duels, an AWPer gets AWP kills): you can't know \
what the team called or who played where.";

/// The game guide as text for the model to read, a heading per part and a
/// paragraph per topic.
fn game_text() -> String {
    let mut out = format!("{GAME_INTRO}\n\n");
    for (heading, topics) in game_guide().parts() {
        out.push_str(&format!("## {heading}\n\n"));
        for (name, topic) in topics {
            out.push_str(&format!("{name}: {}", topic.what));
            for (label, text) in topic.advice() {
                out.push_str(&format!(" {label}: {text}"));
            }
            out.push_str("\n\n");
        }
    }
    out
}

/// What a full review reads next to the match: the game guide, then the
/// player's own [`notes`] in `dir`. The guide comes first: it is short, and
/// a cut to fit the context then falls on the notes.
pub fn reference(dir: &Path) -> String {
    let mut out = game_text();
    if let Some(notes) = notes(dir) {
        out.push_str("# Your own notes\n\n");
        out.push_str(&notes);
    }
    out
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
    /// How a player on each side holds this line, standing in `from`.
    pub t: Option<String>,
    pub ct: Option<String>,
}

/// The text for a player of `side` (`T` or `CT`).
fn for_side<'a>(side: &str, t: &'a Option<String>, ct: &'a Option<String>) -> Option<&'a str> {
    match side {
        "T" => t.as_deref(),
        "CT" => ct.as_deref(),
        _ => None,
    }
}

impl MapGuide {
    /// The advice for a player of `side` (`T` or `CT`) in `place`.
    pub fn advice(&self, place: &str, side: &str) -> Option<&str> {
        let place = self.places.get(place)?;
        for_side(side, &place.t, &place.ct)
    }

    /// The lines a player of `side` holds from `place`: onto where, and how.
    pub fn holds(&self, place: &str, side: &str) -> impl Iterator<Item = (&str, &str)> {
        self.angles
            .iter()
            .filter(move |a| a.from == place)
            .filter_map(move |a| Some((a.to.as_str(), for_side(side, &a.t, &a.ct)?)))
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
fn notes(dir: &Path) -> Option<String> {
    let mut out = String::new();
    // The profile first: a cut to fit then falls on the other notes.
    let mut files = note_files(dir);
    files.sort_by_key(|f| f.file_name().is_none_or(|n| n != crate::profile::FILE_NAME));
    for file in files {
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
        // The profile comes before the rest, whatever its name.
        std::fs::write(dir.join(crate::profile::FILE_NAME), "I play as: AWPer.")?;
        let text = notes(&dir).expect("notes");
        assert!(text.find("I play as: AWPer.").unwrap() < text.find("a-trading.md").unwrap());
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

    #[test]
    fn each_angle_has_one_note() {
        for (map, guide) in all() {
            let mut lines: Vec<_> = guide.angles.iter().map(|a| (&a.from, &a.to)).collect();
            lines.sort();
            for pair in lines.windows(2) {
                assert_ne!(pair[0], pair[1], "{map}: only the first note would be read");
            }
        }
    }

    #[test]
    fn guides_hold_no_numbers() {
        for (map, guide) in all() {
            let place_texts = guide.places.values().flat_map(|p| [Some(&p.what), p.t.as_ref(), p.ct.as_ref()]).flatten();
            let texts = [&guide.summary].into_iter().chain(place_texts)
                .chain(guide.angles.iter().flat_map(|a| [Some(&a.note), a.t.as_ref(), a.ct.as_ref()]).flatten());
            for text in texts {
                assert_no_number(map, text);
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
                assert_no_number(gun, &words);
            }
        }
        assert!(guides.guns.keys().all(|gun| cs2_analysis::weapons::is_automatic(gun)), "a guide for a gun that doesn't spray");
        assert!(spray("ak47").is_some() && spray("awp").is_none());
    }

    /// A number in a guide would pass the review's check for made-up numbers
    /// only if the match happened to contain it, and would mislead either way.
    fn assert_no_number(guide: &str, text: &str) {
        assert!(!text.chars().any(|c| c.is_ascii_digit()), "{guide}: number in {text:?}");
    }

    #[test]
    fn game_guide_names_every_buy_and_holds_no_numbers() {
        let guide = game_guide();
        // Each round's buy is called by its name in the facts.
        for buy in cs2_analysis::economy::Buy::ALL.map(cs2_analysis::economy::Buy::name) {
            assert!(guide.economy.contains_key(buy), "no economy topic for the buy {buy:?}");
        }
        for (part, topics) in guide.parts() {
            assert!(!topics.is_empty(), "{part} is empty");
            for (name, topic) in topics {
                assert!(topic.advice().next().is_some(), "{part}/{name}: no advice");
            }
        }
        // Everything the guide says, names and the intro included.
        let text = game_text();
        assert_no_number("the game guide", &text);
        assert!(text.contains("## Economy") && text.contains("## Angles") && text.contains("Anchor: ") && text.contains(" As CT: "));
    }

    #[test]
    fn reference_puts_the_game_guide_before_your_notes() -> anyhow::Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-reference-{}", std::process::id()));
        std::fs::create_dir_all(&dir)?;
        assert_eq!(reference(&dir), game_text(), "no notes, the guide alone");
        std::fs::write(dir.join("role.md"), "I play the AWP.")?;
        let text = reference(&dir);
        assert!(text.find("## Tactics").unwrap() < text.find("I play the AWP.").unwrap());
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }

    #[test]
    fn looks_up_by_side_and_angle() {
        let mirage = guide("de_mirage").unwrap();
        assert!(mirage.advice("Palace Interior", "T").is_some());
        assert!(mirage.advice("Palace Interior", "spectator").is_none());
        assert!(mirage.angle("Snipers Nest", "Top of Mid").is_some());
        assert!(mirage.angle("Top of Mid", "TSpawn").is_none());
        assert!(mirage.holds("Snipers Nest", "CT").any(|(to, _)| to == "Top of Mid"));
        assert_eq!(mirage.holds("Snipers Nest", "T").count(), 0, "a CT spot");
        assert!(guide("de_nowhere").is_none());
        for map in ["de_ancient", "de_anubis", "de_cache", "de_dust2", "de_inferno", "de_nuke"] {
            assert!(guide(map).is_some_and(|g| g.places.contains_key("Bombsite A")), "{map}");
        }
    }
}
