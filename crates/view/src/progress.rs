//! How a drill of the trainer goes from run to run.

use cs2_analysis::trends::{Better, Unit};
use cs2_drills::{Drill, Number};
use cs2_store::Training;

/// How many runs an average is over: one run alone is too much up to luck.
pub const ROLLING: usize = 5;

/// One number of a drill over its runs.
#[derive(Debug, Clone, PartialEq)]
pub struct Progress {
    pub title: &'static str,
    pub unit: Unit,
    pub better: Better,
    /// Oldest first.
    pub runs: Vec<Run>,
    /// The best single run's.
    pub best: Number,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Run {
    /// When it ended, in unix seconds.
    pub at: i64,
    pub sensitivity: f64,
    pub value: f64,
    /// Over this run and up to [`ROLLING`] − 1 before it.
    pub average: f64,
}

/// Every number of `drill` over `trainings`, newest first, in the order a run
/// shows them. A spray's are only of runs with `gun`.
pub fn progress(trainings: &[Training], drill: Drill, gun: &str) -> Vec<Progress> {
    let of_gun = |t: &&Training| t.outcome.gun.as_deref().is_none_or(|g| g == gun);
    let mut all: Vec<Progress> = Vec::new();
    for t in trainings.iter().rev().filter(|t| t.outcome.drill == drill).filter(of_gun) {
        for number in t.outcome.numbers() {
            let run = |average| Run { at: t.at, sensitivity: t.outcome.sensitivity, value: number.value, average };
            let Some(known) = all.iter_mut().find(|p| p.title == number.title) else {
                let Number { title, unit, better, value } = number;
                all.push(Progress { title, unit, better, runs: vec![run(value)], best: number });
                continue;
            };
            let before = known.runs.iter().rev().take(ROLLING - 1).map(|r| r.value);
            let count = 1 + before.len();
            let average = (number.value + before.sum::<f64>()) / count as f64;
            known.runs.push(run(average));
            if number.beats(&known.best) {
                known.best = number;
            }
        }
    }
    all
}

impl Progress {
    /// The average of the newest runs.
    pub fn now(&self) -> Number {
        self.number(self.runs.last().map_or(self.best.value, |r| r.average))
    }

    /// The average of the first [`ROLLING`] runs, once there are as many
    /// others to hold against it.
    pub fn at_first(&self) -> Option<Number> {
        (self.runs.len() >= 2 * ROLLING).then(|| self.number(self.runs[ROLLING - 1].average))
    }

    fn number(&self, value: f64) -> Number {
        Number { value, ..self.best }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_drills::Outcome;

    /// Runs with this many degrees from the head, the first one played first.
    fn runs(misses: &[f64]) -> Vec<Training> {
        let run = |(at, miss): (usize, &f64)| Training {
            at: at as i64,
            outcome: Outcome { shots: 1, firsts: 1, miss: *miss, ..Outcome::new(Drill::Fixes, None, 1.25) },
        };
        misses.iter().enumerate().map(run).rev().collect()
    }

    #[test]
    fn a_number_is_followed_from_the_first_run_on() {
        let all = progress(&runs(&[1.0, 0.8, 0.9, 0.5, 0.8, 0.6]), Drill::Fixes, "ak47");
        assert_eq!(all.iter().map(|p| p.title).collect::<Vec<_>>(), ["Distance from the head", "Heads", "Shots that hit"]);
        let miss = &all[0];
        assert_eq!(miss.runs.iter().map(|r| r.value).collect::<Vec<_>>(), [1.0, 0.8, 0.9, 0.5, 0.8, 0.6]);
        assert!((miss.runs[1].average - 0.9).abs() < 1e-9 && (miss.now().value - 0.72).abs() < 1e-9, "{miss:?}");
        assert_eq!((miss.best.value, miss.at_first()), (0.5, None));
    }

    #[test]
    fn the_first_runs_are_compared_once_there_are_ten() {
        let mut misses = vec![1.0; 5];
        misses.extend([0.5; 5]);
        let miss = progress(&runs(&misses), Drill::Fixes, "ak47").remove(0);
        assert_eq!(miss.at_first().map(|n| n.value), Some(1.0));
        assert!(miss.now().beats(&miss.at_first().unwrap()));
    }

    #[test]
    fn each_gun_and_drill_is_followed_by_itself() {
        let mut all = runs(&[1.0]);
        let sprays = cs2_analysis::hand::sprays::Sums { sprays: 1, steps: 9, up: 1.8, down: 0.9 };
        let spray = |gun: &str| {
            let outcome = Outcome { shots: 10, hits: 5, sprays, ..Outcome::new(Drill::Spray, Some(gun.into()), 1.0) };
            Training { at: 9, outcome }
        };
        all.extend([spray("ak47"), spray("famas"), spray("ak47")]);
        assert_eq!(progress(&all, Drill::Spray, "ak47")[0].runs.len(), 2);
        assert!(progress(&all, Drill::Spray, "galilar").is_empty() && progress(&all, Drill::Flicks, "ak47").is_empty());
    }
}
