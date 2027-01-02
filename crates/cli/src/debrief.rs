//! One match reviewed without an AI model: the same [`Review`] the model
//! gives, at once and on any computer.
//!
//! Everything comes from the saved match, so the demo may be gone. What to
//! work on is chosen among ways of dying, places died at, weak skills and bad
//! buys, by how much each cost. A way of dying only counts when the player did
//! it clearly more often than the others in the same match: nearly everyone
//! dies untraded or seen first now and then.

use anyhow::Result;
use cs2_analysis::economy::{self, MistakeKind};
use cs2_analysis::impact::{SwingEvent, SwingKind};
use cs2_analysis::insights::Area;
use cs2_analysis::replay::Side;
use cs2_analysis::timeline::{Death, Timeline};
use cs2_analysis::{PlayerReport, Verdict, duels};
use cs2_coach::{Focus, Review, Rewatch};
use cs2_moments::words;
use cs2_store::{PlayerMatch, Store};

use crate::deaths::{self, Lesson, clock};
use crate::history::{area_name, fmt};
use crate::knowledge;
use crate::recount::{listed, percent, spot};
use crate::review::{BEST_MOMENT_POINTS, COSTLY, MIN_EVENTS, Which, chances, map_name, swing_of, tally};
use crate::skills::{self, Family, Score};
use crate::{goals, habits};

const MOST_FOCUS: usize = 3;
/// Ways and places of dying, which are often two sides of one thing.
const MOST_ABOUT_DEATHS: usize = 2;
const MOST_STRENGTHS: usize = 3;
const MOST_DEATHS_TO_REWATCH: usize = 3;
/// A way of dying is a pattern from so many deaths on…
const PATTERN: usize = 3;
/// …and this many more than the others in the match would have had.
const MORE_THAN_OTHERS: f64 = 1.0;
/// Two things to work on that share this much of their rounds are one.
const SAME_ROUNDS: f64 = 0.6;
/// A skill is weak below this percentile, and a strength from the other on.
const WEAK: f64 = 35.0;
const STRONG: f64 = 75.0;
/// What the weakest skill weighs, in chances to win a round: as much as two costly deaths.
const SKILL: f64 = 0.4;
/// What a bad buy weighs, and one that seldom decides a round.
const BUY: f64 = 0.08;
const MINOR_BUY: f64 = 0.03;
/// What a skill weighs that nobody ranks but the fixed thresholds: more than one bad buy.
const NOTE: f64 = 0.1;
/// Sides this far apart in rounds won say something.
const SIDES_APART: f64 = 0.25;
/// Grenades left in hand rarely are what a death came from: they weigh this much of it.
const UNUSED: f64 = 0.5;
/// Rewatching starts this long before the moment.
const LEAD_IN: f32 = 5.0;

/// A match, and what it is set against.
pub struct Match<'a> {
    pub report: &'a PlayerReport,
    pub map: &'a str,
    /// The player's matches before it.
    pub earlier: &'a [&'a PlayerReport],
    /// Who the player's skills are ranked against.
    pub group: &'a [PlayerReport],
    /// `None` for a match saved before rounds were recorded.
    pub timeline: Option<&'a Timeline>,
    /// Of everyone in the match, or the player alone.
    pub swing: &'a [SwingEvent],
    /// How the match went for each goal the player set: its title, and the verdict.
    pub goals: Vec<(String, String)>,
}

/// Reviews one of a player's matches, set against the `last` before it.
pub fn review(store: &Store, steamid: u64, which: Which, last: usize) -> Result<(PlayerMatch, Review)> {
    let (mine, index) = which.find(store, steamid)?;
    let played = &mine[index];
    let earlier: Vec<&PlayerReport> = mine[index + 1..].iter().take(last).map(|m| &m.report).collect();
    let group = store.lobby_reports(steamid)?;
    let (timeline, swing) = (store.timeline(played.match_id)?, store.swing(played.match_id)?.unwrap_or_default());
    let text = |v: &serde_json::Value| v.as_str().unwrap_or_default().to_string();
    let goals = goals::in_match(store, &mine, index)?.iter().map(|g| (text(&g["goal"]), text(&g["judgement"]))).collect();
    let review = tell(&Match {
        report: &played.report,
        map: &played.map,
        earlier: &earlier,
        group: &group.reports,
        timeline: timeline.as_ref(),
        swing: &swing,
        goals,
    });
    Ok((played.clone(), review))
}

/// Something to work on, and how much it weighs.
struct Candidate {
    weight: f64,
    topic: Topic,
    focus: Focus,
    /// What to keep in mind for it next match.
    plan: String,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Topic {
    /// A way of dying, and the skill that is about the same thing.
    Way(Lesson),
    Place,
    /// A skill family, by its key.
    Skill(&'static str),
    Buy,
    /// Too little damage, which no family measures.
    Impact,
}

impl Topic {
    fn about_deaths(self) -> bool {
        matches!(self, Topic::Way(_) | Topic::Place)
    }

    /// Whether saying both would be saying one thing twice.
    fn same_as(self, other: Topic) -> bool {
        match (self, other) {
            (Topic::Skill(a), Topic::Skill(b)) => a == b,
            (Topic::Way(a), Topic::Way(b)) => a == b,
            (Topic::Way(lesson), Topic::Skill(key)) | (Topic::Skill(key), Topic::Way(lesson)) => family_of(lesson) == Some(key),
            _ => false,
        }
    }
}

/// The skill family that measures what a way of dying is about.
fn family_of(lesson: Lesson) -> Option<&'static str> {
    Some(match lesson {
        Lesson::HeldOffAngle => "holding",
        Lesson::PeekedOffAngle => "peeking",
        Lesson::OpenToSeveral | Lesson::CaughtOffGuard => "angles",
        Lesson::NoTrade => "trading",
        Lesson::Running => "counter_strafing",
        Lesson::UtilityUnused => "utility",
        Lesson::LostAfterSeeingFirst => "reaction",
        Lesson::Outnumbered | Lesson::Hurt | Lesson::Blind | Lesson::Reloading => return None,
    })
}

/// How a way of dying is put into words.
struct Way {
    area: Area,
    title: &'static str,
    /// Goes on from "In 4 of your 12 deaths" and from "Your death in mid, 4v4:".
    what: &'static str,
    advice: &'static str,
    plan: &'static str,
}

fn way(lesson: Lesson) -> Way {
    let (area, title, what, advice, plan) = match lesson {
        Lesson::CaughtOffGuard => (
            Area::Positioning,
            "Seen before you see them",
            "the enemy had you in view before you had them",
            "Look into every opening that can see you before you step into it, and stop where only one of them can. Once you've been seen in a spot, move: they aim at it next time.",
            "Before you step out, ask who can already see you.",
        ),
        Lesson::LostAfterSeeingFirst => (
            Area::Aim,
            "Seeing them first and still losing",
            "you saw the enemy first and still lost the fight",
            "Seeing them first gives you time, so use it: stop fully, put the crosshair on the head, then shoot. If the shot isn't there yet, step back behind cover instead of starting the fight.",
            "Saw them first? Stop, aim at the head, then shoot.",
        ),
        Lesson::HeldOffAngle => (
            Area::Aim,
            "Crosshair off the angle you hold",
            "you held an angle with the crosshair off it",
            "Aim at the edge they step out from, at head height, and hold one angle at a time. After you look somewhere else, put the crosshair back before you relax.",
            "Holding an angle: crosshair on the edge, at head height, and leave it there.",
        ),
        Lesson::PeekedOffAngle => (
            Area::Aim,
            "Peeking with the crosshair elsewhere",
            "you stepped out with the crosshair away from them",
            "Before you step out, put the crosshair where their head will be. Then you only have to stop and shoot, not find them first.",
            "Aim first, then step out.",
        ),
        Lesson::OpenToSeveral => (
            Area::Positioning,
            "Open to several enemies at once",
            "two or more enemies could see you",
            "Pick spots that only one entrance can see, and clear corners one at a time, near ones first, so you open one line at a time.",
            "One corner, one enemy, one fight.",
        ),
        Lesson::NoTrade => (
            Area::Positioning,
            "Fighting too far from teammates",
            "no teammate was close enough to trade you",
            "Before you take a fight, check where your nearest teammate is. If nobody could reach your killer within a second or two, wait for one or hold a spot they can see.",
            "Before you step out, find your nearest teammate. Too far? Wait.",
        ),
        Lesson::Outnumbered => (
            Area::Positioning,
            "Taking fights when outnumbered",
            "you fought two or more players down",
            "Two players down, don't look for the next fight alone. Group up with who is left, make them come to you one at a time, or save your gun for the next round.",
            "Two players down: group up or save, no lone fights.",
        ),
        Lesson::Running => (
            Area::Movement,
            "Caught running",
            "you were running when you were shot",
            "Running with enemies near means you can't shoot back. Walk the last steps to any corner someone could hold, and stop before you shoot.",
            "Walk the last steps to a corner, gun out.",
        ),
        Lesson::Hurt => (
            Area::Positioning,
            "Going back in hurt",
            "you went into the fight already badly hurt",
            "Low on health, any hit ends it. Let a healthy teammate go first, hold a close corner, and never go back to the enemy who just hit you from the same spot.",
            "Low on health? Be the second one out.",
        ),
        Lesson::Blind => (
            Area::Positioning,
            "Dying while flashed",
            "you were still blind from a flash",
            "Turn away when you hear or see a flash coming. If it gets you anyway, step back behind cover until you can see, instead of staying on the angle.",
            "Blind means back, not forward.",
        ),
        Lesson::Reloading => (
            Area::Positioning,
            "Caught reloading",
            "you were reloading",
            "Reload only behind cover and when nobody can push you. With bullets left and enemies near, keep the gun up or switch to your pistol.",
            "Reload behind cover, or not at all.",
        ),
        Lesson::UtilityUnused => (
            Area::Utility,
            "Dying with grenades in hand",
            "you still had a flash, HE or molotov on you",
            "A grenade you die with is money spent for nothing. Throw the flash or molotov before the fight you might lose, or ask a teammate to go in behind it.",
            "Throw something before every fight you choose to take.",
        ),
    };
    Way { area, title, what, advice, plan }
}

/// A death of the player's that cost something, and how much.
struct Mine<'a> {
    death: &'a Death,
    lessons: Vec<Lesson>,
    /// The team's chance to win the round before and after it.
    chances: Option<(f64, f64)>,
}

impl Mine<'_> {
    fn cost(&self) -> f64 {
        self.chances.map_or(0.0, |(before, after)| (before - after).max(0.0))
    }
}

/// A death that says something about who died: not after the round was
/// decided, nor to a teammate, the bomb or a fall.
fn counts(d: &Death) -> bool {
    !d.after_round_end && !d.teamkill && d.killer.is_some()
}

pub fn tell(m: &Match) -> Review {
    let me = m.report.steamid;
    let swing: Vec<SwingEvent> = m.swing.iter().filter(|e| e.player == me).copied().collect();
    let all = m.timeline.map_or(&[][..], |t| &t.deaths);
    let mine: Vec<Mine> = all
        .iter()
        .filter(|d| d.victim == me && counts(d))
        .map(|death| {
            let side = Side::from_short(&death.victim_side);
            Mine { death, lessons: deaths::lessons(death), chances: swing_of(death, &swing).zip(side).map(|(e, side)| chances(e, side)) }
        })
        .collect();
    let others: Vec<&Death> = all.iter().filter(|d| d.victim != me && counts(d)).collect();
    let scores: Vec<Score> = skills::scores(&[m.report], m.earlier, m.group)
        .into_iter()
        .filter(|s| s.metric.volume([m.report]) >= MIN_EVENTS)
        .collect();

    let mut candidates = ways(&mine, &others, m.report.stats.deaths as usize);
    candidates.extend(places(&mine, &others, m.map));
    candidates.extend(weak_skills(&scores));
    candidates.extend(buys(m));
    candidates.extend(notes(m.report, &scores));
    let chosen = choose(candidates);
    let (focus, plan): (Vec<Focus>, Vec<String>) = chosen.into_iter().map(|c| (c.focus, c.plan)).unzip();
    Review { summary: summary(m, &focus), strengths: strengths(m, &scores), rewatch: rewatch(m, &mine, &swing), focus, plan }
}

/// The heaviest candidates that each say something of their own.
fn choose(mut all: Vec<Candidate>) -> Vec<Candidate> {
    all.sort_by(|a, b| b.weight.total_cmp(&a.weight));
    let mut out: Vec<Candidate> = Vec::new();
    for c in all {
        if out.len() == MOST_FOCUS {
            break;
        }
        let deaths = out.iter().filter(|o| o.topic.about_deaths()).count();
        let told = |o: &Candidate| o.topic.same_as(c.topic) || same_rounds(&o.focus.rounds, &c.focus.rounds);
        if !out.iter().any(told) && !(c.topic.about_deaths() && deaths == MOST_ABOUT_DEATHS) {
            out.push(c);
        }
    }
    out
}

fn same_rounds(a: &[i32], b: &[i32]) -> bool {
    let both = a.iter().filter(|r| b.contains(r)).count();
    both > 0 && both as f64 >= SAME_ROUNDS * a.len().min(b.len()) as f64
}

fn area(area: Area) -> String {
    area_name(area).to_lowercase()
}

/// "round 4", "rounds 4, 7 and 12".
fn rounds(of: &[i32]) -> String {
    let named: Vec<String> = of.iter().map(i32::to_string).collect();
    format!("{} {}", if named.len() == 1 { "round" } else { "rounds" }, listed(&named))
}

/// " On average, each cut your team's chance to win the round by 17 points."
fn what_they_cost(deaths: &[&Mine]) -> String {
    let known: Vec<f64> = deaths.iter().filter(|d| d.chances.is_some()).map(|d| d.cost()).collect();
    let points = 100.0 * known.iter().sum::<f64>() / known.len().max(1) as f64;
    if points < 1.0 { String::new() } else { format!(" On average, each cut your team's chance to win the round by {points:.0} points.") }
}

// ── What to work on ──

/// `all`: how many times the player died, counting what says nothing about them.
fn ways(mine: &[Mine], others: &[&Death], all: usize) -> Vec<Candidate> {
    // The summary names them all.
    let which = if mine.len() == all { "deaths" } else { "deaths to enemies in live rounds" };
    let lessons: Vec<Vec<Lesson>> = others.iter().map(|d| deaths::lessons(d)).collect();
    let of = |lesson: Lesson| {
        let these: Vec<&Mine> = mine.iter().filter(|d| d.lessons.contains(&lesson)).collect();
        let usual = lessons.iter().filter(|l| l.contains(&lesson)).count() as f64 / others.len().max(1) as f64;
        let more = these.len() as f64 - usual * mine.len() as f64;
        if these.len() < PATTERN || more < MORE_THAN_OTHERS {
            return None;
        }
        let Way { area: about, title, what, advice, plan } = way(lesson);
        let share = these.len() as f64 / mine.len() as f64;
        let evidence = format!(
            "In {} {which} {what}. That's {}, against {} for the other players in this match.{}",
            if these.len() == mine.len() { format!("all {} of your", mine.len()) } else { format!("{} of your {}", these.len(), mine.len()) },
            percent(share),
            percent(usual),
            what_they_cost(&these)
        );
        Some(Candidate {
            // Only what goes beyond the usual is the player's own.
            weight: these.iter().map(|d| d.cost()).sum::<f64>() * more / these.len() as f64
                * if lesson == Lesson::UtilityUnused { UNUSED } else { 1.0 },
            topic: Topic::Way(lesson),
            focus: Focus { area: area(about), title: title.into(), evidence, advice: advice.into(), rounds: these.iter().map(|d| d.death.round).collect() },
            plan: plan.into(),
        })
    };
    Lesson::ALL.into_iter().filter_map(of).collect()
}

fn places(mine: &[Mine], others: &[&Death], map: &str) -> Vec<Candidate> {
    let guide = knowledge::guide(map);
    let at = tally(mine.iter().filter_map(|d| Some((d.death.place.as_deref()?, d.death.victim_side.as_str()))));
    // What those who played the side died there, for as many deaths as mine on it.
    let usual = |place: &str, side: &str| {
        let on: Vec<&&Death> = others.iter().filter(|d| d.victim_side == side).collect();
        let there = on.iter().filter(|d| d.place.as_deref() == Some(place)).count();
        there as f64 / on.len().max(1) as f64 * mine.iter().filter(|d| d.death.victim_side == side).count() as f64
    };
    at.into_iter()
        // There is no playing a spawn better.
        .filter(|((place, _), n)| *n >= PATTERN && !place.ends_with("Spawn"))
        .map(|((place, side), n)| (place, side, n, n as f64 - usual(place, side)))
        .filter(|(_, _, _, more)| *more >= MORE_THAN_OTHERS)
        .map(|(place, side, n, more)| {
            let here: Vec<&Mine> = mine.iter().filter(|d| d.death.place.as_deref() == Some(place) && d.death.victim_side == side).collect();
            let from = tally(here.iter().filter_map(|d| d.death.killer_place.as_deref()));
            let from = from.first().filter(|(_, k)| *k >= 2).map(|(from, k)| match *k == n {
                true => format!(", every time to an enemy {}", spot(map, from)),
                false => format!(", {k} of them to an enemy {}", spot(map, from)),
            });
            let place_in_words = spot(map, place);
            let how = guide.as_ref().and_then(|g| g.advice(place, side));
            Candidate {
                weight: here.iter().map(|d| d.cost()).sum::<f64>() * more / n as f64,
                topic: Topic::Place,
                focus: Focus {
                    area: area(Area::Positioning),
                    title: format!("Your deaths {place_in_words} as {side}"),
                    evidence: format!("You died {n} times {place_in_words} on the {side} side{}.{}", from.unwrap_or_default(), what_they_cost(&here)),
                    advice: how.unwrap_or("Play it from another spot than the last time, and leave after the first contact: they know where you were.").into(),
                    rounds: here.iter().map(|d| d.death.round).collect(),
                },
                plan: match side {
                    "T" => format!("As T, don't be {place_in_words} without a smoke, a flash or a teammate."),
                    _ => format!("As CT, {place_in_words}: one fight, then another spot."),
                },
            }
        })
        .collect()
}

/// "better than 14% of the players in your matches".
fn rank(p: f64) -> String {
    format!("better than {}{p:.0}% of the {}", if p < WEAK { "only " } else { "" }, skills::GROUP)
}

fn weak_skills(scores: &[Score]) -> Vec<Candidate> {
    let families = skills::families(scores);
    families
        .iter()
        .filter(|f| f.percentile < WEAK)
        .filter_map(|f| {
            let of_it = scores.iter().filter(|s| f.family.metrics.contains(&s.metric.key));
            let weakest = of_it.filter(|s| s.percentile.is_some()).min_by(|a, b| a.percentile.unwrap_or(100.0).total_cmp(&b.percentile.unwrap_or(100.0)))?;
            let (you, p) = (weakest.you?, weakest.percentile?);
            let value = |v| fmt(weakest.metric, v);
            let worse = weakest.previous.map(|before| !weakest.metric.improved(before, you));
            let usual = match weakest.previous.map(value) {
                Some(before) if before == value(you) => ", the same as your average".to_string(),
                Some(before) if worse == Some(true) => format!(", worse than your average of {before}"),
                Some(before) => format!(", though that beats your average of {before}"),
                None => String::new(),
            };
            let Family { area: about, title, what, advice, .. } = f.family;
            Some(Candidate {
                weight: SKILL * (WEAK - f.percentile) / WEAK * if worse == Some(false) { 0.6 } else { 1.0 },
                topic: Topic::Skill(f.family.key),
                focus: Focus {
                    area: area(*about),
                    title: (*title).into(),
                    evidence: format!("{}: {}{usual}. That's {}. {what}", weakest.metric.label, value(you), rank(p)),
                    advice: advice.iter().take(2).copied().collect::<Vec<_>>().join(" "),
                    rounds: Vec::new(),
                },
                plan: reminder(f.family.key).into(),
            })
        })
        .collect()
}

fn buys(m: &Match) -> Vec<Candidate> {
    let played = m.timeline.and_then(|t| economy::rounds(t, m.report.steamid)).unwrap_or_default();
    let of = |kind: MistakeKind| {
        let these: Vec<(i32, &str)> =
            played.iter().flat_map(|r| r.mistakes.iter().filter(|b| b.kind == kind).map(|b| (r.number, b.detail.as_str()))).collect();
        let (first, detail) = *these.first()?;
        let when: Vec<i32> = these.iter().map(|t| t.0).collect();
        let evidence = match these.len() {
            1 => format!("Round {first}: {detail}"),
            2 => format!("Twice, in {}. Round {first}: {detail}", rounds(&when)),
            n => format!("{} times, in {}. Round {first}: {detail}", capital(&words::number(n)), rounds(&when)),
        };
        Some(Candidate {
            weight: these.len() as f64 * if kind.minor() { MINOR_BUY } else { BUY },
            topic: Topic::Buy,
            focus: Focus { area: "economy".into(), title: kind.title().into(), evidence, advice: kind.advice().into(), rounds: when },
            plan: match kind {
                MistakeKind::KeptMoney => "Last round before the money resets: spend all of it.",
                MistakeKind::DidNotBuy | MistakeKind::BoughtAlone => "Check what your team buys before you do, and do the same.",
                MistakeKind::NoArmor => "Armor first, then the gun.",
                MistakeKind::NoUtility => "No full buy without a smoke and a flash.",
                MistakeKind::NoKit => "On CT, buy the kit when there's money left.",
            }
            .into(),
        })
    };
    // One of them at most: the worst.
    MistakeKind::ALL.into_iter().filter_map(of).max_by(|a, b| a.weight.total_cmp(&b.weight)).into_iter().collect()
}

/// What to keep in mind for a skill family next match, in a line.
fn reminder(family: &str) -> &'static str {
    match family {
        "crosshair" => "Crosshair at head height, where they'd appear, all the time.",
        "holding" => "One angle at a time, and stay on its edge.",
        "peeking" => "Aim first, then step out.",
        "reaction" => "Pick one angle and be ready on it, instead of checking several.",
        "headshots" => "Aim at the head while you walk, not only when you shoot.",
        "flicks" => "Let the flick end on the head, then click.",
        "first_bullet" => "First bullet: stand still, aim, then shoot.",
        "spray" => "Far away? Burst, don't spray.",
        "counter_strafing" => "Stop, then shoot.",
        "openings" => "First fight of the round only with a flash or a teammate.",
        "angles" => "One corner, one enemy, one fight.",
        "trading" => "Stay close enough to swing on whoever kills your teammate.",
        "flashes" => "Call every flash before you throw it.",
        "utility" => "Throw something before every fight you choose to take.",
        _ => "Watch one of these rounds again before you queue.",
    }
}

/// The words in a note by fixed thresholds ([`cs2_analysis::insights`]) that
/// tell which skill family it is about.
const NOTES: [(&str, &str); 17] = [
    ("while still moving too fast", "counter_strafing"),
    ("first bullets hit", "first_bullet"),
    ("hits landed on the head", "headshots"),
    ("after the 3rd in a spray", "spray"),
    ("your crosshair was a median", "crosshair"),
    ("below head height", "crosshair"),
    ("while you held still", "holding"),
    ("You stepped out on enemies", "peeking"),
    ("from seeing an enemy to damaging", "reaction"),
    ("You died first in the round", "openings"),
    ("of your deaths were traded", "trading"),
    ("wasn't on your screen", "angles"),
    ("in view of two or more", "angles"),
    ("Your flashes blinded", "flashes"),
    ("You flashed teammates", "flashes"),
    ("grenades per round", "utility"),
    ("You died holding", "utility"),
];

/// What a note is about, with a title and a line to keep in mind.
fn about(note: &str) -> Option<(Topic, &'static str, &'static str)> {
    if note.contains("You died while flashed") {
        let way = way(Lesson::Blind);
        return Some((Topic::Way(Lesson::Blind), way.title, way.plan));
    }
    if note.contains("damage per round is low") {
        return Some((Topic::Impact, "Low damage", "Be where your team fights, close enough to shoot too."));
    }
    let (_, key) = NOTES.iter().find(|(words, _)| note.contains(words))?;
    let family = skills::FAMILIES.iter().find(|f| f.key == *key)?;
    Some((Topic::Skill(family.key), family.title, reminder(family.key)))
}

/// What the fixed thresholds found, for skills nobody can be ranked in yet.
fn notes(report: &PlayerReport, scores: &[Score]) -> Vec<Candidate> {
    let ranked: Vec<&str> = skills::families(scores).iter().map(|f| f.family.key).collect();
    let found = report.insights.iter().filter(|i| i.verdict == Verdict::Improve);
    found
        .filter_map(|i| {
            let (topic, title, plan) = about(&i.message)?;
            if matches!(topic, Topic::Skill(key) if ranked.contains(&key)) {
                return None;
            }
            // "Only 12% of your first bullets hit. Pre-aim the spots…"
            let (evidence, advice) = i.message.split_once(". ")?;
            Some(Candidate {
                weight: NOTE,
                topic,
                focus: Focus { area: area(i.area), title: title.into(), evidence: format!("{evidence}."), advice: advice.into(), rounds: Vec::new() },
                plan: plan.into(),
            })
        })
        .collect()
}

fn capital(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

// ── How it went ──

fn summary(m: &Match, focus: &[Focus]) -> String {
    let (r, s) = (m.report, &m.report.stats);
    let went = match habits::result(r) {
        "win" => "won",
        "loss" => "lost",
        _ => "tied",
    };
    let mut said = vec![format!("You {went} {}–{} on {}, with {} kills and {} deaths.", r.rounds_won, r.rounds_lost, map_name(m.map), s.kills, s.deaths)];
    let rated = |r: &PlayerReport| (r.metrics.rating.rounds > 0).then(|| f64::from(r.metrics.rating.rating));
    if let Some(now) = rated(r) {
        let before: Vec<f64> = m.earlier.iter().filter_map(|r| rated(r)).collect();
        let usual = before.iter().sum::<f64>() / before.len().max(1) as f64;
        said.push(match before.len() {
            0 => format!("Your rating was {now:.2}, where 1.00 is an average match."),
            _ if (now - usual).abs() < 0.05 => format!("Your rating was {now:.2}, about your usual {usual:.2}."),
            _ => format!("Your rating was {now:.2}, {} your usual {usual:.2}.", if now > usual { "above" } else { "below" }),
        });
    }
    said.extend(sides(m));
    if let Some(first) = focus.first() {
        said.push(format!("The first thing to work on: {}.", lower(&first.title)));
    } else {
        said.push("No habit stands out that cost you rounds.".into());
    }
    said.extend(m.goals.iter().map(|(goal, verdict)| format!("Your goal “{goal}”: {verdict}.")));
    said.join(" ")
}

/// The first letter small, for a title in a sentence.
fn lower(title: &str) -> String {
    let mut chars = title.chars();
    chars.next().map(|first| first.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

/// The rounds won on each side, where one went much better than the other.
fn sides(m: &Match) -> Option<String> {
    let of = |side: &str| {
        let on = |r: &&cs2_analysis::timeline::RoundInfo| r.players.iter().any(|p| p.steamid == m.report.steamid && p.side == side);
        let played: Vec<_> = m.timeline.into_iter().flat_map(|t| &t.rounds).filter(on).collect();
        (played.iter().filter(|r| r.winner == side).count(), played.len())
    };
    let (t, ct) = (of("T"), of("CT"));
    if t.1 < 5 || ct.1 < 5 {
        return None;
    }
    let share = |(won, played): (usize, usize)| won as f64 / played as f64;
    if (share(t) - share(ct)).abs() < SIDES_APART {
        return None;
    }
    let (good, bad, good_side, bad_side) = if share(t) > share(ct) { (t, ct, "T", "CT") } else { (ct, t, "CT", "T") };
    Some(format!("Your team won {} of {} rounds on the {good_side} side, but only {} of {} on the {bad_side} side.", good.0, good.1, bad.0, bad.1))
}

// ── What went well ──

fn strengths(m: &Match, scores: &[Score]) -> Vec<String> {
    let me = m.report.steamid;
    let mut out = Vec::new();
    if let Some(t) = m.timeline {
        let won: Vec<_> = duels::clutches(t, me).into_iter().filter(|c| c.won).collect();
        if let Some(best) = won.iter().max_by_key(|c| c.opponents) {
            let more = if won.len() > 1 { format!(", one of {} clutches you won", words::number(won.len())) } else { String::new() };
            out.push(format!("You won a 1v{} in round {}{more}.", best.opponents, best.round));
        }
        let mine = t.rounds.iter().filter_map(|r| Some((r.number, r.players.iter().find(|p| p.steamid == me)?.kills)));
        let big: Vec<(i32, u32)> = mine.filter(|(_, kills)| *kills >= 3).collect();
        match big[..] {
            [] => {}
            [(round, kills)] => out.push(format!("You got {} kills in round {round}.", words::number(kills as usize))),
            _ => out.push(format!("You got three or more kills in {}.", rounds(&big.iter().map(|b| b.0).collect::<Vec<_>>()))),
        }
    }
    let families = skills::families(scores);
    let strong = families.iter().rev().filter(|f| f.percentile >= STRONG).filter_map(|f| {
        let of_it = scores.iter().filter(|s| f.family.metrics.contains(&s.metric.key));
        let best = of_it.filter(|s| s.percentile.is_some()).max_by(|a, b| a.percentile.unwrap_or(0.0).total_cmp(&b.percentile.unwrap_or(0.0)))?;
        Some(format!("{}: {} {}, {}.", f.family.title, lower(best.metric.label), fmt(best.metric, best.you?), rank(best.percentile?)))
    });
    let strong: Vec<String> = strong.take(2).collect();
    if strong.is_empty() {
        // One of an area: several are often about one thing.
        let mut areas = Vec::new();
        for i in m.report.insights.iter().filter(|i| i.verdict == Verdict::Strength) {
            if !areas.contains(&i.area) {
                areas.push(i.area);
                out.push(i.message.clone());
            }
        }
    }
    out.extend(strong);
    if out.is_empty() {
        out.extend(best_round(m));
    }
    out.truncate(MOST_STRENGTHS);
    out
}

/// The round the player hurt the enemy most in, when nothing else stands out.
fn best_round(m: &Match) -> Option<String> {
    let me = m.report.steamid;
    let mine = m.timeline?.rounds.iter().filter_map(|r| Some((r.number, r.players.iter().find(|p| p.steamid == me)?)));
    let (round, best) = mine.filter(|(_, p)| p.kills > 0).max_by_key(|(_, p)| p.damage)?;
    let kills = if best.kills == 1 { "a kill".to_string() } else { format!("{} kills", words::number(best.kills as usize)) };
    Some(format!("Your best round was round {round}: {kills} and {} damage.", best.damage))
}

// ── What to watch again ──

fn rewatch(m: &Match, mine: &[Mine], swing: &[SwingEvent]) -> Vec<Rewatch> {
    let at = |round: i32, seconds: f32, why: String| Rewatch { round, time: clock((seconds - LEAD_IN).max(0.0)), why };
    let mut costly: Vec<&Mine> = mine.iter().filter(|d| d.cost() >= COSTLY).collect();
    costly.sort_by(|a, b| b.cost().total_cmp(&a.cost()));
    let mut out: Vec<Rewatch> = costly
        .into_iter()
        .take(MOST_DEATHS_TO_REWATCH)
        .filter_map(|d| {
            let (before, after) = d.chances?;
            let place = d.death.place.as_deref().map(|p| format!(" {}", spot(m.map, p))).unwrap_or_default();
            let what: Vec<String> = d.lessons.iter().take(2).map(|l| way(*l).what.to_string()).collect();
            let what = if what.is_empty() { String::new() } else { format!(" {}.", capital(&listed(&what))) };
            let why = format!(
                "Your death{place}, {}v{}, took your team's chance from {} to {}.{what}",
                d.death.alive_team,
                d.death.alive_enemies,
                percent(before),
                percent(after)
            );
            Some(at(d.death.round, d.death.seconds, why))
        })
        .collect();
    let side = |round: i32| m.timeline?.round(round)?.players.iter().find(|p| p.steamid == m.report.steamid).and_then(|p| Side::from_short(&p.side));
    let kills = swing.iter().filter(|e| e.kind == SwingKind::Kill && e.killed && e.change >= BEST_MOMENT_POINTS);
    if let Some((e, side)) = kills.max_by(|a, b| a.change.total_cmp(&b.change)).and_then(|e| Some((e, side(e.round)?))) {
        let (before, after) = chances(e, side);
        let why = format!("Your best moment: this kill, {}v{}, took your team's chance from {} to {}.", e.alive.0, e.alive.1, percent(before), percent(after));
        out.push(at(e.round, e.seconds, why));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::habits::tests::{ME, death, played};
    use cs2_analysis::trends::METRICS;

    const OTHER: u64 = 9;

    /// A match in which I died as in `mine`, each costing 30 points, and the others as in `others`.
    fn reviewed(mine: Vec<Death>, others: Vec<Death>) -> Review {
        let died = mine.len() as i32;
        let mut p = played(1, "de_mirage", mine);
        p.m.report.stats.deaths = died;
        p.swing.iter_mut().for_each(|e| e.change = -0.3);
        let timeline = p.timeline.as_mut().unwrap();
        timeline.deaths.extend(others.into_iter().map(|d| Death { victim: OTHER, killer: Some(ME), ..d }));
        tell(&Match { report: &p.m.report, map: "de_mirage", earlier: &[], group: &[], timeline: p.timeline.as_ref(), swing: &p.swing, goals: vec![] })
    }

    fn near(round: i32, place: &str) -> Death {
        Death { nearest_teammate: Some(100.0), ..death(round, place) }
    }

    #[test]
    fn a_way_of_dying_counts_when_others_do_it_less() {
        let mine = || vec![death(1, "Ramp"), death(2, "Jungle"), death(3, "Market")];
        let alone = reviewed(mine(), vec![near(1, "Ramp"), near(2, "Ramp"), near(3, "Ramp"), death(3, "Ramp")]);
        let focus = &alone.focus[0];
        assert_eq!((focus.title.as_str(), focus.rounds.as_slice()), ("Fighting too far from teammates", &[1, 2, 3][..]));
        assert!(focus.evidence.starts_with("In all 3 of your deaths no teammate was close enough to trade you. That's 100%, against 25%"), "{}", focus.evidence);
        assert!(focus.evidence.ends_with("by 30 points."), "{}", focus.evidence);
        assert_eq!(alone.plan.len(), 1);
        assert!(alone.summary.contains("fighting too far from teammates"));

        let as_everyone = reviewed(mine(), vec![death(1, "Ramp"), death(2, "Ramp")]);
        assert!(as_everyone.focus.is_empty(), "{:?}", as_everyone.focus);
        assert!(as_everyone.summary.contains("No habit stands out"));
    }

    #[test]
    fn two_deaths_are_no_pattern_and_some_dont_count() {
        let after = Death { after_round_end: true, ..death(3, "Ramp") };
        let by_teammate = Death { teamkill: true, ..death(3, "Ramp") };
        let fell = Death { killer: None, ..death(3, "Ramp") };
        let review = reviewed(vec![death(1, "Ramp"), death(2, "Ramp"), after, by_teammate, fell], vec![near(1, "Ramp")]);
        assert!(review.focus.is_empty(), "{:?}", review.focus);
    }

    #[test]
    fn the_same_deaths_are_told_once() {
        // Alone each time, and at the same place each time.
        let review = reviewed(vec![death(1, "Ramp"), death(2, "Ramp"), death(3, "Ramp")], vec![near(1, "Market")]);
        assert_eq!(review.focus.len(), 1, "{:?}", review.focus);
        // Close to teammates, only the place is left.
        let review = reviewed(vec![near(1, "Ramp"), near(2, "Ramp"), near(3, "Ramp")], vec![near(1, "Market")]);
        assert_eq!(review.focus.len(), 1, "{:?}", review.focus);
        assert!(review.focus[0].evidence.starts_with("You died 3 times"), "{}", review.focus[0].evidence);
        // Where everyone dies, it's the map.
        let review = reviewed(vec![near(1, "Ramp"), near(2, "Ramp"), near(3, "Ramp")], vec![near(1, "Ramp")]);
        assert!(review.focus.is_empty(), "{:?}", review.focus);
    }

    fn score(key: &str, you: f64, previous: Option<f64>, percentile: f64) -> Score {
        let metric = METRICS.iter().find(|m| m.key == key).unwrap();
        Score { metric, you: Some(you), previous, group_avg: None, percentile: Some(percentile), previous_percentile: None, samples: 40 }
    }

    #[test]
    fn weak_skills_say_by_what_and_against_whom() {
        let weak = weak_skills(&[score("traded_deaths", 10.0, Some(30.0), 8.0), score("ttd", 500.0, None, 60.0)]);
        assert_eq!(weak.len(), 1, "an average skill is nothing to work on");
        let evidence = &weak[0].focus.evidence;
        assert!(evidence.contains("10.0%, worse than your average of 30.0%. That's better than only 8% of the players in your matches."), "{evidence}");
        // Trading is the same thing as dying far from teammates.
        assert!(weak[0].topic.same_as(Topic::Way(Lesson::NoTrade)));
        assert!(!weak[0].topic.same_as(Topic::Way(Lesson::Running)));
        let better = weak_skills(&[score("traded_deaths", 10.0, Some(5.0), 8.0)]);
        assert!(better[0].weight < weak[0].weight, "already getting better");
    }

    #[test]
    fn the_costliest_deaths_are_to_rewatch_first() {
        let mut p = played(1, "de_mirage", vec![near(1, "Ramp"), near(2, "Ramp"), near(3, "Ramp")]);
        for (e, change) in p.swing.iter_mut().zip([-0.05, -0.2, -0.3]) {
            e.change = change;
        }
        p.swing.push(SwingEvent { player: ME, round: 1, seconds: 3.0, kind: SwingKind::Kill, killed: true, alive: (5, 5), change: 0.25, ..Default::default() });
        let review = tell(&Match { report: &p.m.report, map: "de_mirage", earlier: &[], group: &[], timeline: p.timeline.as_ref(), swing: &p.swing, goals: vec![("Trade more".into(), "better".into())] });
        let at: Vec<(i32, &str)> = review.rewatch.iter().map(|r| (r.round, r.time.as_str())).collect();
        assert_eq!(at, [(3, "0:25"), (2, "0:25"), (1, "0:00")]);
        assert!(review.rewatch[2].why.starts_with("Your best moment"), "{}", review.rewatch[2].why);
        assert!(review.summary.ends_with("Your goal “Trade more”: better."), "{}", review.summary);
    }

    #[test]
    fn every_way_of_dying_has_its_own_words() {
        let ways: Vec<Way> = Lesson::ALL.into_iter().map(way).collect();
        for (i, a) in ways.iter().enumerate() {
            assert!(ways[..i].iter().all(|b| a.title != b.title && a.what != b.what && a.advice != b.advice && a.plan != b.plan), "{}", a.title);
        }
    }

    #[test]
    fn every_skill_family_has_a_line_to_keep_in_mind() {
        let unknown = reminder("");
        assert!(skills::FAMILIES.iter().all(|f| reminder(f.key) != unknown));
        assert!(NOTES.iter().all(|(_, key)| skills::FAMILIES.iter().any(|f| f.key == *key)));
    }

    #[test]
    fn notes_say_what_they_are_about() {
        // Bad at everything there is a note on.
        let mut report = played(1, "de_mirage", vec![]).m.report;
        let (s, m) = (&mut report.stats, &mut report.metrics);
        (s.opening_deaths, s.rounds_played, s.adr) = (5, 20, 40.0);
        (m.movement.first_shots_checked, m.movement.moving_first_shot_pct) = (20, 50.0);
        (m.aim.first_shots, m.aim.first_shot_accuracy_pct, m.aim.bullet_hits, m.aim.head_hit_pct) = (20, 10.0, 20, 5.0);
        (m.aim.spray_shots, m.aim.spray_accuracy_pct) = (40, 5.0);
        (m.engagements.sightings, m.engagements.crosshair_median_deg, m.engagements.crosshair_below_median_deg) = (20, 12.0, 3.0);
        (m.engagements.damaged, m.engagements.ttd_median_ms) = (10, 900.0);
        (m.angles.holds, m.angles.peeks, m.angles.fights, m.angles.unwatched, m.angles.exposed) = (10, 20, 20, 10, 10);
        (m.deaths.deaths, m.deaths.traded_pct, m.deaths.while_blind) = (10, 10.0, 3);
        (m.utility.flashes_thrown, m.utility.teammates_flashed, m.utility.unused_utility_per_death) = (5, 4, 400.0);
        report.insights = cs2_analysis::insights::evaluate(&report.stats, &report.metrics);
        let bad: Vec<&str> = report.insights.iter().filter(|i| i.verdict == Verdict::Improve).map(|i| i.message.as_str()).collect();
        assert_eq!(bad.len(), NOTES.len() + 2, "{bad:#?}");
        assert!(bad.iter().all(|note| about(note).is_some()), "{bad:#?}");
        assert!(NOTES.iter().all(|(words, _)| bad.iter().any(|note| note.contains(words))));
        assert_eq!(notes(&report, &[]).len(), bad.len());
        // Ranked, the rank is what counts.
        assert!(notes(&report, &[score("ttd", 900.0, None, 60.0)]).iter().all(|c| c.topic != Topic::Skill("reaction")));
    }

    #[test]
    fn a_match_saved_without_rounds_still_gets_a_review() {
        let p = played(1, "de_mirage", vec![]);
        let review = tell(&Match { report: &p.m.report, map: "de_mirage", earlier: &[], group: &[], timeline: None, swing: &[], goals: vec![] });
        assert!(review.summary.starts_with("You lost 1–2 on Mirage"), "{}", review.summary);
        assert!(review.rewatch.is_empty());
    }
}
