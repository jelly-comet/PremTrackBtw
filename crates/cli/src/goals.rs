//! What you are working on, and whether it is getting better.
//!
//! A goal has one measure this app can compute from your matches. The
//! matches you played since you set it are compared with those before it;
//! that verdict is worked out here, never by the model, and only once there
//! are enough matches to tell.

use anyhow::{Context, Result, bail};
use cs2_analysis::PlayerReport;
use cs2_analysis::economy;
use cs2_analysis::trends::{Better, METRICS, Metric};
use cs2_store::{Goal, PlayerMatch, Store};
use serde_json::{Value, json};

use crate::deaths::{self, Lesson};
use crate::habits::{self, Played};
use crate::history::fmt;

/// Goals worked on at a time: more than this and none gets the attention.
pub const MOST: usize = 3;
/// The matches before a goal that those since are compared with.
const BEFORE: usize = 10;
/// Matches since a goal was set before anything is said about it.
pub const ENOUGH: usize = 5;
/// A change smaller than this share of the value before is no change.
const SAME_WITHIN: f64 = 0.1;
/// In a single match, what a value must rest on (shots, deaths, …) to say anything.
const MATCH_EVENTS: f64 = 5.0;

/// What a goal is measured by.
#[derive(Clone, Copy)]
pub enum Measure {
    Metric(&'static Metric),
    /// The share of your deaths that show this lesson, in the matches that
    /// can show it.
    Lesson(Lesson),
    /// Buy mistakes that cost the team, per match.
    BuyMistakes,
    /// A goal saved by a measure this version doesn't have: it is still
    /// shown, so that it can be closed.
    Unknown,
}

impl Measure {
    /// From the key it is saved and given to the model as.
    pub fn parse(key: &str) -> Option<Measure> {
        match key.split_once(':') {
            Some(("metric", key)) => METRICS.iter().find(|m| m.key == key).map(Measure::Metric),
            Some(("lesson", key)) => Lesson::ALL.into_iter().find(|l| l.key() == key).map(Measure::Lesson),
            None if key == "buy_mistakes" => Some(Measure::BuyMistakes),
            _ => None,
        }
    }

    pub fn key(self) -> String {
        match self {
            Measure::Metric(m) => format!("metric:{}", m.key),
            Measure::Lesson(l) => format!("lesson:{}", l.key()),
            Measure::BuyMistakes => "buy_mistakes".into(),
            Measure::Unknown => "unknown".into(),
        }
    }

    /// "Deaths: no teammate close enough to trade you".
    pub fn label(self) -> String {
        match self {
            Measure::Metric(m) => m.label.into(),
            Measure::Lesson(l) => format!("Deaths: {}", l.label()),
            Measure::BuyMistakes => "Costly buy mistakes per match".into(),
            Measure::Unknown => "Can't be measured any more".into(),
        }
    }

    fn better(self) -> Better {
        match self {
            Measure::Metric(m) => m.better,
            Measure::Lesson(_) | Measure::BuyMistakes | Measure::Unknown => Better::Lower,
        }
    }

    pub fn fmt(self, value: f64) -> String {
        match self {
            Measure::Metric(m) => fmt(m, value),
            Measure::Lesson(_) => format!("{value:.0}%"),
            Measure::BuyMistakes | Measure::Unknown => format!("{value:.1}"),
        }
    }

    /// Its value over `played`, and how much that rests on.
    fn over(self, played: &[&Played]) -> Option<(f64, f64)> {
        let reports = || played.iter().map(|p| &p.m.report).collect::<Vec<&PlayerReport>>();
        match self {
            Measure::Metric(m) => Some((m.aggregate(reports())?, m.volume(reports()))),
            Measure::Lesson(lesson) => {
                // A match saved without angles says nothing about a lesson read from them.
                let told = |p: &Played| !lesson.needs_angle() || p.has_angles();
                let deaths: Vec<_> = played.iter().filter(|p| told(p)).flat_map(|p| p.deaths()).collect();
                let n = deaths.iter().filter(|d| deaths::lessons(d).contains(&lesson)).count();
                (!deaths.is_empty()).then(|| (100.0 * n as f64 / deaths.len() as f64, deaths.len() as f64))
            }
            Measure::BuyMistakes => {
                let matches: Vec<_> = played
                    .iter()
                    .filter_map(|p| economy::rounds(p.timeline.as_ref()?, p.m.report.steamid))
                    .collect();
                let rounds: usize = matches.iter().map(Vec::len).sum();
                let n = matches.iter().flatten().filter(|r| r.costly()).count();
                (rounds > 0).then(|| (n as f64 / matches.len() as f64, rounds as f64))
            }
            Measure::Unknown => None,
        }
    }

    pub fn value(self, played: &[&Played]) -> Option<f64> {
        self.over(played).map(|(value, _)| value)
    }

    fn verdict(self, before: f64, now: f64) -> Verdict {
        if (now - before).abs() <= SAME_WITHIN * before.abs() {
            Verdict::Same
        } else if (now > before) == (self.better() == Better::Higher) {
            Verdict::Better
        } else {
            Verdict::Worse
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// Not enough matches yet, or nothing to compare with.
    TooEarly,
    Better,
    Same,
    Worse,
}

impl Verdict {
    pub fn word(self) -> &'static str {
        match self {
            Verdict::TooEarly => "too early to tell",
            Verdict::Better => "better",
            Verdict::Same => "about the same",
            Verdict::Worse => "worse",
        }
    }
}

/// A goal and how it is going.
#[derive(Clone)]
pub struct Progress {
    pub goal: Goal,
    pub measure: Measure,
    /// Over the matches before the goal was set, and over those since.
    pub before: Option<f64>,
    pub now: Option<f64>,
    /// Matches since it was set.
    pub matches: usize,
    pub verdict: Verdict,
}

impl Progress {
    /// `played`: the matches since the goal and the last [`BEFORE`] before it, newest first; more do no harm.
    fn of(goal: Goal, played: &[Played]) -> Progress {
        let measure = Measure::parse(&goal.measure).unwrap_or(Measure::Unknown);
        let since: Vec<&Played> = played.iter().filter(|p| p.m.played_at > goal.since).collect();
        let earlier: Vec<&Played> = played.iter().filter(|p| p.m.played_at <= goal.since).take(BEFORE).collect();
        let (before, now) = (measure.value(&earlier), measure.value(&since));
        let verdict = match (before, now) {
            (Some(before), Some(now)) if since.len() >= ENOUGH => measure.verdict(before, now),
            _ => Verdict::TooEarly,
        };
        Progress { goal, measure, before, now, matches: since.len(), verdict }
    }

    /// "46% before, 31% now".
    pub fn values(&self) -> String {
        let of = |v: Option<f64>| v.map_or_else(|| "no data".into(), |v| self.measure.fmt(v));
        if matches!(self.measure, Measure::Unknown) {
            return "close it to make room for another".into();
        }
        match self.matches {
            0 => format!("{} before", of(self.before)),
            _ => format!("{} before, {} since", of(self.before), of(self.now)),
        }
    }

    fn facts(&self) -> Value {
        json!({
            "goal": self.goal.title,
            "measured_by": self.measure.label(),
            "before": self.before.map(|v| self.measure.fmt(v)),
            "since": self.now.map(|v| self.measure.fmt(v)),
            "matches_since": self.matches,
            "judgement": self.verdict.word(),
        })
    }
}

/// The goals `steamid` is working on, and how each is going: every one of
/// them, in the order [`Store::goals`] gives them.
pub fn progress(store: &Store, steamid: u64) -> Result<Vec<Progress>> {
    let goals = store.goals(steamid)?;
    let Some(oldest) = goals.iter().map(|g| g.since).min() else { return Ok(Vec::new()) };
    let all = store.player_matches(steamid, None)?;
    // What the oldest goal needs has what the others need in it.
    let needed = before(&all, oldest).end;
    let played = habits::read(store, &all, |i, _| i < needed)?;
    Ok(goals.into_iter().map(|g| Progress::of(g, &played)).collect())
}

/// Where in `all`, a player's matches from the newest on, those are that a
/// goal set at `since` is compared with.
fn before(all: &[PlayerMatch], since: i64) -> std::ops::Range<usize> {
    let first = all.iter().take_while(|m| m.played_at > since).count();
    first..first + BEFORE
}

/// The goals as facts for the model; empty without any.
pub fn facts(progress: &[Progress]) -> Vec<Value> {
    progress.iter().filter(|p| !matches!(p.measure, Measure::Unknown)).map(Progress::facts).collect()
}

/// For a review: how one of `all`, a player's matches from the newest on,
/// went for the goals set before it. A match page asks this each time it
/// opens, so only the matches it takes are read.
pub fn in_match(store: &Store, all: &[PlayerMatch], index: usize) -> Result<Vec<Value>> {
    let this = &all[index];
    let mut goals = store.goals(this.report.steamid)?;
    goals.retain(|g| this.played_at > g.since);
    if goals.is_empty() {
        return Ok(Vec::new());
    }
    let earlier: Vec<_> = goals.iter().map(|g| before(all, g.since)).collect();
    let played = habits::read(store, all, |i, _| i == index || earlier.iter().any(|e| e.contains(&i)))?;
    let Some(this) = played.iter().find(|p| p.number == index + 1) else { return Ok(Vec::new()) };
    Ok(goals.iter().filter_map(|g| one_match(g, this, &played)).collect())
}

fn one_match(goal: &Goal, this: &Played, played: &[Played]) -> Option<Value> {
    let measure = Measure::parse(&goal.measure)?;
    let earlier: Vec<&Played> = played.iter().filter(|p| p.m.played_at <= goal.since).take(BEFORE).collect();
    let before = measure.value(&earlier);
    let now = measure.over(&[this]);
    let judgement = match (before, now) {
        (Some(before), Some((now, events))) if events >= MATCH_EVENTS => measure.verdict(before, now).word(),
        _ => "too little happened in this match to tell",
    };
    Some(json!({
        "goal": goal.title,
        "measured_by": measure.label(),
        "when_the_goal_was_set": before.map(|v| measure.fmt(v)),
        "this_match": now.map(|(v, _)| measure.fmt(v)),
        "judgement": judgement,
    }))
}

/// Start working on something. Matches from now on count.
pub fn add(store: &Store, steamid: u64, measure: &str, title: &str, advice: &str) -> Result<i64> {
    let measure = Measure::parse(measure).with_context(|| format!("nothing is measured as {measure:?}"))?;
    let goals = store.goals(steamid)?;
    if goals.iter().any(|g| g.measure == measure.key()) {
        bail!("you already have a goal measured by “{}”", measure.label());
    }
    if goals.len() >= MOST {
        bail!("you already work on {MOST} goals: finish or drop one first");
    }
    let newest = store.player_matches(steamid, Some(1))?.first().map_or(0, |m| m.played_at);
    store.add_goal(steamid, &measure.key(), title, advice, newest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habits::tests::{death, played};

    fn goal(measure: &str, since: i64) -> Goal {
        Goal { id: 1, measure: measure.into(), title: "t".into(), since }
    }

    /// `n` matches from number `from` on, each with one untraded death far
    /// from teammates and `fine` deaths next to one.
    fn matches(from: usize, n: usize, fine: usize) -> Vec<Played> {
        let near = || cs2_analysis::timeline::Death { nearest_teammate: Some(100.0), ..death(2, "Connector") };
        (from..from + n)
            .map(|i| played(i, "de_mirage", std::iter::once(death(1, "Connector")).chain((0..fine).map(|_| near())).collect()))
            .collect()
    }

    #[test]
    fn keys_read_back_as_the_same_measure() {
        let keys = METRICS.iter().map(|m| format!("metric:{}", m.key)).chain(Lesson::ALL.iter().map(|l| format!("lesson:{}", l.key())));
        for key in keys.chain(["buy_mistakes".to_string()]) {
            assert_eq!(Measure::parse(&key).map(Measure::key), Some(key));
        }
        assert!(Measure::parse("lesson:nonsense").is_none() && Measure::parse("nonsense").is_none());
    }

    #[test]
    fn a_goal_is_judged_once_enough_matches_were_played() {
        // Newest first: `played` puts match number n at time 1000 − n.
        let mut all = matches(1, ENOUGH, 3);
        all.extend(matches(1 + ENOUGH, 10, 0));
        let since = 1000 - (1 + ENOUGH as i64);
        let p = Progress::of(goal("lesson:no_trade", since), &all);
        assert_eq!((p.before, p.now, p.matches, p.verdict), (Some(100.0), Some(25.0), ENOUGH, Verdict::Better));
        assert_eq!(p.values(), "100% before, 25% since");

        let early = Progress::of(goal("lesson:no_trade", since + 1), &all);
        assert_eq!((early.matches, early.verdict), (ENOUGH - 1, Verdict::TooEarly));

        // One this version can't measure stays on the list, to be closed, but is no fact for the model.
        let gone = Progress::of(goal("metric:gone", since), &all);
        assert_eq!((gone.verdict, gone.values().as_str()), (Verdict::TooEarly, "close it to make room for another"));
        assert_eq!(facts(&[p, gone]).len(), 1);
    }

    #[test]
    fn a_goal_is_compared_with_the_last_matches_before_it() {
        let all: Vec<PlayerMatch> = matches(1, 15, 0).into_iter().map(|p| p.m).collect();
        // Set after match 3, which was played at 997.
        assert_eq!(before(&all, 997), 2..2 + BEFORE);
        assert_eq!(before(&all, 2000), 0..BEFORE);
    }

    #[test]
    fn worse_and_the_same_follow_the_measures_direction() {
        let lower = Measure::parse("lesson:no_trade").unwrap();
        assert_eq!(lower.verdict(40.0, 60.0), Verdict::Worse);
        assert_eq!(lower.verdict(40.0, 42.0), Verdict::Same);
        let higher = Measure::parse("metric:adr").unwrap();
        assert_eq!(higher.verdict(70.0, 90.0), Verdict::Better);
        assert_eq!(lower.verdict(0.0, 0.0), Verdict::Same);
    }

    #[test]
    fn matches_saved_without_angles_say_nothing_about_them() {
        use cs2_analysis::angles::Opened;
        use cs2_analysis::timeline::Death;
        let off = Opened { on_screen: true, crosshair_off: 25.0, ..Default::default() };
        let with = |number, angle| played(number, "de_mirage", vec![Death { angle, ..death(1, "Connector") }, death(2, "Connector")]);
        let (new, old) = (with(1, Some(off)), with(2, None));
        let held = Measure::parse("lesson:held_off_angle").unwrap();
        assert_eq!(held.value(&[&old]), None, "not 0%: it couldn't be told");
        assert_eq!(held.value(&[&new, &old]), Some(50.0), "of the deaths in the match that has angles");
        assert_eq!(Measure::parse("lesson:no_trade").unwrap().value(&[&new, &old]), Some(100.0));
    }

    #[test]
    fn one_match_says_nothing_on_too_few_deaths() {
        let mut all = matches(1, 1, 1);
        all.extend(matches(2, 3, 0));
        let g = goal("lesson:no_trade", 998);
        assert_eq!(one_match(&g, &all[0], &all).unwrap()["judgement"], "too little happened in this match to tell");
        all[0] = matches(1, 1, 7).remove(0);
        let told = one_match(&g, &all[0], &all).unwrap();
        assert_eq!((told["this_match"].as_str(), told["judgement"].as_str()), (Some("12%"), Some("better")));
    }

    #[test]
    fn at_most_a_few_goals_and_none_twice() -> Result<()> {
        let store = Store::open_in_memory()?;
        assert!(add(&store, 1, "nonsense", "t", "").is_err());
        add(&store, 1, "metric:adr", "t", "")?;
        assert!(add(&store, 1, "metric:adr", "again", "").is_err());
        add(&store, 1, "metric:kast", "t", "")?;
        let third = add(&store, 1, "buy_mistakes", "t", "")?;
        assert!(add(&store, 1, "metric:ttd", "t", "").is_err());
        store.close_goal(1, third)?;
        add(&store, 1, "metric:ttd", "t", "")?;
        Ok(())
    }
}
