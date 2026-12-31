//! How to play each map, for the Guide on the app's Maps page: where CTs stand
//! and what they do there as a round goes on, and the T side's plans, step by
//! step, with the ways to go and the throws on the map.
//!
//! The playbooks are written by hand in `playbooks/<map>.toml` and built into
//! the binary. Their throws come from the [`finder`](crate::finder): a playbook
//! only says from where and onto what. (What the AI coach knows about the maps
//! is in [`knowledge`](crate::knowledge).)

use std::collections::BTreeMap;
use std::sync::LazyLock;

use cs2_analysis::thrown::Kind;
use serde::Deserialize;

use crate::finder::{Level, LineUps, Place};

/// A point on the map in the game's coordinates, written as `[x, y]`. On a map
/// with two levels, those on the lower one have their height too, `[x, y, z]`.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(try_from = "Vec<f64>")]
pub struct Point {
    /// Where it is, seen from above.
    pub at: [f64; 2],
    z: Option<f64>,
}

impl TryFrom<Vec<f64>> for Point {
    type Error = &'static str;

    fn try_from(numbers: Vec<f64>) -> Result<Point, &'static str> {
        match numbers[..] {
            [x, y] => Ok(Point { at: [x, y], z: None }),
            [x, y, z] => Ok(Point { at: [x, y], z: Some(z) }),
            _ => Err("a point is [x, y] or [x, y, z]"),
        }
    }
}

impl Point {
    /// Whether it is on the lower level of a map with two: `split` is the
    /// height between them.
    pub fn lower(self, split: Option<f64>) -> bool {
        split.zip(self.z).is_some_and(|(split, z)| z < split)
    }

    fn place(self, split: Option<f64>) -> Place {
        Place { at: self.at, level: split.map(|split| Level { split, lower: self.lower(Some(split)) }) }
    }
}

/// The maps with a playbook.
static PLAYBOOKS: LazyLock<BTreeMap<&str, Playbook>> = LazyLock::new(|| {
    [
        ("de_ancient", include_str!("../playbooks/de_ancient.toml")),
        ("de_anubis", include_str!("../playbooks/de_anubis.toml")),
        ("de_cache", include_str!("../playbooks/de_cache.toml")),
        ("de_dust2", include_str!("../playbooks/de_dust2.toml")),
        ("de_inferno", include_str!("../playbooks/de_inferno.toml")),
        ("de_mirage", include_str!("../playbooks/de_mirage.toml")),
        ("de_nuke", include_str!("../playbooks/de_nuke.toml")),
    ]
    .map(|(map, text)| (map, toml::from_str(text).unwrap_or_else(|e| panic!("the tests check the playbook of {map}: {e}"))))
    .into()
});

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Playbook {
    /// The throws and the ways to go, by the names that positions and steps use.
    throws: BTreeMap<String, Throw>,
    routes: BTreeMap<String, Vec<Point>>,
    /// Where CTs stand, the usual ones first.
    pub positions: Vec<Position>,
    /// What the T side can do.
    pub plans: Vec<Plan>,
}

/// A throw the finder looks up.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Throw {
    pub kind: Kind,
    /// What it lands on, as players call it.
    pub on: String,
    /// The map's name for the place it is thrown in.
    from: String,
    pub to: Point,
}

impl Throw {
    /// The best throw of the map for this, by its place in the kind's list.
    fn find(&self, throws: &LineUps, split: Option<f64>) -> Option<usize> {
        throws.thrown_in(self.kind, &self.from, self.to.place(split))
    }
}

/// The finder's throws for those of a playbook, by their place in the kind's list.
pub type Found = Vec<(&'static Throw, usize)>;

/// A place a CT holds.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Position {
    pub name: String,
    /// The map's own name for the place, as demos have it.
    pub place: String,
    pub at: Point,
    /// It is one of the five of the default setup.
    #[serde(default)]
    pub usual: bool,
    /// What to watch from there.
    pub aim: Vec<Point>,
    pub job: String,
    #[serde(default)]
    throws: Vec<String>,
    pub cases: Vec<Case>,
}

/// What to do in a position when something happens.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Case {
    pub when: String,
    pub dos: Vec<String>,
    pub avoid: Vec<String>,
    /// The way to go then; empty to stay.
    #[serde(default)]
    pub go: Vec<Point>,
}

/// Something the T side does as a team.
#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub name: String,
    pub about: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub title: String,
    pub text: String,
    #[serde(default)]
    routes: Vec<String>,
    #[serde(default)]
    throws: Vec<String>,
    /// Where players stand.
    #[serde(default)]
    pub players: Vec<Point>,
    /// The names of the plans to go on with.
    #[serde(default)]
    next: Vec<String>,
}

impl Playbook {
    /// Looks up every throw, which takes a moment: not for the window's thread.
    /// `split` is the height between the levels of a map that has two.
    pub fn find(&'static self, throws: &LineUps, split: Option<f64>) -> Found {
        self.throws.values().filter_map(|throw| Some((throw, throw.find(throws, split)?))).collect()
    }

    fn named(&self, throws: &[String]) -> Vec<&Throw> {
        throws.iter().map(|name| &self.throws[name]).collect()
    }

    /// The throws that help in a position.
    pub fn position_throws(&self, position: &Position) -> Vec<&Throw> {
        self.named(&position.throws)
    }

    /// The throws of a step.
    pub fn step_throws(&self, step: &Step) -> Vec<&Throw> {
        self.named(&step.throws)
    }

    /// The ways players go in a step.
    pub fn step_routes(&self, step: &Step) -> Vec<&[Point]> {
        step.routes.iter().map(|name| self.routes[name].as_slice()).collect()
    }

    /// The plans to go on with after a step, by their place in the list.
    pub fn step_next(&self, step: &Step) -> Vec<usize> {
        self.plans.iter().enumerate().filter(|(_, plan)| step.next.contains(&plan.name)).map(|(i, _)| i).collect()
    }
}

/// The playbook for `map` (as demos name it, `de_mirage`), if one is written.
pub fn playbook(map: &str) -> Option<&'static Playbook> {
    PLAYBOOKS.get(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{finder, knowledge};

    /// The height between the levels of a map, as its radar has it.
    fn split(map: &str) -> Option<f64> {
        (map == "de_nuke").then_some(-495.0)
    }

    /// How far a point may be from the nearest place the finder can stand: it
    /// doesn't know every one.
    const NEAR: f64 = 40.0;
    /// The same along a way to go, which also crosses ledges and stairs.
    const NEAR_WAY: f64 = 80.0;
    /// A player can see and be heard this far at most from what they aim at.
    const LONGEST: f64 = 3000.0;

    #[test]
    fn every_name_is_known() {
        for (map, book) in PLAYBOOKS.iter() {
            let guide = knowledge::guide(map).expect("a map with a playbook has a guide for the coach");
            for p in &book.positions {
                assert!(guide.places.contains_key(&p.place), "{map}: no place {}", p.place);
                // Panics for one that isn't there.
                book.position_throws(p);
                assert!(!p.cases.is_empty() && !p.aim.is_empty(), "{map}: {} is empty", p.name);
            }
            let (mut routes, mut throws): (Vec<_>, Vec<_>) = Default::default();
            for step in book.plans.iter().flat_map(|plan| &plan.steps) {
                (book.step_routes(step), book.step_throws(step));
                assert_eq!(book.step_next(step).len(), step.next.len(), "{map}: {} goes on with an unknown plan", step.title);
                routes.extend(&step.routes);
                throws.extend(&step.throws);
            }
            throws.extend(book.positions.iter().flat_map(|p| &p.throws));
            assert!(book.routes.keys().all(|name| routes.contains(&name)), "{map}: a route nobody takes");
            assert!(book.throws.keys().all(|name| throws.contains(&name)), "{map}: a throw nobody throws");
        }
    }

    #[test]
    fn a_setup_is_five_players_and_comes_first() {
        for (map, book) in PLAYBOOKS.iter() {
            let usual: Vec<bool> = book.positions.iter().map(|p| p.usual).collect();
            assert_eq!(usual.iter().filter(|usual| **usual).count(), 5, "{map}");
            assert!(usual.is_sorted_by(|a, b| a >= b), "{map}");
            for step in book.plans.iter().flat_map(|plan| &plan.steps) {
                assert!(step.players.len() <= 5, "{map}: {}", step.title);
            }
            // The app finds a position's own kills and deaths by its place.
            let mut places: Vec<&str> = book.positions.iter().map(|p| p.place.as_str()).collect();
            places.sort_unstable();
            places.dedup();
            assert_eq!(places.len(), book.positions.len(), "{map}: two positions in one place");
        }
    }

    #[test]
    fn every_point_can_be_stood_on() {
        for (map, book) in PLAYBOOKS.iter() {
            let (list, split) = (finder::listed(map), split(map));
            for p in &book.positions {
                let off = list.off_ground(Some(&p.place), p.at.place(split));
                assert!(off < NEAR, "{map}: {} is {off:.0} units from {}", p.name, p.place);
                for to in &p.aim {
                    assert!((to.at[0] - p.at.at[0]).hypot(to.at[1] - p.at.at[1]) < LONGEST, "{map}: {} aims too far", p.name);
                }
            }
            let players = book.plans.iter().flat_map(|plan| &plan.steps).flat_map(|step| &step.players);
            for at in players {
                let off = list.off_ground(None, at.place(split));
                assert!(off < NEAR, "{map}: a player at {at:?} is {off:.0} units from the ground");
            }
            let ways = book.routes.values().chain(book.positions.iter().flat_map(|p| &p.cases).map(|case| &case.go));
            for at in ways.flatten() {
                let off = list.off_ground(None, at.place(split));
                assert!(off < NEAR_WAY, "{map}: a way at {at:?} is {off:.0} units from the ground");
            }
        }
    }

    #[test]
    fn the_finder_has_every_throw() {
        for (map, book) in PLAYBOOKS.iter() {
            let list = finder::listed(map);
            for (name, throw) in &book.throws {
                let found = throw.find(&list, split(map)).unwrap_or_else(|| panic!("{map}: no throw for {name}"));
                let t = list.get(throw.kind, found);
                println!("{map}: {name}: {}, {}, lands at {:?}", list.title(t), list.about(t), t.at);
            }
        }
    }

    #[test]
    fn only_maps_with_a_playbook_have_one() {
        assert!(playbook("de_mirage").is_some());
        assert!(playbook("de_nowhere").is_none());
    }
}
