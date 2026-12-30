//! Which drills to recommend for what a player is weak in.

use cs2_analysis::hand::coach::Number;
use cs2_cli::skills::{FAMILIES, Family, FamilyScore, GROUP};
use cs2_drills::Drill;

/// Better than fewer than this many percent of the others is a weakness: up
/// to here a skill area is called poor or subpar.
const WEAK: f64 = 40.0;
/// More reasons for one drill say nothing new.
const REASONS: usize = 2;

/// A drill to train, and why.
#[derive(Debug, Clone, PartialEq)]
pub struct Advice {
    pub drill: Drill,
    pub why: Vec<String>,
}

/// The drill that trains one of the hand's numbers
/// ([`cs2_analysis::hand::coach::NUMBERS`]), by its key, if there is one.
pub fn drill_for_number(key: &str) -> Option<Drill> {
    match key {
        "uneven" | "climb" => Some(Drill::Spray),
        "miss" => Some(Drill::Fixes),
        "low" => Some(Drill::Flicks),
        "fast" | "prompt" | "wait" | "late" => Some(Drill::Strafes),
        _ => None,
    }
}

/// The drill that trains a skill area, by its key, if there is one. Most of
/// what isn't aim can't be trained in an empty room.
fn drill_for_skill(key: &str) -> Option<Drill> {
    match key {
        "holding" | "reaction" => Some(Drill::Angles),
        "peeking" | "counter_strafing" => Some(Drill::Strafes),
        "headshots" | "flicks" => Some(Drill::Flicks),
        "first_bullet" => Some(Drill::Fixes),
        "spray" => Some(Drill::Spray),
        _ => None,
    }
}

/// The drill for a skill area the player is weak in, if there is one.
pub fn drill_for(f: &FamilyScore) -> Option<Drill> {
    drill_for_skill(f.family.key).filter(|_| f.percentile < WEAK)
}

/// The drill that trains the metric with this key, if there is one.
pub fn drill_for_metric(key: &str) -> Option<Drill> {
    let of_family = |f: &Family| drill_for_skill(f.key).filter(|_| f.metrics.contains(&key));
    // The hand's own numbers say more exactly what to train.
    key.strip_prefix("hand_").and_then(drill_for_number).or_else(|| FAMILIES.iter().find_map(of_family))
}

/// The drills for the `habits` of the hand, which are held against better
/// players, and then for the weak skill areas, both as they come.
pub fn advice(habits: &[&Number], families: &[FamilyScore]) -> Vec<Advice> {
    let habits = habits.iter().filter_map(|n| Some((drill_for_number(n.key)?, n.habit.to_string())));
    let weak = |f: &FamilyScore| Some((drill_for(f)?, format!("{}: better than {:.0}% of the {GROUP}", f.family.title, f.percentile)));
    let mut out: Vec<Advice> = Vec::new();
    for (drill, why) in habits.chain(families.iter().filter_map(weak)) {
        match out.iter_mut().find(|a| a.drill == drill) {
            Some(known) if known.why.len() < REASONS => known.why.push(why),
            Some(_) => {}
            None => out.push(Advice { drill, why: vec![why] }),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::hand::coach::NUMBERS;

    fn scored(key: &str, percentile: f64) -> FamilyScore {
        let family = FAMILIES.iter().find(|f| f.key == key).expect("a skill area");
        FamilyScore { family, percentile, previous_percentile: None }
    }

    #[test]
    fn habits_come_first_and_each_drill_once() {
        let low = NUMBERS.iter().find(|n| n.key == "low").unwrap();
        let families = [scored("trading", 5.0), scored("reaction", 12.0), scored("holding", 20.0), scored("flicks", 30.0), scored("spray", 45.0)];
        let advice = advice(&[low], &families);
        // Trading has no drill, and spray control is no weakness.
        assert_eq!(advice.iter().map(|a| a.drill).collect::<Vec<_>>(), [Drill::Flicks, Drill::Angles]);
        assert_eq!(advice[0].why, [low.habit, "Flicks: better than 30% of the players in your matches"]);
        assert_eq!(advice[1].why.len(), 2);
    }

    #[test]
    fn a_skill_with_a_drill_is_a_skill_area() {
        for key in ["holding", "reaction", "peeking", "counter_strafing", "headshots", "flicks", "first_bullet", "spray"] {
            assert!(drill_for(&scored(key, 0.0)).is_some(), "{key}");
        }
        assert_eq!(drill_for(&scored("utility", 0.0)), None);
    }

    #[test]
    fn a_metric_has_the_drill_of_its_number_or_skill_area() {
        assert_eq!(drill_for_metric("hand_miss"), Some(Drill::Fixes));
        assert_eq!(drill_for_metric("ttd"), Some(Drill::Angles));
        assert_eq!(drill_for_metric("trade_kills"), None);
        for key in ["uneven", "climb", "miss", "low", "fast", "prompt", "wait", "late"] {
            assert!(drill_for_number(key).is_some() && NUMBERS.iter().any(|n| n.key == key), "{key}");
        }
    }
}
