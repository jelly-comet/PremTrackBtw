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
use std::time::SystemTime;

use anyhow::{Context, Result};
use cs2_analysis::engagements::spaced;
use cs2_analysis::thrown::{How, Kind, Open, Throws, Thrown};
use cs2_analysis::replay::Clock;
use cs2_analysis::timeline::Timeline;
use cs2_store::Store;
use cs2_throws::advice::{self, Been, Cover, Mend};
use cs2_throws::flight;
use cs2_throws::ground::Ground;
use cs2_throws::release::Technique;
use cs2_throws::search::Way;
use cs2_throws::smoke::Filler;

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
/// How many deaths get a throw, at most.
const COVERS: usize = 3;

/// A smoke that missed a line-up.
#[derive(Debug, Clone)]
pub struct Missed {
    pub round: i32,
    /// What the game's clock showed when it left the hand.
    pub clock: Option<Clock>,
    /// Seconds into the round.
    pub seconds: f32,
    /// Where the line-up lands, and where it is thrown from.
    pub place: Option<String>,
    pub from: Option<String>,
    pub how: How,
    /// How far off it landed, in units.
    pub off: f64,
    pub mend: Mend,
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

/// The last maps used, by name and when the game's file was changed.
type Kept = Vec<(String, SystemTime, Arc<Ground>)>;
static MAPS: Mutex<Kept> = Mutex::new(Vec::new());
const KEPT: usize = 2;

/// A map from the game's folder, read the first time.
fn ground(csgo: &Path, map: &str) -> Result<Arc<Ground>> {
    let changed = csgo.join(format!("maps/{map}.vpk")).metadata()?.modified()?;
    // Whoever needs the same map meanwhile waits for it.
    let mut maps = MAPS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(i) = maps.iter().position(|(name, at, _)| name == map && *at == changed) {
        let known = maps.remove(i);
        maps.push(known);
    } else {
        let ground = Arc::new(Ground::load(csgo, map).with_context(|| format!("reading {map}'s walls from CS2"))?);
        maps.retain(|(name, ..)| name != map);
        maps.push((map.into(), changed, ground));
        if maps.len() > KEPT {
            maps.remove(0);
        }
    }
    Ok(maps.last().expect("just pushed").2.clone())
}

fn away(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

/// Thrown the same way from about the same place.
fn alike(a: &Thrown, b: &Thrown) -> bool {
    a.how == b.how && (a.strength - b.strength).abs() < 0.1 && away(a.feet, b.feet) < SAME
}

/// The smokes of a player's matches on a map, with the match each is from.
struct Known<'a>(Vec<(i64, &'a Thrown)>);

impl<'a> Known<'a> {
    /// In how many rounds the line-up of `like` was thrown, leaving out one round.
    fn rounds(&self, like: &Thrown, without: (i64, i32)) -> usize {
        let same = self.0.iter().filter(|(_, t)| alike(t, like) && away(t.at, like.at) < SAME);
        let mut rounds: Vec<(i64, i32)> = same.map(|(m, t)| (*m, t.round)).filter(|r| *r != without).collect();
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

/// How far up a player is when a jump throw's place is noted, from a standstill.
fn risen() -> f64 {
    Technique::Jump.thrower([0.0; 3], 0.0, 0.0, 0.0).feet[2]
}

/// The console commands to stand somewhere and look somewhere, for a practice match.
fn practice(feet: [f64; 3], pitch: f64, yaw: f64) -> String {
    let [x, y, z] = feet;
    let yaw = (yaw + 540.0).rem_euclid(360.0) - 180.0;
    format!("setpos_exact {x:.2} {y:.2} {z:.2}; setang_exact {pitch:.2} {yaw:.2} 0")
}

fn named(ground: &Ground, at: [f64; 3]) -> Option<String> {
    ground.callout(at).map(spaced)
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
        return nothing("The match was saved before throws were recorded.");
    };
    if !throws.thrown.iter().any(|t| t.kind == Kind::Smoke) {
        return nothing("This match's demo doesn't say how its smokes were thrown.");
    }
    let Some(csgo) = local::cs2_game_dir().filter(|dir| dir.join(format!("maps/{}.vpk", this.map)).is_file()) else {
        return nothing("Smoke tips need CS2 on this computer, for the walls of its maps.");
    };
    let ground = ground(&csgo, &this.map)?;
    let mut others = Vec::new();
    for m in mine.iter().filter(|m| m.map == this.map && m.match_id != match_id) {
        others.extend(store.throws(m.match_id)?.map(|t| (m.match_id, t)));
    }
    Ok(work_out(&ground, player, match_id, &throws, &timeline, this.tickrate, &others))
}

/// `others` are the player's other matches on the map.
fn work_out(ground: &Ground, steamid: u64, match_id: i64, throws: &Throws, timeline: &Timeline, tickrate: f32, others: &[(i64, Throws)]) -> Smokes {
    let smokes: Vec<&Thrown> = throws.thrown.iter().filter(|t| t.kind == Kind::Smoke).collect();
    let agree = smokes.iter().filter(|t| agrees(ground, t)).count();
    if (agree as f64) < SAME_MAP * smokes.len() as f64 {
        return Smokes { why_not: Some("The map has changed since this match, so its smokes can't be worked out."), ..Default::default() };
    }
    let all = others.iter().map(|(id, t)| (*id, t)).chain([(match_id, throws)]);
    let known = Known(all.flat_map(|(id, t)| t.thrown.iter().map(move |t| (id, t))).filter(|(_, t)| t.kind == Kind::Smoke).collect());
    let missed = smokes.iter().filter(|t| t.steamid == steamid).filter_map(|t| missed(ground, &known, match_id, t, timeline, tickrate)).collect();
    Smokes { missed, covers: covers(ground, steamid, throws, timeline, tickrate), why_not: None }
}

fn missed(ground: &Ground, known: &Known, match_id: i64, t: &Thrown, timeline: &Timeline, tickrate: f32) -> Option<Missed> {
    let meant = known.meant(match_id, t);
    if meant.is_empty() || !agrees(ground, t) {
        return None;
    }
    let mends = meant.into_iter().filter(|(target, _)| agrees(ground, target)).filter_map(|(target, rounds)| {
        let mend = advice::mend(ground, &t.thrower(), t.strength, target.at)?;
        Some((target, rounds, mend))
    });
    let (target, rounds, mend) = mends.min_by(|a, b| a.2.left.hypot(a.2.up).total_cmp(&b.2.left.hypot(b.2.up)))?;
    let (_, seconds) = timeline.at_tick(t.tick, tickrate)?;
    let [x, y, z] = t.feet;
    let spot = match t.how {
        How::Stand | How::Crouch => Some([x, y, z]),
        How::Jump => Some([x, y, z - risen()]),
        _ => None,
    };
    Some(Missed {
        round: t.round,
        clock: timeline.clock(t.round, seconds),
        seconds,
        place: named(ground, target.at),
        from: named(ground, t.feet),
        how: t.how,
        off: away(t.at, target.at),
        mend,
        rounds,
        practice: spot.map(|spot| practice(spot, mend.pitch, mend.yaw)),
        throw: (*t).clone(),
        target: target.clone(),
    })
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

fn button(strength: f64) -> &'static str {
    match strength {
        s if s > 0.75 => "left button",
        s if s < 0.25 => "right button",
        _ => "both buttons",
    }
}

/// "Standing throw", with the button if it isn't the left one.
pub fn way(way: Way) -> String {
    let how = if way.technique == Technique::Jump { "Jump throw" } else { "Standing throw" };
    if way.strength > 0.75 { how.into() } else { format!("{how} with {}", button(way.strength)) }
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
    /// "Your smoke for Top of Mid missed by 41 units: aim 1.2° left and 0.4° higher."
    pub fn text(&self) -> String {
        let place = self.place.as_deref().map(|p| format!(" for {p}")).unwrap_or_default();
        format!("Your smoke{place} missed by {:.0} units: aim {}.", self.off, turn(&self.mend))
    }

    pub fn about(&self) -> String {
        let from = self.from.as_deref().map(|p| format!(" from {p}")).unwrap_or_default();
        let clock = self.clock.map(|c| format!(", {c}")).unwrap_or_default();
        format!("Round {}{clock} · {}{from} · thrown in {} rounds of your matches", self.round, how(self.how), self.rounds)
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
        let had = if self.kept { "You died with that smoke unused." } else { "You still had a smoke then." };
        format!("{}{from}, where you were {:.0} seconds before. {had}", way(self.throw.way), self.before)
    }
}
