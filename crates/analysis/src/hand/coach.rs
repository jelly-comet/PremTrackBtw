//! The hand's numbers next to players 5,000 Premier points higher, and the
//! habit to train: what each number is at each rating, whether a player's gap
//! can be luck, and the moments that show it.
//!
//! What is normal at a rating comes from `research/hand-coach/baseline.py`:
//! a straight line through the players of 109 Premier matches, read with this
//! same code. Only numbers that passed the exam on sealed matches
//! (`research/hand-coach/EXAM.md`) are here.

use super::{Hand, HandStats, keys, sprays};
use crate::trends::Unit;
use crate::weapons;

/// How much better the players are that a player is held against.
pub const HIGHER: i32 = 5000;
/// Ratings above this are too rare in the matches the lines come from.
const HIGHEST: i32 = 29_000;
/// A gap counts from this many standard errors on. So one of the numbers
/// stands out by luck in about one player of 20.
pub const SURE: f64 = 2.5;
/// Fewer events than this say nothing.
const ENOUGH: f64 = 5.0;

/// One of the hand's numbers.
pub struct Number {
    pub key: &'static str,
    pub title: &'static str,
    /// What it measures, in a sentence.
    pub about: &'static str,
    pub unit: Unit,
    pub lower_is_better: bool,
    /// What it is counted over, one and several.
    pub over: (&'static str, &'static str),
    /// The habit's name when it is worse than it should be.
    pub habit: &'static str,
    pub advice: &'static str,
    /// The least and the most a bar shows.
    pub least: f64,
    pub most: f64,
    /// The line: what it is at 0 points, and how much more per 5,000.
    at0: f64,
    per5000: f64,
    /// How far one event is from its player's mean.
    spread: f64,
    /// How far players of one rating are from each other.
    between: f64,
    /// The number and how many events it is from.
    value: fn(&HandStats) -> Option<(f64, f64)>,
    /// The moments of one match that show the habit, with what happened.
    moments: fn(&Hand) -> Vec<(i32, String)>,
}

/// The rating a player is held against: [`HIGHER`] points up, as far as the
/// lines go. `None` for a player who is beyond them.
pub fn against(rating: i32) -> Option<i32> {
    Some((rating + HIGHER).min(HIGHEST)).filter(|higher| *higher > rating)
}

fn per(sum: f64, n: u32) -> Option<(f64, f64)> {
    (n > 0).then(|| (sum / f64::from(n), n.into()))
}

/// How a shot after a run went wrong, if it left too fast.
fn too_fast(e: &keys::Event) -> Option<String> {
    let speed = format!("Shot at {:.0}% of the gun's top speed", 100.0 * e.speed);
    let early = |wait: f32| format!("{speed}, {:.0} ms before you were slow enough", -wait);
    e.fast().then(|| match e.stop {
        None => format!("{speed}, still running"),
        Some(stop) => stop.wait.filter(|w| *w <= -1.0).map_or(speed.clone(), early),
    })
}

fn waited(e: &keys::Event, over: f32) -> Option<String> {
    let wait = e.stop?.wait.filter(|w| *w > over)?;
    Some(format!("Shot {wait:.0} ms after you were slow enough"))
}

fn shots(hand: &Hand, why: impl Fn(&keys::Event) -> Option<String>) -> Vec<(i32, String)> {
    hand.shots.iter().filter_map(|e| Some((e.tick, why(e)?))).collect()
}

fn sprayed(hand: &Hand, over: f32, each: fn(&sprays::Sums) -> Option<f32>, how: &str) -> Vec<(i32, String)> {
    let far = |s: &sprays::Spray| each(&sprays::Sums::of(std::slice::from_ref(s))).filter(|d| *d > over);
    let say = |s: &sprays::Spray, d: f32| format!("{} bullets with the {}, each {d:.1}° {how}", s.bullets, weapons::display_name(&s.gun));
    hand.by_mouse().then_some(&hand.sprays).into_iter().flatten().filter_map(|s| Some((s.tick, say(s, far(s)?)))).collect()
}

pub static NUMBERS: &[Number] = &[
    Number {
        key: "fast",
        title: "Fired before slowing down",
        about: "First rifle shots after a run that left while you were still too fast to shoot straight.",
        unit: Unit::Percent,
        lower_is_better: true,
        over: ("shot", "shots"),
        habit: "You shoot before the stop",
        advice: "Press the opposite key, feel the stop, then click.",
        least: 0.0,
        most: 1.0,
        at0: 0.58188,
        per5000: -0.03894,
        spread: 0.46705,
        between: 0.16289,
        value: |h| per(h.keys.fast.into(), h.keys.shots),
        moments: |h| shots(h, too_fast),
    },
    Number {
        key: "prompt",
        title: "Fired right after stopping",
        about: "First rifle shots within 100 ms of being slow enough, before you sped up again.",
        unit: Unit::Percent,
        lower_is_better: false,
        over: ("shot", "shots"),
        habit: "You rarely shoot right on the stop",
        advice: "Make stop and shot one move: click as you come to a stand.",
        least: 0.0,
        most: 1.0,
        at0: 0.09389,
        per5000: 0.05114,
        spread: 0.43117,
        between: 0.09700,
        value: |h| per(h.keys.prompt.into(), h.keys.shots),
        moments: |h| shots(h, |e| too_fast(e).or_else(|| waited(e, keys::PROMPT_MS))),
    },
    Number {
        key: "wait",
        title: "Wait from stop to shot",
        about: "From being slow enough to the trigger, on average. Waiting for an enemy counts too.",
        unit: Unit::Millis,
        lower_is_better: true,
        over: ("stop", "stops"),
        habit: "You wait after the stop",
        advice: "Have the crosshair where the enemy will be before you stop.",
        least: 0.0,
        most: 350.0,
        at0: 197.575,
        per5000: -13.391,
        spread: 115.328,
        between: 21.252,
        value: |h| per(h.keys.wait_ms, h.keys.waits),
        moments: |h| shots(h, |e| waited(e, 150.0)),
    },
    Number {
        key: "late",
        title: "Opposite key came late",
        about: "Stops where the opposite key came more than 2 ms after you let go of the first.",
        unit: Unit::Percent,
        lower_is_better: true,
        over: ("stop", "stops"),
        habit: "You press the opposite key late",
        advice: "Press the opposite key as you let go of the first, not after.",
        least: 0.0,
        most: 1.0,
        at0: 0.36080,
        per5000: -0.03498,
        spread: 0.36164,
        between: 0.21396,
        value: |h| per(h.keys.late.into(), h.keys.counters),
        moments: |h| {
            shots(h, |e| {
                let gap = e.stop?.gap.filter(|g| *g > keys::LATE_MS)?;
                Some(format!("Opposite key {gap:.0} ms after you let go of the first"))
            })
        },
    },
    Number {
        key: "low",
        title: "Flicks that end low",
        about: "Flicks whose main movement stops more than 1° below the head.",
        unit: Unit::Percent,
        lower_is_better: true,
        over: ("flick", "flicks"),
        habit: "Your flicks end below the head",
        advice: "Keep the crosshair at head height, so that a flick only has to go sideways.",
        least: 0.0,
        most: 1.0,
        at0: 0.47241,
        per5000: -0.03711,
        spread: 0.45801,
        between: 0.11854,
        value: |h| per(h.flicks.low.into(), h.flicks.flicks),
        moments: |h| {
            let low = h.flicks().filter(|f| f.below > super::flicks::LOW);
            low.map(|f| (f.tick, format!("A {:.0}° flick that stopped {:.1}° below the head", f.size, f.below))).collect()
        },
    },
    Number {
        key: "miss",
        title: "Distance from the head",
        about: "How far the first shot after a flick is from the head, on average. Counts up to 3°.",
        unit: Unit::Degrees,
        lower_is_better: true,
        over: ("flick", "flicks"),
        habit: "Your first shots land far from the head",
        advice: "Let the flick finish on the head before you click, slower at first if it has to be.",
        least: 0.0,
        most: 3.0,
        at0: 1.81137,
        per5000: -0.06834,
        spread: 0.91968,
        between: 0.25467,
        value: |h| per(h.flicks.miss, h.flicks.flicks),
        moments: |h| {
            let far = h.flicks().filter(|f| f.miss > 2.0);
            far.map(|f| (f.tick, format!("Shot {:.1}° from the head after a {:.0}° flick", f.miss, f.size))).collect()
        },
    },
    Number {
        key: "uneven",
        title: "Spray jumps per bullet",
        about: "How far each bullet of a rifle spray lands above or below the last. 0 follows the recoil perfectly.",
        unit: Unit::Degrees,
        lower_is_better: true,
        over: ("bullet", "bullets"),
        habit: "Your sprays jump up and down",
        advice: "Spray a wall with the AK-47 and M4 and pull down evenly, without jerks.",
        least: 0.0,
        most: 1.5,
        at0: 0.73445,
        per5000: -0.04477,
        spread: 0.74283,
        between: 0.11736,
        value: |h| per(f64::from(h.sprays.up + h.sprays.down), h.sprays.steps),
        moments: |h| sprayed(h, 0.75, sprays::Sums::uneven, "above or below the last on average"),
    },
    Number {
        key: "climb",
        title: "Spray climb per bullet",
        about: "How far a rifle spray climbs with each bullet. Below 0, you pull down more than the recoil lifts.",
        unit: Unit::Degrees,
        lower_is_better: true,
        over: ("bullet", "bullets"),
        habit: "Your sprays climb",
        advice: "Pull down earlier: the recoil starts with the second bullet.",
        least: -0.6,
        most: 0.6,
        at0: 0.18024,
        per5000: -0.02361,
        spread: 0.77606,
        between: 0.12154,
        value: |h| per(f64::from(h.sprays.up - h.sprays.down), h.sprays.steps),
        moments: |h| sprayed(h, 0.3, sprays::Sums::climb, "higher than the last on average"),
    },
];

/// Where a player's number is next to that of players higher up ([`against`]).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Standing {
    pub value: f64,
    /// Events behind it.
    pub events: f64,
    /// The number at the higher rating; `None` without one to compare with.
    pub higher: Option<f64>,
    /// How far off the value can be by luck, either way.
    pub luck: f64,
    pub verdict: Verdict,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Worse than players higher up, by more than luck.
    Worse,
    /// As good as they are, as far as this many events can tell.
    WithinLuck,
    Better,
    /// Lower than theirs, but further below 0 than luck explains, where 0 is
    /// best: the player pulls sprays down too much.
    TooLow,
    TooFew,
    /// The player has no rating, or one with nobody higher to compare with.
    Unrated,
}

impl Number {
    /// What it is for the players somebody at `rating` is held [`against`].
    pub fn higher(&self, rating: i32) -> Option<f64> {
        against(rating).map(|higher| self.at0 + self.per5000 * f64::from(higher) / 5000.0)
    }

    /// `None` without a single event.
    pub fn standing(&self, stats: &HandStats, rating: Option<i32>) -> Option<Standing> {
        let (value, events) = (self.value)(stats)?;
        let higher = rating.and_then(|r| self.higher(r));
        let luck = SURE * self.spread / events.sqrt();
        let verdict = match higher.map(|h| if self.lower_is_better { value - h } else { h - value }) {
            None => Verdict::Unrated,
            Some(_) if events < ENOUGH => Verdict::TooFew,
            Some(gap) if gap >= luck => Verdict::Worse,
            // A number that goes below 0 is best at 0.
            Some(gap) if gap <= -luck && self.least < 0.0 && value <= -luck => Verdict::TooLow,
            Some(gap) if gap <= -luck => Verdict::Better,
            Some(_) => Verdict::WithinLuck,
        };
        Some(Standing { value, events, higher, luck, verdict })
    }

    /// The moments of a match that show the habit, in tick order: the tick and what happened.
    pub fn moments(&self, hand: &Hand) -> Vec<(i32, String)> {
        (self.moments)(hand)
    }
}

/// The habit to train: of the numbers that are worse than those of players
/// higher up by more than luck, the one with the widest gap, measured by how
/// far players of one rating differ in it.
pub fn habit(stats: &HandStats, rating: Option<i32>) -> Option<(&'static Number, Standing)> {
    habits(stats, rating).into_iter().next()
}

/// Every number that is worse than players higher up by more than luck, the widest gap first.
pub fn habits(stats: &HandStats, rating: Option<i32>) -> Vec<(&'static Number, Standing)> {
    behind(stats, rating, Verdict::Worse)
}

/// Without a [`habit`]: the number furthest behind players higher up, though
/// the gap can be luck. `None` if they are behind in nothing.
pub fn nearest(stats: &HandStats, rating: Option<i32>) -> Option<(&'static Number, Standing)> {
    behind(stats, rating, Verdict::WithinLuck).into_iter().next()
}

fn behind(stats: &HandStats, rating: Option<i32>, which: Verdict) -> Vec<(&'static Number, Standing)> {
    let gap = |n: &Number, s: &Standing| {
        let behind = s.value - s.higher.unwrap_or(s.value);
        (if n.lower_is_better { behind } else { -behind }) / n.between
    };
    let standings = NUMBERS.iter().filter_map(|n| Some((n, n.standing(stats, rating)?)));
    let mut behind: Vec<_> = standings.filter(|(n, s)| s.verdict == which && gap(n, s) > 0.0).collect();
    behind.sort_by(|a, b| gap(b.0, &b.1).total_cmp(&gap(a.0, &a.1)));
    behind
}

#[cfg(test)]
mod tests {
    use super::*;

    fn number(key: &str) -> &'static Number {
        NUMBERS.iter().find(|n| n.key == key).expect("a number's key")
    }

    /// 200 first shots, `fast` of them too fast, and otherwise what is normal at 20,000 points.
    fn stats(fast: u32) -> HandStats {
        HandStats { commands: 1, keys: keys::Sums { shots: 200, fast, prompt: 60, ..Default::default() }, ..Default::default() }
    }

    #[test]
    fn a_wide_gap_is_the_habit() {
        // 0.58 - 0.039 * 4 = 0.43 of the shots at 20,000 points.
        assert!((number("fast").higher(15_000).unwrap() - 0.426).abs() < 1e-3);
        let (n, s) = habit(&stats(130), Some(15_000)).expect("65% against 43%");
        assert_eq!((n.key, s.verdict, s.events), ("fast", Verdict::Worse, 200.0));
        assert!(habit(&stats(95), Some(15_000)).is_none(), "5 points more can be luck");
        assert_eq!(nearest(&stats(95), Some(15_000)).map(|(n, s)| (n.key, s.verdict)), Some(("fast", Verdict::WithinLuck)));
        assert!(nearest(&HandStats { keys: keys::Sums { shots: 200, fast: 40, prompt: 100, ..Default::default() }, ..Default::default() }, Some(15_000)).is_none(), "ahead in all");
        assert_eq!(number("fast").standing(&stats(40), Some(15_000)).map(|s| s.verdict), Some(Verdict::Better));
    }

    #[test]
    fn nothing_is_said_without_a_rating_or_events() {
        assert!(habit(&stats(200), None).is_none());
        assert_eq!(number("fast").standing(&stats(200), None).map(|s| (s.higher, s.verdict)), Some((None, Verdict::Unrated)));
        assert!(habit(&HandStats::default(), Some(15_000)).is_none());
        assert_eq!(number("low").standing(&HandStats::default(), Some(15_000)), None);
        let few = HandStats { keys: keys::Sums { shots: 4, fast: 4, ..Default::default() }, ..Default::default() };
        assert_eq!(number("fast").standing(&few, Some(15_000)).map(|s| s.verdict), Some(Verdict::TooFew));
    }

    #[test]
    fn the_comparison_stops_where_the_ratings_do() {
        assert_eq!((against(15_000), against(26_000), against(29_000), against(31_000)), (Some(20_000), Some(29_000), None, None));
        assert_eq!(number("wait").higher(24_000), number("wait").higher(28_000));
        assert!(habit(&stats(200), Some(31_000)).is_none());
        assert_eq!(number("fast").standing(&stats(200), Some(31_000)).map(|s| (s.higher, s.verdict)), Some((None, Verdict::Unrated)));
    }

    #[test]
    fn pulling_down_too_much_isnt_better() {
        let climb = |each: f32| {
            let sprays = sprays::Sums { sprays: 50, steps: 400, up: 100.0 + each.max(0.0) * 400.0, down: 100.0 - each.min(0.0) * 400.0 };
            number("climb").standing(&HandStats { sprays, ..Default::default() }, Some(15_000)).map(|s| s.verdict)
        };
        assert_eq!(climb(-0.3), Some(Verdict::TooLow));
        assert_eq!(climb(-0.03), Some(Verdict::Better), "as good as 0");
        assert_eq!(climb(0.3), Some(Verdict::Worse));
    }

    #[test]
    fn moments_say_what_happened() {
        let stop = keys::Stop { key: 8, began: 90.0, gap: Some(31.0), held: None, wait: Some(-12.4) };
        let shot = |tick, speed, stop| keys::Event { tick, when: 0.0, speed, stop };
        let slow = keys::Stop { wait: Some(180.0), gap: Some(0.0), ..stop };
        let flick = super::super::flicks::Flick { tick: 900, target: 2, size: 9.0, past: 0.0, below: 1.8, miss: 0.5, after: 0.0 };
        let hand = Hand { shots: vec![shot(100, 0.62, Some(stop)), shot(500, 0.1, Some(slow)), shot(700, 1.0, None)], flicks: vec![flick], ..Default::default() };
        let of = |key: &str| number(key).moments(&hand);
        assert_eq!(of("fast"), [(100, "Shot at 62% of the gun's top speed, 12 ms before you were slow enough".into()), (700, "Shot at 100% of the gun's top speed, still running".into())]);
        assert_eq!(of("late"), [(100, "Opposite key 31 ms after you let go of the first".into())]);
        assert_eq!(of("wait"), [(500, "Shot 180 ms after you were slow enough".into())]);
        assert_eq!(of("prompt").len(), 3);
        assert_eq!(of("low"), [(900, "A 9° flick that stopped 1.8° below the head".into())]);
        // About the mouse, so not for a view the mouse doesn't explain.
        let turned = Hand { mouse: Some(false), ..hand };
        assert_eq!((number("low").moments(&turned).len(), number("fast").moments(&turned).len()), (0, 2));
    }
}
