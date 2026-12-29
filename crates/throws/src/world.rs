//! What a grenade can hit on a map, from the player's own copy of CS2: the
//! map's collision shapes with what each kind of thing stops, and the doors,
//! windows and props placed on it. Read only; nothing of it is stored.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};

use crate::kv3::{self, Value};
use crate::solid::{Builder, Half, Tree};
use crate::vpk::{Vpk, blocks};
use crate::{Vec3, cross, sub, unit};

/// The volumes that carry the map's own names for its places. Nothing hits them.
const CALLOUT: &str = "env_cs_place";

/// What a surface belongs to.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Part {
    /// The entity's class, or nothing for the map itself.
    pub class: String,
    pub model: String,
    pub name: String,
    /// What the shape counts as, such as `playerclip`, joined by commas.
    pub acts_as: String,
    pub excludes: String,
    pub group: String,
    pub surface: u32,
    /// The entity's own switches: how solid it is, and whether it starts off.
    pub solid: Option<i64>,
    pub starts_off: bool,
    pub spawnflags: i64,
    pub entity: Option<u32>,
    /// Where the entity is placed, and its pitch, yaw and roll.
    pub at: Vec3,
    pub angles: Vec3,
    /// Whether it breaks when a grenade hits it.
    pub breaks: bool,
}

/// Whether an entity is there in a fresh round, with its doors closed and its
/// windows whole. Which kinds a grenade meets was measured in demos; it flies
/// through loose props, for example.
pub fn there(part: &Part) -> bool {
    match part.class.as_str() {
        "" | "func_breakable" | "prop_door_rotating" => true,
        // Solidity 1 is never solid, a prop's 0 isn't either.
        "func_brush" => !part.starts_off && part.solid != Some(1),
        "prop_dynamic" | "prop_dynamic_override" => !part.starts_off && part.solid != Some(0),
        _ => false,
    }
}

pub(crate) fn is_door(part: &Part) -> bool {
    part.class == "prop_door_rotating"
}

/// Whether it can be out of the way: doors may be open, and windows broken.
pub fn shuts(part: &Part) -> bool {
    part.breaks || is_door(part)
}

/// Whether it is [`there`] all round.
pub fn stays(part: &Part) -> bool {
    there(part) && !shuts(part)
}

impl Part {
    /// Whether it counts as one of these, or as nothing in particular.
    pub(crate) fn acts_as_any(&self, of: &[&str]) -> bool {
        self.acts_as.is_empty() || of.iter().any(|w| has(&self.acts_as, w))
    }

    /// Whether it makes an exception for `who`.
    pub(crate) fn lets_through(&self, who: &str) -> bool {
        has(&self.excludes, who)
    }
}

/// Whether a word is among some joined by commas.
fn has(words: &str, word: &str) -> bool {
    words.split(',').any(|w| w.eq_ignore_ascii_case(word))
}

/// A map's shapes, to build a [`Tree`] of some of them.
#[derive(Default)]
pub struct Shapes {
    pub parts: Vec<Part>,
    /// Kept apart from the rest: nothing hits them.
    pub callouts: Callouts,
    hulls: Vec<(u16, Hull)>,
    triangles: Vec<(u16, [Vec3; 3])>,
    /// For each door by its entity: its part, and its shapes as if it stood at
    /// the map's origin without a turn, first whole and then ever more damaged.
    doors: HashMap<u32, (u16, Vec<Vec<Hull>>)>,
}

/// A door that may be open or damaged.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Door {
    pub entity: u32,
    pub at: Vec3,
    pub angles: Vec3,
    /// How often it was damaged so much that its shape changed.
    pub damage: usize,
}

struct Hull {
    corners: Vec<Vec3>,
    normals: Vec<Vec3>,
    edges: Vec<(usize, usize)>,
}

/// The map's own names for its places, and the volumes they are for.
#[derive(Default)]
pub struct Callouts(Vec<(String, Hull)>);

impl Callouts {
    /// The name of a place, such as `TSpawn`: of the nearest volume that has
    /// one, at most `reach` away.
    pub fn name(&self, at: Vec3, reach: f64) -> Option<&str> {
        let away = |h: &Hull| {
            let beyond = |n: &Vec3| crate::dot(*n, at) - h.corners.iter().map(|c| crate::dot(*n, *c)).fold(f64::NEG_INFINITY, f64::max);
            h.normals.iter().map(beyond).fold(0.0, f64::max)
        };
        let (name, far) = self.0.iter().map(|(name, h)| (name, away(h))).min_by(|a, b| a.1.total_cmp(&b.1))?;
        (far <= reach).then_some(name.as_str())
    }
}

/// Where an entity is: its turn as a matrix's rows, its size and its place.
struct Place {
    rows: [Vec3; 3],
    scale: Vec3,
    origin: Vec3,
}

impl Place {
    const MAP: Place = Place { rows: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]], scale: [1.0; 3], origin: [0.0; 3] };

    /// From the game's pitch, yaw and roll in degrees.
    fn new(angles: Vec3, scale: Vec3, origin: Vec3) -> Self {
        let [(sp, cp), (sy, cy), (sr, cr)] = angles.map(|a| a.to_radians().sin_cos());
        let rows = [
            [cp * cy, sr * sp * cy - cr * sy, cr * sp * cy + sr * sy],
            [cp * sy, sr * sp * sy + cr * cy, cr * sp * sy - sr * cy],
            [-sp, sr * cp, cr * cp],
        ];
        Self { rows, scale, origin }
    }

    fn point(&self, p: Vec3) -> Vec3 {
        let p: Vec3 = std::array::from_fn(|i| p[i] * self.scale[i]);
        std::array::from_fn(|i| crate::dot(self.rows[i], p) + self.origin[i])
    }

    /// A direction in place of a point.
    fn turn(&self, v: Vec3) -> Vec3 {
        self.rows.map(|r| crate::dot(r, v))
    }
}

fn floats(b: &[u8]) -> Vec<f64> {
    b.as_chunks::<4>().0.iter().map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).into()).collect()
}

fn points(b: &[u8]) -> Vec<Vec3> {
    floats(b).as_chunks::<3>().0.iter().map(|p| [p[0], p[1], p[2]]).collect()
}

/// A compiled model's block of that name, if it has one.
fn block(file: &[u8], name: &str) -> Result<Option<Value>> {
    blocks(file)?.into_iter().find(|(n, _)| n == name).map(|(_, b)| kv3::parse(b)).transpose()
}

/// A model's collision shapes, and what becomes of it when it is damaged.
struct Model {
    shape: Value,
    /// Whether it has pieces to break into.
    breaks: bool,
    /// The models a door turns into, one after the other.
    damaged: Vec<String>,
}

impl Model {
    fn read(file: &[u8]) -> Result<Option<Self>> {
        let Some(shape) = block(file, "PHYS")? else { return Ok(None) };
        let data = block(file, "DATA")?;
        let words = data.as_ref().and_then(|d| d.at("m_modelInfo/m_keyValueText")?.text()).unwrap_or_default();
        // Such as: damage2 = "props/door_dm02"
        let damage = |i: usize| Some(words.split_once(&format!("damage{i} = \""))?.1.split_once('"')?.0);
        let damaged = (1..).map_while(damage).map(|name| format!("models/{name}.vmdl")).collect();
        Ok(Some(Self { shape, breaks: words.contains("break_list"), damaged }))
    }
}

/// A map's file in the game's `csgo` folder.
pub fn file(csgo: &Path, map: &str) -> PathBuf {
    csgo.join(format!("maps/{map}.vpk"))
}

/// The checksum of a map's walls and ground in the game's `csgo` folder:
/// another one means that they have changed.
pub fn version(csgo: &Path, map: &str) -> Result<u32> {
    Vpk::open(&file(csgo, map))?.checksum(&walls(map)).context("the map has no collision shapes")
}

/// The file with them.
fn walls(map: &str) -> String {
    format!("maps/{map}/world_physics.vmdl_c")
}

impl Shapes {
    /// The shapes of `map` (`de_mirage`) in the game's `csgo` folder.
    pub fn load(csgo: &Path, map: &str) -> Result<Self> {
        let own = Vpk::open(&file(csgo, map))?;
        let game = Vpk::open(&csgo.join("pak01_dir.vpk"))?;
        let mut out = Self::default();
        let world = block(&own.read(&walls(map))?, "PHYS")?.context("the map has no collision shapes")?;
        out.add(&world, &Place::MAP, &Part::default())?;
        let find = |model: &str| -> Result<Option<Model>> {
            let name = format!("{model}_c");
            let Some(from) = [&own, &game].into_iter().find(|v| v.contains(&name)) else { return Ok(None) };
            Model::read(&from.read(&name)?).with_context(|| format!("reading {name}"))
        };
        let mut models: HashMap<String, Option<Model>> = HashMap::new();
        let mut lumps: Vec<&str> = own.names().filter(|n| n.ends_with(".vents_c")).collect();
        lumps.sort_unstable();
        let mut number = 0;
        for lump in lumps {
            let Some(lump) = block(&own.read(lump)?, "DATA")? else { continue };
            for e in lump.items("m_entityKeyValues") {
                number += 1;
                let Some(v) = e.at("keyValues3Data/values") else { continue };
                let text = |key: &str| v.get(key).and_then(Value::text).unwrap_or_default().to_string();
                let (class, model) = (text("classname"), text("model"));
                let solid = class.starts_with("prop_") || matches!(class.as_str(), "func_brush" | "func_breakable" | "func_button" | "func_door" | "func_door_rotating" | "func_clip_vphysics" | "func_wall" | "func_physbox" | "func_movelinear" | CALLOUT);
                if !solid || model.is_empty() {
                    continue;
                }
                if !models.contains_key(&model) {
                    models.insert(model.clone(), find(&model)?);
                }
                let Some(known) = &models[&model] else { continue };
                let vector = |key: &str, or: f64| v.get(key).and_then(Value::vector).unwrap_or([or; 3]);
                let number_of = |key: &str| v.get(key).and_then(Value::number);
                let part = Part {
                    name: text(if class == CALLOUT { "place_name" } else { "targetname" }),
                    solid: number_of("solid").or_else(|| number_of("Solidity")).map(|n| n as i64),
                    starts_off: number_of("StartDisabled").is_some_and(|n| n != 0.0),
                    spawnflags: number_of("spawnflags").unwrap_or(0.0) as i64,
                    entity: Some(number),
                    at: vector("origin", 0.0),
                    angles: vector("angles", 0.0),
                    breaks: class == "func_breakable" || class.starts_with("prop_dynamic") && known.breaks,
                    class,
                    model: model.clone(),
                    ..Part::default()
                };
                let place = Place::new(part.angles, vector("scales", 1.0), part.at);
                if part.class == CALLOUT {
                    let named = hulls(&known.shape, &place).with_context(|| format!("placing {model}"))?;
                    out.callouts.0.extend(named.into_iter().map(|h| (part.name.clone(), h)));
                    continue;
                }
                out.add(&known.shape, &place, &part).with_context(|| format!("placing {model}"))?;
                if is_door(&part) {
                    let still = Place::new([0.0; 3], vector("scales", 1.0), [0.0; 3]);
                    let tag = u16::try_from(out.parts.len() - 1)?;
                    let mut shapes = vec![hulls(&known.shape, &still)?];
                    for damaged in &known.damaged {
                        shapes.push(find(damaged)?.map_or(Ok(Vec::new()), |m| hulls(&m.shape, &still))?);
                    }
                    out.doors.insert(number, (tag, shapes));
                }
            }
        }
        ensure!(!out.triangles.is_empty() || !out.hulls.is_empty(), "{map} has no shapes");
        Ok(out)
    }

    fn add(&mut self, physics: &Value, place: &Place, entity: &Part) -> Result<()> {
        let attributes = physics.items("m_collisionAttributes");
        let surfaces = physics.items("m_surfacePropertyHashes");
        let mut known: HashMap<(usize, usize), u16> = HashMap::new();
        let parts = &mut self.parts;
        let mut part = |shape: &Value, surface: Option<usize>| -> Result<u16> {
            let index = |key: &str| shape.get(key).and_then(Value::number).unwrap_or(0.0) as usize;
            let key = (index("m_nCollisionAttributeIndex"), surface.unwrap_or_else(|| index("m_nSurfacePropertyIndex")));
            if let Some(i) = known.get(&key) {
                return Ok(*i);
            }
            let a = attributes.get(key.0);
            let words = |name: &str| {
                a.map_or(&[][..], |a| a.items(name)).iter().filter_map(Value::text).collect::<Vec<_>>().join(",")
            };
            let i = u16::try_from(parts.len()).context("too many kinds of surface")?;
            parts.push(Part {
                acts_as: words("m_InteractAsStrings"),
                excludes: words("m_InteractExcludeStrings"),
                group: a.and_then(|a| a.get("m_CollisionGroupString")?.text()).unwrap_or_default().to_lowercase(),
                surface: surfaces.get(key.1).and_then(Value::number).unwrap_or(0.0) as u32,
                ..entity.clone()
            });
            known.insert(key, i);
            Ok(i)
        };
        for shape in physics.items("m_parts") {
            for h in shape.items("m_rnShape/m_hulls") {
                let tag = part(h, None)?;
                self.hulls.push((tag, hull(h, place)?));
            }
            for m in shape.items("m_rnShape/m_meshes") {
                let mesh = m.get("m_Mesh").context("a mesh has no shape")?;
                let corners: Vec<Vec3> =
                    points(mesh.get("m_Vertices").and_then(Value::blob).context("a mesh has no corners")?).into_iter().map(|p| place.point(p)).collect();
                let materials = mesh.items("m_Materials");
                let triangles = mesh.get("m_Triangles").and_then(Value::blob).context("a mesh has no triangles")?;
                for (i, t) in triangles.as_chunks::<12>().0.iter().enumerate() {
                    let corner = |k: usize| corners.get(u32::from_le_bytes([t[k], t[k + 1], t[k + 2], t[k + 3]]) as usize).copied();
                    let (Some(a), Some(b), Some(c)) = (corner(0), corner(4), corner(8)) else {
                        anyhow::bail!("a triangle has a corner that isn't there");
                    };
                    let tag = part(m, materials.get(i).and_then(Value::number).map(|n| n as usize))?;
                    self.triangles.push((tag, [a, b, c]));
                }
            }
        }
        Ok(())
    }

    /// The shapes whose part `wanted` accepts, for a box of half size `half`.
    pub fn tree(&self, half: Half, wanted: impl Fn(&Part) -> bool) -> Tree {
        let keep: Vec<bool> = self.parts.iter().map(wanted).collect();
        let mut b = Builder::new(half);
        for (tag, h) in self.hulls.iter().filter(|(t, _)| keep[usize::from(*t)]) {
            b.convex(&h.corners, &h.normals, &h.edges, *tag);
        }
        for (tag, t) in self.triangles.iter().filter(|(t, _)| keep[usize::from(*t)]) {
            b.triangle(*t, *tag);
        }
        b.breaks = self.breaking();
        b.build()
    }

    /// The tags of the parts that break.
    fn breaking(&self) -> Vec<u16> {
        (0..).zip(&self.parts).filter(|(_, p)| p.breaks).map(|(tag, _)| tag).collect()
    }

    /// The shapes of doors, wherever they are by now.
    pub fn moved(&self, half: Half, doors: &[Door]) -> Tree {
        let mut b = Builder::new(half);
        for d in doors {
            let Some((tag, shapes)) = self.doors.get(&d.entity) else { continue };
            let place = Place::new(d.angles, [1.0; 3], d.at);
            for h in &shapes[d.damage.min(shapes.len() - 1)] {
                let corners: Vec<Vec3> = h.corners.iter().map(|c| place.point(*c)).collect();
                let normals: Vec<Vec3> = h.normals.iter().map(|n| place.turn(*n)).collect();
                b.convex(&corners, &normals, &h.edges, *tag);
            }
        }
        b.build()
    }

    /// How many hulls and triangles each part has.
    pub fn counts(&self) -> Vec<(usize, usize)> {
        let mut out = vec![(0, 0); self.parts.len()];
        self.hulls.iter().for_each(|(t, _)| out[usize::from(*t)].0 += 1);
        self.triangles.iter().for_each(|(t, _)| out[usize::from(*t)].1 += 1);
        out
    }
}

/// Every hull of a model's physics block.
fn hulls(physics: &Value, place: &Place) -> Result<Vec<Hull>> {
    let shapes = physics.items("m_parts").iter();
    shapes.flat_map(|s| s.items("m_rnShape/m_hulls")).map(|h| hull(h, place)).collect()
}

/// A hull as the game stores it: half-edges of next, twin, origin and face.
fn hull(h: &Value, place: &Place) -> Result<Hull> {
    let h = h.get("m_Hull").context("a hull has no shape")?;
    let blob = |key: &str| h.get(key).and_then(Value::blob);
    // Older models keep the corners themselves where newer ones keep their edges.
    let corners = blob("m_VertexPositions").or_else(|| blob("m_Vertices")).context("a hull has no corners")?;
    let corners: Vec<Vec3> = points(corners).into_iter().map(|p| place.point(p)).collect();
    let half_edges = blob("m_Edges").context("a hull has no edges")?;
    let faces = blob("m_Faces").context("a hull has no faces")?;
    let edge = |i: usize| half_edges.get(4 * i..4 * i + 4).context("a hull's edge is missing");
    let mut edges = Vec::new();
    for i in 0..half_edges.len() / 4 {
        let [_, twin, from, _] = *edge(i)? else { continue };
        if i < usize::from(twin) {
            edges.push((usize::from(from), usize::from(edge(twin.into())?[2])));
        }
    }
    ensure!(edges.iter().all(|(a, b)| a.max(b) < &corners.len()), "a hull's corner is missing");
    let centre: Vec3 = std::array::from_fn(|i| corners.iter().map(|c| c[i]).sum::<f64>() / corners.len() as f64);
    let mut normals = Vec::new();
    for &first in faces {
        // The whole face, so that a sliver of a first corner doesn't matter.
        let (mut at, mut normal, mut ring) = (usize::from(first), [0.0; 3], Vec::new());
        loop {
            let e = edge(at)?;
            ring.push(corners[usize::from(e[2])]);
            at = e[0].into();
            if at == usize::from(first) || ring.len() > 255 {
                break;
            }
        }
        for i in 1..ring.len().saturating_sub(1) {
            let n = cross(sub(ring[i], ring[0]), sub(ring[i + 1], ring[0]));
            normal = std::array::from_fn(|k| normal[k] + n[k]);
        }
        let Some(n) = unit(normal) else { continue };
        let outward = crate::dot(n, sub(ring[0], centre)) >= 0.0;
        normals.push(if outward { n } else { n.map(|x| -x) });
    }
    Ok(Hull { corners, normals, edges })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fresh_round_has_its_doors_and_glass_but_no_loose_props() {
        let part = |class: &str| Part { class: class.into(), ..Part::default() };
        for class in ["", "func_breakable", "prop_door_rotating", "func_brush", "prop_dynamic"] {
            assert!(there(&part(class)), "{class}");
        }
        for class in ["prop_physics_multiplayer", "func_clip_vphysics", "func_button", CALLOUT] {
            assert!(!there(&part(class)), "{class}");
        }
        assert!(!there(&Part { solid: Some(1), ..part("func_brush") }) && there(&Part { solid: Some(2), ..part("func_brush") }));
        assert!(!there(&Part { solid: Some(0), ..part("prop_dynamic") }) && there(&Part { solid: Some(6), ..part("prop_dynamic") }));
        assert!(!there(&Part { starts_off: true, ..part("func_brush") }));
    }

    #[test]
    fn a_door_is_where_it_was_opened_to_and_loses_its_shape() {
        let slab = |wide: f64| {
            let corner = |i: usize| [if i & 1 == 1 { wide } else { 0.0 }, if i & 2 == 2 { 2.0 } else { 0.0 }, if i & 4 == 4 { 100.0 } else { 0.0 }];
            let normals = vec![[1.0, 0.0, 0.0], [-1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, -1.0, 0.0], [0.0, 0.0, 1.0], [0.0, 0.0, -1.0]];
            let edges = (0..8usize).flat_map(|i| (0..3).filter(move |a| i >> a & 1 == 0).map(move |a| (i, i | 1 << a))).collect();
            vec![Hull { corners: (0..8).map(corner).collect(), normals, edges }]
        };
        let doors = HashMap::from([(7, (0, vec![slab(60.0), slab(20.0)]))]);
        let shapes = Shapes { parts: vec![Part::default()], doors, ..Shapes::default() };
        let hits = |angle: f64, damage: usize, from: Vec3, by: Vec3| {
            let door = Door { entity: 7, at: [100.0, 0.0, 0.0], angles: [0.0, angle, 0.0], damage };
            shapes.moved([2.0; 3], &[door]).sweep(from, by, |_| true).is_some()
        };
        let (across, along) = (([150.0, -20.0, 50.0], [0.0, 40.0, 0.0]), ([80.0, 50.0, 50.0], [40.0, 0.0, 0.0]));
        assert!(hits(0.0, 0, across.0, across.1) && !hits(0.0, 0, along.0, along.1));
        assert!(!hits(90.0, 0, across.0, across.1) && hits(90.0, 0, along.0, along.1));
        assert!(!hits(0.0, 1, across.0, across.1));
    }
}
