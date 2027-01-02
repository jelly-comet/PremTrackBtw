//! How every smoke, flash and fire was thrown and where it ended, and the
//! deaths that a smoke could have prevented: what the app needs to work out,
//! with the shapes of the player's own copy of CS2, how a throw that missed
//! would have landed and which one would have helped. A demo alone is enough
//! for this part.
//!
//! [`crate::throws`] reads far more, for research, and takes several times as
//! long: this splits the demo over the cores and keeps only what counts for
//! how a grenade leaves the hand (see [`cs2_throws::release`]).

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use awpy::{Context, Entity, FieldValue, GameEvent, Kill, Parser, PlayerState, PropertyFilter, Round, Serializer};
use cs2_throws::flight::{State, TICK};
use cs2_throws::release::{self, NOTE_KEPT, NOTED, Thrower};
use serde::{Deserialize, Serialize};

use crate::engagements::{CONTROLLER, Origin, PAWN, event_value};
use crate::grenades::{self, CONTROLLERS, STEAMID, THROWERS};
use crate::inputs::{Seat, button};
use crate::speed;
use crate::timeline;
use crate::weapons;

/// Everything about a match's throws that is stored with it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Throws {
    /// In the order they were thrown.
    pub thrown: Vec<Thrown>,
    pub open: Vec<Open>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Smoke,
    Flash,
    /// A molotov or an incendiary.
    Fire,
}

/// How the thrower moved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Stand,
    /// Ducked, at least halfway, and not moving.
    Crouch,
    /// Moving on the ground, up to walking speed.
    Walk,
    Run,
    /// A jump throw from a standstill.
    Jump,
    /// A jump throw on the move.
    RunJump,
    /// From the air, too late after the jump to be a jump throw.
    Air,
}

/// A grenade, the player at the moment that counts for it, and where it ended.
/// For a jump throw that moment is a tenth of a second after the jump.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Thrown {
    #[serde(rename = "by")]
    pub steamid: u64,
    pub kind: Kind,
    /// The timeline's number of the round.
    pub round: i32,
    /// When the grenade left the hand, in the demo's ticks.
    pub tick: i32,
    pub how: How,
    pub feet: [f64; 3],
    /// How high the eye was over the feet.
    pub eye: f64,
    /// Units a second.
    pub speed: [f64; 3],
    /// Where they looked, in degrees. Down is positive.
    pub pitch: f64,
    pub yaw: f64,
    /// 1 for the left button, 0 for the right one, a half for both.
    pub strength: f64,
    /// Where the smoke, flash or fire went off, and how many ticks later.
    pub at: [f64; 3],
    pub ticks: i32,
    /// Whether it hit a player on its way: only read for smokes.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub struck: bool,
}

impl Thrown {
    pub fn thrower(&self) -> Thrower {
        Thrower { feet: self.feet, eye: self.eye, speed: self.speed, pitch: self.pitch, yaw: self.yaw }
    }
}

/// A death in the open: shot by an enemy with nothing in between, after the
/// victim had been at places with a smoke in their hands or pockets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Open {
    /// Which of the timeline's deaths it is.
    pub death: usize,
    pub tick: i32,
    pub victim: u64,
    /// The eyes of the victim and of the killer.
    pub eye: [f32; 3],
    pub killer_eye: [f32; 3],
    /// Where the victim stood or walked with a smoke before it: the tick and
    /// their feet, oldest first.
    pub been: Vec<(i32, [f32; 3])>,
    /// Whether they still had a smoke when they died.
    pub kept: bool,
}

/// How long before a death its victim is looked at, and how often, in seconds.
const BEFORE_SECONDS: i32 = 20;
const EVERY_SECONDS: i32 = 2;
/// Places closer than this are one.
const SAME_PLACE: f32 = 64.0;

/// How many ticks before a grenade is out its thrower is looked at.
const LOOKED_AT: i32 = 192;
/// For how many ticks a player is kept after they had a grenade in their hands.
const AFTER: i32 = 8;
/// A release worked out from what the thrower did that is further than this
/// from the real one, in units and in units a second, isn't kept: something
/// else played a part, such as a bullet that hit them.
const NEAR: f64 = 1.0;
const CLOSE: f64 = 5.0;
/// Slower than this on the ground is standing still.
const STILL: f64 = 1.0;
/// Walking speed with a grenade is 127.
const WALKING: f64 = 135.0;
/// A jump throw from a standstill is slower than this: a key held in the air
/// gives 30.
const STANDING_JUMP: f64 = 35.0;

/// The share of its speed a grenade keeps when it hits a player is 0.3, against
/// 0.4 for glass and 0.45 for walls: see [`cs2_throws::flight::PLAYER_KEPT`].
const STRUCK: std::ops::Range<f64> = 0.22..0.36;
/// Slower than this, in units a tick, it is about to rest.
const ROLLS: f64 = 1.5;
/// How far from a player's box a grenade that hit them is at the end of a tick.
const TOUCHES: f64 = 8.0;

const PROJECTILES: [(&str, Kind); 3] =
    [("CSmokeGrenadeProjectile", Kind::Smoke), ("CFlashbangProjectile", Kind::Flash), ("CMolotovProjectile", Kind::Fire)];
const IN_HAND: [&str; 4] = ["CSmokeGrenade", "CFlashbang", "CMolotovGrenade", "CIncendiaryGrenade"];

const MADE: &str = "m_flCreateTime";
const RELEASED: [&str; 2] = ["m_vInitialPosition", "m_vInitialVelocity"];
const WEAPON: &str = "m_pWeaponServices.m_hActiveWeapon";
/// What a player's numbers are read from, besides where they are.
const NUMBERS: [&str; 6] = [
    "m_vecVelocity.m_vecX",
    "m_vecVelocity.m_vecY",
    "m_vecVelocity.m_vecZ",
    "m_vecViewOffset.m_vecZ",
    "m_pMovementServices.m_flDuckAmount",
    "m_pMovementServices.m_fStashGrenadeParameterWhen",
];
const ANGLES: &str = "m_angEyeAngles";
const LIFE: &str = "m_lifeState";
const FLAGS: &str = "m_fFlags";
const GRENADE: [&str; 3] = ["m_fThrowTime", "m_flThrowStrength", "m_bJumpThrow"];

/// A player at the end of a tick.
#[derive(Debug, Clone, Copy)]
struct Row {
    tick: i32,
    slot: i32,
    steamid: u64,
    at: Thrower,
    duck: f64,
    grounded: bool,
    /// When the game notes where a jump throw starts, by its own clock.
    noted: f64,
    /// The grenade in their hands.
    hand: Option<Hand>,
}

#[derive(Debug, Clone, Copy)]
struct Hand {
    /// When it leaves the hand, by the game's clock: 0 until it is let go of.
    leaves: f64,
    strength: f64,
    jump: bool,
}

/// A grenade on its way.
#[derive(Debug, Clone, Copy)]
struct Flying {
    entity: (i32, u32),
    kind: Kind,
    steamid: Option<u64>,
    start: i32,
    end: i32,
    /// The tick it was made in, by the game's clock.
    made: f64,
    /// How it really left the hand.
    released: Option<State>,
    last: [f64; 3],
    /// How far it went in the last two ticks, the older one first.
    went: [f64; 2],
    struck: bool,
}

#[derive(Default)]
struct Part {
    last: i32,
    rows: Vec<Row>,
    flying: Vec<Flying>,
}

/// What a demo has on its throws, before it is put together.
pub(crate) struct Raw {
    rows: HashMap<u64, Vec<Row>>,
    flying: Vec<Flying>,
}

fn key(fields: Option<&Serializer>, name: &str) -> Option<u64> {
    fields.and_then(|f| f.resolve_field_key(name))
}

struct PawnKeys {
    origin: Origin,
    numbers: [Option<u64>; 6],
    angles: Option<u64>,
    life: Option<u64>,
    flags: Option<u64>,
    weapon: Option<u64>,
    controllers: [Option<u64>; 2],
    steamid: Option<u64>,
}

impl PawnKeys {
    fn resolve(ctx: &Context) -> Self {
        let pawn = ctx.serializers().get(PAWN);
        Self {
            origin: pawn.map(Origin::resolve).unwrap_or_default(),
            numbers: NUMBERS.map(|name| key(pawn, name)),
            angles: key(pawn, ANGLES),
            life: key(pawn, LIFE),
            flags: key(pawn, FLAGS),
            weapon: key(pawn, WEAPON),
            controllers: CONTROLLERS.map(|name| key(pawn, name)),
            steamid: key(ctx.serializers().get(CONTROLLER), STEAMID),
        }
    }

    /// The slot and the account of a pawn's player.
    fn owner(&self, ctx: &Context, pawn: &Entity) -> Option<(i32, u64)> {
        let (slot, account) = grenades::owner(ctx, pawn, &self.controllers, self.steamid)?;
        Some((slot, account?))
    }
}

struct FlyingKeys {
    kind: Kind,
    origin: Origin,
    throwers: [Option<u64>; 2],
    made: Option<u64>,
    released: [Option<u64>; 2],
}

/// Whether a grenade is about where it would hit a player.
fn touches(feet: [f64; 3], at: [f64; 3]) -> bool {
    let [x, y, z] = std::array::from_fn(|i| at[i] - feet[i]);
    x.abs().max(y.abs()) < 16.0 + TOUCHES && (-TOUCHES..72.0 + TOUCHES).contains(&z)
}

fn vector(e: &Entity, key: Option<u64>) -> Option<[f64; 3]> {
    match e.field_value(key)? {
        FieldValue::Vector3(v) => Some(v.map(f64::from)),
        _ => None,
    }
}

/// Reads one part of the demo, by the fields to read, where it starts and its
/// last tick, or all of it.
fn part(parser: &Parser, segment: Option<(&PropertyFilter, (Option<usize>, i32))>) -> awpy::Result<Part> {
    let classes: HashSet<&str> = PROJECTILES.iter().map(|p| p.0).chain(IN_HAND).chain([PAWN, CONTROLLER]).collect();
    let mut out = Part::default();
    let mut first = None;
    let mut pawns: Option<PawnKeys> = None;
    let mut hands: HashMap<i32, Option<[Option<u64>; 3]>> = HashMap::new();
    let mut projectiles: HashMap<i32, Option<FlyingKeys>> = HashMap::new();
    let mut known: HashMap<(i32, u32), usize> = HashMap::new();
    // The last tick each pawn had a grenade in its hands.
    let mut held: HashMap<i32, i32> = HashMap::new();
    let on_tick = |ctx: &Context| {
        let tick = ctx.tick();
        let first = *first.get_or_insert(tick);
        out.last = tick;
        let pawns = pawns.get_or_insert_with(|| PawnKeys::resolve(ctx));
        for (_, e) in ctx.entities().iter().filter(|(_, e)| e.active) {
            if e.class_name.as_ref() == PAWN {
                if e.get_i64(pawns.life) != 0 {
                    continue;
                }
                let weapon = e.get_handle(pawns.weapon).and_then(|h| ctx.entities().get_by_handle(h));
                let hand = weapon.and_then(|w| {
                    let keys = hands.entry(w.class_id).or_insert_with(|| {
                        let fields = ctx.serializers().get(&w.class_name);
                        IN_HAND.contains(&w.class_name.as_ref()).then(|| GRENADE.map(|name| key(fields, name)))
                    });
                    let [leaves, strength, jump] = (*keys)?;
                    Some(Hand { leaves: w.get_f32(leaves).into(), strength: w.get_f32(strength).into(), jump: w.get_bool(jump) })
                });
                if hand.is_some() {
                    held.insert(e.index, tick);
                }
                // A part may start right after a player let go.
                if tick > held.get(&e.index).copied().unwrap_or(first) + AFTER {
                    continue;
                }
                let (Some(feet), Some((slot, steamid))) = (pawns.origin.exact(e), pawns.owner(ctx, e)) else { continue };
                let [vx, vy, vz, eye, duck, noted] = pawns.numbers.map(|k| f64::from(e.get_f32(k)));
                let [pitch, yaw, _] = e.get_qangle(pawns.angles).map(f64::from);
                let at = Thrower { feet, eye, speed: [vx, vy, vz], pitch, yaw };
                let grounded = e.get_i64(pawns.flags) & 1 != 0;
                out.rows.push(Row { tick, slot, steamid, at, duck, grounded, noted, hand });
                continue;
            }
            let keys = projectiles.entry(e.class_id).or_insert_with(|| {
                let (_, kind) = PROJECTILES.iter().find(|(class, _)| *class == e.class_name.as_ref())?;
                let fields = ctx.serializers().get(&e.class_name);
                Some(FlyingKeys {
                    kind: *kind,
                    origin: fields.map(Origin::resolve).unwrap_or_default(),
                    throwers: THROWERS.map(|name| key(fields, name)),
                    made: key(fields, MADE),
                    released: RELEASED.map(|name| key(fields, name)),
                })
            });
            let (Some(keys), entity) = (keys, (e.index, e.serial)) else { continue };
            let Some(at) = keys.origin.exact(e) else { continue };
            let i = *known.entry(entity).or_insert_with(|| {
                let thrower = grenades::thrower(ctx, e, &keys.throwers);
                let released = vector(e, keys.released[0]).zip(vector(e, keys.released[1])).map(|(at, speed)| State { at, speed });
                out.flying.push(Flying {
                    entity,
                    kind: keys.kind,
                    steamid: thrower.and_then(|p| pawns.owner(ctx, p)).map(|o| o.1),
                    start: tick,
                    end: tick,
                    made: e.get_f32(keys.made).into(),
                    released,
                    last: at,
                    went: [0.0; 2],
                    struck: false,
                });
                out.flying.len() - 1
            });
            let f = &mut out.flying[i];
            // The tick in which it hits is part fast, part slow.
            let goes = apart(at, f.last);
            if f.kind == Kind::Smoke && !f.struck && f.went[0] > ROLLS && STRUCK.contains(&(goes / f.went[0])) {
                f.struck = ctx.entities().iter().any(|(_, p)| {
                    let alive = p.active && p.class_name.as_ref() == PAWN && p.get_i64(pawns.life) == 0;
                    alive && pawns.origin.exact(p).is_some_and(|feet| touches(feet, f.last))
                });
            }
            (f.end, f.last, f.went) = (tick, at, [f.went[1], goes]);
        }
    };
    match segment {
        None => parser.run_to_end_filtered(&classes, on_tick)?,
        // Not `decode_segment`: see `crate::grenades`.
        Some((fields, (start, last_tick))) => parser.decode_player_restart(start, last_tick, &classes, fields, on_tick)?,
    }
    Ok(out)
}

/// Reads what the demo has on its throws, splitting it over the cores.
pub(crate) fn read(parser: &Parser) -> Result<Raw> {
    let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let pawn = [Origin::fields().to_vec(), owned(&NUMBERS), owned(&CONTROLLERS), owned(&[ANGLES, LIFE, FLAGS, WEAPON])].concat();
    let mut fields = vec![(PAWN, pawn), (CONTROLLER, owned(&[STEAMID]))];
    fields.extend(PROJECTILES.iter().map(|(class, _)| (*class, [Origin::fields().to_vec(), owned(&THROWERS), owned(&[MADE]), owned(&RELEASED)].concat())));
    fields.extend(IN_HAND.iter().map(|class| (*class, owned(&GRENADE))));
    let fields = parser.tick_property_filter(fields)?;
    let parts = parser.map_segments(fields.is_some(), |segment| part(parser, fields.as_ref().zip(segment)))?;
    Ok(join(parts).with_speeds())
}

impl Raw {
    /// Recordings that say nobody moves get the speeds from the positions.
    fn with_speeds(mut self) -> Raw {
        if self.rows.values().flatten().any(|r| r.at.speed != [0.0; 3]) {
            return self;
        }
        for rows in self.rows.values_mut() {
            let spots: Vec<(i32, [f64; 3])> = rows.iter().map(|r| (r.tick, r.at.feet)).collect();
            for (row, [x, y, z]) in rows.iter_mut().zip(speed::from_positions(&spots, 1.0 / TICK)) {
                // A slope is no fall.
                row.at.speed = [x, y, if row.grounded { 0.0 } else { z }];
            }
        }
        self
    }
}

/// Puts the parts of a demo, in tick order, back together.
fn join(parts: Vec<Part>) -> Raw {
    let mut out = Raw { rows: HashMap::new(), flying: Vec::new() };
    let mut last = i32::MIN;
    for part in parts {
        // A part can start with the tick the one before ended with.
        for row in part.rows.into_iter().filter(|r| r.tick > last) {
            out.rows.entry(row.steamid).or_default().push(row);
        }
        for f in part.flying {
            // Each part names what already flies again.
            match out.flying.iter_mut().rev().find(|o| o.entity == f.entity && f.start <= last + 1 && o.end >= last - 1) {
                Some(o) => (o.end, o.last, o.struck) = (f.end, f.last, o.struck || f.struck),
                None => out.flying.push(f),
            }
        }
        last = last.max(part.last);
    }
    out
}

/// When in a tick, from 0 to 1, which key, and whether it was pressed.
type Change = (f64, u64, bool);

/// The keys a player holds at the start of a tick's command that move them,
/// and how they change in it.
fn keys(seat: Option<&Seat>, tick: i32) -> Option<(u64, Vec<Change>)> {
    let seat = seat?;
    let i = seat.commands.iter().rposition(|c| c.tick == tick)?;
    let mut changes: Vec<_> = seat.steps(&seat.commands[i]).iter().map(|s| (f64::from(s.when).max(0.0), s.button, s.pressed)).collect();
    changes.sort_by(|a, b| a.0.total_cmp(&b.0));
    Some((seat.commands[i.checked_sub(1)?].buttons[0], changes))
}

fn ahead(held: u64) -> [f64; 2] {
    let way = |a: u64, b: u64| f64::from(u8::from(held & a != 0)) - f64::from(u8::from(held & b != 0));
    [way(button::FORWARD, button::BACK), way(button::LEFT, button::RIGHT)]
}

/// The player at the moment that counts for a throw, how they moved, and its
/// strength. `rows` are the player's, up to the grenade's first tick or a
/// little after. `offset` is how far the game's clock is ahead of the demo's
/// ticks.
fn done(rows: &[Row], seat: Option<&Seat>, start: i32, offset: f64) -> Option<(Thrower, How, f64)> {
    let find = |tick: f64| rows.iter().rev().find(|r| f64::from(r.tick) == tick);
    // Both are back at 0 once the grenade is out.
    let recent = || rows.iter().rev().take_while(|r| r.tick >= start - LOOKED_AT);
    let hand = recent().find_map(|r| r.hand.filter(|h| h.leaves > 0.0))?;
    let noted = recent().map(|r| r.noted).find(|n| *n > 0.0);
    // Out in the first tick that begins after its time.
    let tick = (hand.leaves / TICK - offset).floor() + 1.0;
    let row = find(tick)?;
    let strength = release::strength(hand.strength);
    let when = noted.map(|n| n / TICK - offset).filter(|when| *when <= tick && (tick - when) * TICK < NOTE_KEPT);
    if let Some(when) = when.filter(|_| hand.jump) {
        let noted = (when - 0.001).ceil();
        let (before, after) = (find(noted - 1.0)?, find(noted)?);
        let mut thrower = before.at;
        let feet = thrower.feet[2];
        // Without commands, taken as without keys: a throw that isn't is left out later.
        let (mut held, changes) = keys(seat, noted as i32).unwrap_or_default();
        let (mut at, end) = (0.0, when - (noted - 1.0));
        // Where the player doesn't get faster, something is in their way.
        let slides = (0..2).all(|i| (after.at.speed[i] - before.at.speed[i]).abs() < 0.1);
        for (when, button, pressed) in changes.into_iter().filter(|c| c.0 < end).chain([(end, 0, false)]) {
            thrower = thrower.in_the_air((when - at) * TICK, if slides { [0.0; 2] } else { ahead(held) });
            at = when;
            held = if pressed { held | button } else { held & !button };
        }
        // The eye comes up again by half of what the feet do.
        if before.duck == 0.0 && after.duck == 0.0 && after.at.eye > before.at.eye {
            thrower.eye = (before.at.eye + (thrower.feet[2] - feet) / 2.0).min(after.at.eye);
        }
        // From a standstill, if they hardly moved as they left the ground.
        let jumped = when - NOTED / TICK;
        let from = rows.iter().rev().find(|r| f64::from(r.tick) <= jumped).unwrap_or(before);
        let still = fast(&from.at) < STANDING_JUMP && fast(&thrower) < STANDING_JUMP;
        return Some((thrower, if still { How::Jump } else { How::RunJump }, strength));
    }
    let how = match fast(&row.at) {
        _ if row.at.speed[2] != 0.0 => How::Air,
        fast if fast < STILL => if row.duck > 0.5 { How::Crouch } else { How::Stand },
        fast if fast < WALKING => How::Walk,
        _ => How::Run,
    };
    Some((row.at, how, strength))
}

fn fast(t: &Thrower) -> f64 {
    t.speed[0].hypot(t.speed[1])
}

fn apart(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}

/// Shorter to store: `digits` after the point.
fn rounded(v: f64, digits: i32) -> f64 {
    let by = 10f64.powi(digits);
    (v * by).round() / by
}

/// Where and when what a grenade became went off.
fn ended(f: &Flying, events: &[GameEvent]) -> Option<([f64; 3], i32)> {
    let named = |name: &str, from: i32, to: i32| {
        let of = events.partition_point(|e| e.tick < from);
        let name = name.to_string();
        events[of..].iter().take_while(move |e| e.tick <= to).filter(move |e| e.name == name)
    };
    let at = |e: &GameEvent| Some([event_value(e, "x")?, event_value(e, "y")?, event_value(e, "z")?]);
    let own = |name: &str| named(name, f.start, f.end + AFTER).find(|e| event_value(e, "entityid") == Some(f.entity.0)).and_then(|e| Some((at(e)?, e.tick)));
    match f.kind {
        Kind::Smoke => own("smokegrenade_detonate"),
        Kind::Flash => own("flashbang_detonate"),
        // A fire is another entity than the grenade it came from.
        Kind::Fire => named("inferno_startburn", f.end, f.end + AFTER)
            .filter_map(|e| Some((at(e)?, e.tick)))
            .filter(|(at, _)| apart(*at, f.last) < 100.0)
            .min_by(|a, b| apart(a.0, f.last).total_cmp(&apart(b.0, f.last))),
    }
}

/// The throws whose release is understood, by the demo's `events` in tick
/// order and the players' commands. `round` gives the timeline's round of a tick.
pub(crate) fn thrown(raw: &Raw, events: &[GameEvent], seats: &[Seat], round: impl Fn(i32) -> Option<i32>) -> Vec<Thrown> {
    let mut offsets: Vec<i32> = raw.flying.iter().filter(|f| f.made > 0.0).map(|f| (f.made / TICK).round() as i32 - f.start).collect();
    offsets.sort_unstable();
    let Some(&offset) = offsets.get(offsets.len() / 2) else { return Vec::new() };
    let mut out: Vec<Thrown> = raw
        .flying
        .iter()
        .filter_map(|f| {
            let steamid = f.steamid?;
            let rows = raw.rows.get(&steamid)?;
            let rows = &rows[..rows.partition_point(|r| r.tick <= f.start + AFTER)];
            let seat = rows.last().and_then(|r| seats.iter().find(|s| s.slot == r.slot));
            let (thrower, how, strength) = done(rows, seat, f.start, offset.into())?;
            let (mine, real) = (thrower.release(strength), f.released?);
            if apart(mine.at, real.at) > NEAR || apart(mine.speed, real.speed) > CLOSE {
                return None;
            }
            let (at, end) = ended(f, events)?;
            Some(Thrown {
                steamid,
                kind: f.kind,
                round: round(f.start)?,
                tick: f.start,
                how,
                feet: thrower.feet.map(|v| rounded(v, 3)),
                eye: rounded(thrower.eye, 3),
                speed: thrower.speed.map(|v| rounded(v, 2)),
                pitch: rounded(thrower.pitch, 4),
                yaw: rounded(thrower.yaw, 4),
                strength: rounded(strength, 3),
                at: at.map(|v| rounded(v, 2)),
                ticks: end - f.start,
                struck: f.struck,
            })
        })
        .collect();
    out.sort_by_key(|t| (t.tick, t.steamid));
    out
}

/// The ticks [`open`] needs to know the players at.
pub(crate) fn ticks_before(kills: &[Kill], tickrate: f32) -> HashSet<i32> {
    kills.iter().flat_map(|k| before(k.tick, tickrate)).collect()
}

/// From the oldest on.
fn before(death: i32, tickrate: f32) -> impl Iterator<Item = i32> {
    (1..=BEFORE_SECONDS / EVERY_SECONDS).rev().map(move |i| death - (i as f32 * EVERY_SECONDS as f32 * tickrate).round() as i32)
}

/// The deaths a smoke could have prevented, for whoever died: those of the
/// timeline that `rounds` and `kills` give.
pub(crate) fn open(rounds: &[&Round], kills: &[Kill], snapshots: &HashMap<(i32, u64), PlayerState>, tickrate: f32) -> Vec<Open> {
    let point = |s: &PlayerState| Some([s.x?, s.y?, s.z?]);
    let eye = |s: &PlayerState| {
        let [x, y, z] = point(s)?;
        Some([x, y, z + if s.is_crouched { release::DUCKED } else { release::STANDING } as f32])
    };
    let mut out = Vec::new();
    for (death, (k, victim, r)) in timeline::deaths_of(rounds, kills).into_iter().enumerate() {
        let round = rounds[r];
        let Some(killer) = timeline::killer_of(k, victim).filter(|_| k.attacker_side != k.victim_side) else { continue };
        // A grenade or a fire needs no view of who it kills.
        let shot = weapons::kind(&k.weapon) == weapons::Kind::Gun;
        if !shot || k.thrusmoke || k.penetrated > 0 || k.tick > round.end_tick {
            continue;
        }
        let state = |tick: i32, id: u64| snapshots.get(&(tick, id));
        let (Some(me), Some(them)) = (state(k.tick - 1, victim), state(k.tick - 1, killer)) else { continue };
        let (Some(mine), Some(theirs)) = (eye(me), eye(them)) else { continue };
        let mut been: Vec<(i32, [f32; 3])> = Vec::new();
        for tick in before(k.tick, tickrate).filter(|t| *t >= timeline::live_tick(round)) {
            let there = state(tick, victim).filter(|s| s.health > 0 && s.smoke_grenades > 0 && !s.is_jumping && s.velocity_z.unwrap_or(0.0).abs() < 1.0);
            let Some(feet) = there.and_then(point) else { continue };
            let near = |p: &[f32; 3]| (0..3).map(|i| (p[i] - feet[i]).powi(2)).sum::<f32>().sqrt() < SAME_PLACE;
            if !been.iter().any(|(_, p)| near(p)) {
                been.push((tick, feet));
            }
        }
        if !been.is_empty() {
            out.push(Open { death, tick: k.tick, victim, eye: mine, killer_eye: theirs, been, kept: me.smoke_grenades > 0 });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(tick: i32, speed: [f64; 3], duck: f64, leaves: f64) -> Row {
        let at = Thrower { feet: [0.0; 3], eye: 64.0, speed, pitch: 0.0, yaw: 0.0 };
        let hand = Some(Hand { leaves, strength: 1.0, jump: false });
        Row { tick, slot: 0, steamid: 1, at, duck, grounded: speed[2] == 0.0, noted: 0.0, hand }
    }

    #[test]
    fn says_how_the_thrower_moved() {
        let how = |speed, duck| {
            // Let go of at tick 100: out in the one after it.
            let rows: Vec<Row> = (95..=101).map(|tick| row(tick, speed, duck, 100.0 * TICK)).collect();
            done(&rows, None, 101, 0.0).map(|d| d.1)
        };
        assert_eq!(how([0.0; 3], 0.0), Some(How::Stand));
        assert_eq!(how([0.0; 3], 1.0), Some(How::Crouch));
        assert_eq!(how([100.0, 0.0, 0.0], 0.0), Some(How::Walk));
        assert_eq!(how([0.0, 240.0, 0.0], 0.0), Some(How::Run));
        assert_eq!(how([0.0, 240.0, 50.0], 0.0), Some(How::Air));
        assert!(done(&[row(100, [0.0; 3], 0.0, 0.0)], None, 101, 0.0).is_none(), "never let go of");
    }

    #[test]
    fn a_grenade_goes_on_in_the_next_part() {
        let flying = |start, end, struck| Flying {
            entity: (7, 1),
            kind: Kind::Smoke,
            steamid: Some(1),
            start,
            end,
            made: 0.0,
            released: None,
            last: [f64::from(end); 3],
            went: [0.0; 2],
            struck,
        };
        let part = |first, last, f| Part { last, rows: vec![row(first, [0.0; 3], 0.0, 0.0), row(last, [0.0; 3], 0.0, 0.0)], flying: vec![f] };
        let raw = join(vec![part(0, 50, flying(40, 50, true)), part(50, 90, flying(50, 60, false))]);
        assert_eq!(raw.flying.len(), 1);
        let f = raw.flying[0];
        assert_eq!((f.start, f.end, f.last[0], f.struck), (40, 60, 60.0, true));
        assert_eq!(raw.rows[&1].iter().map(|r| r.tick).collect::<Vec<_>>(), [0, 50, 90], "the tick both have counts once");
        // The same number much later is another grenade.
        let raw = join(vec![part(0, 50, flying(10, 20, false)), part(50, 90, flying(70, 80, false))]);
        assert_eq!(raw.flying.len(), 2);
    }

    #[test]
    fn touches_a_player_only_close_to_their_box() {
        assert!(touches([0.0; 3], [20.0, 0.0, 40.0]));
        assert!(!touches([0.0; 3], [40.0, 0.0, 40.0]));
        assert!(!touches([0.0; 3], [0.0, 0.0, 90.0]));
    }

    #[test]
    fn deaths_a_smoke_could_have_prevented() {
        let round = Round { round_num: 1, start_tick: Some(0), freeze_end_tick: Some(1000), end_tick: 9000, ..Default::default() };
        let kill = Kill {
            tick: 3000,
            attacker_steamid: Some(1),
            attacker_side: Some("CT".into()),
            victim_steamid: Some(2),
            victim_side: Some("T".into()),
            weapon: "ak47".into(),
            ..Default::default()
        };
        // Walks along x, with a smoke until tick 2700.
        let state = |tick: i32, id: u64| PlayerState {
            tick,
            steamid: Some(id),
            health: 100,
            x: Some(tick as f32),
            y: Some(0.0),
            z: Some(0.0),
            smoke_grenades: i32::from(tick < 2700),
            ..Default::default()
        };
        let mut snapshots: HashMap<(i32, u64), PlayerState> = ticks_before(std::slice::from_ref(&kill), 64.0).into_iter().map(|t| ((t, 2), state(t, 2))).collect();
        snapshots.extend([1, 2].map(|id| ((2999, id), state(2999, id))));
        let open = |kill: &Kill| open(&[&round], std::slice::from_ref(kill), &snapshots, 64.0);
        let found = open(&kill);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].victim, found[0].kept, found[0].eye[2]), (2, false, 64.0));
        let ticks: Vec<i32> = found[0].been.iter().map(|b| b.0).collect();
        assert!(ticks.iter().all(|t| (1720..2700).contains(t)) && ticks.is_sorted() && ticks.len() == 8, "{ticks:?}");
        assert!(open(&Kill { thrusmoke: true, ..kill.clone() }).is_empty());
        assert!(open(&Kill { penetrated: 1, ..kill.clone() }).is_empty());
        for weapon in ["hegrenade", "inferno", "molotov", "knife_karambit"] {
            assert!(open(&Kill { weapon: weapon.into(), ..kill.clone() }).is_empty(), "{weapon}");
        }
        assert!(open(&Kill { attacker_side: Some("T".into()), ..kill }).is_empty(), "a teammate");
    }
}
