//! The match round by round: who had what, and every death with the
//! situation around it. This is what a review needs to talk about how you
//! died, not just how often.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use awpy::{BombEvent, Damage, Kill, Parser, PlayerState, Round};
use serde::{Deserialize, Serialize};

use crate::angles::{Contact, Opened};
use crate::engagements::{Frame, Sighting};
use crate::replay::{Clock, Timers};

/// A sighting this long before a death still belongs to the fight that ended in it.
const FIGHT_SECONDS: f32 = 5.0;
/// A kill this long after the line between the two closed still came down
/// it: the killer shoots at where they saw the victim a moment ago.
const LINE_CLOSED_SECONDS: f32 = 0.25;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Timeline {
    pub rounds: Vec<RoundInfo>,
    /// In the order they happened.
    pub deaths: Vec<Death>,
    /// How long the match's round clock and bomb timer run: `None` if it was
    /// analyzed before they were kept, or its server settings can't be read.
    pub timers: Option<Timers>,
}

/// Rounds a player won and played on one side.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SideRounds {
    pub won: u32,
    pub played: u32,
}

impl SideRounds {
    /// The share of rounds won, 0–100.
    pub fn win_rate(self) -> Option<f64> {
        (self.played > 0).then(|| 100.0 * f64::from(self.won) / f64::from(self.played))
    }
}

impl std::ops::AddAssign for SideRounds {
    fn add_assign(&mut self, other: SideRounds) {
        self.won += other.won;
        self.played += other.played;
    }
}

/// One of a player's own kills or deaths (teamkills left out), from their side of it.
pub struct Own<'a> {
    pub death: &'a Death,
    /// The player made the kill, rather than died.
    pub kill: bool,
    /// The player's side.
    pub side: crate::replay::Side,
}

impl Own<'_> {
    /// Where the player stood, by the map's name for it.
    pub fn place(&self) -> Option<&str> {
        if self.kill { &self.death.killer_place } else { &self.death.place }.as_deref()
    }

    /// Where the player stood, in game coordinates.
    pub fn position(&self) -> Option<[f32; 3]> {
        if self.kill { self.death.killer_position } else { self.death.position }
    }
}

impl Timeline {
    /// The round with this number, if it was recorded.
    pub fn round(&self, number: i32) -> Option<&RoundInfo> {
        self.rounds.iter().find(|r| r.number == number)
    }

    /// What the game's clock showed `seconds` into round `number`, `None`
    /// without that round. A match without its [`Timers`] is taken to have
    /// run on the game's defaults, as Premier does.
    pub fn clock(&self, number: i32, seconds: f32) -> Option<Clock> {
        Some(self.timers.unwrap_or_default().clock(seconds, self.round(number)?.bomb_planted))
    }

    /// The round that was on at a demo tick, and the seconds into it: `None`
    /// before the first, and in timelines without [`RoundInfo::live_tick`].
    pub fn at_tick(&self, tick: i32, tickrate: f32) -> Option<(i32, f32)> {
        let (round, live) = self.rounds.iter().filter_map(|r| Some((r.number, r.live_tick?))).rfind(|&(_, live)| live <= tick)?;
        Some((round, (tick - live) as f32 / tickrate))
    }

    /// The rounds `steamid` won and played as T and as CT.
    pub fn side_rounds(&self, steamid: u64) -> (SideRounds, SideRounds) {
        use crate::replay::Side;
        let (mut t, mut ct) = (SideRounds::default(), SideRounds::default());
        for round in &self.rounds {
            let Some(me) = round.players.iter().find(|p| p.steamid == steamid) else { continue };
            let rounds = match Side::from_short(&me.side) {
                Some(Side::T) => &mut t,
                Some(Side::Ct) => &mut ct,
                None => continue,
            };
            rounds.played += 1;
            rounds.won += u32::from(round.winner == me.side);
        }
        (t, ct)
    }

    /// Which of the two teams (0 or 1) each player was on. Teams swap sides
    /// at half time, so this follows the players: whoever shares a side with
    /// a player already placed is on that player's team.
    pub fn teams(&self) -> HashMap<u64, u8> {
        let mut teams = HashMap::new();
        for round in &self.rounds {
            let anchor = round.players.iter().find_map(|p| Some((p.side.as_str(), *teams.get(&p.steamid)?)));
            let (side, team) = anchor.unwrap_or(("T", 0));
            for p in &round.players {
                teams.entry(p.steamid).or_insert(if p.side == side { team } else { 1 - team });
            }
        }
        teams
    }

    /// Each team's rounds won going into each round, indexed by the teams
    /// [`Timeline::teams`] gives.
    pub fn scores(&self, teams: &HashMap<u64, u8>) -> Vec<[i32; 2]> {
        let mut score = [0; 2];
        self.rounds
            .iter()
            .map(|round| {
                let before = score;
                let placed = round.players.iter().find_map(|p| Some((p.side.as_str(), usize::from(*teams.get(&p.steamid)?))));
                if let Some((side, team)) = placed
                    && !round.winner.is_empty()
                {
                    score[if round.winner == side { team } else { 1 - team }] += 1;
                }
                before
            })
            .collect()
    }

    /// `steamid`'s own kills and deaths, in the order they happened.
    pub fn own(&self, steamid: u64) -> impl Iterator<Item = Own<'_>> {
        self.deaths.iter().filter_map(move |d| {
            let victim_side = crate::replay::Side::from_short(&d.victim_side)?;
            if d.victim == steamid {
                Some(Own { death: d, kill: false, side: victim_side })
            } else if d.killer == Some(steamid) && !d.teamkill {
                Some(Own { death: d, kill: true, side: victim_side.other() })
            } else {
                None
            }
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoundInfo {
    /// From 1, not counting a knife round.
    pub number: i32,
    /// `T` or `CT`.
    pub winner: String,
    /// Why it ended, in the game's words (e.g. `bomb_defused`).
    pub reason: String,
    /// The demo tick it went live at, to place what is kept by tick
    /// ([`crate::hand`]): `None` before analysis version 20.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub live_tick: Option<i32>,
    /// Length of the live part, from freeze time ending to the round being decided.
    pub seconds: f32,
    /// When the bomb was planted, in seconds into the round.
    pub bomb_planted: Option<f32>,
    pub players: Vec<RoundPlayer>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct RoundPlayer {
    pub steamid: u64,
    /// `T` or `CT`.
    pub side: String,
    /// Value of everything carried when the round went live.
    pub equipment: i32,
    pub kills: u32,
    /// Damage to enemies, capped at their remaining health.
    pub damage: i32,
    pub died: bool,
    /// What the player bought and had going into the round: `None` in
    /// timelines saved before it was recorded (analysis version 15), and in
    /// rounds whose freeze time end isn't known.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub loadout: Option<Loadout>,
}

/// A player's buy: their cash before and after it, and what they carried
/// when the round went live.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Loadout {
    /// Cash when freeze time began, before buying: `None` when the player
    /// wasn't in the server yet.
    pub money_start: Option<i32>,
    /// Cash left when the round went live.
    pub money_left: i32,
    pub armor: bool,
    pub kit: bool,
    /// Short name of the primary weapon, if any.
    pub primary: Option<String>,
    pub grenades: i32,
}

impl Loadout {
    /// What the player carried at `live`, with their cash at `start` (the
    /// start of freeze time).
    pub fn of(live: &PlayerState, start: Option<&PlayerState>) -> Loadout {
        Loadout {
            money_start: start.map(|s| s.money),
            money_left: live.money,
            armor: live.armor > 0,
            kit: live.has_defuser,
            primary: live.primary_weapon.map(str::to_string),
            grenades: live.fire_grenades + live.smoke_grenades + live.he_grenades + live.flashbangs + live.decoy_grenades,
        }
    }
}

/// Grenades still carried.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Grenades {
    pub flash: i32,
    pub smoke: i32,
    pub he: i32,
    pub fire: i32,
    pub decoy: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Death {
    pub round: i32,
    /// Seconds into the round, from freeze time ending.
    pub seconds: f32,
    /// The round was already decided: these deaths cost nothing.
    pub after_round_end: bool,

    pub victim: u64,
    /// `T` or `CT`.
    pub victim_side: String,
    /// The map's own name for where the victim stood (needs the map's mesh).
    pub place: Option<String>,
    /// Where the victim stood, in game coordinates: `None` in timelines saved
    /// before positions were recorded (analysis version 5).
    pub position: Option<[f32; 3]>,
    /// Weapon in hand.
    pub held: Option<String>,
    /// Health going into the fight: before the first damage taken in the
    /// last few seconds.
    pub health: i32,
    /// Horizontal speed just before the kill, in units per second (running is about 215–250).
    pub speed: f32,
    /// Seconds of flash blindness left, 0 when not blind.
    pub blind_seconds: f32,
    pub reloading: bool,
    /// Grenades the victim died holding.
    pub grenades: Grenades,

    /// `None` for deaths without a killer: the bomb, a fall.
    pub killer: Option<u64>,
    pub killer_place: Option<String>,
    pub killer_position: Option<[f32; 3]>,
    pub killer_health: Option<i32>,
    pub weapon: String,
    pub headshot: bool,
    pub through_smoke: bool,
    pub wallbang: bool,
    pub noscope: bool,
    pub teamkill: bool,
    /// Between killer and victim, in game units (1 m ≈ 52 units).
    pub distance: Option<f32>,

    /// The first kill of the round.
    pub opening: bool,
    /// Players alive on the victim's team just before, the victim included.
    pub alive_team: u32,
    pub alive_enemies: u32,
    /// Distance to the closest living teammate, in game units.
    pub nearest_teammate: Option<f32>,
    /// A teammate killed the killer soon after.
    pub traded: bool,
    pub trade_seconds: Option<f32>,
    /// How long before dying the victim got the killer in view, and the other
    /// way round: `None` if never within the last few seconds, or without the
    /// map's mesh. The larger number saw the other first.
    pub victim_saw_seconds: Option<f32>,
    pub killer_saw_seconds: Option<f32>,
    /// How the victim stood when the line to the killer opened, if it did in
    /// the last few seconds: `None` when it was open for longer, never was
    /// or had closed again (a shot through a smoke or a wall), without the
    /// map's mesh, and in timelines saved before it was recorded (analysis
    /// version 16).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub angle: Option<Opened>,
    /// Damage the victim had dealt to the killer this round.
    pub damage_to_killer: i32,
    pub bomb_planted: bool,
}

pub struct Inputs<'a> {
    pub tickrate: f32,
    /// Without the knife round.
    pub rounds: &'a [&'a Round],
    pub kills: &'a [Kill],
    pub damages: &'a [Damage],
    pub bomb: &'a [BombEvent],
    /// Player states keyed by `(tick, steamid)`: needs the tick before every
    /// kill and [`live_tick`] of every round, for all players.
    pub snapshots: &'a HashMap<(i32, u64), PlayerState>,
    pub sightings: &'a [Sighting],
    pub contacts: &'a [Contact],
    /// Positions over time and the place names their pawns index into; both
    /// empty without the map's mesh.
    pub frames: &'a [Frame],
    pub places: &'a [String],
}

/// Every round of a demo. Read them here, not from the parser, so that all
/// count them alike.
pub fn rounds(parser: &Parser) -> Result<Vec<Round>> {
    let mut rounds = parser.rounds()?;
    // Fewer than it takes to win: the server may have started over once the
    // match was done, and the parser forgets all that was before.
    if rounds.len() < ROUNDS_TO_WIN
        && let Some(whole) = before_a_restart(parser, rounds.len())?
    {
        rounds = whole;
    }
    only_early_knife_rounds(&mut rounds);
    Ok(rounds)
}

const ROUNDS_TO_WIN: usize = 13;

/// The rounds of a match that was played to its end before the server began
/// anew, if it has more than the `most` rounds played since.
fn before_a_restart(parser: &Parser, most: usize) -> Result<Option<Vec<Round>>> {
    let mut course = Course::default();
    let mut fields = None;
    parser.run_to_end_filtered(&HashSet::from([GAME_RULES]), |ctx| {
        let Some((_, rules)) = ctx.entities().iter().find(|(_, e)| e.class_name.as_ref() == GAME_RULES) else { return };
        let fields = fields.get_or_insert_with(|| {
            let of = |name: &str| ctx.serializers().get(GAME_RULES).and_then(|s| s.resolve_field_key(&format!("m_pGameRules.{name}")));
            ["m_bWarmupPeriod", "m_bFreezePeriod", "m_totalRoundsPlayed", "m_iRoundWinStatus", "m_eRoundWinReason"].map(of)
        });
        let number = |i: usize| rules.get_i64(fields[i]) as i32;
        course.observe(ctx.tick(), &Rules { warmup: rules.get_bool(fields[0]), freeze: rules.get_bool(fields[1]), played: number(2), winner: number(3), reason: number(4) });
    })?;
    Ok(whole_match(course.matches(), &parser.kills()?, most))
}

/// The longest of the matches that were played to their end, if it has more
/// than `most` rounds. Without any round since, the longest there is.
fn whole_match(matches: Vec<Vec<Round>>, kills: &[Kill], most: usize) -> Option<Vec<Round>> {
    let longer = matches.into_iter().filter(|rounds| rounds.len() > most).map(|mut rounds| {
        let mut arms: Vec<Vec<&str>> = vec![Vec::new(); rounds.len()];
        let mut players = HashSet::new();
        for kill in kills {
            if let Some(i) = round_at(&rounds.iter().collect::<Vec<_>>(), kill.tick) {
                arms[i].push(&kill.weapon);
                players.extend([kill.attacker_steamid, kill.victim_steamid].into_iter().flatten());
            }
        }
        for (round, arms) in rounds.iter_mut().zip(arms) {
            let mut arms = arms.iter().filter(|w| !w.is_empty() && **w != "world").peekable();
            round.is_knife_round = arms.peek().is_some() && arms.all(|w| w.contains("knife") || w.contains("bayonet"));
        }
        only_early_knife_rounds(&mut rounds);
        // Two against two in Wingman, which is shorter.
        let half = if players.len() <= 4 { 8 } else { ROUNDS_TO_WIN - 1 };
        (rounds, half)
    });
    longer.filter(|(rounds, half)| most == 0 || played_out(rounds, *half)).map(|(rounds, _)| rounds).max_by_key(Vec::len)
}

/// Whether one team won more than `half` rounds, after which the teams change
/// sides, or there were enough for a draw.
fn played_out(rounds: &[Round], half: usize) -> bool {
    let (mut first, mut second) = (0, 0);
    for (i, round) in rounds.iter().filter(|r| !r.is_knife_round).enumerate() {
        match (round.winner, i < half) {
            (2, true) | (3, false) => first += 1,
            (3, true) | (2, false) => second += 1,
            _ => {}
        }
    }
    first.max(second) > half || first + second >= 2 * half
}

const GAME_RULES: &str = "CCSGameRulesProxy";

/// What the game says of the match at one tick.
struct Rules {
    warmup: bool,
    freeze: bool,
    played: i32,
    winner: i32,
    reason: i32,
}

/// Puts rounds together as the parser does, but keeps what was played before
/// the server began anew.
#[derive(Default)]
struct Course {
    matches: Vec<Vec<Round>>,
    rounds: Vec<Round>,
    start: Option<i32>,
    freeze_end: Option<i32>,
    freeze: bool,
    played: i32,
}

impl Course {
    fn observe(&mut self, tick: i32, now: &Rules) {
        if now.played < self.played {
            if now.played == 0 {
                self.matches.push(std::mem::take(&mut self.rounds));
            }
            self.rounds.retain(|r| r.round_num <= now.played);
            (self.start, self.freeze_end, self.freeze) = (None, None, false);
        } else if !now.warmup && now.played == self.played + 1 {
            self.rounds.push(Round {
                round_num: now.played,
                start_tick: self.start.take(),
                freeze_end_tick: self.freeze_end.take(),
                end_tick: tick,
                official_end_tick: None,
                winner: now.winner,
                winner_side: awpy::team_name(now.winner.into()).to_string(),
                reason: now.reason,
                reason_name: awpy::round_end_reason_name(now.reason.into()).to_string(),
                is_knife_round: false,
            });
        }
        if !now.warmup {
            if now.freeze && !self.freeze {
                if let Some(last) = self.rounds.last_mut() {
                    last.official_end_tick.get_or_insert(tick);
                }
                (self.start, self.freeze_end) = (Some(tick), None);
            } else if !now.freeze && self.freeze {
                self.freeze_end = Some(tick);
            }
        }
        (self.freeze, self.played) = (now.freeze, now.played);
    }

    /// The rounds of each, in order.
    fn matches(mut self) -> Vec<Vec<Round>> {
        self.matches.push(self.rounds);
        self.matches
    }
}

/// awpy takes any round in which only knives killed for a knife round. Sides
/// are only played for before the first round that counts, so a later one is
/// a round like any other.
pub(crate) fn only_early_knife_rounds(rounds: &mut [Round]) {
    let mut played = false;
    for round in rounds {
        round.is_knife_round &= !played;
        played |= !round.is_knife_round;
    }
}

/// The tick a round goes live, when every connected player has a side and
/// has finished buying.
pub fn live_tick(r: &Round) -> i32 {
    r.freeze_end_tick.or(r.start_tick).unwrap_or(r.end_tick - 1)
}

/// Live part of every round but a knife round: `(freeze end, round end)` ticks, both in it.
pub fn live_windows(rounds: &[Round]) -> Vec<(i32, i32)> {
    let live = |r: &Round| (r.freeze_end_tick.or(r.start_tick).unwrap_or(r.end_tick), r.end_tick);
    rounds.iter().filter(|r| !r.is_knife_round).map(live).collect()
}

/// Whether a tick is in one of the [`live_windows`].
pub(crate) fn is_live(windows: &[(i32, i32)], tick: i32) -> bool {
    windows.iter().any(|&(from, to)| (from..=to).contains(&tick))
}

fn first_tick(r: &Round) -> i32 {
    r.start_tick.unwrap_or_else(|| live_tick(r))
}

fn last_tick(r: &Round) -> i32 {
    r.official_end_tick.unwrap_or(r.end_tick).max(r.end_tick)
}

/// `T` or `CT` for the game's side names, empty for anything else.
pub(crate) fn side(name: Option<&str>) -> &'static str {
    match name {
        Some("terrorist") => "T",
        Some("counter-terrorist") => "CT",
        _ => "",
    }
}

pub(crate) fn distance(a: [Option<f32>; 3], b: [Option<f32>; 3]) -> Option<f32> {
    let d = |i: usize| Some((a[i]? - b[i]?).powi(2));
    Some((d(0)? + d(1)? + d(2)?).sqrt())
}

pub(crate) fn position(s: &PlayerState) -> [Option<f32>; 3] {
    [s.x, s.y, s.z]
}

fn point(x: Option<f32>, y: Option<f32>, z: Option<f32>) -> Option<[f32; 3]> {
    Some([x?, y?, z?])
}

/// The round a tick belongs to: the last one that had started by then.
fn round_at(rounds: &[&Round], tick: i32) -> Option<usize> {
    let i = rounds.partition_point(|r| first_tick(r) <= tick).checked_sub(1)?;
    (tick <= last_tick(rounds[i])).then_some(i)
}

/// The kills that become a timeline's deaths, in its order, each with its
/// victim and the index of its round.
pub(crate) fn deaths_of<'a>(rounds: &[&Round], kills: &'a [Kill]) -> Vec<(&'a Kill, u64, usize)> {
    let mut kills: Vec<&Kill> = kills.iter().collect();
    kills.sort_by_key(|k| k.tick);
    kills.into_iter().filter_map(|k| Some((k, k.victim_steamid?, round_at(rounds, k.tick)?))).collect()
}

/// The killer of a death: nobody for the bomb, a fall, or a suicide.
pub(crate) fn killer_of(k: &Kill, victim: u64) -> Option<u64> {
    k.attacker_steamid.filter(|a| *a != victim)
}

/// Damage as it counts for ADR: capped at the health that was left.
pub(crate) fn dealt(d: &Damage) -> i32 {
    d.dmg_health.min(d.health_pre).max(0)
}

pub fn build(inp: &Inputs) -> Timeline {
    let seconds = |ticks: i32| ticks as f32 / inp.tickrate;
    let planted: Vec<Option<i32>> = inp
        .rounds
        .iter()
        .map(|r| {
            inp.bomb
                .iter()
                .filter(|b| b.event == "finish_plant" && b.tick >= first_tick(r) && b.tick <= last_tick(r))
                .map(|b| b.tick)
                .min()
        })
        .collect();

    // Everyone's state just before each kill.
    let mut before: HashMap<i32, Vec<&PlayerState>> = HashMap::new();
    for ((tick, _), state) in inp.snapshots {
        before.entry(*tick).or_default().push(state);
    }
    let place = |tick: i32, steamid: u64| {
        let frame = inp.frames.get(inp.frames.partition_point(|f| f.tick <= tick).checked_sub(1)?)?;
        let pawn = frame.pawns.iter().find(|p| p.steamid == steamid)?;
        inp.places.get(pawn.place as usize).filter(|p| !p.is_empty()).cloned()
    };
    let fight = (FIGHT_SECONDS * inp.tickrate).round() as i32;
    let line_closed = (LINE_CLOSED_SECONDS * inp.tickrate).round() as i32;
    // When `observer` last got `target` in view in the fight that ended at
    // `tick`. A sighting that began before the fight and lasted into it
    // counts from the fight's start: they had them in view all along.
    let saw = |observer: u64, target: u64, tick: i32| {
        inp.sightings
            .iter()
            .filter(|s| s.observer == observer && s.target == target && s.tick <= tick && s.until >= tick - fight)
            .map(|s| s.tick)
            .max()
            .map(|t| seconds(tick - t.max(tick - fight)))
    };

    let mut deaths = Vec::new();
    let mut opened: Vec<bool> = vec![false; inp.rounds.len()];
    for (k, victim, r) in deaths_of(inp.rounds, inp.kills) {
        let round = inp.rounds[r];
        let at = k.tick - 1;
        let states = before.get(&at).map(Vec::as_slice).unwrap_or_default();
        let state = |id: u64| states.iter().find(|s| s.steamid == Some(id)).copied();
        let me = state(victim);
        let my_side = me.and_then(|s| s.side);
        let killer = killer_of(k, victim);
        let alive = |same_side: bool| {
            states
                .iter()
                .filter(|s| s.health > 0 && !side(s.side).is_empty() && (s.side == my_side) == same_side)
                .count() as u32
        };
        let nearest_teammate = me.and_then(|me| {
            states
                .iter()
                .filter(|s| s.health > 0 && s.side == my_side && s.steamid != Some(victim))
                .filter_map(|s| distance(position(me), position(s)))
                .min_by(f32::total_cmp)
        });
        // The teammate's kill that awpy matched to this death as its trade.
        let trade = inp
            .kills
            .iter()
            .filter(|t| t.is_trade && t.traded_steamid == Some(victim) && t.traded_death_tick == Some(k.tick))
            .map(|t| t.tick)
            .min();
        // Health before the fight, not before the last bullet of it.
        let health = inp
            .damages
            .iter()
            .filter(|d| d.victim_steamid == Some(victim) && d.tick <= k.tick && d.tick >= k.tick - fight)
            .min_by_key(|d| d.tick)
            .map(|d| d.health_pre)
            .or(me.map(|s| s.health))
            .unwrap_or(0);
        let live = k.tick <= round.end_tick;
        let opening = live && !std::mem::replace(&mut opened[r], true);
        deaths.push(Death {
            round: r as i32 + 1,
            seconds: seconds(k.tick - live_tick(round)).max(0.0),
            after_round_end: !live,
            victim,
            victim_side: side(k.victim_side.as_deref().or(my_side)).into(),
            place: place(at, victim),
            position: point(k.victim_x, k.victim_y, k.victim_z),
            held: me.and_then(|s| s.active_weapon).map(|w| crate::weapons::short_name(w).to_string()),
            health,
            speed: me.and_then(|s| s.velocity_x.zip(s.velocity_y)).map_or(0.0, |(x, y)| x.hypot(y)),
            blind_seconds: me.filter(|s| s.is_blinded).map_or(0.0, |s| s.flash_duration),
            reloading: me.is_some_and(|s| s.is_reloading == Some(true)),
            grenades: me.map_or_else(Grenades::default, |s| Grenades {
                flash: s.flashbangs,
                smoke: s.smoke_grenades,
                he: s.he_grenades,
                fire: s.fire_grenades,
                decoy: s.decoy_grenades,
            }),
            killer,
            killer_place: killer.and_then(|id| place(at, id)),
            killer_position: killer.and(point(k.attacker_x, k.attacker_y, k.attacker_z)),
            killer_health: killer.and_then(state).map(|s| s.health),
            weapon: crate::weapons::short_name(&k.weapon).to_string(),
            headshot: k.headshot,
            through_smoke: k.thrusmoke,
            wallbang: k.penetrated > 0,
            noscope: k.noscope,
            teamkill: killer.is_some() && k.attacker_side.is_some() && k.attacker_side == k.victim_side,
            distance: killer.and(distance(
                [k.attacker_x, k.attacker_y, k.attacker_z],
                [k.victim_x, k.victim_y, k.victim_z],
            )),
            opening,
            alive_team: alive(true),
            alive_enemies: alive(false),
            nearest_teammate,
            traded: k.victim_traded,
            trade_seconds: trade.map(|t| seconds(t - k.tick)),
            victim_saw_seconds: killer.and_then(|id| saw(victim, id, k.tick)),
            killer_saw_seconds: killer.and_then(|id| saw(id, victim, k.tick)),
            angle: inp
                .contacts
                .iter()
                .rfind(|c| c.player == victim && Some(c.enemy) == killer && c.tick <= k.tick && c.tick >= k.tick - fight)
                .filter(|c| c.until >= k.tick - line_closed)
                .map(|c| c.opened),
            damage_to_killer: inp
                .damages
                .iter()
                .filter(|d| {
                    d.attacker_steamid == Some(victim)
                        && d.victim_steamid == killer
                        && killer.is_some()
                        && d.tick >= first_tick(round)
                        && d.tick <= k.tick
                })
                .map(dealt)
                .sum(),
            bomb_planted: planted[r].is_some_and(|t| t <= k.tick),
        });
    }

    let rounds = inp
        .rounds
        .iter()
        .enumerate()
        .map(|(i, r)| {
            let live = live_tick(r);
            let in_round = |tick: i32| tick >= first_tick(r) && tick <= last_tick(r);
            let mut players: Vec<RoundPlayer> = inp
                .snapshots
                .iter()
                .filter(|((tick, _), s)| *tick == live && !side(s.side).is_empty())
                .map(|((_, steamid), s)| RoundPlayer {
                    steamid: *steamid,
                    side: side(s.side).into(),
                    equipment: s.equipment_value,
                    kills: inp
                        .kills
                        .iter()
                        .filter(|k| {
                            in_round(k.tick)
                                && k.attacker_steamid == Some(*steamid)
                                && k.victim_steamid != Some(*steamid)
                                && k.attacker_side != k.victim_side
                        })
                        .count() as u32,
                    damage: inp
                        .damages
                        .iter()
                        .filter(|d| {
                            in_round(d.tick)
                                && d.attacker_steamid == Some(*steamid)
                                && d.victim_side.is_some()
                                && d.victim_side != d.attacker_side
                        })
                        .map(dealt)
                        .sum(),
                    died: inp.kills.iter().any(|k| in_round(k.tick) && k.victim_steamid == Some(*steamid)),
                    // Without the end of freeze time, the state above is from
                    // before buying: no buy to tell.
                    loadout: r
                        .freeze_end_tick
                        .map(|_| Loadout::of(s, r.start_tick.and_then(|t| inp.snapshots.get(&(t, *steamid))))),
                })
                .collect();
            players.sort_by(|a, b| a.side.cmp(&b.side).then(a.steamid.cmp(&b.steamid)));
            RoundInfo {
                number: i as i32 + 1,
                winner: side(Some(r.winner_side.as_str())).into(),
                reason: r.reason_name.clone(),
                live_tick: Some(live),
                seconds: seconds(r.end_tick - live).max(0.0),
                bomb_planted: planted[i].map(|t| seconds(t - live).max(0.0)),
                players,
            }
        })
        .collect();

    Timeline { rounds, deaths, timers: None }
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "terrorist";
    const CT: &str = "counter-terrorist";

    fn state(tick: i32, steamid: u64, side: &'static str, health: i32, x: f32) -> ((i32, u64), PlayerState) {
        let s = PlayerState {
            tick,
            steamid: Some(steamid),
            side: Some(side),
            health,
            x: Some(x),
            y: Some(0.0),
            z: Some(0.0),
            flashbangs: 2,
            equipment_value: 4000,
            ..Default::default()
        };
        ((tick, steamid), s)
    }

    fn kill(tick: i32, attacker: (u64, &str), victim: (u64, &str)) -> Kill {
        Kill {
            tick,
            attacker_steamid: Some(attacker.0),
            attacker_side: Some(attacker.1.into()),
            victim_steamid: Some(victim.0),
            victim_side: Some(victim.1.into()),
            weapon: "weapon_ak47".into(),
            ..Default::default()
        }
    }

    /// awpy's marks: a knife round for sides, then a round of guns, one that
    /// only knives decided, and one of guns.
    fn a_late_round_of_knives() -> [Round; 4] {
        let round = |n: i32, is_knife_round| Round {
            round_num: n,
            start_tick: Some(n * 1000),
            freeze_end_tick: Some(n * 1000 + 100),
            end_tick: n * 1000 + 900,
            is_knife_round,
            ..Default::default()
        };
        let mut rounds = [round(1, true), round(2, false), round(3, true), round(4, false)];
        only_early_knife_rounds(&mut rounds);
        rounds
    }

    /// The matches of a demo: each the winners of its rounds, 2 for T and 3
    /// for CT, and how many rounds stand when it begins or goes on.
    fn course(parts: &[(i32, &[i32])]) -> Vec<Vec<Round>> {
        let mut course = Course::default();
        let mut tick = 0;
        for &(from, winners) in parts {
            for (played, &winner) in (from..).zip(winners) {
                for (freeze, played) in [(true, played), (false, played), (false, played + 1)] {
                    tick += 100;
                    course.observe(tick, &Rules { warmup: false, freeze, played, winner, reason: 9 });
                }
            }
        }
        course.matches()
    }

    /// Ten players, or as many as `players`, who die in turn.
    fn kills_of(players: u64) -> Vec<Kill> {
        (1..400).map(|i| kill(i * 100 - 50, (i as u64 % players + 1, T), ((i as u64 + 1) % players + 1, CT))).collect()
    }

    #[test]
    fn a_match_counts_though_the_server_began_a_new_one_after_it() {
        // A knife round, the real match, one round of it taken back, and the start of the next match.
        let matches = course(&[(0, &[2]), (0, &[2; 5]), (4, &[2, 2, 2, 2, 2, 2, 2, 2, 3]), (0, &[2; 2])]);
        let rounds = whole_match(matches, &kills_of(10), 2).expect("played to its end");
        assert_eq!(rounds.iter().map(|r| r.round_num).collect::<Vec<_>>(), (1..=13).collect::<Vec<_>>());
        assert!(rounds.iter().all(|r| r.start_tick < r.freeze_end_tick && r.freeze_end_tick < Some(r.end_tick)));
        assert_eq!(rounds[0].winner_side, "terrorist");
    }

    #[test]
    fn a_game_given_up_before_the_match_does_not_count() {
        // Nine rounds that were given up, then eight until one side surrendered.
        let given_up = || course(&[(0, &[2; 9]), (0, &[3; 8])]);
        assert!(whole_match(given_up(), &kills_of(10), 8).is_none());
        // Nine won are a whole match in Wingman, once the sides have changed.
        assert!(whole_match(given_up(), &kills_of(4), 8).is_none(), "eight and one");
        let wingman = course(&[(0, &[2, 2, 2, 2, 2, 2, 2, 2, 3]), (0, &[2; 3])]);
        assert_eq!(whole_match(wingman, &kills_of(4), 3).map(|r| r.len()), Some(9));
        // With nothing after it, it is all there is.
        assert_eq!(whole_match(course(&[(0, &[2; 9])]), &kills_of(10), 0).map(|r| r.len()), Some(9));
        // A draw is an end as well.
        let draw = course(&[(0, &[2; 24]), (0, &[2; 3])]);
        assert_eq!(whole_match(draw, &kills_of(10), 3).map(|r| r.len()), Some(24));
    }

    #[test]
    fn a_late_round_of_knives_is_in_the_report() {
        let rounds = a_late_round_of_knives();
        assert_eq!(live_windows(&rounds), [(2100, 2900), (3100, 3900), (4100, 4900)]);
        let kills = [1500, 2500, 3500, 4500].map(|tick| kill(tick, (1, T), (2, CT))).to_vec();
        let events = awpy::datasets::EventDatasets { kills, ..Default::default() };
        let counted = crate::stats::scored(&events, &rounds).kills;
        assert_eq!(counted.iter().map(|k| k.tick).collect::<Vec<_>>(), [2500, 3500, 4500]);
        let board = awpy::stats::player_stats(&events.kills, &[], &[], &[], &rounds, 320, true);
        let me = board.iter().find(|p| p.steamid == 1).expect("they killed");
        assert_eq!((me.kills, me.rounds_played), (3, 3));
    }

    #[test]
    fn a_late_round_of_knives_can_be_replayed_under_its_number() {
        let rounds = a_late_round_of_knives();
        let live = |n| crate::replay::window(&rounds, n, 64.0).map(|w| w.0);
        assert_eq!([1, 2, 3, 4].map(live), [Some(2100), Some(3100), Some(4100), None]);
    }

    #[test]
    fn positions_are_recorded() {
        let round = Round { round_num: 1, start_tick: Some(0), freeze_end_tick: Some(100), end_tick: 1000, ..Default::default() };
        let rounds = [&round];
        let mut first = kill(420, (3, CT), (1, T));
        (first.victim_x, first.victim_y, first.victim_z) = (Some(1.0), Some(2.0), Some(3.0));
        (first.attacker_x, first.attacker_y, first.attacker_z) = (Some(4.0), Some(5.0), Some(6.0));
        // Out of order, and one outside any round: neither may shift the pairing.
        let kills = vec![kill(500, (1, T), (1, T)), first, kill(5000, (3, CT), (2, T))];
        let snapshots = HashMap::new();
        let built = build(&Inputs {
            tickrate: 64.0,
            rounds: &rounds,
            kills: &kills,
            damages: &[],
            bomb: &[],
            snapshots: &snapshots,
            sightings: &[],
            contacts: &[],
            frames: &[],
            places: &[],
        });
        assert_eq!(built.deaths.len(), 2);
        assert_eq!(built.deaths[0].position, Some([1.0, 2.0, 3.0]));
        assert_eq!(built.deaths[0].killer_position, Some([4.0, 5.0, 6.0]));
        assert_eq!(built.deaths[1].killer_position, None, "nobody killed them");
    }

    #[test]
    fn a_death_has_the_angle_of_a_line_still_open() {
        let round = Round { round_num: 1, start_tick: Some(0), freeze_end_tick: Some(100), end_tick: 1000, ..Default::default() };
        let kills = vec![kill(420, (3, CT), (1, T))];
        let snapshots = HashMap::new();
        let opened = Opened { on_screen: true, crosshair_off: 25.0, ..Default::default() };
        // The line from 1 to 3 opened at tick 300 and was last open at `until`.
        let angle = |until| {
            let contacts = [Contact { tick: 300, until, player: 1, enemy: 3, opened }];
            let built = build(&Inputs {
                tickrate: 64.0,
                rounds: &[&round],
                kills: &kills,
                damages: &[],
                bomb: &[],
                snapshots: &snapshots,
                sightings: &[],
                contacts: &contacts,
                frames: &[],
                places: &[],
            });
            built.deaths[0].angle
        };
        assert_eq!(angle(418), Some(opened));
        assert_eq!(angle(408), Some(opened), "shot where they were seen a moment ago");
        assert_eq!(angle(340), None, "the line had closed: a shot through a smoke or a wall");
    }

    #[test]
    fn no_buy_is_told_without_the_end_of_freeze_time() {
        // Live is then the start of freeze time: what the player had before buying.
        let round = Round { round_num: 1, start_tick: Some(0), end_tick: 1000, ..Default::default() };
        let snapshots: HashMap<(i32, u64), PlayerState> =
            [((0, 1), PlayerState { tick: 0, steamid: Some(1), side: Some(T), money: 4300, ..Default::default() })].into();
        let built = build(&Inputs {
            tickrate: 64.0,
            rounds: &[&round],
            kills: &[],
            damages: &[],
            bomb: &[],
            snapshots: &snapshots,
            sightings: &[],
            contacts: &[],
            frames: &[],
            places: &[],
        });
        let p = &built.rounds[0].players[0];
        assert_eq!((p.steamid, p.loadout.as_ref()), (1, None));

    }

    #[test]
    fn describes_deaths_and_rounds() {
        // One round live from tick 100 to 1000, decided at 1000, over at 1200.
        // T players 1 and 2 against CT players 3 and 4, at 64 ticks a second.
        let round = Round {
            round_num: 1,
            start_tick: Some(0),
            freeze_end_tick: Some(100),
            end_tick: 1000,
            official_end_tick: Some(1200),
            winner_side: CT.into(),
            reason_name: "ct_win".into(),
            ..Default::default()
        };
        // 3 kills 1 at tick 420; 2 trades it at 484; 4 kills 2 after the round is decided.
        let mut trade = kill(484, (2, T), (3, CT));
        trade.is_trade = true;
        trade.traded_steamid = Some(1);
        trade.traded_death_tick = Some(420);
        let mut first = kill(420, (3, CT), (1, T));
        first.victim_traded = true;
        let kills = vec![first, trade, kill(1100, (4, CT), (2, T))];
        let damages = vec![
            // 1 hits 3 for 30, then takes 60 and 40 from 3.
            Damage { tick: 400, attacker_steamid: Some(1), attacker_side: Some(T.into()), victim_steamid: Some(3), victim_side: Some(CT.into()), dmg_health: 30, health_pre: 100, ..Default::default() },
            Damage { tick: 410, attacker_steamid: Some(3), attacker_side: Some(CT.into()), victim_steamid: Some(1), victim_side: Some(T.into()), dmg_health: 60, health_pre: 100, ..Default::default() },
            Damage { tick: 420, attacker_steamid: Some(3), attacker_side: Some(CT.into()), victim_steamid: Some(1), victim_side: Some(T.into()), dmg_health: 90, health_pre: 40, ..Default::default() },
        ];
        let bomb = vec![BombEvent { tick: 450, event: "finish_plant".into(), ..Default::default() }];
        let snapshots: HashMap<(i32, u64), PlayerState> = [
            state(100, 1, T, 100, 0.0), state(100, 2, T, 100, 0.0), state(100, 3, CT, 100, 0.0), state(100, 4, CT, 100, 0.0),
            state(419, 1, T, 40, 0.0), state(419, 2, T, 100, 300.0), state(419, 3, CT, 70, 900.0), state(419, 4, CT, 100, 0.0),
            state(483, 1, T, 0, 0.0), state(483, 2, T, 100, 0.0), state(483, 3, CT, 70, 0.0), state(483, 4, CT, 100, 0.0),
            state(1099, 1, T, 0, 0.0), state(1099, 2, T, 100, 0.0), state(1099, 3, CT, 0, 0.0), state(1099, 4, CT, 100, 0.0),
        ]
        .into();
        let mut snapshots = snapshots;
        // 4 starts the round with $4,750 and buys into an M4 and a kit, keeping $250.
        snapshots.insert((0, 4), PlayerState { tick: 0, steamid: Some(4), side: Some(CT), money: 4750, ..Default::default() });
        let bought = snapshots.get_mut(&(100, 4)).expect("4 when the round goes live");
        (bought.money, bought.armor, bought.has_defuser) = (250, 100, true);
        bought.primary_weapon = Some("m4a1");
        // 3 had 1 in view a second before the kill; 1 only saw 3 half a second before.
        let sight = |tick, observer, target| Sighting { tick, until: tick, observer, target, angle: 0.0, pitch_below: 0.0, yaw_off: 0.0, distance: 0.0 };
        let sightings = vec![sight(356, 3, 1), sight(388, 1, 3)];
        let rounds = [&round];
        let t = build(&Inputs {
            tickrate: 64.0,
            rounds: &rounds,
            kills: &kills,
            damages: &damages,
            bomb: &bomb,
            snapshots: &snapshots,
            sightings: &sightings,
            contacts: &[],
            frames: &[],
            places: &[],
        });

        let d = &t.deaths[0];
        assert_eq!((d.round, d.victim, d.killer, d.seconds), (1, 1, Some(3), 5.0));
        assert_eq!((d.victim_side.as_str(), d.weapon.as_str()), ("T", "ak47"));
        assert!(d.opening && d.traded && !d.after_round_end && !d.bomb_planted);
        assert_eq!(d.trade_seconds, Some(1.0));
        assert_eq!((d.alive_team, d.alive_enemies), (2, 2));
        assert_eq!(d.health, 100, "before the fight, not before the last bullet");
        assert_eq!((d.damage_to_killer, d.killer_health), (30, Some(70)));
        assert_eq!(d.nearest_teammate, Some(300.0));
        assert_eq!((d.victim_saw_seconds, d.killer_saw_seconds), (Some(0.5), Some(1.0)));
        // 1 watched 3 from long before the fight until the end: in view for all of it.
        let held = vec![Sighting { until: 420, ..sight(20, 1, 3) }, sight(388, 3, 1)];
        let t = build(&Inputs {
            tickrate: 64.0,
            rounds: &rounds,
            kills: &kills,
            damages: &damages,
            bomb: &bomb,
            snapshots: &snapshots,
            sightings: &held,
            contacts: &[],
            frames: &[],
            places: &[],
        });
        assert_eq!((t.deaths[0].victim_saw_seconds, t.deaths[0].killer_saw_seconds), (Some(5.0), Some(0.5)));
        assert_eq!(d.grenades.flash, 2);
        assert_eq!(d.place, None, "no positions without the map mesh");

        let d = &t.deaths[1];
        assert!(!d.opening && d.bomb_planted && !d.traded);
        assert_eq!((d.alive_team, d.alive_enemies), (2, 1), "CT 3 and 4 against T 2");

        assert!(t.deaths[2].after_round_end);
        assert_eq!(t.deaths[2].nearest_teammate, None, "last one alive");

        let r = &t.rounds[0];
        assert_eq!((r.number, r.winner.as_str(), r.seconds), (1, "CT", 900.0 / 64.0));
        assert_eq!(r.bomb_planted, Some(350.0 / 64.0));
        let p = |id: u64| r.players.iter().find(|p| p.steamid == id).expect("player");
        assert_eq!((p(1).side.as_str(), p(1).kills, p(1).damage, p(1).died), ("T", 0, 30, true));
        assert_eq!((p(3).kills, p(3).damage, p(3).died), (1, 100, true), "damage capped at health left");
        assert_eq!((p(4).kills, p(4).died, p(4).equipment), (1, false, 4000));
        let buy = p(4).loadout.as_ref().expect("a loadout");
        assert_eq!((buy.money_start, buy.money_left), (Some(4750), 250));
        assert!(buy.armor && buy.kit);
        assert_eq!((buy.primary.as_deref(), buy.grenades), (Some("m4a1"), 2));
        assert_eq!(p(1).loadout.as_ref().and_then(|l| l.money_start), None, "not seen when freeze time began");
    }

    #[test]
    fn the_clock_runs_as_long_as_the_match_set_it() {
        let rounds = vec![RoundInfo { number: 1, bomb_planted: Some(60.0), ..Default::default() }];
        let mut t = Timeline { rounds, ..Default::default() };
        assert_eq!(t.clock(1, 23.0).map(|c| c.to_string()).as_deref(), Some("1:32"), "saved before the timers were kept");
        // Wingman: a minute and a half.
        t.timers = Some(Timers { round_seconds: 90.0, bomb_seconds: 40.0 });
        assert_eq!(t.clock(1, 23.0).map(|c| c.to_string()).as_deref(), Some("1:07"));
        assert_eq!(t.clock(1, 68.0).map(|c| c.to_string()).as_deref(), Some("C4 0:32"));
        assert_eq!(t.clock(2, 23.0), None, "no such round");
        // A timeline saved without them reads back without them.
        let old: Timeline = serde_json::from_str(r#"{"rounds": [], "deaths": []}"#).unwrap();
        assert_eq!(old.timers, None);
    }

    #[test]
    fn a_tick_is_in_the_round_that_was_live() {
        let round = |number, live_tick| RoundInfo { number, live_tick, ..Default::default() };
        let timeline = Timeline { rounds: vec![round(1, Some(640)), round(2, Some(6400))], ..Default::default() };
        assert_eq!(timeline.at_tick(639, 64.0), None);
        assert_eq!(timeline.at_tick(960, 64.0), Some((1, 5.0)));
        assert_eq!(timeline.at_tick(6400, 64.0), Some((2, 0.0)));
        let old = Timeline { rounds: vec![round(1, None)], ..Default::default() };
        assert_eq!(old.at_tick(960, 64.0), None, "saved before it was kept");
    }
}
