//! Mixes voice, shots and music. Everything but the voice is made here from
//! noise and tones: there are no recordings, so there is nothing to license.
//!
//! [`story`] finds what happens when, [`cues`] turns the match into effects
//! ([`guns`], [`effects`]) placed around the camera by [`space`], [`music`]
//! writes and plays a piece that fits the cuts, and [`master`] puts the voice
//! on top.

mod cues;
pub mod dsp;
pub mod effects;
pub mod guns;
pub mod master;
pub mod music;
mod space;
pub mod story;

use std::collections::HashMap;

use rayon::prelude::*;

use crate::plan::{Camera, FPS, Mono, Plan};
use crate::take::Take;
use crate::world::{V3, add, scale, sub};
use cues::{Cue, Cues, Lasting, Stay, What};
pub use dsp::Stereo;
use dsp::{Biquad, Rng, SECOND, at_rate, convolve, from_db, samples};
use guns::{Gun, Shot};
use music::{Mood, Score};
use space::{HERE, Heard, Rooms, hear};
use story::Story;

/// The three parts of the film's sound, as loud as they are in the mix.
pub struct Stems {
    pub voice: Stereo,
    pub effects: Stereo,
    pub music: Stereo,
}

/// The film's whole sound: two channels at 48 kHz, as long as the film.
/// `cameras` has one for every frame, `speeches` one for every line.
pub fn mix(plan: &Plan, takes: &[Take], cameras: &[Camera], speeches: &[Mono]) -> Stereo {
    let stems = stems(plan, takes, cameras, speeches);
    let mut sum = stems.voice;
    sum.add(0, &stems.effects, 1.0);
    sum.add(0, &stems.music, 1.0);
    master::finish(&sum)
}

/// The parts before they are put together, for listening to them alone.
pub fn stems(plan: &Plan, takes: &[Take], cameras: &[Camera], speeches: &[Mono]) -> Stems {
    let long = samples(plan.seconds);
    let story = Story::of(plan, takes, cameras);
    let score = Score::write(&story);
    let cues = cues::read(plan, takes, &story);
    let rooms = Rooms::new(&mut Rng(story.seed ^ 0x726F_6F6D));
    let (voice, (mut effects, mut music)) = rayon::join(
        || speak(plan, speeches, long),
        || {
            rayon::join(
                || Scenery { plan, cameras, rooms: &rooms, story: &story }.record(&cues, &score, long),
                || accompany(plan, &score, &story, &rooms, long),
            )
        },
    );
    let presence = master::presence(&voice);
    // The decisive kill may land under a line: there the music gives less way.
    let bold = per_frame(plan, |second| f32::from(score.mood(second) == Some(Mood::Drop)));
    let bold = master::spread(&bold, samples(1.0 / FPS as f32), long);
    // Its first moment is let through nearly whole, or it would not be felt.
    let mut landing = vec![0.0f32; long];
    for span in score.spans.iter().filter(|s| s.mood == Mood::Drop) {
        for (i, l) in landing.iter_mut().skip(samples(span.start)).take(samples(0.8)).enumerate() {
            *l = 1.0 - (i as f32 / samples(0.8) as f32).powi(2);
        }
    }
    master::step_back(&mut music, &presence, |i| 7.0 - 3.0 * bold[i] - 3.0 * landing[i], 5.0);
    master::step_back(&mut effects, &presence, |_| 5.0, 3.0);
    // The music gives way first and most, so that a shot stays a shot even
    // under words. Turning down smoothly misses a little the first time.
    let most: Vec<f32> = landing.iter().map(|l| 20.0 - 16.0 * l).collect();
    let (mut music_left, mut effects_left) = (most.clone(), most);
    for _ in 0..2 {
        let more = master::still_to_clear(&voice, &music, |i| 13.0 - 4.0 * bold[i]);
        master::turn_down(&mut music, &more, &mut music_left);
        let mut others = music.clone();
        others.add(0, &effects, 1.0);
        let more = master::still_to_clear(&voice, &others, |_| 7.0);
        master::turn_down(&mut music, &more, &mut music_left);
        master::turn_down(&mut effects, &more, &mut effects_left);
    }
    Stems { voice: Stereo { rate: dsp::RATE, right: voice.clone(), left: voice }, effects, music }
}

/// Every line where the plan has it.
fn speak(plan: &Plan, speeches: &[Mono], long: usize) -> Vec<f32> {
    let dressed: Vec<Vec<f32>> = speeches.par_iter().map(master::dress).collect();
    let mut out = vec![0.0; long];
    for (line, voice) in plan.lines.iter().zip(&dressed) {
        dsp::add(&mut out, samples(line.start), voice, 1.0);
    }
    out
}

/// The music with its hall, dulled where time runs slowly.
fn accompany(plan: &Plan, score: &Score, story: &Story, rooms: &Rooms, long: usize) -> Stereo {
    let played = music::play(score, story, long);
    let mut out = played.dry;
    out.add(0, &convolve(&played.hall, &rooms.hall), 0.55);
    // Slow motion puts the music under water, but never the drop itself.
    let dull = per_frame(plan, |second| {
        if score.mood(second) == Some(Mood::Drop) { 0.0 } else { slowness(plan, second) }
    });
    low_pass_along(&mut out, &dull, 900.0);
    let level: Vec<f32> = (0..=plan.frames()).map(|f| from_db(score.level(f as f32 / FPS as f32) - 3.0)).collect();
    let level = master::spread(&level, samples(1.0 / FPS as f32), long);
    out.channels().into_iter().for_each(|c| {
        // Speech lives here: the music leaves it a little room at all times.
        Biquad::high_shelf(900.0, 6.5).run(c);
        Biquad::bell(3000.0, 0.8, -1.5).run(c);
        c.iter_mut().zip(&level).for_each(|(s, k)| *s *= k);
        dsp::fade_out(c, 0.35);
    });
    out
}

/// 0 at normal speed, 1 when time crawls or stands still.
fn slowness(plan: &Plan, second: f32) -> f32 {
    ((0.75 - speed(plan, second)) / 0.4).clamp(0.0, 1.0)
}

/// How fast time runs over the tenth of a second from there on: 1 as played.
fn speed(plan: &Plan, second: f32) -> f32 {
    let Some((scene, from)) = plan.at(second) else { return 1.0 };
    let long = 0.1f32.min(scene.end - second);
    let rate = 64.0;
    match plan.at(second + long * 0.99) {
        Some((_, to)) if long > 0.01 => ((to - from) / rate / f64::from(long * 0.99)) as f32,
        _ => 1.0,
    }
}

/// A value for every frame, eased so nothing jumps.
fn per_frame(plan: &Plan, value: impl Fn(f32) -> f32) -> Vec<f32> {
    let mut now = 0.0;
    (0..=plan.frames())
        .map(|f| {
            now += (value(f as f32 / FPS as f32) - now) * 0.3;
            now
        })
        .collect()
}

/// Dulls a sound along a curve of one value a frame: 0 leaves it, 1 cuts all
/// above `floor` hertz.
fn low_pass_along(sound: &mut Stereo, dull: &[f32], floor: f32) {
    let curve = master::spread(dull, samples(1.0 / FPS as f32), sound.len());
    for channel in sound.channels() {
        let mut sweep = dsp::Sweep::default();
        for (s, d) in channel.iter_mut().zip(&curve) {
            let low = sweep.low_pass(*s, 19_000.0 * (floor / 19_000.0).powf(*d), 0.1);
            *s += (low - *s) * (d * 20.0).min(1.0);
        }
    }
}

/// Where the effects are recorded: the film's cameras and rooms.
struct Scenery<'a> {
    plan: &'a Plan,
    cameras: &'a [Camera],
    rooms: &'a Rooms,
    story: &'a Story,
}

/// The effects as they come in: straight, and into each of the rooms.
struct Desk {
    straight: Stereo,
    street: Vec<f32>,
    close: Vec<f32>,
    hall: Vec<f32>,
}

/// One take of a sound. Only shots bring their own echo.
struct Sample {
    dry: Vec<f32>,
    tail: Option<Stereo>,
}

impl Scenery<'_> {
    fn record(&self, cues: &Cues, score: &Score, long: usize) -> Stereo {
        let mut desk = Desk { straight: Stereo::silent(long), street: vec![0.0; long], close: vec![0.0; long], hall: vec![0.0; long] };
        let samples = self.samples(cues, score);
        let mut rng = Rng(self.story.seed ^ 0x6375_6573);
        for (i, cue) in cues.cues.iter().enumerate() {
            let takes = &samples[&cue.what];
            let crowded = matches!(cue.what, What::Shot(_))
                && cues.cues[i + 1..].iter().take_while(|c| c.at < cue.at + 0.22).any(|c| c.what == cue.what && c.hero == cue.hero);
            let sample = &takes[(rng.number() % takes.len() as u64) as usize];
            self.place(&mut desk, cue, sample, crowded, cues::jitter(cue, &mut rng));
        }
        for stay in &cues.stays {
            self.keep(&mut desk, stay, &mut rng);
        }
        let mut out = desk.straight;
        for (dry, room, gain) in [(&desk.street, &self.rooms.street, 0.75), (&desk.close, &self.rooms.close, 0.6), (&desk.hall, &self.rooms.hall, 0.7)] {
            out.add(0, &convolve(dry, room), gain);
        }
        out.add(0, &effects::air(self.plan.seconds, &mut rng), 0.012);
        self.deafen(&mut out, cues);
        self.edits(&mut out, &mut rng);
        master::soft_clip(&mut out, 0.62);
        out
    }

    /// Makes every sound the film needs, a few of each that repeats.
    fn samples(&self, cues: &Cues, score: &Score) -> HashMap<What, Vec<Sample>> {
        let mut wanted: Vec<What> = vec![];
        for cue in &cues.cues {
            if !wanted.contains(&cue.what) {
                wanted.push(cue.what);
            }
        }
        let make = |(i, &what): (usize, &What)| {
            let mut rng = Rng(self.story.seed ^ (i as u64 + 1).wrapping_mul(0x9E37_79B9));
            let takes = match what {
                What::Step => 10,
                What::Shot(_) | What::Hit | What::Impact | What::Bounce => 5,
                _ => 2,
            };
            (what, (0..takes).map(|_| sample(what, score, &mut rng)).collect())
        };
        wanted.par_iter().enumerate().map(make).collect()
    }

    fn camera(&self, second: f32) -> Option<&Camera> {
        self.cameras.get((second * FPS as f32) as usize).or(self.cameras.last())
    }

    /// How a place sounds at a film second. The hero is always near the ear.
    fn heard(&self, second: f32, place: Option<V3>, hero: bool) -> Heard {
        match (place, self.camera(second)) {
            (Some(at), Some(camera)) => {
                let near = if hero { 0.45 } else { 1.0 };
                hear(camera, add(camera.eye, scale(sub(at, camera.eye), near)))
            }
            _ => HERE,
        }
    }

    fn place(&self, desk: &mut Desk, cue: &Cue, sample: &Sample, crowded: bool, jitter: f32) {
        let heard = self.heard(cue.at, cue.place, cue.hero);
        let rate = cues::slowed(cue.speed) * jitter;
        let at = cues::sample_at(cue.at);
        let mut dry = at_rate(&sample.dry, rate);
        if heard.hertz < 16_000.0 {
            Biquad::low_pass(heard.hertz, 0.6).run(&mut dry);
        }
        let ears = [heard.left * cue.gain, heard.right * cue.gain];
        desk.straight.add_mono(at, &dry, ears);
        let middle = 0.5 * (ears[0] + ears[1]);
        if let Some(tail) = &sample.tail {
            // In a burst the next shot covers this one's echo.
            let gain = if crowded { 0.5 } else { 1.0 };
            for (channel, (tail, ear)) in desk.straight.channels().into_iter().zip([(&tail.left, ears[0]), (&tail.right, ears[1])]) {
                let mut tail = at_rate(tail, rate);
                Biquad::low_pass(heard.hertz, 0.6).run(&mut tail);
                dsp::add(channel, at, &tail, gain * (0.6 * ear + 0.4 * middle) * (1.0 + 0.5 * heard.far));
            }
        }
        if cue.place.is_none() {
            return dsp::add(&mut desk.hall, at, &dry, 0.22 * middle);
        }
        let outside = matches!(cue.what, What::Shot(_) | What::He | What::Flash | What::BombBlast);
        let room = if outside { &mut desk.street } else { &mut desk.close };
        dsp::add(room, at, &dry, middle * (0.16 + 0.5 * heard.far));
        // Slow motion smears.
        let slow = (1.0 - cue.speed).clamp(0.0, 1.0);
        dsp::add(&mut desk.hall, at, &dry, 0.55 * slow * middle);
    }

    /// A smoke's hiss or a fire, followed by the camera.
    fn keep(&self, desk: &mut Desk, stay: &Stay, rng: &mut Rng) {
        let long = (stay.end - stay.start).min(self.plan.seconds - stay.start);
        let (sound, gain) = match stay.what {
            Lasting::Smoke => (effects::smoke_hiss(long, rng), 0.10 * dsp::fall(stay.age, 1.5)),
            Lasting::Fire => (effects::fire(long, rng), 0.16),
        };
        let (at, hop) = (cues::sample_at(stay.start), samples(1.0 / FPS as f32));
        let frames = sound.len() / hop + 2;
        let heard: Vec<Heard> = (0..frames).map(|f| self.heard(stay.start + f as f32 / FPS as f32, Some(stay.place), false)).collect();
        let curve = |value: fn(&Heard) -> f32| master::spread(&heard.iter().map(value).collect::<Vec<_>>(), hop, sound.len());
        let hertz = curve(|h| h.hertz);
        for (channel, ear) in desk.straight.channels().into_iter().zip([curve(|h| h.left), curve(|h| h.right)]) {
            let mut sweep = dsp::Sweep::default();
            for (i, s) in sound.iter().enumerate().take(channel.len().saturating_sub(at)) {
                channel[at + i] += gain * ear[i] * sweep.low_pass(*s, hertz[i], 0.0);
            }
        }
    }

    /// After a flash the world goes dull and the ears ring.
    fn deafen(&self, out: &mut Stereo, cues: &Cues) {
        if cues.deaf.is_empty() {
            return;
        }
        let dull = per_frame(self.plan, |second| {
            let one = |d: &cues::Deaf| {
                let x = (second - d.at - 0.05) / d.seconds.max(0.1);
                if (0.0..1.0).contains(&x) { 1.0 - x * x } else { 0.0 }
            };
            cues.deaf.iter().map(one).fold(0.0, f32::max)
        });
        low_pass_along(out, &dull, 420.0);
        for deaf in &cues.deaf {
            let ringing = effects::ringing(deaf.seconds.max(0.6));
            out.add_mono(cues::sample_at(deaf.at), &ringing, [0.055, 0.055]);
        }
    }

    /// What the edit itself sounds like: cuts, and time bending.
    fn edits(&self, out: &mut Stereo, rng: &mut Rng) {
        let mut last = -9.0;
        for &cut in &self.story.cuts {
            let big = self.story.sections.iter().any(|s| (s.start - cut).abs() < 0.05);
            if !big && cut - last < 1.2 {
                continue;
            }
            last = cut;
            let (long, bright, gain) = if big { (0.75, 5200.0, 0.26) } else { (0.42, 3000.0, 0.11) };
            let sound = effects::whoosh(long, bright, rng);
            out.add(samples(cut - 0.5 * long), &sound, gain);
        }
        self.bends(out, rng);
    }

    /// Air is sucked in before time slows or stops, and the floor drops as it does.
    fn bends(&self, out: &mut Stereo, rng: &mut Rng) {
        let speeds: Vec<f32> = (0..self.plan.frames()).map(|f| speed(self.plan, f as f32 / FPS as f32)).collect();
        let mut normal = 0;
        for (f, &now) in speeds.iter().enumerate() {
            let at = f as f32 / FPS as f32;
            // A bend counts when time ran before it and stays slow after it.
            let stays = speeds[f..].iter().take(6).all(|s| *s < 0.65);
            if stays && normal >= 12 {
                let stops = now < 0.05;
                let (air, low) = if stops { (0.16, 0.30) } else { (0.10, 0.24) };
                out.add_mono(samples(at - 0.45), &effects::suck(0.45, rng), [air; 2]);
                out.add_mono(samples(at), &effects::sub_drop(if stops { 0.9 } else { 1.2 }, 95.0), [low; 2]);
            }
            normal = if now > 0.7 { normal + 1 } else if stays { 0 } else { normal };
        }
    }
}

fn sample(what: What, score: &Score, rng: &mut Rng) -> Sample {
    let dry = match what {
        What::Shot(gun) => {
            let Shot { dry, tail } = guns::shot(gun, rng);
            return Sample { dry, tail: Some(tail) };
        }
        What::Bolt => guns::bolt(rng),
        What::Step => effects::footstep(rng),
        What::Landing => effects::landing(rng),
        What::Draw => effects::draw(rng),
        What::Bounce => effects::bounce(rng),
        What::Throw => effects::throw(rng),
        What::Flash => effects::flash_bang(rng),
        What::He => effects::he(rng),
        What::SmokePop => effects::smoke_pop(rng),
        What::Ignite => effects::ignite(rng),
        What::Plant => effects::plant(rng),
        What::Beep => effects::beep(),
        What::Defusing => effects::defusing(rng),
        What::Defused => effects::defused(rng),
        What::BombBlast => effects::bomb_blast(rng),
        What::Hit => effects::hit(rng),
        What::Impact => effects::impact(rng),
        What::Flyby => effects::flyby(rng),
        What::Kill(order) => effects::kill(score.kill_note(order), rng),
        What::Tink(order) => effects::tink(score.kill_note(order), rng),
        What::Fallen => effects::fallen(),
    };
    Sample { dry, tail: None }
}

/// Every single effect by name, for listening to and measuring.
pub fn catalogue(seed: u64) -> Vec<(String, Stereo)> {
    let both = |dry: Vec<f32>| Stereo { rate: dsp::RATE, right: dry.clone(), left: dry };
    let rng = &mut Rng(seed);
    let mut out: Vec<(String, Stereo)> = Gun::ALL
        .into_iter()
        .map(|gun| {
            let Shot { dry, tail } = guns::shot(gun, rng);
            let mut all = Stereo::silent(dry.len().max(tail.len()));
            all.add_mono(0, &dry, [1.0; 2]);
            all.add(0, &tail, 1.0);
            (format!("gun-{gun:?}").to_lowercase(), all)
        })
        .collect();
    let mut one = |name: &str, dry: Vec<f32>| out.push((name.to_string(), both(dry)));
    one("bolt", guns::bolt(rng));
    one("footstep", effects::footstep(rng));
    one("landing", effects::landing(rng));
    one("draw", effects::draw(rng));
    one("grenade-bounce", effects::bounce(rng));
    one("grenade-throw", effects::throw(rng));
    one("flash-bang", effects::flash_bang(rng));
    one("he", effects::he(rng));
    one("smoke-pop", effects::smoke_pop(rng));
    one("smoke-hiss", effects::smoke_hiss(6.0, rng));
    one("molotov-ignite", effects::ignite(rng));
    one("molotov-burn", effects::fire(4.0, rng));
    one("ears-ringing", effects::ringing(3.0));
    one("bomb-plant", effects::plant(rng));
    one("bomb-beep", effects::beep());
    one("bomb-defusing", effects::defusing(rng));
    one("bomb-defused", effects::defused(rng));
    one("bomb-blast", effects::bomb_blast(rng));
    one("bullet-hit", effects::hit(rng));
    one("bullet-impact", effects::impact(rng));
    one("bullet-flyby", effects::flyby(rng));
    one("kill", effects::kill(-12.0, rng));
    one("headshot-tink", effects::tink(-12.0, rng));
    one("fallen", effects::fallen());
    one("sub-drop", effects::sub_drop(1.3, 105.0));
    one("boom", effects::boom(rng));
    one("time-stops", effects::suck(0.45, rng));
    out.push(("whoosh".into(), effects::whoosh(0.75, 5200.0, rng)));
    out.push(("riser".into(), effects::riser(3.0, -12.0, rng)));
    debug_assert!(out.iter().all(|(_, s)| s.left.len() as f32 <= 10.0 * SECOND));
    out
}
