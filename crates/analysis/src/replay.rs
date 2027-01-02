//! One round of a demo, ready to be drawn as a 2D replay: every player's
//! position and view a few times per tick-second, plus the shots, kills,
//! grenades, smokes, fires and bomb events in it.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use awpy::datasets::EventDatasets;
use awpy::{EventDatasetSelection, Parser, PlayerState, Round};
use cs2_engine::Primary;
use serde::{Deserialize, Serialize};

use crate::grenades::{self, Thrown};
use crate::{speed, timeline};

/// Sample player states every this many ticks (2 ticks ≈ 31 ms at 64 tick).
pub const TICK_STEP: i32 = 2;
/// Keep showing the replay this long after the round is decided.
const AFTER_END_SECONDS: f32 = 3.0;

/// How long a round's clock and a planted bomb's timer run, in seconds: the
/// server's `mp_roundtime_defuse` and `mp_c4timer`.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Timers {
    pub round_seconds: f32,
    pub bomb_seconds: f32,
}

/// CS2's defaults, for demos that don't record the convars: 1.92 minutes
/// (the 1:55 on the round clock) and 40 seconds.
impl Default for Timers {
    fn default() -> Self {
        Timers { round_seconds: 115.2, bomb_seconds: 40.0 }
    }
}

impl Timers {
    /// The timers a demo's server settings ([`Parser::convars`]) set.
    pub fn of(convars: &[(String, String)]) -> Timers {
        // A setting can change after warmup: the last value counts.
        let setting = |names: &[&str]| {
            names
                .iter()
                .find_map(|name| convars.iter().rev().find(|(k, _)| k == name))
                .and_then(|(_, v)| v.trim().parse::<f32>().ok())
                .filter(|v| *v > 0.0)
        };
        let default = Timers::default();
        Timers {
            round_seconds: setting(&["mp_roundtime_defuse", "mp_roundtime"]).map_or(default.round_seconds, |m| m * 60.0),
            bomb_seconds: setting(&["mp_c4timer"]).unwrap_or(default.bomb_seconds),
        }
    }

    /// The clock `seconds` into a round. `planted` is when the bomb was
    /// planted, if it ever was, in seconds into the round.
    pub fn clock(&self, seconds: f32, planted: Option<f32>) -> Clock {
        match planted.filter(|p| *p <= seconds) {
            Some(planted) => Clock::Bomb((self.bomb_seconds - (seconds - planted)).max(0.0)),
            None => Clock::Round((self.round_seconds - seconds).max(0.0)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    T,
    Ct,
}

impl Side {
    /// From the short name the timeline uses: "T" or "CT".
    pub fn from_short(side: &str) -> Option<Side> {
        match side {
            "T" => Some(Side::T),
            "CT" => Some(Side::Ct),
            _ => None,
        }
    }

    pub fn short(self) -> &'static str {
        match self {
            Side::T => "T",
            Side::Ct => "CT",
        }
    }

    pub fn other(self) -> Side {
        match self {
            Side::T => Side::Ct,
            Side::Ct => Side::T,
        }
    }
}

#[derive(Debug, Clone)]
pub struct Player {
    pub steamid: u64,
    pub name: String,
    pub side: Side,
}

/// One player at one tick. `player` indexes [`Replay::players`].
#[derive(Debug, Clone, Copy)]
pub struct State {
    pub player: u8,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    /// Degrees, counter-clockwise from +x.
    pub yaw: f32,
    pub health: i32,
    pub blinded: bool,
    pub weapon: Option<&'static str>,
    pub gear: Gear,
}

/// What a player carries and does, for the win-chance engine.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Gear {
    /// In game units per second, along x and y.
    pub velocity: [f32; 2],
    /// What the equipment cost, in dollars.
    pub equipment: u16,
    pub armor: u8,
    pub primary: Primary,
    /// Grenades carried. `fire` is a molotov or an incendiary.
    pub smokes: u8,
    pub flashes: u8,
    pub hes: u8,
    pub fires: u8,
    pub helmet: bool,
    /// Has a defuse kit.
    pub kit: bool,
    pub bomb: bool,
    pub scoped: bool,
    pub defusing: bool,
}

impl Gear {
    fn of(s: &PlayerState) -> Gear {
        // None of these goes below 0 or near the limits.
        let small = |n: i32| n.clamp(0, u8::MAX.into()) as u8;
        Gear {
            velocity: [s.velocity_x.unwrap_or_default(), s.velocity_y.unwrap_or_default()],
            equipment: s.equipment_value.clamp(0, u16::MAX.into()) as u16,
            armor: small(s.armor),
            primary: s.primary_weapon.map(Primary::from_name).unwrap_or_default(),
            smokes: small(s.smoke_grenades),
            flashes: small(s.flashbangs),
            hes: small(s.he_grenades),
            fires: small(s.fire_grenades),
            helmet: s.has_helmet,
            kit: s.has_defuser,
            bomb: s.has_bomb,
            scoped: s.is_scoped,
            defusing: s.is_defusing,
        }
    }
}

/// Living players at one tick.
#[derive(Debug, Clone)]
pub struct Frame {
    pub tick: i32,
    pub states: Vec<State>,
}

#[derive(Debug, Clone)]
pub struct Shot {
    pub tick: i32,
    pub player: u8,
}

#[derive(Debug, Clone)]
pub struct Kill {
    pub tick: i32,
    pub killer: Option<u8>,
    pub victim: u8,
    pub weapon: String,
    pub headshot: bool,
    /// Where the victim died.
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GrenadeKind {
    Flash,
    Smoke,
    He,
    Fire,
    Decoy,
}

/// A thrown grenade's flight, from the throw until it goes off or stops.
#[derive(Debug, Clone)]
pub struct Grenade {
    pub kind: GrenadeKind,
    pub thrower: Option<u8>,
    /// `(tick, x, y, z)`, in tick order.
    pub path: Vec<(i32, f32, f32, f32)>,
}

/// A smoke cloud or a fire on the ground, from `start` to `end`.
#[derive(Debug, Clone)]
pub struct Area {
    pub start: i32,
    pub end: i32,
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub side: Option<Side>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BombAction {
    Planted,
    Defused,
}

#[derive(Debug, Clone)]
pub struct Bomb {
    pub tick: i32,
    pub action: BombAction,
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

#[derive(Debug, Clone)]
pub struct Replay {
    pub map: String,
    pub tickrate: f32,
    /// From 1, not counting a knife round, as in the match timeline.
    pub round: i32,
    /// When the round went live (freeze time ended): the round clock's zero.
    pub live_tick: i32,
    /// How long the round clock and the bomb timer run.
    pub timers: Timers,
    /// The first and last tick there are frames for: from the round going
    /// live until a few seconds after it is decided.
    pub first_tick: i32,
    pub last_tick: i32,
    /// When the round was decided, and who won it, if the demo says.
    pub end_tick: i32,
    pub winner: Option<Side>,
    pub players: Vec<Player>,
    /// In tick order, every [`TICK_STEP`] ticks.
    pub frames: Vec<Frame>,
    pub shots: Vec<Shot>,
    pub kills: Vec<Kill>,
    pub grenades: Vec<Grenade>,
    pub smokes: Vec<Area>,
    pub fires: Vec<Area>,
    pub bomb: Vec<Bomb>,
}

/// What CS2's round clock shows.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Clock {
    /// Seconds left in the round.
    Round(f32),
    /// Seconds left until the planted bomb goes off.
    Bomb(f32),
}

/// "1:30", or "C4 0:32" once the bomb is planted.
impl std::fmt::Display for Clock {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        let (label, left) = match self {
            Clock::Round(left) => ("", left),
            Clock::Bomb(left) => ("C4 ", left),
        };
        let left = left.floor() as i32;
        write!(f, "{label}{}:{:02}", left / 60, left % 60)
    }
}

impl Replay {
    /// The round clock at `tick`: counting down from the round time, then
    /// from the bomb timer once the bomb is planted.
    pub fn clock_at(&self, tick: f64) -> Clock {
        let planted = self.bomb.iter().find(|b| b.action == BombAction::Planted);
        let planted = planted.map(|b| self.seconds_at(f64::from(b.tick)) as f32);
        self.timers.clock(self.seconds_at(tick) as f32, planted)
    }

    /// The tick `seconds` into the round.
    pub fn tick_at(&self, seconds: f32) -> i32 {
        (self.live_tick + (seconds * self.tickrate).round() as i32).clamp(self.first_tick, self.last_tick)
    }

    /// Seconds into the round at `tick` (negative during freeze time).
    pub fn seconds_at(&self, tick: f64) -> f64 {
        (tick - f64::from(self.live_tick)) / f64::from(self.tickrate)
    }

    pub fn player_index(&self, steamid: u64) -> Option<u8> {
        self.players.iter().position(|p| p.steamid == steamid).map(|i| i as u8)
    }

    /// Every living player at `tick`, between the two nearest frames.
    pub fn states_at(&self, tick: f64) -> Vec<State> {
        let i = self.frames.partition_point(|f| f64::from(f.tick) <= tick);
        let Some(before) = i.checked_sub(1).map(|i| &self.frames[i]) else {
            return self.frames.first().map(|f| f.states.clone()).unwrap_or_default();
        };
        let Some(after) = self.frames.get(i) else {
            return before.states.clone();
        };
        let t = ((tick - f64::from(before.tick)) / f64::from(after.tick - before.tick).max(1.0)) as f32;
        before
            .states
            .iter()
            .map(|a| match after.states.iter().find(|b| b.player == a.player) {
                Some(b) => State {
                    x: lerp(a.x, b.x, t),
                    y: lerp(a.y, b.y, t),
                    z: lerp(a.z, b.z, t),
                    yaw: a.yaw + wrap_degrees(b.yaw - a.yaw) * t,
                    ..*a
                },
                None => *a,
            })
            .collect()
    }
}

/// Where a grenade is at `tick`, or `None` when it isn't in the air.
pub fn grenade_at(g: &Grenade, tick: f64) -> Option<(f32, f32, f32)> {
    let (first, last) = (g.path.first()?, g.path.last()?);
    if tick < f64::from(first.0) || tick > f64::from(last.0) {
        return None;
    }
    let i = g.path.partition_point(|p| f64::from(p.0) <= tick).max(1);
    let (a, b) = (g.path[i - 1], *g.path.get(i).unwrap_or(&g.path[i - 1]));
    let t = if b.0 > a.0 { ((tick - f64::from(a.0)) / f64::from(b.0 - a.0)) as f32 } else { 0.0 };
    Some((lerp(a.1, b.1, t), lerp(a.2, b.2, t), lerp(a.3, b.3, t)))
}

fn lerp(a: f32, b: f32, t: f32) -> f32 {
    a + (b - a) * t
}

use crate::engagements::wrap_degrees;

fn side(name: Option<&str>) -> Option<Side> {
    match name? {
        "terrorist" => Some(Side::T),
        "counter-terrorist" => Some(Side::Ct),
        _ => None,
    }
}

/// Round `number`, from 1, not counting a knife round.
fn numbered(rounds: &[Round], number: i32) -> Option<&Round> {
    rounds.iter().filter(|r| !r.is_knife_round).nth(usize::try_from(number).ok()?.checked_sub(1)?)
}

/// The ticks of round `number` (from 1, not counting a knife round) to show:
/// from freeze time ending until a few seconds after the round is decided.
pub(crate) fn window(rounds: &[Round], number: i32, tickrate: f32) -> Option<(i32, i32)> {
    let r = numbered(rounds, number)?;
    let live = timeline::live_tick(r);
    let after = (AFTER_END_SECONDS * tickrate) as i32;
    // The match ends with its last round, which has no such end of its own; the demo goes on a little.
    let official = r.official_end_tick.filter(|&t| t > r.end_tick);
    let last = official.map_or(r.end_tick + after, |t| t.min(r.end_tick + after)).max(live);
    Some((live, last))
}

/// Read round `round` of the demo at `path`.
pub fn load(path: &Path, round: i32) -> Result<Replay> {
    Demo::open(path)?.round(round)
}

/// A player at one tick, alive or not. `state.player` indexes
/// [`Positions::players`].
struct Row {
    tick: i32,
    state: State,
}

/// Player states every [`TICK_STEP`] ticks, in tick order.
#[derive(Default)]
struct Positions {
    /// Every player there was, once for each name and side they had.
    players: Vec<Player>,
    rows: Vec<Row>,
}

impl Positions {
    /// The index of a player in `players`, adding them if they are new.
    fn player(&mut self, steamid: u64, name: &str, side: Side) -> u8 {
        let known = self.players.iter().position(|p| p.steamid == steamid && p.side == side && p.name == name);
        known.unwrap_or_else(|| {
            self.players.push(Player { steamid, name: name.to_string(), side });
            self.players.len() - 1
        }) as u8
    }

    /// Put the parts of a demo, in tick order, back together, without the
    /// rows outside the `windows`, given by first and last tick.
    fn join(parts: Vec<Positions>, windows: &[(i32, i32)]) -> Positions {
        let mut all = Positions::default();
        for part in parts {
            let players: Vec<u8> = part.players.iter().map(|p| all.player(p.steamid, &p.name, p.side)).collect();
            let shown = |r: &Row| windows.iter().any(|&(first, last)| r.tick >= first && r.tick <= last);
            all.rows.extend(part.rows.into_iter().filter(shown).map(|mut r| {
                r.state.player = players[usize::from(r.state.player)];
                r
            }));
        }
        all.rows.shrink_to_fit();
        all
    }

    /// Recordings that say nobody moves get the speeds from the positions.
    fn with_speeds(mut self, tickrate: f32) -> Positions {
        if self.rows.iter().any(|r| r.state.gear.velocity != [0.0; 2]) {
            return self;
        }
        let mut of: HashMap<u64, Vec<usize>> = HashMap::new();
        for (i, row) in self.rows.iter().enumerate().filter(|(_, r)| r.state.health > 0) {
            of.entry(self.players[usize::from(row.state.player)].steamid).or_default().push(i);
        }
        for rows in of.values() {
            let spot = |&i: &usize| (self.rows[i].tick, [self.rows[i].state.x, self.rows[i].state.y].map(f64::from));
            let spots: Vec<_> = rows.iter().map(spot).collect();
            for (&i, speed) in rows.iter().zip(speed::from_positions(&spots, tickrate.into())) {
                self.rows[i].state.gear.velocity = speed.map(|v| v as f32);
            }
        }
        self
    }

    /// The rows from tick `first` to `last`.
    fn between(&self, first: i32, last: i32) -> &[Row] {
        let from = self.rows.partition_point(|r| r.tick < first);
        let to = self.rows.partition_point(|r| r.tick <= last);
        &self.rows[from..to]
    }
}

/// Takes the parser's rows as they are read, without keeping them whole.
impl Extend<PlayerState> for Positions {
    fn extend<T: IntoIterator<Item = PlayerState>>(&mut self, rows: T) {
        for s in rows {
            let (Some(steamid), Some(side), Some(x), Some(y), Some(z)) = (s.steamid, side(s.side), s.x, s.y, s.z) else {
                continue;
            };
            let player = self.player(steamid, s.name.as_deref().unwrap_or_default(), side);
            let gear = Gear::of(&s);
            let state = State { player, x, y, z, yaw: s.yaw, health: s.health, blinded: s.is_blinded, weapon: s.active_weapon, gear };
            self.rows.push(Row { tick: s.tick, state });
        }
    }
}

/// A demo opened for replays: everything its rounds need is read once, so
/// [`Demo::round`] only picks out what is that round's.
pub struct Demo {
    parser: Parser,
    map: String,
    tickrate: f32,
    rounds: Vec<Round>,
    timers: Timers,
    events: EventDatasets,
    thrown: Thrown,
    positions: Positions,
}

impl Demo {
    pub fn open(path: &Path) -> Result<Demo> {
        let parser = Parser::from_file(path).with_context(|| format!("opening demo {}", path.display()))?;
        parser.verify().context("not a CS2 demo")?;
        let map = parser.file_header().context("reading demo header")?.map_name.unwrap_or_default();
        let tickrate = parser.tickrate();
        let (rounds, convars, events, thrown, positions) = std::thread::scope(|scope| {
            let rounds = scope.spawn(|| timeline::rounds(&parser));
            let convars = scope.spawn(|| parser.convars());
            let events = scope.spawn(|| {
                let selection = EventDatasetSelection { kills: true, shots: true, bomb: true, damages: true, blinds: true, ..Default::default() };
                let mut events = parser.event_datasets_selected(selection)?;
                crate::named::fill(&parser, &mut events)?;
                anyhow::Ok(events)
            });
            // The whole demo's: the parser takes nearly as long for one round's.
            let positions =
                scope.spawn(|| parser.snapshots_query_chunks(Some(TICK_STEP), &Default::default(), 0, i32::MAX));
            let thrown = grenades::read(&parser);
            let join = |name: &str| anyhow::anyhow!("reading {name} panicked");
            anyhow::Ok((
                rounds.join().map_err(|_| join("rounds"))?.context("reading rounds")?,
                convars.join().map_err(|_| join("the server settings"))?.context("reading the server settings")?,
                events.join().map_err(|_| join("events"))?.context("reading events")?,
                thrown.context("reading grenades")?,
                positions.join().map_err(|_| join("positions"))?.context("reading positions")?,
            ))
        })?;
        let windows: Vec<(i32, i32)> = (1..).map_while(|round| window(&rounds, round, tickrate)).collect();
        let positions = Positions::join(positions, &windows).with_speeds(tickrate);
        Ok(Demo { parser, map, tickrate, rounds, timers: Timers::of(&convars), events, thrown, positions })
    }

    pub fn parser(&self) -> &Parser {
        &self.parser
    }

    /// The whole match's kills, shots, bomb actions, damage and blinds.
    pub fn events(&self) -> &EventDatasets {
        &self.events
    }

    /// The first and last tick [`Demo::round`] shows of round `round`.
    pub fn window(&self, round: i32) -> Option<(i32, i32)> {
        window(&self.rounds, round, self.tickrate)
    }

    /// The map's name, as in `de_inferno`.
    pub fn map(&self) -> &str {
        &self.map
    }

    /// How many rounds there are to read, not counting a knife round.
    pub fn rounds(&self) -> usize {
        self.rounds.iter().filter(|r| !r.is_knife_round).count()
    }

    /// How many rounds of the match were over before the recording began.
    pub fn missed_rounds(&self) -> i32 {
        self.rounds.first().map_or(0, |r| r.round_num - 1)
    }

    /// What the game's own scoreboard says at a tick: the T side's rounds and
    /// the CTs'.
    pub fn score_at(&self, tick: i32) -> Result<(usize, usize)> {
        const TEAM: &str = "CCSTeam";
        let mut score = (0, 0);
        self.parser.run_to_end_filtered(&std::collections::HashSet::from([TEAM]), |ctx| {
            if ctx.tick() > tick {
                return;
            }
            let of = |name: &str| ctx.serializers().get(TEAM).and_then(|s| s.resolve_field_key(name));
            let (team, won) = (of("m_iTeamNum"), of("m_iScore"));
            for (_, e) in ctx.entities().iter().filter(|(_, e)| e.class_name.as_ref() == TEAM) {
                let won = usize::try_from(e.get_i64(won)).unwrap_or(0);
                match e.get_i64(team) {
                    2 => score.0 = won,
                    3 => score.1 = won,
                    _ => {}
                }
            }
        })?;
        Ok(score)
    }

    /// Round `round`, from 1, not counting a knife round.
    pub fn round(&self, round: i32) -> Result<Replay> {
        let Demo { map, tickrate, rounds, timers, events, thrown, positions, .. } = self;
        let tickrate = *tickrate;
        let (Some((first_tick, last_tick)), Some(played)) = (window(rounds, round, tickrate), numbered(rounds, round)) else {
            bail!("the demo has no round {round}");
        };
        let in_window = |tick: i32| tick >= first_tick && tick <= last_tick;

        let mut players: Vec<Player> = Vec::new();
        let mut index: HashMap<u64, u8> = HashMap::new();
        let mut frames: Vec<Frame> = Vec::new();
        for Row { tick, state } in positions.between(first_tick, last_tick) {
            // A player goes by the name and side they start the round with.
            let who = &positions.players[usize::from(state.player)];
            let player = *index.entry(who.steamid).or_insert_with(|| {
                players.push(who.clone());
                (players.len() - 1) as u8
            });
            // Who joins during a round has their health already, but no body: they stand at the map's origin.
            if state.health <= 0 || [state.x, state.y, state.z] == [0.0; 3] {
                continue;
            }
            if frames.last().is_none_or(|f| f.tick != *tick) {
                frames.push(Frame { tick: *tick, states: Vec::with_capacity(10) });
            }
            frames.last_mut().expect("pushed above").states.push(State { player, ..*state });
        }
        if frames.is_empty() {
            bail!("no player positions in round {round}");
        }
        let player = |steamid: Option<u64>| steamid.and_then(|s| index.get(&s).copied());

        let shots = events
            .shots
            .iter()
            .filter(|s| in_window(s.tick))
            .filter_map(|s| Some(Shot { tick: s.tick, player: player(s.steamid)? }))
            .collect();
        let kills = events
            .kills
            .iter()
            .filter(|k| in_window(k.tick))
            .filter_map(|k| {
                Some(Kill {
                    tick: k.tick,
                    killer: player(k.attacker_steamid),
                    victim: player(k.victim_steamid)?,
                    weapon: k.weapon.clone(),
                    headshot: k.headshot,
                    x: k.victim_x?,
                    y: k.victim_y?,
                    z: k.victim_z?,
                })
            })
            .collect();
        let bomb = events
            .bomb
            .iter()
            .filter(|b| in_window(b.tick))
            .filter_map(|b| {
                let action = match b.event.as_str() {
                    "finish_plant" => BombAction::Planted,
                    "defuse" => BombAction::Defused,
                    _ => return None,
                };
                Some(Bomb { tick: b.tick, action, x: b.x?, y: b.y?, z: b.z.unwrap_or_default() })
            })
            .collect();

        let shown = |start: i32, end: i32| end >= first_tick && start <= last_tick;
        let mut grenades: Vec<Grenade> = thrown
            .flights
            .iter()
            .filter(|f| shown(f.start, f.end))
            .filter_map(|f| match f.kind {
                grenades::Kind::Grenade(kind) => Some(Grenade { kind, thrower: player(f.thrower.steamid), path: f.path.clone() }),
                grenades::Kind::Fire => None,
            })
            .collect();
        for g in &mut grenades {
            // A grenade lying still is drawn as the smoke or fire it became, not as itself.
            while g.path.len() > 2 && g.path[g.path.len() - 2].1 == g.path[g.path.len() - 1].1
                && g.path[g.path.len() - 2].2 == g.path[g.path.len() - 1].2
            {
                g.path.pop();
            }
        }
        grenades.sort_by_key(|g| g.path.first().map_or(0, |p| p.0));
        let areas = |all: &[Area]| all.iter().filter(|a| shown(a.start, a.end)).cloned().collect();
        let (smokes, fires) = (areas(&thrown.smokes), areas(&thrown.fires));

        Ok(Replay {
            map: map.clone(),
            tickrate,
            round,
            live_tick: first_tick,
            timers: *timers,
            first_tick,
            last_tick,
            end_tick: played.end_tick,
            winner: side(Some(&played.winner_side)),
            players,
            frames,
            shots,
            kills,
            grenades,
            smokes,
            fires,
            bomb,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_recording_without_speeds_gets_them_from_the_positions() {
        let read = |recorded: f32| {
            let gear = Gear { velocity: [recorded, 0.0], ..Default::default() };
            let mut all = Positions::default();
            let player = all.player(7, "a", Side::T);
            all.rows = (0..4).map(|i| Row { tick: i * 2, state: State { gear, ..state(player, i as f32 * 4.0, 0.0) } }).collect();
            all.with_speeds(64.0).rows.iter().map(|r| r.state.gear.velocity[0]).collect::<Vec<_>>()
        };
        assert_eq!(read(0.0), [128.0; 4]);
        assert_eq!(read(5.0), [5.0; 4]);
    }

    fn state(player: u8, x: f32, yaw: f32) -> State {
        State { player, x, y: 0.0, z: 0.0, yaw, health: 100, blinded: false, weapon: None, gear: Gear::default() }
    }

    #[test]
    fn positions_are_put_back_together_and_cut_to_the_rounds() {
        let row = |tick: i32, steamid: u64, name: &str, side: &'static str| PlayerState {
            tick,
            steamid: Some(steamid),
            name: Some(name.into()),
            side: Some(side),
            x: Some(0.0),
            y: Some(0.0),
            z: Some(0.0),
            ..Default::default()
        };
        let part = |rows: Vec<PlayerState>| {
            let mut part = Positions::default();
            part.extend(rows);
            part
        };
        let (t, ct) = ("terrorist", "counter-terrorist");
        // The second part comes across the players in another order, and one has a new name.
        let parts = vec![
            part(vec![row(2, 1, "a", t), row(2, 2, "b", ct), row(4, 1, "a", t), row(6, 9, "watching", "spectator")]),
            part(vec![row(8, 2, "b", ct), row(8, 1, "new", t), row(10, 2, "b", t), row(12, 2, "b", t)]),
        ];
        let all = Positions::join(parts, &[(4, 8), (12, 20)]);
        let seen = |first, last| -> Vec<(i32, u64, &str, Side)> {
            let who = |r: &Row| &all.players[usize::from(r.state.player)];
            all.between(first, last).iter().map(|r| (r.tick, who(r).steamid, who(r).name.as_str(), who(r).side)).collect()
        };
        assert_eq!(seen(4, 8), [(4, 1, "a", Side::T), (8, 2, "b", Side::Ct), (8, 1, "new", Side::T)]);
        assert_eq!(seen(9, 20), [(12, 2, "b", Side::T)], "tick 10 is in no round");
    }

    fn replay(frames: Vec<Frame>) -> Replay {
        Replay {
            map: "de_test".into(),
            tickrate: 64.0,
            round: 1,
            live_tick: 100,
            timers: Timers::default(),
            first_tick: 100,
            last_tick: 200,
            end_tick: 180,
            winner: None,
            players: vec![],
            frames,
            shots: vec![],
            kills: vec![],
            grenades: vec![],
            smokes: vec![],
            fires: vec![],
            bomb: vec![],
        }
    }

    #[test]
    fn positions_and_views_are_blended_between_frames() {
        let r = replay(vec![
            Frame { tick: 100, states: vec![state(0, 0.0, 170.0), state(1, 5.0, 0.0)] },
            Frame { tick: 104, states: vec![state(0, 100.0, -170.0)] },
        ]);
        let s = r.states_at(102.0);
        assert_eq!(s.len(), 2);
        assert_eq!(s[0].x, 50.0);
        // Turning through 180°, not back through 0°.
        assert!((wrap_degrees(s[0].yaw) - 180.0).abs() < 0.01 || (wrap_degrees(s[0].yaw) + 180.0).abs() < 0.01);
        // Gone in the next frame (died): stays where it was.
        assert_eq!(s[1].x, 5.0);
        assert_eq!(r.states_at(500.0)[0].x, 100.0);
        assert_eq!(r.states_at(0.0).len(), 2);
    }

    #[test]
    fn a_time_into_the_round_reads_as_the_game_shows_it() {
        let at = |seconds, planted| Timers::default().clock(seconds, planted).to_string();
        assert_eq!(at(0.0, None), "1:55");
        assert_eq!(at(23.0, None), "1:32");
        assert_eq!(at(23.0, Some(60.0)), "1:32", "the bomb goes down later");
        assert_eq!(at(68.0, Some(60.0)), "C4 0:32");
        assert_eq!(at(130.0, None), "0:00", "the round was over");
    }

    #[test]
    fn the_timers_are_the_ones_the_server_set() {
        let convars = |pairs: &[(&str, &str)]| pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect::<Vec<_>>();
        assert_eq!(Timers::of(&[]), Timers::default());
        // Wingman: a minute and a half. The last value counts.
        let wingman = Timers::of(&convars(&[("mp_roundtime_defuse", "1.92"), ("mp_roundtime_defuse", "1.5"), ("mp_c4timer", "40")]));
        assert_eq!(wingman, Timers { round_seconds: 90.0, bomb_seconds: 40.0 });
        assert_eq!(wingman.clock(23.0, None).to_string(), "1:07");
    }

    #[test]
    fn the_clock_counts_down_the_round_then_the_bomb() {
        let mut r = replay(vec![]);
        r.bomb.push(Bomb { tick: 100 + 64 * 60, action: BombAction::Planted, x: 0.0, y: 0.0, z: 0.0 });
        assert_eq!(r.clock_at(100.0), Clock::Round(115.2));
        assert_eq!(r.clock_at(100.0 + 64.0 * 30.0), Clock::Round(85.2));
        assert_eq!(r.clock_at(100.0 + 64.0 * 70.0), Clock::Bomb(30.0));
        assert_eq!(r.clock_at(100.0 + 64.0 * 200.0), Clock::Bomb(0.0));
    }

    #[test]
    fn grenades_are_only_shown_in_flight() {
        let g = Grenade { kind: GrenadeKind::Flash, thrower: None, path: vec![(10, 0.0, 0.0, 0.0), (20, 10.0, 0.0, 0.0)] };
        assert_eq!(grenade_at(&g, 15.0), Some((5.0, 0.0, 0.0)));
        assert_eq!(grenade_at(&g, 9.0), None);
        assert_eq!(grenade_at(&g, 21.0), None);
    }

    #[test]
    fn round_numbers_skip_the_knife_round() {
        let round = |n: i32, knife: bool, live: i32| Round {
            round_num: n,
            start_tick: Some(live - 100),
            freeze_end_tick: Some(live),
            end_tick: live + 1000,
            official_end_tick: Some(live + 1500),
            is_knife_round: knife,
            ..Default::default()
        };
        let rounds = [round(1, true, 1000), round(2, false, 5000), round(3, false, 9000)];
        assert_eq!(window(&rounds, 1, 64.0), Some((5000, 6192)));
        assert_eq!(window(&rounds, 2, 64.0).map(|w| w.0), Some(9000));
        assert_eq!(window(&rounds, 3, 64.0), None);
        assert_eq!(window(&rounds, 0, 64.0), None);
        let last = Round { official_end_tick: None, ..round(1, false, 5000) };
        assert_eq!(window(&[last], 1, 64.0), Some((5000, 6192)), "the last round of a match is shown to its end too");
    }
}
