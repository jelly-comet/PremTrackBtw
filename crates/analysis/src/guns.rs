//! Numbers per weapon, and sprays: how a player's aim moved through each of
//! their sprays, and how far recoil pushes each bullet of a weapon's spray.
//!
//! The game reports the recoil of every bullet that hits (`bullet_damage`:
//! `aim_punch` and `recoil_index`). A bullet flies along the view angles
//! plus that punch, so a perfect spray moves the aim by minus the punch:
//! averaged over many sprays, the punch per bullet is the weapon's pattern,
//! and the aim's movement per bullet is the player's answer to it.

use std::collections::HashMap;

use awpy::{Damage, GameEvent, Shot};
use serde::{Deserialize, Serialize};

use crate::engagements::wrap_degrees;
use crate::weapons::{self, short_name as name};

/// Sprays shorter than this aren't followed: recoil has barely started.
const SPRAY_MIN_BULLETS: usize = 4;
/// A spray is cut where the aim jumps further than this, in degrees,
/// between two bullets: the player turned to another target.
const SWITCH_DEGREES: f32 = 8.0;
/// A hit whose recoil index is further than this from a whole bullet had
/// its recoil partly recover (a pause in the spray), so it is left out.
const INDEX_TOLERANCE: f32 = 0.25;

/// Bullet hits by where they landed. The neck counts with the chest.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct BodyHits {
    pub head: u32,
    pub chest: u32,
    pub stomach: u32,
    pub arms: u32,
    pub legs: u32,
}

impl BodyHits {
    pub fn add_hit(&mut self, hitgroup: &str) {
        match hitgroup {
            "head" => self.head += 1,
            "chest" | "neck" => self.chest += 1,
            "stomach" => self.stomach += 1,
            "left_arm" | "right_arm" => self.arms += 1,
            "left_leg" | "right_leg" => self.legs += 1,
            _ => {}
        }
    }

    pub fn total(&self) -> u32 {
        self.head + self.chest + self.stomach + self.arms + self.legs
    }

    fn add(&mut self, o: &BodyHits) {
        self.head += o.head;
        self.chest += o.chest;
        self.stomach += o.stomach;
        self.arms += o.arms;
        self.legs += o.legs;
    }
}

/// One player's numbers with one gun in one match (or several, added up).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct WeaponStats {
    /// Short name, as [`name`] gives it.
    pub weapon: String,
    pub kills: u32,
    pub headshot_kills: u32,
    pub shots: u32,
    /// Shots that hit someone.
    pub hits: u32,
    /// Health taken from enemies and teammates.
    pub damage: u32,
    pub body: BodyHits,
}

impl WeaponStats {
    fn add(&mut self, o: &WeaponStats) {
        self.kills += o.kills;
        self.headshot_kills += o.headshot_kills;
        self.shots += o.shots;
        self.hits += o.hits;
        self.damage += o.damage;
        self.body.add(&o.body);
    }

    /// Add `from` to the numbers of the same gun in `into`.
    pub fn merge(into: &mut Vec<WeaponStats>, from: &[WeaponStats]) {
        for w in from {
            match into.iter_mut().find(|o| o.weapon == w.weapon) {
                Some(o) => o.add(w),
                None => into.push(w.clone()),
            }
        }
    }

    /// Most kills first, then most shots.
    pub fn sort(guns: &mut [WeaponStats]) {
        guns.sort_by(|a, b| b.kills.cmp(&a.kills).then(b.shots.cmp(&a.shots)).then_with(|| a.weapon.cmp(&b.weapon)));
    }
}

/// Sums over sprays for one bullet: how many sprays reached it, and their
/// offsets added up, in degrees (pitch down and yaw left are positive, as
/// the game's angles are).
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct TracePoint {
    pub n: u32,
    pub pitch: f32,
    pub yaw: f32,
}

impl TracePoint {
    fn add(&mut self, o: TracePoint) {
        self.n += o.n;
        self.pitch += o.pitch;
        self.yaw += o.yaw;
    }
}

/// Offsets per bullet of one weapon's sprays, summed so traces from
/// several matches add up. Bullet 0 is the first of a spray. A player's
/// sprays are followed from their first bullet without a gap, so their
/// counts never grow from one bullet to the next; a pattern's come from
/// hits and can have gaps.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Trace {
    pub weapon: String,
    pub bullets: Vec<TracePoint>,
}

impl Trace {
    fn add_point(&mut self, bullet: usize, point: TracePoint) {
        if self.bullets.len() <= bullet {
            self.bullets.resize(bullet + 1, TracePoint::default());
        }
        self.bullets[bullet].add(point);
    }

    /// The mean offset `(pitch, yaw)` of a bullet, when at least `min` sprays reached it.
    pub fn mean(&self, bullet: usize, min: u32) -> Option<(f32, f32)> {
        let p = self.bullets.get(bullet).filter(|p| p.n >= min.max(1))?;
        Some((p.pitch / p.n as f32, p.yaw / p.n as f32))
    }

    /// Sprays followed: those that reached the first bullet.
    pub fn sprays(&self) -> u32 {
        self.bullets.first().map_or(0, |p| p.n)
    }

    /// The trace of `weapon` in `traces`, added when there is none yet.
    fn of<'a>(traces: &'a mut Vec<Trace>, weapon: &str) -> &'a mut Trace {
        match traces.iter().position(|t| t.weapon == weapon) {
            Some(i) => &mut traces[i],
            None => {
                traces.push(Trace { weapon: weapon.to_string(), bullets: Vec::new() });
                traces.last_mut().expect("just pushed")
            }
        }
    }

    /// Add `from` to the traces of the same weapon in `into`.
    pub fn merge(into: &mut Vec<Trace>, from: &[Trace]) {
        for t in from {
            let mine = Trace::of(into, &t.weapon);
            for (bullet, p) in t.bullets.iter().enumerate() {
                mine.add_point(bullet, *p);
            }
        }
    }
}

/// How one player's aim moved through their sprays with automatic guns:
/// per bullet, the view angles minus those at the spray's first bullet.
/// `shots` are the player's gun shots in tick order; `spray_gap` is the
/// most ticks between two bullets of a spray.
pub fn sprays(shots: &[&Shot], spray_gap: i32) -> Vec<Trace> {
    let mut traces: Vec<Trace> = Vec::new();
    let mut start = 0;
    for i in 1..=shots.len() {
        let ends = i == shots.len()
            || shots[i].tick - shots[i - 1].tick > spray_gap
            || shots[i].weapon != shots[i - 1].weapon;
        if ends {
            follow(&mut traces, &shots[start..i]);
            start = i;
        }
    }
    traces
}

/// Add one run of shots with one weapon to its trace, if it is a spray.
fn follow(traces: &mut Vec<Trace>, run: &[&Shot]) {
    if run.len() < SPRAY_MIN_BULLETS || !weapons::is_automatic(&run[0].weapon) {
        return;
    }
    let (Some(p0), Some(y0)) = (run[0].pitch, run[0].yaw) else { return };
    let mut points = Vec::new();
    let mut last = (p0, y0);
    for s in run.iter().take(weapons::magazine(&run[0].weapon)) {
        let (Some(p), Some(y)) = (s.pitch, s.yaw) else { break };
        if (p - last.0).abs() > SWITCH_DEGREES || wrap_degrees(y - last.1).abs() > SWITCH_DEGREES {
            break;
        }
        last = (p, y);
        points.push(TracePoint { n: 1, pitch: p - p0, yaw: wrap_degrees(y - y0) });
    }
    // Cut short by a switch, what is left may be no spray.
    if points.len() < SPRAY_MIN_BULLETS {
        return;
    }
    let trace = Trace::of(traces, name(&run[0].weapon));
    for (bullet, point) in points.into_iter().enumerate() {
        trace.add_point(bullet, point);
    }
}

/// Each automatic gun's recoil per bullet, from every hit in the match
/// (anyone's): the aim punch the game reports with the hit. Hits carry no
/// weapon, so it comes from the `player_hurt` of the same shot, as awpy's
/// `damages` name it: the event itself says `m4a1` for both M4s. awpy has
/// one damage per `player_hurt`, in order; if that ever stops holding,
/// there is no pattern rather than a wrong one.
pub fn patterns(events: &[GameEvent], damages: &[Damage]) -> Vec<Trace> {
    fn key<'a>(e: &'a GameEvent, k: &str) -> Option<&'a str> {
        e.keys.iter().find(|(n, _)| n == k).map(|(_, v)| v.as_str())
    }
    let float = |e: &GameEvent, k: &str| key(e, k).and_then(|v| v.parse::<f32>().ok());
    let hurts: Vec<&GameEvent> = events.iter().filter(|e| e.name == "player_hurt").collect();
    if hurts.len() != damages.len() || hurts.iter().zip(damages).any(|(e, d)| e.tick != d.tick) {
        return Vec::new();
    }
    // A shot's weapon, by its tick and shooter.
    let weapon: HashMap<(i32, &str), &str> =
        hurts.iter().zip(damages).filter_map(|(e, d)| Some(((e.tick, key(e, "attacker")?), d.weapon.as_str()))).collect();
    let mut traces: Vec<Trace> = Vec::new();
    for e in events.iter().filter(|e| e.name == "bullet_damage") {
        let Some(attacker) = key(e, "attacker") else { continue };
        let Some(weapon) = weapon.get(&(e.tick, attacker)).map(|w| name(w)) else { continue };
        let (Some(index), Some(pitch), Some(yaw)) = (float(e, "recoil_index"), float(e, "aim_punch_x"), float(e, "aim_punch_y")) else {
            continue;
        };
        let bullet = index.round();
        let past_magazine = bullet >= weapons::magazine(weapon) as f32;
        if !weapons::is_automatic(weapon) || (index - bullet).abs() > INDEX_TOLERANCE || bullet < 0.0 || past_magazine {
            continue;
        }
        Trace::of(&mut traces, weapon).add_point(bullet as usize, TracePoint { n: 1, pitch, yaw });
    }
    traces
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shot(tick: i32, weapon: &str, pitch: f32, yaw: f32) -> Shot {
        Shot { tick, weapon: weapon.into(), pitch: Some(pitch), yaw: Some(yaw), ..Default::default() }
    }

    #[test]
    fn a_spray_is_the_aims_movement_from_its_first_bullet() {
        let shots = [
            shot(0, "weapon_ak47", 1.0, 179.0),
            shot(6, "weapon_ak47", 1.5, -179.5),
            shot(12, "weapon_ak47", 2.5, -179.0),
            shot(18, "weapon_ak47", 3.5, 179.5),
            // Too long a pause: a new spray, too short to follow.
            shot(60, "weapon_ak47", 0.0, 0.0),
            // A pistol never sprays.
            shot(100, "weapon_glock", 0.0, 0.0),
        ];
        let shots: Vec<&Shot> = shots.iter().collect();
        let traces = sprays(&shots, 10);
        assert_eq!(traces.len(), 1);
        let ak = &traces[0];
        assert_eq!((ak.weapon.as_str(), ak.sprays()), ("ak47", 1));
        assert_eq!(ak.mean(0, 1), Some((0.0, 0.0)));
        assert_eq!(ak.mean(1, 1), Some((0.5, 1.5)), "the yaw wraps around 180");
        assert_eq!(ak.mean(3, 1), Some((2.5, 0.5)));
        assert_eq!(ak.mean(3, 2), None, "one spray is fewer than asked for");
    }

    #[test]
    fn a_spray_ends_where_the_aim_jumps_to_another_target() {
        let shots: Vec<Shot> = (0..6).map(|i| shot(i * 6, "weapon_m4a1_silencer", 0.0, if i >= 4 { 20.0 } else { i as f32 })).collect();
        let shots: Vec<&Shot> = shots.iter().collect();
        let t = &sprays(&shots, 10)[0];
        assert_eq!(t.bullets.len(), 4);

        // Cut after its second bullet, nothing is left to follow.
        let shots: Vec<Shot> = (0..6).map(|i| shot(i * 6, "weapon_ak47", 0.0, if i >= 2 { 20.0 } else { 0.0 })).collect();
        let shots: Vec<&Shot> = shots.iter().collect();
        assert!(sprays(&shots, 10).is_empty());
    }

    #[test]
    fn traces_of_a_weapon_add_up() {
        let mut all = vec![Trace { weapon: "ak47".into(), bullets: vec![TracePoint { n: 1, pitch: 1.0, yaw: 0.0 }] }];
        Trace::merge(&mut all, &[
            Trace { weapon: "ak47".into(), bullets: vec![TracePoint { n: 1, pitch: 3.0, yaw: 2.0 }, TracePoint { n: 1, pitch: 1.0, yaw: 1.0 }] },
            Trace { weapon: "m4a1".into(), bullets: vec![TracePoint { n: 2, pitch: 0.0, yaw: 0.0 }] },
        ]);
        assert_eq!(all.len(), 2);
        assert_eq!(all[0].mean(0, 1), Some((2.0, 1.0)));
        assert_eq!(all[0].mean(1, 1), Some((1.0, 1.0)));
    }

    #[test]
    fn patterns_take_the_weapon_from_the_same_shots_hurt() {
        let damage = |weapon: &str| Damage { tick: 10, weapon: weapon.into(), ..Default::default() };
        let ev = |name: &str, keys: &[(&str, &str)]| GameEvent {
            tick: 10,
            name: name.into(),
            msg_type: 0,
            keys: keys.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect(),
            payload: Vec::new(),
        };
        let events = [
            ev("player_hurt", &[("attacker", "2"), ("userid", "5"), ("weapon", "ak47")]),
            ev("bullet_damage", &[("attacker", "2"), ("victim", "5"), ("recoil_index", "3.1"), ("aim_punch_x", "-2"), ("aim_punch_y", "0.5")]),
            // Recoil partly recovered: left out.
            ev("bullet_damage", &[("attacker", "2"), ("victim", "5"), ("recoil_index", "4.5"), ("aim_punch_x", "-9"), ("aim_punch_y", "9")]),
            // No hurt to take the weapon from.
            ev("bullet_damage", &[("attacker", "3"), ("victim", "5"), ("recoil_index", "3"), ("aim_punch_x", "-9"), ("aim_punch_y", "9")]),
        ];
        let p = patterns(&events, &[damage("ak47")]);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].mean(3, 1), Some((-2.0, 0.5)));
        assert_eq!(p[0].bullets.iter().map(|b| b.n).sum::<u32>(), 1);

        // The event says m4a1 for an M4A1-S: awpy's row says which.
        let mut m4 = events[..2].to_vec();
        m4[0].keys[2].1 = "m4a1".into();
        assert_eq!(patterns(&m4, &[damage("m4a1_silencer")])[0].weapon, "m4a1_silencer");
        assert!(patterns(&events, &[]).is_empty(), "no damage rows to name the weapons");
    }
}
