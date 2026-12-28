//! Everything a demo knows about how its grenades were thrown and how they
//! flew, for the grenade finder's research: each projectile tick by tick, the
//! fire or smoke it became, the thrower's state and commands around the
//! release, the players it could have hit, and the doors, glass and props of
//! the map. No name or account is in it: players are numbers within the demo.
//!
//! One pass over the demo that keeps every field takes about a second, so
//! nothing is filtered or split over the cores.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use awpy::{Context, Entity, FieldValue, GameEvent, Parser, Serializer, WORLD_HALF};
use serde::ser::{SerializeMap, SerializeSeq};
use serde::{Serialize, Serializer as Output};

use crate::engagements::{CONTROLLER, PAWN, event_value};
use crate::inputs::{self, Seat};

/// How long before and after a grenade appears its thrower is kept, in ticks.
const BEFORE: i32 = 192;
const AFTER: i32 = 4;
/// A grenade that didn't move for this many ticks rests.
const STILL: u32 = 32;
/// The other players are kept at every so many ticks of a flight.
const PLAYER_STEP: i32 = 4;
/// A fire is kept once a second.
const FIRE_STEP: i32 = 64;
/// How many flames a fire can have.
const FLAMES: usize = 64;
/// Larger smoke volumes are left out.
const VOXEL_LIMIT: usize = 64 << 10;

const FIRE: &str = "CInferno";
const CHICKEN: &str = "CChicken";
const PROJECTILES: [(&str, &str); 5] = [
    ("CSmokeGrenadeProjectile", "smoke"),
    ("CFlashbangProjectile", "flash"),
    ("CHEGrenadeProjectile", "he"),
    ("CMolotovProjectile", "molotov"),
    ("CDecoyProjectile", "decoy"),
];
/// The classes whose fields the header lists.
const LISTED: [&str; 16] = [
    "CSmokeGrenadeProjectile", "CFlashbangProjectile", "CHEGrenadeProjectile", "CMolotovProjectile", "CDecoyProjectile", FIRE,
    "CSmokeGrenade", "CFlashbang", "CHEGrenade", "CMolotovGrenade", "CIncendiaryGrenade", "CDecoyGrenade", "CBaseCSGrenade", PAWN,
    "CPropDoorRotating", "CBreakable",
];
/// Parts of the names of classes that a grenade can hit, and that move, open or break.
const WORLD: [&str; 12] = [
    "Door", "Break", "FuncBrush", "PhysicsProp", "PhysProp", "DynamicProp", "PhysBox", "FuncMove", "FuncTrackTrain", "FuncRotating", "FuncWater",
    "FuncShatterglass",
];

const ORIGIN: &str = "CBodyComponent.m_skeletonInstance.m_vecOrigin";
const ROTATION: &str = "CBodyComponent.m_skeletonInstance.m_angRotation";
const PARENT_MODEL: &str = "CBodyComponent.m_skeletonInstance.m_modelState.m_hModel";
const SCALE: &str = "CBodyComponent.m_skeletonInstance.m_flScale";
const VOXELS: &str = "m_VoxelFrameData";

/// A field and the columns it fills: one, or three for a vector or angles.
type Column = (&'static str, &'static [&'static str]);

/// A grenade in flight, after tick, x, y and z.
const FLIGHT: [Column; 11] = [
    ("m_vecVelocity.m_vecX", &["vx"]),
    ("m_vecVelocity.m_vecY", &["vy"]),
    ("m_vecVelocity.m_vecZ", &["vz"]),
    ("m_flSimulationTime", &["simulation_time"]),
    ("m_flAnimTime", &["anim_time"]),
    ("m_nBounces", &["bounces"]),
    (ROTATION, &["pitch", "yaw", "roll"]),
    ("m_MoveType", &["move_type"]),
    ("m_fFlags", &["flags"]),
    ("m_flElasticity", &["elasticity"]),
    ("m_flGravityScale", &["gravity_scale"]),
];

/// The thrower, after tick, x, y and z.
const THROWER: [Column; 55] = [
    ("m_vecVelocity.m_vecX", &["vx"]),
    ("m_vecVelocity.m_vecY", &["vy"]),
    ("m_vecVelocity.m_vecZ", &["vz"]),
    ("m_vecBaseVelocity", &["base_vx", "base_vy", "base_vz"]),
    ("m_angEyeAngles", &["pitch", "yaw", "roll"]),
    ("m_vecViewOffset.m_vecX", &["view_x"]),
    ("m_vecViewOffset.m_vecY", &["view_y"]),
    ("m_vecViewOffset.m_vecZ", &["view_z"]),
    ("m_flSimulationTime", &["simulation_time"]),
    ("m_fFlags", &["flags"]),
    ("m_hGroundEntity", &["ground"]),
    ("m_MoveType", &["move_type"]),
    ("m_flWaterLevel", &["water"]),
    ("m_flFriction", &["friction"]),
    ("m_flVelocityModifier", &["velocity_modifier"]),
    ("m_bIsWalking", &["walking"]),
    ("m_bLeftHanded", &["left_handed"]),
    ("m_flFlashDuration", &["flash_duration"]),
    ("m_iHealth", &["health"]),
    ("m_pMovementServices.m_bDucked", &["ducked"]),
    ("m_pMovementServices.m_bDucking", &["ducking"]),
    ("m_pMovementServices.m_bDesiresDuck", &["desires_duck"]),
    ("m_pMovementServices.m_flDuckAmount", &["duck"]),
    ("m_pMovementServices.m_flDuckSpeed", &["duck_speed"]),
    ("m_pMovementServices.m_flDuckRootOffset", &["duck_root_offset"]),
    ("m_pMovementServices.m_flDuckViewOffset", &["duck_view_offset"]),
    ("m_pMovementServices.m_flLastDuckTime", &["last_duck_time"]),
    ("m_pMovementServices.m_flMaxspeed", &["max_speed"]),
    ("m_pMovementServices.m_flStamina", &["stamina"]),
    ("m_pMovementServices.m_flFallVelocity", &["fall_velocity"]),
    ("m_pMovementServices.m_fStashGrenadeParameterWhen", &["stash_grenade_parameter_when"]),
    ("m_pMovementServices.m_nToggleButtonDownMask", &["toggle_buttons"]),
    ("m_pMovementServices.m_arrForceSubtickMoveWhen.0", &["force_subtick_0"]),
    ("m_pMovementServices.m_arrForceSubtickMoveWhen.1", &["force_subtick_1"]),
    ("m_pMovementServices.m_arrForceSubtickMoveWhen.2", &["force_subtick_2"]),
    ("m_pMovementServices.m_arrForceSubtickMoveWhen.3", &["force_subtick_3"]),
    ("m_pMovementServices.m_bUseFrictionStashedSpeed", &["use_friction_stashed_speed"]),
    ("m_pMovementServices.m_flUseFrictionStashedSpeedUntilFrac", &["friction_stashed_until"]),
    ("m_pMovementServices.m_flFrictionStashedSpeed", &["friction_stashed_speed"]),
    ("m_pMovementServices.m_ModernJump.m_nLastActualJumpPressTick", &["jump_press_tick"]),
    ("m_pMovementServices.m_ModernJump.m_flLastActualJumpPressFrac", &["jump_press_frac"]),
    ("m_pMovementServices.m_ModernJump.m_nLastLandedTick", &["landed_tick"]),
    ("m_pMovementServices.m_ModernJump.m_flLastLandedFrac", &["landed_frac"]),
    ("m_pMovementServices.m_nLastJumpTick", &["jump_tick"]),
    ("m_pMovementServices.m_flLastJumpFrac", &["jump_frac"]),
    ("m_pMovementServices.m_flLastJumpVelocityZ", &["jump_vz"]),
    ("m_pMovementServices.m_bJumpApexPending", &["jump_apex_pending"]),
    // Older demos have the jump's times in other places, and the punch in the pawn.
    ("m_pMovementServices.m_flJumpPressedTime", &["jump_pressed_time"]),
    ("m_pAimPunchServices.m_predictableBaseTick", &["punch_tick"]),
    ("m_pAimPunchServices.m_predictableBaseTickInterpAmount", &["punch_interp"]),
    ("m_pAimPunchServices.m_predictableBaseAngle", &["punch_pitch", "punch_yaw", "punch_roll"]),
    ("m_pAimPunchServices.m_predictableBaseAngleVel", &["punch_vel_pitch", "punch_vel_yaw", "punch_vel_roll"]),
    ("m_pAimPunchServices.m_unpredictableBaseTick", &["hit_punch_tick"]),
    ("m_pAimPunchServices.m_unpredictableBaseAngle", &["hit_punch_pitch", "hit_punch_yaw", "hit_punch_roll"]),
    ("m_pWeaponServices.m_flNextAttack", &["next_attack"]),
];

/// The weapon in the thrower's hands, after its class.
const WEAPON: [Column; 19] = [
    ("m_AttributeManager.m_Item.m_iItemDefinitionIndex", &["weapon_id"]),
    ("m_bPinPulled", &["pin_pulled"]),
    ("m_bJustPulledPin", &["just_pulled_pin"]),
    ("m_fPinPullTime", &["pin_pull_time"]),
    ("m_bJumpThrow", &["jump_throw"]),
    ("m_bThrowAnimating", &["throw_animating"]),
    ("m_fThrowTime", &["throw_time"]),
    ("m_flThrowStrength", &["throw_strength"]),
    ("m_flThrowStrengthApproach", &["throw_strength_approach"]),
    ("m_fDropTime", &["drop_time"]),
    ("m_nNextHoldTick", &["next_hold_tick"]),
    ("m_flNextHoldFrac", &["next_hold_frac"]),
    ("m_bRedraw", &["redraw"]),
    ("m_bIsHeldByPlayer", &["held"]),
    ("m_flAttackHoldStartTime", &["attack_hold_start_time"]),
    ("m_nNextPrimaryAttackTick", &["next_attack_tick"]),
    ("m_flNextPrimaryAttackTickRatio", &["next_attack_ratio"]),
    ("m_fLastShotTime", &["last_shot_time"]),
    ("m_nDeployTick", &["deploy_tick"]),
];

const COMMANDS: [&str; 15] = [
    "tick", "client_tick", "number", "pitch", "yaw", "held", "changed", "changed_again", "forward", "left", "mouse_dx", "mouse_dy", "weapon_select",
    "attack", "server_turns",
];
/// `command` is the row in the table of commands.
const STEPS: [&str; 8] = ["command", "button", "pressed", "when", "forward", "left", "pitch", "yaw"];
const MOMENTS: [&str; 7] = ["command", "pitch", "yaw", "player_tick", "player_fraction", "render_tick", "render_fraction"];
/// `player` is -1 for a chicken.
const PLAYERS: [&str; 8] = ["tick", "player", "side", "x", "y", "z", "duck", "entity"];

/// What is kept of the map's things, besides where they are.
const THING: [(&str, &str); 23] = [
    (ROTATION, "angles"),
    (SCALE, "scale"),
    (PARENT_MODEL, "model"),
    ("CBodyComponent.m_skeletonInstance.m_hParent", "parent"),
    ("m_Collision.m_vecMins", "mins"),
    ("m_Collision.m_vecMaxs", "maxs"),
    ("m_Collision.m_nSolidType", "solid_type"),
    ("m_Collision.m_usSolidFlags", "solid_flags"),
    ("m_Collision.m_CollisionGroup", "collision_group"),
    ("m_Collision.m_nEnablePhysics", "enable_physics"),
    ("m_Collision.m_collisionAttribute.m_nInteractsAs", "interacts_as"),
    ("m_Collision.m_collisionAttribute.m_nInteractsWith", "interacts_with"),
    ("m_Collision.m_collisionAttribute.m_nInteractsExclude", "interacts_exclude"),
    ("m_fEffects", "effects"),
    ("m_nRenderMode", "render_mode"),
    ("m_MoveType", "move_type"),
    ("m_iHealth", "health"),
    ("m_spawnflags", "spawn_flags"),
    ("m_eDoorState", "door_state"),
    ("m_bLocked", "locked"),
    ("m_closedPosition", "closed_position"),
    ("m_closedAngles", "closed_angles"),
    ("m_hMaster", "master"),
];

/// One value of a field.
#[derive(Debug, Clone, PartialEq, Default)]
pub enum Value {
    /// The demo doesn't have the field, or never set it.
    #[default]
    Missing,
    Bool(bool),
    Int(i64),
    /// Bit masks and hashes, which need all 64 bits.
    Large(u64),
    Number(f32),
    /// A coordinate: a cell and a place in it, which together need more than an `f32`.
    Place(f64),
    Numbers(Vec<f32>),
    Text(Arc<str>),
}

impl Value {
    /// The value of a field of type `GameTick_t`: awpy doesn't undo how the
    /// demo folds the numbers below zero in between the others.
    fn of_tick(field: Option<&FieldValue>) -> Value {
        match Value::of(field) {
            Value::Int(v) => Value::Int((v >> 1) ^ -(v & 1)),
            other => other,
        }
    }

    fn of(field: Option<&FieldValue>) -> Value {
        match field {
            None => Value::Missing,
            Some(FieldValue::Bool(v)) => Value::Bool(*v),
            Some(FieldValue::I32(v)) => Value::Int((*v).into()),
            Some(FieldValue::I64(v)) => Value::Int(*v),
            Some(FieldValue::U32(v)) => Value::Int((*v).into()),
            Some(FieldValue::U64(v)) => Value::Large(*v),
            Some(FieldValue::F32(v)) => Value::Number(*v),
            Some(FieldValue::String(v)) => Value::Text(String::from_utf8_lossy(v).into()),
            Some(FieldValue::Vector2(v)) => Value::Numbers(v.to_vec()),
            Some(FieldValue::Vector3(v) | FieldValue::QAngle(v)) => Value::Numbers(v.to_vec()),
            Some(FieldValue::Vector4(v)) => Value::Numbers(v.to_vec()),
            Some(FieldValue::FloatVector(v)) => Value::Numbers(v.clone()),
            Some(_) => Value::Missing,
        }
    }
}

impl Serialize for Value {
    fn serialize<S: Output>(&self, out: S) -> Result<S::Ok, S::Error> {
        match self {
            Value::Missing => out.serialize_none(),
            Value::Bool(v) => out.serialize_bool(*v),
            Value::Int(v) => out.serialize_i64(*v),
            Value::Large(v) => out.serialize_u64(*v),
            Value::Number(v) => out.serialize_f32(*v),
            Value::Place(v) => out.serialize_f64(*v),
            Value::Numbers(v) => v.serialize(out),
            Value::Text(v) => out.serialize_str(v),
        }
    }
}

macro_rules! from {
    ($($from:ty => $to:ident),*) => {$(
        impl From<$from> for Value {
            fn from(v: $from) -> Value {
                Value::$to(v.into())
            }
        }
    )*};
}
from!(bool => Bool, i32 => Int, u32 => Int, u64 => Large, f32 => Number, f64 => Place, &str => Text);

/// Rows of values. It is written by column: a list, or only the value when
/// it is the same in every row. The first column is always a list.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Table {
    pub columns: Arc<[&'static str]>,
    pub rows: Vec<Vec<Value>>,
}

impl Table {
    fn new(columns: &Arc<[&'static str]>) -> Table {
        Table { columns: columns.clone(), rows: Vec::new() }
    }

    /// The value in a row and the column called `column`.
    pub fn get(&self, row: usize, column: &str) -> Option<&Value> {
        self.rows.get(row)?.get(self.columns.iter().position(|c| *c == column)?)
    }
}

impl Serialize for Table {
    fn serialize<S: Output>(&self, out: S) -> Result<S::Ok, S::Error> {
        struct Cells<'a>(&'a [Vec<Value>], usize);
        impl Serialize for Cells<'_> {
            fn serialize<S: Output>(&self, out: S) -> Result<S::Ok, S::Error> {
                let mut list = out.serialize_seq(Some(self.0.len()))?;
                self.0.iter().try_for_each(|row| list.serialize_element(&row[self.1]))?;
                list.end()
            }
        }
        let mut map = out.serialize_map(Some(self.columns.len()))?;
        for (i, column) in self.columns.iter().enumerate() {
            match self.rows.first() {
                Some(first) if i > 0 && self.rows.iter().all(|row| row[i] == first[i]) => map.serialize_entry(column, &first[i])?,
                _ => map.serialize_entry(column, &Cells(&self.rows, i))?,
            }
        }
        map.end()
    }
}

/// An event about a grenade or fire.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Happening {
    pub name: String,
    pub tick: i32,
    pub entity: Option<i32>,
    pub at: Option<[f32; 3]>,
}

/// The flames of a fire at a tick, those that burn and those that don't.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Flames {
    pub tick: i32,
    pub burning: Vec<bool>,
    pub positions: Vec<Value>,
    pub normals: Vec<Value>,
}

/// The fire a molotov or incendiary became.
#[derive(Debug, Clone, Serialize)]
pub struct Fire {
    pub entity: i32,
    /// The first and last tick it was there.
    pub start: i32,
    pub end: i32,
    pub at: [f64; 3],
    /// Its fields when it appeared, and how they changed.
    pub fields: BTreeMap<String, Value>,
    pub changes: Vec<(i32, String, Value)>,
    /// When it had the most flames burning, first.
    pub largest: Option<Flames>,
    /// Once a second.
    pub flames: Vec<Flames>,
    pub events: Vec<Happening>,
    #[serde(skip)]
    owner: Option<i32>,
}

/// A smoke's volume as the demo has it.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Voxels {
    /// Tick, bytes so far, and the number of the update.
    pub updates: Vec<(i32, i64, i64)>,
    /// All bytes after the last update, in base 64, unless they are too many.
    pub data: Option<String>,
    /// Whether bytes that were there before changed.
    pub rewritten: bool,
    #[serde(skip)]
    bytes: Vec<u8>,
}

#[derive(Debug, Clone, Serialize)]
pub struct Throw {
    pub kind: &'static str,
    /// The round's number, or 0 before the first.
    pub round: i32,
    pub entity: i32,
    /// The thrower's number within the demo.
    pub thrower: Option<usize>,
    pub side: Option<&'static str>,
    /// The first and last tick the projectile was there.
    pub start: i32,
    pub end: i32,
    /// Whether the demo starts with it already thrown.
    pub cut: bool,
    /// When it first had been still for [`STILL`] ticks.
    pub rested: Option<i32>,
    /// All its fields on its first tick, and how they changed. Not in it are
    /// those of `path`, and the smoke's volume.
    pub fields: BTreeMap<String, Value>,
    pub changes: Vec<(i32, String, Value)>,
    /// Every tick until it rests, and again whenever it moves after that.
    pub path: Table,
    pub events: Vec<Happening>,
    pub fire: Option<Fire>,
    pub voxels: Option<Voxels>,
    /// The thrower's state and the weapon in their hands.
    pub state: Table,
    pub commands: Table,
    pub steps: Table,
    pub moments: Table,
    /// The living players and the chickens during the flight.
    pub players: Table,
    #[serde(skip)]
    follow: Follow,
}

/// What is needed only while the demo is read.
#[derive(Debug, Clone, Default)]
struct Follow {
    pawn: Option<i32>,
    slot: Option<i32>,
    still: u32,
}

/// Something of the map that a grenade can hit.
#[derive(Debug, Clone, Serialize)]
pub struct Thing {
    pub class: Arc<str>,
    pub entity: i32,
    /// From when to when it was there. Things that come back the same every round are one.
    pub spans: Vec<(i32, i32)>,
    pub state: BTreeMap<&'static str, Value>,
    pub changes: Vec<(i32, &'static str, Value)>,
    #[serde(skip)]
    serial: u32,
}

#[derive(Debug, Clone, Serialize)]
pub struct RoundTicks {
    pub number: i32,
    pub start: Option<i32>,
    pub freeze_end: Option<i32>,
    pub end: i32,
    pub knife: bool,
}

#[derive(Debug, Clone, Serialize)]
pub struct Header {
    pub map: Option<String>,
    pub patch: Option<i32>,
    pub build: Option<i32>,
    pub tickrate: f32,
    pub first_tick: i32,
    pub last_tick: i32,
    /// What to add to the demo's ticks to get the server's, which the fields
    /// with ticks and times (at `tickrate` ticks a second) count in.
    pub server_tick_offset: Option<i32>,
    pub players: usize,
    pub rounds: Vec<RoundTicks>,
    /// Commands that were read and that couldn't be.
    pub commands: usize,
    pub unread_commands: u32,
    /// The server's settings about movement and grenades.
    pub settings: BTreeMap<String, String>,
    /// Every networked field of the classes, with its type.
    pub classes: BTreeMap<&'static str, Vec<(String, String)>>,
    pub things: Vec<Thing>,
    /// Events of grenades and fires that no projectile or fire was found for.
    pub stray_events: Vec<Happening>,
    /// Fires that no molotov was found for.
    pub stray_fires: Vec<Fire>,
}

#[derive(Debug, Clone, Serialize)]
pub struct ThrowDump {
    pub header: Header,
    pub throws: Vec<Throw>,
}

/// Read every grenade thrown in a demo.
pub fn read(path: &Path) -> Result<ThrowDump> {
    let parser = Parser::from_file(path)?;
    let (seats, events, rounds) = std::thread::scope(|scope| {
        let seats = scope.spawn(|| inputs::read(path));
        let events = scope.spawn(|| parser.events_shared());
        let rounds = parser.rounds();
        (seats.join(), events.join(), rounds)
    });
    let panicked = |_| anyhow::anyhow!("a pass over the demo panicked");
    let (seats, events, rounds) = (seats.map_err(panicked)??, events.map_err(panicked)??, rounds?);

    let mut watch = Watch::default();
    parser.run_to_end(|ctx| watch.tick(ctx))?;
    let Watch { mut throws, mut fires, things, players, first, last, .. } = watch;

    let stray_events = give_events(&mut throws, &mut fires, &events);
    let stray_fires = give_fires(&mut throws, fires);
    for t in &mut throws {
        t.round = rounds.iter().rev().find(|r| r.start_tick.is_some_and(|start| start <= t.start)).map_or(0, |r| r.round_num);
        if let Some(voxels) = &mut t.voxels {
            voxels.data = (voxels.bytes.len() <= VOXEL_LIMIT).then(|| base64(&voxels.bytes));
        }
        if let Some(seat) = seats.iter().find(|s| Some(s.slot) == t.follow.slot) {
            (t.commands, t.steps, t.moments) = commands(seat, t.start);
        }
    }

    let file = parser.file_header()?;
    let signon = parser.parse_init()?;
    let mut classes = BTreeMap::new();
    for class in LISTED {
        let mut fields = Vec::new();
        if let Some(serializer) = signon.serializers().get(class) {
            list_fields(serializer, "", 0, &mut fields);
        }
        classes.insert(class, fields);
    }
    let header = Header {
        map: file.map_name,
        patch: file.patch_version,
        build: file.build_num,
        tickrate: parser.tickrate(),
        first_tick: first.unwrap_or_default(),
        last_tick: last,
        server_tick_offset: tick_offset(&throws, parser.tickrate()),
        players: players.len(),
        rounds: rounds
            .iter()
            .map(|r| RoundTicks { number: r.round_num, start: r.start_tick, freeze_end: r.freeze_end_tick, end: r.end_tick, knife: r.is_knife_round })
            .collect(),
        commands: seats.iter().map(|s| s.commands.len()).sum(),
        unread_commands: seats.iter().map(|s| s.unread).sum(),
        settings: parser.convars()?.into_iter().filter(|(name, _)| is_physical(name)).collect(),
        classes,
        things: merged(things, last),
        stray_events,
        stray_fires,
    };
    Ok(ThrowDump { header, throws })
}

/// How far the server's clock is ahead of the demo's, by when the grenades were made.
fn tick_offset(throws: &[Throw], tickrate: f32) -> Option<i32> {
    let mut offsets: Vec<i32> = throws
        .iter()
        .filter(|t| !t.cut)
        .filter_map(|t| match t.fields.get("m_flCreateTime") {
            Some(Value::Number(made)) => Some((made * tickrate).round() as i32 - t.start),
            _ => None,
        })
        .collect();
    offsets.sort_unstable();
    offsets.get(offsets.len() / 2).copied()
}

/// Whether a server setting is about movement or grenades.
fn is_physical(name: &str) -> bool {
    const PARTS: [&str; 20] = [
        "gravity", "grenade", "jump", "accel", "friction", "stamina", "maxspeed", "maxvelocity", "stopspeed", "bounce", "throw", "molotov", "inferno",
        "smoke", "subtick", "duck", "ladder", "water", "step", "flash",
    ];
    PARTS.iter().any(|part| name.contains(part))
}

/// The fields of a class and of what is in them, with `*` for an array's elements.
fn list_fields(serializer: &Serializer, prefix: &str, depth: usize, out: &mut Vec<(String, String)>) {
    for field in &serializer.fields {
        let node = field.send_node.as_deref().filter(|n| !n.is_empty()).map(|n| format!("{n}.")).unwrap_or_default();
        let name = format!("{prefix}{node}{}", field.var_name);
        out.push((name.clone(), field.var_type.clone()));
        if let Some(inner) = field.field_serializer.as_ref().filter(|_| depth < 4) {
            let element = if field.is_dynamic_array() || field.metadata.is_fixed_array() { ".*." } else { "." };
            // An array's serializer holds a stand-in for its element.
            if element == ".*." {
                for f in inner.fields.iter().filter_map(|f| f.field_serializer.as_ref()).take(1) {
                    list_fields(f, &format!("{name}{element}"), depth + 1, out);
                }
            } else {
                list_fields(inner, &format!("{name}{element}"), depth + 1, out);
            }
        }
    }
}

/// The names of a class's fields that hold a tick.
fn ticks(fields: Option<&Serializer>) -> HashSet<String> {
    let mut all = Vec::new();
    if let Some(fields) = fields {
        list_fields(fields, "", 0, &mut all);
    }
    all.into_iter().filter(|(_, kind)| kind == "GameTick_t").map(|(name, _)| name).collect()
}

/// Where a set of columns is in a class's fields: the field, how many columns
/// it fills, and whether it holds a tick.
struct Keys(Vec<(Option<u64>, usize, bool)>);

impl Keys {
    fn resolve(fields: Option<&Serializer>, columns: &[Column]) -> Keys {
        let ticks = ticks(fields);
        Keys(columns.iter().map(|(name, into)| (fields.and_then(|f| f.resolve_field_key(name)), into.len(), ticks.contains(*name))).collect())
    }

    fn read(&self, e: Option<&Entity>, row: &mut Vec<Value>) {
        for &(key, width, tick) in &self.0 {
            let value = e.and_then(|e| e.field_value(key));
            match value {
                Some(FieldValue::Vector3(v) | FieldValue::QAngle(v)) if width == 3 => row.extend(v.iter().map(|v| Value::Number(*v))),
                _ if width == 3 => row.extend([Value::Missing, Value::Missing, Value::Missing]),
                _ if tick => row.push(Value::of_tick(value)),
                _ => row.push(Value::of(value)),
            }
        }
    }
}

/// Where a class's position is.
struct Place([Option<u64>; 6]);

impl Place {
    fn resolve(fields: Option<&Serializer>) -> Place {
        let names = ["m_cellX", "m_cellY", "m_cellZ", "m_vecX", "m_vecY", "m_vecZ"];
        Place(names.map(|name| fields?.resolve_field_key(&format!("{ORIGIN}.{name}"))))
    }

    fn of(&self, e: &Entity) -> Option<[f64; 3]> {
        exact(e, &self.0)
    }
}

/// Where `e` is, by the keys of the fields that [`crate::engagements::Origin::fields`] names.
pub(crate) fn exact(e: &Entity, keys: &[Option<u64>; 6]) -> Option<[f64; 3]> {
    e.field_value(keys[3])?;
    Some([0, 1, 2].map(|i| world(e.get_i64(keys[i]), e.get_f32(keys[i + 3]))))
}

/// A coordinate from its cell and the place in it, without the rounding of an `f32`.
fn world(cell: i64, offset: f32) -> f64 {
    cell as f64 * f64::from(awpy::CELL_SIZE) - f64::from(WORLD_HALF) + f64::from(offset)
}

/// What a class of entities is to this reader, and where its fields are.
enum Role {
    Projectile { kind: &'static str, place: Place, flight: Keys, thrower: [Option<u64>; 2], incendiary: Option<u64> },
    Fire { place: Place, owner: Option<u64>, flames: Box<[[Option<u64>; 3]; FLAMES]>, count: Option<u64> },
    Pawn(PawnKeys),
    Chicken(Place),
    Thing { place: Place, keys: Vec<(Option<u64>, &'static str)> },
    Other,
}

struct PawnKeys {
    place: Place,
    state: Keys,
    team: Option<u64>,
    life: Option<u64>,
    health: Option<u64>,
    duck: Option<u64>,
    weapon: Option<u64>,
    controllers: [Option<u64>; 2],
    steamid: Option<u64>,
}

impl PawnKeys {
    /// The slot of the player with this pawn, and their account.
    fn owner(&self, ctx: &Context, pawn: &Entity) -> Option<(i32, u64)> {
        let controller = self.controllers.iter().find_map(|k| ctx.entities().get_by_handle(pawn.get_handle(*k)?))?;
        let slot = controller.index - 1;
        // A bot has no account.
        Some((slot, controller.get_u64(self.steamid).filter(|id| *id != 0).unwrap_or(slot as u64)))
    }

    fn side(&self, pawn: &Entity) -> Option<&'static str> {
        match pawn.get_i64(self.team) {
            2 => Some("T"),
            3 => Some("CT"),
            _ => None,
        }
    }
}

impl Role {
    fn resolve(ctx: &Context, class: &str) -> Role {
        let fields = ctx.serializers().get(class);
        let key = |name: &str| fields.and_then(|f| f.resolve_field_key(name));
        let place = Place::resolve(fields);
        if let Some((_, kind)) = PROJECTILES.iter().find(|(name, _)| *name == class) {
            let thrower = [key("m_hThrower"), key("m_hOwnerEntity")];
            return Role::Projectile { kind, place, flight: Keys::resolve(fields, &FLIGHT), thrower, incendiary: key("m_bIsIncGrenade") };
        }
        match class {
            FIRE => {
                let flames = std::array::from_fn(|i| ["m_bFireIsBurning", "m_firePositions", "m_BurnNormal"].map(|name| key(&format!("{name}.{i}"))));
                Role::Fire { place, owner: key("m_hOwnerEntity"), flames: Box::new(flames), count: key("m_fireCount") }
            }
            CHICKEN => Role::Chicken(place),
            PAWN => Role::Pawn(PawnKeys {
                place,
                state: Keys::resolve(fields, &THROWER),
                team: key("m_iTeamNum"),
                life: key("m_lifeState"),
                health: key("m_iHealth"),
                duck: key("m_pMovementServices.m_flDuckAmount"),
                weapon: key("m_pWeaponServices.m_hActiveWeapon"),
                controllers: [key("m_hController"), key("m_hOriginalController")],
                steamid: ctx.serializers().get(CONTROLLER).and_then(|f| f.resolve_field_key("m_steamID")),
            }),
            _ if WORLD.iter().any(|part| class.contains(part)) => Role::Thing { place, keys: THING.iter().map(|(field, name)| (key(field), *name)).collect() },
            _ => Role::Other,
        }
    }
}

/// A living player on the current tick.
struct Living {
    entity: i32,
    slot: i32,
    player: Option<usize>,
    side: Option<&'static str>,
    at: [f64; 3],
    duck: f32,
}

/// The names of a class's fields by their keys, for those that are kept, and which hold a tick.
#[derive(Default)]
struct Names {
    ticks: HashSet<String>,
    names: HashMap<u64, Option<(Arc<str>, bool)>>,
}

/// Reads the demo tick by tick.
struct Watch {
    roles: HashMap<i32, Role>,
    weapons: HashMap<i32, Keys>,
    columns: Columns,
    first: Option<i32>,
    last: i32,
    /// The accounts of the players, in the order they appeared. They don't leave this module.
    players: Vec<u64>,
    /// The last rows of every pawn's state.
    history: HashMap<i32, VecDeque<Vec<Value>>>,
    throws: Vec<Throw>,
    fires: Vec<Fire>,
    things: Vec<Thing>,
    /// Which throw, fire or thing an entity is.
    flying: HashMap<(i32, u32), usize>,
    burning: HashMap<(i32, u32), usize>,
    standing: HashMap<i32, usize>,
    /// The fields' names by class, and where the smoke volume's bytes are.
    names: HashMap<i32, Names>,
    voxels: Vec<Option<u64>>,
}

struct Columns {
    path: Arc<[&'static str]>,
    state: Arc<[&'static str]>,
    players: Arc<[&'static str]>,
}

impl Default for Watch {
    fn default() -> Self {
        let place = ["tick", "x", "y", "z"];
        let of = |columns: &[Column]| columns.iter().flat_map(|c| c.1).copied().collect::<Vec<_>>();
        let columns = Columns {
            path: [&place[..], &of(&FLIGHT)].concat().into(),
            state: [&place[..], &of(&THROWER), &["weapon"], &of(&WEAPON)].concat().into(),
            players: PLAYERS.into(),
        };
        Watch {
            roles: HashMap::new(),
            weapons: HashMap::new(),
            columns,
            first: None,
            last: 0,
            players: Vec::new(),
            history: HashMap::new(),
            throws: Vec::new(),
            fires: Vec::new(),
            things: Vec::new(),
            flying: HashMap::new(),
            burning: HashMap::new(),
            standing: HashMap::new(),
            names: HashMap::new(),
            voxels: Vec::new(),
        }
    }
}

fn starting(tick: i32, [x, y, z]: [f64; 3]) -> Vec<Value> {
    vec![tick.into(), x.into(), y.into(), z.into()]
}

impl Watch {
    fn tick(&mut self, ctx: &Context) {
        let tick = ctx.tick();
        let begins = self.first.is_none();
        self.first.get_or_insert(tick);
        self.last = tick;
        for (_, e) in ctx.entities().iter() {
            self.roles.entry(e.class_id).or_insert_with(|| Role::resolve(ctx, &e.class_name));
        }
        self.things(ctx, tick, begins);

        let mut living: Vec<Living> = Vec::new();
        let mut chickens: Vec<(i32, [f64; 3])> = Vec::new();
        for (_, e) in ctx.entities().iter().filter(|(_, e)| e.active) {
            match &self.roles[&e.class_id] {
                Role::Pawn(_) => living.extend(self.pawn(ctx, e, tick)),
                Role::Chicken(place) => chickens.extend(place.of(e).map(|at| (e.index, at))),
                _ => {}
            }
        }
        let mut updated = ctx.entities().updated_indices().to_vec();
        updated.sort_unstable();
        for (_, e) in ctx.entities().iter().filter(|(_, e)| e.active) {
            let changed = updated.binary_search(&e.index).is_ok();
            match &self.roles[&e.class_id] {
                Role::Projectile { .. } => self.projectile(ctx, e, tick, changed, &living, &chickens),
                Role::Fire { .. } => self.fire(ctx, e, tick, changed),
                _ => {}
            }
        }
    }

    /// Keep a living player's state, and say who and where they are.
    fn pawn(&mut self, ctx: &Context, e: &Entity, tick: i32) -> Option<Living> {
        let Role::Pawn(keys) = &self.roles[&e.class_id] else { return None };
        if e.get_i64(keys.life) != 0 || e.get_i64(keys.health) <= 0 {
            return None;
        }
        let side = Some(keys.side(e)?);
        let at = keys.place.of(e)?;
        let (slot, id) = keys.owner(ctx, e)?;
        let player = self.players.iter().position(|p| *p == id).unwrap_or_else(|| {
            self.players.push(id);
            self.players.len() - 1
        });

        let mut row = starting(tick, at);
        row.reserve(self.columns.state.len());
        keys.state.read(Some(e), &mut row);
        let weapon = e.get_handle(keys.weapon).and_then(|h| ctx.entities().get_by_handle(h));
        row.push(weapon.map_or(Value::Missing, |w| Value::Text(w.class_name.clone())));
        match weapon {
            Some(w) => {
                let keys = self.weapons.entry(w.class_id).or_insert_with(|| Keys::resolve(ctx.serializers().get(&w.class_name), &WEAPON));
                keys.read(Some(w), &mut row);
            }
            None => Keys::resolve(None, &WEAPON).read(None, &mut row),
        }
        let history = self.history.entry(e.index).or_default();
        while history.front().is_some_and(|r| matches!(r[0], Value::Int(t) if t < i64::from(tick - BEFORE))) {
            history.pop_front();
        }
        history.push_back(row);
        Some(Living { entity: e.index, slot, player: Some(player), side, at, duck: e.get_f32(keys.duck) })
    }

    /// All fields of `e` but the ones that are kept elsewhere or say nothing about a flight.
    fn fields(&mut self, ctx: &Context, e: &Entity) -> BTreeMap<String, Value> {
        const LEFT_OUT: [&str; 11] = [
            "CBodyComponent.m_animationController", "m_firePositions", "m_fireParentPositions", "m_bFireIsBurning", "m_BurnNormal", "m_Glow", "m_clrRender",
            "m_ubInterpolationFrame", "m_RagdollPose", VOXELS, "m_nVoxel",
        ];
        let mut out = BTreeMap::new();
        let serializer = ctx.serializers().get(&e.class_name);
        let Names { ticks, names } = self.names.entry(e.class_id).or_insert_with(|| Names { ticks: ticks(serializer), names: HashMap::new() });
        for (&key, value) in &e.fields {
            let name = names.entry(key).or_insert_with(|| {
                let name = serializer?.field_name_for_key(key)?;
                let kept = name.starts_with(ORIGIN) || FLIGHT.iter().any(|(field, _)| *field == name);
                (!kept && !LEFT_OUT.iter().any(|out| name.starts_with(out))).then(|| (name.as_str().into(), ticks.contains(&name)))
            });
            if let Some((name, tick)) = name {
                out.insert(name.to_string(), if *tick { Value::of_tick(Some(value)) } else { Value::of(Some(value)) });
            }
        }
        out
    }

    fn projectile(&mut self, ctx: &Context, e: &Entity, tick: i32, changed: bool, living: &[Living], chickens: &[(i32, [f64; 3])]) {
        let Role::Projectile { kind, place, flight, thrower, incendiary } = &self.roles[&e.class_id] else { return };
        let Some(at) = place.of(e) else { return };
        let mut row = starting(tick, at);
        flight.read(Some(e), &mut row);

        let known = self.flying.get(&(e.index, e.serial)).copied();
        let i = known.unwrap_or_else(|| {
            let pawn = thrower.iter().filter_map(|k| ctx.entities().get_by_handle(e.get_handle(*k)?)).find(|p| p.class_name.as_ref() == PAWN);
            let who = pawn.and_then(|p| living.iter().find(|l| l.entity == p.index));
            let dead = || dead(ctx, &self.roles, &self.players, pawn?);
            let (slot, player, side) = who.map(|l| (l.slot, l.player, l.side)).or_else(dead).map_or((None, None, None), |w| (Some(w.0), w.1, w.2));
            let mut state = Table::new(&self.columns.state);
            if let Some(history) = pawn.and_then(|p| self.history.get(&p.index)) {
                state.rows.extend(history.iter().filter(|r| matches!(r[0], Value::Int(t) if t >= i64::from(tick - BEFORE))).cloned());
            }
            let kind = if e.get_bool(*incendiary) { "incendiary" } else { *kind };
            self.throws.push(Throw {
                kind,
                round: 0,
                entity: e.index,
                thrower: player,
                side,
                start: tick,
                end: tick,
                cut: self.first == Some(tick),
                rested: None,
                fields: BTreeMap::new(),
                changes: Vec::new(),
                path: Table::new(&self.columns.path),
                events: Vec::new(),
                fire: None,
                voxels: None,
                state,
                commands: Table::default(),
                steps: Table::default(),
                moments: Table::default(),
                players: Table::new(&self.columns.players),
                follow: Follow { pawn: pawn.map(|p| p.index), slot, still: 0 },
            });
            self.flying.insert((e.index, e.serial), self.throws.len() - 1);
            self.throws.len() - 1
        });

        let t = &mut self.throws[i];
        t.end = tick;
        if known.is_some() && tick <= t.start + AFTER {
            let now = t.follow.pawn.and_then(|p| self.history.get(&p)).and_then(|h| h.back());
            t.state.rows.extend(now.filter(|r| r[0] == tick.into()).cloned());
        }
        let moved = t.path.rows.last().is_none_or(|last| last[1..4] != row[1..4]);
        t.follow.still = if moved { 0 } else { t.follow.still + 1 };
        if t.follow.still == STILL {
            t.rested.get_or_insert(tick);
        }
        if t.follow.still <= STILL {
            t.path.rows.push(row);
            if (tick - t.start) % PLAYER_STEP == 0 {
                for l in living {
                    let mut row: Vec<Value> = vec![tick.into(), l.player.map_or(-1, |p| p as i32).into(), l.side.map_or(Value::Missing, Value::from)];
                    row.extend(l.at.map(Value::from));
                    row.extend([l.duck.into(), l.entity.into()]);
                    t.players.rows.push(row);
                }
                for (entity, [x, y, z]) in chickens {
                    t.players.rows.push(vec![tick.into(), (-1).into(), Value::Missing, (*x).into(), (*y).into(), (*z).into(), Value::Missing, (*entity).into()]);
                }
            }
        }
        if changed || known.is_none() {
            let fields = self.fields(ctx, e);
            let t = &mut self.throws[i];
            note(known.is_none(), tick, fields, &mut t.fields, &mut t.changes);
            self.voxels(ctx, e, tick, i);
        }
    }

    /// Keep a smoke's volume when it changed.
    fn voxels(&mut self, ctx: &Context, e: &Entity, tick: i32, i: usize) {
        let Some(fields) = ctx.serializers().get(&e.class_name) else { return };
        let number = |name: &str| e.get_i64(fields.resolve_field_key(name));
        let (size, update) = (number("m_nVoxelFrameDataSize"), number("m_nVoxelUpdate"));
        let voxels = self.throws[i].voxels.as_ref();
        if (size, update) == voxels.and_then(|v| v.updates.last()).map_or((0, 0), |u| (u.1, u.2)) {
            return;
        }
        let size = size.max(0) as usize;
        while self.voxels.len() < size {
            self.voxels.push(fields.resolve_field_key(&format!("{VOXELS}.{}", self.voxels.len())));
        }
        let bytes: Vec<u8> = self.voxels[..size].iter().map(|k| e.get_i64(*k) as u8).collect();
        let voxels = self.throws[i].voxels.get_or_insert_default();
        voxels.updates.push((tick, size as i64, update));
        voxels.rewritten |= !bytes.starts_with(&voxels.bytes);
        voxels.bytes = bytes;
    }

    fn fire(&mut self, ctx: &Context, e: &Entity, tick: i32, changed: bool) {
        let Role::Fire { place, owner, flames, count } = &self.roles[&e.class_id] else { return };
        let Some(at) = place.of(e) else { return };
        let known = self.burning.get(&(e.index, e.serial)).copied();
        let flames_now = || {
            let count = usize::try_from(e.get_i64(*count)).unwrap_or(0).min(FLAMES);
            let column = |c: usize| flames[..count].iter().map(move |keys| Value::of(e.field_value(keys[c]))).collect();
            Flames { tick, burning: flames[..count].iter().map(|keys| e.get_bool(keys[0])).collect(), positions: column(1), normals: column(2) }
        };
        let start = known.map_or(tick, |i| self.fires[i].start);
        let second = (tick - start) % FIRE_STEP == 0;
        let now = (changed || second || known.is_none()).then(flames_now);
        let owner = owner.and_then(|k| e.get_handle(Some(k))).and_then(|h| ctx.entities().get_by_handle(h)).map(|p| p.index);
        let i = known.unwrap_or_else(|| {
            self.burning.insert((e.index, e.serial), self.fires.len());
            self.fires.push(Fire {
                entity: e.index,
                start: tick,
                end: tick,
                at,
                fields: BTreeMap::new(),
                changes: Vec::new(),
                largest: None,
                flames: Vec::new(),
                events: Vec::new(),
                owner,
            });
            self.fires.len() - 1
        });
        self.fires[i].end = tick;
        if let Some(now) = now {
            let lit = |f: &Flames| f.burning.iter().filter(|b| **b).count();
            let fire = &mut self.fires[i];
            if lit(&now) > fire.largest.as_ref().map_or(0, lit) {
                fire.largest = Some(now.clone());
            }
            if second {
                fire.flames.push(Flames { normals: Vec::new(), ..now });
            }
        }
        if changed || known.is_none() {
            let fields = self.fields(ctx, e);
            let fire = &mut self.fires[i];
            note(known.is_none(), tick, fields, &mut fire.fields, &mut fire.changes);
        }
    }

    /// Follow the doors, glass and props: all of them on the first tick, then those that changed.
    fn things(&mut self, ctx: &Context, tick: i32, begins: bool) {
        let mut changed: Vec<i32> = Vec::new();
        if begins {
            changed.extend(ctx.entities().iter().map(|(i, _)| i));
        }
        changed.extend(ctx.entities().entity_changes().iter().map(|c| c.index));
        for index in changed {
            let e = ctx.entities().get(index);
            // Another entity can take the place on the same tick. The changes
            // also delete and create everything where the demo repeats its full state.
            let known = self.standing.get(&index).copied();
            if let Some(i) = known.filter(|&i| e.is_none_or(|e| e.serial != self.things[i].serial)) {
                self.things[i].spans[0].1 = tick;
                self.standing.remove(&index);
            }
            let Some(e) = e else { continue };
            let Some(Role::Thing { place, keys }) = self.roles.get(&e.class_id) else { continue };
            let mut state: BTreeMap<&'static str, Value> = keys.iter().map(|(key, name)| (*name, Value::of(e.field_value(*key)))).collect();
            state.insert("at", place.of(e).map_or(Value::Missing, |at| Value::Numbers(at.map(|v| v as f32).to_vec())));
            state.retain(|_, v| *v != Value::Missing);
            match self.standing.get(&index) {
                Some(&i) => {
                    let thing = &mut self.things[i];
                    for (name, value) in state {
                        let last = thing.changes.iter().rev().find(|c| c.1 == name).map(|c| &c.2).or(thing.state.get(name));
                        if last != Some(&value) {
                            thing.changes.push((tick, name, value));
                        }
                    }
                }
                None => {
                    self.standing.insert(index, self.things.len());
                    self.things.push(Thing { class: e.class_name.clone(), entity: index, spans: vec![(tick, i32::MAX)], state, changes: Vec::new(), serial: e.serial });
                }
            }
        }
    }
}

/// Who a dead player's pawn belonged to: their slot, number and side.
fn dead(ctx: &Context, roles: &HashMap<i32, Role>, players: &[u64], pawn: &Entity) -> Option<(i32, Option<usize>, Option<&'static str>)> {
    let Role::Pawn(keys) = roles.get(&pawn.class_id)? else { return None };
    let (slot, id) = keys.owner(ctx, pawn)?;
    Some((slot, players.iter().position(|p| *p == id), keys.side(pawn)))
}

/// Remember an entity's fields, or what changed since.
fn note(first: bool, tick: i32, now: BTreeMap<String, Value>, fields: &mut BTreeMap<String, Value>, changes: &mut Vec<(i32, String, Value)>) {
    if first {
        *fields = now;
        return;
    }
    for (name, value) in now {
        let last = changes.iter().rev().find(|c| c.1 == name).map(|c| &c.2).or(fields.get(&name));
        if last != Some(&value) {
            changes.push((tick, name, value));
        }
    }
}

/// Things that are the same but for when they were there, as one.
fn merged(things: Vec<Thing>, last: i32) -> Vec<Thing> {
    let mut out: Vec<Thing> = Vec::new();
    for mut thing in things {
        thing.spans[0].1 = thing.spans[0].1.min(last);
        let same = |o: &&mut Thing| o.changes.is_empty() && o.class == thing.class && o.state == thing.state;
        match out.iter_mut().find(same).filter(|_| thing.changes.is_empty()) {
            Some(known) => match known.spans.last_mut() {
                Some(span) if span.1 >= thing.spans[0].0 => span.1 = span.1.max(thing.spans[0].1),
                _ => known.spans.extend(thing.spans),
            },
            None => out.push(thing),
        }
    }
    out
}

/// Give the events of grenades and fires to theirs, and return the rest.
fn give_events(throws: &mut [Throw], fires: &mut [Fire], events: &[GameEvent]) -> Vec<Happening> {
    const NAMES: [&str; 13] = [
        "smokegrenade_detonate", "smokegrenade_expired", "flashbang_detonate", "hegrenade_detonate", "molotov_detonate", "decoy_started", "decoy_firing",
        "decoy_detonate", "grenade_bounce", "tagrenade_detonate", "inferno_startburn", "inferno_expire", "inferno_extinguish",
    ];
    // An event can come a little after its entity is gone.
    const LATE: i32 = 8;
    let mut stray = Vec::new();
    for e in events {
        if e.name == "weapon_fire" {
            let thrown = event_value::<i32>(e, "userid").map(|user| user & 0xff);
            let grenade = e.keys.iter().any(|(k, v)| k == "weapon" && ["grenade", "flashbang", "molotov", "decoy"].iter().any(|n| v.contains(n)));
            let throw = throws.iter_mut().find(|t| grenade && t.follow.slot == thrown && (e.tick..e.tick + 32).contains(&t.start));
            if let Some(t) = throw {
                t.events.push(Happening { name: e.name.clone(), tick: e.tick, entity: None, at: None });
            }
            continue;
        }
        if !NAMES.contains(&e.name.as_str()) {
            continue;
        }
        let entity = event_value::<i32>(e, "entityid");
        let at = || Some([event_value(e, "x")?, event_value(e, "y")?, event_value(e, "z")?]);
        let happening = Happening { name: e.name.clone(), tick: e.tick, entity, at: at() };
        let there = |index: i32, start: i32, end: i32| Some(index) == entity && start <= e.tick && e.tick <= end + LATE;
        let events = if e.name.starts_with("inferno") {
            fires.iter_mut().rev().find(|f| there(f.entity, f.start - LATE, f.end)).map(|f| &mut f.events)
        } else {
            throws.iter_mut().rev().find(|t| there(t.entity, t.start, t.end)).map(|t| &mut t.events)
        };
        match events {
            Some(events) => events.push(happening),
            None => stray.push(happening),
        }
    }
    stray
}

/// Give each fire to the molotov of the same player that was nearest to it
/// when it started, and return the rest.
fn give_fires(throws: &mut [Throw], fires: Vec<Fire>) -> Vec<Fire> {
    let mut stray = Vec::new();
    for fire in fires {
        let distance = |t: &Throw| {
            let before = t.path.rows.iter().rev().find(|r| matches!(r[0], Value::Int(tick) if tick <= i64::from(fire.start)));
            let at = |r: &Vec<Value>| -> f64 { (0..3).map(|i| if let Value::Place(v) = r[i + 1] { (v - fire.at[i]).powi(2) } else { f64::MAX }).sum() };
            before.map_or(f64::MAX, at)
        };
        let fits = |t: &&mut Throw| {
            let owner = fire.owner.is_none() || t.follow.pawn == fire.owner;
            matches!(t.kind, "molotov" | "incendiary") && t.fire.is_none() && owner && t.start <= fire.start && fire.start <= t.end + 16
        };
        match throws.iter_mut().filter(fits).min_by(|a, b| distance(a).total_cmp(&distance(b))) {
            Some(t) => t.fire = Some(fire),
            None => stray.push(fire),
        }
    }
    stray
}

/// The thrower's commands around the tick `start`, with their key presses and moments.
fn commands(seat: &Seat, start: i32) -> (Table, Table, Table) {
    let table = |columns: &[&'static str]| Table::new(&columns.into());
    let (mut commands, mut steps, mut moments) = (table(&COMMANDS), table(&STEPS), table(&MOMENTS));
    let from = seat.commands.partition_point(|c| c.tick < start - BEFORE);
    for (i, c) in seat.commands[from..].iter().take_while(|c| c.tick <= start + AFTER).enumerate() {
        let i = i as i32;
        commands.rows.push(vec![
            c.tick.into(), c.client_tick.into(), c.number.into(), c.pitch.into(), c.yaw.into(), c.buttons[0].into(), c.buttons[1].into(),
            c.buttons[2].into(), c.forward.into(), c.left.into(), c.mouse_dx.into(), c.mouse_dy.into(), c.weapon_select.into(), c.attack.into(),
            c.server_turns.into(),
        ]);
        for s in seat.steps(c) {
            steps.rows.push(vec![i.into(), s.button.into(), s.pressed.into(), s.when.into(), s.forward.into(), s.left.into(), s.pitch.into(), s.yaw.into()]);
        }
        for m in seat.moments(c) {
            moments.rows.push(vec![
                i.into(), m.pitch.into(), m.yaw.into(), m.player_tick.into(), m.player_fraction.into(), m.render_tick.into(), m.render_fraction.into(),
            ]);
        }
    }
    (commands, steps, moments)
}

fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let bits = chunk.iter().enumerate().fold(0u32, |bits, (i, b)| bits | u32::from(*b) << (16 - 8 * i));
        for i in 0..4 {
            out.push(if i <= chunk.len() { LETTERS[(bits >> (18 - 6 * i) & 63) as usize].into() } else { '=' });
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn throw(kind: &'static str, entity: i32, pawn: i32, ticks: (i32, i32), x: f64) -> Throw {
        let columns: Arc<[&'static str]> = ["tick", "x", "y", "z"].into();
        let path = Table { columns, rows: vec![starting(ticks.0, [x, 0.0, 0.0])] };
        Throw {
            kind,
            round: 1,
            entity,
            thrower: Some(0),
            side: Some("T"),
            start: ticks.0,
            end: ticks.1,
            cut: false,
            rested: None,
            fields: BTreeMap::new(),
            changes: Vec::new(),
            path,
            events: Vec::new(),
            fire: None,
            voxels: None,
            state: Table::default(),
            commands: Table::default(),
            steps: Table::default(),
            moments: Table::default(),
            players: Table::default(),
            follow: Follow { pawn: Some(pawn), slot: Some(3), still: 0 },
        }
    }

    fn fire(entity: i32, owner: i32, ticks: (i32, i32), x: f64) -> Fire {
        let at = [x, 0.0, 0.0];
        Fire { entity, start: ticks.0, end: ticks.1, at, fields: BTreeMap::new(), changes: Vec::new(), largest: None, flames: Vec::new(), events: Vec::new(), owner: Some(owner) }
    }

    #[test]
    fn a_table_writes_a_column_that_never_changes_once() {
        let columns: Arc<[&'static str]> = ["tick", "x", "duck"].into();
        let rows = vec![vec![7.into(), 0.1f64.into(), Value::Missing], vec![8.into(), 0.5f64.into(), Value::Missing]];
        let table = Table { columns: columns.clone(), rows };
        assert_eq!(serde_json::to_string(&table).unwrap(), r#"{"tick":[7,8],"x":[0.1,0.5],"duck":null}"#);
        assert_eq!(table.get(1, "x"), Some(&Value::Place(0.5)));
        let empty = Table { columns, rows: Vec::new() };
        assert_eq!(serde_json::to_string(&empty).unwrap(), r#"{"tick":[],"x":[],"duck":[]}"#);
    }

    #[test]
    fn a_coordinate_keeps_what_an_f32_would_lose() {
        // Cell 38 starts at 3072, where neighbouring f32 are 1/4096 apart.
        let offset = 1.0 + f32::EPSILON;
        assert_eq!(world(38, offset), 3073.0 + f64::from(f32::EPSILON));
        assert_eq!(world(32, 0.0), 0.0);
    }

    #[test]
    fn events_go_to_the_grenade_that_had_the_entity_then() {
        let event = |tick: i32, name: &str, index: i32| {
            let keys = [("entityid", index.to_string()), ("userid", "3".into()), ("weapon", "weapon_smokegrenade".into()), ("x", "1.5".into()), ("y", "2".into()), ("z", "3".into())];
            GameEvent { tick, name: name.into(), msg_type: 0, keys: keys.map(|(k, v)| (k.into(), v)).to_vec(), payload: Vec::new() }
        };
        let mut throws = [throw("smoke", 5, 9, (100, 300), 0.0), throw("smoke", 5, 9, (400, 600), 0.0)];
        let mut fires = [fire(6, 9, (200, 300), 0.0)];
        let events = [
            event(95, "weapon_fire", 0),
            event(250, "smokegrenade_detonate", 5),
            event(199, "inferno_startburn", 6),
            event(350, "smokegrenade_detonate", 5),
            event(500, "smokegrenade_detonate", 5),
        ];
        let stray = give_events(&mut throws, &mut fires, &events);
        let of = |events: &[Happening]| events.iter().map(|e| e.tick).collect::<Vec<_>>();
        assert_eq!((of(&throws[0].events), of(&throws[1].events), of(&fires[0].events), of(&stray)), (vec![95, 250], vec![500], vec![199], vec![350]));
        assert_eq!(throws[0].events[1].at, Some([1.5, 2.0, 3.0]));
    }

    #[test]
    fn a_fire_goes_to_the_nearest_molotov_of_its_thrower() {
        let mut throws = [
            throw("molotov", 1, 9, (100, 200), 500.0),
            throw("incendiary", 2, 9, (100, 200), 10.0),
            throw("molotov", 3, 8, (100, 200), 0.0),
            throw("smoke", 4, 9, (100, 200), 0.0),
        ];
        let stray = give_fires(&mut throws, vec![fire(20, 9, (201, 600), 0.0), fire(21, 9, (300, 600), 0.0)]);
        assert_eq!(throws.map(|t| t.fire.map(|f| f.entity)), [None, Some(20), None, None]);
        assert_eq!(stray.len(), 1);
    }

    #[test]
    fn a_tick_is_unfolded_and_other_numbers_are_not() {
        let ticks = [24872, 1, 0].map(|v| Value::of_tick(Some(&FieldValue::U32(v))));
        assert_eq!(ticks, [Value::Int(12436), Value::Int(-1), Value::Int(0)]);
        assert_eq!(Value::of(Some(&FieldValue::U32(24872))), Value::Int(24872));
        assert_eq!(Value::of_tick(None), Value::Missing);
    }

    #[test]
    fn a_door_that_comes_back_every_round_is_one_until_it_moves() {
        let thing = |spans: (i32, i32), changes: Vec<(i32, &'static str, Value)>| {
            let state = BTreeMap::from([("door_state", Value::Int(0))]);
            Thing { class: "CPropDoorRotating".into(), entity: 1, spans: vec![spans], state, changes, serial: 1 }
        };
        let opened = vec![(250, "door_state", Value::Int(2))];
        let things = vec![thing((1, 100), vec![]), thing((100, 200), vec![]), thing((200, 300), opened), thing((300, i32::MAX), vec![])];
        let spans: Vec<_> = merged(things, 400).into_iter().map(|t| t.spans).collect();
        assert_eq!(spans, [vec![(1, 200), (300, 400)], vec![(200, 300)]]);
    }

    #[test]
    fn bytes_become_base_64() {
        assert_eq!(["", "f", "fo", "foo", "foob"].map(|s| base64(s.as_bytes())), ["", "Zg==", "Zm8=", "Zm9v", "Zm9vYg=="]);
    }
}
