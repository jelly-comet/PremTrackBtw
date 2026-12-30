//! An original piece of dark electronic music, written anew for every match:
//! the match's seed picks the key, tempo, melody, chords and drum patterns,
//! and the film's story decides when it holds back and when it lets go.

use std::f32::consts::TAU;

use super::dsp::{Biquad, Rng, SECOND, Stereo, Sweep, add, fade_in, fade_out, fall, normalize, pitch, samples, saw};
use super::effects;
use super::story::Story;
use crate::plan::Part;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mood {
    /// The first seconds: the tune, half hidden.
    Hook,
    /// The best round before its decisive kill.
    Build,
    /// From the decisive kill on: everything.
    Drop,
    /// The mistake: nearly nothing, and uneasy.
    Dark,
    /// After the mistake is paid for: less still.
    After,
    /// Home again.
    Outro,
}

/// A stretch of one mood, that starts on a first beat and holds a whole
/// number of beats.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Span {
    pub mood: Mood,
    pub start: f32,
    /// Seconds of a sixteenth note: four are a beat, sixteen a bar.
    pub step: f32,
    pub steps: usize,
}

impl Span {
    pub fn end(&self) -> f32 {
        self.at(self.steps as f32)
    }

    fn at(&self, step: f32) -> f32 {
        self.start + self.step * step
    }
}

/// The piece on paper.
#[derive(Debug, Clone)]
pub struct Score {
    pub bpm: f32,
    /// The key's low root, in half tones from A at 440 Hz.
    pub root: f32,
    scale: [f32; 7],
    pub spans: Vec<Span>,
    /// The chord of each bar, as steps of the scale.
    chords: [usize; 4],
    /// The tune: `(sixteenth, step of the scale, how hard)` over two bars.
    tune: Vec<(usize, usize, f32)>,
    kicks: &'static [usize],
    lead: Lead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Lead {
    Cowbell,
    Glass,
    Pluck,
}

const MINOR: [f32; 7] = [0.0, 2.0, 3.0, 5.0, 7.0, 8.0, 10.0];
/// Minor with a lowered second: darker.
const PHRYGIAN: [f32; 7] = [0.0, 1.0, 3.0, 5.0, 7.0, 8.0, 10.0];

impl Score {
    pub fn write(story: &Story) -> Score {
        let mut rng = Rng(story.seed ^ 0x006D_7573_6963);
        let wish = rng.between(128.0, 146.0);
        let (bpm, spans) = tempo(story, wish);
        let dark = rng.chance(0.45);
        let chords = if dark {
            rng.pick(&[[0, 0, 1, 0], [0, 1, 0, 6], [0, 5, 1, 1]])
        } else {
            rng.pick(&[[0, 0, 5, 6], [0, 5, 3, 4], [0, 3, 5, 6], [0, 6, 5, 5]])
        };
        Score {
            bpm,
            // From E to A: low enough to feel, high enough to be a note.
            root: -53.0 + (rng.number() % 6) as f32,
            scale: if dark { PHRYGIAN } else { MINOR },
            spans,
            chords,
            tune: tune(&mut rng),
            kicks: rng.pick(&[&[0, 6, 10][..], &[0, 3, 10], &[0, 7, 10, 13], &[0, 3, 6, 11], &[0, 10, 11]]),
            lead: rng.pick(&[Lead::Cowbell, Lead::Cowbell, Lead::Glass, Lead::Pluck]),
        }
    }

    /// A step of the scale, `octave`s above the low root.
    fn note(&self, step: usize, octave: i32) -> f32 {
        self.root + self.scale[step % 7] + 12.0 * (octave + (step / 7) as i32) as f32
    }

    /// The notes kills climb: the key's five open ones and the octave.
    pub fn kill_note(&self, order: u8) -> f32 {
        self.root + 36.0 + [0.0, 3.0, 5.0, 7.0, 10.0, 12.0][usize::from(order.min(5))]
    }

    pub fn mood(&self, second: f32) -> Option<Mood> {
        self.spans.iter().rev().find(|s| s.start <= second).map(|s| s.mood)
    }

    /// How loud the piece is meant to be there, in dB under its loudest: the
    /// build starts as a bed under the match and only the drop is full.
    pub fn level(&self, second: f32) -> f32 {
        let Some(span) = self.spans.iter().rev().find(|s| s.start <= second) else { return -3.0 };
        let x = ((second - span.start) / (span.end() - span.start)).clamp(0.0, 1.0);
        match span.mood {
            Mood::Hook => -2.0,
            Mood::Build => -7.0 + 4.5 * x * x,
            Mood::Drop => -1.2,
            Mood::Dark => -2.5,
            Mood::After => -1.5,
            Mood::Outro => -2.0,
        }
    }

    /// Every beat's film second.
    pub fn beats(&self) -> Vec<f32> {
        self.spans.iter().flat_map(|s| (0..s.steps).step_by(4).map(|i| s.at(i as f32))).collect()
    }
}

/// Finds the tempo that needs the least bending to put every section, the
/// decisive kill and the mistake's moment on a first beat, and as many other
/// kills and cuts as it can near an eighth.
fn tempo(story: &Story, wish: f32) -> (f32, Vec<Span>) {
    let mut marks: Vec<(f32, f32, Mood)> = vec![];
    for section in &story.sections {
        let (before, after) = match section.part {
            Part::Hook => (Mood::Hook, Mood::Hook),
            Part::Best => (Mood::Build, Mood::Drop),
            Part::Mistake => (Mood::Dark, Mood::After),
            Part::Outro => (Mood::Outro, Mood::Outro),
        };
        match section.turn.filter(|t| t - section.start > 0.4 && section.end - t > 0.4) {
            Some(turn) => marks.extend([(section.start, turn, before), (turn, section.end, after)]),
            None => marks.push((section.start, section.end, if section.turn.is_some() { after } else { before })),
        }
    }
    marks.retain(|m| m.1 - m.0 > 0.05);
    let spans = |bpm: f32| -> Vec<Span> {
        let lay = |&(start, end, mood): &(f32, f32, Mood)| {
            let beats = ((end - start) * bpm / 60.0).round().max(1.0);
            Span { mood, start, step: (end - start) / beats / 4.0, steps: beats as usize * 4 }
        };
        marks.iter().map(lay).collect()
    };
    let cost = |bpm: f32| {
        let spans = spans(bpm);
        let bend: f32 = spans.iter().map(|s| (15.0 / bpm / s.step - 1.0).powi(2) * (s.steps as f32).min(48.0) * 60.0).sum();
        let broken_bars = spans.iter().filter(|s| s.steps % 16 != 0).count() as f32 * 0.04;
        let off = |at: f32| {
            let Some(span) = spans.iter().rev().find(|s| s.start <= at) else { return 0.0 };
            let eighths = (at - span.start) / span.step / 2.0;
            (eighths - eighths.round()).abs()
        };
        let kills: f32 = story.kills.iter().map(|k| off(k.at)).sum();
        let cuts: f32 = story.cuts.iter().map(|&c| off(c)).sum();
        bend + broken_bars + 0.10 * kills + 0.04 * cuts + ((bpm - wish) / 30.0).powi(2)
    };
    let best = (0..=120).map(|i| 122.0 + 0.25 * i as f32).min_by(|&a, &b| cost(a).total_cmp(&cost(b))).expect("many tempos");
    (best, spans(best))
}

/// A short phrase said twice, the second time with another ending.
fn tune(rng: &mut Rng) -> Vec<(usize, usize, f32)> {
    let rhythm = rng.pick(&[
        &[0, 3, 6, 8, 11, 14][..],
        &[0, 3, 6, 10, 12],
        &[0, 2, 3, 6, 8, 10, 14],
        &[0, 4, 6, 7, 10, 12, 14],
        &[2, 3, 6, 8, 10, 11, 14],
    ]);
    let mut step = rng.pick(&[0i32, 4, 7]);
    let mut phrase = vec![];
    for &at in rhythm {
        // Strong places get the chord's notes, the others may wander.
        let near = |to: i32| [0, 2, 4, 7, 9].into_iter().min_by_key(|n: &i32| (n - to).abs()).expect("five notes");
        step = if at % 4 == 0 { near(step) } else { (step + rng.pick(&[-2, -1, 1, 1, 2])).clamp(0, 9) };
        phrase.push((at, step as usize, if at % 4 == 0 { 1.0 } else { rng.between(0.6, 0.85) }));
    }
    let mut again = phrase.clone();
    let n = again.len();
    again[n - 2].1 = rng.pick(&[1, 3, 5]);
    again[n - 1].1 = rng.pick(&[0, 4]);
    phrase.into_iter().chain(again.into_iter().map(|(at, step, hard)| (at + 16, step, hard))).collect()
}

/// The band while it plays: what has been recorded so far.
struct Band<'a> {
    score: &'a Score,
    rng: Rng,
    drums: Stereo,
    /// Bass, in the middle; it makes room for the kick.
    low: Vec<f32>,
    tones: Stereo,
    /// What goes to the hall.
    hall: Vec<f32>,
    /// When kicks fall, and how hard.
    kicks: Vec<(f32, f32)>,
    kick: Vec<f32>,
    clap: Stereo,
    hats: [Vec<f32>; 3],
    open_hat: Vec<f32>,
}

/// The recorded piece: itself, and what its hall reverb should be fed.
pub struct Recording {
    pub dry: Stereo,
    pub hall: Vec<f32>,
}

pub fn play(score: &Score, story: &Story, samples_long: usize) -> Recording {
    let mut rng = Rng(story.seed ^ 0x62616E64);
    let mut band = Band {
        score,
        drums: Stereo::silent(samples_long),
        low: vec![0.0; samples_long],
        tones: Stereo::silent(samples_long),
        hall: vec![0.0; samples_long],
        kicks: vec![],
        kick: kick(),
        clap: clap(&mut rng),
        hats: [0.022, 0.028, 0.034].map(|tau| hat(tau, &mut rng)),
        open_hat: hat(0.13, &mut rng),
        rng,
    };
    for (i, span) in score.spans.iter().enumerate() {
        let next = score.spans.get(i + 1).map(|s| s.mood);
        match span.mood {
            Mood::Hook => band.hook(span),
            Mood::Build => band.build(span, next == Some(Mood::Drop)),
            Mood::Drop => band.drop(span),
            Mood::Dark => band.dark(span),
            Mood::After => band.after(span),
            Mood::Outro => band.outro(span),
        }
        // A new mood starts clean: what rang before it fades as it comes.
        if next == Some(Mood::Dark) || next == Some(Mood::After) || next == Some(Mood::Drop) {
            band.hush(span.end(), if next == Some(Mood::Drop) { 1.6 * span.step } else { 0.03 });
        }
    }
    band.mix_down()
}

impl Band<'_> {
    fn hit(&mut self, at: f32, hard: f32) {
        add_both(&mut self.drums, at, &self.kick, 0.74 * hard);
        self.kicks.push((at, hard));
    }

    fn clap(&mut self, at: f32, hard: f32) {
        self.drums.add(samples(at), &self.clap, 0.62 * hard);
        add(&mut self.hall, samples(at), &self.clap.left, 0.10 * hard);
    }

    fn hat(&mut self, at: f32, hard: f32) {
        let which = (self.rng.number() % 3) as usize;
        let side = self.rng.between(-0.25, 0.25);
        let gain = 0.30 * hard * self.rng.between(0.85, 1.1);
        self.drums.add_mono(samples(at), &self.hats[which], [gain * (1.0 - side), gain * (1.0 + side)]);
    }

    /// Bass with a hard edge, so a phone plays its overtones.
    fn bass(&mut self, at: f32, seconds: f32, note: f32, slide_to: Option<f32>, hard: f32) {
        let sound = deep_bass(pitch(note), slide_to.map(pitch), seconds);
        add(&mut self.low, samples(at), &sound, 0.40 * hard);
    }

    /// A short dry bass note, brighter the further `open` (0 to 1).
    fn pulse(&mut self, at: f32, seconds: f32, note: f32, open: f32, hard: f32) {
        let sound = pulse(pitch(note), seconds, open);
        add(&mut self.low, samples(at), &sound, 0.30 * hard);
    }

    /// One note of the tune with its echoes, thrown from side to side.
    fn lead(&mut self, at: f32, step: f32, note: f32, open: f32, hard: f32) {
        let mut sound = match self.score.lead {
            Lead::Cowbell => cowbell(pitch(note)),
            Lead::Glass => glass(pitch(note)),
            Lead::Pluck => pluck(pitch(note), open),
        };
        if open < 0.99 {
            Biquad::low_pass(350.0 * 45f32.powf(open), 0.8).run(&mut sound);
        }
        let gain = 0.40 * hard;
        self.tones.add_mono(samples(at), &sound, [gain, gain]);
        add(&mut self.hall, samples(at), &sound, 0.30 * gain);
        for echo in 1..4 {
            Biquad::low_pass(2600.0, 0.6).run(&mut sound);
            let left = f32::from(echo % 2 == 1);
            let g = gain * 0.42f32.powi(echo);
            self.tones.add_mono(samples(at + 3.0 * step * echo as f32), &sound, [g * (0.3 + 0.7 * left), g * (1.0 - 0.7 * left)]);
        }
    }

    /// A held chord on a step of the scale; `open` as in [`Band::pulse`].
    fn pad(&mut self, at: f32, seconds: f32, notes: &[f32], open: (f32, f32), gain: f32) {
        let sound = pad(notes, seconds, open, &mut self.rng);
        self.tones.add(samples(at), &sound, 1.5 * gain);
        add(&mut self.hall, samples(at), &sound.left, 0.6 * gain);
    }

    fn chord(&self, bar: usize, octave: i32) -> [f32; 3] {
        let base = self.score.chords[bar % 4];
        [0, 2, 4].map(|k| self.score.note(base + k, octave))
    }

    /// One bar of the tune, from step `from` on.
    fn tune_bar(&mut self, span: &Span, bar: usize, octave: i32, open: f32, hard: f32, keep: fn(usize) -> bool) {
        for (at, degree, loud) in self.score.tune.clone() {
            let step = bar * 16 + at % 16;
            if at / 16 == bar % 2 && step < span.steps && keep(at % 16) {
                self.lead(span.at(step as f32), span.step, self.score.note(degree, octave), open, hard * loud);
            }
        }
    }

    fn boom(&mut self, at: f32, gain: f32) {
        let boom = effects::boom(&mut self.rng);
        add_both(&mut self.drums, at, &boom, gain);
        add(&mut self.hall, samples(at), &boom, 0.35 * gain);
        self.kicks.push((at, 1.0));
    }

    /// Air and tone that climb up to `to`.
    fn rise(&mut self, to: f32, seconds: f32, gain: f32) {
        let seconds = seconds.min(to);
        let sound = effects::riser(seconds, self.score.root + 36.0, &mut self.rng);
        self.tones.add(samples(to - seconds), &sound, gain);
        add(&mut self.hall, samples(to - seconds), &sound.left, 0.3 * gain);
    }

    fn hook(&mut self, span: &Span) {
        self.boom(span.start, 0.62);
        self.pad(span.start, span.end() - span.start, &self.chord(0, 2), (0.15, 0.5), 0.20);
        for bar in 0..span.steps.div_ceil(16) {
            self.tune_bar(span, bar, 3, 0.55 + 0.2 * bar as f32, 0.85, |_| true);
        }
        for step in (0..span.steps).step_by(4) {
            let at = span.at(step as f32);
            self.hat(at, 0.7);
            if step > 0 {
                self.hit(at, 0.55);
            }
            self.pulse(at + 2.0 * span.step, 1.6 * span.step, self.score.note(0, 1), 0.3, 0.8);
        }
        self.rise(span.end(), 0.7 * (span.end() - span.start), 0.26);
    }

    /// Grows from a pulse to a full roll; `to_drop` when a drop follows.
    fn build(&mut self, span: &Span, to_drop: bool) {
        let quiet_from = if to_drop && span.steps > 12 { span.steps - 2 } else { span.steps };
        let bars = span.steps.div_ceil(16);
        // A long climb takes one breath on the way: a bar without its drums.
        let breath = if bars >= 7 { bars / 2 } else { bars };
        for step in 0..quiet_from {
            let x = step as f32 / span.steps as f32;
            let (bar, beat) = (step / 16, step % 16);
            let at = span.at(step as f32);
            let left = span.steps - step;
            if bar == breath && beat > 0 {
                continue;
            }
            let root = self.score.note(self.score.chords[bar % 4], 1);
            if beat % 2 == 0 || x > 0.6 {
                let hard = if beat % 4 == 2 { 1.0 } else { 0.72 };
                self.pulse(at, 0.9 * span.step, root, 0.15 + 0.75 * x, hard * (0.6 + 0.4 * x));
            }
            if beat % 8 == 0 && x < 0.6 || beat % 4 == 0 && x >= 0.6 {
                self.hit(at, 0.62 + 0.3 * x);
            }
            if x > 0.25 && beat % 4 == 2 {
                self.hat(at, 0.5 + 0.5 * x);
            }
            if x > 0.55 && beat % 2 == 1 {
                self.hat(at, 0.32);
            }
            if x > 0.4 && beat == 8 && left > 16 {
                self.clap(at, 0.55 + 0.3 * x);
            }
            // The last bar rolls, twice as fast in its second half.
            if to_drop && left <= 16 && (beat % 2 == 0 || left <= 8) {
                self.clap(at, 0.25 + 0.55 * (1.0 - left as f32 / 16.0));
            }
        }
        for bar in 0..bars {
            let x = bar as f32 / bars as f32;
            let from = span.at(bar as f32 * 16.0);
            let long = (16.0 * span.step).min(span.end() - from);
            self.pad(from, long + 0.1, &self.chord(bar, 2), (0.1 + 0.35 * x, 0.2 + 0.45 * x), 0.17);
            if bar >= 1 {
                self.tune_bar(span, bar, 3, 0.25 + 0.5 * x, 0.55 + 0.25 * x, if x < 0.5 { |at| at % 8 < 4 } else { |_| true });
            }
        }
        let long = (span.end() - span.start).min(if to_drop { 16.0 * span.step * 2.0 } else { 1.5 });
        self.rise(span.end(), long, if to_drop { 0.42 } else { 0.2 });
    }

    fn drop(&mut self, span: &Span) {
        self.boom(span.start, 0.75);
        let sub = effects::sub_drop(1.3, 105.0);
        add(&mut self.low, samples(span.start), &sub, 0.35);
        let kicks = self.score.kicks;
        for step in 0..span.steps {
            let (bar, beat) = (step / 16, step % 16);
            let at = span.at(step as f32);
            if kicks.contains(&beat) && step > 0 {
                self.hit(at, 1.0);
            }
            if beat == 8 {
                self.clap(at, 1.0);
            }
            if beat % 2 == 0 {
                self.hat(at, if beat % 4 == 0 { 1.0 } else { 0.7 });
            }
            // Rolls at the end of every other bar.
            if bar % 2 == 1 && beat >= 13 {
                self.hat(at, 0.75);
                self.hat(at + 0.5 * span.step, 0.55);
            }
            if beat == 14 && bar % 2 == 0 {
                add_both(&mut self.drums, at, &self.open_hat.clone(), 0.2);
            }
        }
        // The bass sings with the kick, and slides up into the next bar.
        for bar in 0..span.steps.div_ceil(16) {
            let root = self.score.note(self.score.chords[bar % 4], 1);
            for (i, &beat) in kicks.iter().enumerate() {
                let step = bar * 16 + beat;
                if step >= span.steps {
                    break;
                }
                let next = kicks.get(i + 1).copied().unwrap_or(16);
                let long = ((next - beat).min(span.steps - step)) as f32 * span.step * 0.96;
                let slide = (i + 1 == kicks.len() && bar % 2 == 1).then_some(root + 12.0);
                self.bass(span.at(step as f32), long, root, slide, 1.0);
            }
            let from = span.at(bar as f32 * 16.0);
            let long = (16.0 * span.step).min(span.end() - from);
            self.pad(from, long + 0.05, &self.chord(bar, 2), (0.6, 0.5), 0.20);
            self.tune_bar(span, bar, 3, 1.0, 1.0, |_| true);
            if bar >= 2 {
                self.tune_bar(span, bar, 4, 0.8, 0.35, |at| at % 4 == 0);
            }
        }
    }

    /// A held low fifth with a wrong note in it, a heartbeat and a clock.
    fn dark(&mut self, span: &Span) {
        let sub = effects::sub_drop(1.8, 80.0);
        add(&mut self.low, samples(span.start), &sub, 0.42);
        let root = self.score.note(0, 1);
        let uneasy = [root, root + 7.0, root + 13.0, root + 24.0];
        self.pad(span.start, span.end() - span.start + 0.2, &uneasy, (0.12, 0.34), 0.25);
        for step in 0..span.steps {
            let (bar, beat) = (step / 16, step % 16);
            let at = span.at(step as f32);
            if beat == 0 || beat == 3 {
                self.hit(at, if beat == 0 { 0.42 } else { 0.27 });
            }
            if beat % 8 == 4 {
                self.hat(at, 0.34);
            }
            if beat == 0 && step + 4 < span.steps {
                let degree = [0, 5, 1, 4][bar % 4];
                self.key(at, self.score.note(degree, 3), 0.8);
                self.key(at + 6.0 * span.step, self.score.note(degree + 2, 3), 0.45);
            }
        }
        self.rise(span.end(), (span.end() - span.start).min(2.4), 0.16);
    }

    /// The floor is gone: one low note and a few keys that fall.
    fn after(&mut self, span: &Span) {
        let root = self.score.note(0, 1);
        self.pad(span.start, span.end() - span.start + 0.1, &[root, root + 7.0, root + 12.0], (0.22, 0.08), 0.24);
        for (i, step) in (4..span.steps.saturating_sub(4)).step_by(12).enumerate() {
            self.key(span.at(step as f32), self.score.note([4, 3, 1, 0][i % 4], 3), 0.6);
        }
        for step in (0..span.steps).step_by(16).skip(1) {
            self.hit(span.at(step as f32), 0.35);
        }
    }

    /// The tune at half its speed over warm chords, and a last note.
    fn outro(&mut self, span: &Span) {
        self.boom(span.start, 0.42);
        // The last note needs room to ring.
        let rest = if span.steps >= 16 { 8 } else { 4 };
        let last = span.steps - rest.min(span.steps);
        let home = [0, 5, 6, 0];
        for step in 0..last {
            let (bar, beat) = (step / 16, step % 16);
            let at = span.at(step as f32);
            if beat == 0 && step > 0 || beat == 10 {
                self.hit(at, 0.7);
            }
            if beat == 8 {
                self.clap(at, 0.6);
            }
            if beat % 4 == 2 {
                self.hat(at, 0.6);
            }
            if beat == 0 {
                let long = ((last - step).min(16)) as f32 * span.step;
                let base = home[bar % 4];
                self.pad(at, long + 0.2, &[0, 2, 4, 7].map(|k| self.score.note(base + k, 2)), (0.4, 0.55), 0.20);
                self.bass(at, long * 0.9, self.score.note(base, 1), None, 0.7);
            }
        }
        for bar in 0..last.div_ceil(16) {
            let short = Span { steps: last, ..*span };
            self.tune_bar(&short, bar, 3, 0.7, 0.7, |at| at % 4 == 0 || at == 14);
        }
        let end = span.at(last as f32);
        self.boom(end, 0.6);
        let long = (span.end() - end).max(0.3);
        self.pad(end, long, &[0, 4, 7, 9].map(|k| self.score.note(k, 2)), (0.6, 0.15), 0.26);
        self.lead(end, span.step, self.score.note(7, 3), 0.9, 1.0);
        self.key(end, self.score.note(0, 3), 1.0);
    }

    fn key(&mut self, at: f32, note: f32, hard: f32) {
        let sound = felt_key(pitch(note), &mut self.rng);
        let gain = 0.42 * hard;
        self.tones.add_mono(samples(at), &sound, [gain * 1.1, gain * 0.9]);
        add(&mut self.hall, samples(at), &sound, 0.7 * gain);
    }

    /// Silences the instruments from `seconds` before `at` on.
    fn hush(&mut self, at: f32, seconds: f32) {
        let (from, to) = (samples(at - seconds), samples(at));
        let soft = samples(0.018).min(to - from).max(1);
        for channel in self.tones.channels().into_iter().chain(self.drums.channels()).chain([&mut self.low]) {
            for (i, s) in channel.iter_mut().enumerate().skip(from) {
                *s *= 1.0 - ((i - from) as f32 / soft as f32).min(1.0);
            }
        }
    }

    /// Bass and chords make room for every kick, then all is glued together.
    fn mix_down(mut self) -> Recording {
        let mut room = vec![1.0f32; self.low.len()];
        for &(at, hard) in &self.kicks {
            for (i, r) in room.iter_mut().skip(samples(at)).take(samples(0.45)).enumerate() {
                *r = r.min(1.0 - 0.72 * hard.min(1.0) * fall(i as f32 / SECOND, 0.10));
            }
        }
        let mut dry = self.drums;
        for (channel, tones) in dry.channels().into_iter().zip(self.tones.channels()) {
            Biquad::high_pass(130.0, 0.6).run(tones);
            for (i, s) in channel.iter_mut().enumerate() {
                let sum = *s + self.low[i] * room[i] + tones[i] * (0.45 + 0.55 * room[i]);
                *s = (1.15 * sum).tanh();
            }
            Biquad::high_pass(28.0, 0.707).run(channel);
        }
        Recording { dry, hall: self.hall }
    }
}

fn add_both(into: &mut Stereo, at: f32, sound: &[f32], gain: f32) {
    into.add_mono(samples(at), sound, [gain, gain]);
}

fn kick() -> Vec<f32> {
    let mut phase = 0.0;
    let mut out: Vec<f32> = (0..samples(0.42))
        .map(|i| {
            let t = i as f32 / SECOND;
            phase += TAU * (46.0 + 120.0 * fall(t, 0.026) + 700.0 * fall(t, 0.0035)) / SECOND;
            (2.1 * phase.sin() * fall(t, 0.15)).tanh() * (1.0 - fall(t, 0.0004))
        })
        .collect();
    normalize(&mut out, 1.0);
    fade_out(&mut out, 0.06);
    out
}

/// A few hands not quite together, over a snare's body.
fn clap(rng: &mut Rng) -> Stereo {
    let mut out = Stereo::silent(samples(0.34));
    for channel in out.channels() {
        let hands = [0.0, rng.between(0.008, 0.012), rng.between(0.018, 0.024)];
        for (i, s) in channel.iter_mut().enumerate() {
            let t = i as f32 / SECOND;
            let bursts: f32 = hands.iter().filter(|h| t >= **h).map(|h| fall(t - h, 0.0045)).sum();
            *s = rng.white() * (0.8 * bursts + 0.5 * fall(t, 0.065));
        }
        Biquad::high_pass(850.0, 0.7).run(channel);
        Biquad::bell(1500.0, 1.0, 5.0).run(channel);
        Biquad::low_pass(11_000.0, 0.7).run(channel);
        for (i, s) in channel.iter_mut().enumerate() {
            let t = i as f32 / SECOND;
            *s = (1.5 * (*s + 0.9 * (TAU * 196.0 * t * (1.0 + 0.35 * fall(t, 0.012))).sin() * fall(t, 0.045))).tanh();
        }
        normalize(channel, 1.0);
        fade_out(channel, 0.05);
    }
    out
}

/// Six square waves that share no key, and noise: metal.
fn hat(tau: f32, rng: &mut Rng) -> Vec<f32> {
    let tones = [2053.0, 3041.0, 3697.0, 5227.0, 5407.0, 8009.0].map(|hz: f32| hz * rng.between(0.98, 1.02));
    let mut out: Vec<f32> = (0..samples(7.0 * tau))
        .map(|i| {
            let t = i as f32 / SECOND;
            let metal: f32 = tones.iter().map(|hz| (TAU * hz * t).sin().signum()).sum::<f32>() / 6.0;
            (0.6 * metal + 0.7 * rng.white()) * fall(t, tau) * (1.0 - fall(t, 0.0002))
        })
        .collect();
    Biquad::high_pass(7200.0, 0.8).run(&mut out);
    Biquad::high_pass(5000.0, 0.7).run(&mut out);
    normalize(&mut out, 1.0);
    fade_out(&mut out, 0.01);
    out
}

fn deep_bass(hz: f32, slide_to: Option<f32>, seconds: f32) -> Vec<f32> {
    let mut phase = 0.0;
    let mut out: Vec<f32> = (0..samples(seconds))
        .map(|i| {
            let t = i as f32 / SECOND;
            let x = ((t / seconds - 0.55) / 0.3).clamp(0.0, 1.0);
            let now = slide_to.map_or(hz, |to| hz * (to / hz).powf(x * x * (3.0 - 2.0 * x)));
            phase += TAU * now * (1.0 + 0.5 * fall(t, 0.012)) / SECOND;
            let wave = phase.sin() + 0.30 * (2.0 * phase).sin() + 0.12 * (5.0 * phase).sin() * fall(t, 0.25);
            (2.6 * wave * fall(t, 0.9)).tanh() * (1.0 - fall(t, 0.002))
        })
        .collect();
    Biquad::low_pass(2600.0, 0.6).run(&mut out);
    fade_out(&mut out, 0.02);
    out
}

fn pulse(hz: f32, seconds: f32, open: f32) -> Vec<f32> {
    let mut sweep = Sweep::default();
    let mut phases = [0.0f32, 0.4];
    let mut out: Vec<f32> = (0..samples(seconds))
        .map(|i| {
            let t = i as f32 / SECOND;
            let mut sum = 0.0;
            for (p, k) in phases.iter_mut().zip([0.997, 1.004]) {
                let step = hz * k / SECOND;
                *p = (*p + step).fract();
                sum += saw(*p, step);
            }
            let cutoff = 130.0 + 2600.0 * open * open * (0.25 + 0.75 * fall(t, 0.05)) + 260.0 * fall(t, 0.03);
            (1.3 * sweep.low_pass(sum, cutoff, 0.45)).tanh() * (1.0 - fall(t, 0.002))
        })
        .collect();
    fade_out(&mut out, 0.02);
    out
}

/// Two square waves a little more than a fifth apart: the old drum
/// machine's bell.
fn cowbell(hz: f32) -> Vec<f32> {
    let mut phases = [0.0f32; 2];
    let mut out: Vec<f32> = (0..samples(0.55))
        .map(|i| {
            let t = i as f32 / SECOND;
            let mut sum = 0.0;
            for (p, k) in phases.iter_mut().zip([1.0, 1.4825]) {
                let step = hz * k / SECOND;
                *p = (*p + step).fract();
                // A square is two saws half a wave apart.
                sum += 0.5 * (saw(*p, step) - saw((*p + 0.5).fract(), step)) * if k > 1.0 { 0.55 } else { 1.0 };
            }
            sum * (0.6 * fall(t, 0.018) + 0.4 * fall(t, 0.13)) * (1.0 - fall(t, 0.0006))
        })
        .collect();
    Biquad::band_pass(hz * 1.9, 0.6).run(&mut out);
    finish(out)
}

fn glass(hz: f32) -> Vec<f32> {
    let out = (0..samples(1.0))
        .map(|i| {
            let t = i as f32 / SECOND;
            let bend = 1.6 * fall(t, 0.12) * (TAU * 3.007 * hz * t).sin();
            ((TAU * hz * t + bend).sin() + 0.3 * (TAU * 2.0 * hz * t).sin() * fall(t, 0.1)) * fall(t, 0.24) * (1.0 - fall(t, 0.001))
        })
        .collect();
    finish(out)
}

fn pluck(hz: f32, open: f32) -> Vec<f32> {
    let mut sweep = Sweep::default();
    let mut phases = [0.0f32, 0.3, 0.7];
    let out = (0..samples(0.6))
        .map(|i| {
            let t = i as f32 / SECOND;
            let mut sum = 0.0;
            for (p, k) in phases.iter_mut().zip([0.995, 1.0, 1.006]) {
                let step = hz * k / SECOND;
                *p = (*p + step).fract();
                sum += saw(*p, step);
            }
            sweep.low_pass(sum, hz + 6000.0 * open * fall(t, 0.055), 0.4) * fall(t, 0.16) * (1.0 - fall(t, 0.001))
        })
        .collect();
    finish(out)
}

/// A muffled piano: overtones a little sharp, the high ones gone first.
fn felt_key(hz: f32, rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; samples(2.4)];
    for n in 1..8 {
        let k = n as f32;
        let tone = hz * k * (1.0 + 0.0004 * k * k);
        let phase = rng.between(0.0, TAU);
        for (i, s) in out.iter_mut().enumerate() {
            let t = i as f32 / SECOND;
            *s += (TAU * tone * t + phase).sin() * fall(t, 0.75 / k.powf(0.8)) * k.powf(-1.7) * (1.0 - fall(t, 0.004));
        }
    }
    fade_out(&mut out, 0.3);
    finish(out)
}

/// A soft chord of many slightly mistuned saws, its brightness moving from
/// `open.0` to `open.1`.
fn pad(notes: &[f32], seconds: f32, open: (f32, f32), rng: &mut Rng) -> Stereo {
    let mut out = Stereo::silent(samples(seconds));
    for channel in out.channels() {
        let mut voices: Vec<(f32, f32)> = notes
            .iter()
            .flat_map(|n| [-0.09, 0.0, 0.10].map(|off| n + off))
            .map(|n| (pitch(n + rng.between(-0.03, 0.03)) / SECOND, rng.between(0.0, 1.0)))
            .collect();
        let mut sweep = [Sweep::default(); 2];
        let n = channel.len() as f32;
        for (i, s) in channel.iter_mut().enumerate() {
            let x = i as f32 / n;
            let mut sum = 0.0;
            for (step, phase) in &mut voices {
                *phase += *step;
                if *phase >= 1.0 {
                    *phase -= 1.0;
                }
                sum += saw(*phase, *step);
            }
            let hz = 260.0 * 26f32.powf(open.0 + (open.1 - open.0) * x);
            let once = sweep[0].low_pass(sum, hz, 0.15);
            *s = sweep[1].low_pass(once, 1.5 * hz, 0.0) / notes.len() as f32;
        }
        fade_in(channel, 0.05);
        fade_out(channel, 0.12);
    }
    out
}

fn finish(mut out: Vec<f32>) -> Vec<f32> {
    normalize(&mut out, 1.0);
    fade_out(&mut out, 0.05);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::story::{Kill, Section};

    fn story(seed: u64) -> Story {
        let section = |part, start, end, turn| Section { part, start, end, turn };
        Story {
            seed,
            seconds: 58.3,
            sections: vec![
                section(Part::Hook, 0.0, 3.1, None),
                section(Part::Best, 3.1, 30.7, Some(24.23)),
                section(Part::Mistake, 30.7, 50.0, Some(44.4)),
                section(Part::Outro, 50.0, 58.3, None),
            ],
            kills: [9.4, 15.0, 24.23].map(|at| Kill { at, headshot: false, order: 0, decisive: at > 20.0 }).to_vec(),
            deaths: vec![44.4],
            cuts: vec![3.1, 30.7, 50.0],
        }
    }

    #[test]
    fn sections_and_the_decisive_kill_fall_on_a_first_beat() {
        for seed in 0..30 {
            let score = Score::write(&story(seed));
            for want in [0.0, 3.1, 24.23, 30.7, 44.4, 50.0] {
                assert!(score.spans.iter().any(|s| (s.start - want).abs() < 1e-3), "nothing starts at {want}");
            }
            // The tempo hardly bends to get there.
            for span in &score.spans {
                let bend = 15.0 / score.bpm / span.step;
                assert!((bend - 1.0).abs() < 0.09, "{span:?} bends {bend}");
            }
        }
    }

    #[test]
    fn matches_get_different_music() {
        let all: Vec<Score> = (0..12).map(|seed| Score::write(&story(seed))).collect();
        assert!(all.windows(2).all(|p| p[0].tune != p[1].tune || p[0].root != p[1].root));
    }
}
