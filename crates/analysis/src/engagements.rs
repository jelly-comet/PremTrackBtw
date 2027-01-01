//! When does each player first get line of sight to each enemy, and where is
//! their crosshair at that moment?
//!
//! Line of sight is a ray cast against the map's collision mesh (from awpy's
//! data releases), from one player's eyes to the other's head, or chest when
//! the head is hidden. Rays through an active smoke are treated as blocked.
//! An enemy counts as seen while they are in line of sight *and* on the
//! observer's screen; a sighting starts when that begins after at least
//! [`REENGAGE_SECONDS`] without it (so turning onto an enemy counts too).

use std::collections::{HashMap, HashSet};
use std::path::Path;

use anyhow::{Context, Result};
use awpy::geometry::VisibilityMesh;
use awpy::{CELL_SIZE, Entity, GameEvent, Parser, Serializer, WORLD_HALF, cell_to_world};
use serde::{Deserialize, Serialize};

use crate::{rank, speed};

pub const PAWN: &str = "CCSPlayerPawn";
pub const CONTROLLER: &str = "CCSPlayerController";
pub(crate) const ORIGIN: &str = "CBodyComponent.m_skeletonInstance.m_vecOrigin";
/// Eye height above the origin, standing and crouched.
const EYE_STANDING: f32 = 64.0;
const EYE_CROUCHED: f32 = 46.0;
/// Chest height as a share of eye height.
const CHEST_SHARE: f32 = 0.7;
/// Sample every this many ticks (2 ticks ≈ 31 ms at 64 tick).
pub const TICK_STEP: i32 = 2;
/// An enemy out of sight for at least this long counts as a new sighting
/// when seen again.
pub const REENGAGE_SECONDS: f32 = 1.0;
/// Half of CS2's default horizontal and vertical field of view at 16:9.
const HALF_FOV_YAW: f32 = 53.0;
const HALF_FOV_PITCH: f32 = 37.0;
/// Smoke clouds as spheres: centre height above the grenade and radius.
const SMOKE_CENTER_HEIGHT: f32 = 60.0;
const SMOKE_RADIUS: f32 = 140.0;

/// The moment an enemy appears on `observer`'s screen in line of sight, with
/// the observer's crosshair error at that tick.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Sighting {
    pub tick: i32,
    /// The last tick the target was still in view, without a gap of
    /// [`REENGAGE_SECONDS`] or more since `tick`.
    #[serde(default)]
    pub until: i32,
    pub observer: u64,
    pub target: u64,
    /// Angle between the observer's view and the target's head, in degrees.
    pub angle: f32,
    /// Vertical part of the error: positive when the crosshair is below the head.
    pub pitch_below: f32,
    /// Horizontal part of the error, in degrees (always positive).
    pub yaw_off: f32,
    pub distance: f32,
}

impl Sighting {
    /// Whether the target is within the observer's field of view.
    pub(crate) fn on_screen(&self) -> bool {
        self.yaw_off <= HALF_FOV_YAW && self.pitch_below.abs() <= HALF_FOV_PITCH
    }
}

/// Compact per-tick state of one player, as needed for line of sight.
#[derive(Debug, Clone, Copy)]
pub struct Pawn {
    pub steamid: u64,
    pub team: i64,
    pub alive: bool,
    pub eye: [f32; 3],
    pub chest: [f32; 3],
    pub pitch: f32,
    pub yaw: f32,
    /// Where they are, as an index into the place names [`frames`] returns.
    pub place: u16,
}

#[derive(Debug, Clone)]
pub struct Frame {
    pub tick: i32,
    pub pawns: Vec<Pawn>,
}

pub fn load_mesh(maps_dir: &Path, map: &str) -> Result<Option<VisibilityMesh>> {
    let path = maps_dir.join(format!("{map}.mesh"));
    if !path.exists() {
        return Ok(None);
    }
    VisibilityMesh::from_file(&path)
        .map(Some)
        .with_context(|| format!("loading map mesh {}", path.display()))
}

/// A coordinate from its cell and the place in it, without the rounding of an `f32`.
fn world(cell: i64, offset: f32) -> f64 {
    cell as f64 * f64::from(CELL_SIZE) - f64::from(WORLD_HALF) + f64::from(offset)
}

/// Where the fields with an entity's position are.
#[derive(Default)]
pub struct Origin {
    cell: [Option<u64>; 3],
    offset: [Option<u64>; 3],
}

impl Origin {
    /// The names of the fields.
    pub(crate) fn fields() -> [String; 6] {
        ["m_cellX", "m_cellY", "m_cellZ", "m_vecX", "m_vecY", "m_vecZ"].map(|axis| format!("{ORIGIN}.{axis}"))
    }

    /// For the class with these `fields`.
    pub fn resolve(fields: &Serializer) -> Self {
        let [cx, cy, cz, x, y, z] = Self::fields().map(|name| fields.resolve_field_key(&name));
        Self { cell: [cx, cy, cz], offset: [x, y, z] }
    }

    /// The position of `e`, if it has one.
    pub fn of(&self, e: &Entity) -> Option<[f32; 3]> {
        if !self.offset[0].is_some_and(|k| e.fields.contains_key(&k)) {
            return None;
        }
        let axis = |i: usize| {
            let cell = i32::try_from(e.get_i64(self.cell[i])).ok()?;
            Some(cell_to_world(cell, e.get_f32(self.offset[i])))
        };
        Some([axis(0)?, axis(1)?, axis(2)?])
    }

    /// The same without the rounding of an `f32`.
    pub(crate) fn exact(&self, e: &Entity) -> Option<[f64; 3]> {
        e.field_value(self.offset[0])?;
        Some([0, 1, 2].map(|i| world(e.get_i64(self.cell[i]), e.get_f32(self.offset[i]))))
    }
}

struct Keys {
    controller: Option<u64>,
    team: Option<u64>,
    health: Option<u64>,
    life_state: Option<u64>,
    angles: Option<u64>,
    ducked: Option<u64>,
    origin: Origin,
    steamid: Option<u64>,
    place: Option<u64>,
    velocity: [Option<u64>; 2],
    flags: Option<u64>,
    duck: Option<u64>,
    slowed: Option<u64>,
    scoped: Option<u64>,
}

impl Keys {
    fn resolve(ctx: &awpy::Context) -> Self {
        let pawn = |name: &str| ctx.serializers().get(PAWN).and_then(|s| s.resolve_field_key(name));
        let ctrl = |name: &str| {
            ctx.serializers().get(CONTROLLER).and_then(|s| s.resolve_field_key(name))
        };
        Self {
            controller: pawn("m_hController"),
            team: pawn("m_iTeamNum"),
            health: pawn("m_iHealth"),
            life_state: pawn("m_lifeState"),
            angles: pawn("m_angEyeAngles"),
            ducked: pawn("m_pMovementServices.m_bDucked"),
            origin: ctx.serializers().get(PAWN).map(Origin::resolve).unwrap_or_default(),
            steamid: ctrl("m_steamID"),
            place: pawn("m_szLastPlaceName"),
            velocity: [pawn("m_vecVelocity.m_vecX"), pawn("m_vecVelocity.m_vecY")],
            flags: pawn("m_fFlags"),
            duck: pawn("m_pMovementServices.m_flDuckAmount"),
            slowed: pawn("m_flVelocityModifier"),
            scoped: pawn("m_bIsScoped"),
        }
    }
}

/// The map's name for a place as the app writes it: "Bombsite A" for the
/// game's `BombsiteA`, "Top of Mid" for `TopofMid`.
pub fn spaced(place: &str) -> String {
    let place = place.replace("Topof", "TopOf").replace("Sideof", "SideOf").replace("Backof", "BackOf");
    let mut out = String::with_capacity(place.len() + 2);
    let mut previous = ' ';
    for c in place.chars() {
        if c.is_uppercase() && previous.is_lowercase() {
            out.push(' ');
        }
        out.push(c);
        previous = c;
    }
    out.replace(" Of ", " of ")
}

/// How a player moved, and whether they looked through a scope, at the end of a tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Motion {
    pub velocity: [f32; 2],
    /// On the ground, standing up, and not slowed by a hit.
    pub free: bool,
    pub scoped: bool,
}

/// What one pass over the demo's players and their controllers reads.
#[derive(Debug, Default)]
pub struct Positions {
    /// Player states every [`TICK_STEP`] ticks, in tick order.
    pub frames: Vec<Frame>,
    /// The map's place names that [`Pawn::place`] indexes into (the first is
    /// empty: unknown).
    pub places: Vec<String>,
    pub controllers: rank::Controllers,
    /// How each living player moved, for every tick in order.
    pub motions: HashMap<u64, Vec<(i32, Motion)>>,
    /// Who sat in each player slot, from which tick on: tick, slot, SteamID64.
    pub seats: Vec<(i32, i32, u64)>,
    /// Where each was for each of their `motions`, until the speeds are known.
    spots: HashMap<u64, Vec<[f32; 2]>>,
}

impl Positions {
    /// Put the parts of a demo, in tick order, back together.
    fn join(parts: Vec<Positions>) -> Positions {
        let mut all = Positions { places: vec![String::new()], ..Default::default() };
        for part in parts {
            // Each part numbers the places as it comes across them.
            let places: Vec<u16> = part
                .places
                .into_iter()
                .map(|name| {
                    let known = all.places.iter().position(|p| *p == name);
                    known.unwrap_or_else(|| {
                        all.places.push(name);
                        all.places.len() - 1
                    }) as u16
                })
                .collect();
            let last = all.frames.last().map_or(i32::MIN, |f| f.tick);
            all.frames.extend(part.frames.into_iter().filter(|f| f.tick > last).map(|mut f| {
                for p in &mut f.pawns {
                    p.place = places[usize::from(p.place)];
                }
                f
            }));
            all.controllers.extend(part.controllers);
            let mut spots = part.spots;
            for (id, motions) in part.motions {
                let known = all.motions.entry(id).or_default();
                let last = known.last().map_or(i32::MIN, |m| m.0);
                let twice = motions.partition_point(|m| m.0 <= last);
                known.extend(motions.into_iter().skip(twice));
                all.spots.entry(id).or_default().extend(spots.remove(&id).unwrap_or_default().into_iter().skip(twice));
            }
            // Each part names everyone again.
            for seat in part.seats {
                if all.seats.iter().rfind(|s| s.1 == seat.1).is_none_or(|s| s.2 != seat.2) {
                    all.seats.push(seat);
                }
            }
        }
        all
    }

    /// Recordings that say nobody moves get the speeds from the positions.
    fn with_speeds(mut self, tickrate: f32) -> Positions {
        let spots = std::mem::take(&mut self.spots);
        if self.motions.values().flatten().any(|m| m.1.velocity != [0.0; 2]) {
            return self;
        }
        for (id, motions) in &mut self.motions {
            let spots: Vec<(i32, [f64; 2])> = motions.iter().zip(&spots[id]).map(|(m, at)| (m.0, at.map(f64::from))).collect();
            for (motion, speed) in motions.iter_mut().zip(speed::from_positions(&spots, tickrate.into())) {
                motion.1.velocity = speed.map(|v| v as f32);
            }
        }
        self
    }

    /// A player's speed at a tick, while they lived.
    pub fn speed(&self, steamid: u64, tick: i32) -> Option<[f32; 2]> {
        let motions = self.motions.get(&steamid)?;
        Some(motions[motions.binary_search_by_key(&tick, |m| m.0).ok()?].1.velocity)
    }
}

/// Player states every [`TICK_STEP`] ticks, and the map's place names: see
/// [`Positions`].
pub fn frames(parser: &Parser) -> Result<(Vec<Frame>, Vec<String>)> {
    let Positions { frames, places, .. } = positions(parser)?;
    Ok((frames, places))
}

/// Read [`Positions`], splitting the demo over the cores. The full state of
/// the game is in it every now and then, so a part can start at such a place.
pub fn positions(parser: &Parser) -> Result<Positions> {
    let parts = parser.map_segments(true, |segment| positions_in(parser, segment))?;
    Ok(Positions::join(parts).with_speeds(parser.tickrate()))
}

/// Read one part of the demo, by where it starts and its last tick, or all of it.
fn positions_in(parser: &Parser, segment: Option<(Option<usize>, i32)>) -> awpy::Result<Positions> {
    let mut places: Vec<String> = vec![String::new()];
    let mut place_index: HashMap<String, u16> = HashMap::new();
    let classes: HashSet<&str> = [PAWN, CONTROLLER].into();
    let mut keys: Option<Keys> = None;
    let mut out = Vec::new();
    let mut controllers = rank::Reader::default();
    let mut motions: HashMap<u64, Vec<(i32, Motion)>> = HashMap::new();
    let mut spots: HashMap<u64, Vec<[f32; 2]>> = HashMap::new();
    let mut seats: Vec<(i32, i32, u64)> = Vec::new();
    let mut seated: HashMap<i32, u64> = HashMap::new();
    let on_tick = |ctx: &awpy::Context| {
        controllers.observe(ctx);
        let tick = ctx.tick();
        let k = keys.get_or_insert_with(|| Keys::resolve(ctx));
        let mut pawns = Vec::with_capacity(10);
        for (_, e) in ctx.entities().iter() {
            if !e.active || e.class_name.as_ref() != PAWN {
                continue;
            }
            let team = e.get_i64(k.team);
            if team != 2 && team != 3 {
                continue;
            }
            let Some(ctrl) = e.get_handle(k.controller).and_then(|h| ctx.entities().get_by_handle(h))
            else {
                continue;
            };
            let Some(steamid) = ctrl.get_u64(k.steamid) else { continue };
            let slot = ctrl.index - 1;
            if seated.insert(slot, steamid) != Some(steamid) {
                seats.push((tick, slot, steamid));
            }
            let alive = e.get_i64(k.life_state) == 0 && e.get_i64(k.health) > 0;
            if alive {
                let free = e.get_i64(k.flags) & 1 != 0 && e.get_f32(k.duck) == 0.0 && e.get_f32(k.slowed) >= 1.0;
                let motion = Motion { velocity: k.velocity.map(|v| e.get_f32(v)), free, scoped: e.get_bool(k.scoped) };
                let here = k.origin.of(e).unwrap_or_default();
                motions.entry(steamid).or_default().push((tick, motion));
                spots.entry(steamid).or_default().push([here[0], here[1]]);
            }
            if tick % TICK_STEP != 0 {
                continue;
            }
            let Some(pos) = k.origin.of(e) else { continue };
            let eye_height = if e.get_bool(k.ducked) { EYE_CROUCHED } else { EYE_STANDING };
            let angles = e.get_qangle(k.angles);
            let place = match e.get_string(k.place).filter(|p| !p.is_empty()) {
                Some(name) => *place_index.entry(name).or_insert_with_key(|name| {
                    places.push(spaced(name));
                    (places.len() - 1) as u16
                }),
                None => 0,
            };
            pawns.push(Pawn {
                steamid,
                team,
                alive,
                eye: [pos[0], pos[1], pos[2] + eye_height],
                chest: [pos[0], pos[1], pos[2] + eye_height * CHEST_SHARE],
                pitch: angles[0],
                yaw: angles[1],
                place,
            });
        }
        if tick % TICK_STEP == 0 {
            out.push(Frame { tick, pawns });
        }
    };
    match segment {
        None => parser.run_to_end_filtered(&classes, on_tick)?,
        Some((start, last_tick)) => parser.decode_segment(start, last_tick, &classes, on_tick)?,
    }
    Ok(Positions { frames: out, places, controllers: controllers.out, motions, seats, spots })
}

/// The value an event has under `name`.
pub(crate) fn event_value<T: std::str::FromStr>(e: &GameEvent, name: &str) -> Option<T> {
    e.keys.iter().find(|(n, _)| n == name)?.1.parse().ok()
}

/// A smoke cloud: where its grenade went off, and the ticks it was there.
#[derive(Debug, Clone, PartialEq)]
pub struct Smoke {
    pub start_tick: i32,
    pub end_tick: i32,
    pub at: [f32; 3],
}

/// Every smoke cloud in the demo's `events`, in the order they went off. This
/// is what [`Parser::smokes`] finds, without the pass over the demo it takes.
/// `round_starts` are the ticks rounds start at, in order: that clears the
/// clouds still there, which then never expire.
pub fn smokes(events: &[GameEvent], round_starts: &[i32]) -> Vec<Smoke> {
    // The game's entities, which the rest of the positions come from, are
    // placed in steps of 1/32 of a unit.
    let axis = |e: &GameEvent, name: &str| event_value::<f32>(e, name).map(|v| (v * 32.0).round() / 32.0);
    let mut out: Vec<Smoke> = Vec::new();
    // Where in `out` the cloud of each grenade is, by its entity.
    let mut active: HashMap<i32, usize> = HashMap::new();
    for e in events {
        match e.name.as_str() {
            "smokegrenade_detonate" => {
                let (Some(id), Some(x), Some(y), Some(z)) = (event_value(e, "entityid"), axis(e, "x"), axis(e, "y"), axis(e, "z"))
                else {
                    continue;
                };
                let next_round = round_starts.iter().find(|start| **start > e.tick);
                active.insert(id, out.len());
                out.push(Smoke { start_tick: e.tick, end_tick: next_round.map_or(i32::MAX, |start| start - 1), at: [x, y, z] });
            }
            "smokegrenade_expired" => {
                if let Some(i) = event_value(e, "entityid").and_then(|id: i32| active.remove(&id)) {
                    out[i].end_tick = out[i].end_tick.min(e.tick);
                }
            }
            _ => {}
        }
    }
    out
}

/// One live frame, with the `(observer, target)` index pairs of enemies who
/// have a clear line to each other in it, whether they are looking or not.
pub struct Lines<'a> {
    pub frame: &'a Frame,
    pub pairs: Vec<(usize, usize)>,
}

/// Who has a clear line to whom in every frame of the live windows, in tick order.
pub fn lines<'a>(
    frames: &'a [Frame],
    mesh: &VisibilityMesh,
    smokes: &[Smoke],
    live_windows: &[(i32, i32)],
) -> Vec<Lines<'a>> {
    let live: Vec<&Frame> = frames
        .iter()
        .filter(|f| crate::timeline::is_live(live_windows, f.tick))
        .collect();

    // Ray casting dominates the cost, so split frames across threads.
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
    let chunk = live.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let handles: Vec<_> = live
            .chunks(chunk)
            .map(|frames| {
                scope.spawn(move || {
                    frames
                        .iter()
                        .map(|f| Lines { frame: f, pairs: visible_pairs(f, mesh, smokes) })
                        .collect::<Vec<_>>()
                })
            })
            .collect();
        handles.into_iter().flat_map(|h| h.join().expect("ray thread panicked")).collect()
    })
}

/// Every [`Sighting`] in `lines`, in tick order.
pub fn sightings(lines: &[Lines], tickrate: f32) -> Vec<Sighting> {
    let reengage = (REENGAGE_SECONDS * tickrate).round() as i32;
    let mut last_seen: HashMap<(u64, u64), i32> = HashMap::new();
    // Where in `out` each pair's latest sighting is.
    let mut latest: HashMap<(u64, u64), usize> = HashMap::new();
    let mut out: Vec<Sighting> = Vec::new();
    for Lines { frame, pairs } in lines {
        for &(o, t) in pairs {
            let (observer, target) = (&frame.pawns[o], &frame.pawns[t]);
            // Only enemies on the observer's screen count as seen, so turning
            // onto an enemy who was already in line of sight starts a sighting.
            let s = sighting(frame.tick, observer, target);
            if !s.on_screen() {
                continue;
            }
            let pair = (observer.steamid, target.steamid);
            let previous = last_seen.insert(pair, frame.tick);
            match latest.get(&pair) {
                Some(&i) if previous.is_some_and(|p| frame.tick - p < reengage) => out[i].until = frame.tick,
                _ => {
                    latest.insert(pair, out.len());
                    out.push(s);
                }
            }
        }
    }
    out
}

/// `(observer, target)` index pairs of enemies with line of sight in a frame.
fn visible_pairs(frame: &Frame, mesh: &VisibilityMesh, smokes: &[Smoke]) -> Vec<(usize, usize)> {
    let active_smokes: Vec<[f32; 3]> = smokes
        .iter()
        .filter(|s| frame.tick >= s.start_tick && frame.tick <= s.end_tick)
        .map(|s| [s.at[0], s.at[1], s.at[2] + SMOKE_CENTER_HEIGHT])
        .collect();
    let clear = |a: [f32; 3], b: [f32; 3]| {
        !active_smokes.iter().any(|&c| segment_hits_sphere(a, b, c, SMOKE_RADIUS))
            && !mesh.is_occluded(a, b)
    };

    let p = &frame.pawns;
    let mut out = Vec::new();
    for i in 0..p.len() {
        for j in (i + 1)..p.len() {
            if !p[i].alive || !p[j].alive || p[i].team == p[j].team {
                continue;
            }
            // Eye to eye covers head visibility both ways; chests catch
            // players whose head is hidden behind cover.
            if clear(p[i].eye, p[j].eye) {
                out.extend([(i, j), (j, i)]);
                continue;
            }
            if clear(p[i].eye, p[j].chest) {
                out.push((i, j));
            }
            if clear(p[j].eye, p[i].chest) {
                out.push((j, i));
            }
        }
    }
    out
}

/// Does the segment from `a` to `b` pass within `radius` of `center`?
fn segment_hits_sphere(a: [f32; 3], b: [f32; 3], center: [f32; 3], radius: f32) -> bool {
    let ab = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
    let ac = [center[0] - a[0], center[1] - a[1], center[2] - a[2]];
    let len2 = ab[0] * ab[0] + ab[1] * ab[1] + ab[2] * ab[2];
    let t = if len2 > 0.0 {
        ((ac[0] * ab[0] + ac[1] * ab[1] + ac[2] * ab[2]) / len2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let closest = [a[0] + ab[0] * t, a[1] + ab[1] * t, a[2] + ab[2] * t];
    let d = [closest[0] - center[0], closest[1] - center[1], closest[2] - center[2]];
    d[0] * d[0] + d[1] * d[1] + d[2] * d[2] <= radius * radius
}

pub(crate) fn sighting(tick: i32, observer: &Pawn, target: &Pawn) -> Sighting {
    let d = [
        target.eye[0] - observer.eye[0],
        target.eye[1] - observer.eye[1],
        target.eye[2] - observer.eye[2],
    ];
    let horizontal = d[0].hypot(d[1]);
    let distance = horizontal.hypot(d[2]);
    // Source angles: pitch is positive looking down, yaw counter-clockwise from +x.
    let target_pitch = -d[2].atan2(horizontal).to_degrees();
    let target_yaw = d[1].atan2(d[0]).to_degrees();
    Sighting {
        tick,
        until: tick,
        observer: observer.steamid,
        target: target.steamid,
        angle: angle_between(observer.pitch, observer.yaw, target_pitch, target_yaw),
        pitch_below: observer.pitch - target_pitch,
        yaw_off: wrap_degrees(observer.yaw - target_yaw).abs(),
        distance,
    }
}

/// An angle difference in -180..180 degrees.
pub fn wrap_degrees(a: f32) -> f32 {
    (a + 180.0).rem_euclid(360.0) - 180.0
}

fn forward(pitch: f32, yaw: f32) -> [f32; 3] {
    let (p, y) = (pitch.to_radians(), yaw.to_radians());
    [p.cos() * y.cos(), p.cos() * y.sin(), -p.sin()]
}

/// Angle in degrees between two view directions.
fn angle_between(p1: f32, y1: f32, p2: f32, y2: f32) -> f32 {
    let (a, b) = (forward(p1, y1), forward(p2, y2));
    let dot = (a[0] * b[0] + a[1] * b[1] + a[2] * b[2]).clamp(-1.0, 1.0);
    dot.acos().to_degrees()
}

#[cfg(test)]
mod tests {
    use super::*;
    use awpy::geometry::Mesh;

    #[test]
    fn place_names_get_spaces() {
        assert_eq!(spaced("BombsiteA"), "Bombsite A");
        assert_eq!(spaced("TopofMid"), "Top of Mid");
        assert_eq!(spaced("TSpawn"), "TSpawn");
        assert_eq!(spaced("Lobby"), "Lobby");
    }

    fn pawn(steamid: u64, team: i64, pos: [f32; 3], pitch: f32, yaw: f32) -> Pawn {
        Pawn { steamid, team, alive: true, eye: pos, chest: [pos[0], pos[1], pos[2] - 20.0], pitch, yaw, place: 0 }
    }

    /// A wall in the plane x = 0, spanning y ∈ [-100, 100], z ∈ [0, 100].
    fn wall() -> VisibilityMesh {
        VisibilityMesh::build(Mesh {
            vertices: vec![[0.0, -100.0, 0.0], [0.0, 100.0, 0.0], [0.0, 100.0, 100.0], [0.0, -100.0, 100.0]],
            triangles: vec![[0, 1, 2], [0, 2, 3]],
        })
    }

    fn smoke(start: i32, end: i32, at: [f32; 3]) -> Smoke {
        Smoke { start_tick: start, end_tick: end, at }
    }

    #[test]
    fn smokes_last_until_they_expire_or_the_round_is_over() {
        let event = |tick: i32, name: &str, id: i32, at: [&str; 3]| GameEvent {
            tick,
            name: name.into(),
            msg_type: 0,
            keys: [("entityid", id.to_string().as_str()), ("x", at[0]), ("y", at[1]), ("z", at[2])]
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .into(),
            payload: Vec::new(),
        };
        let at = ["-1205.9971", "1341.6133", "-2.5206275"];
        let events = [
            event(100, "smokegrenade_detonate", 7, at),
            event(150, "smokegrenade_detonate", 8, at),
            event(400, "smokegrenade_expired", 7, at),
            // The new round takes smoke 8 away, and its entity is used again.
            event(1200, "smokegrenade_detonate", 8, at),
            event(1500, "smokegrenade_expired", 8, at),
            event(1600, "smokegrenade_detonate", 9, at),
        ];
        let at = [-1206.0, 1341.625, -2.53125];
        let expected = [smoke(100, 400, at), smoke(150, 999, at), smoke(1200, 1500, at), smoke(1600, i32::MAX, at)];
        assert_eq!(smokes(&events, &[50, 1000]), expected);
    }

    #[test]
    fn parts_of_a_demo_are_put_back_together() {
        let part = |places: &[&str], frames: &[(i32, u16)]| Positions {
            places: places.iter().map(|p| p.to_string()).collect(),
            frames: frames
                .iter()
                .map(|&(tick, place)| Frame { tick, pawns: vec![Pawn { place, ..pawn(1, 2, [0.0; 3], 0.0, 0.0) }] })
                .collect(),
            ..Default::default()
        };
        // The second part repeats a tick of the first, and numbers the places its own way.
        let all = Positions::join(vec![
            part(&["", "Ramp", "Mid"], &[(2, 1), (4, 2)]),
            part(&["", "Mid", "Shop"], &[(4, 1), (6, 1), (8, 2), (10, 0)]),
        ]);
        let read: Vec<(i32, &str)> = all.frames.iter().map(|f| (f.tick, all.places[usize::from(f.pawns[0].place)].as_str())).collect();
        assert_eq!(read, [(2, "Ramp"), (4, "Mid"), (6, "Mid"), (8, "Shop"), (10, "")]);
    }

    #[test]
    fn a_recording_without_speeds_gets_them_from_the_positions() {
        let read = |recorded: f32| {
            let motion = Motion { velocity: [recorded, 0.0], free: true, scoped: false };
            let part = |ticks: std::ops::Range<i32>| Positions {
                motions: [(7, ticks.clone().map(|t| (t, motion)).collect())].into(),
                spots: [(7, ticks.map(|t| [t as f32 * 2.0, 0.0]).collect())].into(),
                ..Default::default()
            };
            // The second part repeats the last tick of the first.
            let all = Positions::join(vec![part(0..5), part(4..8)]).with_speeds(64.0);
            assert_eq!(all.motions[&7].len(), 8);
            [0, 4, 7].map(|tick| all.speed(7, tick).expect("alive")[0])
        };
        assert_eq!(read(0.0), [128.0; 3]);
        assert_eq!(read(5.0), [5.0; 3], "what the recording says counts");
    }

    fn seen(frames: &[Frame], mesh: &VisibilityMesh, smokes: &[Smoke]) -> Vec<Sighting> {
        sightings(&lines(frames, mesh, smokes, &[(0, 100)]), 64.0)
    }

    #[test]
    fn looking_straight_at_the_head_is_zero_error() {
        let me = pawn(1, 2, [0.0, 0.0, 64.0], 0.0, 90.0);
        let enemy = pawn(2, 3, [0.0, 500.0, 64.0], 0.0, 0.0);
        let s = sighting(0, &me, &enemy);
        assert!(s.angle < 0.01, "{}", s.angle);
        assert!((s.distance - 500.0).abs() < 0.01);
    }

    #[test]
    fn aiming_low_is_positive_pitch_below() {
        let me = pawn(1, 2, [0.0, 0.0, 64.0], 5.0, 0.0);
        let enemy = pawn(2, 3, [1000.0, 0.0, 64.0], 0.0, 0.0);
        let s = sighting(0, &me, &enemy);
        assert!((s.pitch_below - 5.0).abs() < 0.01);
        assert!((s.angle - 5.0).abs() < 0.01);
    }

    #[test]
    fn yaw_error_wraps_around() {
        let me = pawn(1, 2, [0.0, 0.0, 0.0], 0.0, 179.0);
        let target_yaw = -179.0f32.to_radians();
        let enemy = pawn(2, 3, [1000.0 * target_yaw.cos(), 1000.0 * target_yaw.sin(), 0.0], 0.0, 0.0);
        let s = sighting(0, &me, &enemy);
        assert!((s.yaw_off - 2.0).abs() < 0.01, "{}", s.yaw_off);
    }

    #[test]
    fn walls_smokes_and_teammates_block_sightings() {
        let mesh = wall();
        // Enemies on either side of the wall, then one walks out past its edge.
        let a = pawn(1, 2, [-200.0, 0.0, 50.0], 0.0, 0.0);
        let hidden = pawn(2, 3, [200.0, 0.0, 50.0], 0.0, 180.0);
        let exposed = pawn(2, 3, [200.0, 300.0, 50.0], 0.0, 180.0);
        let frames = vec![
            Frame { tick: 0, pawns: vec![a, hidden] },
            Frame { tick: 2, pawns: vec![a, exposed] },
        ];
        let s = seen(&frames, &mesh, &[]);
        assert_eq!(s.len(), 2, "both see each other once the wall is passed: {s:?}");
        assert!(s.iter().all(|s| s.tick == 2));

        // Same, but a smoke sits between them when they would meet.
        let smoke_between = smoke(0, 100, [0.0, 150.0, -10.0]);
        let s = seen(&frames, &mesh, &[smoke_between]);
        assert!(s.is_empty(), "smoke blocks: {s:?}");

        // Teammates are never sightings.
        let mate = pawn(3, 2, [200.0, 300.0, 50.0], 0.0, 180.0);
        let frames = vec![Frame { tick: 2, pawns: vec![a, mate] }];
        assert!(seen(&frames, &mesh, &[]).is_empty());
    }

    #[test]
    fn enemies_behind_you_are_not_counted_and_reengage_waits() {
        let mesh = wall();
        let me = pawn(1, 2, [-200.0, 300.0, 50.0], 0.0, 180.0); // looking away (−x)
        let enemy = pawn(2, 3, [200.0, 300.0, 50.0], 0.0, 0.0); // looking away too (+x)
        let frames = vec![Frame { tick: 0, pawns: vec![me, enemy] }];
        assert!(seen(&frames, &mesh, &[]).is_empty());

        // Turning around onto that enemy starts a sighting, with the error at that moment.
        let turned = pawn(1, 2, [-200.0, 300.0, 50.0], 0.0, 30.0);
        let frames = vec![
            Frame { tick: 0, pawns: vec![me, enemy] },
            Frame { tick: 2, pawns: vec![turned, enemy] },
        ];
        let s = seen(&frames, &mesh, &[]);
        assert_eq!(s.len(), 1);
        assert!((s[0].angle - 30.0).abs() < 0.01);

        // Seen at tick 0, lost, seen again 10 ticks later: one sighting only.
        let facing = pawn(1, 2, [-200.0, 300.0, 50.0], 0.0, 0.0);
        let enemy_hidden = pawn(2, 3, [200.0, -300.0, 50.0], 0.0, 0.0);
        let frames = vec![
            Frame { tick: 0, pawns: vec![facing, enemy] },
            Frame { tick: 4, pawns: vec![facing, enemy_hidden] },
            Frame { tick: 10, pawns: vec![facing, enemy] },
        ];
        let mine: Vec<_> = seen(&frames, &mesh, &[])
            .into_iter()
            .filter(|s| s.observer == 1)
            .collect();
        assert_eq!(mine.len(), 1);
    }

    #[test]
    fn segment_sphere_intersection() {
        assert!(segment_hits_sphere([-10.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 5.0, 0.0], 6.0));
        assert!(!segment_hits_sphere([-10.0, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 7.0, 0.0], 6.0));
        // Sphere beyond the segment's end doesn't count.
        assert!(!segment_hits_sphere([-10.0, 0.0, 0.0], [10.0, 0.0, 0.0], [20.0, 0.0, 0.0], 6.0));
    }

    #[test]
    fn a_coordinate_keeps_what_an_f32_would_lose() {
        // Cell 38 starts at 3072, where neighbouring f32 are 1/4096 apart.
        let offset = 1.0 + f32::EPSILON;
        assert_eq!(world(38, offset), 3073.0 + f64::from(f32::EPSILON));
        assert_eq!(world(32, 0.0), 0.0);
    }
}
