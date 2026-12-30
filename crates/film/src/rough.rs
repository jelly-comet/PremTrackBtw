//! Stand-ins for the parts that aren't here yet. Goes away with them.
use crate::plan::*;
use crate::take::Take;
use crate::world::*;
use rayon::prelude::*;

pub struct Rough {
    pub best: (i32, i32, i32),
    pub mistake: (i32, i32, i32),
}

/// `(round, from, to)` of the round with most kills, and of the costliest death.
pub fn pick(demo: &cs2_analysis::replay::Demo, hero: u64) -> anyhow::Result<Rough> {
    let (mut best, mut mistake) = ((0, (1, 0, 0)), (-1.0, (1, 0, 0)));
    for round in 1..=demo.rounds() as i32 {
        let Ok(r) = demo.round(round) else { continue };
        let Some(me) = r.player_index(hero) else { continue };
        let kills: Vec<_> = r.kills.iter().filter(|k| k.killer == Some(me) && k.victim != me).map(|k| k.tick).collect();
        if kills.len() > best.0 {
            best = (kills.len(), (round, (kills[0] - 4 * 64).max(r.first_tick), (kills[kills.len() - 1] + 128).min(r.last_tick)));
        }
        if let Some(d) = r.kills.iter().find(|k| k.victim == me) {
            let c = cs2_analysis::win::Curve::of(&r, cs2_analysis::win::engine());
            let fall = (c.at(f64::from(d.tick - 64)) - c.at(f64::from(d.tick + 64))).abs();
            if fall > mistake.0 && round != best.1.0 {
                mistake = (fall, (round, (d.tick - 9 * 64).max(r.first_tick), (d.tick + 128).min(r.last_tick)));
            }
        }
    }
    eprintln!("{best:?} {mistake:?} rounds {}", demo.rounds());
    Ok(Rough { best: best.1, mistake: mistake.1 })
}

pub fn lines(takes: &[Take], r: &Rough) -> Vec<Line> {
    let line = |part, take, text: &str, about| Line { part_of: Some(part), take, text: text.into(), spoken: text.into(), about, ..Default::default() };
    let _ = takes;
    vec![
        line(Part::Hook, 0, "One round to be proud of. One you gave away.", None),
        line(Part::Best, 0, "Round on the line, and you find the first one.", Some(r.best.1 + 256)),
        line(Part::Best, 0, "Then you keep the pressure on, and that is the round.", Some(r.best.2 - 128)),
        line(Part::Mistake, 1, "Now watch this. You have the lead here.", Some(r.mistake.1 + 100)),
        line(Part::Mistake, 1, "You peek alone, and nobody is close enough to trade you.", Some(r.mistake.2 - 300)),
        line(Part::Mistake, 1, "Wait for a teammate, and you win this round.", Some(r.mistake.2 - 64)),
        line(Part::Outro, 1, "Fix that one, and you climb.", None),
    ]
}

/// As if spoken at an even pace.
pub fn speak(line: &mut Line) -> Mono {
    let mut t = 0.05;
    line.words.clear();
    for w in line.text.split_whitespace() {
        let d = 0.1 + 0.05 * w.len() as f32;
        line.words.push((t, t + d, w.into()));
        t += d + 0.05;
    }
    (line.start, line.end) = (0.0, t);
    let tone = |i: usize| {
        let s = i as f32 / 48000.0;
        let on = line.words.iter().any(|w| s > w.0 && s < w.1);
        if on { (s * 160.0 * 6.283).sin() * 0.12 } else { 0.0 }
    };
    Mono { rate: 48000, samples: (0..(t * 48000.0) as usize).map(tone).collect() }
}

pub fn cameras(plan: &Plan, takes: &[Take], world: &World) -> Vec<Camera> {
    let mut last: Option<(usize, V3, V3)> = None;
    (0..plan.frames())
        .map(|i| {
            let (scene, tick) = plan.at(i as f32 / FPS as f32).expect("a scene");
            let take = &takes[scene.take];
            let hero = take.replay.player_index(plan.hero).unwrap_or(0);
            let (eye, target) = match take.pose_at(hero, tick) {
                Some(p) => {
                    let head = add(p.at, [0.0, 0.0, 70.0]);
                    let (s, c) = p.yaw.to_radians().sin_cos();
                    let back = unit([-c, -s, 0.45]);
                    let far = world.ray(head, back, 210.0).map_or(200.0, |h| (h.distance - 12.0).max(10.0));
                    (add(head, scale(back, far)), add(head, [c * 120.0, s * 120.0, -10.0]))
                }
                None => last.map_or(([0.0; 3], [1.0, 0.0, 0.0]), |l| (l.1, l.2)),
            };
            let k = if last.is_some_and(|l| l.0 == scene.take) { 0.12 } else { 1.0 };
            let (e, t) = last.map_or((eye, target), |l| (l.1, l.2));
            let mix = |a: V3, b: V3| add(a, scale(sub(b, a), k));
            let (e, t) = (mix(e, eye), mix(t, target));
            last = Some((scene.take, e, t));
            Camera { eye: e, target: t, roll: 0.0, fov: 75.0 }
        })
        .collect()
}

pub fn render(world: &World, take: &Take, tick: f64, camera: &Camera, out: &mut Picture) {
    const S: usize = 10;
    let (w, h) = (out.width / S, out.height / S);
    let f = unit(sub(camera.target, camera.eye));
    let r = unit(cross(f, [0.0, 0.0, 1.0]));
    let u = cross(r, f);
    let z = (camera.fov.to_radians() / 2.0).tan() / (h as f32 / 2.0);
    let poses = take.poses_at(tick);
    let sides: Vec<_> = poses.iter().map(|p| take.replay.players[p.player as usize].side).collect();
    out.pixels.par_chunks_mut(w * S * S).enumerate().for_each(|(y, rows)| {
        for x in 0..w {
            let (a, b) = ((x as f32 - w as f32 / 2.0) * z, (h as f32 / 2.0 - y as f32) * z);
            let way = unit(add(f, add(scale(r, a), scale(u, b))));
            let hit = world.ray(camera.eye, way, 8000.0);
            let mut far = hit.map_or(8000.0, |h| h.distance);
            let mut c = match hit {
                Some(s) => {
                    let [p, q, t] = world.corners(s.triangle);
                    let n = unit(cross(sub(q, p), sub(t, p)));
                    let l = 0.45 + 0.35 * n[2].abs() + 0.2 * n[0].abs();
                    let fog = (far / 5000.0).min(0.7);
                    [150.0, 132.0, 110.0].map(|v| v * l * (1.0 - fog) + 120.0 * fog)
                }
                None => [120.0, 150.0, 180.0],
            };
            for (p, side) in poses.iter().zip(&sides) {
                // A capsule, as a few balls.
                for k in 0..5 {
                    let m = add(p.at, [0.0, 0.0, 14.0 + 14.0 * k as f32]);
                    let to = sub(m, camera.eye);
                    let along = dot(to, way);
                    let off = dot(to, to) - along * along;
                    if along > 0.0 && off < 196.0 && along < far {
                        far = along;
                        let l = 0.6 + 0.4 * (1.0 - off / 196.0);
                        c = if *side == cs2_analysis::replay::Side::T { [230.0, 160.0, 70.0] } else { [90.0, 160.0, 230.0] }.map(|v| v * l);
                    }
                }
            }
            let px = [c[0] as u8, c[1] as u8, c[2] as u8, 255];
            for j in 0..S {
                rows[j * w * S + x * S..][..S].fill(px);
            }
        }
    });
}

pub fn mix(plan: &Plan, voices: &[(f32, Mono)]) -> crate::sound::Stereo {
    let mut left = vec![0.0f32; (plan.seconds * 48000.0) as usize];
    for (start, v) in voices {
        for (i, s) in v.samples.iter().enumerate() {
            if let Some(o) = left.get_mut((start * 48000.0) as usize + i) {
                *o += s;
            }
        }
    }
    crate::sound::Stereo { rate: 48000, right: left.clone(), left }
}
