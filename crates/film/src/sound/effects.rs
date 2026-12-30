//! Every sound of the match and the edit that isn't a gunshot, each made from
//! noise and tones. Peaks are about 1; the mix decides how loud they play.

use std::f32::consts::{PI, TAU};

use super::dsp::{Biquad, Rng, SECOND, Stereo, Sweep, Wobble, add, fade_in, fade_out, fall, normalize, pitch, ring, samples};
use super::guns::clack;

/// Fills a sound sample by sample from the time since its start.
fn make(seconds: f32, mut at: impl FnMut(f32) -> f32) -> Vec<f32> {
    (0..samples(seconds)).map(|i| at(i as f32 / SECOND)).collect()
}

/// A boot on concrete: heel, sole and grit.
pub fn footstep(rng: &mut Rng) -> Vec<f32> {
    let (heel, roll) = (rng.between(105.0, 150.0), rng.between(0.045, 0.075));
    let mut grit = make(0.2, |t| {
        let spit = rng.white().powi(3) * 1.6 + 0.3 * rng.white();
        spit * (fall(t, 0.008) + 0.55 * fall((t - roll).max(0.0), 0.018) * f32::from(t > roll))
    });
    Biquad::band_pass(rng.between(1700.0, 2600.0), 0.6).run(&mut grit);
    let mut knock = make(0.2, |t| {
        let push = (TAU * heel * t * (1.0 + 0.5 * fall(t, 0.01))).sin() * fall(t, 0.022);
        push + 0.6 * rng.white() * fall(t, 0.006)
    });
    Biquad::low_pass(750.0, 0.8).run(&mut knock);
    let mut out = grit;
    out.iter_mut().zip(knock).for_each(|(g, k)| *g = 0.9 * *g + k);
    finish(out, 0.02)
}

/// Both boots and the gear after a jump.
pub fn landing(rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; samples(0.32)];
    add(&mut out, 0, &footstep(rng), 1.0);
    add(&mut out, samples(0.018), &footstep(rng), 0.8);
    add(&mut out, 0, &make(0.3, |t| (TAU * 72.0 * t).sin() * fall(t, 0.05)), 0.8);
    add(&mut out, samples(0.03), &clack(rng, 1.4), 0.10);
    finish(out, 0.03)
}

/// A weapon pulled out: cloth, then a click.
pub fn draw(rng: &mut Rng) -> Vec<f32> {
    let mut out = make(0.35, |t| rng.white() * (PI * (t / 0.2).min(1.0)).sin().powi(2) * 0.8);
    Biquad::band_pass(1500.0, 0.7).run(&mut out);
    add(&mut out, samples(0.17), &clack(rng, 1.2), 0.7);
    add(&mut out, samples(0.215), &clack(rng, 0.9), 0.45);
    finish(out, 0.03)
}

/// A steel can on the ground.
pub fn bounce(rng: &mut Rng) -> Vec<f32> {
    let k = rng.between(0.92, 1.08);
    let tones = [(910.0, 0.020, 0.7), (1840.0, 0.030, 1.0), (2710.0, 0.022, 0.6), (4230.0, 0.014, 0.5), (6120.0, 0.008, 0.3)]
        .map(|(hz, tau, gain)| (hz * k, tau, gain));
    let mut out = ring(&tones, 0.2, rng);
    let mut knock = make(0.2, |t| rng.white() * fall(t, 0.004) * 1.4 + (TAU * 190.0 * t).sin() * fall(t, 0.015));
    Biquad::low_pass(5000.0, 0.7).run(&mut knock);
    out.iter_mut().zip(knock).for_each(|(o, k)| *o += k);
    finish(out, 0.02)
}

/// The lever flies off and the arm swings.
pub fn throw(rng: &mut Rng) -> Vec<f32> {
    let mut sweep = Sweep::default();
    let mut out = make(0.4, |t| {
        let swing = (PI * (t / 0.3).min(1.0)).sin().powi(3);
        sweep.low_pass(rng.white(), 500.0 + 1800.0 * swing, 0.3) * swing * 1.5
    });
    add(&mut out, 0, &clack(rng, 0.7), 0.5);
    finish(out, 0.05)
}

/// What every explosion is made of: a jump of pressure, fire that dulls, a
/// push, and falling dirt.
fn explosion(rng: &mut Rng, long: f32, deep: f32, bright: f32, dirt: f32) -> Vec<f32> {
    let (mut sweep, mut low) = (Sweep::default(), Sweep::default());
    let mut rough = Wobble::new(rng, 90.0);
    let mut phase = 0.0;
    let mut out = make(long * 5.0, |t| {
        let noise = rng.white() * (1.0 + 0.7 * rough.step());
        let snap = rng.white() * fall(t, 0.004) * 1.5;
        let fire = sweep.low_pass(noise, 180.0 + bright * fall(t, 0.16 * long), 0.1) * (0.7 * fall(t, 0.25 * long) + 0.3 * fall(t, long)) * 3.0;
        let rumble = low.low_pass(noise, 2.6 * deep, 0.3) * fall(t, 0.9 * long) * 4.0;
        phase += TAU * deep * (1.0 + 2.5 * fall(t, 0.03)) / SECOND;
        ((snap + fire + rumble + 1.6 * phase.sin() * fall(t, 0.35 * long)) * 1.6).tanh()
    });
    let mut rain = vec![0.0; out.len()];
    for _ in 0..(dirt * 60.0) as usize {
        let at = rng.between(0.12, 1.0).powf(1.5) * long * 3.5;
        let hz = rng.between(900.0, 5200.0);
        let gain = rng.between(0.02, 0.12) * fall(at, long);
        add(&mut rain, samples(at), &ring(&[(hz, 0.004, 1.0), (hz * 1.63, 0.002, 0.7)], 0.03, rng), gain);
    }
    out.iter_mut().zip(rain).for_each(|(o, r)| *o += r);
    Biquad::high_pass(28.0, 0.707).run(&mut out);
    finish(out, 0.2 * long)
}

pub fn he(rng: &mut Rng) -> Vec<f32> {
    explosion(rng, 0.42, 52.0, 6500.0, 1.0)
}

pub fn bomb_blast(rng: &mut Rng) -> Vec<f32> {
    explosion(rng, 1.1, 36.0, 5000.0, 2.0)
}

/// Shorter and sharper than an HE grenade.
pub fn flash_bang(rng: &mut Rng) -> Vec<f32> {
    let mut out = explosion(rng, 0.13, 88.0, 14_000.0, 0.0);
    let mut snap = make(0.05, |t| rng.white() * fall(t, 0.007));
    Biquad::high_pass(2500.0, 0.7).run(&mut snap);
    add(&mut out, 0, &snap, 0.8);
    finish(out, 0.05)
}

/// The ears after a flash: two close tones that beat against each other.
pub fn ringing(seconds: f32) -> Vec<f32> {
    let mut out = make(seconds, |t| {
        let left = 1.0 - t / seconds;
        let tones = (TAU * 3130.0 * t).sin() + 0.6 * (TAU * 3137.0 * t).sin() + 0.25 * (TAU * 4710.0 * t).sin();
        tones * left * left * (1.0 - fall(t, 0.03))
    });
    normalize(&mut out, 1.0);
    out
}

pub fn smoke_pop(rng: &mut Rng) -> Vec<f32> {
    let mut sweep = Sweep::default();
    let out = make(0.5, |t| {
        let puff = sweep.low_pass(rng.white(), 300.0 + 2600.0 * fall(t, 0.06), 0.0) * fall(t, 0.09) * 2.5;
        puff + (TAU * 105.0 * t).sin() * fall(t, 0.03)
    });
    finish(out, 0.1)
}

/// Gas out of a can: loud for a second, then only a breath.
pub fn smoke_hiss(seconds: f32, rng: &mut Rng) -> Vec<f32> {
    let mut wobble = Wobble::new(rng, 9.0);
    let mut out = make(seconds.min(7.0), |t| rng.white() * (0.8 + 0.2 * wobble.step()) * (0.9 * fall(t, 0.9) + 0.1 * fall(t, 3.0)));
    Biquad::band_pass(4200.0, 0.5).run(&mut out);
    Biquad::high_pass(900.0, 0.7).run(&mut out);
    fade_in(&mut out, 0.05);
    finish(out, 0.8)
}

/// A bottle breaking and the fuel catching.
pub fn ignite(rng: &mut Rng) -> Vec<f32> {
    let mut sweep = Sweep::default();
    let mut out = make(1.1, |t| {
        let whoomp = (1.0 - fall(t, 0.05)) * fall(t, 0.22);
        sweep.low_pass(rng.white(), 160.0 + 1500.0 * whoomp, 0.2) * whoomp * 7.0
    });
    for _ in 0..16 {
        let hz = rng.between(2300.0, 8200.0);
        let at = rng.between(0.0, 1.0).powi(2) * 0.16;
        add(&mut out, samples(at), &ring(&[(hz, 0.02, 1.0), (hz * 1.41, 0.012, 0.6)], 0.12, rng), rng.between(0.1, 0.4));
    }
    finish(out, 0.2)
}

/// Fire on the ground: a low flutter with crackles.
pub fn fire(seconds: f32, rng: &mut Rng) -> Vec<f32> {
    let (mut roar, mut flutter) = (Sweep::default(), Wobble::new(rng, 11.0));
    let mut out = make(seconds, |_| {
        let f = flutter.step();
        roar.low_pass(rng.white(), 380.0 + 230.0 * f, 0.1) * (1.0 + 0.5 * f) * 1.4
    });
    for _ in 0..(seconds * 22.0) as usize {
        let hz = rng.between(1300.0, 6500.0);
        let at = rng.between(0.0, seconds);
        let gain = rng.between(0.1, 1.0).powi(3) * 0.9;
        add(&mut out, samples(at), &ring(&[(hz, 0.0016, 1.0), (hz * 0.47, 0.003, 0.7)], 0.02, rng), gain);
    }
    fade_in(&mut out, 0.1);
    finish(out, 0.4)
}

/// The bomb's beep: two soft tones, not a bare sine.
pub fn beep() -> Vec<f32> {
    let out = make(0.11, |t| {
        let on = (1.0 - fall(t, 0.0015)) * if t < 0.06 { 1.0 } else { fall(t - 0.06, 0.010) };
        ((TAU * 1870.0 * t).sin() + 0.35 * (TAU * 2805.0 * t).sin() + 0.12 * (TAU * 5610.0 * t).sin()) * on
    });
    finish(out, 0.01)
}

/// Keys pressed, then a latch.
pub fn plant(rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; samples(0.9)];
    let key = make(0.05, |t| (TAU * 1240.0 * t).sin() * (1.0 - fall(t, 0.001)) * fall(t, 0.014));
    for i in 0..4 {
        add(&mut out, samples(0.085 * i as f32), &key, 0.45);
        add(&mut out, samples(0.085 * i as f32), &clack(rng, 0.8), 0.3);
    }
    add(&mut out, samples(0.40), &clack(rng, 1.9), 1.0);
    add(&mut out, samples(0.40), &make(0.3, |t| (TAU * 85.0 * t).sin() * fall(t, 0.05)), 0.8);
    finish(out, 0.05)
}

/// Pliers on wires, when a defuse starts.
pub fn defusing(rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; samples(0.7)];
    for (at, size) in [(0.0, 1.1), (0.16, 0.8), (0.21, 0.9), (0.47, 1.2)] {
        add(&mut out, samples(at), &clack(rng, size), rng.between(0.5, 1.0));
    }
    finish(out, 0.05)
}

/// A cut wire and a falling tone: it's over.
pub fn defused(rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; samples(1.2)];
    add(&mut out, 0, &clack(rng, 1.3), 0.9);
    let mut phase = 0.0;
    let down = make(1.0, |t| {
        phase += TAU * (420.0 + 900.0 * fall(t, 0.16)) / SECOND;
        phase.sin() * (1.0 - fall(t, 0.004)) * fall(t, 0.2)
    });
    add(&mut out, samples(0.06), &down, 0.5);
    finish(out, 0.1)
}

/// A bullet that hits somebody: a dull, wet knock.
pub fn hit(rng: &mut Rng) -> Vec<f32> {
    let hz = rng.between(120.0, 165.0);
    let mut sweep = Sweep::default();
    let out = make(0.16, |t| {
        let slap = sweep.low_pass(rng.white(), 500.0 + 3800.0 * fall(t, 0.006), 0.2) * fall(t, 0.016) * 2.4;
        ((slap + (TAU * hz * t * (1.0 + 0.6 * fall(t, 0.012))).sin() * fall(t, 0.026)) * 1.5).tanh()
    });
    finish(out, 0.03)
}

/// A bullet into a wall: a snap, a chip that sings off, and dust.
pub fn impact(rng: &mut Rng) -> Vec<f32> {
    let mut out = make(0.4, |t| rng.white().powi(3) * 2.5 * fall(t, 0.004) + 0.12 * rng.white() * fall(t, 0.06));
    Biquad::band_pass(2900.0, 0.45).run(&mut out);
    if rng.chance(0.3) {
        let (from, to) = (rng.between(2600.0, 3900.0), rng.between(1200.0, 1900.0));
        let mut phase = 0.0;
        let sing = make(0.35, |t| {
            phase += TAU * (to + (from - to) * fall(t, 0.12)) / SECOND;
            phase.sin() * fall(t, 0.07) * (1.0 - fall(t, 0.006))
        });
        add(&mut out, 0, &sing, 0.12);
    }
    finish(out, 0.05)
}

/// A bullet past the ear: a snap, then torn air.
pub fn flyby(rng: &mut Rng) -> Vec<f32> {
    let mut sweep = Sweep::default();
    let mut out = make(0.22, |t| {
        let snap = rng.white() * fall(t, 0.0011) * 2.0;
        snap + sweep.low_pass(rng.white(), 900.0 + 6500.0 * fall(t, 0.035), 0.55) * fall(t, 0.035)
    });
    Biquad::high_pass(700.0, 0.7).run(&mut out);
    finish(out, 0.04)
}

/// The hero's kill: a short low knock under a note of the music's key.
/// `note` is in half tones from A at 440 Hz.
pub fn kill(note: f32, rng: &mut Rng) -> Vec<f32> {
    let hz = pitch(note);
    let mut body = make(0.9, |t| {
        let knock = (TAU * 54.0 * t * (1.0 + 1.2 * fall(t, 0.02))).sin() * fall(t, 0.11);
        let bite = (TAU * hz * t + 2.4 * fall(t, 0.05) * (TAU * 2.0 * hz * t).sin()).sin() * fall(t, 0.13);
        let shine = (TAU * 2.0 * hz * t).sin() * fall(t, 0.22) * 0.25;
        1.0 * knock + (0.42 * bite + shine) * (1.0 - fall(t, 0.0012)) + 0.5 * rng.white() * fall(t, 0.0018)
    });
    body.iter_mut().for_each(|s| *s = (1.3 * *s).tanh());
    finish(body, 0.1)
}

/// A headshot: a small bright glassy bell over the kill, in the same key.
pub fn tink(note: f32, rng: &mut Rng) -> Vec<f32> {
    let hz = pitch(note + 36.0);
    let tones = [(1.0, 0.16, 1.0), (2.76, 0.09, 0.55), (5.40, 0.045, 0.32), (1.004, 0.2, 0.4)].map(|(k, tau, gain)| (hz * k, tau, gain));
    let mut out = ring(&tones, 0.8, rng);
    add(&mut out, 0, &make(0.01, |t| rng.white() * fall(t, 0.0009)), 0.7);
    finish(out, 0.1)
}

/// Someone on the hero's side of the story falls: a soft dark drop.
pub fn fallen() -> Vec<f32> {
    let mut phase = 0.0;
    let out = make(1.6, |t| {
        phase += TAU * (38.0 + 45.0 * fall(t, 0.16)) / SECOND;
        ((phase.sin() * fall(t, 0.42)) * 1.8).tanh() * (1.0 - fall(t, 0.004))
    });
    finish(out, 0.3)
}

/// Air rushing past on a cut; the middle of the sound is the cut itself.
pub fn whoosh(seconds: f32, bright: f32, rng: &mut Rng) -> Stereo {
    let mut out = Stereo::silent(samples(seconds));
    let left_first = rng.chance(0.5);
    let mut rough = Wobble::new(rng, 24.0);
    let noise: Vec<f32> = (0..out.len()).map(|_| rng.white() * (1.0 + 0.3 * rough.step())).collect();
    for (ear, channel) in out.channels().into_iter().enumerate() {
        let mut sweep = Sweep::default();
        let late = if (ear == 0) == left_first { -0.05 } else { 0.05 };
        let own = Rng(ear as u64 + 1);
        let mut own = own;
        for (i, s) in channel.iter_mut().enumerate() {
            let t = i as f32 / noise.len() as f32 - 0.5 - late;
            // Rises slower than it falls, as something passing does.
            let near = if t < 0.0 { (t * 7.5).exp() } else { (-t * 11.0).exp() };
            *s = sweep.low_pass(0.7 * noise[i] + 0.5 * own.white(), 250.0 + bright * near, 0.35) * near;
        }
        Biquad::high_pass(140.0, 0.7).run(channel);
        fade_in(channel, 0.08 * seconds);
        fade_out(channel, 0.15 * seconds);
    }
    level(out)
}

/// Something is coming: air and a tone that climb until the last moment.
pub fn riser(seconds: f32, note: f32, rng: &mut Rng) -> Stereo {
    let mut out = Stereo::silent(samples(seconds));
    for (ear, channel) in out.channels().into_iter().enumerate() {
        let (mut air, mut tone) = (Sweep::default(), Sweep::default());
        let mut phases = [0.0f32; 3];
        for (i, s) in channel.iter_mut().enumerate() {
            let x = i as f32 / samples(seconds) as f32;
            let hz = pitch(note - 12.0 + 12.0 * x * x);
            let mut saws = 0.0;
            for (k, p) in phases.iter_mut().enumerate() {
                let step = hz * (1.0 + 0.006 * (k as f32 - 1.0) * (1.0 + ear as f32)) / SECOND;
                *p = (*p + step).fract();
                saws += super::dsp::saw(*p, step);
            }
            let beat = 0.75 + 0.25 * (TAU * i as f32 / SECOND * (4.0 + 12.0 * x)).sin();
            let wind = air.low_pass(rng.white(), 500.0 + 9000.0 * x * x, 0.4) * 0.5;
            *s = (wind + 0.22 * tone.low_pass(saws, 300.0 + 3200.0 * x * x, 0.2) * beat) * x.powf(2.2);
        }
        Biquad::high_pass(220.0, 0.7).run(channel);
        fade_out(channel, 0.012);
    }
    level(out)
}

/// The floor falls away: a tone that slides down below hearing.
pub fn sub_drop(seconds: f32, from: f32) -> Vec<f32> {
    let mut phase = 0.0;
    let out = make(seconds, |t| {
        let x = t / seconds;
        phase += TAU * (30.0 + (from - 30.0) * (1.0 - x).powi(3)) / SECOND;
        // The added overtones are what a phone can play of it.
        (1.9 * phase.sin() * (1.0 - x).powf(1.4) * (1.0 - fall(t, 0.003))).tanh()
    });
    finish(out, 0.1)
}

/// The film's own hit, for the first frame, the drop and the last word.
pub fn boom(rng: &mut Rng) -> Vec<f32> {
    let mut sweep = Sweep::default();
    let mut phase = 0.0;
    let out = make(2.2, |t| {
        phase += TAU * (41.0 + 85.0 * fall(t, 0.035)) / SECOND;
        let skin = sweep.low_pass(rng.white(), 160.0 + 5200.0 * fall(t, 0.03), 0.1) * (0.8 * fall(t, 0.05) + 0.2 * fall(t, 0.4)) * 2.0;
        (1.7 * (phase.sin() * fall(t, 0.5) + skin)).tanh()
    });
    finish(out, 0.4)
}

/// Time stops: everything is sucked in.
pub fn suck(seconds: f32, rng: &mut Rng) -> Vec<f32> {
    let mut sweep = Sweep::default();
    let mut out = make(seconds, |t| {
        let x = t / seconds;
        sweep.low_pass(rng.white(), 300.0 + 5000.0 * x.powi(3), 0.3) * x.powi(4)
    });
    Biquad::high_pass(200.0, 0.7).run(&mut out);
    finish(out, 0.006)
}

/// The air of an empty street, so silence is never digital.
pub fn air(seconds: f32, rng: &mut Rng) -> Stereo {
    let mut out = Stereo::silent(samples(seconds));
    for channel in out.channels() {
        let (mut low, mut wind) = (Sweep::default(), Wobble::new(rng, 0.35));
        channel.iter_mut().for_each(|s| {
            let w = wind.step();
            *s = low.low_pass(rng.white(), 420.0 + 260.0 * w, 0.0) * (1.0 + 0.5 * w);
        });
        Biquad::high_pass(90.0, 0.7).run(channel);
        fade_in(channel, 0.3);
        fade_out(channel, 0.5);
    }
    level(out)
}

fn finish(mut out: Vec<f32>, fade: f32) -> Vec<f32> {
    normalize(&mut out, 1.0);
    fade_out(&mut out, fade);
    out
}

fn level(mut out: Stereo) -> Stereo {
    let k = 1.0 / out.peak().max(1e-9);
    out.channels().into_iter().flatten().for_each(|s| *s *= k);
    out
}
