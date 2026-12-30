//! How a run went.

use cs2_analysis::hand::sprays;
use cs2_analysis::trends::{Better, Unit};
use serde::{Deserialize, Serialize};

use crate::Drill;

/// One finished run, in sums, as it is saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub drill: Drill,
    /// The gun that was sprayed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun: Option<String>,
    pub sensitivity: f64,
    #[serde(default)]
    pub shots: u32,
    /// Those on a head, or for a spray in the target's circle.
    #[serde(default)]
    pub hits: u32,
    /// Heads done with.
    #[serde(default)]
    pub cleared: u32,
    /// First shots at a head, and how far they were from it in degrees, added
    /// up, each [`cs2_analysis::hand::flicks::FAR`] at most.
    #[serde(default)]
    pub firsts: u32,
    #[serde(default)]
    pub miss: f64,
    /// Flicks, and those that ended more than [`cs2_analysis::hand::flicks::LOW`] below the head.
    #[serde(default)]
    pub flicks: u32,
    #[serde(default)]
    pub low: u32,
    #[serde(default)]
    pub sprays: sprays::Sums,
}

/// The number for all of a spray's bullets. The others about sprays are for
/// the first ten, as on the Hand page.
const IN_CIRCLE: &str = "Bullets in the circle";

/// One number of a run.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Number {
    pub title: &'static str,
    /// Shares are in percent.
    pub value: f64,
    pub unit: Unit,
    pub better: Better,
}

impl Number {
    pub fn text(&self) -> String {
        match self.unit {
            Unit::Percent => format!("{:.0}%", self.value),
            Unit::Degrees => format!("{:.2}°", self.value),
            _ => format!("{:.0}", self.value),
        }
    }

    /// Whether this is a better value than `other`.
    pub fn beats(&self, other: &Number) -> bool {
        match self.better {
            Better::Higher => self.value > other.value,
            Better::Lower => self.value < other.value,
        }
    }
}

impl Outcome {
    pub fn new(drill: Drill, gun: Option<String>, sensitivity: f64) -> Self {
        Outcome { drill, gun, sensitivity, shots: 0, hits: 0, cleared: 0, firsts: 0, miss: 0.0, flicks: 0, low: 0, sprays: Default::default() }
    }

    /// Its numbers, the one it is about first. Those of the Hand page are
    /// counted the same way and called the same.
    pub fn numbers(&self) -> Vec<Number> {
        let share = |part: u32, of: u32| (of > 0).then(|| 100.0 * f64::from(part) / f64::from(of));
        let number = |title, value: Option<f64>, unit, better| value.map(|value| Number { title, value, unit, better });
        let lower = Better::Lower;
        let hit = number("Shots that hit", share(self.hits, self.shots), Unit::Percent, Better::Higher);
        let miss = number("Distance from the head", (self.firsts > 0).then(|| self.miss / f64::from(self.firsts)), Unit::Degrees, lower);
        let cleared = number("Heads", Some(self.cleared.into()), Unit::Number, Better::Higher);
        let all = match self.drill {
            Drill::Spray => vec![
                number("Spray jumps per bullet", self.sprays.uneven().map(f64::from), Unit::Degrees, lower),
                // Pulling too far is as bad as too little.
                number("Climb or sink per bullet", self.sprays.climb().map(|c| f64::from(c).abs()), Unit::Degrees, lower),
                // The first version had sprays of ten bullets and another target.
                hit.filter(|_| self.shots > self.sprays.sprays * sprays::MAX_BULLETS as u32).map(|n| Number { title: IN_CIRCLE, ..n }),
            ],
            Drill::Fixes => vec![miss, cleared, hit],
            Drill::Flicks => vec![miss, number("Flicks that end low", share(self.low, self.flicks), Unit::Percent, lower), cleared, hit],
        };
        all.into_iter().flatten().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn says_what_a_run_was_like() {
        let run = Outcome { shots: 40, hits: 30, cleared: 28, firsts: 30, miss: 15.0, flicks: 20, low: 5, ..Outcome::new(Drill::Flicks, None, 1.0) };
        let texts: Vec<_> = run.numbers().iter().map(|n| (n.title, n.text())).collect();
        assert_eq!(texts, [
            ("Distance from the head", "0.50°".to_string()),
            ("Flicks that end low", "25%".into()),
            ("Heads", "28".into()),
            ("Shots that hit", "75%".into()),
        ]);
        let better = Outcome { miss: 12.0, ..run.clone() };
        assert!(better.numbers()[0].beats(&run.numbers()[0]) && !run.numbers()[0].beats(&better.numbers()[0]));
    }

    #[test]
    fn a_run_without_a_shot_has_no_shares() {
        let titles: Vec<_> = Outcome::new(Drill::Fixes, None, 1.0).numbers().iter().map(|n| n.title).collect();
        assert_eq!(titles, ["Heads"]);
        assert!(Outcome::new(Drill::Spray, None, 1.0).numbers().is_empty());
    }

    #[test]
    fn only_whole_magazines_say_how_many_were_in_the_circle() {
        let run = |shots| Outcome { shots, hits: 60, sprays: sprays::Sums { sprays: 10, steps: 90, up: 1.0, down: 0.5 }, ..Outcome::new(Drill::Spray, None, 1.0) };
        assert_eq!(run(200).numbers().last().map(|n| (n.title, n.text())), Some((IN_CIRCLE, "30%".into())));
        assert!(run(100).numbers().iter().all(|n| n.title != IN_CIRCLE));
    }

    #[test]
    fn is_saved_and_read_again() {
        let run = Outcome { sprays: sprays::Sums { sprays: 1, steps: 9, up: 1.0, down: 0.5 }, ..Outcome::new(Drill::Spray, Some("ak47".into()), 1.25) };
        let json = serde_json::to_string(&run).unwrap();
        assert_eq!(serde_json::from_str::<Outcome>(&json).unwrap(), run);
        // Whatever a later version adds is no reason to lose the run.
        assert!(serde_json::from_str::<Outcome>(r#"{"drill":"fixes","sensitivity":1.0}"#).is_ok());
    }
}
