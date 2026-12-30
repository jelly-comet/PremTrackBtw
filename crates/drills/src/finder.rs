//! Which sensitivity a player does best with, from short rounds of flicks at
//! several of them.
//!
//! The differences are small, and how a round goes is mostly up to luck and to
//! how warm the player is. So each sensitivity has three rounds, in an order
//! that is as early as late for all of them, and the player isn't told which
//! one a round has. What counts is the time to a hit, as misses cost time too.
//! A curve through all rounds then says where that is shortest, and how sure
//! that is; what gets better or worse in the course of a run is taken out.

use serde::{Deserialize, Serialize};

use crate::session::Random;

/// The sensitivities tried, in octaves from the player's own: from 0.62 to 1.62 times it.
const STEPS: [f64; 5] = [LEAST, -0.35, 0.0, 0.35, MOST];
pub const LEAST: f64 = -0.7;
pub const MOST: f64 = 0.7;
/// How many rounds each of them has, and all of them together.
const EACH: usize = 3;
pub const ROUNDS: usize = STEPS.len() * EACH;
/// How long a round is and the rest before it, in seconds.
pub const ROUND: f64 = 20.0;
pub const REST: f64 = 3.0;
/// The first hits of a round don't count: the hand is still finding its way.
pub const FIRST: u32 = 2;
/// A hit that takes longer counts as this many seconds: the player looked away.
const LONGEST: f64 = 4.0;
/// How far off the best sensitivity may be to name it, in octaves: 11%.
const SURE: f64 = 0.15;

/// One round, as it is saved.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
pub struct Round {
    pub sensitivity: f64,
    /// Hits that count, and the logarithms of the seconds each took, added up.
    pub hits: u32,
    pub logs: f64,
}

impl Round {
    pub fn hit(&mut self, seconds: f64) {
        self.hits += 1;
        self.logs += seconds.clamp(0.05, LONGEST).ln();
    }
}

/// How much faster than their own the player turns in each round: every
/// sensitivity once, then all in the opposite order, then once more.
pub(crate) fn factors(random: &mut Random) -> Vec<f64> {
    let mut mixed = || {
        let mut steps = STEPS;
        for i in (1..steps.len()).rev() {
            steps.swap(i, random.below(i + 1));
        }
        steps
    };
    let (first, last) = (mixed(), mixed());
    first.iter().chain(first.iter().rev()).chain(&last).map(|s| s.exp2()).collect()
}

/// What the rounds say.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Verdict {
    /// Luck alone could make these differences.
    Unclear,
    /// The best is about the player's own.
    Keep,
    /// The best, and from where to where it can be.
    Try { best: f64, from: f64, to: f64 },
    /// The best is below or above all that were tried.
    Lower,
    Higher,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Found {
    /// The player's own sensitivity.
    pub own: f64,
    /// How many runs it is from.
    pub runs: usize,
    /// Each sensitivity tried, from the lowest, and the seconds a hit took with it.
    pub tried: Vec<(f64, f64)>,
    pub verdict: Verdict,
}

/// What the rounds of these runs say, newest first. Only those around the same
/// sensitivity as the newest count: with another one, the mouse may be set
/// another way as well.
pub fn find<'a>(runs: impl IntoIterator<Item = (f64, &'a [Round])>) -> Option<Found> {
    let mut runs = runs.into_iter().filter(|(_, rounds)| rounds.iter().any(|r| r.hits > 0)).peekable();
    let own = runs.peek()?.0;
    let runs: Vec<&[Round]> = runs.filter(|(of, _)| same(*of, own)).map(|r| r.1).collect();
    let mut tried: Vec<Round> = Vec::new();
    for round in runs.iter().flat_map(|r| r.iter()).filter(|r| r.hits > 0) {
        match tried.iter_mut().find(|t| same(t.sensitivity, round.sensitivity)) {
            Some(known) => (known.hits, known.logs) = (known.hits + round.hits, known.logs + round.logs),
            None => tried.push(*round),
        }
    }
    tried.sort_by(|a, b| a.sensitivity.total_cmp(&b.sensitivity));
    let tried = tried.iter().map(|t| (t.sensitivity, (t.logs / f64::from(t.hits)).exp())).collect();
    Some(Found { own, runs: runs.len(), tried, verdict: verdict(own, &runs) })
}

/// Whether two sensitivities are the same, but for how they were rounded.
pub fn same(a: f64, b: f64) -> bool {
    (a / b - 1.0).abs() < 1e-3
}

fn verdict(own: f64, runs: &[&[Round]]) -> Verdict {
    if let Some(([slope, bend], [[ss, sb], [_, bb]])) = fit::<2>(own, runs).filter(|(k, var)| k[1] > 2.0 * var[1][1].sqrt()) {
        let best = -slope / (2.0 * bend);
        // How much it moves with the slope and with the bend.
        let (by_slope, by_bend) = (-1.0 / (2.0 * bend), slope / (2.0 * bend * bend));
        let off = (by_slope * by_slope * ss + 2.0 * by_slope * by_bend * sb + by_bend * by_bend * bb).sqrt();
        let [from, to] = [best - 2.0 * off, best + 2.0 * off];
        return match () {
            _ if to < LEAST => Verdict::Lower,
            _ if from > MOST => Verdict::Higher,
            _ if off > SURE => Verdict::Unclear,
            _ if from <= 0.0 && 0.0 <= to => Verdict::Keep,
            _ => Verdict::Try { best: own * best.exp2(), from: own * from.exp2(), to: own * to.exp2() },
        };
    }
    // No best in between, but perhaps it only gets better to one side.
    match fit::<1>(own, runs) {
        Some(([slope], [[var]])) if slope > 3.0 * var.sqrt() => Verdict::Lower,
        Some(([slope], [[var]])) if slope < -3.0 * var.sqrt() => Verdict::Higher,
        _ => Verdict::Unclear,
    }
}

/// The curve through the rounds that is off least: its slope, and with `N` of
/// 2 its bend, by octaves from `own`, and how these vary together. Each run
/// has a level and a steady change of its own.
fn fit<const N: usize>(own: f64, runs: &[&[Round]]) -> Option<([f64; N], [[f64; N]; N])> {
    let size = N + 2 * runs.len();
    let mut rows: Vec<(Vec<f64>, f64)> = Vec::new();
    for (run, rounds) in runs.iter().enumerate() {
        for (i, round) in rounds.iter().enumerate().filter(|(_, r)| r.hits > 0) {
            let x = (round.sensitivity / own).log2();
            let mut row = vec![0.0; size];
            (0..N).for_each(|k| row[k] = x.powi(k as i32 + 1));
            (row[N + 2 * run], row[N + 2 * run + 1]) = (1.0, i as f64 / ROUNDS as f64);
            rows.push((row, round.logs / f64::from(round.hits)));
        }
    }
    let free = rows.len().checked_sub(size).filter(|free| *free >= 5)?;
    let sums: Vec<Vec<f64>> = (0..size).map(|a| (0..size).map(|b| rows.iter().map(|(r, _)| r[a] * r[b]).sum()).collect()).collect();
    let inverse = invert(sums)?;
    let with: Vec<f64> = (0..size).map(|a| rows.iter().map(|(r, y)| r[a] * y).sum()).collect();
    let k: Vec<f64> = inverse.iter().map(|row| row.iter().zip(&with).map(|(i, w)| i * w).sum()).collect();
    let off = |(row, y): &(Vec<f64>, f64)| y - row.iter().zip(&k).map(|(r, k)| r * k).sum::<f64>();
    let variance = rows.iter().map(|row| off(row).powi(2)).sum::<f64>() / free as f64;
    Some((std::array::from_fn(|a| k[a]), std::array::from_fn(|a| std::array::from_fn(|b| inverse[a][b] * variance))))
}

/// The inverse of a square matrix, if it has one.
fn invert(mut m: Vec<Vec<f64>>) -> Option<Vec<Vec<f64>>> {
    let n = m.len();
    for (i, row) in m.iter_mut().enumerate() {
        row.extend((0..n).map(|k| f64::from(u8::from(k == i))));
    }
    for i in 0..n {
        let pivot = (i..n).max_by(|&a, &b| m[a][i].abs().total_cmp(&m[b][i].abs()))?;
        m.swap(i, pivot);
        let by = m[i][i];
        if by.abs() < 1e-9 {
            return None;
        }
        m[i].iter_mut().for_each(|v| *v /= by);
        let row = m[i].clone();
        for (_, other) in m.iter_mut().enumerate().filter(|(k, _)| *k != i) {
            let by = other[i];
            other.iter_mut().zip(&row).for_each(|(v, r)| *v -= by * r);
        }
    }
    Some(m.into_iter().map(|row| row[n..].to_vec()).collect())
}

impl Found {
    /// What it comes to, in words.
    pub fn text(&self) -> String {
        let runs = if self.runs == 1 { "one run".to_string() } else { format!("{} runs", self.runs) };
        let own = short(self.own);
        match self.verdict {
            Verdict::Unclear => format!("Not clear yet after {runs}: luck alone could make these differences. Runs add up, so play it again another time."),
            Verdict::Keep => format!("Keep {own}. After {runs}, the best is about there."),
            Verdict::Try { best, from, to } => format!("Try {}. After {runs}, the best is between {} and {}, and yours is {own}.", short(best), short(from), short(to)),
            Verdict::Lower => format!("Try a lower one. After {runs}, you did better the lower it was, so the best is well below {own}."),
            Verdict::Higher => format!("Try a higher one. After {runs}, you did better the higher it was, so the best is well above {own}."),
        }
    }
}

/// A sensitivity with two decimals, as the game's menu shows it.
pub fn short(sensitivity: f64) -> String {
    crate::trimmed(sensitivity, 2)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Runs of someone who is best at `best` octaves from their own 1.25:
    /// `bend` slower one octave away, gets faster during a run, and whose
    /// rounds go up and down by `luck`.
    fn play(runs: usize, best: f64, bend: f64, luck: f64, random: &mut Random) -> Vec<Vec<Round>> {
        // About a normal distribution.
        let chance = |random: &mut Random| (0..12).map(|_| random.within(0.0..1.0)).sum::<f64>() - 6.0;
        let run = |random: &mut Random| {
            let rounds = factors(random);
            let round = |(i, factor): (usize, &f64)| {
                let log = -0.3 + bend * (factor.log2() - best).powi(2) - 0.1 * i as f64 / ROUNDS as f64 + luck * chance(random);
                Round { sensitivity: 1.25 * factor, hits: 20, logs: 20.0 * log }
            };
            rounds.iter().enumerate().map(round).collect()
        };
        (0..runs).map(|_| run(random)).collect()
    }

    fn found(runs: &[Vec<Round>]) -> Found {
        find(runs.iter().map(|r| (1.25, r.as_slice()))).unwrap()
    }

    #[test]
    fn every_sensitivity_has_its_rounds_early_and_late() {
        let all = factors(&mut Random::new(3));
        assert_eq!(all.len(), ROUNDS);
        for step in STEPS {
            let at: Vec<_> = (0..ROUNDS).filter(|&i| (all[i].log2() - step).abs() < 1e-9).collect();
            assert_eq!(at.len(), EACH, "{at:?}");
            assert_eq!(at[0] + at[1], 2 * STEPS.len() - 1, "as early as late");
        }
        assert_ne!(all, factors(&mut Random::new(4)));
    }

    #[test]
    fn finds_what_is_best_without_luck() {
        let random = &mut Random::new(5);
        let there = found(&play(1, 0.3, 0.2, 1e-6, random));
        let Verdict::Try { best, .. } = there.verdict else { panic!("{there:?}") };
        assert!((best - 1.25 * 0.3f64.exp2()).abs() < 0.01, "{best}");
        assert_eq!(there.tried.len(), 5);
        assert!(there.text().starts_with("Try 1.54. After one run"), "{}", there.text());
        assert_eq!(found(&play(1, 0.0, 0.2, 1e-4, random)).verdict, Verdict::Keep);
        assert_eq!(found(&play(1, -3.0, 0.2, 0.01, random)).verdict, Verdict::Lower);
        assert_eq!(found(&play(1, 3.0, 0.2, 0.01, random)).verdict, Verdict::Higher);
    }

    #[test]
    fn luck_is_seldom_taken_for_a_better_one() {
        let random = &mut Random::new(6);
        let mut wrong = |runs, bend| {
            let sends_away = |v| !matches!(v, Verdict::Unclear | Verdict::Keep);
            (0..400).filter(|_| sends_away(found(&play(runs, 0.0, bend, 0.08, random)).verdict)).count()
        };
        // One in twenty is what twice the error means.
        for (runs, bend) in [(1, 0.0), (1, 0.15), (4, 0.0), (4, 0.15)] {
            let wrong = wrong(runs, bend);
            assert!(wrong <= 32, "{wrong} of 400 with {runs} runs and a bend of {bend}");
        }
    }

    #[test]
    fn runs_add_up() {
        let random = &mut Random::new(7);
        let mut near = |runs| {
            let is_near = |v| matches!(v, Verdict::Try { best, .. } if ((best / 1.25).log2() - 0.45).abs() < 0.2);
            (0..200).filter(|_| is_near(found(&play(runs, 0.45, 0.25, 0.08, random)).verdict)).count()
        };
        let (one, five) = (near(1), near(5));
        assert!(five > 150 && one < five, "{one} and {five} of 200");
    }

    #[test]
    fn only_runs_around_the_same_sensitivity_count() {
        let runs = play(3, 0.3, 0.2, 0.01, &mut Random::new(8));
        let of = [1.25, 1.25, 0.9];
        let found = find(of.into_iter().zip(runs.iter().map(Vec::as_slice))).unwrap();
        assert_eq!((found.own, found.runs), (1.25, 2));
        assert_eq!(find([(1.25, [Round::default()].as_slice())]), None);
        assert_eq!((short(1.0), short(1.254), short(0.9)), ("1".into(), "1.25".into(), "0.9".into()));
    }
}
