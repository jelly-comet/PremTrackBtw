//! What the hand coach finds in one match, as JSON for the sample page.
//! Players are numbers; ratings are rounded; nothing says which match it is.
//! usage: hand_page <demo.dem>
use std::path::Path;

use cs2_analysis::engagements::{self, Pawn};
use cs2_analysis::hand::{self, flicks, keys, sprays};
use cs2_analysis::{MatchResult, inputs, weapons};
use serde_json::{Value, json};

fn main() -> anyhow::Result<()> {
    let path = std::env::args().nth(1).ok_or_else(|| anyhow::anyhow!("which demo?"))?;
    let path = Path::new(&path);
    let parser = awpy::Parser::from_file(path)?;
    let positions = engagements::positions(&parser)?;
    let events = parser.event_datasets()?;
    let rounds = parser.rounds()?;
    let live: Vec<(i32, i32)> = rounds
        .iter()
        .filter(|r| !r.is_knife_round)
        .map(|r| (r.freeze_end_tick.or(r.start_tick).unwrap_or(r.end_tick), r.end_tick))
        .collect();
    let start = std::time::Instant::now();
    let seats = inputs::read(path)?;
    let read = start.elapsed();
    let hands = hand::read(&seats, &positions, &events.shots, &events.damages, &live, parser.tickrate());
    eprintln!("inputs {read:.2?}, hands {:.2?}", start.elapsed() - read);
    let when = |tick: i32| {
        let i = live.partition_point(|w| w.0 <= tick).saturating_sub(1);
        json!([i + 1, (tick - live[i].0) / 64])
    };
    let mut ids: Vec<u64> = hands.keys().copied().collect();
    ids.sort_unstable();
    let gun = |id: u64, tick: i32| events.shots.iter().find(|s| s.steamid == Some(id) && s.tick == tick).map(|s| s.weapon.trim_start_matches("weapon_").to_string());
    let hit = |id: u64, tick: i32| events.damages.iter().any(|d| d.attacker_steamid == Some(id) && (tick..tick + 4).contains(&d.tick));
    let players: Vec<Value> = ids
        .iter()
        .map(|id| {
            let h = &hands[id];
            let commands = |from: i32, to: i32| {
                let slot = positions.seats.iter().rfind(|s| s.2 == *id && s.0 <= from).map(|s| s.1);
                seats
                    .iter()
                    .filter(move |s| Some(s.slot) == slot)
                    .flat_map(move |s| s.commands.iter().filter(move |c| (from..to).contains(&c.tick)).map(move |c| (s, c)))
            };
            let motion = |tick: i32| {
                let m = &positions.motions[id];
                m.binary_search_by_key(&tick, |m| m.0).ok().map(|i| m[i].1.velocity[0].hypot(m[i].1.velocity[1]).round())
            };
            let shots: Vec<Value> = h
                .shots
                .iter()
                .map(|e| {
                    let from = e.tick - 46;
                    // Ticks from the shot's own, and the key or trigger that moved.
                    let steps: Vec<Value> = commands(from, e.tick + 8)
                        .flat_map(|(s, c)| s.steps(c).iter().map(move |st| (c.tick, *st)))
                        .filter(|(_, st)| st.button & (1 | 8 | 16 | 512 | 1024) != 0)
                        .map(|(t, st)| json!([((t - e.tick) as f32 + st.when.max(0.0) - e.when) * 15.625, st.button.trailing_zeros(), u8::from(st.pressed)]))
                        .collect();
                    let held = commands(from, from + 1).next().map_or(0, |(_, c)| c.buttons[0]);
                    let speed: Vec<Value> = (from..e.tick + 8).map(|t| json!(motion(t - 1))).collect();
                    json!({"tick": e.tick, "at": when(e.tick), "gun": gun(*id, e.tick), "hit": hit(*id, e.tick), "speed": e.speed, "when": e.when, "stop": e.stop, "steps": steps, "held": held, "v": speed})
                })
                .collect();
            let flicks: Vec<Value> = h
                .flicks
                .iter()
                .map(|f| {
                    let find = |tick: i32, who: u64| -> Option<Pawn> {
                        let i = positions.frames.partition_point(|fr| fr.tick <= tick).checked_sub(1)?;
                        positions.frames[i].pawns.iter().find(|p| p.steamid == who).copied()
                    };
                    let path: Vec<Value> = commands(f.tick - 45, f.tick + 1)
                        .flat_map(|(s, c)| s.moments(c).iter().map(move |m| (c.tick, *m)))
                        .filter_map(|(t, m)| {
                            let (me, them) = (find(t, *id)?, find(t - 7, f.target)?);
                            let (x, y, z) = (them.eye[0] - me.eye[0], them.eye[1] - me.eye[1], them.eye[2] - me.eye[2]);
                            let left = (m.yaw - y.atan2(x).to_degrees() + 540.0).rem_euclid(360.0) - 180.0;
                            let up = -z.atan2(x.hypot(y)).to_degrees();
                            let round = |v: f32| (v * 100.0).round() / 100.0;
                            Some(json!([round(-left * m.pitch.to_radians().cos()), round(m.pitch - up)]))
                        })
                        .collect();
                    let away = find(f.tick, *id).zip(find(f.tick, f.target)).map(|(a, b)| (0..3).map(|i| (a.eye[i] - b.eye[i]).powi(2)).sum::<f32>().sqrt().round());
                    json!({"tick": f.tick, "at": when(f.tick), "gun": gun(*id, f.tick), "hit": hit(*id, f.tick), "size": f.size, "past": f.past, "below": f.below, "miss": f.miss, "after": f.after, "away": away, "path": path})
                })
                .collect();
            // Where each bullet flew, in degrees right of and above the first.
            let sprayed: Vec<Value> = positions
                .seats
                .iter()
                .enumerate()
                .filter(|(_, seat)| seat.2 == *id && h.by_mouse())
                .filter_map(|(i, &(from, slot, _))| {
                    let seat = seats.iter().find(|s| s.slot == slot)?;
                    let until = positions.seats[i + 1..].iter().find(|s| s.1 == slot).map_or(i32::MAX, |s| s.0);
                    let sat = |tick: i32| (from..until).contains(&tick);
                    let mut fired: Vec<_> = events.shots.iter().filter(|s| s.steamid == Some(*id) && sat(s.tick) && weapons::kind(&s.weapon) == weapons::Kind::Gun).collect();
                    fired.sort_by_key(|s| s.tick);
                    let hits = events.damages.iter().filter(|d| d.attacker_steamid == Some(*id) && sat(d.tick) && weapons::kind(&d.weapon) == weapons::Kind::Gun);
                    let at = |tick: i32| seat.commands.partition_point(|c| c.tick < tick);
                    let player = hand::Player {
                        steamid: *id,
                        tickrate: parser.tickrate(),
                        seat,
                        commands: &seat.commands[at(from)..at(until)],
                        shots: fired,
                        hits: hits.collect(),
                        live_windows: &live,
                    };
                    Some(sprays::paths(&player, &positions.frames))
                })
                .flatten()
                .map(|(s, path)| {
                    let round = |v: f32| (v * 100.0).round() / 100.0;
                    let turn = |v: f32| (v + 540.0).rem_euclid(360.0) - 180.0;
                    let path: Vec<Value> = path.iter().map(|b| json!([round(-turn(b[1] - path[0][1])), round(path[0][0] - b[0])])).collect();
                    json!({"at": when(s.tick), "gun": s.gun, "bullets": s.bullets, "up": round(s.up), "down": round(s.down), "path": path})
                })
                .collect();
            // Only the app's own: the same sprays as in its sums.
            assert_eq!(sprayed.len(), if h.by_mouse() { h.sprays.len() } else { 0 });
            let rating = positions.controllers.ranks.get(id).and_then(|r| r.rank(MatchResult::Loss).premier_before()).map(|r| (r + 250) / 500 * 500);
            json!({"rating": rating, "commands": h.commands, "keys": keys::Sums::of(&h.shots), "flicks": flicks::Sums::of(&h.flicks), "sprays": h.stats().sprays, "mouse": h.mouse, "sensitivity": h.sensitivity.map(|s| (s * 1000.0).round() / 1000.0), "sprayed": sprayed, "shots": shots, "moves": flicks})
        })
        .collect();
    println!("{}", json!({"rounds": live.len(), "players": players}));
    Ok(())
}
