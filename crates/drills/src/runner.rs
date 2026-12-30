//! Someone else who runs from side to side, by the game's own walking.

use cs2_analysis::hand::keys::Walker;
use cs2_analysis::inputs::button;

use crate::session::Random;

/// The game's ticks a second.
const TICKS: f64 = 64.0;
/// How long someone who dodges runs one way, in seconds, and how far from
/// where they began they stay, about, in game units.
const RUNS: std::ops::Range<f64> = 0.25..0.9;
const REACH: f64 = 110.0;
/// About how fast they get along, with the turns.
const PACE: f64 = 170.0;
/// How long a run is planned ahead: longer than any drill.
const PLANNED: f64 = 70.0;

pub(crate) struct Runner {
    walker: Walker,
    /// When it began, in seconds, and where, to the left.
    began: f64,
    from: f64,
    /// The keys still to press and let go, last first, in seconds from there.
    keys: Vec<(f64, u64, bool)>,
}

/// The keys to run left (1) and right (-1).
fn key(side: f64) -> u64 {
    if side > 0.0 { button::LEFT } else { button::RIGHT }
}

impl Runner {
    fn new(began: f64, from: f64, mut keys: Vec<(f64, u64, bool)>) -> Self {
        keys.reverse();
        Runner { walker: Walker::new("ak47"), began, from, keys }
    }

    /// Runs left and right, and stands for a moment now and then.
    pub fn dodging(began: f64, from: f64, random: &mut Random) -> Self {
        let (mut at, mut place, mut keys) = (0.0, 0.0, Vec::new());
        let mut side = if random.below(2) == 0 { 1.0 } else { -1.0 };
        while at < PLANNED {
            // Back at the latest where it gets too far.
            let far = (REACH - side * place) / PACE;
            let long = random.within(RUNS).min(far.max(RUNS.start));
            keys.push((at, key(side), true));
            at += long;
            place += side * long * PACE;
            keys.push((at, key(side), false));
            if random.below(4) == 0 {
                at += random.within(0.15..0.4);
            }
            side = -side;
        }
        Self::new(began, from, keys)
    }

    /// Runs out to one side after `wait` seconds, and back after `out` more.
    pub fn peeking(began: f64, from: f64, side: f64, wait: f64, out: f64) -> Self {
        let back = wait + out;
        Self::new(began, from, vec![(wait, key(side), true), (back, key(side), false), (back, key(-side), true)])
    }

    /// How far left they are at `now`, which only goes on.
    pub fn at(&mut self, now: f64) -> f64 {
        let since = (now - self.began).max(0.0);
        while let Some((at, key, down)) = self.keys.pop_if(|k| k.0 <= since) {
            self.walker.step(at * TICKS, key, down);
        }
        self.walker.advance(since * TICKS);
        self.from + self.walker.at(since * TICKS).0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dodges_without_running_off() {
        for seed in 1..40 {
            let mut runner = Runner::dodging(5.0, 100.0, &mut Random::new(seed * 7919));
            let places: Vec<f64> = (0..60 * 144).map(|i| runner.at(5.0 + f64::from(i) / 144.0)).collect();
            assert_eq!(places[0], 100.0);
            assert!(places.iter().all(|p| (p - 100.0).abs() < 2.0 * REACH), "seed {seed}");
            let fastest = places.windows(2).map(|p| (p[1] - p[0]).abs() * 144.0).fold(0.0, f64::max);
            assert!((150.0..216.0).contains(&fastest), "seed {seed}: {fastest}");
            let turns = places.windows(3).filter(|p| (p[1] - p[0]) * (p[2] - p[1]) < 0.0).count();
            assert!(turns > 40, "seed {seed}: {turns}");
        }
    }

    #[test]
    fn peeks_and_goes_back() {
        let mut runner = Runner::peeking(1.0, 120.0, 1.0, 2.0, 0.9);
        assert_eq!(runner.at(2.9), 120.0);
        let far = runner.at(3.95);
        assert!((230.0..320.0).contains(&far), "{far}");
        assert!(runner.at(5.0) < 180.0);
    }
}
