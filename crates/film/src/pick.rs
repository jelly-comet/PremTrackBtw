//! Chooses the best round and the most costly mistake, or two of a kind.
//!
//! Both go by the trained win-chance engine: how far the player's own kills,
//! plant and defuse moved their side's chance, and how far their death did.
//! A costly death is only a mistake when there is something to point at that
//! the player could have done otherwise, so every [`Reason`] is something the
//! demo shows, and a death counts for as much as its reasons do.

use anyhow::{Context, Result};
use cs2_analysis::replay::{BombAction, Demo, Kill, Replay, Side};
use cs2_analysis::weapons::{self, Kind};
use cs2_analysis::win::engine;

use crate::claim::UNITS_PER_METRE;
use crate::take::{Instant, Pose, Take};
use crate::world::{V3, World, add, dot, length, scale, sub};

/// Something the player did that counts for the round.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Act {
    /// Indexes [`Replay::kills`].
    Kill(usize),
    Plant,
    Defuse,
    /// Health taken off an enemy: only for a player without any of the above.
    Hurt { who: u8, from: i32, damage: i32 },
}

/// An [`Act`], and their side's chance just before and after it.
#[derive(Debug, Clone, PartialEq)]
pub struct Beat {
    pub tick: i32,
    pub act: Act,
    /// The frame `before` was asked at: a defuse counts from its first moment.
    pub since: i32,
    pub before: f64,
    pub after: f64,
}

/// Alone against the rest.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Clutch {
    pub tick: i32,
    pub against: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Best {
    /// Indexes [`Moments::takes`].
    pub take: usize,
    /// The ticks to show.
    pub from: i32,
    pub to: i32,
    /// In order, at least one.
    pub beats: Vec<Beat>,
    pub won: bool,
    pub clutch: Option<Clutch>,
    /// The hero died so soon after the last beat that it is shown, and has to
    /// be told. Indexes [`Replay::kills`].
    pub fell: Option<usize>,
    /// They defused the bomb with an enemy still around.
    pub contested_defuse: bool,
}

impl Best {
    /// Not much to look at: a kill or a plant in a round that was lost, one
    /// kill that decided little, or a bomb defused with nobody left to stop it.
    fn thin(&self) -> bool {
        let kills = self.beats.iter().filter(|b| matches!(b.act, Act::Kill(_))).count();
        let moved: f64 = self.beats.iter().map(|b| (b.after - b.before).max(0.0)).sum();
        let ordinary = self.clutch.is_none() && !self.contested_defuse && moved < DECIDED_SOMETHING;
        kills < 2 && (!self.won || ordinary) || kills == 0 && !self.contested_defuse
    }
}

/// What the player could have done otherwise.
#[derive(Debug, Clone, PartialEq)]
pub enum Reason {
    /// Went back to an enemy who had already hurt them.
    SameEnemy { enemy: u8, hurt_from: i32, hurt_to: i32, damage: i32 },
    /// Stepped out though the time was on their side.
    TimeWasTheirs,
    /// Stepped out though they were this many players up.
    Ahead,
    /// Ran at the enemy though they were at least two players up.
    Pushing { tick: i32, speed: f32 },
    /// The nearest teammate was too far away to trade them.
    Alone { teammate: u8, units: f32 },
    /// Stepped out where two or more enemies could see them.
    TwoAngles { enemies: Vec<u8> },
    /// Died with grenades that could have helped.
    Unused,
    /// Stepped out with little health.
    Low { health: i32 },
    /// Fired the first shot of the fight on the run.
    Running { shot: i32, speed: f32 },
    /// Had no gun in hand.
    NoGun { weapon: &'static str },
    /// Went on towards the killer while blind. Indexes [`Take::blinded`].
    Blind { blind: usize, speed: f32 },
    /// The crosshair was nowhere near where the enemy showed.
    CrosshairOff { degrees: f32 },
}

#[derive(Debug, Clone)]
pub struct Mistake {
    /// Indexes [`Moments::takes`].
    pub take: usize,
    /// The ticks to show.
    pub from: i32,
    pub to: i32,
    /// Just before it went wrong: where to stop and point.
    pub choice: i32,
    /// When a clear line to the killer opened, if one did.
    pub contact: Option<i32>,
    /// They opened that line themselves, by stepping out.
    pub stepped_out: bool,
    pub death: i32,
    /// Indexes [`Replay::kills`].
    pub kill: usize,
    pub before: f64,
    pub after: f64,
    /// The share of a lost lead that went with this death: see [`thrown_away`].
    pub thrown: f64,
    /// The clearest first. Empty: nothing to blame them for.
    pub reasons: Vec<Reason>,
    /// How clearly it could have been avoided, from 0 to 1.
    pub avoidable: f64,
    /// What speaks for them.
    pub excuses: Excuses,
}

impl Mistake {
    /// What there is to learn from it: the reason it is told with.
    pub fn lesson(&self) -> Option<&Reason> {
        // Grenades left over are worth a remark, and never what it came down to.
        if self.avoidable < WORTH_A_REMARK {
            return None;
        }
        self.reasons.iter().find(|r| !self.beside_the_point(r) && !matches!(r, Reason::Unused))
    }

    /// Whoever had to go had no one to wait for, and no time.
    pub fn beside_the_point(&self, reason: &Reason) -> bool {
        self.avoidable < CLEARLY_AVOIDABLE
            && (self.excuses.pressed || self.excuses.last_alive)
            && matches!(reason, Reason::Ahead | Reason::Pushing { .. } | Reason::Alone { .. } | Reason::TwoAngles { .. } | Reason::Low { .. })
    }
}

/// What a fair coach mentions before blaming anyone for a death.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Excuses {
    /// They had just killed someone. Indexes [`Replay::kills`].
    pub got_one: Option<usize>,
    /// A teammate killed the killer soon after. Indexes [`Replay::kills`].
    pub trade: Option<usize>,
    /// The bomb or the clock was running against them: someone had to go.
    pub pressed: bool,
    /// Nobody was left to go with, against two or more.
    pub last_alive: bool,
    /// Died blind from an enemy's flash. Indexes [`Take::blinded`].
    pub flashed: Option<usize>,
    /// Their side won the round all the same.
    pub won: bool,
}

/// What a film is about: the player's choice.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Show {
    /// The best round, then the most costly mistake. Without a clear one,
    /// another good round.
    #[default]
    Both,
    /// The two most costly mistakes. Without two clear ones, the death that
    /// says most, then the best round.
    Mistakes,
    /// The two best rounds.
    Good,
}

impl Show {
    pub const ALL: [Show; 3] = [Show::Mistakes, Show::Good, Show::Both];

    /// What it is called on a command line.
    pub fn name(self) -> &'static str {
        match self {
            Show::Both => "both",
            Show::Mistakes => "mistakes",
            Show::Good => "good",
        }
    }

    pub fn named(name: &str) -> Option<Show> {
        Show::ALL.into_iter().find(|show| show.name() == name)
    }
}

pub struct Moments {
    pub hero: u64,
    /// The rounds shown, in the order of the film.
    pub takes: Vec<Take>,
    /// `None` when two mistakes fill the film.
    pub best: Option<Best>,
    /// A clear mistake that cost less than `mistake`, and is told before it.
    pub lesser: Option<Mistake>,
    /// `None` when no death cost anything worth talking about, or nobody asked
    /// for one: then there is an `encore`.
    pub mistake: Option<Mistake>,
    /// The next best round, shown when there is no mistake to show.
    pub encore: Option<Best>,
    /// Rounds won by the hero's team and by the other before each take's.
    pub scores: Vec<(usize, usize)>,
}

/// Once the round is over only an enemy's shot is still part of it, not the
/// bomb or the server clearing up.
pub fn after_it_all(replay: &Replay, me: u8, death: usize) -> bool {
    let kill = &replay.kills[death];
    kill.tick >= replay.end_tick && kill.killer.is_none_or(|by| side_of(replay, by) == side_of(replay, me))
}

/// The hero's death this shortly after their best moment belongs to it.
pub const FELL_SECONDS: f32 = 3.0;
/// What is shown after a death.
const AFTER_FALL_SECONDS: f32 = 0.9;
const BEFORE_SECONDS: f32 = 4.0;
const AFTER_SECONDS: f32 = 2.5;
/// Beats further apart than this belong to different stretches of film.
const LONGEST_SECONDS: f32 = 60.0;
/// A teammate has this long to kill the killer.
pub const TRADE_SECONDS: f32 = 5.0;
/// "Nobody trades it" is only said when nobody does for this long.
pub const NEVER_TRADED_SECONDS: f32 = 10.0;
/// A flash with this much left hides the enemy.
pub const STILL_BLIND_SECONDS: f32 = 0.8;
/// Below this a death is nobody's mistake.
pub const CLEARLY_AVOIDABLE: f64 = 0.35;
/// A death that moved the chance by less than this cost nothing to speak of.
const WORTH_TALKING_ABOUT: f64 = 0.12;
/// Below this, not even a remark is fair.
const WORTH_A_REMARK: f64 = 0.28;
/// What one kill has to add to their chance to fill half a film.
const DECIDED_SOMETHING: f64 = 0.35;
/// What one kill has to add to their chance to say more than two in a lost round.
const CHANGED_THE_ROUND: f64 = 0.28;
/// A kill this shortly before their death makes it an exchange, not a gift.
const JUST_BEFORE_SECONDS: f32 = 5.0;
/// With less than this on the round clock the attackers have to go.
const HURRY_SECONDS: f32 = 20.0;
/// This early in a round nobody has had the time to use what they bought.
const EARLY_SECONDS: f64 = 20.0;
/// Grenades are for later than that.
const SAVED_SECONDS: f64 = 40.0;
/// With a kill this short a while before, it was all one fight.
const ONE_FIGHT_SECONDS: f32 = 1.5;
/// What was so when the enemy came into view says little about a fight that went on for longer.
const STILL_COUNTS_SECONDS: f32 = 1.0;
/// Nearer than this, standing still to shoot is no longer the point, in metres.
const CLOSE_METRES: f32 = 8.0;
/// This close to dead, how they fought matters less than that they did.
pub const NEARLY_DEAD: i32 = 20;
/// A killer killed this quickly was no gift to the enemy: they went in together.
const AT_ONCE_SECONDS: f32 = 2.0;
/// After planting this long ago, or while at it, they were where they had to be.
const BUSY_SECONDS: f32 = 6.0;
/// Alone for less than this before the round is decided is no clutch.
const SHORTEST_CLUTCH_SECONDS: f32 = 2.0;
/// Two players up, a fight won this long ago is over, and the next one is a choice.
const OVER_SECONDS: f32 = 1.5;
/// A lead counts once it has lasted this long: before that nobody has had the time to use it.
const LEAD_SECONDS: f32 = 2.5;
/// Whoever walks up to the next enemy this long after a kill chose to.
const NEXT_FIGHT_SECONDS: f32 = 3.0;
/// With the bomb down for longer, someone may be on it, and they have to look.
const MUST_LOOK_SECONDS: f32 = 30.0;
/// Faster than this nobody is hiding, in units per second.
pub const ON_THE_MOVE: f32 = 100.0;
/// How many deaths are looked at closely.
const DEATHS_LOOKED_AT: usize = 10;
/// What a second mistake has to have cost to be worth more than the best round, blame counted in.
const WORTH_HALF_A_FILM: f64 = 0.04;

/// The two moments of `hero`'s match. Without the map's `world` nothing is
/// said about who could see whom.
pub fn moments(demo: &Demo, world: Option<&World>, hero: u64, show: Show) -> Result<Moments> {
    let replays: Vec<Replay> = (1..=demo.rounds() as i32).filter_map(|round| demo.round(round).ok()).collect();
    let mut bests: Vec<(f64, usize, Best)> = Vec::new();
    let mut deaths: Vec<(f64, usize)> = Vec::new();
    for (i, replay) in replays.iter().enumerate() {
        let Some(me) = replay.player_index(hero) else { continue };
        if let Some(best) = best_of(replay, me) {
            bests.push((worth(&best), i, best));
        }
        if let Some((kill, before, after)) = own_death(replay, me) {
            deaths.push(((before - after).max(thrown_away(replay, me, kill, before)), i));
        }
    }
    if bests.is_empty() {
        bests.extend(most_hurt(demo, &replays, hero).map(|(i, best)| (0.0, i, best)));
    }
    bests.sort_by(|a, b| b.0.total_cmp(&a.0));
    let mut bests = bests.into_iter();
    let (_, best_round, best) = bests.next().context("there is nothing in this match to make a film of: the player never hurt an enemy")?;
    deaths.retain(|d| d.1 != best_round && d.0 >= WORTH_TALKING_ABOUT);
    deaths.sort_by(|a, b| b.0.total_cmp(&a.0));
    deaths.truncate(if show == Show::Good { 0 } else { DEATHS_LOOKED_AT });
    let encore = bests.next();
    // One ordinary kill doesn't fill half a film while there is more to see in another round.
    let filler = encore.as_ref().is_some_and(|e| e.2.thin());
    let watch = |(_, round, best): &(f64, usize, Best)| replays[*round].player_index(hero).map_or(0, |me| to_watch(best, &replays[*round], me));
    let encore = encore.into_iter().chain(bests.clone().filter(|_| filler)).max_by(|a, b| watch(a).cmp(&watch(b)).then(a.0.total_cmp(&b.0)));

    let mut chosen = vec![best_round];
    chosen.extend(deaths.iter().map(|d| d.1).chain(encore.iter().map(|e| e.1)));
    let rounds: Vec<i32> = chosen.iter().map(|&i| replays[i].round).collect();
    let mut takes = Take::read_rounds(demo, &rounds)?;
    // Only what could clearly have been avoided is called a mistake while there is a good round to show instead.
    let mistakes = (1..=deaths.len()).filter_map(|take| mistake_of(&takes[take], world, hero).map(|m| Mistake { take, ..m }));
    let (lesser, mistake) = if show == Show::Mistakes {
        most_telling(mistakes.collect())
    } else {
        // With nothing to point at in any of them, another good round says more.
        let most = mistakes.max_by(|a, b| clear(a).cmp(&clear(b)).then(costly(a).total_cmp(&costly(b))));
        let most = most.filter(|m| match &encore {
            // Told gently or not, it has to have something to name.
            Some(_) => clear(m) || filler && m.lesson().is_some(),
            None => true,
        });
        (None, most)
    };
    let encore = encore.filter(|_| mistake.is_none());
    // Which of the takes are shown, in the order of the film.
    let shown = match (&lesser, &mistake) {
        (Some(lesser), Some(mistake)) => vec![lesser.take, mistake.take],
        (_, Some(mistake)) if show == Show::Mistakes => vec![mistake.take, 0],
        (_, Some(mistake)) => vec![0, mistake.take],
        (_, None) => [0].into_iter().chain(encore.as_ref().map(|_| takes.len() - 1)).collect(),
    };

    // A recording can begin in the middle of a match: rounds and score go by the game's count.
    let missed = demo.missed_rounds();
    let earlier = if missed > 0 { demo.score_at(replays[0].live_tick)? } else { (0, 0) };
    takes.iter_mut().for_each(|take| take.replay.round += missed);
    let score_before = |round: usize| {
        let score = score_before(&replays, round, hero);
        let first = replays[0].players.iter().find(|p| is_teammate(&replays[round], hero, p.steamid)).map(|p| p.side);
        let (own, other) = if first == Some(Side::Ct) { (earlier.1, earlier.0) } else { earlier };
        (score.0 + own, score.1 + other)
    };

    let scores = shown.iter().map(|&take| score_before(chosen[take])).collect();
    let mut takes: Vec<Option<Take>> = takes.into_iter().map(Some).collect();
    let kept = shown.iter().filter_map(|&take| takes[take].take()).collect();
    let place = |take: usize| shown.iter().position(|&s| s == take);
    let moved = |m: Mistake| place(m.take).map(|take| Mistake { take, ..m });
    Ok(Moments {
        hero,
        takes: kept,
        best: place(0).map(|take| Best { take, ..best }),
        lesser: lesser.and_then(moved),
        mistake: mistake.and_then(moved),
        encore: encore.map(|(_, _, e)| Best { take: 1, ..e }),
        scores,
    })
}

/// Whether a death could clearly have been avoided, and by what.
fn clear(m: &Mistake) -> bool {
    !m.reasons.is_empty() && m.avoidable >= CLEARLY_AVOIDABLE
}

/// For a film about mistakes: the most costly clear one and, before it, the
/// next one that is clear as well and cost something, sooner about something else. Without a clear
/// one, a death there is something to say about, or else the one that cost
/// most. `mistakes` begin with what moved the round most.
fn most_telling(mistakes: Vec<Mistake>) -> (Option<Mistake>, Option<Mistake>) {
    let kind = |m: &Mistake| m.lesson().map(std::mem::discriminant);
    // Of two as good, the first.
    let telling = |a: &&Mistake, b: &&Mistake| {
        let of = |m: &Mistake| (clear(m), m.lesson().is_some());
        of(a).cmp(&of(b)).then(costly(a).total_cmp(&costly(b))).then(b.take.cmp(&a.take))
    };
    let Some(most) = mistakes.iter().max_by(telling) else { return (None, None) };
    let others = mistakes.iter().filter(|m| clear(most) && clear(m) && costly(m) >= WORTH_HALF_A_FILM && m.take != most.take);
    let lesser = others.max_by(|a, b| (kind(a) != kind(most)).cmp(&(kind(b) != kind(most))).then(telling(a, b)));
    (lesser.cloned(), Some(most.clone()))
}

/// The round in which the hero took the most health off one enemy, for a
/// player who never did more than that.
fn most_hurt(demo: &Demo, replays: &[Replay], hero: u64) -> Option<(usize, Best)> {
    let of_round = |(i, replay): (usize, &Replay)| {
        let me = replay.player_index(hero)?;
        let hits = Take::hits(demo, replay);
        let mine = |h: &&crate::take::Hit| h.by == Some(me) && h.tick <= replay.end_tick && side_of(replay, h.who) != side_of(replay, me);
        let hurt = (0..replay.players.len() as u8).filter_map(|who| {
            let on = || hits.iter().filter(mine).filter(|h| h.who == who && h.damage > 0);
            Some((on().map(|h| h.damage).sum::<i32>(), on().next()?.tick, on().next_back()?.tick, who))
        });
        let (damage, from, to, who) = hurt.max()?;
        let side = side_of(replay, me);
        let beat = Beat { tick: to, act: Act::Hurt { who, from, damage }, since: from - 2, before: chance(replay, side, from - 2), after: chance(replay, side, to) };
        let second = replay.tickrate;
        let (until, fell) = goes_on(replay, me, to);
        let best = Best {
            take: 0,
            from: (from - (BEFORE_SECONDS * second) as i32).max(replay.live_tick),
            to: until,
            beats: vec![beat],
            won: replay.winner == Some(side),
            clutch: None,
            fell,
            contested_defuse: false,
        };
        Some((damage, i, best))
    };
    replays.iter().enumerate().filter_map(of_round).max_by_key(|r| r.0).map(|(_, i, best)| (i, best))
}

/// Whether someone is on the hero's team, by a round the hero is in.
fn is_teammate(replay: &Replay, hero: u64, id: u64) -> bool {
    let side = |id: u64| replay.player_index(id).map(|i| side_of(replay, i));
    side(id).is_some() && side(id) == side(hero)
}

/// Rounds won by the hero's team and the other before `round` of `replays`.
fn score_before(replays: &[Replay], round: usize, hero: u64) -> (usize, usize) {
    // Whoever is in the round says which side the hero's team was on in one the hero missed.
    let teammate = |id: u64| is_teammate(&replays[round], hero, id);
    let mut score = (0, 0);
    for replay in &replays[..round] {
        let own = replay.players.iter().find(|p| p.steamid == hero).or(replay.players.iter().find(|p| teammate(p.steamid)));
        match (own, replay.winner) {
            (Some(p), Some(winner)) if p.side == winner => score.0 += 1,
            (Some(_), Some(_)) => score.1 += 1,
            _ => {}
        }
    }
    score
}

pub fn side_of(replay: &Replay, player: u8) -> Side {
    replay.players[usize::from(player)].side
}

/// The chance of `side` at `tick`, by the app's engine. The result once it is decided.
pub fn chance(replay: &Replay, side: Side, tick: i32) -> f64 {
    if tick >= replay.end_tick
        && let Some(winner) = replay.winner
    {
        return f64::from(u8::from(winner == side));
    }
    let t = engine().t_chance(replay, tick).clamp(0.0, 1.0);
    if side == Side::T { t } else { 1.0 - t }
}

/// The ticks of the frames just before and just after something at `tick`.
pub fn around(replay: &Replay, tick: i32) -> (i32, i32) {
    let after = replay.frames.partition_point(|f| f.tick <= tick);
    let before = replay.frames.partition_point(|f| f.tick < tick).saturating_sub(1);
    (replay.frames[before].tick, replay.frames.get(after).map_or(replay.last_tick, |f| f.tick))
}

/// Hits no further apart than this are one fight.
const SAME_FIGHT_SECONDS: f32 = 0.75;

/// The last frame before `shooter` began to hit `victim` in the fight that ended
/// at `tick`: what the fight was worth is counted from there, not from the last
/// bullet. But not from before something else that changed the round.
pub fn fight_began(take: &Take, shooter: u8, victim: u8, tick: i32) -> i32 {
    let replay = &take.replay;
    let gap = (SAME_FIGHT_SECONDS * replay.tickrate) as i32;
    let hits = take.hits.iter().rev().filter(|h| h.by == Some(shooter) && h.who == victim && h.tick <= tick);
    let first = hits.map(|h| h.tick).try_fold(tick, |first, hit| if first - hit <= gap { Ok(hit) } else { Err(first) }).unwrap_or_else(|first| first);
    let events = replay.kills.iter().map(|k| k.tick).chain(replay.bomb.iter().map(|b| b.tick));
    let other = events.filter(|t| *t < tick).max().map_or(replay.first_tick, |t| around(replay, t).1);
    around(replay, first).0.max(other.min(around(replay, tick).0))
}

/// A kill of the other side, before the round is decided.
fn counts(replay: &Replay, kill: &Kill, by: u8) -> bool {
    kill.killer == Some(by) && side_of(replay, by) != side_of(replay, kill.victim) && kill.tick <= replay.end_tick
}

/// Whether a player shown alive at tick `shown` is dead by `tick`. An earlier
/// death says nothing: who takes over a bot is alive again.
pub fn died_since(replay: &Replay, player: u8, shown: i32, tick: f64) -> bool {
    replay.kills.iter().any(|k| k.victim == player && shown <= k.tick && f64::from(k.tick) <= tick)
}

/// Living players of the hero's side, the hero counted if alive, and of the other, at `tick`.
pub fn alive(replay: &Replay, me: u8, tick: i32) -> (usize, usize) {
    let frame = &replay.frames[replay.frames.partition_point(|f| f.tick <= tick).saturating_sub(1)];
    let living = frame.states.iter().filter(|s| !died_since(replay, s.player, frame.tick, tick.into()));
    let own = living.clone().filter(|s| side_of(replay, s.player) == side_of(replay, me)).count();
    (own, living.count() - own)
}

/// The player who plants or defuses: the last to carry the bomb, or the one at it.
fn at_the_bomb(replay: &Replay, action: BombAction, tick: i32) -> Option<u8> {
    let frames = replay.frames[..replay.frames.partition_point(|f| f.tick < tick)].iter().rev().take(16);
    let doing = |f: &cs2_analysis::replay::Frame| {
        f.states.iter().find(|s| if action == BombAction::Planted { s.gear.bomb } else { s.gear.defusing }).map(|s| s.player)
    };
    frames.filter_map(doing).next()
}

/// The last frame before the player began the defuse that was done at `tick`.
fn defuse_began(replay: &Replay, player: u8, tick: i32) -> i32 {
    let before = replay.frames[..replay.frames.partition_point(|f| f.tick < tick)].iter().rev();
    let busy = |f: &&cs2_analysis::replay::Frame| f.states.iter().any(|s| s.player == player && s.gear.defusing);
    // The very last frame may already say that it is done.
    before.skip(1).find(|f| !busy(f)).map_or(replay.first_tick, |f| f.tick)
}

/// The kills of `me` that count, from one tick to another, both in it.
pub fn kills_between(replay: &Replay, me: u8, from: i32, to: i32) -> usize {
    replay.kills.iter().filter(|k| counts(replay, k, me) && (from..=to).contains(&k.tick)).count()
}

/// The hero's best stretch of a round, if they did anything in it.
fn best_of(replay: &Replay, me: u8) -> Option<Best> {
    let side = side_of(replay, me);
    // Nobody shows the round in which they shot a teammate.
    if replay.kills.iter().any(|k| k.killer == Some(me) && k.victim != me && side_of(replay, k.victim) == side) {
        return None;
    }
    let beat = |tick: i32, act: Act| {
        let (before, after) = around(replay, tick);
        let since = if act == Act::Defuse { defuse_began(replay, me, tick) } else { before };
        Beat { tick, act, since, before: chance(replay, side, since), after: chance(replay, side, after.max(tick)) }
    };
    let kills = replay.kills.iter().enumerate().filter(|(_, k)| counts(replay, k, me));
    let mut beats: Vec<Beat> = kills.map(|(i, k)| beat(k.tick, Act::Kill(i))).collect();
    for b in replay.bomb.iter().filter(|b| b.tick <= replay.end_tick && at_the_bomb(replay, b.action, b.tick) == Some(me)) {
        beats.push(beat(b.tick, if b.action == BombAction::Planted { Act::Plant } else { Act::Defuse }));
    }
    beats.sort_by_key(|b| b.tick);
    let won = replay.winner == Some(side);
    let shortest = (SHORTEST_CLUTCH_SECONDS * replay.tickrate) as i32;
    let clutch = clutch_of(replay, me).filter(|c| won && replay.end_tick - c.tick >= shortest);
    let longest = (LONGEST_SECONDS * replay.tickrate) as i32;
    let runs = (0..beats.len()).map(|i| {
        // Who dies and goes on as a bot starts anew.
        let same_life = |b: &Beat| !replay.kills.iter().any(|k| k.victim == me && (beats[i].tick..b.tick).contains(&k.tick));
        let run: Vec<Beat> = beats[i..].iter().take_while(|b| b.tick - beats[i].tick <= longest && same_life(b)).cloned().collect();
        let second = |s: f32| (s * replay.tickrate) as i32;
        let (first, last) = (run[0].tick, run[run.len() - 1].tick);
        let (to, fell) = goes_on(replay, me, last);
        let from = clutch.filter(|c| c.tick < first).map_or(first, |c| c.tick.max(first - second(8.0)));
        Best {
            take: 0,
            from: (from - second(BEFORE_SECONDS)).max(replay.live_tick),
            to,
            won,
            fell,
            contested_defuse: run.iter().any(|b| b.act == Act::Defuse && alive(replay, me, b.tick).1 > 0),
            // Only told with how it ended.
            clutch: clutch.filter(|c| c.tick <= last && i + run.len() == beats.len()),
            beats: run,
        }
    });
    runs.max_by(|a, b| worth(a).total_cmp(&worth(b)))
}

/// The last tick to show after the hero's last beat, at `last`, and their death
/// if it comes that soon.
fn goes_on(replay: &Replay, me: u8, last: i32) -> (i32, Option<usize>) {
    let second = |s: f32| (s * replay.tickrate) as i32;
    let soon = |k: &Kill| k.victim == me && (last..=last + second(FELL_SECONDS)).contains(&k.tick);
    let fell = replay.kills.iter().position(soon);
    let to = fell.map_or(last + second(AFTER_SECONDS), |d| replay.kills[d].tick + second(AFTER_FALL_SECONDS));
    (to.min(replay.last_tick), fell)
}

/// The moment the hero was left alone against the rest, if they were.
fn clutch_of(replay: &Replay, me: u8) -> Option<Clutch> {
    let left_alone = |k: &&Kill| {
        k.victim != me && k.tick < replay.end_tick && side_of(replay, k.victim) == side_of(replay, me) && alive(replay, me, k.tick).0 == 1
    };
    let last = replay.kills.iter().find(left_alone)?;
    let against = alive(replay, me, last.tick).1;
    let frame = &replay.frames[replay.frames.partition_point(|f| f.tick <= last.tick).saturating_sub(1)];
    let lives = frame.states.iter().any(|s| s.player == me) && !died_since(replay, me, frame.tick, last.tick.into());
    (lives && against > 0).then_some(Clutch { tick: last.tick, against })
}

/// How good a stretch is, to look at and for the round.
fn worth(best: &Best) -> f64 {
    let moved: f64 = best.beats.iter().map(|b| (b.after - b.before).max(0.0)).sum();
    let kills = best.beats.iter().filter(|b| matches!(b.act, Act::Kill(_))).count();
    let fun = 0.12 * kills.saturating_sub(1) as f64 + best.clutch.map_or(0.0, |c| 0.15 + 0.15 * c.against as f64);
    let defused = if best.contested_defuse { 0.15 } else { 0.0 };
    (moved + fun + defused) * if best.won { 1.0 } else { 0.4 }
}

/// What to show for a second good round instead of one ordinary kill, best
/// last: then how much it is [`worth`] decides.
fn to_watch(best: &Best, replay: &Replay, me: u8) -> u8 {
    let kills = best.beats.iter().filter(|b| matches!(b.act, Act::Kill(_))).count();
    let moved: f64 = best.beats.iter().map(|b| (b.after - b.before).max(0.0)).sum();
    let last = best.beats.last().is_some_and(|b| alive(replay, me, b.tick).1 == 0);
    match (best.won, kills) {
        // More than one thing done for a round that was won.
        (true, 1..) if best.beats.len() > 1 => 3,
        // One kill that ended the round, or nearly.
        (true, 1) if last || moved >= CHANGED_THE_ROUND => 2,
        (false, 2..) => 1,
        _ => 0,
    }
}

/// The hero's death to an enemy while the round was on: which kill it was,
/// and their side's chance before the fight and after the death.
fn own_death(replay: &Replay, me: u8) -> Option<(usize, f64, f64)> {
    let (i, kill) = replay.kills.iter().enumerate().find(|(_, k)| k.victim == me)?;
    let killer = kill.killer.filter(|k| side_of(replay, *k) != side_of(replay, me))?;
    if kill.tick >= replay.end_tick || weapons::kind(&kill.weapon) == Kind::Other || killer == me {
        return None;
    }
    let (before, after) = around(replay, kill.tick);
    let side = side_of(replay, me);
    Some((i, chance(replay, side, before), chance(replay, side, after)))
}

/// Far ahead, one death hardly moves the chance, and still that is how a round
/// is given away: when it was lost with more players than they had, and nobody
/// got the killer, everyone who was alive then answers for their share of it.
fn thrown_away(replay: &Replay, me: u8, kill: usize, before: f64) -> f64 {
    let Kill { tick, killer, .. } = replay.kills[kill];
    let side = side_of(replay, me);
    let (own, enemies) = alive(replay, me, tick - 1);
    let traded = killer.is_some_and(|k| traded(replay, k, side, tick));
    let lost = replay.winner == Some(side.other());
    if own > enemies && lost && !traded { before / own as f64 } else { 0.0 }
}

fn bomb_down(replay: &Replay, tick: i32) -> bool {
    replay.bomb.iter().any(|b| b.action == BombAction::Planted && b.tick <= tick)
}

fn costly(m: &Mistake) -> f64 {
    let blame = if m.avoidable < CLEARLY_AVOIDABLE { m.avoidable * 0.4 } else { m.avoidable };
    // A round that was won all the same cost them little; one that was never in danger, nothing.
    let price = match (m.excuses.won, m.after >= 0.5) {
        (false, _) => 1.0,
        (true, false) => 0.5,
        (true, true) => 0.1,
    };
    (m.before - m.after).max(m.thrown).max(0.0) * blame * price
}

/// Who can see whom in a take.
pub struct Eyes<'a> {
    pub take: &'a Take,
    pub world: &'a World,
}

/// As in the analysis: smoke clouds as spheres, and the edges of a 16:9 screen.
const SMOKE_CENTRE: f32 = 60.0;
const SMOKE_RADIUS: f32 = 140.0;
const HALF_SCREEN: (f32, f32) = (53.0, 37.0);
/// A line closed for this long is a new one when it opens again.
const REOPENS_SECONDS: f32 = 1.0;
/// Whose steps opened a line is told from where both were this long before.
const JUST_NOW_SECONDS: f32 = 0.25;
/// Going across someone's view this fast is stepping out, in units per second.
const STEPPING_OUT: f32 = 60.0;
/// And by this much faster than the other one does.
const CLEARLY_FASTER: f32 = 15.0;
/// Who comes less far than this, in units, has shuffled and not stepped out.
const A_STEP: f32 = 1.0 * UNITS_PER_METRE;
/// Going for someone: so far in the two seconds before, and at least half of it towards them.
const A_WALK: f32 = 3.0 * UNITS_PER_METRE;
/// Who comes this much closer in two seconds is the one who came.
const THEY_CAME: f32 = 1.7 * UNITS_PER_METRE;
/// Long enough to get out of sight after being hit.
const HAD_TIME_SECONDS: f32 = 2.5;
/// With more players than they have, less is enough to get out of sight.
const HAD_TIME_AHEAD_SECONDS: f32 = 1.5;
/// A death that cost this much is worth telling though the round was won.
const COSTLY_ALL_THE_SAME: f64 = 0.15;
/// Going for the enemy further than this from everyone else is going alone.
const ON_THEIR_OWN: f32 = 14.0 * UNITS_PER_METRE;
/// Who was hit by somebody else this shortly before is still busy with that.
const STILL_HURTING_SECONDS: f32 = 4.0;
/// A fight this long after the last hit is another fight, in seconds.
const ANOTHER_FIGHT_SECONDS: f32 = 2.0;

pub fn eye(pose: &Pose) -> V3 {
    add(pose.at, [0.0, 0.0, 64.0 - 18.0 * pose.crouch])
}

fn chest(pose: &Pose) -> V3 {
    add(pose.at, [0.0, 0.0, 0.7 * (64.0 - 18.0 * pose.crouch)])
}

impl Eyes<'_> {
    fn clear(&self, tick: i32, a: V3, b: V3) -> bool {
        let smokes = self.take.replay.smokes.iter().filter(|s| s.start <= tick && tick <= s.end);
        let smoked = smokes.map(|s| [s.x, s.y, s.z + SMOKE_CENTRE]).any(|centre| {
            let way = sub(b, a);
            let share = (dot(sub(centre, a), way) / dot(way, way).max(1e-6)).clamp(0.0, 1.0);
            length(sub(add(a, scale(way, share)), centre)) <= SMOKE_RADIUS
        });
        !smoked && self.world.sees(a, b)
    }

    /// Whether `a` has a clear line to `b`'s head or chest, looking or not.
    pub fn line(&self, tick: i32, a: &Pose, b: &Pose) -> bool {
        self.clear(tick, eye(a), eye(b)) || self.clear(tick, eye(a), chest(b))
    }

    /// Enemies of `player` with a clear line to them and them on their screen,
    /// none of them blinded.
    pub fn seen_by(&self, tick: i32, player: u8) -> Vec<u8> {
        let poses = self.take.poses_at(f64::from(tick));
        let Some(me) = poses.iter().find(|p| p.player == player) else { return Vec::new() };
        let enemy = |p: &&Pose| side_of(&self.take.replay, p.player) != side_of(&self.take.replay, player);
        let seconds_since = |t: i32| (tick - t) as f32 / self.take.replay.tickrate;
        let blind = |p: &Pose| self.take.blinded.iter().any(|b| b.who == p.player && b.tick <= tick && seconds_since(b.tick) < b.seconds);
        poses.iter().filter(enemy).filter(|p| !blind(p)).filter(|p| crosshair_off(p, me).1 && self.line(tick, p, me)).map(|p| p.player).collect()
    }

    /// Whether `a` opened the line to `b` that is clear at `contact`: it isn't
    /// there with only `b` moved on from where both were just before.
    fn opened_by(&self, a: u8, b: u8, contact: i32) -> bool {
        let at = |player: u8, tick: i32| self.take.pose_at(player, tick.into());
        let line = |a: Option<Pose>, b: Option<Pose>| a.zip(b).is_some_and(|(a, b)| self.line(contact, &a, &b));
        // A swing in place opens it in the last moment, and the enemy's walk over the last second.
        [JUST_NOW_SECONDS, 1.0].into_iter().all(|seconds| {
            let before = contact - (seconds * self.take.replay.tickrate) as i32;
            line(at(a, contact), at(b, before)) || !line(at(a, before), at(b, contact))
        })
    }

    /// When the line from `a` to `b` opened that was still open just before `tick`.
    fn opened(&self, a: u8, b: u8, tick: i32) -> Option<i32> {
        let gap = (REOPENS_SECONDS * self.take.replay.tickrate) as i32;
        let mut first = None;
        for now in (self.take.replay.live_tick..tick).rev().step_by(2) {
            if first.unwrap_or(tick) - now > gap {
                break;
            }
            let (Some(me), Some(them)) = (self.take.pose_at(a, now.into()), self.take.pose_at(b, now.into())) else { continue };
            if self.line(now, &me, &them) {
                first = Some(now);
            }
        }
        first
    }
}

/// Speed over the ground.
pub fn speed(pose: &Pose) -> f32 {
    pose.velocity[0].hypot(pose.velocity[1])
}

/// How far `who` comes at most from where they were in the second before `contact`.
fn came(take: &Take, who: u8, contact: i32, death: i32) -> f32 {
    let rate = take.replay.tickrate;
    let end = (contact + (JUST_NOW_SECONDS * rate) as i32).min(death - 1).max(contact);
    let Some(there) = take.pose_at(who, end.into()) else { return 0.0 };
    let from = (contact - rate as i32..=contact).step_by(4).filter_map(|tick| take.pose_at(who, tick.into()));
    from.map(|p| (there.at[0] - p.at[0]).hypot(there.at[1] - p.at[1])).fold(0.0, f32::max)
}

/// How far `who` went in the two seconds before `contact`, and how much of it towards `other`.
fn way(take: &Take, who: u8, other: u8, contact: i32) -> Option<(f32, f32)> {
    let at = |player: u8, tick: i32| take.pose_at(player, tick.into());
    let (here, them) = (at(who, contact)?, at(other, contact)?);
    let before = at(who, contact - (2.0 * take.replay.tickrate) as i32)?;
    Some((length(flat(sub(here.at, before.at))), along(&before, &here, &them, &here)))
}

fn flat(way: V3) -> V3 {
    [way[0], way[1], 0.0]
}

/// How much of the way from `a` to `b` leads towards `them`, as seen from `eye`.
fn along(a: &Pose, b: &Pose, them: &Pose, eye: &Pose) -> f32 {
    let (way, line) = (sub(b.at, a.at), flat(sub(them.at, eye.at)));
    dot(way, line) / length(line).max(1.0)
}

/// As [`way`], but where that is more, towards them from where the way began: it may have led around a corner.
fn way_round(take: &Take, who: u8, other: u8, contact: i32) -> Option<(f32, f32)> {
    let (far, nearer) = way(take, who, other, contact)?;
    let before = take.pose_at(who, (contact - (2.0 * take.replay.tickrate) as i32).into())?;
    let (here, them) = (take.pose_at(who, contact.into())?, take.pose_at(other, contact.into())?);
    Some((far, nearer.max(along(&before, &here, &them, &before))))
}

/// Whether `who` walked towards the enemy they then met at `contact`.
fn went_for(take: &Take, who: u8, enemy: u8, contact: i32) -> bool {
    way_round(take, who, enemy, contact).is_some_and(|(far, nearer)| far >= A_WALK && nearer >= far / 2.0)
}

/// Whether `who` went looking for the enemy they met at `contact`, and wasn't the one being found.
pub fn went_looking(take: &Take, who: u8, enemy: u8, contact: i32) -> bool {
    went_for(take, who, enemy, contact) && !came_to(take, who, enemy, contact)
}

/// Whether `enemy` came to `who`, more than the other way round.
fn came_to(take: &Take, who: u8, enemy: u8, contact: i32) -> bool {
    let (Some((_, own)), Some((_, other))) = (way_round(take, who, enemy, contact), way(take, enemy, who, contact)) else { return false };
    other >= THEY_CAME && other >= 1.2 * own
}

/// Whether `who` had hardly moved from the spot in the two seconds before `contact`.
fn held_still(take: &Take, who: u8, enemy: u8, contact: i32) -> bool {
    way(take, who, enemy, contact).is_some_and(|(far, _)| far < 1.5 * UNITS_PER_METRE)
}

/// How fast `a` goes across the view of `b`, either way.
fn across(a: &Pose, b: &Pose) -> f32 {
    let line = sub(b.at, a.at);
    (a.velocity[0] * line[1] - a.velocity[1] * line[0]).abs() / line[0].hypot(line[1]).max(1.0)
}

/// How far `a`'s crosshair is from `b`'s head: the whole angle, and whether
/// the head is on their screen.
fn crosshair_off(a: &Pose, b: &Pose) -> (f32, bool) {
    let way = sub(eye(b), eye(a));
    let (pitch, yaw) = ((-way[2]).atan2(way[0].hypot(way[1])).to_degrees(), way[1].atan2(way[0]).to_degrees());
    let look = |pitch: f32, yaw: f32| {
        let (p, y) = (pitch.to_radians(), yaw.to_radians());
        [p.cos() * y.cos(), p.cos() * y.sin(), -p.sin()]
    };
    let whole = dot(look(a.pitch, a.yaw), look(pitch, yaw)).clamp(-1.0, 1.0).acos().to_degrees();
    let aside = cs2_analysis::engagements::wrap_degrees(a.yaw - yaw).abs();
    (whole, aside <= HALF_SCREEN.0 && (a.pitch - pitch).abs() <= HALF_SCREEN.1)
}

/// What was wrong with the hero's death in this take, if they had one.
fn mistake_of(take: &Take, world: Option<&World>, hero: u64) -> Option<Mistake> {
    let replay = &take.replay;
    let me = replay.player_index(hero)?;
    let (kill, before, after) = own_death(replay, me)?;
    let Kill { tick: death, killer, .. } = replay.kills[kill];
    let killer = killer?;
    let seconds = |s: f32| (s * replay.tickrate) as i32;
    let eyes = world.map(|world| Eyes { take, world });
    let contact = eyes.as_ref().and_then(|e| e.opened(me, killer, death));
    let fight = contact.unwrap_or(death).max(death - seconds(4.0));
    let choice = (fight - seconds(0.4)).max(replay.live_tick);
    let at = |player: u8, tick: i32| take.pose_at(player, tick.into());
    let stepped_out = contact.is_some_and(|c| match (at(me, c), at(killer, c)) {
        (Some(a), Some(b)) => across(&a, &b) >= STEPPING_OUT && across(&a, &b) > across(&b, &a) + CLEARLY_FASTER,
        _ => false,
    });
    // Dead in the same blink, nobody can say who stepped out.
    let stepped_out = stepped_out && contact.is_some_and(|c| death - c >= seconds(0.12));
    // Who had to go is excused for less than what is called stepping out.
    let sought = contact.is_some_and(|c| went_looking(take, me, killer, c));
    let went = stepped_out || sought;
    let stepped_out = stepped_out && contact.zip(eyes.as_ref()).is_some_and(|(c, eyes)| eyes.opened_by(me, killer, c));
    let stepped_out = stepped_out && contact.is_some_and(|c| came(take, me, c, death) >= A_STEP);
    let excuses = excuses(take, me, kill, choice);
    // Going there is what can be blamed, not being found.
    let showed = sought || stepped_out && contact.is_some_and(|c| !came_to(take, me, killer, c));
    let went_there = showed && contact.is_some_and(|c| !held_still(take, me, killer, c));
    let found = Scene { take, eyes, me, killer, death, contact, choice, stepped_out, showed, went_there }.reasons();
    let unseen = contact.is_none_or(|c| death - c < seconds(0.25)) && !stepped_out && !sought;
    let since = fight - seconds(STILL_HURTING_SECONDS);
    let hurting: i32 = take.hits.iter().filter(|h| h.who == me && h.by != Some(killer) && (since..fight).contains(&h.tick)).map(|h| h.damage).sum();
    let (own, enemies) = alive(replay, me, choice);
    let settled = excuses.got_one.is_some_and(|k| {
        let since = death - replay.kills[k].tick;
        own >= enemies + 2 && since >= seconds(OVER_SECONDS) || sought && since >= seconds(NEXT_FIGHT_SECONDS)
    });
    // Not to have seen it coming excuses nobody who had no need to be there, or no gun in hand all along.
    let unseen = unseen && !found.iter().any(|r| r.0 >= CLEARLY_AVOIDABLE && matches!(r.1, Reason::Alone { .. } | Reason::Pushing { .. } | Reason::Low { .. } | Reason::NoGun { .. }));
    // Half the killer's health gone is a duel they nearly won, whatever led to it.
    let dealt: i32 = take.hits.iter().filter(|h| h.who == killer && h.by == Some(me) && (death - seconds(5.0)..=death).contains(&h.tick)).map(|h| h.damage).sum();
    let counts = |applies: bool, factor: f64| if applies { factor } else { 1.0 };
    // Being blind is only an excuse for who didn't walk on.
    let flashed = excuses.flashed.is_some() && !found.iter().any(|r| matches!(r.1, Reason::Blind { .. }));
    // That a teammate got the killer is no reason to walk about without a gun.
    let no_gun = found.iter().any(|r| matches!(r.1, Reason::NoGun { .. }));
    let excuse = counts(excuses.trade.is_some(), if no_gun { 0.7 } else { 0.5 })
        * counts(unseen, 0.6)
        * counts(excuses.got_one.is_some() && !settled, 0.7)
        * counts(excuses.last_alive, 0.6)
        * counts(hurting >= 15, 0.6)
        * counts(dealt >= 50, 0.6)
        * counts(flashed, 0.5);
    // Up on players, in a round then lost, and nobody got the killer: a gift.
    let gift = own > enemies && excuses.trade.is_none() && (excuses.got_one.is_none() || settled) && !excuses.won;
    let excuse = excuse * counts(gift, 1.25);
    let avoidable = (excuse * (1.0 - found.iter().map(|(weight, _)| 1.0 - weight).product::<f64>())).min(1.0);
    // Still one more than they have: the round was never in danger either.
    let safe = if own > enemies + 1 { after.max(0.5) } else { after };
    // Still up on players, the round was never in danger, whatever the chance says.
    let (left, others) = alive(replay, me, death - 1);
    let cost = if left > others + 1 { 0.0 } else { before - after };
    let avoidable = if only_gently(&excuses, went, safe, cost) { avoidable.min(CLEARLY_AVOIDABLE * 0.9) } else { avoidable };
    Some(Mistake {
        take: 0,
        from: (choice - seconds(5.0)).max(replay.live_tick),
        to: (death + seconds(AFTER_SECONDS)).min(replay.last_tick),
        choice,
        contact,
        stepped_out,
        death,
        kill,
        before,
        after,
        thrown: thrown_away(replay, me, kill, before),
        reasons: found.into_iter().map(|r| r.1).collect(),
        avoidable,
        excuses,
    })
}

/// Whoever had to go is not told off for going, and a round that was never in
/// danger is no reason to raise one's voice, unless the death cost a good part of it.
/// `after` is the chance after the death, and `cost` what went with it.
fn only_gently(excuses: &Excuses, went: bool, after: f64, cost: f64) -> bool {
    excuses.pressed && went || excuses.won && after >= 0.5 && cost < COSTLY_ALL_THE_SAME
}

fn excuses(take: &Take, me: u8, kill: usize, choice: i32) -> Excuses {
    let replay = &take.replay;
    let death = replay.kills[kill].tick;
    let side = side_of(replay, me);
    let since = death - (JUST_BEFORE_SECONDS * replay.tickrate) as i32;
    let planted = replay.bomb.iter().any(|b| b.action == BombAction::Planted && b.tick <= choice);
    let hurry = matches!(replay.clock_at(choice.into()), cs2_analysis::replay::Clock::Round(left) if left < HURRY_SECONDS);
    let seconds_since = |b: &crate::take::Blinded| (death - b.tick) as f32 / replay.tickrate;
    let blind = |b: &crate::take::Blinded| {
        b.who == me && b.tick < death && b.by.is_some_and(|by| side_of(replay, by) != side) && b.seconds - seconds_since(b) >= STILL_BLIND_SECONDS
    };
    Excuses {
        got_one: replay.kills.iter().rposition(|k| counts(replay, k, me) && (since..=death).contains(&k.tick)),
        trade: replay.kills[kill].killer.and_then(|killer| trade(replay, killer, side, death, TRADE_SECONDS)).filter(|&t| replay.kills[t].killer != Some(me)),
        pressed: if side == Side::Ct { planted } else { !planted && hurry },
        last_alive: matches!(alive(replay, me, choice), (1, 2..)),
        flashed: take.blinded.iter().rposition(blind),
        won: replay.winner == Some(side),
    }
}

/// The kill with which a teammate got the killer soon after.
fn trade(replay: &Replay, killer: u8, side: Side, death: i32, seconds: f32) -> Option<usize> {
    let within = (seconds * replay.tickrate) as i32;
    // Killed at the same tick or just before: a trade too.
    let soon = |k: &Kill| k.victim == killer && (death - 8..=death + within).contains(&k.tick);
    replay.kills.iter().position(|k| soon(k) && k.killer.is_some_and(|by| side_of(replay, by) == side))
}

/// Whether the killer fell soon after, or in the same moment.
pub fn traded(replay: &Replay, killer: u8, side: Side, death: i32) -> bool {
    traded_within(replay, killer, side, death, TRADE_SECONDS)
}

pub fn traded_within(replay: &Replay, killer: u8, side: Side, death: i32, seconds: f32) -> bool {
    trade(replay, killer, side, death, seconds).is_some() || replay.kills.iter().any(|k| k.victim == killer && (death - 8..=death).contains(&k.tick))
}

/// The fight a death ended.
struct Scene<'a> {
    take: &'a Take,
    eyes: Option<Eyes<'a>>,
    me: u8,
    killer: u8,
    death: i32,
    contact: Option<i32>,
    choice: i32,
    stepped_out: bool,
    /// Nobody came to them: they stepped out or walked up to the enemy.
    showed: bool,
    /// And it was more than a step from where they had been.
    went_there: bool,
}

/// Guns that miss on the run.
fn needs_standing(weapon: &str) -> bool {
    weapons::is_rifle(weapon) || matches!(weapons::short_name(weapon), "awp" | "ssg08")
}

impl Scene<'_> {
    fn pose(&self, player: u8, tick: i32) -> Option<Pose> {
        self.take.pose_at(player, tick.into())
    }

    /// What there is to point at, the clearest first, each with how clearly
    /// it says that the death could have been avoided.
    fn reasons(&self) -> Vec<(f64, Reason)> {
        let replay = &self.take.replay;
        let (own, enemies) = alive(replay, self.me, self.choice);
        let lead = self.lead();
        let mut out = Vec::new();
        if self.at_work() {
            return out;
        }
        out.extend(self.same_enemy());
        out.extend(self.running());
        out.extend(self.no_gun());
        out.extend(self.blind());
        let one_fight = self.killed_within(ONE_FIGHT_SECONDS);
        // Attackers who go in together have to go in at some point.
        let attacks = side_of(replay, self.me) == Side::T && !bomb_down(replay, self.choice);
        let together = attacks
            && nearest_teammate(self.take, self.me, self.choice).is_some_and(|n| n.1 < 10.0 * UNITS_PER_METRE);
        if own > 1
            && !one_fight
            && let Some(alone) = self.alone()
        {
            out.push(alone);
        }
        if self.stepped_out {
            out.extend(self.two_angles().map(|(weight, r)| (if together || attacks && lead == 0 || !self.went_there { weight * 0.6 } else { weight }, r)));
            out.extend(self.crosshair());
        }
        if self.went_there {
            if !one_fight && self.time_was_theirs(enemies) {
                out.push((0.5, Reason::TimeWasTheirs));
            } else if lead >= 2 && own > 2 {
                out.push((if together { 0.25 } else { 0.35 }, Reason::Ahead));
            } else if lead >= 1 && own > 1 && self.defends() && !self.just_won() {
                // One more than they have, and it is they who have to come.
                out.push((if self.sought() { 0.4 } else { 0.3 }, Reason::Ahead));
            }
        }
        let found = self.contact.is_some_and(|c| came_to(self.take, self.me, self.killer, c));
        let nearly_dead = self.pose(self.me, self.choice).is_some_and(|p| p.health <= NEARLY_DEAD);
        let up = lead >= 2 || lead >= 1 && (self.defends() || nearly_dead);
        // Nearly dead and far ahead, there is no need to be found either.
        if self.showed || self.stepped_out && (lead >= 2 || lead >= 1 && nearly_dead) {
            let health = self.pose(self.me, self.choice).map_or(100, |p| p.health);
            if health <= 35 && own > 1 && self.long_low() {
                // Next to dead, that comes before how far away the others are.
                let spare = lead >= 1 || self.defends();
                out.push((if health <= NEARLY_DEAD { 0.5 } else if spare { 0.35 } else { 0.3 }, Reason::Low { health }));
            }
        } else if up && own > 1 && (!found || nearly_dead) && !self.just_won() {
            if lead >= 2 && own > 2 && !found {
                out.extend(self.pushing());
            }
            // Next to dead and far ahead, the place to be is out of sight.
            let moving = self.pose(self.me, self.choice).filter(|p| p.health <= 35 && speed(p) >= ON_THE_MOVE && self.moved() && self.long_low());
            out.extend(moving.map(|p| (if p.health <= NEARLY_DEAD { 0.5 } else { 0.4 }, Reason::Low { health: p.health })));
        }
        if !out.is_empty() {
            out.extend(self.unused());
        }
        // Grenades left over come after whatever else there is to say.
        let last = |r: &Reason| matches!(r, Reason::Unused);
        out.sort_by(|a, b| last(&a.1).cmp(&last(&b.1)).then(b.0.total_cmp(&a.0)));
        out
    }

    /// A defender with no bomb down: it is the others who have to come.
    fn defends(&self) -> bool {
        side_of(&self.take.replay, self.me) == Side::Ct && !bomb_down(&self.take.replay, self.choice)
    }

    fn sought(&self) -> bool {
        self.contact.is_some_and(|c| went_looking(self.take, self.me, self.killer, c))
    }

    /// How many players more than the enemy they have, and have had for a while.
    fn lead(&self) -> usize {
        let replay = &self.take.replay;
        let at = |tick: i32| {
            let (own, enemies) = alive(replay, self.me, tick.max(replay.live_tick));
            own.saturating_sub(enemies)
        };
        // All along: one of theirs for one of ours in between is no lead to speak of.
        (self.choice - (LEAD_SECONDS * replay.tickrate) as i32..=self.choice).rev().step_by(8).map(at).min().unwrap_or(0)
    }

    /// Low on health already when there was still time to do something about it.
    fn long_low(&self) -> bool {
        let (own, enemies) = alive(&self.take.replay, self.me, self.choice);
        let time = if own > enemies { HAD_TIME_AHEAD_SECONDS } else { HAD_TIME_SECONDS };
        let earlier = self.choice - (time * self.take.replay.tickrate) as i32;
        self.pose(self.me, earlier).is_some_and(|p| p.health <= 35)
    }

    /// On the move for most of the three seconds before their death.
    fn moved(&self) -> bool {
        let quarter = (0.25 * self.take.replay.tickrate) as i32;
        let moving = |i: &i32| self.pose(self.me, self.death - quarter * i).is_some_and(|p| speed(&p) >= ON_THE_MOVE);
        (1..=12).filter(moving).count() >= 7
    }

    /// They had killed someone moments before, and the fight may still have been on.
    fn just_won(&self) -> bool {
        let (own, enemies) = alive(&self.take.replay, self.me, self.choice);
        self.killed_within(if own >= enemies + 2 { OVER_SECONDS } else { JUST_BEFORE_SECONDS })
    }

    fn killed_within(&self, seconds: f32) -> bool {
        let replay = &self.take.replay;
        let since = self.death - (seconds * replay.tickrate) as i32;
        replay.kills.iter().any(|k| counts(replay, k, self.me) && (since..self.death).contains(&k.tick))
    }

    /// Running towards the killer from well before they met, though nothing
    /// drove them: neither the bomb nor the clock.
    fn pushing(&self) -> Option<(f64, Reason)> {
        let replay = &self.take.replay;
        let second = |s: f32| (s * replay.tickrate) as i32;
        let hurried = match side_of(replay, self.me) {
            Side::Ct => bomb_down(replay, self.choice),
            // With time on the clock, two players more can walk.
            Side::T => !bomb_down(replay, self.choice) && !matches!(replay.clock_at(self.choice.into()), cs2_analysis::replay::Clock::Round(left) if left >= 40.0),
        };
        // Whoever has to take a site or a bomb back has to run.
        if hurried || replay.seconds_at(self.death.into()) < EARLY_SECONDS {
            return None;
        }
        let towards = |tick: i32| {
            let (a, b) = (self.pose(self.me, tick)?, self.pose(self.killer, tick)?);
            let way = sub(b.at, a.at);
            let closing = (a.velocity[0] * way[0] + a.velocity[1] * way[1]) / way[0].hypot(way[1]).max(1.0);
            (closing >= 80.0).then_some(speed(&a))
        };
        // Most slow down just before they meet someone.
        let run: Vec<(i32, f32)> = (1..=12).map(|i| self.death - second(0.25) * i).filter_map(|t| Some((t, towards(t)?))).filter(|r| r.1 >= 140.0).collect();
        // Told over the last moment they ran with the lead they had then.
        let &(tick, speed) = run.iter().find(|r| alive(replay, self.me, r.0) == alive(replay, self.me, self.choice))?;
        (run.len() >= 6).then_some((0.4, Reason::Pushing { tick, speed }))
    }

    /// Planting or defusing, or just done with the plant: hands full, and in the right place.
    fn at_work(&self) -> bool {
        let replay = &self.take.replay;
        let second = |s: f32| (s * replay.tickrate) as i32;
        let since = self.death - second(BUSY_SECONDS);
        let defusing = |f: &cs2_analysis::replay::Frame| f.states.iter().any(|s| s.player == self.me && s.gear.defusing);
        let mut before = replay.frames.iter().filter(|f| (self.death - second(1.0)..self.death).contains(&f.tick));
        let own_plant = |b: &cs2_analysis::replay::Bomb| {
            b.action == BombAction::Planted && (since..=self.death).contains(&b.tick) && at_the_bomb(replay, b.action, b.tick) == Some(self.me)
        };
        // The bomb in hand, standing still on a site, is a plant begun.
        let planting = self.pose(self.me, self.death - 1).is_some_and(|p| {
            p.weapon == Some("c4") && speed(&p) < 30.0 && self.take.place_of(&p).is_some_and(|p| p.starts_with("Bombsite"))
        });
        before.any(defusing) || replay.bomb.iter().any(own_plant) || planting
    }

    /// The fight had moved on since this tick, for more than so many seconds.
    fn long_ago(&self, tick: i32, seconds: f32) -> bool {
        (self.death - tick) as f32 > seconds * self.take.replay.tickrate
    }

    /// The killer had taken a good part of their health earlier, and they went back.
    fn same_enemy(&self) -> Option<(f64, Reason)> {
        let replay = &self.take.replay;
        let contact = self.contact.filter(|&c| (self.stepped_out || self.sought()) && !held_still(self.take, self.me, self.killer, c))?;
        let since = contact - (12.0 * replay.tickrate) as i32;
        // It is told where the picture stops, with the health they have there.
        let until = contact.min(self.choice + 1);
        let hits = || self.take.hits.iter().filter(|h| h.who == self.me && h.by == Some(self.killer) && h.tick >= since && h.tick < until);
        // A grenade or a fire is no fight to go back to.
        hits().find(|h| weapons::kind(&h.weapon) == Kind::Gun)?;
        let damage: i32 = hits().map(|h| h.damage).sum();
        let (hurt_from, hurt_to) = (hits().next()?.tick, hits().next_back()?.tick);
        // One burst with a wall in between is still the same fight, also when it goes on up to the contact.
        let last = self.take.hits.iter().filter(|h| h.who == self.me && h.by == Some(self.killer) && h.tick < contact).map(|h| h.tick).max()?;
        if ((contact - last) as f32) < ANOTHER_FIGHT_SECONDS * replay.tickrate {
            return None;
        }
        (damage >= 20).then_some((0.65, Reason::SameEnemy { enemy: self.killer, hurt_from, hurt_to, damage }))
    }

    /// The bomb is down for the T side, or the clock runs out for the CTs.
    fn time_was_theirs(&self, enemies: usize) -> bool {
        let replay = &self.take.replay;
        let since = |b: &cs2_analysis::replay::Bomb| (self.choice - b.tick) as f32 / replay.tickrate;
        let planted = replay.bomb.iter().any(|b| b.action == BombAction::Planted && (2.0..MUST_LOOK_SECONDS).contains(&since(b)));
        let backed_off = self.contact.and_then(|c| way(self.take, self.me, self.killer, c)).is_some_and(|(_, nearer)| nearer < 0.0);
        if backed_off {
            return false;
        }
        match side_of(replay, self.me) {
            Side::T => planted && enemies > 0,
            Side::Ct => !planted && matches!(replay.clock_at(self.choice.into()), cs2_analysis::replay::Clock::Round(left) if left < 25.0),
        }
    }

    fn alone(&self) -> Option<(f64, Reason)> {
        let replay = &self.take.replay;
        let (teammate, units) = nearest_teammate(self.take, self.me, self.choice)?;
        let (own, enemies) = alive(replay, self.me, self.choice);
        // With few left, being together is what the lead is good for. Without one, teams spread out.
        let sought = self.sought();
        let near = match own > enemies {
            true if sought => ON_THEIR_OWN / UNITS_PER_METRE,
            true if own + enemies <= 5 => 17.0,
            true => 18.0,
            false => 21.5,
        };
        if units < near * UNITS_PER_METRE || traded(replay, self.killer, side_of(replay, self.me), self.death) {
            return None;
        }
        // Defenders spread out by design, and one of them on a site is where they should be.
        let defends = self.defends();
        let on_site = [self.choice, self.death - 1].iter().any(|&t| self.pose(self.me, t).is_some_and(|p| self.take.place_of(&p).is_some_and(|p| p.starts_with("Bombsite"))));
        let just_won = if sought { self.killed_within(NEXT_FIGHT_SECONDS) } else { self.just_won() };
        // With three or fewer left to watch, nobody needs to hold a place of their own.
        let lead = self.lead();
        let found = self.contact.is_some_and(|c| came_to(self.take, self.me, self.killer, c));
        let few = enemies <= 3 && (lead >= 2 || lead >= 1 && defends && units >= 25.0 * UNITS_PER_METRE) && !just_won && !found && (self.went_there || self.moved() || lead >= 2 && enemies <= 2);
        if defends && (on_site || !self.went_there && !few) {
            return None;
        }
        // An even fight is anyone's to take; up on players, it is a gift.
        let weight = match (self.went_there, defends) {
            (true, false) if own > enemies && !just_won => 0.45,
            // With so few left, two together are worth far more than one and one.
            (true, false) if sought && own + enemies <= 5 => 0.36,
            (true, false) => 0.25,
            _ if few => 0.36,
            // A defender who walks up to the attackers on their own gives their place away for it.
            (true, true) if sought && !just_won => 0.36,
            (true, true) => 0.25,
            // With two more than they have, nobody needs to be anywhere alone.
            (false, false) if own >= enemies + 2 && !just_won && !found => 0.3,
            (false, _) => 0.15,
        };
        Some((weight, Reason::Alone { teammate, units }))
    }

    fn two_angles(&self) -> Option<(f64, Reason)> {
        if self.contact.is_some_and(|c| self.long_ago(c, 2.0 * STILL_COUNTS_SECONDS)) {
            return None;
        }
        // A moment after stepping out, with both feet in it.
        let tick = two_angles_tick(self.contact?, self.death, self.take.replay.tickrate);
        let enemies = self.eyes.as_ref()?.seen_by(tick, self.me);
        // Where one of them did it all, the other made no difference that anyone can see.
        let since = tick - (3.0 * self.take.replay.tickrate) as i32;
        let both = self.take.hits.iter().any(|h| h.who == self.me && h.tick >= since && h.by.is_some_and(|by| by != self.killer && enemies.contains(&by)));
        (enemies.len() >= 2).then_some((if both { 0.45 } else { 0.3 }, Reason::TwoAngles { enemies }))
    }

    fn unused(&self) -> Option<(f64, Reason)> {
        let gear_at = |tick: i32| Some(self.take.replay.states_at(f64::from(tick)).into_iter().find(|s| s.player == self.me)?.gear);
        let (gear, earlier) = (gear_at(self.death - 1)?, gear_at(self.choice)?);
        // Someone who had just thrown one was using them.
        if [gear.flashes, gear.smokes, gear.hes, gear.fires] != [earlier.flashes, earlier.smokes, earlier.hes, earlier.fires] {
            return None;
        }
        let replay = &self.take.replay;
        let second = |s: f32| (s * replay.tickrate) as i32;
        let since = |s: f32| self.death - second(s);
        let early = replay.seconds_at(self.death.into()) < SAVED_SECONDS || self.killed_within(2.0);
        let at_once = traded_within(replay, self.killer, side_of(replay, self.me), self.death, AT_ONCE_SECONDS);
        let in_hand = [0.05, 0.5].iter().any(|s| {
            self.pose(self.me, since(*s)).and_then(|p| p.weapon).is_some_and(|w| matches!(weapons::kind(w), Kind::Grenade(_)))
        });
        let blind = self.take.blinded.iter().any(|b| b.who == self.me && (since(b.seconds)..self.death).contains(&b.tick));
        let burning = self.take.hits.iter().any(|h| h.who == self.me && h.tick >= since(3.0) && matches!(weapons::short_name(&h.weapon), "inferno" | "molotov" | "incgrenade"));
        // Whoever held still was waiting for the enemy, not walking in without a flash.
        // Nor is the first fight of a round, five against five, lost for the want of a grenade.
        let (own, enemies) = alive(replay, self.me, self.choice);
        let opening = own == enemies && own >= 4;
        if early || opening || at_once || in_hand || blind || burning || !self.stepped_out {
            return None;
        }
        let useful = gear.flashes + gear.smokes + gear.hes + gear.fires;
        (useful >= 2 && self.contact.is_some()).then_some((0.05, Reason::Unused))
    }

    fn running(&self) -> Option<(f64, Reason)> {
        let replay = &self.take.replay;
        let since = first_shot_since(self.contact?, self.death, replay.tickrate);
        let shots = || replay.shots.iter().filter(|s| s.player == self.me);
        let shot = shots().find(|s| s.tick >= since && s.tick <= self.death)?.tick;
        // Someone already shooting is in another fight.
        let quiet = since - (3.0 * replay.tickrate) as i32;
        if shots().any(|s| (quiet..since).contains(&s.tick)) {
            return None;
        }
        let pose = self.pose(self.me, shot)?;
        let away = length(sub(self.pose(self.killer, shot)?.at, pose.at)) / UNITS_PER_METRE;
        if away < CLOSE_METRES || self.long_ago(shot, STILL_COUNTS_SECONDS) || pose.health <= NEARLY_DEAD {
            return None;
        }
        // Nobody stops for a shot they can't see.
        // Nor does it matter how the only shot was fired that they had time for.
        let counted = (self.death - shot) as f32 >= 0.35 * replay.tickrate && !self.killed_within(ONE_FIGHT_SECONDS);
        let running = counted && !pose.blinded && speed(&pose) >= 185.0 && pose.weapon.is_some_and(needs_standing);
        running.then_some((0.45, Reason::Running { shot, speed: speed(&pose) }))
    }

    fn no_gun(&self) -> Option<(f64, Reason)> {
        let replay = &self.take.replay;
        let second = |s: f32| (s * replay.tickrate) as i32;
        let held = |tick: i32| self.pose(self.me, tick)?.weapon;
        let weapon = held(hands_tick(replay, self.death))?;
        let in_view = self.contact.map_or(0.0, |c| (self.death - c) as f32 / replay.tickrate);
        let late = replay.seconds_at(self.death.into()) > if in_view >= 0.35 { 7.5 } else { 10.0 };
        let empty = |weapon: &str| matches!(weapons::kind(weapon), Kind::Knife | Kind::Grenade(_)) || weapon == "c4";
        // Between two shots of a slow rifle, many have the knife out for a moment.
        // Throwing a grenade is no shot, and after this long nobody is between two of them.
        let gun_shot = |s: &cs2_analysis::replay::Shot| s.player == self.me && !held(s.tick - 1).is_some_and(empty);
        let put_away = (self.death - second(1.0)..self.death).step_by(4).all(|t| held(t).is_some_and(empty));
        let switching = replay.shots.iter().any(|s| gun_shot(s) && (self.death - second(1.5)..=self.death).contains(&s.tick)) || !put_away && self.bolt_shot();
        let long = (self.death - second(0.55)..self.death).step_by(4).all(|t| held(t).is_some_and(empty));
        // And the same thing for a moment, or what is named is not what they were holding.
        let same = (self.death - second(0.55)..self.death).step_by(4).all(|t| held(t).is_some_and(|w| weapons::kind(w) == weapons::kind(weapon)));
        let empty_handed = empty(weapon) && long && same && !switching;
        // Shot by someone they had no time to draw against.
        let surprised = in_view < 0.35;
        // With more players than they have, or the bomb down, there was no hurry to be anywhere.
        let (own, enemies) = alive(replay, self.me, self.choice);
        let planted = bomb_down(replay, self.choice);
        let running = self.pose(self.me, self.death - 1).is_some_and(|p| speed(&p) >= 150.0);
        let surprised = surprised && !(running && own > enemies && own > 1 && (planted || side_of(replay, self.me) == Side::Ct));
        // Nor is anyone surprised by who has just hit them.
        let warned = self.take.hits.iter().any(|h| {
            h.who == self.me && h.by == Some(self.killer) && weapons::kind(&h.weapon) == Kind::Gun && (self.death - second(6.0)..self.death - second(1.0)).contains(&h.tick)
        });
        // Nothing to shoot with for that long was theirs to choose: sooner so with more
        // players than they have. A knife is how everyone runs about, a grenade isn't.
        let held_for = |seconds: f32| (self.death - second(seconds)..self.death).step_by(8).all(|t| held(t).is_some_and(empty));
        let grenade = matches!(weapons::kind(weapon), Kind::Grenade(_));
        // Smoking a site off before the plant is what a grenade is for.
        let on_site = self.pose(self.me, self.death - 1).is_some_and(|p| self.take.place_of(&p).is_some_and(|p| p.starts_with("Bombsite")));
        let grenade = grenade && !(on_site && side_of(replay, self.me) == Side::T && !planted);
        let sought = self.sought();
        let idle = if own > enemies && own > 1 { held_for(1.25) } else { grenade && held_for(1.75) || sought && held_for(2.0) };
        let surprised = surprised && !warned && !idle;
        // One bullet from a sniper, or someone they never saw: a gun would hardly have helped.
        let sniper = self.pose(self.killer, self.death - 1).and_then(|p| p.weapon).is_some_and(|w| matches!(weapons::short_name(w), "awp" | "ssg08"));
        let weight = if sniper && in_view < 0.4 || self.contact.is_none() { 0.28 } else { 0.52 };
        (late && empty_handed && !surprised).then_some((weight, Reason::NoGun { weapon }))
    }

    /// A sniper rifle fired not long ago: they put it away between two shots.
    fn bolt_shot(&self) -> bool {
        let replay = &self.take.replay;
        let since = self.death - (3.0 * replay.tickrate) as i32;
        let slow = |tick: i32| self.pose(self.me, tick).and_then(|p| p.weapon).is_some_and(|w| matches!(weapons::short_name(w), "awp" | "ssg08"));
        replay.shots.iter().any(|s| s.player == self.me && (since..=self.death).contains(&s.tick) && slow(s.tick))
    }

    fn blind(&self) -> Option<(f64, Reason)> {
        let replay = &self.take.replay;
        let still = |b: &crate::take::Blinded| b.who == self.me && b.tick < self.death && replay.seconds_at(self.death.into()) - replay.seconds_at(b.tick.into()) < f64::from(b.seconds) * 0.7;
        let blind = self.take.blinded.iter().rposition(still)?;
        let pose = self.pose(self.me, self.death - 1)?;
        let way = sub(self.pose(self.killer, self.death - 1)?.at, pose.at);
        if pose.velocity[0] * way[0] + pose.velocity[1] * way[1] <= 0.0 {
            return None;
        }
        let own_flash = self.take.blinded[blind].by == Some(self.me);
        let weight = if own_flash { 0.5 } else { 0.4 };
        (pose.blinded && speed(&pose) >= 100.0).then(|| (weight, Reason::Blind { blind, speed: speed(&pose) }))
    }

    fn crosshair(&self) -> Option<(f64, Reason)> {
        let contact = self.contact?;
        let mine = self.pose(self.me, contact)?;
        // Blind, with a grenade in hand or fresh from another fight, the crosshair isn't the story.
        if mine.blinded || self.long_ago(contact, STILL_COUNTS_SECONDS) || self.just_won() || !mine.weapon.is_some_and(|w| weapons::kind(w) == Kind::Gun) {
            return None;
        }
        let (degrees, on_screen) = crosshair_off(&mine, &self.pose(self.killer, contact)?);
        (on_screen && degrees >= 20.0).then_some((0.2, Reason::CrosshairOff { degrees }))
    }
}

/// The last tick before a death at which the demo was asked what everyone holds.
pub fn hands_tick(replay: &Replay, death: i32) -> i32 {
    let frames = &replay.frames[..replay.frames.partition_point(|f| f.tick < death)];
    frames.last().map_or(death - 1, |f| f.tick)
}

/// What a player has in hand at `tick` instead of a gun, as the coach calls it,
/// and since when: a knife, or a grenade, whichever.
pub fn in_hand_since(take: &Take, who: u8, tick: i32) -> Option<(&'static str, i32)> {
    let called = |n: &Instant| match weapons::kind(n.poses.iter().find(|p| p.player == who)?.weapon?) {
        Kind::Knife => Some("knife"),
        Kind::Grenade(_) => Some("grenade"),
        _ => None,
    };
    let until = take.instants.partition_point(|n| n.tick <= tick);
    let mut before = take.instants[..until].iter().rev();
    let now = before.next()?;
    let name = called(now)?;
    Some((name, before.take_while(|n| called(n) == Some(name)).last().map_or(now.tick, |n| n.tick)))
}

/// When to count who sees a player who stepped out at `contact`.
pub fn two_angles_tick(contact: i32, death: i32, tickrate: f32) -> i32 {
    (contact + (0.2 * tickrate) as i32).min(death - 1)
}

/// Shots from here on belong to the fight that ended in `death`.
pub fn first_shot_since(contact: i32, death: i32, tickrate: f32) -> i32 {
    contact.max(death - (3.0 * tickrate) as i32)
}

/// The nearest living teammate and how far away they are, in units.
pub fn nearest_teammate(take: &Take, me: u8, tick: i32) -> Option<(u8, f32)> {
    let poses = take.poses_at(tick.into());
    let mine = poses.iter().find(|p| p.player == me)?;
    let mate = |p: &&Pose| p.player != me && side_of(&take.replay, p.player) == side_of(&take.replay, me);
    poses.iter().filter(mate).map(|p| (p.player, length(sub(p.at, mine.at)))).min_by(|a, b| a.1.total_cmp(&b.1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::take::Hit;
    use cs2_analysis::replay::{Frame, Player, State};

    /// Two against two for 40 s; `kills` are killer, victim (0 and 1 are T, 2 and 3 CT) and second.
    fn replay(winner: Side, kills: &[(u8, u8, i32)]) -> Replay {
        let state = |player: u8| State { player, x: 0.0, y: 0.0, z: 0.0, yaw: 0.0, health: 100, blinded: false, weapon: Some("ak47"), gear: Default::default() };
        let frame = |tick: i32| {
            let lives = |p: &u8| !kills.iter().any(|k| k.1 == *p && tick >= k.2 * 64);
            Frame { tick, states: (0..4).filter(lives).map(state).collect() }
        };
        let kill = |&(killer, victim, at): &(u8, u8, i32)| Kill {
            tick: at * 64,
            killer: Some(killer),
            victim,
            weapon: "ak47".into(),
            headshot: false,
            x: 0.0,
            y: 0.0,
            z: 0.0,
        };
        let side = |i: u8| if i < 2 { Side::T } else { Side::Ct };
        Replay {
            map: "de_mirage".into(),
            tickrate: 64.0,
            round: 1,
            live_tick: 0,
            timers: Default::default(),
            first_tick: 0,
            last_tick: 43 * 64,
            end_tick: 40 * 64,
            winner: Some(winner),
            players: (0..4).map(|i| Player { steamid: u64::from(i) + 1, name: String::new(), side: side(i) }).collect(),
            frames: (0..=43 * 32).map(|i| frame(i * 2)).collect(),
            shots: vec![],
            kills: kills.iter().map(kill).collect(),
            grenades: vec![],
            smokes: vec![],
            fires: vec![],
            bomb: vec![],
        }
    }

    #[test]
    fn a_clutch_starts_when_the_last_teammate_falls() {
        let r = replay(Side::T, &[(2, 1, 10), (0, 2, 20), (0, 3, 30)]);
        assert_eq!(clutch_of(&r, 0), Some(Clutch { tick: 640, against: 2 }));
        assert_eq!(clutch_of(&r, 1), None, "dead before being alone");
        let best = best_of(&r, 0).expect("two kills");
        assert_eq!((best.beats.len(), best.clutch.map(|c| c.against)), (2, Some(2)));
        assert!(best.from < 640 + 64 * 10 && best.to > 30 * 64);
        assert!(best_of(&r, 1).is_none());
    }

    #[test]
    fn a_second_round_is_one_with_something_to_see() {
        let of = |winner, kills: &[(u8, u8, i32)]| {
            let r = replay(winner, kills);
            to_watch(&best_of(&r, 0).expect("a kill"), &r, 0)
        };
        let both_won = of(Side::T, &[(0, 2, 10), (0, 3, 12)]);
        let the_last = of(Side::T, &[(1, 2, 10), (0, 3, 30)]);
        let both_lost = of(Side::Ct, &[(0, 2, 10), (0, 3, 12)]);
        let one_lost = of(Side::Ct, &[(0, 2, 10)]);
        assert!(both_won > the_last && the_last > both_lost && both_lost > one_lost);
    }

    #[test]
    fn a_film_about_mistakes_takes_the_two_clearest() {
        let low = || Reason::Low { health: 9 };
        let told = |take, cost, avoidable, reasons: Vec<Reason>| {
            let duel = duel(&[(2, 0, 10)], 40.0, (150.0, 0.0), vec![], vec![]);
            Mistake { take, before: cost, after: 0.0, thrown: 0.0, avoidable, reasons, excuses: Excuses::default(), ..duel }
        };
        let takes = |mistakes: Vec<Mistake>| {
            let (lesser, most) = most_telling(mistakes);
            (lesser.map(|m| m.take), most.map(|m| m.take))
        };
        let fall = told(1, 0.6, 0.0, vec![]);
        let (big, same, other) = (told(2, 0.5, 0.8, vec![low()]), told(3, 0.4, 0.8, vec![low()]), told(4, 0.2, 0.8, vec![Reason::Ahead]));
        assert_eq!(takes(vec![fall.clone(), big.clone(), same.clone(), other]), (Some(4), Some(2)), "not the same lesson twice");
        assert_eq!(takes(vec![fall.clone(), big.clone(), same]), (Some(3), Some(2)), "unless there is no other");
        assert_eq!(takes(vec![fall.clone(), big.clone()]), (None, Some(2)));
        assert_eq!(takes(vec![big, told(7, 0.04, 0.8, vec![Reason::Ahead])]), (None, Some(2)), "a trifle doesn't take the best round's place");
        let gentle = told(5, 0.2, 0.1, vec![low()]);
        assert_eq!(takes(vec![fall.clone(), gentle]), (None, Some(5)), "something to say comes before nothing");
        assert_eq!(takes(vec![fall.clone(), told(6, 0.3, 0.0, vec![])]), (None, Some(1)), "of two nobody is to blame for, the worse");
        assert_eq!(takes(vec![]), (None, None));
    }

    #[test]
    fn a_death_right_after_the_last_kill_belongs_to_the_moment() {
        let of = |death| best_of(&replay(Side::T, &[(0, 2, 20), (3, 0, death)]), 0).expect("a kill");
        let (soon, later) = (of(22), of(30));
        assert_eq!(soon.fell, Some(1));
        assert!(soon.to > 22 * 64);
        assert_eq!(later.fell, None);
        assert!(later.to < 30 * 64);
    }

    #[test]
    fn changing_guns_between_shots_is_no_knife_in_hand() {
        // Gun in hand up to this tick, then something else.
        let blamed = |gun_until: i32, then: &'static str, shots: &[i32]| {
            let pose = |tick: i32, player: u8| {
                let weapon = Some(if player == 0 && tick > gun_until { then } else { "ak47" });
                Pose { player, health: 100, weapon, at: [f32::from(player) * 100.0, 0.0, 0.0], ..Default::default() }
            };
            let mut replay = replay(Side::Ct, &[(2, 0, 20)]);
            replay.shots = shots.iter().map(|&tick| cs2_analysis::replay::Shot { tick, player: 0 }).collect();
            replay.frames.iter_mut().for_each(|f| f.states.iter_mut().filter(|s| s.player == 0 && f.tick > gun_until).for_each(|s| s.weapon = Some(then)));
            let instants = (0..1400).map(|tick| crate::take::Instant { tick, poses: (0..4).map(|player| pose(tick, player)).collect() }).collect();
            let take = Take { instants, places: vec![String::new()], hits: vec![], blinded: vec![], replay };
            Scene { take: &take, eyes: None, me: 0, killer: 2, death: 1280, contact: Some(1200), choice: 1180, stepped_out: false, showed: false, went_there: false }.no_gun().is_some()
        };
        assert!(blamed(0, "knife", &[]) && blamed(0, "knife", &[1000]));
        assert!(blamed(1230, "knife", &[]) && !blamed(1230, "knife", &[1220]), "between two shots");
        assert!(blamed(1000, "hegrenade", &[1265]), "throwing a grenade is no shot");
        assert!(!blamed(1270, "knife", &[]), "only just changed");
    }

    #[test]
    fn the_way_around_a_corner_leads_to_the_enemy_too() {
        // Three metres east and then five north, where the other one waits in the west.
        let at = |tick: i32| if tick < 48 { [tick as f32 * 3.3, 0.0, 0.0] } else { [157.0, (tick - 48) as f32 * 3.3, 0.0] };
        let pose = |tick: i32, player: u8| Pose { player, health: 100, at: if player == 0 { at(tick) } else { [-400.0, 700.0, 0.0] }, ..Default::default() };
        let instants = (0..200).map(|tick| crate::take::Instant { tick, poses: (0..4).map(|player| pose(tick, player)).collect() }).collect();
        let take = Take { instants, places: vec![String::new()], hits: vec![], blinded: vec![], replay: replay(Side::T, &[]) };
        let (straight, round) = (way(&take, 0, 2, 128).expect("both there"), way_round(&take, 0, 2, 128).expect("both there"));
        assert!(straight.0 == round.0 && straight.1 < round.1);
    }

    #[test]
    fn a_won_round_beats_the_same_one_lost() {
        let kills = [(0, 2, 20), (0, 3, 22)];
        let of = |winner| worth(&best_of(&replay(winner, &kills), 0).expect("two kills"));
        assert!(of(Side::T) > of(Side::Ct));
    }

    #[test]
    fn teamkills_and_kills_after_the_round_do_not_count() {
        assert!(best_of(&replay(Side::T, &[(0, 1, 10), (0, 2, 41)]), 0).is_none());
    }

    #[test]
    fn only_a_quick_kill_of_the_killer_is_a_trade() {
        assert!(traded(&replay(Side::T, &[(2, 0, 10), (1, 2, 13)]), 2, Side::T, 640));
        assert!(!traded(&replay(Side::T, &[(2, 0, 10), (1, 2, 16)]), 2, Side::T, 640));
        assert!(!traded(&replay(Side::T, &[(2, 0, 10), (1, 3, 12)]), 2, Side::T, 640));
    }

    /// Player 0 dies to player 2 after 10 s, on either side of a wall at x three
    /// times `wall` that ends at y 200. `y` gives where each is on the way there:
    /// 0 stands at x 0, 2 at x 600.
    fn duel(kills: &[(u8, u8, i32)], wall: f32, speeds: (f32, f32), hits: Vec<Hit>, shots: Vec<i32>) -> Mistake {
        let share = wall / 200.0;
        // The line passes the wall's end at tick 610.
        let y = |tick: i32| {
            let on = (tick - 610) as f32 / 64.0;
            let enemy = 250.0;
            ((200.0 - share * enemy) / (1.0 - share) + speeds.0 * on, enemy + speeds.1 * on)
        };
        let poses = |tick: i32| {
            let (mine, theirs) = y(tick);
            let pose = |player, x, y, speed| Pose { player, at: [x, y, 0.0], velocity: [0.0, speed, 0.0], health: 60, weapon: Some("ak47"), ..Default::default() };
            vec![pose(0, 0.0, mine, speeds.0), pose(1, -5000.0, 0.0, 0.0), pose(2, 600.0, theirs, speeds.1), pose(3, 9000.0, 0.0, 0.0)]
        };
        let at = wall * 3.0;
        let corners = vec![[at, -900.0, -10.0], [at, 200.0, -10.0], [at, 200.0, 300.0], [at, -900.0, 300.0]];
        let world = World::new(corners, vec![[0, 1, 2], [0, 2, 3]]);
        let mut replay = replay(Side::Ct, kills);
        replay.shots = shots.into_iter().map(|tick| cs2_analysis::replay::Shot { tick, player: 0 }).collect();
        let instants = (0..700).map(|tick| crate::take::Instant { tick, poses: poses(tick) }).collect();
        mistake_of(&Take { instants, places: vec![String::new()], hits, blinded: vec![], replay }, Some(&world), 1).expect("they died")
    }

    fn hit(tick: i32, weapon: &str) -> Hit {
        Hit { tick, by: Some(2), who: 0, damage: 40, weapon: weapon.into(), hitgroup: "chest".into() }
    }

    #[test]
    fn stepping_out_is_blamed_on_whose_steps_opened_the_line() {
        let died = [(2, 0, 10)];
        let m = duel(&died, 40.0, (150.0, 0.0), vec![], vec![]);
        assert!(m.stepped_out && m.contact.is_some_and(|c| (606..=616).contains(&c)), "{:?}", m.contact);
        // Moving fast, but away from the wall's end: the enemy came round it.
        let m = duel(&died, 180.0, (-200.0, 100.0), vec![], vec![]);
        assert!(m.contact.is_some_and(|c| (606..=616).contains(&c)) && !m.stepped_out, "{:?}", m.contact);
    }

    #[test]
    fn who_only_shuffles_has_not_stepped_out() {
        // Across the view at the same speed, for a sixth of a second and for longer.
        let pose = |player, y: f32, v: f32| Pose { player, at: [if player == 0 { 0.0 } else { 600.0 }, y, 0.0], velocity: [0.0, v, 0.0], health: 100, ..Pose::default() };
        let came = |ticks: i32| {
            let mut replay = replay(Side::Ct, &[(2, 0, 10)]);
            replay.last_tick = 700;
            let y = |tick: i32| 150.0 / 64.0 * (tick - 600).clamp(0, ticks) as f32;
            let instants = (0..700).map(|tick| crate::take::Instant { tick, poses: vec![pose(0, y(tick), 150.0), pose(2, 0.0, 0.0)] }).collect();
            super::came(&Take { instants, places: vec![String::new()], hits: vec![], blinded: vec![], replay }, 0, 620, 680)
        };
        assert!(came(10) < A_STEP && came(40) >= A_STEP, "{} {}", came(10), came(40));
    }

    /// Two players 15 m apart, walking towards each other by so many units in the two seconds before they meet.
    fn walk(mine: f32, theirs: f32) -> Take {
        let pose = |player, x: f32| Pose { player, at: [x, 0.0, 0.0], health: 100, ..Pose::default() };
        let part = |tick: i32| (tick - 500).clamp(0, 128) as f32 / 128.0;
        let poses = |tick: i32| vec![pose(0, mine * part(tick)), pose(2, 800.0 - theirs * part(tick))];
        let instants = (0..700).map(|tick| crate::take::Instant { tick, poses: poses(tick) }).collect();
        Take { instants, places: vec![String::new()], hits: vec![], blinded: vec![], replay: replay(Side::Ct, &[(2, 0, 10)]) }
    }

    #[test]
    fn who_is_found_did_not_go_looking() {
        let looked = |mine, theirs| went_looking(&walk(mine, theirs), 0, 2, 628);
        assert!(looked(300.0, 0.0) && looked(300.0, 300.0));
        assert!(!looked(200.0, 400.0), "the enemy came more than they did");
        assert!(!looked(100.0, 0.0), "two metres are no walk");
        assert!(came_to(&walk(20.0, 200.0), 0, 2, 628) && !came_to(&walk(20.0, 60.0), 0, 2, 628));
        assert!(held_still(&walk(40.0, 0.0), 0, 2, 628) && !held_still(&walk(200.0, 0.0), 0, 2, 628));
    }

    #[test]
    fn who_is_still_being_shot_at_by_others_is_blamed_less() {
        let died = [(2, 0, 10)];
        let other = |tick| Hit { by: Some(3), ..hit(tick, "ak47") };
        let calm = duel(&died, 40.0, (150.0, 0.0), vec![hit(300, "ak47")], vec![]);
        let busy = duel(&died, 40.0, (150.0, 0.0), vec![hit(300, "ak47"), other(480)], vec![]);
        assert!(busy.avoidable < calm.avoidable, "{} {}", busy.avoidable, calm.avoidable);
    }

    #[test]
    fn a_fight_begins_with_its_first_bullet() {
        let take = |kills: &[(u8, u8, i32)], hits: &[i32]| Take {
            instants: vec![], places: vec![], blinded: vec![], replay: replay(Side::Ct, kills),
            hits: hits.iter().map(|&t| hit(t, "ak47")).collect(),
        };
        let began = |kills: &[(u8, u8, i32)], hits: &[i32]| {
            let take = take(kills, hits);
            fight_began(&take, 2, 0, 640)
        };
        let alone = [(2, 0, 10)];
        let before = |t: i32| around(&take(&alone, &[]).replay, t).0;
        assert_eq!(began(&alone, &[640]), before(640));
        assert_eq!(began(&alone, &[600, 620, 640]), before(600));
        assert_eq!(began(&alone, &[500, 620, 640]), before(620), "an older hit was another fight");
        assert_eq!(began(&alone, &[]), before(640));
        // A teammate who falls in between isn't what the fight cost.
        let both = [(3, 1, 9), (2, 0, 10)];
        assert!(began(&both, &[570, 600, 640]) > 576);
    }

    #[test]
    fn a_duel_nearly_won_is_blamed_less() {
        let died = [(2, 0, 10)];
        let mine = |damage| Hit { by: Some(0), who: 2, damage, ..hit(620, "ak47") };
        let lost = |hits| duel(&died, 40.0, (150.0, 0.0), hits, vec![]).avoidable;
        assert!(lost(vec![mine(80)]) < lost(vec![mine(20)]) && lost(vec![mine(20)]) == lost(vec![]));
    }

    #[test]
    fn one_ordinary_kill_does_not_fill_half_a_film() {
        let best = |moved: f64, clutch| Best {
            take: 0, from: 0, to: 0, won: true, clutch, fell: None, contested_defuse: false,
            beats: vec![Beat { tick: 0, act: Act::Kill(0), since: 0, before: 0.5, after: 0.5 + moved }],
        };
        assert!(best(0.1, None).thin() && !best(0.4, None).thin());
        assert!(!best(0.1, Some(Clutch { tick: 0, against: 2 })).thin());
    }

    #[test]
    fn one_burst_is_no_second_fight() {
        let back = |m: &Mistake| m.reasons.iter().any(|r| matches!(r, Reason::SameEnemy { .. }));
        let died = [(2, 0, 10)];
        assert!(back(&duel(&died, 40.0, (150.0, 0.0), vec![hit(400, "ak47")], vec![])));
        assert!(!back(&duel(&died, 40.0, (150.0, 0.0), vec![hit(520, "ak47")], vec![])));
        // The first hits are long ago, but it never stopped.
        assert!(!back(&duel(&died, 40.0, (150.0, 0.0), vec![hit(300, "ak47"), hit(600, "ak47")], vec![])));
    }

    #[test]
    fn a_grenade_is_no_fight_to_go_back_to() {
        let back = |m: &Mistake| m.reasons.iter().any(|r| matches!(r, Reason::SameEnemy { .. }));
        let died = [(2, 0, 10)];
        assert!(back(&duel(&died, 40.0, (150.0, 0.0), vec![hit(300, "ak47")], vec![])));
        assert!(!back(&duel(&died, 40.0, (150.0, 0.0), vec![hit(300, "hegrenade")], vec![])));
    }

    #[test]
    fn the_first_shot_of_a_fight_comes_after_some_quiet() {
        let ran = |m: &Mistake| m.reasons.iter().any(|r| matches!(r, Reason::Running { .. }));
        let died = [(2, 0, 10)];
        let shot = |speed, shots: &[i32]| ran(&duel(&died, 40.0, (speed, 0.0), vec![], shots.to_vec()));
        assert!(shot(200.0, &[615]));
        assert!(!shot(200.0, &[560, 615]));
        // At a walk, or with no time left for another, it is not what killed them.
        assert!(!shot(150.0, &[615]) && !shot(200.0, &[630]));
    }

    #[test]
    fn what_speaks_for_the_player_is_kept_and_counts() {
        let alone = |kills: &[(u8, u8, i32)]| duel(kills, 40.0, (150.0, 0.0), vec![], vec![]);
        let plain = alone(&[(2, 0, 10)]);
        assert_eq!((plain.excuses.trade, plain.excuses.got_one, plain.excuses.last_alive), (None, None, false));
        let traded = alone(&[(2, 0, 10), (1, 2, 13)]);
        assert_eq!(traded.excuses.trade, Some(1));
        assert!(traded.avoidable < plain.avoidable);
        let one_for_one = alone(&[(0, 3, 8), (2, 0, 10)]);
        assert_eq!(one_for_one.excuses.got_one, Some(0));
        assert!(one_for_one.avoidable < plain.avoidable);
        assert!(alone(&[(3, 1, 5), (2, 0, 10)]).excuses.last_alive);
    }

    #[test]
    fn a_lead_given_away_costs_more_than_the_chance_says() {
        // Two against one, then killed one after the other; the first by nobody's trade.
        let lost = replay(Side::Ct, &[(0, 2, 5), (3, 1, 10), (3, 0, 25)]);
        assert_eq!(thrown_away(&lost, 1, 1, 0.9), 0.45);
        assert_eq!(thrown_away(&lost, 0, 2, 0.4), 0.0, "one against one is no lead");
        let won = replay(Side::T, &[(0, 2, 5), (3, 1, 10), (0, 3, 25)]);
        assert_eq!(thrown_away(&won, 1, 1, 0.9), 0.0);
    }

    #[test]
    fn what_comes_after_the_round_is_no_part_of_it() {
        // The bomb, or the server clearing up, takes them a moment after the round is over.
        let mut replay = replay(Side::T, &[(0, 2, 38), (0, 1, 41)]);
        replay.kills[1] = Kill { killer: None, victim: 0, ..replay.kills[1].clone() };
        assert!(after_it_all(&replay, 0, 1));
        replay.kills[1].killer = Some(3);
        assert!(!after_it_all(&replay, 0, 1));
    }

    #[test]
    fn a_death_in_a_round_won_anyway_costs_less() {
        let lost = duel(&[(2, 0, 10)], 40.0, (150.0, 0.0), vec![], vec![]);
        let won = Mistake { excuses: Excuses { won: true, ..Default::default() }, ..lost.clone() };
        assert!(costly(&won) < costly(&lost));
        assert!(only_gently(&won.excuses, true, 0.8, 0.1) && !only_gently(&won.excuses, true, 0.3, 0.1));
        assert!(!only_gently(&won.excuses, true, 0.6, 0.25), "won all the same, but a good part of it went with them");
        let pressed = Excuses { pressed: true, ..Default::default() };
        assert!(only_gently(&pressed, true, 0.1, 0.3) && !only_gently(&pressed, false, 0.1, 0.3));
    }

    #[test]
    fn a_death_with_nothing_to_point_at_is_nobodys_mistake() {
        let replay = replay(Side::Ct, &[(2, 0, 20)]);
        let pose = |player| Pose { player, health: 100, weapon: Some("ak47"), ..Default::default() };
        let take = Take {
            instants: vec![crate::take::Instant { tick: 0, poses: (0..4).map(pose).collect() }],
            places: vec![String::new()],
            hits: vec![],
            blinded: vec![],
            replay,
        };
        let m = mistake_of(&take, None, 1).expect("they died");
        assert!(m.reasons.is_empty() && m.avoidable < CLEARLY_AVOIDABLE);
        assert_eq!(m.death, 20 * 64);
    }
}
