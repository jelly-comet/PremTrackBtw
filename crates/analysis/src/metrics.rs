//! Per-player aim, movement, utility and death metrics computed on top of
//! awpy's event rows and player snapshots.

use std::collections::HashMap;

use awpy::{Blind, Damage, Kill, PlayerState, Shot};
use serde::{Deserialize, Serialize};

use crate::angles::{Contact, Heading};
use crate::engagements::Sighting;
use crate::guns;
use crate::timeline;
use crate::weapons::{self, Grenade, Kind};

/// Shots further apart than this start a new burst; the first shot of a
/// burst is the one a good player lands with crosshair placement alone.
const BURST_GAP_SECONDS: f32 = 0.5;
/// A damage event counts as the hit of the latest shot fired at most this
/// long before it.
const HIT_WINDOW_SECONDS: f32 = 0.1;
/// Consecutive shots at most this far apart form one spray. Full-auto guns
/// fire every 0.06–0.11 s, so wider gaps are taps or spam, not a spray.
const SPRAY_GAP_SECONDS: f32 = 0.15;
/// Bullets from this one on are judged as spray control (recoil has kicked in).
const SPRAY_FROM_BULLET: u32 = 4;
/// A shot this soon after an enemy comes into view counts as the reaction.
const REACTION_WINDOW_SECONDS: f32 = 1.5;
/// Damage this soon after an enemy comes into view counts for time to damage.
const TTD_WINDOW_SECONDS: f32 = 3.0;
/// Gun damage this soon after a line opens makes it a fight.
const FIGHT_WINDOW_SECONDS: f32 = 3.0;
/// Crosshair within this many degrees of the head counts as well placed.
pub const GOOD_PLACEMENT_DEGREES: f32 = 5.0;
/// Flashes blinding an enemy for less than this are near-useless.
pub const USEFUL_BLIND_SECONDS: f32 = 1.1;
/// A teammate this close, in game units (about 15 m), can be expected to trade a death.
pub const TRADE_DISTANCE: f32 = 800.0;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AimStats {
    pub shots_fired: u32,
    pub shots_hit: u32,
    pub accuracy_pct: f32,
    /// First shots of a burst (no earlier shot within half a second).
    pub first_shots: u32,
    pub first_shots_hit: u32,
    pub first_shot_accuracy_pct: f32,
    /// Bullet hits, counting each damage event (shotgun pellets count once per victim).
    pub bullet_hits: u32,
    pub head_hits: u32,
    pub head_hit_pct: f32,
    /// Average distance to the victim on gun kills, in game units (1 m ≈ 52 units).
    pub avg_kill_distance: f32,
    /// Bullets from the 4th on in a continuous spray with an automatic weapon.
    pub spray_shots: u32,
    pub spray_hits: u32,
    pub spray_accuracy_pct: f32,
    /// Sprays that reached the 4th bullet.
    pub sprays: u32,
    /// Shots fired with an enemy in view (needs the map's mesh).
    pub spotted_shots: u32,
    pub spotted_hits: u32,
    pub spotted_accuracy_pct: f32,
    /// Kills per weapon, most-used first.
    pub kills_by_weapon: Vec<(String, u32)>,
    /// Numbers per gun, most kills first (analysis version 13 on).
    pub weapons: Vec<guns::WeaponStats>,
    /// How the aim moved through sprays with each automatic gun.
    pub spray_traces: Vec<guns::Trace>,
}

/// What happens when an enemy comes into view (see [`crate::engagements`]).
/// Only covers enemies the game marked as spotted, which misses wallbangs
/// and some very quick peeks.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct EngagementStats {
    /// Times an enemy came into view during a live round.
    pub sightings: u32,
    /// Median angle between crosshair and enemy head at that moment, in degrees.
    pub crosshair_median_deg: f32,
    /// Sightings with the crosshair within [`GOOD_PLACEMENT_DEGREES`] of the head.
    pub crosshair_good: u32,
    pub crosshair_good_pct: f32,
    /// Median vertical offset in degrees: positive when the crosshair sits below head height.
    pub crosshair_below_median_deg: f32,
    /// Sightings followed by a shot within 1.5 s, and the median delay.
    pub reactions: u32,
    pub reaction_median_ms: f32,
    /// Sightings followed by damage to that enemy within 3 s, and the median delay.
    pub damaged: u32,
    pub ttd_median_ms: f32,
}

/// How the player stood when a line to an enemy opened (see [`crate::angles`]).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AngleStats {
    /// Enemies who stepped into view while the player held still, looking their way.
    pub holds: u32,
    /// Of those, the ones with the crosshair within [`GOOD_PLACEMENT_DEGREES`] of the head.
    pub holds_on_angle: u32,
    /// Enemies the player stepped out on, and those with the crosshair as close.
    pub peeks: u32,
    pub peeks_on_angle: u32,
    /// Lines that opened and led to gun damage, either way, within 3 s.
    pub fights: u32,
    /// Of those, the ones with an enemy who wasn't on the player's screen.
    pub unwatched: u32,
    /// Of the fights, the ones begun in view of another enemy too.
    pub exposed: u32,
    /// Of the fights, the ones the player was moving in as they began, with
    /// the enemy on screen, and of those the ones moving across the enemy's view.
    pub moving_fights: u32,
    pub across: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct MovementStats {
    /// Gun shots that had a player snapshot to judge.
    pub shots_checked: u32,
    /// Shots fired faster than 34% of the weapon's max speed (inaccurate).
    pub moving_shots: u32,
    pub moving_shot_pct: f32,
    /// Same, for first shots of a burst only: the clearest counter-strafe signal.
    pub first_shots_checked: u32,
    pub moving_first_shots: u32,
    pub moving_first_shot_pct: f32,
    /// Rifle shots with an enemy in view, not crouched, and those of them slow
    /// enough to be accurate: counter-strafing as Leetify's glossary defines
    /// it (analysis version 21 on).
    pub strafe_shots: u32,
    pub stopped_shots: u32,
    pub airborne_shots: u32,
    pub airborne_shot_pct: f32,
    pub crouched_shots: u32,
    pub crouched_shot_pct: f32,
    /// Average horizontal speed when firing, in units per second.
    pub avg_speed_at_shot: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct UtilityStats {
    pub flashes_thrown: u32,
    pub smokes_thrown: u32,
    pub he_thrown: u32,
    pub fire_thrown: u32,
    pub decoys_thrown: u32,
    pub grenades_per_round: f32,
    pub enemies_flashed: u32,
    /// Enemy blinds of at least [`USEFUL_BLIND_SECONDS`].
    pub enemies_flashed_long: u32,
    pub enemies_flashed_per_flash: f32,
    pub enemy_blind_seconds: f32,
    pub teammates_flashed: u32,
    pub team_blind_seconds: f32,
    pub self_flashes: u32,
    pub flash_assists: u32,
    /// Flashes that blinded an enemy who was killed by your team while blind.
    pub flashes_leading_to_kill: u32,
    pub he_damage: i32,
    pub fire_damage: i32,
    /// Value of grenades still held at death, summed over all deaths.
    pub unused_utility_value: i32,
    pub unused_utility_per_death: f32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct DeathStats {
    pub deaths: u32,
    pub traded: u32,
    pub traded_pct: f32,
    /// Deaths while blinded by a flash.
    pub while_blind: u32,
    /// Deaths while reloading.
    pub while_reloading: u32,
    pub headshot_deaths: u32,
}

/// Trading in live rounds, between players within [`TRADE_DISTANCE`] of
/// each other.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct TradeStats {
    /// Teammates killed by an enemy close to you while you were alive.
    pub chances: u32,
    /// Of those, the ones whose killer you killed in time.
    pub kills: u32,
    /// Your deaths to an enemy with a living teammate close by.
    pub tradeable_deaths: u32,
    /// Of those, the ones a teammate traded.
    pub tradeable_deaths_traded: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PlayerMetrics {
    pub rating: crate::rating::RatingStats,
    pub impact: crate::impact::ImpactStats,
    pub aim: AimStats,
    pub trades: TradeStats,
    pub engagements: EngagementStats,
    pub angles: AngleStats,
    pub movement: MovementStats,
    pub utility: UtilityStats,
    pub deaths: DeathStats,
    /// Set apart from the others, from the players' input ([`crate::hand`]).
    pub hand: crate::hand::HandStats,
}

/// Everything the metrics read, borrowed from one parsed demo.
pub struct Inputs<'a> {
    pub tickrate: f32,
    pub kills: &'a [Kill],
    pub damages: &'a [Damage],
    pub blinds: &'a [Blind],
    pub shots: &'a [Shot],
    pub sightings: &'a [Sighting],
    pub contacts: &'a [Contact],
    /// Live part of every round: `(freeze end, round end)` ticks.
    pub live_windows: &'a [(i32, i32)],
    /// Player states keyed by `(tick, steamid)`.
    pub snapshots: &'a HashMap<(i32, u64), PlayerState>,
}

impl Inputs<'_> {
    fn is_live(&self, tick: i32) -> bool {
        timeline::is_live(self.live_windows, tick)
    }

    /// Ticks from `from` to the first gun damage `by` did to `whom`, if within `window`.
    fn gun_damage_after(&self, by: u64, whom: u64, from: i32, window: i32) -> Option<i32> {
        self.damages
            .iter()
            .filter(|d| d.attacker_steamid == Some(by) && d.victim_steamid == Some(whom))
            .filter(|d| (from..=from + window).contains(&d.tick) && weapons::kind(&d.weapon) == Kind::Gun)
            .map(|d| d.tick - from)
            .min()
    }
}

/// The ticks whose player snapshots [`compute`] needs: every gun shot, and
/// the tick before every death (the inventory is dropped on the death tick).
pub fn snapshot_ticks(shots: &[Shot], kills: &[Kill]) -> std::collections::HashSet<i32> {
    shots
        .iter()
        .filter(|s| weapons::kind(&s.weapon) == Kind::Gun)
        .map(|s| s.tick)
        .chain(kills.iter().map(|k| k.tick - 1))
        .collect()
}

pub fn compute(inp: &Inputs, steamid: u64, rounds_played: i32) -> PlayerMetrics {
    let mut m = PlayerMetrics::default();
    aim_and_movement(inp, steamid, &mut m);
    engagements(inp, steamid, &mut m.engagements);
    angles(inp, steamid, &mut m.angles);
    utility(inp, steamid, rounds_played, &mut m.utility);
    deaths(inp, steamid, &mut m.deaths, &mut m.utility);
    trades(inp, steamid, &mut m.trades);
    m
}

fn trades(inp: &Inputs, steamid: u64, t: &mut TradeStats) {
    let close = |a: &PlayerState, b: &PlayerState| {
        timeline::distance(timeline::position(a), timeline::position(b)).is_some_and(|d| d <= TRADE_DISTANCE)
    };
    let roster: std::collections::HashSet<u64> = inp.snapshots.keys().map(|(_, id)| *id).collect();
    let window = (awpy::datasets::TRADE_SECONDS * inp.tickrate).round() as i32;
    // The kill that trades `death`, by `avenger` if given, else by anyone on
    // the victim's side. awpy pairs a revenge kill with one death only, but
    // killing an enemy who just killed two teammates trades them both.
    let traded = |death: &Kill, avenger: Option<u64>| {
        inp.kills.iter().any(|r| {
            r.tick > death.tick
                && r.tick - death.tick <= window
                && r.victim_steamid == death.attacker_steamid
                && r.attacker_side.is_some()
                && r.attacker_side == death.victim_side
                && avenger.is_none_or(|id| r.attacker_steamid == Some(id))
        })
    };
    // Deaths to an enemy, with everyone's state just before.
    for k in inp.kills.iter().filter(|k| inp.is_live(k.tick) && k.attacker_side.is_some() && k.attacker_side != k.victim_side) {
        let (Some(victim), Some(_)) = (k.victim_steamid, k.attacker_steamid) else { continue };
        let at = k.tick - 1;
        let Some(dead) = inp.snapshots.get(&(at, victim)) else { continue };
        if victim == steamid {
            let teammate_close = roster.iter().filter(|id| **id != steamid).any(|id| {
                inp.snapshots.get(&(at, *id)).is_some_and(|s| s.health > 0 && s.side == dead.side && close(s, dead))
            });
            if teammate_close {
                t.tradeable_deaths += 1;
                t.tradeable_deaths_traded += u32::from(traded(k, None));
            }
        } else if let Some(me) = inp.snapshots.get(&(at, steamid))
            && me.health > 0
            && me.side == dead.side
            && close(me, dead)
        {
            t.chances += 1;
            t.kills += u32::from(traded(k, Some(steamid)));
        }
    }
}

pub(crate) fn pct(part: u32, total: u32) -> f32 {
    if total == 0 { 0.0 } else { 100.0 * part as f32 / total as f32 }
}

fn ratio(part: f32, total: f32) -> f32 {
    if total == 0.0 { 0.0 } else { part / total }
}

fn median(mut values: Vec<f32>) -> f32 {
    if values.is_empty() {
        return 0.0;
    }
    values.sort_by(f32::total_cmp);
    let mid = values.len() / 2;
    if values.len() % 2 == 1 { values[mid] } else { (values[mid - 1] + values[mid]) / 2.0 }
}

fn engagements(inp: &Inputs, steamid: u64, e: &mut EngagementStats) {
    let ms_per_tick = 1000.0 / inp.tickrate;
    let reaction_window = (REACTION_WINDOW_SECONDS * inp.tickrate).round() as i32;
    let ttd_window = (TTD_WINDOW_SECONDS * inp.tickrate).round() as i32;

    let mut shot_ticks: Vec<i32> = inp
        .shots
        .iter()
        .filter(|s| s.steamid == Some(steamid) && weapons::kind(&s.weapon) == Kind::Gun)
        .map(|s| s.tick)
        .collect();
    shot_ticks.sort_unstable();
    // Ticks from `from` to the first shot, if within the reaction window.
    let first_shot = |from: i32| {
        let i = shot_ticks.partition_point(|&t| t < from);
        shot_ticks.get(i).map(|&t| t - from).filter(|&d| d <= reaction_window)
    };

    let (mut angles, mut below, mut reactions, mut ttds) = (vec![], vec![], vec![], vec![]);
    for s in inp.sightings.iter().filter(|s| s.observer == steamid && inp.is_live(s.tick)) {
        e.sightings += 1;
        angles.push(s.angle);
        below.push(s.pitch_below);
        e.crosshair_good += u32::from(s.angle <= GOOD_PLACEMENT_DEGREES);
        if let Some(d) = first_shot(s.tick) {
            reactions.push(d as f32 * ms_per_tick);
        }
        if let Some(d) = inp.gun_damage_after(steamid, s.target, s.tick, ttd_window) {
            ttds.push(d as f32 * ms_per_tick);
        }
    }
    e.crosshair_good_pct = pct(e.crosshair_good, e.sightings);
    e.crosshair_median_deg = median(angles);
    e.crosshair_below_median_deg = median(below);
    e.reactions = reactions.len() as u32;
    e.reaction_median_ms = median(reactions);
    e.damaged = ttds.len() as u32;
    e.ttd_median_ms = median(ttds);
}

fn angles(inp: &Inputs, steamid: u64, a: &mut AngleStats) {
    let window = (FIGHT_WINDOW_SECONDS * inp.tickrate).round() as i32;
    let hurt = |by, whom, from| inp.gun_damage_after(by, whom, from, window).is_some();
    for c in inp.contacts.iter().filter(|c| c.player == steamid) {
        let o = c.opened;
        let on_angle = u32::from(o.on_angle());
        if o.holding() && o.on_screen {
            a.holds += 1;
            a.holds_on_angle += on_angle;
        }
        if o.peeking && o.on_screen {
            a.peeks += 1;
            a.peeks_on_angle += on_angle;
        }
        if hurt(steamid, c.enemy, c.tick) || hurt(c.enemy, steamid, c.tick) {
            a.fights += 1;
            a.unwatched += u32::from(!o.on_screen);
            a.exposed += u32::from(o.exposed());
            if let Some(heading) = o.moving.filter(|_| o.on_screen) {
                a.moving_fights += 1;
                a.across += u32::from(heading == Heading::Across);
            }
        }
    }
}

fn aim_and_movement(inp: &Inputs, steamid: u64, m: &mut PlayerMetrics) {
    let burst_gap = (BURST_GAP_SECONDS * inp.tickrate).round() as i32;
    let spray_gap = (SPRAY_GAP_SECONDS * inp.tickrate).round() as i32;
    let hit_window = (HIT_WINDOW_SECONDS * inp.tickrate).round() as i32;

    let mut shots: Vec<&Shot> = inp
        .shots
        .iter()
        .filter(|s| s.steamid == Some(steamid) && weapons::kind(&s.weapon) == Kind::Gun)
        .collect();
    shots.sort_by_key(|s| s.tick);
    let shot_ticks: Vec<i32> = shots.iter().map(|s| s.tick).collect();

    // Mark each shot that a bullet damage event lands on.
    let mut hit = vec![false; shots.len()];
    let mut by_gun: HashMap<&str, guns::WeaponStats> = HashMap::new();
    let (aim, mv) = (&mut m.aim, &mut m.movement);
    for d in inp.damages.iter().filter(|d| {
        d.attacker_steamid == Some(steamid) && weapons::kind(&d.weapon) == Kind::Gun
    }) {
        let gun = by_gun.entry(weapons::short_name(&d.weapon)).or_default();
        // The event's damage isn't capped at the health the victim had left.
        gun.damage += d.dmg_health.min(d.health_pre).max(0) as u32;
        gun.body.add_hit(&d.hitgroup_name);
        aim.bullet_hits += 1;
        if d.hitgroup_name == "head" {
            aim.head_hits += 1;
        }
        let i = shot_ticks.partition_point(|&t| t <= d.tick);
        if i > 0 && d.tick - shot_ticks[i - 1] <= hit_window {
            hit[i - 1] = true;
        }
    }

    // When an enemy was in view, by the sightings that started and lasted.
    let in_view: Vec<(i32, i32)> =
        inp.sightings.iter().filter(|s| s.observer == steamid).map(|s| (s.tick, s.until.max(s.tick))).collect();

    let mut speed_sum = 0.0;
    let mut spray_bullet = 0;
    for (i, shot) in shots.iter().enumerate() {
        let first = i == 0 || shot.tick - shots[i - 1].tick > burst_gap;
        let continues_spray = i > 0
            && shot.tick - shots[i - 1].tick <= spray_gap
            && shot.weapon == shots[i - 1].weapon;
        spray_bullet = if continues_spray { spray_bullet + 1 } else { 1 };
        if weapons::is_automatic(&shot.weapon) && spray_bullet >= SPRAY_FROM_BULLET {
            aim.spray_shots += 1;
            aim.spray_hits += u32::from(hit[i]);
            aim.sprays += u32::from(spray_bullet == SPRAY_FROM_BULLET);
        }
        aim.shots_fired += 1;
        aim.shots_hit += u32::from(hit[i]);
        let gun = by_gun.entry(weapons::short_name(&shot.weapon)).or_default();
        gun.shots += 1;
        gun.hits += u32::from(hit[i]);
        let spotted = in_view.iter().any(|&(from, until)| shot.tick >= from && shot.tick <= until);
        if spotted {
            aim.spotted_shots += 1;
            aim.spotted_hits += u32::from(hit[i]);
        }
        if first {
            aim.first_shots += 1;
            aim.first_shots_hit += u32::from(hit[i]);
        }

        let Some(state) = inp.snapshots.get(&(shot.tick, steamid)) else {
            continue;
        };
        let speed = state
            .velocity_x
            .zip(state.velocity_y)
            .map_or(0.0, |(x, y)| x.hypot(y));
        let moving = speed > weapons::accurate_speed(&shot.weapon);
        mv.shots_checked += 1;
        speed_sum += speed;
        mv.moving_shots += u32::from(moving);
        mv.airborne_shots += u32::from(state.is_jumping);
        mv.crouched_shots += u32::from(state.is_crouched);
        if spotted && !state.is_crouched && weapons::is_rifle(&shot.weapon) {
            mv.strafe_shots += 1;
            mv.stopped_shots += u32::from(!moving);
        }
        if first {
            mv.first_shots_checked += 1;
            mv.moving_first_shots += u32::from(moving);
        }
    }

    aim.accuracy_pct = pct(aim.shots_hit, aim.shots_fired);
    aim.first_shot_accuracy_pct = pct(aim.first_shots_hit, aim.first_shots);
    aim.head_hit_pct = pct(aim.head_hits, aim.bullet_hits);
    aim.spray_accuracy_pct = pct(aim.spray_hits, aim.spray_shots);
    aim.spotted_accuracy_pct = pct(aim.spotted_hits, aim.spotted_shots);
    mv.moving_shot_pct = pct(mv.moving_shots, mv.shots_checked);
    mv.moving_first_shot_pct = pct(mv.moving_first_shots, mv.first_shots_checked);
    mv.airborne_shot_pct = pct(mv.airborne_shots, mv.shots_checked);
    mv.crouched_shot_pct = pct(mv.crouched_shots, mv.shots_checked);
    mv.avg_speed_at_shot = ratio(speed_sum, mv.shots_checked as f32);

    let mut by_weapon: HashMap<String, u32> = HashMap::new();
    let mut distance_sum = 0.0;
    let mut distance_n = 0u32;
    for k in inp.kills.iter().filter(|k| {
        k.attacker_steamid == Some(steamid) && k.victim_steamid != Some(steamid)
    }) {
        *by_weapon.entry(weapons::short_name(&k.weapon).to_string()).or_default() += 1;
        if weapons::kind(&k.weapon) != Kind::Gun {
            continue;
        }
        let gun = by_gun.entry(weapons::short_name(&k.weapon)).or_default();
        gun.kills += 1;
        gun.headshot_kills += u32::from(k.headshot);
        if let (Some(ax), Some(ay), Some(az), Some(vx), Some(vy), Some(vz)) = (
            k.attacker_x, k.attacker_y, k.attacker_z, k.victim_x, k.victim_y, k.victim_z,
        ) {
            distance_sum += ((ax - vx).powi(2) + (ay - vy).powi(2) + (az - vz).powi(2)).sqrt();
            distance_n += 1;
        }
    }
    aim.avg_kill_distance = ratio(distance_sum, distance_n as f32);
    aim.kills_by_weapon = by_weapon.into_iter().collect();
    aim.kills_by_weapon.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    aim.weapons = by_gun
        .into_iter()
        .map(|(weapon, stats)| guns::WeaponStats { weapon: weapon.to_string(), ..stats })
        .collect();
    guns::WeaponStats::sort(&mut aim.weapons);
    aim.spray_traces = guns::sprays(&shots, spray_gap);
}

fn utility(inp: &Inputs, steamid: u64, rounds_played: i32, u: &mut UtilityStats) {
    for s in inp.shots.iter().filter(|s| s.steamid == Some(steamid)) {
        match weapons::kind(&s.weapon) {
            Kind::Grenade(Grenade::Flash) => u.flashes_thrown += 1,
            Kind::Grenade(Grenade::Smoke) => u.smokes_thrown += 1,
            Kind::Grenade(Grenade::He) => u.he_thrown += 1,
            Kind::Grenade(Grenade::Fire) => u.fire_thrown += 1,
            Kind::Grenade(Grenade::Decoy) => u.decoys_thrown += 1,
            _ => {}
        }
    }
    let thrown = u.flashes_thrown + u.smokes_thrown + u.he_thrown + u.fire_thrown;
    u.grenades_per_round = ratio(thrown as f32, rounds_played as f32);

    for b in inp.blinds.iter().filter(|b| b.attacker_steamid == Some(steamid)) {
        if b.victim_steamid == Some(steamid) {
            u.self_flashes += 1;
        } else if b.victim_side.is_some() && b.victim_side == b.attacker_side {
            u.teammates_flashed += 1;
            u.team_blind_seconds += b.duration;
        } else {
            u.enemies_flashed += 1;
            u.enemy_blind_seconds += b.duration;
            u.enemies_flashed_long += u32::from(b.duration >= USEFUL_BLIND_SECONDS);
        }
    }
    u.enemies_flashed_per_flash = ratio(u.enemies_flashed as f32, u.flashes_thrown as f32);

    // One flash blinds everyone at the same tick.
    let mut led_to_kill: Vec<i32> = inp
        .blinds
        .iter()
        .filter(|b| b.attacker_steamid == Some(steamid) && b.victim_side.is_some() && b.victim_side != b.attacker_side)
        .filter(|b| {
            let until = b.tick + (b.duration * inp.tickrate).round() as i32;
            inp.kills.iter().any(|k| {
                k.victim_steamid == b.victim_steamid
                    && k.tick >= b.tick
                    && k.tick <= until
                    && k.attacker_side.is_some()
                    && k.attacker_side == b.attacker_side
            })
        })
        .map(|b| b.tick)
        .collect();
    led_to_kill.sort_unstable();
    led_to_kill.dedup();
    u.flashes_leading_to_kill = led_to_kill.len() as u32;

    for d in inp.damages.iter().filter(|d| {
        d.attacker_steamid == Some(steamid)
            && d.victim_side.is_some()
            && d.victim_side != d.attacker_side
    }) {
        let dealt = timeline::dealt(d);
        match weapons::kind(&d.weapon) {
            Kind::Grenade(Grenade::He) => u.he_damage += dealt,
            Kind::Grenade(Grenade::Fire) => u.fire_damage += dealt,
            _ => {}
        }
    }

    u.flash_assists = inp
        .kills
        .iter()
        .filter(|k| k.assister_steamid == Some(steamid) && k.assist_flash)
        .count() as u32;
}

fn deaths(inp: &Inputs, steamid: u64, d: &mut DeathStats, u: &mut UtilityStats) {
    for k in inp.kills.iter().filter(|k| k.victim_steamid == Some(steamid)) {
        d.deaths += 1;
        d.traded += u32::from(k.victim_traded);
        d.headshot_deaths += u32::from(k.headshot);
        let Some(state) = inp.snapshots.get(&(k.tick - 1, steamid)) else {
            continue;
        };
        d.while_blind += u32::from(state.is_blinded);
        d.while_reloading += u32::from(state.is_reloading == Some(true));
        let side = state.side;
        u.unused_utility_value += state.flashbangs * weapons::grenade_price(Grenade::Flash, side)
            + state.smoke_grenades * weapons::grenade_price(Grenade::Smoke, side)
            + state.he_grenades * weapons::grenade_price(Grenade::He, side)
            + state.fire_grenades * weapons::grenade_price(Grenade::Fire, side)
            + state.decoy_grenades * weapons::grenade_price(Grenade::Decoy, side);
    }
    d.traded_pct = pct(d.traded, d.deaths);
    u.unused_utility_per_death = ratio(u.unused_utility_value as f32, d.deaths as f32);
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &str = "terrorist";
    const CT: &str = "counter-terrorist";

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

    fn state(tick: i32, steamid: u64, side: &'static str, x: f32) -> ((i32, u64), PlayerState) {
        let s = PlayerState { tick, steamid: Some(steamid), side: Some(side), health: 100, x: Some(x), y: Some(0.0), z: Some(0.0), ..Default::default() };
        ((tick, steamid), s)
    }

    fn inputs<'a>(
        kills: &'a [Kill],
        blinds: &'a [Blind],
        shots: &'a [Shot],
        damages: &'a [Damage],
        sightings: &'a [Sighting],
        snapshots: &'a HashMap<(i32, u64), PlayerState>,
    ) -> Inputs<'a> {
        Inputs { tickrate: 64.0, kills, damages, blinds, shots, sightings, contacts: &[], live_windows: &[(0, 10_000)], snapshots }
    }

    #[test]
    fn trades_count_only_when_a_teammate_is_close() {
        // T players 1 (me), 2 and 3; CT players 8 and 9. 2 stands next to me, 3 far away.
        // 8 kills 2 and I trade it; 9 kills 3 far from me; then 9 kills me next to nobody alive.
        let kills =
            vec![kill(100, (8, CT), (2, T)), kill(150, (1, T), (8, CT)), kill(300, (9, CT), (3, T)), kill(400, (9, CT), (1, T))];
        let mut snapshots: HashMap<(i32, u64), PlayerState> = [
            state(99, 1, T, 0.0), state(99, 2, T, 300.0), state(99, 3, T, 5000.0),
            state(299, 1, T, 0.0), state(299, 3, T, 5000.0),
            state(399, 1, T, 0.0), state(399, 2, T, 300.0),
        ]
        .into();
        snapshots.get_mut(&(399, 2)).expect("state").health = 0;
        let m = compute(&inputs(&kills, &[], &[], &[], &[], &snapshots), 1, 1);
        assert_eq!((m.trades.chances, m.trades.kills), (1, 1), "3 died too far away to trade");
        assert_eq!((m.trades.tradeable_deaths, m.trades.tradeable_deaths_traded), (0, 0), "nobody alive close by");
        let teammate = compute(&inputs(&kills, &[], &[], &[], &[], &snapshots), 2, 1);
        assert_eq!((teammate.trades.tradeable_deaths, teammate.trades.tradeable_deaths_traded), (1, 1));
    }

    #[test]
    fn one_kill_trades_every_teammate_its_victim_just_killed() {
        // 8 kills 2 and 3, both next to me, and I kill 8: both are traded.
        // 9 then kills 2's replacement 4 next to me, and I kill 9 too late.
        let late = 130 + (awpy::datasets::TRADE_SECONDS * 64.0) as i32 + 500;
        let kills = vec![
            kill(100, (8, CT), (2, T)),
            kill(130, (8, CT), (3, T)),
            kill(150, (1, T), (8, CT)),
            kill(1000, (9, CT), (4, T)),
            kill(1000 + late, (1, T), (9, CT)),
        ];
        let snapshots: HashMap<(i32, u64), PlayerState> = [
            state(99, 1, T, 0.0), state(99, 2, T, 300.0), state(99, 3, T, 400.0),
            state(129, 1, T, 0.0), state(129, 3, T, 400.0),
            state(999, 1, T, 0.0), state(999, 4, T, 300.0),
        ]
        .into();
        let m = compute(&inputs(&kills, &[], &[], &[], &[], &snapshots), 1, 1);
        assert_eq!((m.trades.chances, m.trades.kills), (3, 2), "the kill on 9 came too late");
        for (id, traded) in [(2, 1), (3, 1), (4, 0)] {
            let teammate = compute(&inputs(&kills, &[], &[], &[], &[], &snapshots), id, 1);
            assert_eq!((teammate.trades.tradeable_deaths, teammate.trades.tradeable_deaths_traded), (1, traded), "player {id}");
        }
    }

    #[test]
    fn flashes_lead_to_kills_and_shots_know_when_an_enemy_is_in_view() {
        let blind = |tick, victim: (u64, &str), duration| Blind {
            tick,
            attacker_steamid: Some(1),
            attacker_side: Some(T.into()),
            victim_steamid: Some(victim.0),
            victim_side: Some(victim.1.into()),
            duration,
            ..Default::default()
        };
        // One flash at tick 100 blinds 8 and 9 for 2 s; 8 dies in it. Another
        // at 1000 blinds 9, who dies only after it wore off; a third blinds a teammate.
        let blinds = vec![blind(100, (8, CT), 2.0), blind(100, (9, CT), 2.0), blind(1000, (9, CT), 1.0), blind(2000, (2, T), 3.0)];
        let kills = vec![kill(200, (2, T), (8, CT)), kill(1100, (2, T), (9, CT)), kill(2050, (8, CT), (2, T))];
        let shot = |tick| Shot { tick, steamid: Some(1), weapon: "weapon_ak47".into(), ..Default::default() };
        let shots = vec![shot(500), shot(520), shot(900)];
        let damages = vec![Damage { tick: 500, attacker_steamid: Some(1), victim_steamid: Some(8), weapon: "weapon_ak47".into(), ..Default::default() }];
        let sightings = vec![Sighting { tick: 490, until: 530, observer: 1, target: 8, angle: 0.0, pitch_below: 0.0, yaw_off: 0.0, distance: 0.0 }];
        let snapshots = HashMap::new();
        let m = compute(&inputs(&kills, &blinds, &shots, &damages, &sightings, &snapshots), 1, 1);
        assert_eq!(m.utility.flashes_leading_to_kill, 1);
        assert_eq!((m.aim.shots_fired, m.aim.spotted_shots, m.aim.spotted_hits), (3, 2, 1));
        assert_eq!(m.aim.spotted_accuracy_pct, 50.0);
    }

    #[test]
    fn only_rifle_shots_at_an_enemy_in_view_and_not_crouched_are_counter_strafed() {
        let shot = |tick, weapon: &str| Shot { tick, steamid: Some(1), weapon: weapon.into(), ..Default::default() };
        let shots = [
            shot(100, "weapon_ak47"),
            shot(110, "weapon_ak47"),
            // Crouched, a pistol, and with nobody in view.
            shot(120, "weapon_ak47"),
            shot(130, "weapon_glock"),
            shot(900, "weapon_ak47"),
        ];
        let state = |tick, speed, is_crouched| {
            let (key, state) = state(tick, 1, T, 0.0);
            (key, PlayerState { velocity_x: Some(speed), velocity_y: Some(0.0), is_crouched, ..state })
        };
        // An AK-47 is accurate up to 73 units per second.
        let snapshots = HashMap::from([state(100, 70.0, false), state(110, 80.0, false), state(120, 0.0, true), state(130, 0.0, false), state(900, 0.0, false)]);
        let sightings = [Sighting { tick: 90, until: 200, observer: 1, target: 8, angle: 0.0, pitch_below: 0.0, yaw_off: 0.0, distance: 0.0 }];
        let m = compute(&inputs(&[], &[], &shots, &[], &sightings, &snapshots), 1, 1);
        assert_eq!((m.movement.strafe_shots, m.movement.stopped_shots, m.movement.shots_checked), (2, 1, 5));
    }

    #[test]
    fn angles_count_holds_and_fights_apart() {
        use crate::angles::Opened;
        let on = Opened { crosshair_off: 2.0, on_screen: true, ..Default::default() };
        let contact = |tick, enemy, opened| Contact { tick, until: tick, player: 1, enemy, opened };
        let contacts = [
            contact(100, 8, on),
            contact(1000, 8, Opened { crosshair_off: 30.0, other_enemies: 1, ..on }),
            contact(2000, 9, Opened { on_screen: false, crosshair_off: 120.0, ..on }),
            contact(3000, 9, Opened { peeking: true, moving: Some(Heading::Across), ..on }),
            contact(4000, 9, Opened { peeking: true, moving: Some(Heading::Across), crosshair_off: 20.0, ..on }),
            contact(5000, 9, Opened { moving: Some(Heading::Towards), ..on }),
            // A smoke fading between two players standing still: nobody stepped out.
            contact(6000, 8, Opened { enemy_still: true, ..on }),
            Contact { player: 2, ..contact(100, 8, on) },
        ];
        // 8 is hit in the second one, 9 hits me in the third; the hit after
        // the fourth comes too late to belong to it.
        let hit = |tick, by, whom| Damage {
            tick,
            attacker_steamid: Some(by),
            victim_steamid: Some(whom),
            weapon: "weapon_ak47".into(),
            ..Default::default()
        };
        let damages = [hit(1050, 1, 8), hit(2010, 9, 1), hit(3300, 1, 9), hit(4020, 1, 9), hit(5020, 9, 1)];
        let snapshots = HashMap::new();
        let m = compute(&Inputs { contacts: &contacts, ..inputs(&[], &[], &[], &damages, &[], &snapshots) }, 1, 1);
        assert_eq!((m.angles.holds, m.angles.holds_on_angle), (2, 1), "not the one off screen, the one peeked or the one nobody stepped out in");
        assert_eq!((m.angles.peeks, m.angles.peeks_on_angle), (2, 1), "walking at someone is no peek");
        assert_eq!((m.angles.fights, m.angles.unwatched, m.angles.exposed), (4, 1, 1));
        assert_eq!((m.angles.moving_fights, m.angles.across), (2, 1));
    }
}
