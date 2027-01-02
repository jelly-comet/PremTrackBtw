//! Makes each line equally loud, and cuts the silence around and in it.

use ebur128::{EbuR128, Mode};

use super::Speech;
use crate::plan::Mono;

/// Every line's loudness, in LUFS: what speech has on phones and TikTok.
const LOUDNESS: f64 = -16.0;
/// No sample is louder than this (-1 dB).
const PEAK: f32 = 0.891;
/// Quieter than this under a line's loudest is silence, in dB.
const SILENCE: f32 = -42.0;
/// Left before the first sound and after the last, in seconds.
const LEAD: f32 = 0.03;
const TAIL: f32 = 0.12;
/// A longer pause within a line is cut to this.
const PAUSE: f32 = 0.42;
/// How long a piece loudness is told of, in seconds.
pub const WINDOW: f32 = 0.01;

/// Trim, tighten and level a line. The words keep to their sounds.
pub fn finish(mut speech: Speech) -> Speech {
    let rate = speech.sound.rate as f32;
    let window = (WINDOW * rate) as usize;
    let keep = kept(&loudness(&speech.sound));
    let samples = std::mem::take(&mut speech.sound.samples);
    let fade = window / 2;
    for (from, to) in keep.iter().map(|k| (k.0 * window, (k.1 * window).min(samples.len()))) {
        let mut piece = samples[from..to].to_vec();
        let n = piece.len();
        for i in 0..fade.min(n / 2) {
            let gain = i as f32 / fade as f32;
            piece[i] *= gain;
            piece[n - 1 - i] *= gain;
        }
        speech.sound.samples.extend(piece);
    }
    let length = speech.sound.samples.len() as f32 / rate;
    for (start, end, _) in &mut speech.words {
        *start = moved(&keep, *start).min(length);
        *end = moved(&keep, *end).min(length);
    }
    level(&mut speech.sound.samples, speech.sound.rate);
    speech
}

/// Loudness window by window, in dB.
pub fn loudness(sound: &Mono) -> Vec<f32> {
    let window = (WINDOW * sound.rate as f32) as usize;
    let db = |w: &[f32]| 10.0 * (w.iter().map(|s| s * s).sum::<f32>() / w.len() as f32 + 1e-10).log10();
    sound.samples.chunks(window).map(db).collect()
}

/// The stretches of windows to keep, from the first sound to the last, with
/// long pauses cut in their middle.
fn kept(loudness: &[f32]) -> Vec<(usize, usize)> {
    let windows = |seconds: f32| (seconds / WINDOW).round() as usize;
    let floor = loudness.iter().copied().fold(f32::MIN, f32::max) + SILENCE;
    let loud: Vec<usize> = (0..loudness.len()).filter(|i| loudness[*i] > floor).collect();
    let (Some(first), Some(last)) = (loud.first(), loud.last()) else { return vec![(0, loudness.len())] };
    let mut keep = vec![];
    let mut from = first.saturating_sub(windows(LEAD));
    let half = windows(PAUSE) / 2;
    for pair in loud.windows(2) {
        if pair[1] - pair[0] > 2 * half {
            keep.push((from, pair[0] + half));
            from = pair[1] - half;
        }
    }
    keep.push((from, (last + 1 + windows(TAIL)).min(loudness.len())));
    keep
}

/// Where a moment is once only the kept stretches are left.
fn moved(keep: &[(usize, usize)], second: f32) -> f32 {
    keep.iter()
        .map(|(from, to)| (*from as f32 * WINDOW, *to as f32 * WINDOW))
        .map(|(from, to)| second.clamp(from, to) - from)
        .sum()
}

/// Bring `samples` to [`LOUDNESS`], rounding off peaks that would go over
/// [`PEAK`].
fn level(samples: &mut [f32], rate: u32) {
    let Some(loudness) = measured(samples, rate) else { return };
    let gain = 10f64.powf((LOUDNESS - loudness) / 20.0) as f32;
    limit(samples, gain, (0.005 * rate as f32) as usize);
}

fn measured(samples: &[f32], rate: u32) -> Option<f64> {
    let mut meter = EbuR128::new(1, rate, Mode::I).ok()?;
    meter.add_frames_f32(samples).ok()?;
    // Lines too short to measure are said twice to it.
    if samples.len() < rate as usize / 2 {
        meter.add_frames_f32(samples).ok()?;
        meter.add_frames_f32(samples).ok()?;
    }
    meter.loudness_global().ok().filter(|l| l.is_finite())
}

/// Turn `samples` up by `gain`, and down for a moment around peaks: `reach`
/// samples before and a few times that after.
fn limit(samples: &mut [f32], gain: f32, reach: usize) {
    let wanted: Vec<f32> = samples.iter().map(|s| (PEAK / (s.abs() * gain).max(PEAK)).min(1.0)).collect();
    // The least of the next `reach`, let go slowly, then smoothed.
    let mut held = vec![1.0f32; samples.len()];
    let (mut now, release) = (1.0f32, 1.0 / (10.0 * reach as f32));
    let mut ahead = std::collections::VecDeque::<usize>::new();
    for i in 0..samples.len() + reach {
        if i < samples.len() {
            while ahead.back().is_some_and(|b| wanted[*b] >= wanted[i]) {
                ahead.pop_back();
            }
            ahead.push_back(i);
        }
        let Some(at) = i.checked_sub(reach) else { continue };
        while ahead.front().is_some_and(|f| *f < at) {
            ahead.pop_front();
        }
        let least = ahead.front().map_or(1.0, |f| wanted[*f]);
        now = least.min(now + release);
        held[at] = now;
    }
    let mut sum = 0.0;
    let first = held.first().copied().unwrap_or(1.0);
    let past = |i: usize| i.checked_sub(reach).map_or(first, |j| held[j]);
    for i in 0..samples.len() {
        if i == 0 {
            sum = first * reach as f32;
        }
        sum += held[i] - past(i);
        samples[i] = (samples[i] * gain * sum / reach as f32).clamp(-PEAK, PEAK);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 24_000;

    fn tone(seconds: f32, height: f32) -> Vec<f32> {
        (0..(seconds * RATE as f32) as usize).map(|i| (i as f32 * 0.2).sin() * height).collect()
    }

    fn line(height: f32) -> Speech {
        let samples = [vec![0.0; 12_000], tone(1.0, height), vec![0.0; 24_000], tone(1.0, height), vec![0.0; 9_600]].concat();
        let words = vec![(0.5, 1.5, "one".to_string()), (2.5, 3.5, "two".to_string())];
        Speech { sound: Mono { rate: RATE, samples }, words }
    }

    #[test]
    fn silence_is_cut_and_the_words_keep_to_their_sounds() {
        let said = finish(line(0.1));
        let seconds = said.sound.samples.len() as f32 / RATE as f32;
        assert!((seconds - (LEAD + 1.0 + PAUSE + 1.0 + TAIL)).abs() < 0.05, "{seconds}");
        assert!((said.words[0].0 - LEAD).abs() < 0.02, "{:?}", said.words);
        let second = said.words[1].0;
        assert!((second - (LEAD + 1.0 + PAUSE)).abs() < 0.03, "{second}");
        let quiet = &said.sound.samples[((second - 0.1) * RATE as f32) as usize..((second - 0.03) * RATE as f32) as usize];
        assert!(quiet.iter().all(|s| s.abs() < 0.01));
    }

    #[test]
    fn quiet_and_loud_lines_come_out_equally_loud_and_never_clip() {
        for height in [0.02, 0.3, 0.9] {
            let said = finish(line(height));
            let loudness = measured(&said.sound.samples, RATE).unwrap();
            assert!((loudness - LOUDNESS).abs() < 0.5, "{height}: {loudness}");
            assert!(said.sound.samples.iter().all(|s| s.abs() <= PEAK));
        }
    }

    #[test]
    fn a_peak_is_turned_down_without_a_jump() {
        let mut samples = tone(0.5, 0.3);
        samples[6000] = 0.9;
        limit(&mut samples, 1.5, 120);
        assert!(samples.iter().all(|s| s.abs() <= PEAK));
        assert!((samples[1000] - tone(0.5, 0.3)[1000] * 1.5).abs() < 1e-3);
    }
}
