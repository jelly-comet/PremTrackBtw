//! Where a sound is heard from: how loud, on which side, how dull, and what
//! the place around it answers.

use std::f32::consts::FRAC_PI_4;

use super::dsp::{Biquad, Rng, SECOND, Stereo, fall, samples};
use crate::plan::Camera;
use crate::world::{V3, cross, dot, length, sub, unit};

/// Within this many units (four metres) a sound is at full level.
const NEAR: f32 = 160.0;

/// How one place sounds from the camera.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Heard {
    pub left: f32,
    pub right: f32,
    /// Air and walls take what is above this.
    pub hertz: f32,
    /// How much of it comes from around instead of straight: 0 near, 1 far.
    pub far: f32,
}

/// Something without a place: in the middle, clear.
pub const HERE: Heard = Heard { left: 1.0, right: 1.0, hertz: 20_000.0, far: 0.0 };

pub fn hear(camera: &Camera, at: V3) -> Heard {
    let to = sub(at, camera.eye);
    let distance = length(to);
    let ahead = unit(sub(camera.target, camera.eye));
    let right = unit(cross(ahead, [0.0, 0.0, 1.0]));
    // Very near sounds sit in the middle, or they'd jump from ear to ear.
    let aside = dot(unit(to), right) * (distance / NEAR).min(1.0);
    let behind = (-dot(unit(to), ahead)).max(0.0);
    let angle = FRAC_PI_4 * (1.0 + 0.8 * aside);
    // Softer than nature's one over distance: a film never loses its story.
    let gain = std::f32::consts::SQRT_2 * (1.0 + (distance - NEAR).max(0.0) / (2.2 * NEAR)).powf(-0.85);
    Heard {
        left: gain * angle.cos(),
        right: gain * angle.sin(),
        hertz: 1100.0 + 17_500.0 * fall(distance, 1500.0) * (1.0 - 0.35 * behind),
        far: 1.0 - fall(distance, 1100.0),
    }
}

/// How a place answers: its first clear echoes, and how long it rings from
/// the lowest band to the highest (seconds to fall by 60 dB).
struct Room {
    echoes: usize,
    first: f32,
    last: f32,
    ring: [f32; 5],
    /// How long the ringing takes to build up.
    swell: f32,
}

const STREET: Room = Room { echoes: 14, first: 0.018, last: 0.19, ring: [1.3, 1.5, 1.2, 0.8, 0.4], swell: 0.05 };
const CLOSE: Room = Room { echoes: 10, first: 0.004, last: 0.045, ring: [0.35, 0.45, 0.42, 0.34, 0.22], swell: 0.004 };
const HALL: Room = Room { echoes: 6, first: 0.02, last: 0.08, ring: [2.2, 2.6, 2.4, 1.8, 1.0], swell: 0.03 };

/// The three answers, ready to be put on sounds.
pub struct Rooms {
    pub street: Stereo,
    pub close: Stereo,
    pub hall: Stereo,
}

impl Rooms {
    pub fn new(rng: &mut Rng) -> Rooms {
        Rooms { street: STREET.answer(rng), close: CLOSE.answer(rng), hall: HALL.answer(rng) }
    }
}

impl Room {
    fn answer(&self, rng: &mut Rng) -> Stereo {
        let long = self.ring.iter().fold(0.0f32, |a, &b| a.max(b));
        let mut out = Stereo::silent(samples(long * 0.9));
        for channel in out.channels() {
            for (band, ring) in self.ring.iter().enumerate() {
                let hz = 160.0 * 3f32.powi(band as i32);
                let mut noise: Vec<f32> = (0..channel.len())
                    .map(|i| {
                        let t = i as f32 / SECOND;
                        rng.white() * fall(t, ring / 6.9) * (1.0 - fall(t, self.swell))
                    })
                    .collect();
                Biquad::band_pass(hz, 0.8).run(&mut noise);
                channel.iter_mut().zip(noise).for_each(|(c, n)| *c += n);
            }
            let ringing = energy(channel).sqrt();
            for echo in 0..self.echoes {
                let x = (echo as f32 + rng.between(0.0, 0.9)) / self.echoes as f32;
                let at = self.first + (self.last - self.first) * x;
                // A wall is not a mirror: every echo is a little smeared.
                let mut smear: Vec<f32> = (0..samples(0.004)).map(|i| rng.white() * fall(i as f32 / SECOND, 0.0007)).collect();
                Biquad::low_pass(6500.0 - 4500.0 * x, 0.7).run(&mut smear);
                let gain = 0.55 * (1.0 - 0.75 * x) * ringing / energy(&smear).sqrt().max(1e-9);
                super::dsp::add(channel, samples(at), &smear, gain * 0.6);
            }
            Biquad::high_pass(110.0, 0.707).run(channel);
            super::dsp::fade_out(channel, 0.1);
            let k = 1.0 / energy(channel).sqrt().max(1e-9);
            channel.iter_mut().for_each(|s| *s *= k);
        }
        out
    }
}

fn energy(sound: &[f32]) -> f32 {
    sound.iter().map(|s| s * s).sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAMERA: Camera = Camera { eye: [0.0; 3], target: [100.0, 0.0, 0.0], roll: 0.0, fov: 60.0 };

    #[test]
    fn sounds_come_from_their_side_and_fade_with_distance() {
        // Looking along +x, +y is to the left.
        let left = hear(&CAMERA, [300.0, 300.0, 0.0]);
        assert!(left.left > 1.5 * left.right);
        let ahead = hear(&CAMERA, [300.0, 0.0, 0.0]);
        assert!((ahead.left - ahead.right).abs() < 1e-4);
        let far = hear(&CAMERA, [2500.0, 0.0, 0.0]);
        assert!(far.left < 0.5 * ahead.left && far.hertz < 0.5 * ahead.hertz && far.far > ahead.far);
        let on_top = hear(&CAMERA, [0.0; 3]);
        assert!(on_top.left.is_finite() && on_top.hertz.is_finite());
    }
}
