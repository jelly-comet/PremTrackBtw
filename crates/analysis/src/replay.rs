//! One round of a demo, ready to be drawn as a 2D replay: every player's
//! position and view a few times per tick-second, plus the shots, kills,
//! grenades, smokes, fires and bomb events in it.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use awpy::datasets::{EventDatasets, Projectiles};
use awpy::{EventDatasetSelection, Parser, Round};
use serde::{Deserialize, Serialize};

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

fn grenade_kind(name: &str) -> Option<GrenadeKind> {
    Some(match name {
        "flashbang" => GrenadeKind::Flash,
        "smoke" => GrenadeKind::Smoke,
        "he" => GrenadeKind::He,
        "molotov" => GrenadeKind::Fire,
        "decoy" => GrenadeKind::Decoy,
        _ => return None,
    })
}

/// The ticks of round `number` (from 1, not counting a knife round) to show:
/// from freeze time ending until a few seconds after the round is decided.
fn window(rounds: &[Round], number: i32, tickrate: f32) -> Option<(i32, i32)> {
    let r = rounds.iter().filter(|r| !r.is_knife_round).nth(usize::try_from(number).ok()?.checked_sub(1)?)?;
    let live = crate::timeline::live_tick(r);
    let after = (AFTER_END_SECONDS * tickrate) as i32;
    let last = r.official_end_tick.unwrap_or(r.end_tick).min(r.end_tick + after).max(live);
    Some((live, last))
}

/// Read round `round` of the demo at `path`.
pub fn load(path: &Path, round: i32) -> Result<Replay> {
    Demo::open(path)?.round(round)
}

/// A demo opened for replays: what every round needs (the rounds, the
/// server settings, kills, shots, the bomb and grenades) is read once, so
/// [`Demo::round`] only reads that round's positions.
pub struct Demo {
    parser: Parser,
    map: String,
    tickrate: f32,
    rounds: Vec<Round>,
    timers: Timers,
    events: EventDatasets,
    projectiles: Projectiles,
}

impl Demo {
    pub fn open(path: &Path) -> Result<Demo> {
        let parser = Parser::from_file(path).with_context(|| format!("opening demo {}", path.display()))?;
        parser.verify().context("not a CS2 demo")?;
        let map = parser.file_header().context("reading demo header")?.map_name.unwrap_or_default();
        let tickrate = parser.tickrate();
        let (rounds, convars, events, projectiles) = std::thread::scope(|scope| {
            let rounds = scope.spawn(|| parser.rounds());
            let convars = scope.spawn(|| parser.convars());
            let events = scope.spawn(|| {
                let selection = EventDatasetSelection { kills: true, shots: true, bomb: true, ..Default::default() };
                parser.event_datasets_selected(selection)
            });
            let projectiles = parser.projectiles();
            let join = |name: &str| anyhow::anyhow!("reading {name} panicked");
            anyhow::Ok((
                rounds.join().map_err(|_| join("rounds"))?.context("reading rounds")?,
                convars.join().map_err(|_| join("the server settings"))?.context("reading the server settings")?,
                events.join().map_err(|_| join("events"))?.context("reading events")?,
                projectiles.context("reading grenades")?,
            ))
        })?;
        Ok(Demo { parser, map, tickrate, rounds, timers: Timers::of(&convars), events, projectiles })
    }

    pub(crate) fn parser(&self) -> &Parser {
        &self.parser
    }

    /// The map's name, as in `de_inferno`.
    pub fn map(&self) -> &str {
        &self.map
    }

    /// How many rounds there are to read, not counting a knife round.
    pub fn rounds(&self) -> usize {
        self.rounds.iter().filter(|r| !r.is_knife_round).count()
    }

    /// Read round `round`, from 1, not counting a knife round.
    pub fn round(&self, round: i32) -> Result<Replay> {
        let Demo { parser, map, tickrate, rounds, timers, events, projectiles } = self;
        let tickrate = *tickrate;
        let Some((first_tick, last_tick)) = window(rounds, round, tickrate) else {
            bail!("the demo has no round {round}");
        };
        let snapshots = parser
            .snapshots_query(Some(TICK_STEP), &Default::default(), first_tick, last_tick)
            .context("reading positions")?;
        let in_window = |tick: i32| tick >= first_tick && tick <= last_tick;

        let mut players: Vec<Player> = Vec::new();
        let mut index: HashMap<u64, u8> = HashMap::new();
        let mut frames: Vec<Frame> = Vec::new();
        for s in &snapshots {
            let (Some(steamid), Some(side), Some(x), Some(y), Some(z)) = (s.steamid, side(s.side), s.x, s.y, s.z) else {
                continue;
            };
            let player = *index.entry(steamid).or_insert_with(|| {
                players.push(Player { steamid, name: s.name.clone().unwrap_or_default(), side });
                (players.len() - 1) as u8
            });
            if s.health <= 0 {
                continue;
            }
            if frames.last().is_none_or(|f| f.tick != s.tick) {
                frames.push(Frame { tick: s.tick, states: Vec::with_capacity(10) });
            }
            let state = State {
                player,
                x,
                y,
                z,
                yaw: s.yaw,
                health: s.health,
                blinded: s.is_blinded,
                weapon: s.active_weapon,
            };
            frames.last_mut().expect("pushed above").states.push(state);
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
                Some(Bomb { tick: b.tick, action, x: b.x?, y: b.y? })
            })
            .collect();

        // One row per grenade per tick; group them into flights.
        let mut flights: HashMap<(i32, u32, i32), Grenade> = HashMap::new();
        for g in projectiles.grenades.iter().filter(|g| g.end_tick >= first_tick && g.start_tick <= last_tick) {
            let Some(kind) = grenade_kind(&g.grenade_type) else { continue };
            flights
                .entry((g.entity_id, g.entity_serial, g.start_tick))
                .or_insert_with(|| Grenade { kind, thrower: player(g.thrower_steamid), path: Vec::new() })
                .path
                .push((g.tick, g.x, g.y, g.z));
        }
        let mut grenades: Vec<Grenade> = flights.into_values().collect();
        for g in &mut grenades {
            g.path.sort_by_key(|p| p.0);
            // A grenade lying still is drawn as the smoke or fire it became, not as itself.
            while g.path.len() > 2 && g.path[g.path.len() - 2].1 == g.path[g.path.len() - 1].1
                && g.path[g.path.len() - 2].2 == g.path[g.path.len() - 1].2
            {
                g.path.pop();
            }
        }
        grenades.sort_by_key(|g| g.path.first().map_or(0, |p| p.0));
        let area = |start: i32, end: i32, x: f32, y: f32, z: f32, thrower: Option<&str>| Area {
            start,
            end,
            x,
            y,
            z,
            side: side(thrower),
        };
        let smokes = projectiles
            .smokes
            .iter()
            .filter(|s| s.end_tick >= first_tick && s.start_tick <= last_tick)
            .map(|s| area(s.start_tick, s.end_tick, s.x, s.y, s.z, s.thrower_side.as_deref()))
            .collect();
        let fires = projectiles
            .fires
            .iter()
            .filter(|f| f.end_tick >= first_tick && f.start_tick <= last_tick)
            .map(|f| area(f.start_tick, f.end_tick, f.x, f.y, f.z, f.thrower_side.as_deref()))
            .collect();

        Ok(Replay {
            map: map.clone(),
            tickrate,
            round,
            live_tick: first_tick,
            timers: *timers,
            first_tick,
            last_tick,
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

    fn state(player: u8, x: f32, yaw: f32) -> State {
        State { player, x, y: 0.0, z: 0.0, yaw, health: 100, blinded: false, weapon: None }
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
        r.bomb.push(Bomb { tick: 100 + 64 * 60, action: BombAction::Planted, x: 0.0, y: 0.0 });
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
    }
}
