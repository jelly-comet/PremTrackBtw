//! Writes what the hand coach's research needs from one demo: the players'
//! commands and their state on every tick, as plain f32/f64 tables, and a
//! JSON file with the map, the players' ranks, shots and damage. Players are
//! codes made with a secret salt: no name or account leaves this program.
//! usage: HAND_SALT=... hand_dump <demo.dem> <out dir>
use std::collections::{HashMap, HashSet};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::io::Write;
use std::path::Path;

use cs2_analysis::{MatchResult, engagements, inputs};

const PAWN: &str = "CCSPlayerPawn";
const CONTROLLER: &str = "CCSPlayerController";
/// The columns of ticks.f32.
const TICK: [&str; 26] = [
    "tick", "slot", "pawn", "x", "y", "z", "vx", "vy", "vz", "pitch", "yaw", "team", "health", "scoped", "on_ground", "ducked", "duck",
    "weapon", "recoil", "penalty", "shots_fired", "speed_factor", "zoom", "ammo", "walking", "flash",
];
const COMMAND: [&str; 21] = [
    "slot", "tick", "pitch", "yaw", "dx", "dy", "held", "changed", "again", "forward", "left", "weapon_select", "server_turns", "pawn",
    "number", "client_tick", "attack", "steps", "moments", "step_at", "moment_at",
];

fn main() -> anyhow::Result<()> {
    let a: Vec<String> = std::env::args().collect();
    let salt = std::env::var("HAND_SALT")?;
    let path = Path::new(&a[1]);
    let dir = Path::new(&a[2]);
    std::fs::create_dir_all(dir)?;
    let code = |id: u64| {
        let mut h = DefaultHasher::new();
        (&salt, id).hash(&mut h);
        format!("{:012x}", h.finish() >> 16)
    };
    let parser = awpy::Parser::from_file(path)?;
    let header = parser.file_header()?;
    let seats = inputs::read(path)?;

    let file = |name: &str| anyhow::Ok(std::io::BufWriter::new(std::fs::File::create(dir.join(name))?));
    let mut out = file("commands.f64")?;
    let (mut steps, mut moments) = (file("steps.f32")?, file("moments.f32")?);
    let (mut step_at, mut moment_at) = (0u64, 0u64);
    for s in &seats {
        for c in &s.commands {
            let (st, mo) = (s.steps(c), s.moments(c));
            let row: [f64; COMMAND.len()] = [
                s.slot.into(), c.tick.into(), c.pitch.into(), c.yaw.into(), c.mouse_dx.into(), c.mouse_dy.into(), c.buttons[0] as f64,
                c.buttons[1] as f64, c.buttons[2] as f64, c.forward.into(), c.left.into(), c.weapon_select.into(), c.server_turns.into(),
                (c.pawn & 0x3fff).into(), c.number.into(), c.client_tick.into(), c.attack.into(), st.len() as f64, mo.len() as f64,
                step_at as f64, moment_at as f64,
            ];
            row.iter().try_for_each(|v| out.write_all(&v.to_le_bytes()))?;
            for x in st {
                let bit = if x.button == 0 { -1.0 } else { x.button.trailing_zeros() as f32 };
                [x.when, bit, f32::from(u8::from(x.pressed)), x.forward, x.left, x.pitch, x.yaw].iter().try_for_each(|v| steps.write_all(&v.to_le_bytes()))?;
            }
            for x in mo {
                // Ticks relative to the command's own clock keep their precision in f32.
                let row = [(x.player_tick - c.client_tick) as f32, x.player_fraction, (x.render_tick - c.client_tick) as f32, x.render_fraction, x.pitch, x.yaw];
                row.iter().try_for_each(|v| moments.write_all(&v.to_le_bytes()))?;
            }
            step_at += st.len() as u64;
            moment_at += mo.len() as u64;
        }
    }

    let signon = parser.parse_init()?;
    let armed = signon.serializers().iter().filter(|(_, s)| s.resolve_field_key("m_iClip1").is_some());
    let classes: HashSet<&str> = armed.map(|(name, _)| name).chain([PAWN, CONTROLLER]).collect();
    let parts = parser.map_segments(true, |segment| {
        let mut rows: Vec<f32> = Vec::new();
        let mut seated: Vec<(i32, i32, u64)> = Vec::new();
        let mut now: HashMap<i32, u64> = HashMap::new();
        let mut keys: HashMap<String, Vec<Option<u64>>> = HashMap::new();
        let on_tick = |ctx: &awpy::Context| {
            let mut key = |class: &str, names: &[&str]| {
                keys.entry(class.to_string())
                    .or_insert_with(|| names.iter().map(|n| ctx.serializers().get(class).and_then(|s| s.resolve_field_key(n))).collect())
                    .clone()
            };
            let k = key(PAWN, &[
                "m_hController", "m_iTeamNum", "m_iHealth", "m_lifeState", "m_angEyeAngles", "m_bIsScoped", "m_fFlags", "m_pMovementServices.m_bDucked",
                "m_pMovementServices.m_flDuckAmount", "m_vecVelocity.m_vecX", "m_vecVelocity.m_vecY", "m_vecVelocity.m_vecZ", "m_iShotsFired",
                "m_flVelocityModifier", "m_pWeaponServices.m_hActiveWeapon", "m_bIsWalking", "m_flFlashDuration", "CBodyComponent.m_skeletonInstance.m_vecOrigin.m_cellX",
                "CBodyComponent.m_skeletonInstance.m_vecOrigin.m_cellY", "CBodyComponent.m_skeletonInstance.m_vecOrigin.m_cellZ",
                "CBodyComponent.m_skeletonInstance.m_vecOrigin.m_vecX", "CBodyComponent.m_skeletonInstance.m_vecOrigin.m_vecY",
                "CBodyComponent.m_skeletonInstance.m_vecOrigin.m_vecZ",
            ]);
            let ck = key(CONTROLLER, &["m_steamID"]);
            for (_, e) in ctx.entities().iter() {
                if !e.active || e.class_name.as_ref() != PAWN || e.get_i64(k[3]) != 0 || e.get_i64(k[2]) <= 0 {
                    continue;
                }
                let Some(ctrl) = e.get_handle(k[0]).and_then(|h| ctx.entities().get_by_handle(h)) else { continue };
                let slot = ctrl.index - 1;
                let id = ctrl.get_u64(ck[0]).unwrap_or_default();
                if now.insert(slot, id) != Some(id) {
                    seated.push((ctx.tick(), slot, id));
                }
                let at = |i: usize| i32::try_from(e.get_i64(k[17 + i])).map_or(f32::NAN, |cell| awpy::cell_to_world(cell, e.get_f32(k[20 + i])));
                let angles = e.get_qangle(k[4]);
                let weapon = e.get_handle(k[14]).and_then(|h| ctx.entities().get_by_handle(h)).map(|w| {
                    let wk = key(w.class_name.as_ref(), &["m_AttributeManager.m_Item.m_iItemDefinitionIndex", "m_flRecoilIndex", "m_fAccuracyPenalty", "m_zoomLevel", "m_iClip1"]);
                    [w.get_i64(wk[0]) as f32, w.get_f32(wk[1]), w.get_f32(wk[2]), w.get_i64(wk[3]) as f32, w.get_i64(wk[4]) as f32]
                });
                let w = weapon.unwrap_or([-1.0; 5]);
                let row: [f32; TICK.len()] = [
                    ctx.tick() as f32, slot as f32, e.index as f32, at(0), at(1), at(2), e.get_f32(k[9]), e.get_f32(k[10]), e.get_f32(k[11]),
                    angles[0], angles[1], e.get_i64(k[1]) as f32, e.get_i64(k[2]) as f32, e.get_bool(k[5]).into(), ((e.get_i64(k[6]) & 1) as u8).into(),
                    e.get_bool(k[7]).into(), e.get_f32(k[8]), w[0], w[1], w[2], e.get_i64(k[12]) as f32, e.get_f32(k[13]), w[3], w[4],
                    e.get_bool(k[15]).into(), e.get_f32(k[16]),
                ];
                rows.extend_from_slice(&row);
            }
        };
        match segment {
            None => parser.run_to_end_filtered(&classes, on_tick)?,
            Some((start, last)) => parser.decode_segment(start, last, &classes, on_tick)?,
        }
        Ok((rows, seated))
    })?;
    let mut ticks = file("ticks.f32")?;
    let mut seated: Vec<(i32, i32, u64)> = Vec::new();
    let mut last = f32::MIN;
    for (rows, s) in parts {
        let mut end = last;
        for row in rows.chunks(TICK.len()).filter(|r| r[0] > last) {
            end = row[0];
            row.iter().try_for_each(|v| ticks.write_all(&v.to_le_bytes()))?;
        }
        last = end;
        seated.extend(s);
    }
    seated.sort_unstable();
    let mut now: HashMap<i32, u64> = HashMap::new();
    seated.retain(|&(_, slot, id)| now.insert(slot, id) != Some(id));

    let events = parser.event_datasets()?;
    let rounds = parser.rounds()?;
    let ranks = engagements::positions(&parser)?.controllers.ranks;
    let person = |id: Option<u64>| id.filter(|id| *id != 0).map(code);
    let json = serde_json::json!({
        "map": header.map_name,
        "patch": header.patch_version,
        "server": header.server_name.as_deref().map(|s| s.contains("Valve")),
        "tickrate": parser.tickrate(),
        "commands": seats.iter().map(|s| s.commands.len()).sum::<usize>(),
        "unread": seats.iter().map(|s| s.unread).sum::<u32>(),
        "tick_columns": TICK,
        "command_columns": COMMAND,
        "step_columns": ["when", "button_bit", "pressed", "forward", "left", "pitch", "yaw"],
        "moment_columns": ["player_tick_minus_client", "player_fraction", "render_tick_minus_client", "render_fraction", "pitch", "yaw"],
        "seats": seated.iter().map(|&(tick, slot, id)| serde_json::json!([tick, slot, person(Some(id))])).collect::<Vec<_>>(),
        "ranks": ranks.iter().map(|(id, r)| {
            let r = r.rank(MatchResult::Loss);
            (code(*id), serde_json::json!({"kind": r.kind, "before": r.before, "wins": r.wins}))
        }).collect::<HashMap<_, _>>(),
        "rounds": rounds.iter().map(|r| serde_json::json!([r.round_num, r.start_tick, r.freeze_end_tick, r.end_tick, r.is_knife_round])).collect::<Vec<_>>(),
        "shots": events.shots.iter().map(|s| serde_json::json!([s.tick, person(s.steamid), s.weapon, s.pitch, s.yaw])).collect::<Vec<_>>(),
        "damages": events.damages.iter().map(|d| serde_json::json!([d.tick, person(d.attacker_steamid), person(d.victim_steamid), d.weapon, d.dmg_health, d.hitgroup])).collect::<Vec<_>>(),
        "kills": events.kills.iter().map(|k| serde_json::json!([k.tick, person(k.attacker_steamid), person(k.victim_steamid), k.weapon])).collect::<Vec<_>>(),
    });
    std::fs::write(dir.join("match.json"), serde_json::to_vec(&json)?)?;
    Ok(())
}
