//! Makes the whole film: runs the parts in order and hands each what it needs.

use std::path::PathBuf;
use std::time::Instant;

use anyhow::{Context, Result};
use cs2_analysis::replay::Demo;
use rayon::prelude::*;
use serde::Serialize;

use crate::encode::{self, Encoder};
use crate::overlay::Overlay;
use crate::plan::{Camera, FPS, HEIGHT, Part, Picture, Plan, WIDTH};
use crate::sound::Stereo;
use crate::take::Take;
use crate::world::World;
use crate::{edit, rough};

/// Pictures drawn at the same time.
const TOGETHER: usize = 8;

pub struct Options {
    /// Holds the map meshes, `de_mirage.mesh`.
    pub maps_dir: PathBuf,
    /// Holds the voice.
    pub voice_dir: PathBuf,
    /// For what is downloaded once, such as the video codec.
    pub cache_dir: PathBuf,
    /// The film's file, an mp4.
    pub out: PathBuf,
    /// Called with what is being done, and how much of the whole is, 0 to 1.
    pub progress: Box<dyn Fn(&str, f32) + Send + Sync>,
}

/// A finished film, and all that was decided for it.
pub struct Made {
    pub plan: Plan,
    pub takes: Vec<Take>,
    pub cameras: Vec<Camera>,
    pub world: World,
    pub sound: Stereo,
    /// What took how many seconds.
    pub timings: Vec<(&'static str, f32)>,
}

/// Adds up what took how long.
struct Timer {
    last: Instant,
    timings: Vec<(&'static str, f32)>,
}

impl Timer {
    fn done(&mut self, what: &'static str) {
        self.timings.push((what, self.last.elapsed().as_secs_f32()));
        self.last = Instant::now();
    }
}

/// Decides everything about the film and makes its sound; the pictures are
/// still to be drawn.
pub fn prepare(demo: &std::path::Path, hero: u64, options: &Options) -> Result<Made> {
    let mut timer = Timer { last: Instant::now(), timings: Vec::new() };
    let progress = &options.progress;

    progress("Reading the match", 0.0);
    let demo = Demo::open(demo)?;
    let world = World::read(&options.maps_dir.join(format!("{}.mesh", demo.map())))?;
    timer.done("read the demo and the map");

    progress("Choosing the moments", 0.08);
    let moments = rough::pick(&demo, hero)?;
    let takes = Take::read_rounds(&demo, &[moments.best.0, moments.mistake.0])?;
    timer.done("choose");

    progress("Finding the words", 0.12);
    let mut lines = rough::lines(&takes, &moments);
    let voices: Vec<_> = lines.iter_mut().map(rough::speak).collect();
    // The edit sorts and drops lines: the words are how a voice finds its line.
    let voices: Vec<_> = lines.iter().map(|l| l.spoken.clone()).zip(voices).collect();
    timer.done("write and speak");

    let stretch = |part, take: usize, (_, from, to): (i32, i32, i32)| {
        let keys = takes[take].replay.kills.iter().map(|k| k.tick).filter(|t| (from..=to).contains(t));
        edit::Stretch { part, take, from, to, keys: keys.collect() }
    };
    let stretches = [stretch(Part::Best, 0, moments.best), stretch(Part::Mistake, 1, moments.mistake)];
    let plan = edit::plan(hero, demo.map(), &takes, &stretches, lines);
    let cameras = rough::cameras(&plan, &takes, &world);
    timer.done("edit and camera");

    let said: Vec<_> = plan.lines.iter().filter_map(|l| Some((l.start, voices.iter().find(|v| v.0 == l.spoken)?.1.clone()))).collect();
    let sound = rough::mix(&plan, &said);
    timer.done("sound");

    Ok(Made { plan, takes, cameras, world, sound, timings: timer.timings })
}

/// Films one player's match.
pub fn make(demo: &std::path::Path, hero: u64, options: &Options) -> Result<Made> {
    let mut made = prepare(demo, hero, options)?;
    let mut timer = Timer { last: Instant::now(), timings: std::mem::take(&mut made.timings) };
    let codec = encode::codec(&options.cache_dir)?;
    let mut encoder = Encoder::create(&options.out, &codec, WIDTH, HEIGHT, FPS)?;
    let overlay = made.overlay();
    let frames = made.plan.frames();
    for start in (0..frames).step_by(TOGETHER) {
        (options.progress)("Filming", 0.2 + 0.78 * start as f32 / frames as f32);
        let now = start..frames.min(start + TOGETHER);
        let batch: Vec<Picture> = now.into_par_iter().map(|i| made.picture(&overlay, i)).collect::<Result<_>>()?;
        batch.iter().try_for_each(|picture| encoder.frame(picture))?;
    }
    drop(overlay);
    timer.done("draw and encode");
    (options.progress)("Writing the film", 0.98);
    encoder.finish(&made.sound)?;
    timer.done("finish the file");
    (options.progress)("Done", 1.0);
    made.timings = timer.timings;
    Ok(made)
}

/// One player as drawn in one picture.
#[derive(Serialize)]
struct Drawn {
    player: u64,
    at: [f32; 3],
    yaw: f32,
    pitch: f32,
    crouch: f32,
}

/// One picture of the film.
#[derive(Serialize)]
struct Shot {
    round: i32,
    tick: f64,
    camera: Camera,
    players: Vec<Drawn>,
}

impl Made {
    pub fn overlay(&self) -> Overlay<'_> {
        Overlay::new(&self.plan, &self.takes, Some(&self.world))
    }

    /// One picture of the film, finished.
    pub fn picture(&self, overlay: &Overlay, frame: usize) -> Result<Picture> {
        let second = frame as f32 / FPS as f32;
        let (scene, tick) = self.plan.at(second).context("a film without scenes")?;
        let camera = &self.cameras[frame];
        let mut picture = Picture::new(WIDTH, HEIGHT);
        rough::render(&self.world, &self.takes[scene.take], tick, camera, &mut picture);
        let t = Instant::now();
        overlay.draw(&mut picture, second, camera);
        if std::env::var("T").is_ok() { eprintln!("overlay {:?}", t.elapsed()) }
        Ok(picture)
    }

    /// Everything a checker needs to hold the film against the demo. It has
    /// the players' Steam IDs, so it isn't for sharing.
    pub fn record(&self) -> Result<serde_json::Value> {
        let shot = |(i, camera): (usize, &Camera)| {
            let (scene, tick) = self.plan.at(i as f32 / FPS as f32)?;
            let take = &self.takes[scene.take];
            let drawn = |p: crate::take::Pose| {
                let player = take.replay.players[usize::from(p.player)].steamid;
                Drawn { player, at: p.at, yaw: p.yaw, pitch: p.pitch, crouch: p.crouch }
            };
            Some(Shot { round: take.replay.round, tick, camera: *camera, players: take.poses_at(tick).into_iter().map(drawn).collect() })
        };
        let shots: Vec<Shot> = self.cameras.iter().enumerate().filter_map(shot).collect();
        Ok(serde_json::json!({ "fps": FPS, "plan": self.plan, "frames": shots, "timings": self.timings }))
    }
}
