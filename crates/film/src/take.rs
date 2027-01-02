//! One round, tick by tick: what the film may show and say.

use std::collections::{HashMap, HashSet};

use anyhow::{Context, Result};
use awpy::{Entity, Parser};
use cs2_analysis::engagements::{CONTROLLER, Origin, PAWN, spaced, wrap_degrees};
use cs2_analysis::replay::{Demo, Kill, Replay, State};

/// One living player at one tick. `player` indexes [`Replay::players`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Pose {
    pub player: u8,
    /// Between the feet, as the demo has it, in game units (z is up).
    pub at: [f32; 3],
    pub velocity: [f32; 3],
    /// Degrees: yaw counter-clockwise from +x, pitch positive looking down.
    pub yaw: f32,
    pub pitch: f32,
    /// 0 standing, 1 crouched.
    pub crouch: f32,
    pub on_ground: bool,
    pub health: i32,
    /// As in [`cs2_analysis::replay::State::weapon`].
    pub weapon: Option<&'static str>,
    pub scoped: bool,
    pub blinded: bool,
    /// The map's own name for where they are, spelled for people ("Bombsite A").
    /// Indexes [`Take::places`]; 0 is unknown.
    pub place: u16,
}

/// Everyone alive at one recorded tick.
#[derive(Debug, Clone, Default)]
pub struct Instant {
    pub tick: i32,
    pub poses: Vec<Pose>,
}

/// Damage as the demo recorded it, cut to the health that was left.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub tick: i32,
    pub by: Option<u8>,
    pub who: u8,
    pub damage: i32,
    pub weapon: String,
    pub hitgroup: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Blinded {
    pub tick: i32,
    pub by: Option<u8>,
    pub who: u8,
    pub seconds: f32,
}

/// One round of the demo.
pub struct Take {
    pub replay: Replay,
    /// Every recorded tick from the round going live to a few seconds after
    /// it is decided, in order.
    pub instants: Vec<Instant>,
    pub places: Vec<String>,
    pub hits: Vec<Hit>,
    pub blinded: Vec<Blinded>,
}

impl Take {
    /// Round `round` of the demo, from 1, not counting a knife round.
    pub fn read(demo: &Demo, round: i32) -> Result<Take> {
        Ok(Take::read_rounds(demo, &[round])?.remove(0))
    }

    /// Several rounds in one pass over the demo, in the order given.
    pub fn read_rounds(demo: &Demo, rounds: &[i32]) -> Result<Vec<Take>> {
        let replays: Vec<Replay> = rounds.iter().map(|&round| demo.round(round)).collect::<Result<_>>()?;
        let windows: Vec<(i32, i32)> = replays.iter().map(|r| (r.first_tick, r.last_tick)).collect();
        let (bodies, places) = bodies(demo.parser(), &windows).context("reading how the players moved")?;
        Ok(replays.into_iter().map(|replay| Take::of(demo, replay, &bodies, places.clone())).collect())
    }

    /// The damage in a round.
    pub fn hits(demo: &Demo, replay: &Replay) -> Vec<Hit> {
        let shown = |tick: i32| tick >= replay.first_tick && tick <= replay.last_tick;
        let hits = demo.events().damages.iter().filter(|d| shown(d.tick)).filter_map(|d| {
            Some(Hit {
                tick: d.tick,
                by: d.attacker_steamid.and_then(|id| replay.player_index(id)),
                who: replay.player_index(d.victim_steamid?)?,
                damage: d.dmg_health,
                weapon: d.weapon.clone(),
                hitgroup: d.hitgroup_name.clone(),
            })
        });
        cut_to_health(hits.collect(), &replay.kills)
    }

    fn of(demo: &Demo, replay: Replay, bodies: &[(i32, Vec<Body>)], places: Vec<String>) -> Take {
        let shown = |tick: i32| tick >= replay.first_tick && tick <= replay.last_tick;
        let events = demo.events();
        let blinds = events.blinds.iter().filter(|b| shown(b.tick)).filter_map(|b| {
            Some(Blinded {
                tick: b.tick,
                by: b.attacker_steamid.and_then(|id| replay.player_index(id)),
                who: replay.player_index(b.victim_steamid?)?,
                seconds: b.duration,
            })
        });
        let hits = Take::hits(demo, &replay);
        let blinded = blinds.collect();
        let instants = bodies.iter().filter(|(tick, _)| shown(*tick)).map(|(tick, bodies)| instant(&replay, *tick, bodies)).collect();
        let instants = with_speed(instants, replay.tickrate);
        Take { instants, places, hits, blinded, replay }
    }

    /// Every living player at a moment, between the two nearest ticks.
    pub fn poses_at(&self, tick: f64) -> Vec<Pose> {
        let shown = self.instants.partition_point(|n| f64::from(n.tick) <= tick).saturating_sub(1);
        let shown = self.instants.get(shown).map_or(i32::MIN, |n| n.tick);
        let fell = |p: &Pose| crate::pick::died_since(&self.replay, p.player, shown, tick);
        self.recorded_at(tick).into_iter().filter(|p| !fell(p)).collect()
    }

    /// The same as the demo has it: the last tick of a match can come before
    /// its last kill is noted.
    fn recorded_at(&self, tick: f64) -> Vec<Pose> {
        let i = self.instants.partition_point(|n| f64::from(n.tick) <= tick);
        let (Some(before), Some(after)) = (self.instants.get(i.saturating_sub(1)), self.instants.get(i)) else {
            return self.instants.last().map(|n| n.poses.clone()).unwrap_or_default();
        };
        let share = (tick - f64::from(before.tick)) / f64::from((after.tick - before.tick).max(1));
        let share = share.clamp(0.0, 1.0) as f32;
        let blended = |a: &Pose| match after.poses.iter().find(|b| b.player == a.player) {
            Some(b) => a.towards(b, share),
            None => a.clone(),
        };
        before.poses.iter().map(blended).collect()
    }

    /// One player at a moment, while they live.
    pub fn pose_at(&self, player: u8, tick: f64) -> Option<Pose> {
        self.poses_at(tick).into_iter().find(|p| p.player == player)
    }

    /// Where a player is, by the map's name for it.
    pub fn place_of(&self, pose: &Pose) -> Option<&str> {
        self.places.get(usize::from(pose.place)).map(String::as_str).filter(|p| !p.is_empty())
    }
}

impl Pose {
    /// `share` of the way to `next`, turning the short way round.
    fn towards(&self, next: &Pose, share: f32) -> Pose {
        let mix = |a: f32, b: f32| a + (b - a) * share;
        let mix3 = |a: [f32; 3], b: [f32; 3]| [0, 1, 2].map(|i| mix(a[i], b[i]));
        Pose {
            at: mix3(self.at, next.at),
            velocity: mix3(self.velocity, next.velocity),
            yaw: self.yaw + wrap_degrees(next.yaw - self.yaw) * share,
            pitch: mix(self.pitch, next.pitch),
            crouch: mix(self.crouch, next.crouch),
            ..self.clone()
        }
    }
}

/// Damage counts only up to the health that was left: 100 at the round's
/// start, and again for who takes over a bot after their death.
fn cut_to_health(mut hits: Vec<Hit>, kills: &[Kill]) -> Vec<Hit> {
    let mut left: HashMap<(u8, usize), i32> = HashMap::new();
    for hit in &mut hits {
        let deaths = kills.iter().filter(|k| k.victim == hit.who && k.tick < hit.tick).count();
        let left = left.entry((hit.who, deaths)).or_insert(100);
        hit.damage = hit.damage.clamp(0, *left);
        *left -= hit.damage;
    }
    hits
}

/// This many ticks to either side say how fast someone moves.
const SPEED_TICKS: i32 = 2;
/// Nobody gets further in a tick: they were put somewhere else, as on taking over a bot.
const FURTHEST_IN_A_TICK: f32 = 64.0;

/// Older recordings have everyone's speed as zero: then it comes from where
/// they were just before and after.
fn with_speed(mut instants: Vec<Instant>, tickrate: f32) -> Vec<Instant> {
    if instants.iter().flat_map(|n| &n.poses).any(|p| p.velocity != [0.0; 3]) {
        return instants;
    }
    let speeds: Vec<Vec<[f32; 3]>> = (0..instants.len())
        .map(|i| {
            let here = instants[i].tick;
            let near = |j: &usize| (instants[*j].tick - here).abs() <= SPEED_TICKS;
            let first = (0..=i).rev().take_while(near).last().unwrap_or(i);
            let last = (i..instants.len()).take_while(near).last().unwrap_or(i);
            let speed = |pose: &Pose| {
                let at = |j: usize| instants[j].poses.iter().find(|p| p.player == pose.player).map(|p| (instants[j].tick, p.at));
                // Before they came or after they fell, the side that is known.
                let (from, to) = (at(first).unwrap_or((here, pose.at)), at(last).unwrap_or((here, pose.at)));
                let ticks = (to.0 - from.0) as f32;
                let way = [0, 1, 2].map(|k| to.1[k] - from.1[k]);
                let far = way[0].hypot(way[1]) > FURTHEST_IN_A_TICK * ticks;
                if ticks == 0.0 || far { [0.0; 3] } else { way.map(|d| d / ticks * tickrate) }
            };
            instants[i].poses.iter().map(speed).collect()
        })
        .collect();
    for (instant, speeds) in instants.iter_mut().zip(speeds) {
        instant.poses.iter_mut().zip(speeds).for_each(|(pose, speed)| pose.velocity = speed);
    }
    instants
}

/// What a player's own entity says of them at one tick.
struct Body {
    steamid: u64,
    pose: Pose,
}

/// Where the entity's fields are.
struct Fields {
    controller: Option<u64>,
    steamid: Option<u64>,
    team: Option<u64>,
    health: Option<u64>,
    life_state: Option<u64>,
    angles: Option<u64>,
    velocity: [Option<u64>; 3],
    flags: Option<u64>,
    duck: Option<u64>,
    scoped: Option<u64>,
    place: Option<u64>,
    origin: Origin,
}

impl Fields {
    fn resolve(ctx: &awpy::Context) -> Fields {
        let of = |class: &str, name: &str| ctx.serializers().get(class).and_then(|s| s.resolve_field_key(name));
        let pawn = |name: &str| of(PAWN, name);
        Fields {
            controller: pawn("m_hController"),
            steamid: of(CONTROLLER, "m_steamID"),
            team: pawn("m_iTeamNum"),
            health: pawn("m_iHealth"),
            life_state: pawn("m_lifeState"),
            angles: pawn("m_angEyeAngles"),
            velocity: ["X", "Y", "Z"].map(|axis| pawn(&format!("m_vecVelocity.m_vec{axis}"))),
            flags: pawn("m_fFlags"),
            duck: pawn("m_pMovementServices.m_flDuckAmount"),
            scoped: pawn("m_bIsScoped"),
            place: pawn("m_szLastPlaceName"),
            origin: ctx.serializers().get(PAWN).map(Origin::resolve).unwrap_or_default(),
        }
    }

    /// The living player this entity is, their place left out.
    fn body(&self, ctx: &awpy::Context, e: &Entity) -> Option<Body> {
        let playing = e.active && e.class_name.as_ref() == PAWN && matches!(e.get_i64(self.team), 2 | 3);
        if !playing || e.get_i64(self.life_state) != 0 || e.get_i64(self.health) <= 0 {
            return None;
        }
        let steamid = ctx.entities().get_by_handle(e.get_handle(self.controller)?)?.get_u64(self.steamid)?;
        let angles = e.get_qangle(self.angles);
        let pose = Pose {
            at: self.origin.of(e)?,
            velocity: self.velocity.map(|v| e.get_f32(v)),
            pitch: wrap_degrees(angles[0]),
            yaw: angles[1],
            crouch: e.get_f32(self.duck).clamp(0.0, 1.0),
            on_ground: e.get_i64(self.flags) & 1 != 0,
            health: e.get_i64(self.health) as i32,
            scoped: e.get_bool(self.scoped),
            ..Default::default()
        };
        Some(Body { steamid, pose })
    }
}

/// Everyone alive at every tick in the `windows` (first and last tick), and
/// the place names their poses index into, the first of them empty.
fn bodies(parser: &Parser, windows: &[(i32, i32)]) -> Result<(Vec<(i32, Vec<Body>)>, Vec<String>)> {
    let first = windows.iter().map(|w| w.0).min().unwrap_or_default();
    let last = windows.iter().map(|w| w.1).max().unwrap_or_default();
    let parts = parser.map_segments(true, |segment| {
        let classes: HashSet<&str> = [PAWN, CONTROLLER].into();
        let mut fields: Option<Fields> = None;
        let mut out: Vec<(i32, Vec<(Body, String)>)> = Vec::new();
        let on_tick = |ctx: &awpy::Context| {
            let tick = ctx.tick();
            if !windows.iter().any(|w| tick >= w.0 && tick <= w.1) {
                return;
            }
            let fields = fields.get_or_insert_with(|| Fields::resolve(ctx));
            let named = |e: &Entity| Some((fields.body(ctx, e)?, e.get_string(fields.place).unwrap_or_default()));
            out.push((tick, ctx.entities().iter().filter_map(|(_, e)| named(e)).collect()));
        };
        match segment {
            None => parser.run_to_end_filtered(&classes, on_tick)?,
            Some((_, end)) if end < first => {}
            Some((start, end)) => parser.decode_segment(start, end.min(last), &classes, on_tick)?,
        }
        Ok(out)
    })?;
    let mut places = vec![String::new()];
    let mut out: Vec<(i32, Vec<Body>)> = Vec::new();
    for (tick, bodies) in parts.into_iter().flatten() {
        // A tick can be told of twice, where two parts meet or in two packets: the last word counts.
        out.pop_if(|before| before.0 == tick);
        let mut placed = |(mut body, place): (Body, String)| {
            body.pose.place = place_index(&mut places, &spaced(&place));
            body
        };
        out.push((tick, bodies.into_iter().map(&mut placed).collect()));
    }
    Ok((out, places))
}

fn place_index(places: &mut Vec<String>, name: &str) -> u16 {
    let known = places.iter().position(|p| p == name);
    known.unwrap_or_else(|| {
        places.push(name.to_string());
        places.len() - 1
    }) as u16
}

/// Puts the bodies at a tick together with what the replay has of them then:
/// it reads the weapons, every second tick.
fn instant(replay: &Replay, tick: i32, bodies: &[Body]) -> Instant {
    let frame = replay.frames.partition_point(|f| f.tick <= tick).saturating_sub(1);
    let states: &[State] = replay.frames.get(frame).map_or(&[], |f| &f.states);
    let pose = |body: &Body| {
        let player = replay.player_index(body.steamid)?;
        let state = states.iter().find(|s| s.player == player);
        let (weapon, blinded) = state.map_or((None, false), |s| (s.weapon, s.blinded));
        Some(Pose { player, weapon, blinded, ..body.pose.clone() })
    };
    Instant { tick, poses: bodies.iter().filter_map(pose).collect() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::replay::Timers;

    pub fn replay() -> Replay {
        Replay {
            map: "de_test".into(),
            tickrate: 64.0,
            round: 1,
            live_tick: 0,
            timers: Timers::default(),
            first_tick: 0,
            last_tick: 100,
            end_tick: 90,
            winner: None,
            players: vec![],
            frames: vec![],
            shots: vec![],
            kills: vec![],
            grenades: vec![],
            smokes: vec![],
            fires: vec![],
            bomb: vec![],
        }
    }

    #[test]
    fn poses_are_blended_and_turn_the_short_way() {
        let pose = |player, x, yaw, crouch| Pose { player, at: [x, 0.0, 0.0], yaw, crouch, ..Default::default() };
        let take = Take {
            replay: replay(),
            instants: vec![
                Instant { tick: 10, poses: vec![pose(0, 0.0, 170.0, 0.0), pose(1, 5.0, 0.0, 0.0)] },
                Instant { tick: 11, poses: vec![pose(0, 4.0, -170.0, 1.0)] },
            ],
            places: vec![String::new()],
            hits: vec![],
            blinded: vec![],
        };
        let between = take.poses_at(10.5);
        assert_eq!((between[0].at[0], between[0].crouch), (2.0, 0.5));
        assert!((wrap_degrees(between[0].yaw).abs() - 180.0).abs() < 0.01);
        assert_eq!(between[1].at[0], 5.0, "gone at the next tick: stays where it was");
        assert_eq!(take.poses_at(0.0).len(), 2);
        assert_eq!(take.poses_at(99.0)[0].at[0], 4.0);
    }

    #[test]
    fn a_recording_without_speeds_gets_them_from_the_positions() {
        let at = |tick: i32, speed: f32| Instant { tick, poses: vec![Pose { at: [tick as f32 * 2.0, 0.0, 0.0], velocity: [speed, 0.0, 0.0], ..Default::default() }] };
        let speeds = |recorded: f32| with_speed((0..6).map(|t| at(t, recorded)).collect(), 64.0).iter().map(|n| n.poses[0].velocity[0]).collect::<Vec<_>>();
        assert_eq!(speeds(0.0), [128.0; 6]);
        assert_eq!(speeds(7.0), [7.0; 6], "what the recording says counts");
    }

    fn kill(victim: u8, tick: i32) -> Kill {
        Kill { tick, killer: None, victim, weapon: "ak47".into(), headshot: false, x: 0.0, y: 0.0, z: 0.0 }
    }

    #[test]
    fn who_takes_over_a_bot_is_alive_again() {
        let mut replay = replay();
        replay.kills = vec![kill(1, 12), kill(1, 30)];
        let pose = |player| Pose { player, ..Default::default() };
        let at = |tick, who: &[u8]| Instant { tick, poses: who.iter().map(|p| pose(*p)).collect() };
        let instants = vec![at(11, &[0, 1]), at(12, &[0]), at(20, &[0, 1]), at(29, &[0, 1]), at(31, &[0])];
        let take = Take { replay, instants, places: vec![String::new()], hits: vec![], blinded: vec![] };
        assert_eq!([11.0, 12.0, 20.0, 29.5, 30.0].map(|tick| take.poses_at(tick).len()), [2, 1, 2, 2, 1]);
    }

    #[test]
    fn nobody_stands_after_their_death_even_where_the_recording_ends() {
        let mut replay = replay();
        replay.kills = vec![kill(1, 12)];
        let pose = |player| Pose { player, ..Default::default() };
        let instants = vec![Instant { tick: 10, poses: vec![pose(0), pose(1)] }];
        let take = Take { replay, instants, places: vec![String::new()], hits: vec![], blinded: vec![] };
        assert_eq!([11.0, 12.0].map(|tick| take.poses_at(tick).len()), [2, 1]);
    }

    #[test]
    fn damage_beyond_the_health_left_does_not_count() {
        let hit = |tick, damage| Hit { tick, by: Some(1), who: 0, damage, weapon: "awp".into(), hitgroup: "chest".into() };
        let cut = |kills: &[Kill]| cut_to_health(vec![hit(1, 60), hit(2, 100), hit(3, 20)], kills).iter().map(|h| h.damage).collect::<Vec<_>>();
        assert_eq!(cut(&[]), [60, 40, 0]);
        // Dead, and on as a bot.
        assert_eq!(cut(&[kill(0, 2)]), [60, 40, 20]);
    }
}
