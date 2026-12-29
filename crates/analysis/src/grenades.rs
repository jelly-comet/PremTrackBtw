//! Every thrown grenade's flight, and the smokes and fires they became, for
//! replays. [`Parser::projectiles`] finds the same in one long pass over the
//! demo; this splits the demo over the cores.

use std::collections::{HashMap, HashSet};

use anyhow::Result;
use awpy::{Context, Entity, GameEvent, Parser, PropertyFilter};

use crate::engagements::{CONTROLLER, Origin, PAWN, event_value};
use crate::replay::{Area, GrenadeKind, Side};

const SMOKE: &str = "CSmokeGrenadeProjectile";
/// A fire on the ground.
const FIRE: &str = "CInferno";

/// What is followed through the demo.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Grenade(GrenadeKind),
    Fire,
}

const CLASSES: [(&str, Kind); 6] = [
    (SMOKE, Kind::Grenade(GrenadeKind::Smoke)),
    ("CHEGrenadeProjectile", Kind::Grenade(GrenadeKind::He)),
    ("CFlashbangProjectile", Kind::Grenade(GrenadeKind::Flash)),
    ("CMolotovProjectile", Kind::Grenade(GrenadeKind::Fire)),
    ("CDecoyProjectile", Kind::Grenade(GrenadeKind::Decoy)),
    (FIRE, Kind::Fire),
];

const TEAM: &str = "m_iTeamNum";
/// Handles of a player's controller. A dead player can lose the first.
pub(crate) const CONTROLLERS: [&str; 2] = ["m_hController", "m_hOriginalController"];
pub(crate) const STEAMID: &str = "m_steamID";
/// Handles of the player who threw a grenade or fire.
pub(crate) const THROWERS: [&str; 2] = ["m_hThrower", "m_hOwnerEntity"];

/// The slot of the player with this pawn, and their account: bots have none.
pub(crate) fn owner(ctx: &Context, pawn: &Entity, controllers: &[Option<u64>; 2], steamid: Option<u64>) -> Option<(i32, Option<u64>)> {
    let controller = controllers.iter().find_map(|k| ctx.entities().get_by_handle(pawn.get_handle(*k)?))?;
    Some((controller.index - 1, controller.get_u64(steamid).filter(|id| *id != 0)))
}

/// The pawn of who threw something, by the first of its handles that leads to one.
pub(crate) fn thrower<'a>(ctx: &'a Context, thrown: &Entity, handles: &[Option<u64>; 2]) -> Option<&'a Entity> {
    handles.iter().filter_map(|k| ctx.entities().get_by_handle(thrown.get_handle(*k)?)).find(|p| p.class_name.as_ref() == PAWN)
}

/// Who threw something, and for which side.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub(crate) struct Thrower {
    pub steamid: Option<u64>,
    pub side: Option<Side>,
}

/// A grenade or fire for as long as it is there without a gap.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Flight {
    pub kind: Kind,
    /// The game's entity: its place in the list of them, which is used
    /// again, and the number that tells its users apart.
    entity: (i32, u32),
    pub thrower: Thrower,
    pub start: i32,
    pub end: i32,
    /// `(tick, x, y, z)` whenever it moved, in tick order.
    pub path: Vec<(i32, f32, f32, f32)>,
}

/// The flights in one part of the demo, and its first and last tick.
#[derive(Default)]
struct Part {
    ticks: Option<(i32, i32)>,
    flights: Vec<Flight>,
}

/// Everything thrown in a demo.
pub(crate) struct Thrown {
    /// Grenades and fires, in the order they appeared.
    pub flights: Vec<Flight>,
    pub smokes: Vec<Area>,
    pub fires: Vec<Area>,
}

/// Read everything thrown in the demo.
pub(crate) fn read(parser: &Parser) -> Result<Thrown> {
    let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
    let mut fields = vec![(PAWN, [owned(&[TEAM]), owned(&CONTROLLERS)].concat()), (CONTROLLER, owned(&[STEAMID]))];
    fields.extend(CLASSES.iter().map(|(class, _)| (*class, [Origin::fields().to_vec(), owned(&THROWERS)].concat())));
    // There is none for a demo whose fields change along the way, which is read in one go.
    let fields = parser.tick_property_filter(fields)?;
    let (parts, events) = std::thread::scope(|scope| {
        let events = scope.spawn(|| parser.events_shared());
        let parts = parser.map_segments(fields.is_some(), |segment| part(parser, fields.as_ref().zip(segment)));
        (parts, events.join().map_err(|_| anyhow::anyhow!("reading the events panicked")))
    });
    let (flights, events) = (join(parts?), events??);
    let smokes = areas(&flights, &events, Kind::Grenade(GrenadeKind::Smoke), "smokegrenade_detonate", "smokegrenade_expired");
    let fires = areas(&flights, &events, Kind::Fire, "inferno_startburn", "inferno_expire");
    Ok(Thrown { flights, smokes, fires })
}

/// Where the fields of players are.
struct PlayerKeys {
    team: Option<u64>,
    controllers: [Option<u64>; 2],
    steamid: Option<u64>,
}

impl PlayerKeys {
    fn resolve(ctx: &Context) -> Self {
        let key = |class: &str, name: &str| ctx.serializers().get(class).and_then(|s| s.resolve_field_key(name));
        Self {
            team: key(PAWN, TEAM),
            controllers: CONTROLLERS.map(|name| key(PAWN, name)),
            steamid: key(CONTROLLER, STEAMID),
        }
    }

    /// The player that one of the `handles` of `thrown` leads to.
    fn thrower(&self, ctx: &Context, thrown: &Entity, handles: [Option<u64>; 2]) -> Thrower {
        let follow = |from: &Entity, keys: [Option<u64>; 2], class: &str| {
            let handles = keys.into_iter().filter_map(|key| from.get_handle(key));
            handles.filter_map(|handle| ctx.entities().get_by_handle(handle)).find(|e| e.class_name.as_ref() == class)
        };
        let Some(pawn) = follow(thrown, handles, PAWN) else { return Thrower::default() };
        let side = match pawn.get_i64(self.team) {
            2 => Some(Side::T),
            3 => Some(Side::Ct),
            _ => None,
        };
        Thrower { steamid: follow(pawn, self.controllers, CONTROLLER).and_then(|c| c.get_u64(self.steamid)), side }
    }
}

/// What a class of entities is, and where its fields are.
struct ClassKeys {
    kind: Kind,
    origin: Origin,
    thrower: [Option<u64>; 2],
}

impl ClassKeys {
    /// For the class of `e`, if it is one of [`CLASSES`].
    fn resolve(ctx: &Context, e: &Entity) -> Option<Self> {
        let (_, kind) = CLASSES.iter().find(|(class, _)| *class == e.class_name.as_ref())?;
        let fields = ctx.serializers().get(&e.class_name)?;
        let thrower = THROWERS.map(|name| fields.resolve_field_key(name));
        Some(Self { kind: *kind, origin: Origin::resolve(fields), thrower })
    }
}

/// Read one part of the demo, by the fields to read, where it starts and its
/// last tick, or all of it.
fn part(parser: &Parser, segment: Option<(&PropertyFilter, (Option<usize>, i32))>) -> awpy::Result<Part> {
    let classes: HashSet<&str> = CLASSES.iter().map(|(class, _)| *class).chain([PAWN, CONTROLLER]).collect();
    let mut out = Part::default();
    let mut players: Option<PlayerKeys> = None;
    let mut keys: HashMap<i32, Option<ClassKeys>> = HashMap::new();
    // Where in `out` the last flight of each entity is.
    let mut latest: HashMap<(i32, u32), usize> = HashMap::new();
    let on_tick = |ctx: &Context| {
        let tick = ctx.tick();
        let (first, previous) = out.ticks.unwrap_or((tick, tick));
        out.ticks = Some((first, tick));
        let players = players.get_or_insert_with(|| PlayerKeys::resolve(ctx));
        for (_, e) in ctx.entities().iter().filter(|(_, e)| e.active) {
            let Some(keys) = keys.entry(e.class_id).or_insert_with(|| ClassKeys::resolve(ctx, e)) else { continue };
            let Some([x, y, z]) = keys.origin.of(e) else { continue };
            let entity = (e.index, e.serial);
            let flight = match latest.get(&entity) {
                Some(&i) if out.flights[i].end >= previous => &mut out.flights[i],
                _ => {
                    latest.insert(entity, out.flights.len());
                    out.flights.push(Flight {
                        kind: keys.kind,
                        entity,
                        thrower: Thrower::default(),
                        start: tick,
                        end: tick,
                        path: Vec::new(),
                    });
                    out.flights.last_mut().expect("pushed above")
                }
            };
            flight.end = tick;
            if flight.thrower.steamid.is_none() {
                flight.thrower = players.thrower(ctx, e, keys.thrower);
            }
            if flight.path.last().is_none_or(|p| (p.1, p.2, p.3) != (x, y, z)) {
                flight.path.push((tick, x, y, z));
            }
        }
    };
    match segment {
        None => parser.run_to_end_filtered(&classes, on_tick)?,
        // Not `decode_segment`: the demo has the defaults for a class's fields
        // from when it is first seen, and that doesn't know of earlier ones.
        Some((fields, (start, last_tick))) => parser.decode_player_restart(start, last_tick, &classes, fields, on_tick)?,
    }
    Ok(out)
}

/// Put the parts of a demo, in tick order, back together: what was there at
/// the end of one part and at the start of the next is one flight.
fn join(parts: Vec<Part>) -> Vec<Flight> {
    let mut all: Vec<Flight> = Vec::new();
    let mut latest: HashMap<(i32, u32), usize> = HashMap::new();
    let mut previous_end = None;
    for Part { ticks, flights } in parts {
        let Some((first, last)) = ticks else { continue };
        for flight in flights {
            let before = latest.get(&flight.entity).copied();
            match before.filter(|&i| flight.start == first && Some(all[i].end) == previous_end) {
                Some(i) => {
                    let whole = &mut all[i];
                    // A part can start with the tick the one before ended with.
                    for p in flight.path.into_iter().filter(|p| p.0 > whole.end) {
                        if whole.path.last().is_none_or(|q| (q.1, q.2, q.3) != (p.1, p.2, p.3)) {
                            whole.path.push(p);
                        }
                    }
                    whole.end = whole.end.max(flight.end);
                    if whole.thrower.steamid.is_none() {
                        whole.thrower = flight.thrower;
                    }
                }
                None => {
                    latest.insert(flight.entity, all.len());
                    all.push(flight);
                }
            }
        }
        previous_end = Some(last);
    }
    all
}

/// The smokes or fires in `flights`: each from the event `started` to
/// `ended`, or for as long as it was there when that never comes, as when
/// the round is over first.
fn areas(flights: &[Flight], events: &[GameEvent], kind: Kind, started: &str, ended: &str) -> Vec<Area> {
    let mut by_index: HashMap<i32, Vec<&Flight>> = HashMap::new();
    for f in flights.iter().filter(|f| f.kind == kind) {
        by_index.entry(f.entity.0).or_default().push(f);
    }
    // When each smoke or fire started and ended, by its entity's index.
    let mut times: Vec<(i32, i32, Option<i32>)> = Vec::new();
    let mut latest: HashMap<i32, usize> = HashMap::new();
    for e in events {
        let (start, end) = (e.name == started, e.name == ended);
        let Some(index) = (start || end).then(|| event_value::<i32>(e, "entityid")).flatten() else { continue };
        if start {
            latest.insert(index, times.len());
            times.push((index, e.tick, None));
        } else if let Some(i) = latest.remove(&index) {
            times[i].2 = Some(e.tick);
        }
    }
    let area = |(index, start, end): (i32, i32, Option<i32>)| {
        let there = by_index.get(&index)?;
        let flight = there.iter().find(|f| f.end >= start && end.is_none_or(|end| f.start <= end))?;
        let at = flight.path.iter().rev().find(|p| p.0 <= start).or(flight.path.first())?;
        let last_seen = there.iter().filter(|f| f.entity == flight.entity).map(|f| f.end).max()?;
        Some(Area { start, end: end.unwrap_or(last_seen), x: at.1, y: at.2, z: at.3, side: flight.thrower.side })
    };
    times.into_iter().filter_map(area).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const HE: Kind = Kind::Grenade(GrenadeKind::He);

    fn flight(entity: (i32, u32), kind: Kind, ticks: (i32, i32), path: &[(i32, f32)]) -> Flight {
        let thrower = Thrower { steamid: Some(1), side: Some(Side::T) };
        Flight { kind, entity, thrower, start: ticks.0, end: ticks.1, path: path.iter().map(|&(t, x)| (t, x, 0.0, 0.0)).collect() }
    }

    #[test]
    fn a_flight_over_the_end_of_a_part_is_one() {
        let part = |ticks, flights| Part { ticks: Some(ticks), flights };
        let joined = join(vec![
            part((1, 10), vec![flight((5, 1), HE, (8, 10), &[(8, 0.0), (9, 1.0), (10, 2.0)]), flight((6, 1), HE, (2, 7), &[(2, 0.0)])]),
            Part::default(),
            // Starts with the tick the first part ended with; entity 6 is used again.
            part((10, 20), vec![flight((5, 1), HE, (10, 20), &[(10, 2.0), (12, 3.0)]), flight((6, 2), HE, (10, 11), &[(10, 7.0)])]),
            // Starts with the tick after, where the grenade still lies.
            part((21, 30), vec![flight((5, 1), HE, (21, 25), &[(21, 3.0), (24, 4.0)])]),
        ]);
        let expected = [
            flight((5, 1), HE, (8, 25), &[(8, 0.0), (9, 1.0), (10, 2.0), (12, 3.0), (24, 4.0)]),
            flight((6, 1), HE, (2, 7), &[(2, 0.0)]),
            flight((6, 2), HE, (10, 11), &[(10, 7.0)]),
        ];
        assert_eq!(joined, expected);
    }

    #[test]
    fn a_fire_burns_until_it_expires_or_is_gone() {
        let event = |tick: i32, name: &str, index: i32| GameEvent {
            tick,
            name: name.into(),
            msg_type: 0,
            keys: vec![("entityid".into(), index.to_string())],
            payload: Vec::new(),
        };
        let flights = [
            flight((5, 1), Kind::Fire, (100, 600), &[(100, 1.0)]),
            // A grenade with the same index in between is no fire.
            flight((5, 2), HE, (700, 800), &[(700, 9.0)]),
            flight((5, 3), Kind::Fire, (900, 950), &[(900, 2.0)]),
        ];
        let events = [event(100, "inferno_startburn", 5), event(550, "inferno_expire", 5), event(900, "inferno_startburn", 5)];
        let fires = areas(&flights, &events, Kind::Fire, "inferno_startburn", "inferno_expire");
        let found: Vec<(i32, i32, f32)> = fires.iter().map(|a| (a.start, a.end, a.x)).collect();
        assert_eq!(found, [(100, 550, 1.0), (900, 950, 2.0)]);
    }
}
