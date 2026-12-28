//! What was around a grenade in a demo: the players, the fires, the doors and
//! the glass, as a throw dump has them (`examples/throw_dump.rs` in
//! `cs2-analysis`).

use std::collections::HashMap;

use serde_json::Value;

use crate::flight::{self, Around, HALF, Kind, Met, Player, State};
use crate::solid::Tree;
use crate::world::{Door, Shapes, there};
use crate::{Vec3, sub};

/// A window stays for the flight that breaks it, even if that comes to it a
/// little late.
const LATE: i64 = 2;
/// How long a fire burns at most, in ticks.
const BURNS: i64 = 448;

pub fn vector(v: &Value) -> Option<Vec3> {
    let a = v.as_array()?;
    Some([a.first()?.as_f64()?, a.get(1)?.as_f64()?, a.get(2)?.as_f64()?])
}

/// A column of a table in a dump: a list, or one value for all `n` rows.
pub fn column(t: &Value, name: &str, n: usize) -> Vec<f64> {
    let of = |v: &Value| v.as_f64().unwrap_or(f64::NAN);
    match &t[name] {
        Value::Array(a) => a.iter().map(of).collect(),
        v => vec![of(v); n],
    }
}

/// When the map's doors, glass and props were there in one demo.
pub struct Things<'a> {
    /// The map for a point instead of a grenade, to look past walls.
    thin: &'a Tree,
    /// For each of the map's parts that isn't always there, from when to when it was.
    spans: HashMap<u16, Vec<(i64, i64)>>,
    /// The doors from a tick on, for as long as nothing about them changes.
    doors: Vec<(i64, Tree)>,
}

impl<'a> Things<'a> {
    /// From the header of a dump. Entities are the same if they are at the same place.
    pub fn new(header: &Value, shapes: &Shapes, thin: &'a Tree) -> Self {
        let mut spans: HashMap<u16, Vec<(i64, i64)>> = HashMap::new();
        // Ticks at which a door came, turned, broke or went, and what it was from then on.
        let mut turns: Vec<(i64, i64, Option<Door>)> = Vec::new();
        let near = |a: Vec3, b: Vec3| (0..3).all(|i| (a[i] - b[i]).abs() < 1.0);
        let mut done = Vec::new();
        for (tag, part) in (0u16..).zip(&shapes.parts) {
            let Some(entity) = part.entity else { continue };
            let door = part.class == "prop_door_rotating";
            if !there(part) {
                continue;
            }
            let mine = spans.entry(tag).or_default();
            for thing in header["things"].as_array().into_iter().flatten() {
                let Some(at) = vector(&thing["state"]["at"]) else { continue };
                if !near(at, part.at) || (thing["class"] == "CPropDoorRotating") != door {
                    continue;
                }
                let of = |v: &Value| Some((v.get(0)?.as_i64()?, v.get(1)?.as_i64()?));
                let there: Vec<(i64, i64)> = thing["spans"].as_array().into_iter().flatten().filter_map(of).collect();
                if !door {
                    mine.extend(there);
                    continue;
                }
                if done.contains(&(entity, thing["entity"].as_i64(), there.first().copied())) {
                    continue;
                }
                done.push((entity, thing["entity"].as_i64(), there.first().copied()));
                let id = done.len() as i64;
                let mut now = Door { entity, at, angles: vector(&thing["state"]["angles"]).unwrap_or(part.angles), damage: 0 };
                let mut states = vec![(i64::MIN, now)];
                for change in thing["changes"].as_array().into_iter().flatten() {
                    match change[1].as_str() {
                        Some("angles") => now.angles = vector(&change[2]).unwrap_or(now.angles),
                        // It has another model for each stage of its damage.
                        Some("model") => now.damage += 1,
                        _ => continue,
                    }
                    states.extend(change[0].as_i64().map(|tick| (tick, now)));
                }
                for (from, to) in there {
                    let first = states.partition_point(|s| s.0 <= from) - 1;
                    turns.push((from, id, Some(states[first].1)));
                    turns.extend(states[first + 1..].iter().filter(|s| s.0 <= to).map(|(tick, d)| (*tick, id, Some(*d))));
                    turns.push((to + 1, id, None));
                }
            }
        }
        turns.sort_by_key(|t| (t.0, t.2.is_some()));
        let mut now: Vec<(i64, Door)> = Vec::new();
        let mut doors: Vec<(i64, Tree)> = Vec::new();
        for (i, (tick, id, door)) in turns.iter().enumerate() {
            now.retain(|n| n.0 != *id);
            now.extend(door.map(|d| (*id, d)));
            if turns.get(i + 1).is_none_or(|next| next.0 != *tick) {
                let all: Vec<Door> = now.iter().map(|n| n.1).collect();
                doors.push((*tick, shapes.moved(HALF, &all)));
            }
        }
        Self { thin, spans, doors }
    }

    fn there(&self, tick: i64, tag: u16) -> bool {
        self.spans.get(&tag).is_none_or(|s| s.iter().any(|(from, to)| (*from..=to + LATE).contains(&tick)))
    }

    fn doors(&self, tick: i64) -> Option<&Tree> {
        let i = self.doors.partition_point(|d| d.0 <= tick);
        self.doors.get(i.checked_sub(1)?).map(|d| &d.1).filter(|t| !t.is_empty())
    }
}

/// One fire: from when to when it burns, and its flames from a tick on.
struct Fire {
    from: i64,
    to: i64,
    flames: Vec<(i64, Vec<Vec3>)>,
}

impl Fire {
    fn new(fire: &Value) -> Option<Self> {
        let from = fire["start"].as_i64()?;
        let out = fire["events"].as_array().into_iter().flatten().filter(|e| e["name"] != "inferno_startburn").filter_map(|e| e["tick"].as_i64()).min();
        let to = out.or(fire["end"].as_i64())?.min(from + BURNS);
        let lit = |f: &Value| {
            let burning = f["burning"].as_array()?.iter().zip(f["positions"].as_array()?);
            Some((f["tick"].as_i64()?, burning.filter(|(b, _)| **b == Value::Bool(true)).filter_map(|(_, p)| vector(p)).collect()))
        };
        Some(Self { from, to, flames: fire["flames"].as_array()?.iter().filter_map(lit).collect() })
    }

    fn burning(&self, tick: i64) -> &[Vec3] {
        if !(self.from..self.to).contains(&tick) {
            return &[];
        }
        let i = self.flames.partition_point(|f| f.0 <= tick);
        i.checked_sub(1).map_or(&[], |i| &self.flames[i].1)
    }
}

/// The fires of one demo.
pub struct Fires(Vec<Fire>);

impl Fires {
    pub fn new(header: &Value, throws: &[Value]) -> Self {
        let stray = header["stray_fires"].as_array().into_iter().flatten();
        let mut all: Vec<Fire> = throws.iter().map(|t| &t["fire"]).chain(stray).filter_map(Fire::new).collect();
        all.sort_by_key(|f| f.from);
        Self(all)
    }
}

/// What was around one throw, tick by tick.
pub struct Moment<'a> {
    things: &'a Things<'a>,
    /// The demo's tick before the grenade's first.
    start: i64,
    enemies: Vec<Vec<Player>>,
    flames: Vec<Vec<Vec3>>,
}

impl<'a> Moment<'a> {
    pub fn new(things: &'a Things<'a>, fires: &Fires, throw: &Value) -> Option<Self> {
        let start = throw["path"]["tick"].get(0)?.as_i64()? - 1;
        let table = &throw["players"];
        let ticks: Vec<i64> = table["tick"].as_array().into_iter().flatten().filter_map(Value::as_i64).collect();
        let last = ticks.last().copied().unwrap_or(start);
        let ticks_of = |name: &str| column(table, name, ticks.len());
        let (x, y, z, duck, player) = (ticks_of("x"), ticks_of("y"), ticks_of("z"), ticks_of("duck"), ticks_of("player"));
        let side = |i: usize| match &table["side"] {
            Value::Array(a) => a.get(i).and_then(Value::as_str),
            v => v.as_str(),
        };
        // Each enemy's rows, to fill in the ticks between them.
        let mut rows: HashMap<i64, Vec<usize>> = HashMap::new();
        for (i, id) in player.iter().enumerate() {
            if *id >= 0.0 && side(i).is_some() && side(i) != throw["side"].as_str() {
                rows.entry(*id as i64).or_default().push(i);
            }
        }
        let count = usize::try_from(last - start).ok()? + 1;
        let mut enemies = vec![Vec::new(); count];
        let mut rows: Vec<_> = rows.into_iter().collect();
        rows.sort_unstable_by_key(|r| r.0);
        for (_, rows) in rows {
            let mut low = false;
            for (k, &a) in rows.iter().enumerate() {
                let b = rows.get(k + 1).copied().filter(|b| ticks[*b] - ticks[a] <= 4).unwrap_or(a);
                // Who ducks stays tall until all the way down, and is tall again early on the way up.
                low = duck[a] >= 1.0 || low && duck[a] > 0.75;
                for tick in ticks[a]..ticks[b].max(ticks[a] + 1) {
                    let part = (tick - ticks[a]) as f64 / (ticks[b] - ticks[a]).max(1) as f64;
                    let feet = [&x, &y, &z].map(|c| c[a] + (c[b] - c[a]) * part);
                    if let Some(all) = enemies.get_mut((tick - start) as usize) {
                        all.push(Player { feet, tall: if low { 54.0 } else { 72.0 } });
                    }
                }
            }
        }
        let flames = (0..count as i64).map(|k| fires.0.iter().flat_map(|f| f.burning(start + k)).copied().collect()).collect();
        Some(Self { things, start, enemies, flames })
    }
}

impl Around for Moment<'_> {
    fn there(&self, tick: u32, tag: u16) -> bool {
        self.things.there(self.start + i64::from(tick) - 1, tag)
    }

    fn moved(&self, tick: u32) -> Option<&Tree> {
        self.things.doors(self.start + i64::from(tick))
    }

    fn enemies(&self, tick: u32) -> &[Player] {
        self.enemies.get(tick as usize).map_or(&[], Vec::as_slice)
    }

    fn flames(&self, tick: u32) -> &[Vec3] {
        self.flames.get(tick as usize).map_or(&[], Vec::as_slice)
    }

    fn sees(&self, from: Vec3, to: Vec3) -> bool {
        self.things.thin.sweep(from, sub(to, from), |_| true).is_none()
    }
}

/// Where a bottle hits ground in the two ticks after the last of its path, which
/// is `n` rows of tick, place and speed.
pub fn burst(tree: &Tree, around: &Moment, c: &[Vec<f64>], n: usize) -> Option<Vec3> {
    let i = n - 1;
    let mut s = State { at: [c[1][i], c[2][i], c[3][i]], speed: [c[4][i], c[5][i], c[6][i]] };
    let (mut met, mut at) = (Met::default(), None);
    for tick in 1..=2 {
        let tick = (c[0][i] - c[0][0]) as u32 + 1 + tick;
        flight::advance(tree, around, Kind::Fire, tick, &mut s, &mut met, |hit, before, _| {
            if hit.normal[2] >= flight::FIRE_GROUND {
                at = at.or(Some(before.at));
            }
        });
    }
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solid::Builder;
    use serde_json::json;

    fn moment(throw: &Value, fires: &Fires, look: impl Fn(&Moment)) {
        let thin = Builder::new([0.0; 3]).build();
        let things = Things { thin: &thin, spans: HashMap::from([(4, vec![(0, 105)])]), doors: Vec::new() };
        look(&Moment::new(&things, fires, throw).unwrap());
    }

    #[test]
    fn enemies_are_placed_between_their_rows_and_ducked_when_all_the_way_down() {
        let throw = json!({
            "side": "T",
            "path": { "tick": [100, 101] },
            "players": {
                "tick": [100, 100, 104, 104, 108],
                "player": [1, 2, 1, 2, 1],
                "side": ["CT", "T", "CT", "T", "CT"],
                "x": [0.0, 500.0, 8.0, 500.0, 8.0], "y": 0.0, "z": 0.0,
                "duck": [0.9, 0.0, 1.0, 0.0, 0.7],
            },
        });
        moment(&throw, &Fires(Vec::new()), |m| {
            // The first tick of the flight is the path's first.
            assert_eq!(m.enemies(1), [Player { feet: [0.0; 3], tall: 72.0 }]);
            assert_eq!(m.enemies(3), [Player { feet: [4.0, 0.0, 0.0], tall: 72.0 }]);
            assert_eq!(m.enemies(5)[0].tall, 54.0);
            assert_eq!(m.enemies(9)[0].tall, 72.0);
            assert!(m.enemies(50).is_empty());
            // A pane that went at 105 is there for one that comes 2 ticks late.
            assert!(m.there(9, 4) && !m.there(10, 4) && m.there(10, 5));
        });
    }

    #[test]
    fn a_fire_burns_until_it_is_put_out() {
        let fire = json!({ "start": 101, "end": 900, "events": [{ "name": "inferno_startburn", "tick": 101 }, { "name": "inferno_extinguish", "tick": 106 }],
            "flames": [{ "tick": 101, "burning": [true, false], "positions": [[1.0, 2.0, 3.0], [9.0, 9.0, 9.0]] }] });
        let throw = json!({ "path": { "tick": [100] }, "side": "T",
            "players": { "tick": [100, 110], "player": 1, "side": "T", "x": 0.0, "y": 0.0, "z": 0.0, "duck": 0.0 } });
        moment(&throw, &Fires::new(&json!({}), &[json!({ "fire": fire })]), |m| {
            assert!(m.flames(1).is_empty());
            assert_eq!(m.flames(2), [[1.0, 2.0, 3.0]]);
            assert!(m.flames(6).len() == 1 && m.flames(7).is_empty());
        });
    }
}
