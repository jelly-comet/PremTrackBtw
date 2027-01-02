//! Makes the whole film: runs the parts in order and hands each what it needs.

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::PathBuf;
use std::sync::mpsc::sync_channel;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use cs2_analysis::replay::Demo;
use serde::Serialize;

use crate::encode::Encoder;
use crate::overlay::{Overlay, Second};
use crate::plan::{Camera, FPS, Line, Mono, Picture, Plan, Shape};
use crate::sound::Stereo;
use crate::take::Take;
use crate::world::World;
use crate::pick::{self, Show};
use crate::edit;
use crate::render::{Moment, Renderer, Stage};
use crate::voice::{self, Speech, Voice};
use crate::{camera, script, sound, timely};

/// Pictures drawn and waiting for their text, at 8 MB each.
const AHEAD: usize = 3;
/// So often the coach looks for other words.
const MOST_TRIES: usize = 8;

pub struct Options {
    /// Holds the map meshes, `de_mirage.mesh`.
    pub maps_dir: PathBuf,
    /// Holds the voice, downloaded there when it is missing.
    pub voice_dir: PathBuf,
    /// For what is downloaded once, or worked out once, such as the light of a map.
    pub cache_dir: PathBuf,
    /// The film's file, a WebM.
    pub out: PathBuf,
    pub shape: Shape,
    /// What the film is about.
    pub show: Show,
    /// Who draws, such as a graphics card. Without one, or when it can't, the processor does.
    pub drawer: Option<Box<NewDrawer>>,
    /// Draws the pictures at half the size and blows them up: a quick look.
    pub draft: bool,
    /// Called with what is being done, and how much of the whole is, 0 to 1.
    pub progress: Box<dyn Fn(&str, f32) + Send + Sync>,
}

/// Draws the film's pictures without their text, in order. One that works on
/// several at once takes a few before it gives the first.
pub trait Drawer: Send {
    fn ask(&mut self, moment: Moment, camera: &Camera) -> Result<()>;
    /// The next picture of those asked for.
    fn next(&mut self) -> Result<Picture>;
    /// How many may be asked for before the first is taken.
    fn ahead(&self) -> usize {
        1
    }
}

/// Gets a drawer ready for a map, given its name, for pictures of a size. The
/// last is the folder for what is worked out once.
pub type NewDrawer = dyn Fn(&World, &str, [usize; 2], &std::path::Path) -> Result<Box<dyn Drawer>> + Send + Sync;

/// The processor, one picture after the other.
struct Processor {
    renderer: Renderer,
    size: [usize; 2],
    drawn: std::collections::VecDeque<Picture>,
}

impl Drawer for Processor {
    fn ask(&mut self, moment: Moment, camera: &Camera) -> Result<()> {
        let mut picture = Picture::new(self.size[0], self.size[1]);
        self.renderer.draw(&moment, camera, &mut picture);
        self.drawn.push_back(picture);
        Ok(())
    }

    fn next(&mut self) -> Result<Picture> {
        self.drawn.pop_front().context("no picture was asked for")
    }
}

/// A finished film, and all that was decided for it.
pub struct Made {
    pub plan: Plan,
    pub takes: Vec<Take>,
    /// Rounds won before each take's, by the player's team and by the other.
    pub scores: Vec<(usize, usize)>,
    pub cameras: Vec<Camera>,
    pub world: World,
    /// What is shown beside the best round.
    pub second: Second,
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
    let named = demo.events().kills.iter().any(|k| k.attacker_steamid.is_some() && k.victim_steamid.is_some());
    if demo.rounds() > 0 && !named {
        // Some recordings lack the list that names the game's events, or who they are about.
        bail!("this recording doesn't say who shot whom, so it can't be made into a film. Try a newer one");
    }
    let world = World::read(&options.maps_dir.join(format!("{}.mesh", demo.map())))?;
    timer.done("read the demo and the map");

    progress("Choosing the moments", 0.08);
    let moments = pick::moments(&demo, Some(&world), hero, options.show)?;
    timer.done("choose");

    progress("Finding the words", 0.12);
    let stretches = edit::stretches(&moments);
    let coach = coach(options)?;
    // The edit sorts and drops lines: the words are how a voice finds its line.
    let mut voices: HashMap<String, Speech> = HashMap::new();
    let mut unfit: HashSet<&'static str> = HashSet::new();
    let mut in_the_way: Vec<(Option<i32>, u8)> = Vec::new();
    let mut tries = 0;
    let cut = loop {
        let mut lines = script::write(&moments, &unfit);
        lines.retain(|l| !in_the_way.contains(&(l.about, l.spare)));
        speak(&mut lines, &coach, &mut voices, options)?;
        let mut cut = edit::plan(hero, demo.map(), &moments.takes, &stretches, lines.clone());
        // What isn't so while it is said is told in other words.
        let wrong = timely::untimely(&cut, &moments.takes);
        if let Some(i) = timely::in_the_way(&cut).or_else(|| timely::stuck(&cut)).filter(|_| tries < MOST_TRIES) {
            in_the_way.push((cut.lines[i].about, cut.lines[i].spare));
            tries += 1;
            continue;
        }
        if wrong.is_empty() {
            break cut;
        }
        tries += 1;
        if tries > MOST_TRIES {
            // Better unsaid than untrue. Without them the others are said at other moments.
            let mut wrong = wrong;
            while !wrong.is_empty() {
                let unsaid: Vec<String> = wrong.iter().map(|&i| cut.lines[i].text.clone()).collect();
                lines.retain(|l| !unsaid.contains(&l.text));
                cut = edit::plan(hero, demo.map(), &moments.takes, &stretches, lines.clone());
                wrong = timely::untimely(&cut, &moments.takes);
            }
            break cut;
        }
        unfit.extend(wrong.iter().map(|&i| cut.lines[i].template));
    };
    timer.done("write, speak and edit");

    let second = match &moments.mistake {
        None => Second::Good,
        Some(m) if m.lesson().is_some() => Second::ToFix,
        Some(_) => Second::Hurt,
    };
    let (takes, scores) = (moments.takes, moments.scores);
    let plan = Plan { shape: options.shape, ..cut };
    let cameras = camera::cameras(&plan, &takes, &world);
    timer.done("camera");

    let speech = |line: &Line| voices.get(&line.text).map(|v| v.sound.clone()).unwrap_or_default();
    let speeches: Vec<Mono> = plan.lines.iter().map(speech).collect();
    let sound = sound::mix(&plan, &takes, &cameras, &speeches);
    timer.done("sound");

    Ok(Made { plan, takes, scores, cameras, world, second, sound, timings: timer.timings })
}

/// The coach's voice, downloaded if it isn't there yet.
fn coach(options: &Options) -> Result<Voice> {
    let progress = &options.progress;
    if !voice::installed(&options.voice_dir) {
        voice::fetch(&options.voice_dir, |done, all| {
            let what = format!("Downloading the coach's voice, {} of {} MB", done / 1_000_000, all / 1_000_000);
            progress(&what, 0.12 + 0.02 * done as f32 / all as f32);
        })?;
    }
    Voice::load(&options.voice_dir)
}

/// Has the coach say what they haven't said yet, and notes in the lines how
/// long each takes and when its words come.
fn speak(lines: &mut [Line], coach: &Voice, said: &mut HashMap<String, Speech>, options: &Options) -> Result<()> {
    (options.progress)("Recording the coach", 0.14);
    let new: Vec<String> = lines.iter().map(|l| l.text.clone()).filter(|t| !said.contains_key(t)).collect();
    let speeches = coach.say_all(&new)?;
    said.extend(new.into_iter().zip(speeches));
    for line in lines {
        let speech = &said[&line.text];
        (line.start, line.end, line.words) = (0.0, speech.sound.seconds(), speech.words.clone());
    }
    Ok(())
}

/// Films one player's match.
pub fn make(demo: &std::path::Path, hero: u64, options: &Options) -> Result<Made> {
    let mut made = prepare(demo, hero, options)?;
    let mut timer = Timer { last: Instant::now(), timings: std::mem::take(&mut made.timings) };
    let [width, height] = options.shape.size();
    let mut encoder = Encoder::create(&options.out, width, height, FPS)?;
    let overlay = made.overlay();
    let frames = made.plan.frames();
    let (mut waited, mut encoded) = (0.0, 0.0);
    // One draws, one writes on it, and one encodes, each a picture ahead of
    // the next.
    let written = std::thread::scope(|scope| -> Result<f32> {
        let (send, drawn) = sync_channel(AHEAD);
        let (pass, lettered) = sync_channel(AHEAD);
        let made = &made;
        scope.spawn(move || {
            let mut painter = match made.painter(options) {
                Ok(painter) => painter,
                Err(why) => return drop(send.send(Err(why))),
            };
            let mut asked = 0;
            for i in 0..frames {
                while asked < frames.min(i + painter.drawer.ahead().max(1)) {
                    if let Err(why) = painter.ask(asked) {
                        return drop(send.send(Err(why)));
                    }
                    asked += 1;
                }
                // A closed channel means the other end failed, and says why itself.
                if send.send(painter.next()).is_err() {
                    return;
                }
            }
        });
        let writer = scope.spawn(move || {
            let mut written = 0.0;
            for (i, picture) in drawn.into_iter().enumerate() {
                let picture = picture.map(|mut picture: Picture| {
                    let start = Instant::now();
                    overlay.draw(&mut picture, i as f32 / FPS as f32, &made.cameras[i]);
                    written += start.elapsed().as_secs_f32();
                    picture
                });
                if pass.send(picture).is_err() {
                    break;
                }
            }
            written
        });
        for i in 0..frames {
            (options.progress)("Filming", 0.2 + 0.78 * i as f32 / frames as f32);
            let start = Instant::now();
            let picture = lettered.recv().context("a picture is missing")??;
            let there = Instant::now();
            encoder.frame(&picture)?;
            waited += (there - start).as_secs_f32();
            encoded += there.elapsed().as_secs_f32();
        }
        // Closed first, or a writer with a picture too many would wait forever.
        drop(lettered);
        writer.join().map_err(|_| anyhow::anyhow!("writing on the pictures panicked"))
    })?;
    timer.done("draw and encode");
    timer.timings.extend([("  of it, waiting for pictures", waited), ("  of it, encoding", encoded), ("  beside it, text on them", written)]);
    (options.progress)("Writing the film", 0.98);
    encoder.finish(&made.sound)?;
    timer.done("finish the file");
    (options.progress)("Done", 1.0);
    made.timings = timer.timings;
    Ok(made)
}

/// Why no film came out, for the player: what they can do something about
/// without the technical rest.
pub fn plain(why: &anyhow::Error) -> String {
    let full = |e: &std::io::Error| matches!(e.kind(), ErrorKind::StorageFull | ErrorKind::QuotaExceeded);
    if why.chain().filter_map(|e| e.downcast_ref()).any(full) {
        return "the disk is full. A film needs some 200 MB: make room and try again".into();
    }
    if why.chain().any(|e| e.is::<ureq::Error>()) {
        return "the coach's voice has to be downloaded once (65 MB), and that didn't work. \
                Check your internet connection and try again"
            .into();
    }
    format!("{why:#}")
}

/// Draws the film's pictures, still without text.
pub struct Painter<'a> {
    film: &'a Made,
    drawer: Box<dyn Drawer>,
    draft: bool,
    /// One for each take.
    stages: Vec<Stage>,
}

impl Painter<'_> {
    /// One picture, when none is waiting.
    pub fn draw(&mut self, frame: usize) -> Result<Picture> {
        self.ask(frame)?;
        self.next()
    }

    fn ask(&mut self, frame: usize) -> Result<()> {
        let film = self.film;
        let second = frame as f32 / FPS as f32;
        let (scene, tick) = film.plan.at(second).context("the film is empty")?;
        let take = &film.takes[scene.take];
        let hero = take.replay.player_index(film.plan.hero).context("the player is not in the round")?;
        let moment = self.stages[scene.take].moment(take, tick, hero, second);
        self.drawer.ask(moment, film.cameras.get(frame).context("past the film's end")?)
    }

    fn next(&mut self) -> Result<Picture> {
        let picture = self.drawer.next()?;
        Ok(if self.draft { twice(&picture) } else { picture })
    }
}

/// The picture at double the size.
fn twice(small: &Picture) -> Picture {
    let mut large = Picture::new(small.width * 2, small.height * 2);
    let at = |x: usize, y: usize| small.pixels[y.min(small.height - 1) * small.width + x.min(small.width - 1)];
    for (i, pixel) in large.pixels.iter_mut().enumerate() {
        let (x, y) = (i % (small.width * 2), i / (small.width * 2));
        let four = [at(x / 2, y / 2), at(x.div_ceil(2), y / 2), at(x / 2, y.div_ceil(2)), at(x.div_ceil(2), y.div_ceil(2))];
        *pixel = [0, 1, 2, 3].map(|c| (four.iter().map(|p| u16::from(p[c])).sum::<u16>() / 4) as u8);
    }
    large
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
        Overlay::new(&self.plan, &self.takes, &self.scores, Some(&self.world), self.second)
    }

    pub fn painter(&self, options: &Options) -> Result<Painter<'_>> {
        let size = self.plan.shape.size().map(|n| if options.draft { n / 2 } else { n });
        let (world, map, cache) = (&self.world, &self.plan.map, &options.cache_dir);
        let other = options.drawer.as_ref().map(|new| new(world, map, size, cache));
        let drawer: Box<dyn Drawer> = match other {
            Some(Ok(drawer)) => drawer,
            other => {
                if let Some(Err(why)) = other {
                    eprintln!("The processor draws the film: {why:#}");
                }
                Box::new(Processor { renderer: Renderer::new(world, map, cache), size, drawn: Default::default() })
            }
        };
        Ok(Painter {
            film: self,
            drawer,
            draft: options.draft,
            stages: self.takes.iter().map(Stage::new).collect(),
        })
    }

    /// One picture of the film, finished.
    pub fn picture(&self, painter: &mut Painter, overlay: &Overlay, frame: usize) -> Result<Picture> {
        let mut picture = painter.draw(frame)?;
        overlay.draw(&mut picture, frame as f32 / FPS as f32, self.cameras.get(frame).context("past the film's end")?);
        Ok(picture)
    }

    /// What is written on the pictures: each change, and the frame it comes at.
    fn written(&self) -> Result<Vec<(usize, serde_json::Value)>> {
        let overlay = self.overlay();
        let mut all: Vec<(usize, serde_json::Value)> = Vec::new();
        for frame in 0..self.plan.frames() {
            let page = serde_json::to_value(overlay.page(frame as f32 / FPS as f32))?;
            if all.last().is_none_or(|last| last.1 != page) {
                all.push((frame, page));
            }
        }
        Ok(all)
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
        Ok(serde_json::json!({ "fps": FPS, "plan": self.plan, "frames": shots, "written": self.written()?, "timings": self.timings }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_full_disk_and_a_missing_network_are_said_plainly() {
        let error = |kind: ErrorKind| std::io::Error::from(kind);
        let full = anyhow::Error::from(error(ErrorKind::StorageFull)).context("writing film.part");
        assert!(plain(&full).starts_with("the disk is full"));
        let offline = anyhow::Error::from(ureq::Error::HostNotFound).context("downloading");
        assert!(plain(&offline).contains("internet connection"));
        let other = anyhow::Error::from(error(ErrorKind::PermissionDenied)).context("writing film.part");
        assert_eq!(plain(&other), "writing film.part: permission denied");
    }
}
