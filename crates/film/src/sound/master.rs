//! Voice first: the lines are evened out, everything else steps back while
//! they are said, and the whole is brought to the loudness phones expect.

use super::dsp::{Biquad, RATE, Stereo, from_db, peak, resample, samples, to_db};
use crate::plan::Mono;

/// What the finished film measures, in LUFS, and its highest true peak in dB.
pub const LOUDNESS: f32 = -14.0;
pub const CEILING: f32 = -1.5;

/// The K-weighting of ITU-R BS.1770 at 48 kHz: how loud ears find each pitch.
fn weigh(sound: &mut [f32]) {
    Biquad::raw([1.535_124_859_586_97, -2.691_696_189_406_38, 1.198_392_810_852_85], [1.0, -1.690_659_293_182_41, 0.732_480_774_215_85]).run(sound);
    Biquad::raw([1.0, -2.0, 1.0], [1.0, -1.990_047_454_833_98, 0.990_072_250_366_21]).run(sound);
}

/// Weighted power of both ears together in blocks of 0.4 s, one every 0.1 s.
fn blocks(sound: &Stereo) -> Vec<f64> {
    let hop = samples(0.1);
    let mut tenths = vec![0.0f64; sound.len() / hop];
    for channel in [&sound.left, &sound.right] {
        let mut weighed = channel.clone();
        weigh(&mut weighed);
        for (t, chunk) in tenths.iter_mut().zip(weighed.chunks_exact(hop)) {
            *t += chunk.iter().map(|s| f64::from(s * s)).sum::<f64>() / hop as f64;
        }
    }
    tenths.windows(4).map(|w| w.iter().sum::<f64>() / 4.0).collect()
}

fn lufs(power: f64) -> f32 {
    (-0.691 + 10.0 * power.max(1e-12).log10()) as f32
}

/// Integrated loudness in LUFS, silence left out (ITU-R BS.1770-4).
pub fn loudness(sound: &Stereo) -> f32 {
    let mean = |b: &[f64]| b.iter().sum::<f64>() / b.len().max(1) as f64;
    let mut heard = blocks(sound);
    heard.retain(|&p| lufs(p) > -70.0);
    let gate = lufs(mean(&heard)) - 10.0;
    heard.retain(|&p| lufs(p) > gate);
    lufs(mean(&heard))
}

/// Loudness of every 0.4 s, one value every 0.1 s.
pub fn momentary(sound: &Stereo) -> Vec<f32> {
    blocks(sound).into_iter().map(lufs).collect()
}

/// One line made ready: at our rate, clean of rumble, even and present.
pub fn dress(line: &Mono) -> Vec<f32> {
    let mut voice = resample(&line.samples, line.rate);
    Biquad::high_pass(85.0, 0.707).run(&mut voice);
    Biquad::bell(280.0, 0.9, -2.0).run(&mut voice);
    Biquad::bell(3300.0, 0.8, 2.5).run(&mut voice);
    Biquad::high_shelf(8500.0, 1.5).run(&mut voice);
    level(&mut voice);
    even_out(&mut voice);
    level(&mut voice);
    super::dsp::fade_in(&mut voice, 0.004);
    super::dsp::fade_out(&mut voice, 0.012);
    voice
}

/// Brings a line to the voice's own loudness, however it was recorded.
fn level(voice: &mut [f32]) {
    if peak(voice) < 1e-4 {
        return;
    }
    let mut both = Stereo { rate: RATE, left: voice.to_vec(), right: voice.to_vec() };
    // A very short word still needs a few blocks to be measured in.
    both.left.resize(voice.len().max(samples(0.6)), 0.0);
    both.right.resize(both.left.len(), 0.0);
    let gain = from_db(-15.0 - loudness(&both));
    voice.iter_mut().for_each(|s| *s *= gain);
}

/// A gentle compressor: above the knee, three louder becomes one louder.
fn even_out(voice: &mut [f32]) {
    let (mut heard, mut gain) = (0.0f32, 1.0f32);
    for s in voice.iter_mut() {
        heard += (*s * *s - heard) * if *s * *s > heard { 0.006 } else { 0.0004 };
        let over = to_db(heard.sqrt()) + 19.0;
        let want = from_db(-over.max(0.0) * 0.66);
        gain += (want - gain) * if want < gain { 0.004 } else { 0.0002 };
        *s *= gain;
    }
}

/// How present the voice is at every sample, 0 to 1: up just before a word,
/// down slowly after it, and not between the words of a sentence.
pub fn presence(voice: &[f32]) -> Vec<f32> {
    let hop = samples(0.01);
    let loud: Vec<f32> = voice.chunks(hop).map(|c| f32::from(c.iter().map(|s| s * s).sum::<f32>() / hop as f32 > 0.004f32.powi(2))).collect();
    let (before, after) = (9, 32);
    let held = (0..loud.len()).map(|i| loud[i.saturating_sub(after)..(i + before).min(loud.len())].iter().fold(0.0f32, |a, &b| a.max(b)));
    let mut now = 0.0f32;
    let smooth: Vec<f32> = held
        .map(|want| {
            now += (want - now) * if want > now { 0.32 } else { 0.05 };
            now
        })
        .collect();
    spread(&smooth, hop, voice.len())
}

/// Straight lines between values that are `hop` samples apart.
pub fn spread(values: &[f32], hop: usize, long: usize) -> Vec<f32> {
    let get = |i: usize| values.get(i).or(values.last()).copied().unwrap_or(0.0);
    (0..long)
        .map(|i| {
            let (k, t) = (i / hop, (i % hop) as f32 / hop as f32);
            get(k) + (get(k + 1) - get(k)) * t
        })
        .collect()
}

/// Turns a sound down by `db` (asked for every sample) where the voice is present, and by `middle` dB
/// more where speech is understood (around 2 kHz).
pub fn step_back(sound: &mut Stereo, presence: &[f32], db: impl Fn(usize) -> f32, middle: f32) {
    for channel in sound.channels() {
        let mut dipped = channel.clone();
        Biquad::bell(1900.0, 0.55, -middle).run(&mut dipped);
        for (i, ((s, d), p)) in channel.iter_mut().zip(dipped).zip(presence).enumerate() {
            *s = (*s + (d - *s) * p) * from_db(-db(i) * p);
        }
    }
}

/// How many dB the rest still has to step back, sample by sample, for the
/// voice to be louder than it by `clear` LU all the time it speaks.
pub fn still_to_clear(voice: &[f32], others: &Stereo, clear: impl Fn(usize) -> f32) -> Vec<f32> {
    let both = Stereo { rate: RATE, left: voice.to_vec(), right: voice.to_vec() };
    let (voice_loud, others_loud) = (momentary(&both), momentary(others));
    let short: Vec<f32> = voice_loud
        .iter()
        .zip(&others_loud)
        .enumerate()
        .map(|(i, (v, o))| if *v > -24.0 { (clear(i * samples(0.1)) - (v - o)).clamp(0.0, 18.0) } else { 0.0 })
        .collect();
    // A block's value belongs to all of its 0.4 s.
    let tenths = short.len() + 3;
    let need: Vec<f32> = (0..tenths).map(|i| short[i.saturating_sub(4)..(i + 1).min(short.len())].iter().fold(0.0f32, |a, &b| a.max(b))).collect();
    let soft: Vec<f32> = (0..tenths).map(|i| need[i.saturating_sub(1)..(i + 2).min(tenths)].iter().sum::<f32>() / 3.0).collect();
    spread(&soft, samples(0.1), voice.len())
}

/// Turns a sound down by so many dB at every sample, but by no more than is
/// `left`, and takes that away from it.
pub fn turn_down(sound: &mut Stereo, db: &[f32], left: &mut [f32]) {
    let gains: Vec<f32> = db
        .iter()
        .zip(left)
        .map(|(db, left)| {
            let down = db.min(*left);
            *left -= down;
            from_db(-down)
        })
        .collect();
    for channel in sound.channels() {
        channel.iter_mut().zip(&gains).for_each(|(s, k)| *s *= k);
    }
}

/// Bends only the highest peaks, so one shot can't push the whole film down.
pub fn soft_clip(sound: &mut Stereo, knee: f32) {
    for s in sound.channels().into_iter().flatten() {
        let over = s.abs() - knee;
        if over > 0.0 {
            *s = s.signum() * (knee + (1.0 - knee) * (over / (1.0 - knee)).tanh());
        }
    }
}

/// The highest a sound goes between its samples too, in dB: at every sample,
/// the most of it and the three points up to the next.
fn between(sound: &[f32]) -> Vec<f32> {
    const HALF: usize = 12;
    let tap = |n: usize, quarter: usize| {
        let d = n as f32 - (HALF - 1) as f32 - quarter as f32 / 4.0;
        let x = std::f32::consts::PI * d;
        let window = 0.5 + 0.5 * (x / HALF as f32).cos();
        if x.abs() < 1e-6 { 1.0 } else { x.sin() / x * window }
    };
    let taps: [[f32; 2 * HALF]; 3] = std::array::from_fn(|q| std::array::from_fn(|n| tap(n, q + 1)));
    let mut out: Vec<f32> = sound.iter().map(|s| s.abs()).collect();
    let mut padded = vec![0.0; HALF - 1];
    padded.extend_from_slice(sound);
    padded.resize(sound.len() + 2 * HALF, 0.0);
    for (most, around) in out.iter_mut().zip(padded.windows(2 * HALF)) {
        for quarter in &taps {
            let v: f32 = quarter.iter().zip(around).map(|(a, b)| a * b).sum();
            *most = most.max(v.abs());
        }
    }
    out
}

pub fn true_peak(sound: &Stereo) -> f32 {
    to_db(peak(&between(&sound.left)).max(peak(&between(&sound.right))))
}

/// Holds every peak under the ceiling, looking a few milliseconds ahead so
/// the gain moves smoothly.
fn limit(sound: &mut Stereo, ceiling: f32) {
    let top = from_db(ceiling);
    let ahead = samples(0.004);
    let (left, right) = (between(&sound.left), between(&sound.right));
    let want: Vec<f32> = left.iter().zip(&right).map(|(l, r)| (top / l.max(*r).max(1e-9)).min(1.0)).collect();
    // The least gain within reach, held, then let go slowly.
    let mut least = std::collections::VecDeque::<usize>::new();
    let mut now = 1.0f32;
    let mut held = Vec::with_capacity(want.len());
    for i in 0..want.len() + ahead {
        if let Some(&w) = want.get(i) {
            while least.back().is_some_and(|&b| want[b] >= w) {
                least.pop_back();
            }
            least.push_back(i);
        }
        while least.front().is_some_and(|&f| f + 2 * ahead < i) {
            least.pop_front();
        }
        let floor = least.front().map_or(1.0, |&f| want[f]);
        now = floor.min(now + (1.0 - now) * 0.00022);
        if i >= ahead {
            held.push(now);
        }
    }
    // The mean over the same reach turns steps into slopes. Before the start
    // and after the end the gain is as it is there.
    let get = |i: isize| f64::from(held.get(i.max(0) as usize).or(held.last()).copied().unwrap_or(1.0));
    let reach = ahead as isize;
    let mut sum: f64 = (-reach..reach).map(get).sum();
    for i in 0..held.len() {
        let gain = (sum / (2 * ahead) as f64) as f32;
        sound.left[i] *= gain;
        sound.right[i] *= gain;
        sum += get(i as isize + reach) - get(i as isize - reach);
    }
}

/// Brings the whole film to [`LOUDNESS`] with its peaks under [`CEILING`].
pub fn finish(mix: &Stereo) -> Stereo {
    let mut clean = mix.clone();
    clean.channels().into_iter().for_each(|c| Biquad::high_pass(24.0, 0.707).run(c));
    let mut gain = LOUDNESS - loudness(&clean);
    if !(-60.0..60.0).contains(&gain) {
        return clean;
    }
    let mut out = clean.clone();
    // Limiting takes a little loudness away: give it back and look again.
    for _ in 0..5 {
        out = clean.clone();
        out.channels().into_iter().flatten().for_each(|s| *s *= from_db(gain));
        soft_clip(&mut out, 0.8);
        limit(&mut out, CEILING - 0.05);
        let missing = LOUDNESS - loudness(&out);
        if missing.abs() < 0.1 {
            break;
        }
        gain += missing;
    }
    let over = true_peak(&out) - CEILING;
    if over > 0.0 {
        out.channels().into_iter().flatten().for_each(|s| *s *= from_db(-over));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sound::dsp::{Rng, SECOND};

    fn tone(hz: f32, gain: f32) -> Stereo {
        let left: Vec<f32> = (0..RATE * 4).map(|i| gain * (std::f32::consts::TAU * hz * i as f32 / SECOND).sin()).collect();
        Stereo { rate: RATE, right: left.clone(), left }
    }

    /// The standard's own check: a 997 Hz tone at full level in both ears is 0 LUFS.
    #[test]
    fn loudness_is_measured_as_the_standard_says() {
        assert!(loudness(&tone(997.0, 1.0)).abs() < 0.1);
        assert!((loudness(&tone(997.0, 0.1)) + 20.0).abs() < 0.1);
    }

    #[test]
    fn a_peak_between_samples_is_found() {
        // At a quarter of the rate, 45 degrees off: samples only reach 0.707.
        let left: Vec<f32> = (0..4800).map(|i| (std::f32::consts::FRAC_PI_2 * i as f32 + std::f32::consts::FRAC_PI_4).sin()).collect();
        let peak = true_peak(&Stereo { rate: RATE, right: left.clone(), left });
        assert!(peak.abs() < 0.3, "{peak}");
    }

    #[test]
    fn the_finished_mix_is_loud_enough_and_never_over() {
        let mut rng = Rng(3);
        let mut mix = tone(110.0, 0.2);
        // Claps far over full level.
        for at in (0..mix.len()).step_by(20_000) {
            for i in at..(at + 400).min(mix.len()) {
                mix.left[i] += 3.0 * rng.white();
            }
        }
        let out = finish(&mix);
        assert!((loudness(&out) - LOUDNESS).abs() < 0.5, "{}", loudness(&out));
        assert!(true_peak(&out) <= CEILING + 0.01);
    }
}
