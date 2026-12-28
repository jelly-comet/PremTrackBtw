//! Percentiles and focus areas: how your recent matches rank against a group
//! of players, and which skills to work on first.
//!
//! A percentile here is the share of the group's single matches you beat
//! with your pooled recent value (ties count half). Single matches spread
//! wider than a 10-match average, so percentiles lean towards the middle:
//! "better than 80%" is a real strength.

use std::ops::Range;

use anyhow::Result;
use cs2_analysis::{Area, PlayerReport};
use cs2_analysis::trends::{Better, METRICS, Metric};
use cs2_store::Store;

/// Fewer group values than this and a percentile means little.
pub const MIN_GROUP_SAMPLES: usize = 20;

/// A skill area to work on, made of related metrics.
pub struct Family {
    pub key: &'static str,
    /// The skill area all its metrics are in.
    pub area: Area,
    pub title: &'static str,
    /// What it measures, in a sentence.
    pub what: &'static str,
    pub metrics: &'static [&'static str],
    pub advice: &'static [&'static str],
}

pub static FAMILIES: &[Family] = &[
    Family {
        key: "crosshair",
        area: Area::Aim,
        title: "Crosshair placement",
        what: "How far your crosshair is from an enemy's head when they come into view.",
        metrics: &["crosshair", "crosshair_good"],
        advice: &[
            "Clear angles with your crosshair at head height, aimed where an enemy would appear rather than at the wall in front of you.",
            "Play prefire maps for your main maps for 10 minutes before you queue.",
            "Watch a few rounds of your own demo and pause when an enemy appears: how far did you have to flick?",
        ],
    },
    Family {
        key: "holding",
        area: Area::Aim,
        title: "Holding angles",
        what: "Whether your crosshair is on the angle when you hold still and an enemy steps out.",
        metrics: &["angle_hold"],
        advice: &[
            "Aim at the edge an enemy steps out from, at head height, with a little room to react.",
            "Hold one angle at a time: aiming between two spots means a flick to either.",
            "After you look somewhere else, put the crosshair back on the edge before you relax.",
        ],
    },
    Family {
        key: "peeking",
        area: Area::Aim,
        title: "Peeking",
        what: "Whether you swing out across the enemy's view, with the crosshair already where they stand.",
        metrics: &["angle_peek", "peek_across"],
        advice: &[
            "Before you step out, put the crosshair where the enemy's head will be, not on the edge of the wall.",
            "Strafe out sideways past the edge, stop, then shoot. Running forward round a corner gives them an easy target.",
            "Shift-walk to stay quiet on the way there; at the edge, commit to the swing.",
        ],
    },
    Family {
        key: "reaction",
        area: Area::Aim,
        title: "Reaction and time to damage",
        what: "How quickly you shoot and land damage after an enemy appears.",
        metrics: &["reaction", "ttd"],
        advice: &[
            "Warm up for 10 minutes on fast first shots (Aim Botz or an aim trainer), not big flicks.",
            "Better crosshair placement cuts time to damage more than raw reflexes do.",
            "Hold one angle at a time and commit to it instead of checking several.",
        ],
    },
    Family {
        key: "headshots",
        area: Area::Aim,
        title: "Headshots",
        what: "How many of your hits and kills are headshots.",
        metrics: &["head_hits", "hs_kills"],
        advice: &[
            "Keep your crosshair at head height while moving; most body shots start from aiming at chest level.",
            "Play a few minutes of headshot-only deathmatch each session.",
        ],
    },
    Family {
        key: "flicks",
        area: Area::Aim,
        title: "Flicks",
        what: "Where your aim is when a flick ends, and when you shoot.",
        metrics: &["hand_low", "hand_miss"],
        advice: &[
            "Keep the crosshair at head height, so that a flick only has to go sideways.",
            "Let the flick finish on the head before you click, slower at first if it has to be.",
        ],
    },
    Family {
        key: "first_bullet",
        area: Area::Aim,
        title: "First-bullet accuracy",
        what: "How often your opening shots hit.",
        metrics: &["first_shot_accuracy", "spotted_accuracy", "accuracy"],
        advice: &[
            "Stand completely still for the first bullet, and tap or burst at range instead of spraying.",
            "Practise one-taps at mid range in Aim Botz.",
        ],
    },
    Family {
        key: "spray",
        area: Area::Aim,
        title: "Spray control",
        what: "How many bullets land after the third in a spray.",
        metrics: &["spray_accuracy", "hand_uneven"],
        advice: &[
            "Learn the first 10 bullets of the AK-47 and M4 patterns on a recoil map.",
            "Spray at close range only; burst or tap at range.",
        ],
    },
    Family {
        key: "counter_strafing",
        area: Area::Movement,
        title: "Counter-strafing",
        what: "Whether you've stopped moving when you shoot.",
        metrics: &["counter_strafe", "moving_first_shots", "hand_fast", "hand_prompt", "hand_late"],
        advice: &[
            "Press the opposite movement key the moment you let go of the first, and shoot right after you stop.",
            "Drill strafe, stop, shoot in Aim Botz or a counter-strafe map until it's automatic.",
        ],
    },
    Family {
        key: "openings",
        area: Area::Positioning,
        title: "Opening duels",
        what: "How often you win the first fight of a round.",
        metrics: &["opening_win"],
        advice: &[
            "Take first contact with an edge: utility, a teammate ready to trade, or an unusual angle.",
            "Don't dry wide-peek known angles; jiggle-peek for information first.",
        ],
    },
    Family {
        key: "angles",
        area: Area::Positioning,
        title: "Angles you are open to",
        what: "How often you fight someone you weren't looking at, or in view of several enemies at once.",
        metrics: &["angle_unwatched", "angle_exposed"],
        advice: &[
            "Before you hold a spot, ask from where you can be seen: one entrance is a good spot, two is not.",
            "Clear corners one at a time, near ones first, instead of walking into the middle of a site.",
            "Turn your back only on what a teammate watches or what you have just cleared.",
        ],
    },
    Family {
        key: "trading",
        area: Area::Positioning,
        title: "Trading",
        what: "Whether you and your teammates avenge each other's deaths.",
        metrics: &["traded_deaths", "trade_kills", "close_deaths_traded"],
        advice: &[
            "Stay close enough to a teammate to swing their killer within a second or two.",
            "When a teammate takes a fight, pre-aim where their opponent will be.",
        ],
    },
    Family {
        key: "flashes",
        area: Area::Utility,
        title: "Flashbangs",
        what: "Whether your flashes blind enemies and set up kills, not teammates.",
        metrics: &["flash_efficiency", "team_flashes", "flash_kills"],
        advice: &[
            "Learn two or three pop-flashes for each site on your main maps.",
            "Call your flashes, and throw them where teammates aren't looking.",
        ],
    },
    Family {
        key: "utility",
        area: Area::Utility,
        title: "Utility usage",
        what: "Damage from grenades, and how much utility you die holding.",
        metrics: &["utility_damage", "unused_utility", "grenades_per_round"],
        advice: &[
            "Throw your utility before a fight you might lose; don't die holding grenades.",
            "Learn one molotov and one HE spot for common holds on each map.",
        ],
    },
];

/// One metric for you against a group.
#[derive(Clone)]
pub struct Score {
    pub metric: &'static Metric,
    pub you: Option<f64>,
    pub previous: Option<f64>,
    pub group_avg: Option<f64>,
    pub percentile: Option<f64>,
    pub previous_percentile: Option<f64>,
    /// Group single matches with a value for this metric.
    pub samples: usize,
}

/// A family's standing: the mean percentile of its metrics.
#[derive(Clone)]
pub struct FamilyScore {
    pub family: &'static Family,
    pub percentile: f64,
    /// None where the matches before lack one of its metrics, or have one that
    /// your last ones lack: the two means would be of different things.
    pub previous_percentile: Option<f64>,
}

/// Every metric's score for `recent` (and `previous`, what they are compared
/// with) against `group`.
pub fn scores(recent: &[&PlayerReport], previous: &[&PlayerReport], group: &[PlayerReport]) -> Vec<Score> {
    METRICS
        .iter()
        .map(|metric| {
            let values: Vec<f64> = group.iter().filter_map(|r| metric.aggregate([r])).collect();
            let you = metric.aggregate(recent.iter().copied());
            let previous = metric.aggregate(previous.iter().copied());
            Score {
                metric,
                you,
                previous,
                group_avg: metric.aggregate(group.iter()),
                percentile: you.and_then(|v| percentile(metric, v, &values)),
                previous_percentile: previous.and_then(|v| percentile(metric, v, &values)),
                samples: values.len(),
            }
        })
        .collect()
}

/// The share of `group` values (0–100) that `value` is better than; ties
/// count half.
pub fn percentile(metric: &Metric, value: f64, group: &[f64]) -> Option<f64> {
    if group.len() < MIN_GROUP_SAMPLES {
        return None;
    }
    let beaten: f64 = group
        .iter()
        .map(|&g| {
            if (g - value).abs() < 1e-9 {
                0.5
            } else if match metric.better {
                Better::Higher => value > g,
                Better::Lower => value < g,
            } {
                1.0
            } else {
                0.0
            }
        })
        .sum();
    Some(100.0 * beaten / group.len() as f64)
}

/// Words for a percentile.
pub fn verdict(percentile: f64) -> &'static str {
    match percentile {
        p if p < 20.0 => "Poor",
        p if p < 40.0 => "Subpar",
        p if p < 60.0 => "Average",
        p if p < 80.0 => "Good",
        _ => "Great",
    }
}

/// Skill areas, weakest first (only those with a percentile).
pub fn families(scores: &[Score]) -> Vec<FamilyScore> {
    let mean = |xs: Vec<f64>| (!xs.is_empty()).then(|| xs.iter().sum::<f64>() / xs.len() as f64);
    let mut out: Vec<FamilyScore> = FAMILIES
        .iter()
        .filter_map(|family| {
            let scores: Vec<&Score> = scores.iter().filter(|s| family.metrics.contains(&s.metric.key)).collect();
            let now = mean(scores.iter().filter_map(|s| s.percentile).collect())?;
            let before = mean(scores.iter().filter_map(|s| s.previous_percentile).collect());
            let alike = scores.iter().all(|s| s.percentile.is_some() == s.previous_percentile.is_some());
            Some(FamilyScore { family, percentile: now, previous_percentile: before.filter(|_| alike) })
        })
        .collect();
    out.sort_by(|a, b| a.percentile.total_cmp(&b.percentile));
    out
}

/// Who everyone is ranked against: teammates and opponents in your own
/// matches, who play at your level.
pub const GROUP: &str = "players in your matches";

/// What your last matches are compared with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Baseline {
    /// The same number of matches just before them.
    Previous(usize),
    /// All your saved matches, when there aren't that many earlier ones.
    All(usize),
}

impl Baseline {
    /// For your last `last` of `total` saved matches; none when they are all
    /// of them.
    pub fn of(total: usize, last: usize) -> Option<Self> {
        match total.saturating_sub(last) {
            0 => None,
            earlier if earlier >= last => Some(Self::Previous(last)),
            _ => Some(Self::All(total)),
        }
    }

    /// The matches it counts, newest first.
    pub fn range(self) -> Range<usize> {
        match self {
            Self::Previous(n) => n..2 * n,
            Self::All(n) => 0..n,
        }
    }

    /// "vs previous 10", "vs all 39".
    pub fn label(self) -> String {
        match self {
            Self::Previous(n) => format!("vs previous {n}"),
            Self::All(n) => format!("vs all {n}"),
        }
    }

    /// "your 10 matches before them", "all 39 of your saved matches".
    pub fn describe(self) -> String {
        match self {
            Self::Previous(1) => "your match before them".into(),
            Self::Previous(n) => format!("your {n} matches before them"),
            Self::All(n) => format!("all {n} of your saved matches"),
        }
    }

    /// What its values are called next to your last matches': "before", or
    /// "your average" when it counts those matches too.
    pub fn noun(self) -> &'static str {
        match self {
            Self::Previous(_) => "before",
            Self::All(_) => "your average",
        }
    }

    /// Whether every match it counts is older than your last ones.
    pub fn is_earlier(self) -> bool {
        matches!(self, Self::Previous(_))
    }
}

/// Your last `last` matches, and what they are compared with, ranked against
/// [`GROUP`].
pub struct Report {
    pub group_players: usize,
    pub group_matches: i64,
    pub recent: usize,
    pub baseline: Option<Baseline>,
    pub scores: Vec<Score>,
    pub families: Vec<FamilyScore>,
}

pub fn report(store: &Store, steamid: u64, last: usize) -> Result<Report> {
    // Fewer than `2 * last` back means these are all your saved matches.
    let mine = store.player_matches(steamid, Some(last * 2))?;
    let reports: Vec<&PlayerReport> = mine.iter().map(|m| &m.report).collect();
    let baseline = Baseline::of(reports.len(), last);
    let recent = &reports[..last.min(reports.len())];
    let previous = baseline.map_or(&[][..], |b| &reports[b.range()]);
    let g = store.lobby_reports(steamid)?;
    let scores = scores(recent, previous, &g.reports);
    let families = families(&scores);
    Ok(Report {
        group_players: g.reports.len(),
        group_matches: g.matches,
        recent: recent.len(),
        baseline,
        scores,
        families,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn metric(key: &str) -> &'static Metric {
        METRICS.iter().find(|m| m.key == key).unwrap()
    }

    #[test]
    fn percentiles_respect_direction_and_ties() {
        let group: Vec<f64> = (1..=20).map(f64::from).collect();
        let acc = metric("accuracy"); // higher is better
        let xhair = metric("crosshair"); // lower is better
        assert_eq!(percentile(acc, 15.5, &group), Some(75.0));
        assert_eq!(percentile(xhair, 15.5, &group), Some(25.0));
        assert_eq!(percentile(acc, 10.0, &group), Some(47.5), "a tie counts half");
        assert_eq!(percentile(acc, 10.0, &group[..5]), None, "too few samples");
        assert_eq!(verdict(10.0), "Poor");
        assert_eq!(verdict(85.0), "Great");
    }

    #[test]
    fn baseline_is_as_many_before_or_all() {
        assert_eq!(Baseline::of(39, 10), Some(Baseline::Previous(10)));
        assert_eq!(Baseline::of(20, 10), Some(Baseline::Previous(10)));
        assert_eq!(Baseline::of(39, 30), Some(Baseline::All(39)));
        assert_eq!(Baseline::of(39, 39), None);
        assert_eq!(Baseline::of(5, 10), None);
        assert_eq!(Baseline::Previous(10).range(), 10..20);
        assert_eq!(Baseline::All(39).range(), 0..39);
        // All your matches include the last ones, so they aren't "before".
        assert_eq!((Baseline::Previous(10).noun(), Baseline::All(39).noun()), ("before", "your average"));
        assert!(Baseline::Previous(10).is_earlier() && !Baseline::All(39).is_earlier());
    }

    #[test]
    fn a_skill_area_is_compared_only_on_the_same_metrics() {
        let score = |key, now, before| Score {
            metric: metric(key),
            you: None,
            previous: None,
            group_avg: None,
            percentile: now,
            previous_percentile: before,
            samples: 0,
        };
        let strafe = |now, before| {
            let all = families(&[score("counter_strafe", now, before), score("moving_first_shots", Some(70.0), Some(60.0))]);
            assert_eq!(all.len(), 1);
            (all[0].percentile, all[0].previous_percentile)
        };
        assert_eq!(strafe(Some(90.0), Some(80.0)), (80.0, Some(70.0)));
        assert_eq!(strafe(Some(90.0), None), (80.0, None), "the demos before are gone");
        assert_eq!(strafe(None, Some(80.0)), (70.0, None));
        assert_eq!(strafe(None, None), (70.0, Some(60.0)), "neither has it");
    }

    #[test]
    fn families_name_real_metrics() {
        for family in FAMILIES {
            for key in family.metrics {
                let metric = METRICS.iter().find(|m| m.key == *key);
                assert!(metric.is_some(), "{} uses unknown metric {key}", family.key);
                assert!(metric.is_some_and(|m| m.area == family.area), "{} has {key} from another area", family.key);
            }
        }
    }
}
