//! Films far more of a match than anyone would ask for, to find what the
//! cameras do wrong: every player's every round with a kill, with every death
//! as the mistake in turn, in both shapes, and the same rounds with trouble
//! made up from a seed. One JSON object a film.
//! `stress <demo> <map.mesh> [--made 3] [--voice <file>] [--only <film>]`

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use clap::Parser;
use cs2_analysis::replay::{Area, Demo, Kill, Replay, Side};
use cs2_film::camera;
use cs2_film::edit;
use cs2_film::pick::{self, Act, Beat, Best, Excuses, Mistake, Moments, Reason};
use cs2_film::plan::{Line, Picture, Plan, Shape};
use cs2_film::render::{Renderer, Stage};
use cs2_film::script;
use cs2_film::take::{Instant, Take};
use cs2_film::world::{World, add};
use rayon::prelude::*;

#[derive(Parser)]
struct Args {
    demo: PathBuf,
    map: PathBuf,
    /// How many made-up versions of each film; 0 films the match as it was.
    #[arg(long, default_value_t = 0)]
    made: u64,
    /// The first seed.
    #[arg(long, default_value_t = 1)]
    seed: u64,
    /// Every so many films only.
    #[arg(long, default_value_t = 1)]
    every: usize,
    /// Only these films; one alone is told in full.
    #[arg(long, value_delimiter = ',')]
    only: Vec<String>,
    /// With `only`: draws the pictures at these seconds as `OUT-SECOND.ppm`.
    #[arg(long, value_delimiter = ',')]
    stills: Vec<f32>,
    #[arg(long, default_value = "still")]
    out: PathBuf,
    /// Keeps the map's light for the pictures.
    #[arg(long, default_value = ".")]
    light: PathBuf,
    /// Real lengths of spoken lines, as for `preview`.
    #[arg(long)]
    voice: Option<PathBuf>,
}

type Voices = HashMap<String, Vec<(f32, f32, String)>>;

/// A film to make: who, in which rounds, and the seed of its trouble.
struct Job {
    name: String,
    hero: u64,
    best: usize,
    mistake: Option<usize>,
    seed: u64,
    shape: Shape,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let world = World::read(&args.map)?;
    let demo = Demo::open(&args.demo)?;
    let voices: Voices = args.voice.as_ref().map_or(Ok(HashMap::new()), |file| anyhow::Ok(serde_json::from_slice(&std::fs::read(file)?)?))?;
    let rounds: Vec<i32> = (1..=demo.rounds() as i32).filter(|&r| demo.round(r).is_ok()).collect();
    let takes = Take::read_rounds(&demo, &rounds)?;
    let label = args.demo.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut jobs = jobs(&demo, &takes, &label, args.seed, args.made);
    jobs = jobs.into_iter().step_by(args.every).collect();
    jobs.retain(|j| args.only.is_empty() || args.only.contains(&j.name));
    jobs.par_iter().for_each(|job| {
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| film(job, &takes, &world, demo.map(), &voices, &args)));
        match made {
            Ok(Some(report)) => println!("{report}"),
            Ok(None) => {}
            Err(_) => println!("{}", serde_json::json!({ "film": job.name, "panicked": true })),
        }
    });
    Ok(())
}

fn jobs(demo: &Demo, takes: &[Take], label: &str, seed: u64, made: u64) -> Vec<Job> {
    let players: Vec<u64> = demo.round(1).map(|r| r.players.iter().map(|p| p.steamid).collect()).unwrap_or_default();
    let mut out = vec![];
    for (n, &hero) in players.iter().enumerate() {
        let me = |t: &Take| t.replay.player_index(hero);
        let good: Vec<usize> = (0..takes.len()).filter(|&i| me(&takes[i]).is_some_and(|me| !own_kills(&takes[i].replay, me).is_empty())).collect();
        let deaths: Vec<usize> = (0..takes.len()).filter(|&i| me(&takes[i]).is_some_and(|me| own_death(&takes[i].replay, me).is_some())).collect();
        for (k, &best) in good.iter().enumerate() {
            let others: Vec<usize> = deaths.iter().copied().filter(|d| *d != best).collect();
            let mistake = (!others.is_empty()).then(|| others[k % others.len()]);
            for seed in if made == 0 { 0..1 } else { seed..seed + made } {
                for shape in [Shape::Wide, Shape::Tall] {
                    let name = format!("{label}/{n}/{}/{seed}/{shape:?}", takes[best].replay.round);
                    out.push(Job { name, hero, best, mistake, seed, shape });
                }
            }
        }
    }
    out
}

fn film(job: &Job, takes: &[Take], world: &World, map: &str, voices: &Voices, args: &Args) -> Option<serde_json::Value> {
    let mut own = vec![copy(&takes[job.best])];
    own.extend(job.mistake.map(|m| copy(&takes[m])));
    if job.seed > 0 {
        let mut dice = Dice(job.seed.wrapping_mul(7919) ^ job.hero ^ (job.best as u64) << 32);
        for take in &mut own {
            trouble(take, job.hero, world, &mut dice);
        }
    }
    let moments = moments(job.hero, own)?;
    let lines: Vec<Line> = script::write(&moments, &Default::default()).lines.into_iter().map(|line| spoken(line, voices)).collect();
    let plan = edit::plan(job.hero, map, &moments.takes, &edit::stretches(&moments), lines);
    let plan = Plan { shape: job.shape, ..plan };
    let started = std::time::Instant::now();
    let filmed = camera::film(&plan, &moments.takes, world);
    let took = started.elapsed().as_secs_f32();
    let checks = camera::check(&plan, &moments.takes, world, &filmed);
    if args.only.len() == 1 {
        for s in &plan.scenes {
            eprintln!("scene {:?} take {} {:.1}-{:.1} ticks {:.0}-{:.0}", s.part, s.take, s.start, s.end, s.time[0].1, s.time[s.time.len() - 1].1);
        }
        for l in &plan.lines {
            eprintln!("line {:?} {:.1}-{:.1} about {:?}: {}", l.part_of, l.start, l.end, l.about, l.text);
        }
        for s in &filmed.shots {
            eprintln!("shot {:.2}-{:.2} {:?} on {} with {:?}{}", s.frames.start as f32 / 30.0, s.frames.end as f32 / 30.0, s.view, s.on, s.with, if s.cut { ", cut" } else { "" });
        }
    }
    if !args.stills.is_empty() {
        let mut renderer = Renderer::new(world, map, &args.light);
        for second in &args.stills {
            let (scene, tick) = plan.at(*second)?;
            let take = &moments.takes[scene.take];
            let moment = Stage::new(take).moment(take, tick, take.replay.player_index(job.hero)?, *second);
            let [wide, high] = plan.shape.size().map(|n| n / 3);
            let mut picture = Picture::new(wide, high);
            renderer.draw(&moment, filmed.cameras.get((second * 30.0).round() as usize)?, &mut picture);
            let rgb: Vec<u8> = picture.pixels.iter().flat_map(|p| [p[0], p[1], p[2]]).collect();
            let file = args.out.with_extension(format!("{second:05.2}.ppm"));
            std::fs::write(file, [format!("P6 {wide} {high} 255\n").as_bytes(), &rgb].concat()).ok()?;
        }
    }
    Some(serde_json::json!({ "film": job.name, "seconds": plan.seconds, "took": took, "shots": filmed.shots.len(), "checks": checks }))
}

fn copy(t: &Take) -> Take {
    Take { replay: t.replay.clone(), instants: t.instants.clone(), places: t.places.clone(), hits: t.hits.clone(), blinded: t.blinded.clone() }
}

/// The hero's kills of the other side before the round is decided.
fn own_kills(replay: &Replay, me: u8) -> Vec<usize> {
    let counts = |k: &Kill| k.killer == Some(me) && pick::side_of(replay, k.victim) != pick::side_of(replay, me) && k.tick <= replay.end_tick;
    (0..replay.kills.len()).filter(|&i| counts(&replay.kills[i])).collect()
}

fn own_death(replay: &Replay, me: u8) -> Option<usize> {
    replay.kills.iter().position(|k| k.victim == me && k.tick <= replay.end_tick && k.killer.is_some_and(|by| pick::side_of(replay, by) != pick::side_of(replay, me)))
}

/// What [`pick::moments`] would say of these rounds, had it chosen them.
fn moments(hero: u64, takes: Vec<Take>) -> Option<Moments> {
    let replay = &takes[0].replay;
    let me = replay.player_index(hero)?;
    let side = pick::side_of(replay, me);
    let second = |s: f32| (s * replay.tickrate) as i32;
    let kills = own_kills(replay, me);
    let last = replay.kills[*kills.last()?].tick;
    let beats: Vec<Beat> = kills.iter().map(|&i| (i, replay.kills[i].tick)).filter(|(_, tick)| last - tick < second(60.0)).map(|(i, tick)| {
        let (before, after) = pick::around(replay, tick);
        Beat { tick, act: Act::Kill(i), since: before, before: pick::chance(replay, side, before), after: pick::chance(replay, side, after.max(tick)) }
    }).collect();
    let from = (beats[0].tick - second(4.0)).max(replay.live_tick);
    let best = Best { take: 0, from, to: (last + second(2.5)).min(replay.last_tick), beats, won: replay.winner == Some(side), clutch: None, fell: None, contested_defuse: false };
    let mistake = takes.get(1).and_then(|take| {
        let replay = &take.replay;
        let me = replay.player_index(hero)?;
        let side = pick::side_of(replay, me);
        let kill = own_death(replay, me)?;
        let death = replay.kills[kill].tick;
        let choice = (death - (1.6 * replay.tickrate) as i32).max(replay.live_tick);
        let mut reasons = vec![Reason::Unused];
        reasons.extend(pick::nearest_teammate(take, me, choice).map(|(teammate, units)| Reason::Alone { teammate, units }));
        Some(Mistake {
            take: 1,
            from: (choice - (5.0 * replay.tickrate) as i32).max(replay.live_tick),
            to: (death + (2.5 * replay.tickrate) as i32).min(replay.last_tick),
            choice, contact: None, stepped_out: true, death, kill,
            before: pick::chance(replay, side, choice), after: pick::chance(replay, side, pick::around(replay, death).1.max(death)),
            thrown: 0.0, reasons, avoidable: 0.6, excuses: Excuses::default(),
        })
    });
    let scores = vec![(3, 4); takes.len()];
    Some(Moments { hero, takes, best: Some(best), lesser: None, mistake, encore: None, scores })
}

/// SplitMix64.
struct Dice(u64);

impl Dice {
    fn roll(&mut self) -> f32 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);
        let z = (self.0 ^ (self.0 >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        let z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        ((z ^ (z >> 31)) >> 40) as f32 / (1u64 << 24) as f32
    }

    fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * self.roll()
    }
}

/// More enemies shot right after another, some of them side by side, and
/// smokes around the fights.
fn trouble(take: &mut Take, hero: u64, world: &World, dice: &mut Dice) {
    let Some(me) = take.replay.player_index(hero) else { return };
    let rate = take.replay.tickrate;
    let mut fights: Vec<(i32, u8)> = own_kills(&take.replay, me).iter().map(|&i| (take.replay.kills[i].tick, take.replay.kills[i].victim)).collect();
    for (tick, victim) in fights.clone() {
        if dice.roll() < 0.6 {
            let at = tick + (dice.between(0.05, 1.4) * rate) as i32;
            let lives = |p: u8| take.pose_at(p, f64::from(at)).is_some();
            let other: Vec<u8> = (0..take.replay.players.len() as u8).filter(|&p| p != victim && pick::side_of(&take.replay, p) != pick::side_of(&take.replay, me) && lives(p)).collect();
            if other.is_empty() || !lives(me) || at >= take.replay.end_tick {
                continue;
            }
            let other = other[(dice.roll() * other.len() as f32) as usize % other.len()];
            let beside = take.pose_at(victim, f64::from(tick - 2)).and_then(|pose| {
                let spots: Vec<_> = (0..12).map(|i| { let a = (i * 30) as f32 + dice.0 as f32 % 30.0; add(pose.at, [100.0 * a.to_radians().cos(), 100.0 * a.to_radians().sin(), 0.0]) }).collect();
                spots.into_iter().find(|s| !camera::behind(world, add(*s, [0.0, 0.0, 64.0])) && world.room(add(*s, [0.0, 0.0, 50.0]), 18.0) >= 17.0 && world.sees(add(*s, [0.0, 0.0, 50.0]), add(pose.at, [0.0, 0.0, 50.0])))
            });
            // Somebody elsewhere has to be in the hero's sight, or a while later.
            let there = (at - tick) as f32 > 0.8 * rate
                || matches!((take.pose_at(me, f64::from(at)), take.pose_at(other, f64::from(at))), (Some(a), Some(b)) if world.sees(camera::head(&a), camera::head(&b)));
            let beside = beside.filter(|_| !there || dice.roll() < 0.7);
            if beside.is_none() && !there {
                continue;
            }
            kill(take, me, other, at, beside);
            fights.push((at, other));
        }
    }
    if let Some(death) = own_death(&take.replay, me) {
        fights.push((take.replay.kills[death].tick, take.replay.kills[death].killer.unwrap_or(me)));
    }
    for (tick, other) in fights {
        if dice.roll() < 0.35 {
            let about = if dice.roll() < 0.5 { me } else { other };
            let start = tick - (dice.between(0.3, 4.0) * rate) as i32;
            if let Some(pose) = take.pose_at(about, f64::from(tick - 2)) {
                let away = dice.between(60.0, 420.0);
                let turn = dice.between(0.0, std::f32::consts::TAU);
                take.replay.smokes.push(Area { start, end: start + (18.0 * rate) as i32, x: pose.at[0] + away * turn.cos(), y: pose.at[1] + away * turn.sin(), z: pose.at[2], side: Some(Side::T) });
            }
        }
    }
}

/// The hero kills somebody then, who may have stood somewhere else.
fn kill(take: &mut Take, me: u8, victim: u8, tick: i32, stood: Option<[f32; 3]>) {
    if let Some(at) = stood {
        for Instant { poses, .. } in take.instants.iter_mut().filter(|i| (i.tick - tick).abs() < 260) {
            for pose in poses.iter_mut().filter(|p| p.player == victim) {
                pose.at = at;
                pose.velocity = [0.0; 3];
            }
        }
    }
    for Instant { poses, .. } in take.instants.iter_mut().filter(|i| i.tick >= tick) {
        poses.retain(|p| p.player != victim);
    }
    take.replay.frames.iter_mut().filter(|f| f.tick >= tick).for_each(|f| f.states.retain(|s| s.player != victim));
    take.replay.kills.retain(|k| k.victim != victim && (k.killer != Some(victim) || k.tick < tick));
    let [x, y, z] = stood.unwrap_or_default();
    take.replay.kills.push(Kill { tick, killer: Some(me), victim, weapon: "ak47".into(), headshot: false, x, y, z });
    take.replay.kills.sort_by_key(|k| k.tick);
}

/// How long the voice takes, or would take, roughly: as in `preview`.
fn spoken(line: Line, voices: &Voices) -> Line {
    if let Some(words) = voices.get(&line.text) {
        return Line { end: words.last().map_or(0.0, |w| w.1), words: words.clone(), ..line };
    }
    let seconds = |word: &str| 0.862 * (0.1 + 0.055 * word.len() as f32 + if word.ends_with(['.', ',', '?', '!']) { 0.22 } else { 0.0 });
    let mut at = 0.0;
    let mut words = vec![];
    for word in line.text.split_whitespace() {
        words.push((at, at + seconds(word), word.to_string()));
        at += seconds(word);
    }
    Line { words, end: at, ..line }
}
