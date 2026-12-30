//! The small tools every sound is made with: noise, filters, stretching and
//! convolution. Everything runs at [`RATE`].

use std::f32::consts::{PI, TAU};

pub const RATE: u32 = 48_000;
/// Samples in a second.
pub const SECOND: f32 = RATE as f32;

/// Two channels of sound, from -1 to 1.
#[derive(Debug, Clone, Default)]
pub struct Stereo {
    pub rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

impl Stereo {
    pub fn silent(samples: usize) -> Stereo {
        Stereo { rate: RATE, left: vec![0.0; samples], right: vec![0.0; samples] }
    }

    pub fn len(&self) -> usize {
        self.left.len()
    }

    pub fn is_empty(&self) -> bool {
        self.left.is_empty()
    }

    pub fn channels(&mut self) -> [&mut Vec<f32>; 2] {
        [&mut self.left, &mut self.right]
    }

    /// Adds another sound from sample `at` on; what falls outside is lost.
    pub fn add(&mut self, at: usize, sound: &Stereo, gain: f32) {
        add(&mut self.left, at, &sound.left, gain);
        add(&mut self.right, at, &sound.right, gain);
    }

    /// Adds one channel to both sides.
    pub fn add_mono(&mut self, at: usize, sound: &[f32], [left, right]: [f32; 2]) {
        add(&mut self.left, at, sound, left);
        add(&mut self.right, at, sound, right);
    }

    pub fn peak(&self) -> f32 {
        peak(&self.left).max(peak(&self.right))
    }
}

pub fn add(into: &mut [f32], at: usize, sound: &[f32], gain: f32) {
    let Some(room) = into.get_mut(at..) else { return };
    room.iter_mut().zip(sound).for_each(|(a, b)| *a += b * gain);
}

pub fn peak(sound: &[f32]) -> f32 {
    sound.iter().fold(0.0, |most, s| most.max(s.abs()))
}

/// Scales a sound so its loudest sample is `to`.
pub fn normalize(sound: &mut [f32], to: f32) {
    let k = to / peak(sound).max(1e-9);
    sound.iter_mut().for_each(|s| *s *= k);
}

pub fn samples(seconds: f32) -> usize {
    (seconds.max(0.0) * SECOND).round() as usize
}

pub fn from_db(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}

pub fn to_db(gain: f32) -> f32 {
    20.0 * gain.max(1e-9).log10()
}

/// What is left of 1 after `t` seconds, falling to 1/e every `tau`.
pub fn fall(t: f32, tau: f32) -> f32 {
    (-t / tau).exp()
}

/// The frequency of a note, in half tones from A at 440 Hz.
pub fn pitch(half_tones: f32) -> f32 {
    440.0 * 2f32.powf(half_tones / 12.0)
}

/// Fades the last `seconds` to silence, so a cut-off sound doesn't click.
pub fn fade_out(sound: &mut [f32], seconds: f32) {
    let n = samples(seconds).min(sound.len());
    let from = sound.len() - n;
    for (i, s) in sound[from..].iter_mut().enumerate() {
        *s *= 0.5 + 0.5 * (PI * (i + 1) as f32 / n as f32).cos();
    }
}

pub fn fade_in(sound: &mut [f32], seconds: f32) {
    let n = samples(seconds).min(sound.len());
    for (i, s) in sound[..n].iter_mut().enumerate() {
        *s *= 0.5 - 0.5 * (PI * i as f32 / n as f32).cos();
    }
}

/// Random numbers that come out the same for the same seed (splitmix64).
#[derive(Clone)]
pub struct Rng(pub u64);

impl Rng {
    pub fn number(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    pub fn between(&mut self, low: f32, high: f32) -> f32 {
        low + (high - low) * (self.number() >> 40) as f32 / (1u64 << 24) as f32
    }

    /// One sample of white noise.
    pub fn white(&mut self) -> f32 {
        self.between(-1.0, 1.0)
    }

    pub fn chance(&mut self, of: f32) -> bool {
        self.between(0.0, 1.0) < of
    }

    pub fn pick<T: Copy>(&mut self, from: &[T]) -> T {
        from[(self.number() % from.len() as u64) as usize]
    }
}

/// A two-pole filter with fixed settings (the well-known "cookbook" ones).
#[derive(Clone, Copy)]
pub struct Biquad {
    b: [f32; 3],
    a: [f32; 2],
    z: [f32; 2],
}

impl Biquad {
    pub fn raw(b: [f64; 3], a: [f64; 3]) -> Biquad {
        Biquad { b: b.map(|b| (b / a[0]) as f32), a: [(a[1] / a[0]) as f32, (a[2] / a[0]) as f32], z: [0.0; 2] }
    }

    /// The cosine of the angle and the "alpha" that every kind below is made of.
    fn angle(hz: f32, q: f32) -> (f64, f64) {
        let w = std::f64::consts::TAU * f64::from(hz.clamp(5.0, SECOND * 0.49)) / f64::from(RATE);
        (w.cos(), w.sin() / (2.0 * f64::from(q)))
    }

    pub fn low_pass(hz: f32, q: f32) -> Biquad {
        let (c, a) = Biquad::angle(hz, q);
        Biquad::raw([(1.0 - c) / 2.0, 1.0 - c, (1.0 - c) / 2.0], [1.0 + a, -2.0 * c, 1.0 - a])
    }

    pub fn high_pass(hz: f32, q: f32) -> Biquad {
        let (c, a) = Biquad::angle(hz, q);
        Biquad::raw([(1.0 + c) / 2.0, -1.0 - c, (1.0 + c) / 2.0], [1.0 + a, -2.0 * c, 1.0 - a])
    }

    /// Lets `hz` through unchanged and less the farther from it.
    pub fn band_pass(hz: f32, q: f32) -> Biquad {
        let (c, a) = Biquad::angle(hz, q);
        Biquad::raw([a, 0.0, -a], [1.0 + a, -2.0 * c, 1.0 - a])
    }

    pub fn bell(hz: f32, q: f32, db: f32) -> Biquad {
        let (c, a) = Biquad::angle(hz, q);
        let k = f64::from(from_db(db / 2.0));
        Biquad::raw([1.0 + a * k, -2.0 * c, 1.0 - a * k], [1.0 + a / k, -2.0 * c, 1.0 - a / k])
    }

    pub fn high_shelf(hz: f32, db: f32) -> Biquad {
        let (c, a) = Biquad::angle(hz, 0.707);
        let k = f64::from(from_db(db / 2.0));
        let s = 2.0 * k.sqrt() * a;
        Biquad::raw(
            [k * ((k + 1.0) + (k - 1.0) * c + s), -2.0 * k * ((k - 1.0) + (k + 1.0) * c), k * ((k + 1.0) + (k - 1.0) * c - s)],
            [(k + 1.0) - (k - 1.0) * c + s, 2.0 * ((k - 1.0) - (k + 1.0) * c), (k + 1.0) - (k - 1.0) * c - s],
        )
    }

    pub fn step(&mut self, x: f32) -> f32 {
        let y = self.b[0] * x + self.z[0];
        self.z[0] = self.b[1] * x - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * x - self.a[1] * y;
        y
    }

    /// Filters a whole sound in place.
    pub fn run(mut self, sound: &mut [f32]) {
        sound.iter_mut().for_each(|s| *s = self.step(*s));
    }
}

/// A low-pass filter whose cutoff may move while it runs.
#[derive(Clone, Copy, Default)]
pub struct Sweep {
    z: [f32; 2],
}

impl Sweep {
    /// `resonance` from 0 (none) to near 1 (whistling).
    pub fn low_pass(&mut self, x: f32, hz: f32, resonance: f32) -> f32 {
        let g = (PI * hz.clamp(10.0, 20_000.0) / SECOND).tan();
        let k = 1.414 * (1.0 - resonance);
        let a = 1.0 / (1.0 + g * (g + k));
        let high = x - self.z[1];
        let band = a * (self.z[0] + g * high);
        let low = self.z[1] + g * band;
        self.z = [2.0 * band - self.z[0], 2.0 * low - self.z[1]];
        low
    }
}

/// Slow random wobble between -1 and 1, moving about `hz` times a second.
pub struct Wobble {
    rng: Rng,
    from: f32,
    to: f32,
    at: f32,
    step: f32,
}

impl Wobble {
    pub fn new(rng: &mut Rng, hz: f32) -> Wobble {
        let mut rng = Rng(rng.number());
        Wobble { from: rng.white(), to: rng.white(), rng, at: 0.0, step: hz / SECOND }
    }

    pub fn step(&mut self) -> f32 {
        self.at += self.step;
        if self.at >= 1.0 {
            self.at -= 1.0;
            (self.from, self.to) = (self.to, self.rng.white());
        }
        let t = self.at * self.at * (3.0 - 2.0 * self.at);
        self.from + (self.to - self.from) * t
    }
}

/// A saw wave without the harsh fold-back a naive one has.
pub fn saw(phase: f32, step: f32) -> f32 {
    let mut y = 2.0 * phase - 1.0;
    if phase < step {
        let t = phase / step;
        y -= t + t - t * t - 1.0;
    } else if phase > 1.0 - step {
        let t = (phase - 1.0) / step;
        y -= t * t + t + t + 1.0;
    }
    y
}

/// Struck metal, glass or wood: ringing tones of `(hertz, tau, gain)`.
pub fn ring(tones: &[(f32, f32, f32)], seconds: f32, rng: &mut Rng) -> Vec<f32> {
    let mut out = vec![0.0; samples(seconds)];
    for &(hz, tau, gain) in tones.iter().filter(|t| t.0 < SECOND * 0.45) {
        let phase = rng.between(0.0, 0.6);
        for (i, s) in out.iter_mut().enumerate() {
            let t = i as f32 / SECOND;
            *s += gain * fall(t, tau) * (1.0 - fall(t, 0.0002)) * (TAU * hz * t + phase).sin();
        }
    }
    out
}

/// Plays a sound at `rate` times its speed: below 1 is longer and deeper.
pub fn at_rate(sound: &[f32], rate: f32) -> Vec<f32> {
    if (rate - 1.0).abs() < 1e-3 || sound.is_empty() {
        return sound.to_vec();
    }
    let get = |i: isize| sound.get(i.max(0) as usize).copied().unwrap_or(0.0);
    (0..(sound.len() as f32 / rate) as usize)
        .map(|i| {
            let x = f64::from(rate) * i as f64;
            let (n, t) = (x as isize, x.fract() as f32);
            let [a, b, c, d] = [get(n - 1), get(n), get(n + 1), get(n + 2)];
            b + 0.5 * t * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
        })
        .collect()
}

/// Turns a recording at any rate into one at [`RATE`], cleanly.
pub fn resample(sound: &[f32], rate: u32) -> Vec<f32> {
    if rate == RATE || rate == 0 {
        return sound.to_vec();
    }
    const REACH: isize = 24;
    let step = f64::from(rate) / f64::from(RATE);
    // Going down, what the new rate can't hold is filtered out on the way.
    let keep = (1.0 / step).min(1.0);
    let reach = (REACH as f64 / keep) as isize;
    (0..(sound.len() as f64 / step) as usize)
        .map(|i| {
            let x = i as f64 * step;
            let near = x.floor() as isize;
            let mut sum = 0.0f64;
            for n in (near - reach + 1).max(0)..=(near + reach).min(sound.len() as isize - 1) {
                let d = x - n as f64;
                let window = 0.5 + 0.5 * (std::f64::consts::PI * d / reach as f64).cos();
                let angle = std::f64::consts::PI * d * keep;
                let sinc = if angle.abs() < 1e-9 { 1.0 } else { angle.sin() / angle };
                sum += f64::from(sound[n as usize]) * sinc * window * keep;
            }
            sum as f32
        })
        .collect()
}

type Complex = (f32, f32);

fn times(a: Complex, b: Complex) -> Complex {
    (a.0 * b.0 - a.1 * b.1, a.0 * b.1 + a.1 * b.0)
}

/// The Fourier transform of a power of two of samples, in place.
fn fourier(data: &mut [Complex], turns: &[Complex]) {
    let n = data.len();
    let bits = n.trailing_zeros();
    for i in 0..n {
        let j = i.reverse_bits() >> (usize::BITS - bits);
        if i < j {
            data.swap(i, j);
        }
    }
    let mut half = 1;
    while half < n {
        let stride = n / (2 * half);
        for block in data.chunks_exact_mut(2 * half) {
            let (low, high) = block.split_at_mut(half);
            for (k, (a, b)) in low.iter_mut().zip(high).enumerate() {
                let t = times(*b, turns[k * stride]);
                *b = (a.0 - t.0, a.1 - t.1);
                *a = (a.0 + t.0, a.1 + t.1);
            }
        }
        half *= 2;
    }
}

/// A room's answer to every sample of `dry`. One transform carries both ears:
/// left as the real part, right as the imaginary one.
pub fn convolve(dry: &[f32], room: &Stereo) -> Stereo {
    let size = (2 * room.len()).next_power_of_two();
    let hop = size - room.len();
    let turns: Vec<Complex> = (0..size / 2)
        .map(|k| {
            let angle = -std::f64::consts::TAU * k as f64 / size as f64;
            (angle.cos() as f32, angle.sin() as f32)
        })
        .collect();
    let mut answer: Vec<Complex> = room.left.iter().copied().zip(room.right.iter().copied()).collect();
    answer.resize(size, (0.0, 0.0));
    fourier(&mut answer, &turns);
    let mut out = Stereo::silent(dry.len());
    for (b, chunk) in dry.chunks(hop).enumerate() {
        if chunk.iter().all(|s| s.abs() < 1e-7) {
            continue;
        }
        let mut data: Vec<Complex> = chunk.iter().map(|&s| (s, 0.0)).collect();
        data.resize(size, (0.0, 0.0));
        fourier(&mut data, &turns);
        // The way back is the way there with the conjugate before and after.
        data.iter_mut().zip(&answer).for_each(|(d, a)| {
            let p = times(*d, *a);
            *d = (p.0, -p.1);
        });
        fourier(&mut data, &turns);
        let k = 1.0 / size as f32;
        for (i, d) in data.iter().enumerate().take(dry.len().saturating_sub(b * hop)) {
            out.left[b * hop + i] += d.0 * k;
            out.right[b * hop + i] -= d.1 * k;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn convolving_with_an_echo_repeats_the_sound() {
        let mut room = Stereo::silent(300);
        room.left[0] = 1.0;
        room.right[200] = 0.5;
        let dry: Vec<f32> = (0..2000).map(|i| (i as f32 * 0.3).sin()).collect();
        let wet = convolve(&dry, &room);
        for i in 200..2000 {
            assert!((wet.left[i] - dry[i]).abs() < 1e-4);
            assert!((wet.right[i] - 0.5 * dry[i - 200]).abs() < 1e-4);
        }
    }

    #[test]
    fn resampling_keeps_a_tone() {
        let tone = |rate: f32, n: usize| -> Vec<f32> { (0..n).map(|i| (TAU * 1000.0 * i as f32 / rate).sin()).collect() };
        let up = resample(&tone(22_050.0, 22_050), 22_050);
        let want = tone(SECOND, 48_000);
        assert!((up.len() as i32 - 48_000).abs() < 3);
        assert!((1000..47_000).all(|i| (up[i] - want[i]).abs() < 0.01));
    }

    #[test]
    fn filters_keep_and_cut_what_they_should() {
        let level = |filter: Biquad, hz: f32| {
            let mut tone: Vec<f32> = (0..24_000).map(|i| (TAU * hz * i as f32 / SECOND).sin()).collect();
            filter.run(&mut tone);
            to_db(peak(&tone[12_000..]))
        };
        assert!(level(Biquad::low_pass(1000.0, 0.707), 100.0).abs() < 0.1);
        assert!(level(Biquad::low_pass(1000.0, 0.707), 10_000.0) < -35.0);
        assert!(level(Biquad::high_pass(1000.0, 0.707), 100.0) < -35.0);
        assert!((level(Biquad::bell(1000.0, 1.0, 6.0), 1000.0) - 6.0).abs() < 0.1);
        assert!((level(Biquad::high_shelf(1000.0, 4.0), 15_000.0) - 4.0).abs() < 0.2);
    }
}
