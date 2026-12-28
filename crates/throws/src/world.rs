//! What a grenade can hit on a map, from the player's own copy of CS2: the
//! map's collision shapes with what each kind of thing stops, and the doors,
//! windows and props placed on it. Read only; nothing of it is stored.

use std::collections::HashMap;
use std::path::Path;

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
}

/// A map's shapes, to build a [`Tree`] of some of them.
pub struct Shapes {
    pub parts: Vec<Part>,
    hulls: Vec<(u16, Hull)>,
    triangles: Vec<(u16, [Vec3; 3])>,
}

struct Hull {
    corners: Vec<Vec3>,
    normals: Vec<Vec3>,
    edges: Vec<(usize, usize)>,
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
}

fn floats(b: &[u8]) -> Vec<f64> {
    b.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]]).into()).collect()
}

fn points(b: &[u8]) -> Vec<Vec3> {
    floats(b).chunks_exact(3).map(|p| [p[0], p[1], p[2]]).collect()
}

/// The physics block of a compiled model, if it has one.
fn physics(file: &[u8]) -> Result<Option<Value>> {
    blocks(file)?.into_iter().find(|(name, _)| name == "PHYS").map(|(_, b)| kv3::parse(b)).transpose()
}

impl Shapes {
    /// The shapes of `map` (`de_mirage`) in the game's `csgo` folder.
    pub fn load(csgo: &Path, map: &str) -> Result<Self> {
        let own = Vpk::open(&csgo.join(format!("maps/{map}.vpk")))?;
        let game = Vpk::open(&csgo.join("pak01_dir.vpk"))?;
        let mut out = Self { parts: Vec::new(), hulls: Vec::new(), triangles: Vec::new() };
        let world = physics(&own.read(&format!("maps/{map}/world_physics.vmdl_c"))?)?.context("the map has no collision shapes")?;
        out.add(&world, &Place::MAP, &Part::default())?;
        let mut models: HashMap<String, Option<Value>> = HashMap::new();
        let mut lumps: Vec<&str> = own.names().filter(|n| n.ends_with(".vents_c")).collect();
        lumps.sort_unstable();
        let mut number = 0;
        for lump in lumps {
            let file = own.read(lump)?;
            let Some((_, data)) = blocks(&file)?.into_iter().find(|(n, _)| n == "DATA") else { continue };
            let lump = kv3::parse(data)?;
            for e in lump.get("m_entityKeyValues").map_or(&[][..], Value::list) {
                number += 1;
                let Some(v) = e.at("keyValues3Data/values") else { continue };
                let text = |key: &str| v.get(key).and_then(Value::text).unwrap_or_default().to_string();
                let (class, model) = (text("classname"), text("model"));
                let solid = class.starts_with("prop_") || matches!(class.as_str(), "func_brush" | "func_breakable" | "func_button" | "func_door" | "func_door_rotating" | "func_clip_vphysics" | "func_wall" | "func_physbox" | "func_movelinear" | CALLOUT);
                if !solid || model.is_empty() {
                    continue;
                }
                if !models.contains_key(&model) {
                    let name = format!("{model}_c");
                    let file = if own.contains(&name) { own.read(&name)? } else if game.contains(&name) { game.read(&name)? } else { Vec::new() };
                    let shape = if file.is_empty() { None } else { physics(&file).with_context(|| format!("reading {name}"))? };
                    models.insert(model.clone(), shape);
                }
                let Some(shape) = &models[&model] else { continue };
                let vector = |key: &str, or: f64| v.get(key).and_then(Value::vector).unwrap_or([or; 3]);
                let number_of = |key: &str| v.get(key).and_then(Value::number);
                let part = Part {
                    name: text(if class == CALLOUT { "place_name" } else { "targetname" }),
                    solid: number_of("solid").or_else(|| number_of("Solidity")).map(|n| n as i64),
                    starts_off: number_of("StartDisabled").is_some_and(|n| n != 0.0),
                    spawnflags: number_of("spawnflags").unwrap_or(0.0) as i64,
                    entity: Some(number),
                    class,
                    model: model.clone(),
                    ..Part::default()
                };
                let place = Place::new(vector("angles", 0.0), vector("scales", 1.0), vector("origin", 0.0));
                out.add(shape, &place, &part).with_context(|| format!("placing {model}"))?;
            }
        }
        ensure!(!out.triangles.is_empty() || !out.hulls.is_empty(), "{map} has no shapes");
        Ok(out)
    }

    fn add(&mut self, physics: &Value, place: &Place, entity: &Part) -> Result<()> {
        let attributes = physics.get("m_collisionAttributes").map_or(&[][..], Value::list);
        let surfaces = physics.get("m_surfacePropertyHashes").map_or(&[][..], Value::list);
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
                let list = a.and_then(|a| a.get(name)).map_or(&[][..], Value::list);
                list.iter().filter_map(Value::text).collect::<Vec<_>>().join(",")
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
        for shape in physics.get("m_parts").map_or(&[][..], Value::list) {
            for h in shape.at("m_rnShape/m_hulls").map_or(&[][..], Value::list) {
                let tag = part(h, None)?;
                self.hulls.push((tag, hull(h.get("m_Hull").context("a hull has no shape")?, place)?));
            }
            for m in shape.at("m_rnShape/m_meshes").map_or(&[][..], Value::list) {
                let mesh = m.get("m_Mesh").context("a mesh has no shape")?;
                let corners: Vec<Vec3> =
                    points(mesh.get("m_Vertices").and_then(Value::blob).context("a mesh has no corners")?).into_iter().map(|p| place.point(p)).collect();
                let materials = mesh.get("m_Materials").map_or(&[][..], Value::list);
                let triangles = mesh.get("m_Triangles").and_then(Value::blob).context("a mesh has no triangles")?;
                for (i, t) in triangles.chunks_exact(12).enumerate() {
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
        b.build()
    }

    /// The map's own name for a place, such as `TSpawn`: of the nearest volume
    /// that has one, at most `reach` away.
    pub fn callout(&self, at: Vec3, reach: f64) -> Option<&str> {
        let away = |h: &Hull| {
            let beyond = |n: &Vec3| crate::dot(*n, at) - h.corners.iter().map(|c| crate::dot(*n, *c)).fold(f64::NEG_INFINITY, f64::max);
            h.normals.iter().map(beyond).fold(0.0, f64::max)
        };
        let named = self.hulls.iter().filter(|(t, _)| self.parts[usize::from(*t)].class == CALLOUT);
        let (tag, far) = named.map(|(t, h)| (*t, away(h))).min_by(|a, b| a.1.total_cmp(&b.1))?;
        (far <= reach).then(|| self.parts[usize::from(tag)].name.as_str())
    }

    /// How many hulls and triangles each part has.
    pub fn counts(&self) -> Vec<(usize, usize)> {
        let mut out = vec![(0, 0); self.parts.len()];
        self.hulls.iter().for_each(|(t, _)| out[usize::from(*t)].0 += 1);
        self.triangles.iter().for_each(|(t, _)| out[usize::from(*t)].1 += 1);
        out
    }
}

/// A hull as the game stores it: half-edges of next, twin, origin and face.
fn hull(h: &Value, place: &Place) -> Result<Hull> {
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
