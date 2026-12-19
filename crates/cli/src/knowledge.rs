//! What a coach knows about each map: what its places are, how each side
//! usually plays them, and the angles that cover them. Keyed by the map's own
//! place names (`m_szLastPlaceName`), the names demos give for where a player
//! stood, so a death looks its place up exactly.
//!
//! The guides are written by hand in `knowledge/<map>.toml` and built into the
//! binary. They hold no numbers, so a review can't quote one that isn't in the
//! match's facts. To find a new map's place names and where each one is, run
//! `cargo run --release -p cs2-analysis --example places -- --map de_<map> <demos>`.

use std::collections::BTreeMap;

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

#[cfg(test)]
mod tests {
    use super::*;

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
