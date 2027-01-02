//! Edits and films every player of a demo with the words it would get, prints what a
//! program finds wrong with the cameras, and draws quick contact sheets:
//! `preview <demo> <map.mesh> [--sheets <folder>] [--player <n>]`.

use std::collections::HashMap;
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::Result;
use clap::Parser;
use cs2_analysis::replay::Demo;
use cs2_film::camera::{self, Filmed, Framing};
use cs2_film::edit;
use cs2_film::pick;
use cs2_film::plan::{Camera, Line, Picture, Plan, Shape};
use cs2_film::render::{Renderer, Stage};
use cs2_film::script;
use cs2_film::take::Take;
use cs2_film::world::{V3, World, add, cross, dot, sub, unit};
use rayon::prelude::*;

#[derive(Parser)]
struct Args {
    demo: PathBuf,
    map: PathBuf,
    /// Print one JSON object a player instead of words.
    #[arg(long)]
    json: bool,
    /// Draw a contact sheet of each film into this folder.
    #[arg(long)]
    sheets: Option<PathBuf>,
    /// Only this player, from 0.
    #[arg(long)]
    player: Option<usize>,
    /// Draw them as the film would look, keeping the map's light in this folder.
    #[arg(long)]
    look: Option<PathBuf>,
    /// Pictures a second in the sheets, and the seconds to draw.
    #[arg(long, default_value_t = 1.0)]
    rate: f32,
    #[arg(long, default_value_t = 0.0)]
    from: f32,
    #[arg(long, default_value_t = 60.0)]
    to: f32,
    /// How wide one picture is.
    #[arg(long, default_value_t = 320)]
    wide: usize,
    /// 9:16, for a phone.
    #[arg(long)]
    tall: bool,
    /// How long the voice takes, as `{"text": [[start, end, "word"], ..]}`; without it, or for
    /// lines that aren't in it, a guess.
    #[arg(long)]
    voice: Option<PathBuf>,
    /// Checks both shapes.
    #[arg(long)]
    both: bool,
}

fn main() -> Result<()> {
    let args = Args::parse();
    let world = World::read(&args.map)?;
    let demo = Demo::open(&args.demo)?;
    let voices: Voices = args.voice.as_ref().map_or(Ok(HashMap::new()), |file| anyhow::Ok(serde_json::from_slice(&std::fs::read(file)?)?))?;
    let heroes: Vec<u64> = demo.round(1)?.players.iter().map(|p| p.steamid).collect();
    for (n, &hero) in heroes.iter().enumerate().filter(|(n, _)| args.player.is_none_or(|p| p == *n)) {
        let moments = match pick::moments(&demo, Some(&world), hero, Default::default()) {
            Ok(moments) => moments,
            Err(why) => {
                eprintln!("player {n}: {why:#}");
                continue;
            }
        };
        let takes = &moments.takes;
        let lines: Vec<Line> = script::write(&moments, &Default::default()).lines.into_iter().map(|line| spoken(line, &voices)).collect();
        let shapes: &[Shape] = if args.both { &[Shape::Wide, Shape::Tall] } else if args.tall { &[Shape::Tall] } else { &[Shape::Wide] };
        for &shape in shapes {
            let started = std::time::Instant::now();
            let (plan, dropped) = edit::plan_and_dropped(hero, demo.map(), takes, &edit::stretches(&moments), lines.clone());
            let plan = Plan { shape, ..plan };
            let edited = started.elapsed();
            let filmed = camera::film(&plan, takes, &world);
            let took = started.elapsed() - edited;
            let checks = camera::check(&plan, takes, &world, &filmed);
            if args.json {
                let said = |l: &Line| serde_json::json!({ "part": l.part_of, "text": l.text, "spare": l.spare, "opinion": l.claims.is_empty() });
                let report = serde_json::json!({
                    "player": n, "map": plan.map, "shape": plan.shape, "seconds": plan.seconds, "silence": edit::dead_air(&plan, takes), "air": edit::air(&plan, takes, &edit::stretches(&moments)),
                    "overlapping_lines": plan.lines.windows(2).filter(|w| w[1].start < w[0].end).count(),
                    "dropped": dropped.iter().map(said).collect::<Vec<_>>(),
                    "camera_seconds": took.as_secs_f32(), "checks": checks, "shots": filmed.shots,
                });
                println!("{report}");
            } else {
                println!("player {n}: {:.1} s, {} scenes, {} shots, silence {:.1} s, filmed in {took:.1?}", plan.seconds, plan.scenes.len(), filmed.shots.len(), edit::dead_air(&plan, takes));
                println!("  {checks:?}");
                dropped.iter().for_each(|line| println!("  left out: {}", line.text));
                if args.player.is_some() {
                    tell(&plan, &filmed);
                }
            }
            if let Some(folder) = &args.sheets {
                sheet(&args, &folder.join(format!("sheet{n}{}.ppm", if shape == Shape::Tall { "-tall" } else { "" })), &plan, takes, &world, &filmed)?;
            }
        }
    }
    Ok(())
}

fn tell(plan: &Plan, filmed: &Filmed) {
    for s in &plan.scenes {
        println!("  scene {:?} take {} {:.1}-{:.1} ticks {:.0}-{:.0}", s.part, s.take, s.start, s.end, s.time[0].1, s.time[s.time.len() - 1].1);
    }
    for l in &plan.lines {
        println!("  line {:?} {:.1}-{:.1} about {:?}, shown {:.0}: {}", l.part_of, l.start, l.end, l.about, plan.at(l.start).map_or(0.0, |a| a.1), l.text);
    }
    for s in &filmed.shots {
        println!("  shot {:.1}-{:.1} {:?} on {} with {:?}{}", s.frames.start as f32 / 30.0, s.frames.end as f32 / 30.0, s.view, s.on, s.with, if s.cut { ", cut" } else { "" });
    }
}

type Voices = HashMap<String, Vec<(f32, f32, String)>>;

/// How long the voice takes, or would take, roughly.
fn spoken(line: Line, voices: &Voices) -> Line {
    if let Some(words) = voices.get(&line.text) {
        return Line { end: words.last().map_or(0.0, |w| w.1), words: words.clone(), ..line };
    }
    // Held against the 870 lines of 92 films, this is right on average.
    let seconds = |word: &str| 0.862 * (0.1 + 0.055 * word.len() as f32 + if word.ends_with(['.', ',', '?', '!']) { 0.22 } else { 0.0 });
    let mut at = 0.0;
    let mut words = vec![];
    for word in line.text.split_whitespace() {
        words.push((at, at + seconds(word), word.to_string()));
        at += seconds(word);
    }
    Line { words, end: at, ..line }
}

fn sheet(args: &Args, path: &Path, plan: &Plan, takes: &[Take], world: &World, filmed: &Filmed) -> Result<()> {
    let (wide, high) = (args.wide, (args.wide as f32 / plan.shape.aspect()) as usize);
    let to = args.to.min(plan.seconds);
    let count = ((to - args.from) * args.rate) as usize;
    let across = (1920 / wide).min(count.max(1));
    let at = |i: usize| (((args.from + i as f32 / args.rate) * 30.0) as usize).min(filmed.cameras.len() - 1);
    let pictures: Vec<Vec<[u8; 3]>> = if let Some(kept) = &args.look { look(wide, high, &(0..count).map(at).collect::<Vec<_>>(), plan, takes, world, filmed, kept) } else { (0..count)
        .into_par_iter()
        .map(|i| {
            draw(wide, high, at(i), plan, takes, world, filmed)
        })
        .collect() };
    let rows = count.div_ceil(across);
    let mut out = vec![[0u8; 3]; (wide + 4) * across * (high + 4) * rows];
    for (i, picture) in pictures.iter().enumerate() {
        let (x, y) = (i % across * (wide + 4), i / across * (high + 4));
        for row in 0..high {
            let at = (y + row) * (wide + 4) * across + x;
            out[at..at + wide].copy_from_slice(&picture[row * wide..(row + 1) * wide]);
        }
    }
    let mut file = std::fs::File::create(path)?;
    write!(file, "P6 {} {} 255\n", (wide + 4) * across, (high + 4) * rows)?;
    file.write_all(out.as_flattened())?;
    Ok(())
}

/// Pictures by the film's own renderer.
#[allow(clippy::too_many_arguments)]
fn look(wide: usize, high: usize, frames: &[usize], plan: &Plan, takes: &[Take], world: &World, filmed: &Filmed, kept: &Path) -> Vec<Vec<[u8; 3]>> {
    let mut renderer = Renderer::new(world, &plan.map, kept);
    let stages: Vec<Stage> = takes.iter().map(Stage::new).collect();
    let mut picture = Picture::new(wide, high);
    let mut draw = |frame: usize| {
        let second = frame as f32 / 30.0;
        let (scene, tick) = plan.at(second).expect("a frame of the film");
        let take = &takes[scene.take];
        let hero = take.replay.player_index(plan.hero).unwrap_or(0);
        renderer.draw(&stages[scene.take].moment(take, tick, hero, second), &filmed.cameras[frame], &mut picture);
        picture.pixels.iter().map(|p| [p[0], p[1], p[2]]).collect()
    };
    frames.iter().map(|&f| draw(f)).collect()
}

/// One picture, flat and quick: walls grey, the hero yellow, enemies red,
/// teammates blue. Bars mark what text and buttons cover; a white dot says that
/// somebody speaks.
fn draw(wide: usize, high: usize, frame: usize, plan: &Plan, takes: &[Take], world: &World, filmed: &Filmed) -> Vec<[u8; 3]> {
    let camera = &filmed.cameras[frame];
    let mut canvas = Canvas { wide, high, camera, near: vec![f32::MAX; wide * high], pixels: vec![[150, 185, 215]; wide * high] };
    for t in 0..world.triangles.len() as u32 {
        canvas.triangle(world.corners(t), [190.0, 180.0, 165.0], true);
    }
    let second = frame as f32 / 30.0;
    if let Some((scene, tick)) = plan.at(second) {
        let take = &takes[scene.take];
        let hero = take.replay.player_index(plan.hero);
        let side = hero.map(|h| side_of(take, h));
        let (now, last): (_, Vec<_>) = (take.poses_at(tick), take.replay.kills.iter().filter(|k| f64::from(k.tick) <= tick).collect());
        let fallen = last.iter().filter(|k| now.iter().all(|p| p.player != k.victim)).filter_map(|k| take.pose_at(k.victim, f64::from(k.tick - 2)));
        let fallen: Vec<_> = fallen.collect();
        for pose in now.iter().chain(&fallen) {
            let colour = if Some(pose.player) == hero {
                [255.0, 215.0, 40.0]
            } else if Some(side_of(take, pose.player)) == side {
                [70.0, 120.0, 255.0]
            } else {
                [235.0, 50.0, 40.0]
            };
            let high = if now.iter().any(|p| p.player == pose.player) { 72.0 - 18.0 * pose.crouch } else { 18.0 };
            canvas.body(pose.at, high, pose.yaw, colour);
        }
        for s in take.replay.smokes.iter().filter(|s| tick >= f64::from(s.start) && tick < f64::from(s.end)) {
            canvas.body([s.x, s.y, s.z], 120.0, 0.0, [215.0, 215.0, 215.0]);
        }
    }
    let framing = Framing::of(plan.shape);
    for y in 0..high {
        let share = y as f32 / high as f32;
        if share < framing.top || share > 1.0 - framing.bottom {
            canvas.pixels[y * wide..(y + 1) * wide].iter_mut().for_each(|p| *p = p.map(|c| c / 4 * 3));
        }
    }
    if plan.lines.iter().any(|l| second >= l.start && second < l.end) {
        for y in 4..12 {
            canvas.pixels[y * wide + 4..y * wide + 12].fill([255; 3]);
        }
    }
    canvas.pixels
}

fn side_of(take: &Take, player: u8) -> cs2_analysis::replay::Side {
    take.replay.players[usize::from(player)].side
}

struct Canvas<'a> {
    wide: usize,
    high: usize,
    camera: &'a Camera,
    near: Vec<f32>,
    pixels: Vec<[u8; 3]>,
}

impl Canvas<'_> {
    fn body(&mut self, at: V3, high: f32, yaw: f32, colour: [f32; 3]) {
        let ring = |r: f32, z: f32| -> Vec<V3> {
            (0..8).map(|i| i as f32 * 45f32.to_radians()).map(|a| [at[0] + r * a.cos(), at[1] + r * a.sin(), at[2] + z]).collect()
        };
        let rings = [ring(8.0, 0.0), ring(15.0, high * 0.6), ring(13.0, high * 0.8), ring(6.0, high * 0.85), ring(7.0, high)];
        for pair in rings.windows(2) {
            for i in 0..8 {
                let j = (i + 1) % 8;
                self.triangle([pair[0][i], pair[0][j], pair[1][j]], colour, false);
                self.triangle([pair[0][i], pair[1][j], pair[1][i]], colour, false);
            }
        }
        // The gun says which way they look.
        let way = [yaw.to_radians().cos(), yaw.to_radians().sin(), 0.0];
        let from = add(at, [0.0, 0.0, high * 0.75]);
        let to = add(from, way.map(|w| w * 40.0));
        self.triangle([from, to, add(from, [0.0, 0.0, 6.0])], [30.0; 3], false);
    }

    fn triangle(&mut self, corners: [V3; 3], colour: [f32; 3], one_sided: bool) {
        let normal = unit(cross(sub(corners[1], corners[0]), sub(corners[2], corners[0])));
        if one_sided && dot(normal, sub(corners[0], self.camera.eye)) > 0.0 {
            return;
        }
        let aim = unit(sub(self.camera.target, self.camera.eye));
        let right = unit(cross(aim, [0.0, 0.0, 1.0]));
        let up = cross(right, aim);
        let half = (self.camera.fov / 2.0).to_radians().tan();
        let seen = corners.map(|p| { let to = sub(p, self.camera.eye); [dot(to, right), dot(to, up), dot(to, aim)] });
        let mut points: Vec<V3> = vec![];
        for i in 0..3 {
            let (a, b) = (seen[i], seen[(i + 1) % 3]);
            if a[2] >= 4.0 {
                points.push(a);
            }
            if (a[2] >= 4.0) != (b[2] >= 4.0) {
                let t = (4.0 - a[2]) / (b[2] - a[2]);
                points.push([0, 1, 2].map(|k| a[k] + (b[k] - a[k]) * t));
            }
        }
        if points.len() < 3 {
            return;
        }
        let light = 0.55 + 0.45 * dot(normal, unit([0.35, 0.5, 0.8])).max(0.0) + 0.08 * normal[0];
        let scale = self.high as f32 / 2.0 / half;
        let flat: Vec<V3> = points.iter().map(|p| [self.wide as f32 / 2.0 + p[0] / p[2] * scale, self.high as f32 / 2.0 - p[1] / p[2] * scale, 1.0 / p[2]]).collect();
        for i in 1..flat.len() - 1 {
            self.fill([flat[0], flat[i], flat[i + 1]], colour, light);
        }
    }

    fn fill(&mut self, [a, b, c]: [V3; 3], colour: [f32; 3], light: f32) {
        let area = (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0]);
        if area.abs() < 1e-6 {
            return;
        }
        let range = |k: usize, most: usize| {
            let low = a[k].min(b[k]).min(c[k]).floor().clamp(0.0, most as f32) as usize;
            let high = (a[k].max(b[k]).max(c[k]).ceil() + 1.0).clamp(0.0, most as f32) as usize;
            low..high
        };
        for y in range(1, self.high) {
            for x in range(0, self.wide) {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                let u = ((px - a[0]) * (c[1] - a[1]) - (py - a[1]) * (c[0] - a[0])) / area;
                let v = ((b[0] - a[0]) * (py - a[1]) - (b[1] - a[1]) * (px - a[0])) / area;
                if u < 0.0 || v < 0.0 || u + v > 1.0 {
                    continue;
                }
                let far = 1.0 / (a[2] + (b[2] - a[2]) * u + (c[2] - a[2]) * v);
                let at = y * self.wide + x;
                if far < self.near[at] {
                    self.near[at] = far;
                    let fog = (far / 5000.0).min(0.6);
                    self.pixels[at] = [0, 1, 2].map(|k| (colour[k] * light * (1.0 - fog) + [150.0, 185.0, 215.0][k] * fog).min(255.0) as u8);
                }
            }
        }
    }
}
