//! Gunshots, built the way a real one is: a pressure wave under a millisecond
//! long and its bounces off the ground, burning gas (noise that dulls as it
//! dies), the push in the chest, the gun's own metal, and the street's answer.

use std::f32::consts::TAU;

use super::dsp::{Biquad, Rng, SECOND, Stereo, Sweep, Wobble, add, fade_out, fall, normalize, ring, samples};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gun {
    Rifle,
    /// A rifle with a deeper bark: the AK-47 and its like.
    HeavyRifle,
    Sniper,
    LightSniper,
    Pistol,
    HeavyPistol,
    Smg,
    MachineGun,
    Shotgun,
    Suppressed,
    SuppressedPistol,
    Zap,
}

impl Gun {
    pub const ALL: [Gun; 12] = [
        Gun::Rifle,
        Gun::HeavyRifle,
        Gun::Sniper,
        Gun::LightSniper,
        Gun::Pistol,
        Gun::HeavyPistol,
        Gun::Smg,
        Gun::MachineGun,
        Gun::Shotgun,
        Gun::Suppressed,
        Gun::SuppressedPistol,
        Gun::Zap,
    ];

    /// From a weapon's name as the demo ("ak47", "weapon_ak47") or the game
    /// ("AK-47") writes it. None for what doesn't shoot.
    pub fn of(weapon: &str) -> Option<Gun> {
        let name: String = weapon.chars().filter(|c| c.is_ascii_alphanumeric()).collect::<String>().to_lowercase();
        Some(match name.strip_prefix("weapon").unwrap_or(&name) {
            "ak47" | "galilar" | "sg556" | "sg553" => Gun::HeavyRifle,
            "m4a1" | "m4a4" | "famas" | "aug" => Gun::Rifle,
            "m4a1silencer" | "m4a1s" | "mp5sd" => Gun::Suppressed,
            "uspsilencer" | "usps" => Gun::SuppressedPistol,
            // The silencer taken off.
            "m4a1silenceroff" => Gun::Rifle,
            "uspsilenceroff" => Gun::Pistol,
            "awp" => Gun::Sniper,
            "ssg08" | "g3sg1" | "scar20" => Gun::LightSniper,
            "deagle" | "deserteagle" | "revolver" | "r8revolver" => Gun::HeavyPistol,
            "glock" | "glock18" | "hkp2000" | "p2000" | "p250" | "elite" | "dualberettas" | "fiveseven" | "tec9" | "cz75a"
            | "cz75auto" => Gun::Pistol,
            "mp9" | "mac10" | "mp7" | "ump45" | "p90" | "bizon" | "ppbizon" => Gun::Smg,
            "m249" | "negev" => Gun::MachineGun,
            "nova" | "xm1014" | "mag7" | "sawedoff" => Gun::Shotgun,
            "taser" | "zeusx27" | "zeus" => Gun::Zap,
            _ => return None,
        })
    }

    fn voice(self) -> Voice {
        let rifle = Voice {
            wave_ms: 0.42,
            crack: 0.75,
            crack_tau: 0.0075,
            open: 9500.0,
            shut: 1500.0,
            body: [210.0, 430.0, 860.0, 1700.0],
            body_tau: 0.042,
            thump: 0.8,
            thump_hz: 74.0,
            thump_tau: 0.055,
            metal: 0.05,
            metal_at: 0.038,
            tail: 0.26,
            tail_tau: 0.30,
            drive: 3.2,
            loud: 0.86,
        };
        match self {
            Gun::Rifle => rifle,
            Gun::HeavyRifle => Voice {
                wave_ms: 0.55,
                open: 8200.0,
                body: [165.0, 345.0, 690.0, 1350.0],
                body_tau: 0.050,
                thump: 0.95,
                thump_hz: 66.0,
                thump_tau: 0.065,
                loud: 0.92,
                ..rifle
            },
            Gun::Sniper => Voice {
                wave_ms: 0.85,
                crack: 0.9,
                crack_tau: 0.011,
                open: 10_500.0,
                shut: 950.0,
                body: [105.0, 230.0, 520.0, 1250.0],
                body_tau: 0.095,
                thump: 1.2,
                thump_hz: 47.0,
                thump_tau: 0.13,
                metal: 0.02,
                tail: 0.36,
                tail_tau: 0.55,
                drive: 4.2,
                loud: 1.0,
                ..rifle
            },
            Gun::LightSniper => Voice { wave_ms: 0.6, body_tau: 0.062, thump_hz: 60.0, tail: 0.3, tail_tau: 0.42, loud: 0.92, ..rifle },
            Gun::Pistol => Voice {
                wave_ms: 0.36,
                crack: 0.55,
                crack_tau: 0.006,
                open: 7500.0,
                shut: 1800.0,
                body: [290.0, 610.0, 1150.0, 2300.0],
                body_tau: 0.027,
                thump: 0.55,
                thump_hz: 96.0,
                thump_tau: 0.034,
                metal: 0.07,
                metal_at: 0.030,
                tail: 0.17,
                tail_tau: 0.20,
                drive: 2.6,
                loud: 0.7,
            },
            Gun::HeavyPistol => Voice {
                wave_ms: 0.62,
                open: 8800.0,
                body: [180.0, 390.0, 800.0, 1650.0],
                body_tau: 0.055,
                thump: 1.0,
                thump_hz: 68.0,
                thump_tau: 0.07,
                metal: 0.06,
                metal_at: 0.045,
                drive: 3.6,
                ..rifle
            },
            Gun::Smg => Voice {
                wave_ms: 0.32,
                crack: 0.5,
                crack_tau: 0.005,
                open: 7000.0,
                shut: 1700.0,
                body: [260.0, 540.0, 1020.0, 2100.0],
                body_tau: 0.024,
                thump: 0.6,
                thump_hz: 88.0,
                thump_tau: 0.034,
                metal: 0.09,
                metal_at: 0.026,
                tail: 0.15,
                tail_tau: 0.19,
                drive: 2.6,
                loud: 0.66,
            },
            Gun::MachineGun => Voice { body: [150.0, 330.0, 700.0, 1400.0], thump: 1.0, thump_hz: 64.0, metal: 0.1, loud: 0.9, ..rifle },
            Gun::Shotgun => Voice {
                wave_ms: 1.0,
                crack: 0.6,
                crack_tau: 0.012,
                open: 6500.0,
                shut: 900.0,
                body: [120.0, 260.0, 540.0, 1050.0],
                body_tau: 0.075,
                thump: 1.15,
                thump_hz: 54.0,
                thump_tau: 0.09,
                tail: 0.3,
                tail_tau: 0.38,
                drive: 4.0,
                loud: 0.95,
                ..rifle
            },
            // A can swallows the pressure wave: what's left is a dull cough,
            // the hiss of gas and the gun's moving parts.
            Gun::Suppressed => Voice {
                wave_ms: 1.5,
                crack: 0.13,
                crack_tau: 0.009,
                open: 3300.0,
                shut: 900.0,
                body: [190.0, 420.0, 930.0, 2500.0],
                body_tau: 0.030,
                thump: 0.6,
                thump_hz: 88.0,
                thump_tau: 0.04,
                metal: 0.2,
                metal_at: 0.030,
                tail: 0.07,
                tail_tau: 0.16,
                drive: 1.6,
                loud: 0.5,
            },
            Gun::SuppressedPistol => Voice {
                wave_ms: 1.2,
                crack: 0.10,
                crack_tau: 0.007,
                open: 3600.0,
                shut: 1100.0,
                body: [250.0, 560.0, 1200.0, 2900.0],
                body_tau: 0.021,
                thump: 0.5,
                thump_hz: 110.0,
                thump_tau: 0.026,
                metal: 0.25,
                metal_at: 0.027,
                tail: 0.05,
                tail_tau: 0.12,
                drive: 1.5,
                loud: 0.42,
            },
            Gun::Zap => Voice { crack: 0.9, crack_tau: 0.05, thump: 0.3, body_tau: 0.02, tail: 0.1, loud: 0.6, ..rifle },
        }
    }
}

/// How a gun sounds, one part at a time. Taus are the seconds a part takes to
/// fall to a third.
#[derive(Clone, Copy)]
struct Voice {
    /// How long the pressure wave pushes before it pulls.
    wave_ms: f32,
    crack: f32,
    crack_tau: f32,
    /// The burning gas is this bright at first, and dulls to `shut`.
    open: f32,
    shut: f32,
    body: [f32; 4],
    body_tau: f32,
    thump: f32,
    thump_hz: f32,
    thump_tau: f32,
    /// The bolt or slide: how loud, and how long after the shot.
    metal: f32,
    metal_at: f32,
    tail: f32,
    tail_tau: f32,
    drive: f32,
    loud: f32,
}

/// One shot: what comes from the gun, and what comes back from around it.
pub struct Shot {
    pub dry: Vec<f32>,
    pub tail: Stereo,
}

pub fn shot(gun: Gun, rng: &mut Rng) -> Shot {
    // No two shots are the same.
    let mut v = gun.voice();
    v.body = v.body.map(|hz| hz * rng.between(0.95, 1.05));
    v.thump_hz *= rng.between(0.97, 1.03);
    v.crack *= rng.between(0.85, 1.15);

    let long = samples(0.08 + 7.0 * v.body_tau.max(v.thump_tau));
    let mut dry = vec![0.0; long];
    add(&mut dry, 0, &blast(&v, rng), 1.0);
    add(&mut dry, 0, &crack(&v, rng), v.crack);
    add(&mut dry, 0, &gas(&v, long, rng), 1.0);
    add(&mut dry, 0, &thump(&v, long, rng), 0.42 * v.thump);
    // A microphone near a gun overloads: this glues the parts into one bang.
    dry.iter_mut().for_each(|s| *s = (*s * v.drive).tanh());
    Biquad::high_pass(32.0, 0.707).run(&mut dry);
    Biquad::high_shelf(8000.0, -4.0).run(&mut dry);
    let tail = tail(&v, &dry, rng);
    add(&mut dry, samples(v.metal_at), &action(rng), v.metal);
    if gun == Gun::Zap {
        add(&mut dry, 0, &sparks(rng), 0.7);
    }
    normalize(&mut dry, v.loud);
    fade_out(&mut dry, 0.03);
    Shot { dry, tail }
}

/// The pressure wave (it jumps, falls through zero, and pulls back) and its
/// bounces off the ground and the shooter, each a little later and duller.
fn blast(v: &Voice, rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; samples(0.03)];
    let (mut at, mut gain) = (0.0, 1.6);
    for bounce in 0..11 {
        let long = v.wave_ms / 1000.0 * (1.0 + 0.22 * bounce as f32);
        let wave: Vec<f32> = (0..samples(8.0 * long))
            .map(|i| {
                let t = i as f32 / SECOND / long;
                (1.0 - t) * (-0.9 * t).exp() * (1.0 - (-t * 14.0).exp()).max(0.12)
            })
            .collect();
        add(&mut out, samples(at), &wave, gain);
        at += rng.between(0.0007, 0.0026);
        gain *= -rng.between(0.55, 0.85);
    }
    out
}

/// The bright snap at the very front.
fn crack(v: &Voice, rng: &mut Rng) -> Vec<f32> {
    let mut out: Vec<f32> = (0..samples(v.crack_tau * 9.0))
        .map(|i| {
            let t = i as f32 / SECOND;
            // Noise that spits rather than hisses: cubed, it has rare big peaks.
            let spit = rng.white().powi(3) * 2.2 + 0.4 * rng.white();
            spit * (0.7 * fall(t, v.crack_tau * 0.35) + 0.3 * fall(t, v.crack_tau * 1.6))
        })
        .collect();
    Biquad::high_pass(1500.0, 0.6).run(&mut out);
    Biquad::bell(3400.0, 1.1, 5.0).run(&mut out);
    out
}

/// Burning gas: noise that dulls as it dies, coloured by the gun's body.
/// Recordings of real shots are nearly even from 250 Hz to 4 kHz.
fn gas(v: &Voice, n: usize, rng: &mut Rng) -> Vec<f32> {
    let mut sweep = Sweep::default();
    let mut rough = Wobble::new(rng, 700.0);
    let mut colours = v.body.map(|hz| Biquad::band_pass(hz, 1.3));
    (0..n)
        .map(|i| {
            let t = i as f32 / SECOND;
            let noise = rng.white() * (1.0 + 0.8 * rough.step());
            let hz = v.shut + (v.open - v.shut) * fall(t, 0.8 * v.body_tau);
            let air = sweep.low_pass(noise, hz, 0.1);
            let bark: f32 = colours.iter_mut().zip([1.0, 1.1, 1.0, 0.7]).map(|(c, k)| k * c.step(noise)).sum();
            let level = 0.72 * fall(t, 0.45 * v.body_tau) + 0.28 * fall(t, 1.7 * v.body_tau);
            (0.75 * air + 0.75 * bark) * level * (1.0 - fall(t, 0.0003))
        })
        .collect()
}

/// The push you feel: a tone that drops fast, too rough to have a pitch.
fn thump(v: &Voice, n: usize, rng: &mut Rng) -> Vec<f32> {
    let mut phase = rng.between(0.0, 0.5);
    let mut rough = Wobble::new(rng, 160.0);
    (0..n)
        .map(|i| {
            let t = i as f32 / SECOND;
            phase += TAU * v.thump_hz * (1.0 + 2.2 * fall(t, 0.35 * v.thump_tau) + 0.8 * rough.step()) / SECOND;
            phase.sin() * fall(t, 0.75 * v.thump_tau) * (1.0 - fall(t, 0.0008))
        })
        .collect()
}

/// The bolt going back and forward again.
fn action(rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; samples(0.12)];
    for (at, gain) in [(0.0, 1.0), (rng.between(0.026, 0.034), 0.8)] {
        add(&mut out, samples(at), &clack(rng, 1.0), gain);
    }
    out
}

/// Metal on metal. `size` above 1 is a bigger, deeper piece.
pub fn clack(rng: &mut Rng, size: f32) -> Vec<f32> {
    let tones: Vec<(f32, f32, f32)> = [(820.0, 0.006, 0.6), (1930.0, 0.009, 0.8), (3170.0, 0.011, 0.7), (4690.0, 0.007, 0.5), (7350.0, 0.004, 0.35)]
        .map(|(hz, tau, gain): (f32, f32, f32)| (hz * rng.between(0.93, 1.07) / size, tau * size, gain * rng.between(0.7, 1.2)))
        .to_vec();
    let mut out = ring(&tones, 0.07 * size, rng);
    for (i, s) in out.iter_mut().enumerate().take(samples(0.012)) {
        *s += 0.9 * rng.white() * fall(i as f32 / SECOND, 0.0013);
    }
    Biquad::high_pass(350.0, 0.7).run(&mut out);
    normalize(&mut out, 1.0);
    out
}

/// What houses and walls send back: a few clear slaps of the shot itself, then
/// a rumble that dulls as it fades, different in each ear.
fn tail(v: &Voice, dry: &[f32], rng: &mut Rng) -> Stereo {
    let mut out = Stereo::silent(samples(6.0 * v.tail_tau + 0.1));
    for channel in out.channels() {
        let (mut sweep, mut deep) = (Sweep::default(), Sweep::default());
        let mut rough = Wobble::new(rng, 38.0);
        for (i, s) in channel.iter_mut().enumerate() {
            let t = i as f32 / SECOND;
            let noise = rng.white() * (1.0 + 0.55 * rough.step());
            let level = (1.0 - fall(t, 0.012)) * (0.65 * fall(t, 0.3 * v.tail_tau) + 0.35 * fall(t, v.tail_tau));
            let hz = 1100.0 + 0.65 * v.open * fall(t, 0.8 * v.tail_tau);
            *s = 1.9 * (sweep.low_pass(noise, hz, 0.0) + 0.5 * deep.low_pass(noise, 260.0, 0.1)) * level;
        }
        let (mut at, mut gain) = (rng.between(0.028, 0.05), 0.42);
        let mut echo = dry.to_vec();
        for _ in 0..6 {
            Biquad::low_pass(rng.between(3200.0, 6000.0), 0.6).run(&mut echo);
            add(channel, samples(at), &echo, gain);
            at += rng.between(0.022, 0.075);
            gain *= rng.between(0.55, 0.8);
        }
        Biquad::high_pass(150.0, 0.6).run(channel);
        Biquad::bell(1000.0, 0.6, 3.0).run(channel);
        channel.iter_mut().for_each(|s| *s *= v.tail);
        fade_out(channel, 0.1);
    }
    out
}

/// A sniper's bolt worked by hand: up, back, forward, down.
pub fn bolt(rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; samples(0.75)];
    for (at, size, gain) in [(0.0, 1.0, 0.6), (0.13, 1.6, 0.9), (0.36, 1.4, 1.0), (0.50, 1.1, 0.7)] {
        add(&mut out, samples(at), &clack(rng, size), gain);
    }
    // The slide of metal between the stops.
    let mut slide: Vec<f32> = (0..samples(0.4))
        .map(|i| rng.white() * (std::f32::consts::PI * i as f32 / samples(0.4) as f32).sin().powi(2))
        .collect();
    Biquad::band_pass(2600.0, 1.2).run(&mut slide);
    add(&mut out, samples(0.08), &slide, 0.16);
    out
}

fn sparks(rng: &mut Rng) -> Vec<f32> {
    let mut on = 0.0;
    (0..samples(0.3))
        .map(|i| {
            if rng.chance(0.004) {
                on = rng.between(0.3, 1.0);
            }
            on *= 0.99;
            rng.white() * on * fall(i as f32 / SECOND, 0.09)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_weapon_is_known_by_either_of_its_names() {
        assert_eq!(Gun::of("weapon_ak47"), Some(Gun::HeavyRifle));
        assert_eq!(Gun::of("AK-47"), Some(Gun::HeavyRifle));
        assert_eq!(Gun::of("m4a1_silencer"), Some(Gun::Suppressed));
        assert_eq!(Gun::of("M4A1-S"), Some(Gun::Suppressed));
        assert_eq!(Gun::of("USP-S"), Some(Gun::SuppressedPistol));
        assert_eq!(Gun::of("knife_karambit"), None);
        assert_eq!(Gun::of("hegrenade"), None);
    }

    #[test]
    fn a_shot_hits_at_once_and_has_no_dc() {
        for gun in Gun::ALL {
            let shot = shot(gun, &mut Rng(1)).dry;
            let first = shot.iter().position(|s| s.abs() > 0.3 * super::super::dsp::peak(&shot)).unwrap();
            assert!(first < samples(0.004), "{gun:?} starts after {first} samples");
            let mean = shot.iter().sum::<f32>() / shot.len() as f32;
            assert!(mean.abs() < 0.01, "{gun:?} mean {mean}");
        }
    }
}
