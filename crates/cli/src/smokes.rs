//! What a player could have done better with their smokes in a match: the ones
//! that missed a line-up that is thrown in their matches, with the change of
//! aim that would have fixed them, and for deaths in the open the throw that
//! would have hidden them.
//!
//! It is worked out from the throws a match is stored with
//! ([`cs2_analysis::thrown`]) and the map's shapes in the player's own copy of
//! CS2, which are kept in memory only.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use cs2_analysis::engagements::spaced;
use cs2_analysis::thrown::{How, Kind, Open, Throws, Thrown};
use cs2_analysis::replay::Clock;
use cs2_analysis::timeline::Timeline;
use cs2_store::Store;
use cs2_throws::advice::{self, Been, Cover, Mend};
use cs2_throws::flight;
use cs2_throws::ground::Ground;
use cs2_throws::release::{Technique, Thrower};
use cs2_throws::search::Way;
use cs2_throws::smoke::{BURNS, Filler};
use cs2_throws::{away, world, wrap};

use crate::local;

/// Throws from places and to places this close together are the same line-up.
const SAME: f64 = 48.0;
/// In how many rounds somebody has to have thrown it.
const ROUNDS: usize = 2;
/// A smoke that lands this far off missed its line-up; further off, it was
/// meant for another place.
const MISSED: std::ops::Range<f64> = 40.0..400.0;
/// A throw tried again on the installed map has to land this close to where it
/// did in the match: else the map has changed there, or somebody was in the way.
const AGREES: f64 = 20.0;
/// The share of a match's smokes for which that is so, on the same version of a map.
const SAME_MAP: f64 = 0.8;
/// A smoke that ends this close to where a fire burns may have landed in it.
const IN_FIRE: f64 = 200.0;
/// A mended throw flies about as long as the line-up: else it gets there by
/// another way than was meant. In ticks, or as a share if that is more.
const LONGER: (f64, f64) = (24.0, 0.2);
/// Faster than who threw the line-up by this, in units a second, is a movement
/// they didn't have.
const MOVES: f64 = 5.0;
/// How many deaths get a throw, at most.
const COVERS: usize = 3;

/// Why a smoke missed, and what to do about it.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Fix {
    /// Only if it was meant for the line-up. In 101 matches nothing told such
    /// throws apart from those meant for somewhere else (`examples/line_ups.rs`),
    /// so the app says "if". For all the others here the aim itself tells.
    Aim(Mend),
    /// With the same aim from a standstill, it would have landed there.
    StandStill,
    /// The aim was right, but on its way it hit an enemy,
    Struck,
    /// or landed in a fire, where a smoke goes off at once,
    Fire,
    /// or there was a closed door or a window.
    Shut,
}

/// A smoke that missed a line-up.
#[derive(Debug, Clone)]
pub struct Missed {
    /// What the game's clock showed when it left the hand.
    pub clock: Option<Clock>,
    /// Seconds into the round.
    pub seconds: f32,
    /// Where the line-up lands, and where it is thrown from.
    pub place: Option<String>,
    pub from: Option<String>,
    pub fix: Fix,
    /// In how many rounds of the player's matches the line-up was thrown.
    pub rounds: usize,
    /// To stand there in a practice match, looking where to aim.
    pub practice: Option<String>,
    /// The throw and the line-up, to look into.
    pub throw: Thrown,
    pub target: Thrown,
}

/// A throw that would have hidden the player from who shot them.
#[derive(Debug, Clone)]
pub struct Covering {
    /// Which of the timeline's deaths.
    pub death: usize,
    pub round: i32,
    pub clock: Option<Clock>,
    /// When it would have been thrown, in seconds into the round, and how long
    /// before the death that is.
    pub seconds: f32,
    pub before: f32,
    pub place: Option<String>,
    pub from: Option<String>,
    pub throw: Cover,
    /// Whether the player still had the smoke when they died.
    pub kept: bool,
    pub practice: String,
}

#[derive(Debug, Clone, Default)]
pub struct Smokes {
    /// In the order they were thrown.
    pub missed: Vec<Missed>,
    pub covers: Vec<Covering>,
    /// Why nothing could be worked out, for the player.
    pub why_not: Option<&'static str>,
}

/// One of them, whatever it is about.
#[derive(Debug, Clone)]
pub struct Tip {
    pub text: String,
    pub about: String,
    pub round: i32,
    /// Seconds into the round.
    pub seconds: f32,
    /// The console commands to try it in a practice match.
    pub practice: Option<String>,
}

impl Smokes {
    pub fn tips(&self) -> Vec<Tip> {
        let missed = self.missed.iter().map(|m| Tip { text: m.text(), about: m.about(), round: m.throw.round, seconds: m.seconds, practice: m.practice.clone() });
        let covers = self.covers.iter().map(|c| Tip { text: c.text(), about: c.about(), round: c.round, seconds: c.seconds, practice: Some(c.practice.clone()) });
        missed.chain(covers).collect()
    }
}

/// The last map used, by name and when the game's file was changed. A big one
/// is more than a gigabyte, so it is let go of again after a while.
struct Kept {
    map: String,
    changed: SystemTime,
    ground: Arc<Ground>,
    used: Instant,
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
const KEPT_FOR: Duration = Duration::from_secs(60);

/// A map from the game's folder, read the first time.
pub fn ground(csgo: &Path, map: &str) -> Result<Arc<Ground>> {
    let changed = world::file(csgo, map).metadata()?.modified()?;
    // Whoever needs the same map meanwhile waits for it.
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(k) = kept.as_mut().filter(|k| k.map == map && k.changed == changed) {
        k.used = Instant::now();
        return Ok(k.ground.clone());
    }
    // Not two at once.
    let first = kept.take().is_none();
    let ground = Arc::new(Ground::load(csgo, map).with_context(|| format!("reading {map}'s walls from CS2"))?);
    *kept = Some(Kept { map: map.into(), changed, ground: ground.clone(), used: Instant::now() });
    if first {
        std::thread::spawn(|| {
            loop {
                std::thread::sleep(KEPT_FOR / 4);
                let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
                if kept.as_ref().is_none_or(|k| k.used.elapsed() >= KEPT_FOR) {
                    *kept = None;
                    return;
                }
            }
        });
    }
    Ok(ground)
}

/// Thrown the same way from about the same place.
fn alike(a: &Thrown, b: &Thrown) -> bool {
    a.how == b.how && (a.strength - b.strength).abs() < 0.1 && away(a.feet, b.feet) < SAME
}

/// The same line-up.
fn same(a: &Thrown, b: &Thrown) -> bool {
    alike(a, b) && away(a.at, b.at) < SAME
}

/// The smokes of a player's matches on a map, with the match each is from.
pub struct Known<'a>(pub Vec<(i64, &'a Thrown)>);

impl<'a> Known<'a> {
    /// In how many rounds the line-up of `like` was thrown, leaving out one round.
    pub fn rounds(&self, like: &Thrown, without: (i64, i32)) -> usize {
        self.rounds_with(|t| same(t, like), without)
    }

    /// In how many rounds somebody threw something `like` that, leaving out one round.
    pub(crate) fn rounds_with(&self, like: impl Fn(&Thrown) -> bool, without: (i64, i32)) -> usize {
        let mut rounds: Vec<(i64, i32)> = self.0.iter().filter(|(_, t)| like(t)).map(|(m, t)| (*m, t.round)).filter(|r| *r != without).collect();
        rounds.sort_unstable();
        rounds.dedup();
        rounds.len()
    }

    /// The line-ups that `t` of match `id` may have been meant for: the throw
    /// that was thrown most among those that land close to each other, and in
    /// how many rounds. None if it landed one.
    fn meant(&self, id: i64, t: &Thrown) -> Vec<(&'a Thrown, usize)> {
        let mut found: Vec<(&Thrown, usize)> = Vec::new();
        for (m, o) in &self.0 {
            let off = away(o.at, t.at);
            if (*m, o.round) == (id, t.round) || !alike(o, t) || off >= MISSED.end {
                continue;
            }
            let rounds = self.rounds(o, (id, t.round));
            if rounds < ROUNDS {
                continue;
            }
            if off < MISSED.start {
                return Vec::new();
            }
            found.push((o, rounds));
        }
        found.sort_by_key(|(_, rounds)| std::cmp::Reverse(*rounds));
        let mut out: Vec<(&Thrown, usize)> = Vec::new();
        for (o, rounds) in found {
            if !out.iter().any(|(p, _)| away(p.at, o.at) < SAME) {
                out.push((o, rounds));
            }
        }
        out
    }
}

/// Whether a throw lands on the installed map where it did in the match.
fn agrees(ground: &Ground, t: &Thrown) -> bool {
    ground.throw(&t.thrower(), t.strength, flight::Kind::Smoke).is_some_and(|l| away(l.at, t.at) < AGREES)
}

/// Whether a smoke ended next to a fire that was burning.
fn in_fire(t: &Thrown, throws: &Throws) -> bool {
    let end = t.tick + t.ticks;
    throws.thrown.iter().any(|f| {
        let lit = f.tick + f.ticks;
        f.kind == Kind::Fire && (lit..=lit + BURNS).contains(&end) && away(f.at, t.at) < IN_FIRE
    })
}

/// How far up a player is when a jump throw's place is noted, from a standstill.
fn risen() -> f64 {
    Technique::Jump.thrower([0.0; 3], 0.0, 0.0, 0.0).feet[2]
}

/// The console commands to stand somewhere and look somewhere, for a practice match.
pub(crate) fn practice(feet: [f64; 3], pitch: f64, yaw: f64) -> String {
    let [x, y, z] = feet;
    let yaw = wrap(yaw);
    // Not setang_exact: that turns the body too, which leaves the player tilted.
    format!("setpos_exact {x:.2} {y:.2} {z:.2}; setang {pitch:.2} {yaw:.2} 0")
}

/// The map's name for a place as players write it: "T Spawn" for the game's
/// `TSpawn`, which [`spaced`] leaves together.
pub(crate) fn place_name(place: &str) -> String {
    let place = spaced(place);
    match place.strip_prefix("CT").map(|rest| ("CT", rest)).or_else(|| place.split_at_checked(1)) {
        Some((side, rest)) if rest.starts_with(char::is_uppercase) && rest[1..].starts_with(char::is_lowercase) => format!("{side} {rest}"),
        _ => place,
    }
}

fn named(ground: &Ground, at: [f64; 3]) -> Option<String> {
    ground.callout(at).map(place_name)
}

/// What `steamid` could have done better with their smokes in a match. Takes a
/// few seconds the first time for a map: not for a window's thread.
pub fn smokes(store: &Store, steamid: u64, match_id: i64) -> Result<Smokes> {
    smokes_among(store, steamid, steamid, match_id)
}

/// The same for `player`, with the line-ups of `steamid`'s matches.
pub fn smokes_among(store: &Store, steamid: u64, player: u64, match_id: i64) -> Result<Smokes> {
    let nothing = |why_not| Ok(Smokes { why_not: Some(why_not), ..Default::default() });
    let mine = store.player_matches(steamid, None)?;
    let this = mine.iter().find(|m| m.match_id == match_id).context("that player isn't in this match")?;
    let (Some(throws), Some(timeline)) = (store.throws(match_id)?, store.timeline(match_id)?) else {
        return nothing("No smoke tips: this match was saved before throws were recorded.");
    };
    if !throws.thrown.iter().any(|t| t.kind == Kind::Smoke) {
        return nothing("No smoke tips: this match's demo doesn't say how its smokes were thrown.");
    }
    let Some(csgo) = local::cs2_game_dir().filter(|dir| world::file(dir, &this.map).is_file()) else {
        return nothing("Smoke tips need CS2 on this computer, for the walls of its maps.");
    };
    let ground = ground(&csgo, &this.map)?;
    let mut others = Vec::new();
    for m in mine.iter().filter(|m| m.map == this.map && m.match_id != match_id) {
        others.extend(store.throws(m.match_id)?.map(|t| (m.match_id, t)));
    }
    let Some(missed) = missed(&ground, player, match_id, &throws, &timeline, this.tickrate, &others) else {
        return nothing("No smoke tips: the map has changed since this match.");
    };
    Ok(Smokes { missed, covers: covers(&ground, player, &throws, &timeline, this.tickrate), why_not: None })
}

/// The smokes that missed, unless the map has changed. `others` are the player's
/// other matches on it.
fn missed(ground: &Ground, steamid: u64, match_id: i64, throws: &Throws, timeline: &Timeline, tickrate: f32, others: &[(i64, Throws)]) -> Option<Vec<Missed>> {
    let smokes: Vec<&Thrown> = throws.thrown.iter().filter(|t| t.kind == Kind::Smoke).collect();
    // Only the map stopped these.
    let alone: Vec<&&Thrown> = smokes.iter().filter(|t| !t.struck && !in_fire(t, throws)).collect();
    let agree = alone.iter().filter(|t| agrees(ground, t)).count();
    if (agree as f64) < SAME_MAP * alone.len() as f64 {
        return None;
    }
    let all = others.iter().map(|(id, t)| (*id, t)).chain([(match_id, throws)]);
    let known = Known(all.flat_map(|(id, t)| t.thrown.iter().map(move |t| (id, t))).filter(|(_, t)| t.kind == Kind::Smoke).collect());
    Some(smokes.iter().filter(|t| t.steamid == steamid).filter_map(|t| known.missed(ground, match_id, t, throws, timeline, tickrate)).collect())
}

/// What would have landed `t` at the line-up, if that can be told. `other` is
/// whether where it landed is a known place for a throw from there itself.
fn fix(ground: &Ground, t: &Thrown, target: &Thrown, throws: &Throws, other: bool) -> Option<Fix> {
    let lands = |thrower: &Thrower| ground.throw(thrower, t.strength, flight::Kind::Smoke).map(|l| l.at);
    let own = lands(&t.thrower())?;
    if away(own, t.at) >= AGREES {
        // Not where the aim alone would have brought it.
        if away(own, target.at) >= SAME {
            return None;
        }
        return match () {
            _ if t.struck => Some(Fix::Struck),
            _ if in_fire(t, throws) => Some(Fix::Fire),
            _ if ground.may_be_shut(&t.thrower(), t.strength, flight::Kind::Smoke) => Some(Fix::Shut),
            _ => None,
        };
    }
    let fast = |t: &Thrown| t.speed[0].hypot(t.speed[1]);
    let as_there = Thrower { speed: target.speed, ..t.thrower() };
    if lands(&as_there).is_some_and(|at| away(at, target.at) < SAME) {
        // The aim was good enough: they moved in another way.
        let still = matches!(t.how, How::Stand | How::Crouch | How::Jump) && fast(t) > fast(target) + MOVES;
        return still.then_some(Fix::StandStill);
    }
    if other {
        return None;
    }
    let mend = advice::mend(ground, &t.thrower(), t.strength, target.at)?;
    let ticks = f64::from(target.ticks);
    ((f64::from(mend.landing.ticks) - ticks).abs() < LONGER.0.max(LONGER.1 * ticks)).then_some(Fix::Aim(mend))
}

impl Known<'_> {
    /// What `t`, a throw of match `id` with these `throws`, did wrong if it was
    /// meant for a known line-up.
    pub fn missed(&self, ground: &Ground, id: i64, t: &Thrown, throws: &Throws, timeline: &Timeline, tickrate: f32) -> Option<Missed> {
        // Somebody landed the same in another round: that was no accident.
        let other = self.rounds(t, (id, t.round)) > 0;
        let meant = self.meant(id, t).into_iter().filter(|(target, _)| agrees(ground, target));
        let fixes = meant.filter_map(|(target, rounds)| Some((target, rounds, fix(ground, t, target, throws, other)?)));
        // Of several, the smallest change.
        let change = |f: &Fix| if let Fix::Aim(m) = f { m.left.hypot(m.up) } else { 0.0 };
        let (target, rounds, fix) = fixes.min_by(|a, b| change(&a.2).total_cmp(&change(&b.2)))?;
        let (_, seconds) = timeline.at_tick(t.tick, tickrate)?;
        let [x, y, z] = t.feet;
        let spot = match t.how {
            How::Stand | How::Crouch => Some([x, y, z]),
            How::Jump => Some([x, y, z - risen()]),
            _ => None,
        };
        Some(Missed {
            clock: timeline.clock(t.round, seconds),
            seconds,
            place: named(ground, target.at),
            from: named(ground, t.feet),
            rounds,
            practice: spot.map(|spot| match fix {
                Fix::Aim(mend) => practice(spot, mend.pitch, mend.yaw),
                _ => practice(spot, t.pitch, t.yaw),
            }),
            fix,
            throw: t.clone(),
            target: target.clone(),
        })
    }
}

/// The best throw for each of the player's deaths in the open, and of those the best few.
fn covers(ground: &Ground, steamid: u64, throws: &Throws, timeline: &Timeline, tickrate: f32) -> Vec<Covering> {
    let deaths: Vec<&Open> = throws.open.iter().filter(|o| o.victim == steamid).collect();
    let (next, found) = (AtomicUsize::new(0), Mutex::new(Vec::new()));
    let threads = std::thread::available_parallelism().map_or(2, |n| n.get() / 2).clamp(1, 4).min(deaths.len());
    std::thread::scope(|scope| {
        for _ in 0..threads {
            scope.spawn(|| {
                let mut filler = Filler::default();
                while let Some(o) = deaths.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let been: Vec<Been> = o.been.iter().map(|(tick, feet)| Been { feet: feet.map(f64::from), before: o.tick - tick }).collect();
                    if let Some(cover) = advice::cover(ground, &mut filler, o.eye.map(f64::from), o.killer_eye.map(f64::from), &been) {
                        found.lock().unwrap_or_else(PoisonError::into_inner).push((*o, cover));
                    }
                }
            });
        }
    });
    let mut found = found.into_inner().unwrap_or_else(PoisonError::into_inner);
    // First those with a smoke left, then those that forgive the most.
    found.sort_by(|(a, x), (b, y)| b.kept.cmp(&a.kept).then(x.loose.total_cmp(&y.loose)));
    found.truncate(COVERS);
    found.sort_by_key(|(o, _)| o.tick);
    found
        .into_iter()
        .filter_map(|(o, throw)| {
            let (tick, feet) = o.been[throw.from];
            let (round, seconds) = timeline.at_tick(tick, tickrate)?;
            let feet = feet.map(f64::from);
            Some(Covering {
                death: o.death,
                round,
                clock: timeline.clock(round, seconds),
                seconds,
                before: (o.tick - tick) as f32 / tickrate,
                place: named(ground, throw.landing.at),
                from: named(ground, feet),
                throw,
                kept: o.kept,
                practice: practice(feet, throw.pitch, throw.yaw),
            })
        })
        .collect()
}

/// "1.2° left and 0.4° higher": less than a twentieth of a degree isn't said.
pub fn turn(mend: &Mend) -> String {
    let part = |by: f64, more: &str, less: &str| {
        let by = (by * 10.0).round() / 10.0;
        (by != 0.0).then(|| format!("{:.1}° {}", by.abs(), if by > 0.0 { more } else { less }))
    };
    let parts: Vec<String> = [part(mend.left, "left", "right"), part(mend.up, "higher", "lower")].into_iter().flatten().collect();
    parts.join(" and ")
}

pub(crate) fn button(way: Way) -> &'static str {
    match way.strength {
        1.0 => "the left button",
        0.0 => "the right button",
        _ => "both buttons",
    }
}

/// "Jump throw with both buttons": the left one alone isn't said.
pub(crate) fn way_name(way: Way) -> String {
    let how = match way.technique {
        Technique::Stand => "Standing throw",
        Technique::Crouch => "Crouched throw",
        Technique::Jump => "Jump throw",
        Technique::Run(0) => "Throw from a short run",
        Technique::Run(_) | Technique::Walk(_) => "Throw while running",
        Technique::RunTo(_, side) if side > 0 => "Throw while running left",
        Technique::RunTo(..) => "Throw while running right",
        Technique::RunJump(_) | Technique::RunJumpTo(..) => "Running jump throw",
    };
    if way.strength == 1.0 { how.into() } else { format!("{how} with {}", button(way)) }
}

fn how(how: How) -> &'static str {
    match how {
        How::Stand => "Standing throw",
        How::Crouch => "Crouched throw",
        How::Walk => "Throw while walking",
        How::Run => "Throw while running",
        How::Jump => "Jump throw",
        How::RunJump => "Running jump throw",
        How::Air => "Throw in the air",
    }
}

impl Missed {
    /// How far off it landed, in units.
    pub fn off(&self) -> f64 {
        away(self.throw.at, self.target.at)
    }

    /// "If this smoke was meant for the usual place at Top of Mid, it missed by
    /// 41 units: aim 1.2° left and 0.4° higher."
    pub fn text(&self) -> String {
        let (place, off) = (self.place.as_deref(), self.off());
        let why = match self.fix {
            Fix::Aim(mend) => {
                let place = place.map(|p| format!(" at {p}")).unwrap_or_default();
                return format!("If this smoke was meant for the usual spot{place}, it missed by {off:.0} units: aim {}.", turn(&mend));
            }
            Fix::StandStill => "you were still moving. With the same aim from a standstill it lands there",
            Fix::Struck => "your aim was right, but it hit an enemy on its way",
            Fix::Fire => "your aim was right, but it landed in a fire and went off there",
            Fix::Shut => "your aim was right, but a door or window was in its way",
        };
        format!("Your smoke{} missed by {off:.0} units: {why}.", place.map(|p| format!(" for {p}")).unwrap_or_default())
    }

    pub fn about(&self) -> String {
        let from = self.from.as_deref().map(|p| format!(" from {p}")).unwrap_or_default();
        let clock = self.clock.map(|c| format!(", {c}")).unwrap_or_default();
        format!("Round {}{clock} · {}{from} · landed there in {} rounds of your matches", self.throw.round, how(self.throw.how), self.rounds)
    }
}

impl Covering {
    /// "A smoke at Top of Mid would have hidden you from who shot you."
    pub fn text(&self) -> String {
        let place = self.place.as_deref().map(|p| format!(" at {p}")).unwrap_or_default();
        format!("A smoke{place} would have hidden you from who shot you.")
    }

    pub fn about(&self) -> String {
        let from = self.from.as_deref().map(|p| format!(" from {p}")).unwrap_or_default();
        let had = if self.kept { "your smoke stayed unused" } else { "you still had a smoke then, but not when you died" };
        let clock = self.clock.map(|c| format!(", {c}")).unwrap_or_default();
        format!("Round {}{clock} · {}{from}, where you were {:.0} seconds before you died · {had}", self.round, way_name(self.throw.way), self.before)
    }
}

pub fn print(s: &Smokes) {
    if let Some(why) = s.why_not {
        println!("\n{why}");
        return;
    }
    let tips = s.tips();
    if tips.is_empty() {
        return;
    }
    println!("\nSmokes. With the commands you stand there in a practice match with cheats on, with that aim.");
    for Tip { text, about, practice, .. } in tips {
        println!("  {text}\n    {about}");
        if let Some(practice) = practice {
            println!("    {practice}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_throws::flight::Landing;

    /// A standing throw in a round that landed at `x`.
    fn thrown(round: i32, x: f64) -> Thrown {
        Thrown {
            steamid: 1,
            kind: Kind::Smoke,
            round,
            tick: round * 1000,
            how: How::Stand,
            feet: [0.0; 3],
            eye: 64.0,
            speed: [0.0; 3],
            pitch: -20.0,
            yaw: 0.0,
            strength: 1.0,
            at: [x, 0.0, 0.0],
            ticks: 200,
            struck: false,
        }
    }

    fn mend(left: f64, up: f64) -> Mend {
        let landing = Landing { at: [0.0; 3], ticks: 200, bounces: 3, settled: true };
        Mend { left, up, landing, loose: 5.0, pitch: 0.0, yaw: 0.0 }
    }

    #[test]
    fn a_line_up_takes_two_other_rounds() {
        let missed = thrown(9, 100.0);
        let meant = |others: &[Thrown]| Known(others.iter().chain([&missed]).map(|t| (1, t)).collect()).meant(1, &missed).len();
        assert_eq!(meant(&[thrown(1, 0.0)]), 0);
        assert_eq!(meant(&[thrown(1, 0.0), thrown(1, 5.0)]), 0, "the same round twice");
        assert_eq!(meant(&[thrown(1, 0.0), thrown(2, 5.0)]), 1);
        let jumped = Thrown { how: How::Jump, ..thrown(2, 5.0) };
        assert_eq!(meant(&[thrown(1, 0.0), jumped]), 0, "thrown another way");
        let from_elsewhere = Thrown { feet: [60.0, 0.0, 0.0], ..thrown(2, 5.0) };
        assert_eq!(meant(&[thrown(1, 0.0), from_elsewhere]), 0);
        assert_eq!(meant(&[thrown(1, 600.0), thrown(2, 600.0)]), 0, "too far to be meant");
        assert_eq!(meant(&[thrown(1, 0.0), thrown(2, 5.0), thrown(3, 110.0), thrown(4, 112.0)]), 0, "it landed another");
        assert_eq!(meant(&[thrown(1, 0.0), thrown(2, 5.0), thrown(3, 300.0), thrown(4, 300.0)]), 2);
    }

    #[test]
    fn a_smoke_in_a_fire_that_burns() {
        let smoke = thrown(1, 100.0);
        let fire = |tick, x| Throws { thrown: vec![Thrown { kind: Kind::Fire, tick, ticks: 50, ..thrown(1, x) }], open: Vec::new() };
        assert!(in_fire(&smoke, &fire(1000, 0.0)));
        assert!(!in_fire(&smoke, &fire(1000, 400.0)), "elsewhere");
        assert!(!in_fire(&smoke, &fire(1160, 0.0)), "lit after the smoke was there");
        assert!(!in_fire(&smoke, &fire(600, 0.0)), "burnt out");
    }

    #[test]
    fn names_places_as_players_do() {
        let named = place_name;
        assert_eq!([named("TSpawn"), named("CTSpawn"), named("BDoors"), named("BombsiteA"), named("Catwalk"), named("TopofMid")], ["T Spawn", "CT Spawn", "B Doors", "Bombsite A", "Catwalk", "Top of Mid"]);
    }

    #[test]
    fn turns_read_as_a_player_makes_them() {
        assert_eq!(turn(&mend(1.21, 0.38)), "1.2° left and 0.4° higher");
        assert_eq!(turn(&mend(-0.72, -0.04)), "0.7° right");
        assert_eq!(turn(&mend(0.0, -2.0)), "2.0° lower");
    }

    #[test]
    fn only_says_what_was_meant_when_the_aim_shows_it() {
        let missed = |fix| Missed {
            clock: None,
            seconds: 20.0,
            place: Some("Top of Mid".into()),
            from: None,
            fix,
            rounds: 4,
            practice: None,
            throw: thrown(3, 41.2),
            target: thrown(1, 0.0),
        };
        assert_eq!(missed(Fix::Aim(mend(1.2, 0.4))).text(), "If this smoke was meant for the usual spot at Top of Mid, it missed by 41 units: aim 1.2° left and 0.4° higher.");
        assert_eq!(missed(Fix::Struck).text(), "Your smoke for Top of Mid missed by 41 units: your aim was right, but it hit an enemy on its way.");
        assert_eq!(missed(Fix::Struck).about(), "Round 3 · Standing throw · landed there in 4 rounds of your matches");
    }

    #[test]
    fn the_commands_put_a_player_there() {
        assert_eq!(practice([1.0, -2.5, 3.0], -20.0, 270.0), "setpos_exact 1.00 -2.50 3.00; setang -20.00 -90.00 0");
    }
}
