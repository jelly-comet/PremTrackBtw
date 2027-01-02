//! When each word is said.
//!
//! While it speaks, the model looks back at the text it was given. One of
//! its 48 "attention heads" does nothing but follow along: at each 80 ms
//! frame it looks at the token being said. We work out where that one looked
//! by reading the finished take once more, up to the layer it is in.

use anyhow::Result;
use ptts::transformer::{Kind, StreamingTransformer};
use ptts::tts_model::{TTSConfig, TTSModel};
use xn::nn::Path;
use xn::{CpuDevice, Tensor};

use super::{Numbers, Weights};
use super::level::WINDOW;

/// The layer, and the head in it, that follow the text (of
/// `phonon-31m-en`; found by comparing all of them).
const LAYER: usize = 3;
const HEAD: usize = 0;

/// Runs the layers below the head that follows along, and the head.
pub struct Reader {
    below: StreamingTransformer<Weights>,
    /// What the first frame follows on.
    start: Numbers,
    norm_scale: Vec<f32>,
    norm_shift: Vec<f32>,
    /// Rows of the head's projections, `head_width` each.
    query: Vec<f32>,
    key: Vec<f32>,
    width: usize,
    head_width: usize,
    max_period: f32,
}

/// How much each frame looked at each token, frame by frame.
pub struct Read {
    pub tokens: usize,
    pub looks: Vec<f32>,
}

impl Read {
    pub fn frames(&self) -> usize {
        self.looks.len() / self.tokens
    }

    fn look(&self, frame: usize, token: usize) -> f32 {
        self.looks[frame * self.tokens + token]
    }
}

impl Reader {
    pub fn load(weights: &Path<CpuDevice>, config: &TTSConfig) -> Result<Reader> {
        let (weights, flow) = (weights.pp("flow_lm"), &config.flow_lm);
        let (width, heads) = (flow.d_model, flow.num_heads);
        let mut below = StreamingTransformer::load(
            &weights.pp("transformer"),
            width,
            heads,
            LAYER,
            None,
            flow.dim_feedforward,
            None,
            flow.max_period,
            Kind::FlowLm { attn_dim: width, num_kv_heads: heads },
        )?;
        below.set_gelu(flow.gelu.unwrap_or_default());
        let layer = weights.pp("transformer").pp("layers").pp(LAYER);
        let head_width = width / heads;
        // Queries, keys and values of all heads, one after the other.
        let project: Vec<f32> = layer.pp("self_attn").pp("in_proj").tensor("weight", (3 * width, width))?.to_vec()?;
        let rows = |from: usize| project[from * width..(from + head_width) * width].to_vec();
        Ok(Reader {
            below,
            start: weights.tensor("bos_emb", (flow.ldim,))?.reshape((1, 1, flow.ldim))?,
            norm_scale: layer.pp("norm1").tensor("weight", (width,))?.to_vec()?,
            norm_shift: layer.pp("norm1").tensor("bias", (width,))?.to_vec()?,
            query: rows(HEAD * head_width),
            key: rows(width + HEAD * head_width),
            width,
            head_width,
            max_period: flow.max_period,
        })
    }

    /// Where the model looked while it said `codes` for `tokens`.
    pub fn read(&self, model: &TTSModel<Weights>, prompt: &Numbers, tokens: &[u32], codes: &Numbers) -> Result<Read> {
        let flow = &model.flow_lm;
        let frames = codes.dim(1usize)?;
        // Each frame is made from the one before it.
        let before = match frames {
            1 => self.start.clone(),
            n => Tensor::cat(&[&self.start, &codes.narrow(1, 0..n - 1)?.contiguous()?], 1)?,
        };
        let mut heard = flow.input_linear.forward(&before)?;
        if let Some(manner) = &flow.condition_providers {
            heard = heard.broadcast_add(manner)?;
        }
        let text = flow.conditioner.embed_tokens(tokens)?;
        let all = Tensor::cat(&[prompt, &text, &heard], 1)?;
        let length = all.dim(1usize)?;
        let mut state = self.below.init_state(1, length)?;
        let mut rows: Vec<f32> = self.below.forward(&all, &mut state)?.to_vec()?;
        rows.chunks_exact_mut(self.width).for_each(|row| self.normalize(row));

        let turned = |projection: &[f32]| -> Vec<Vec<f32>> {
            rows.chunks_exact(self.width).enumerate().map(|(at, row)| self.turn(project(projection, row), at)).collect()
        };
        let (queries, keys) = (turned(&self.query), turned(&self.key));
        let first = length - frames;
        let text = first - tokens.len()..first;
        let scale = 1.0 / (self.head_width as f32).sqrt();
        let mut looks = Vec::with_capacity(frames * tokens.len());
        for at in first..length {
            let pull: Vec<f32> = keys[..=at].iter().map(|k| dot(&queries[at], k) * scale).collect();
            let most = pull.iter().copied().fold(f32::MIN, f32::max);
            let pull: Vec<f32> = pull.iter().map(|p| (p - most).exp()).collect();
            let sum: f32 = pull.iter().sum();
            looks.extend(pull[text.clone()].iter().map(|p| p / sum));
        }
        Ok(Read { tokens: tokens.len(), looks })
    }

    fn normalize(&self, row: &mut [f32]) {
        let mean = row.iter().sum::<f32>() / row.len() as f32;
        let spread = (row.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / row.len() as f32 + 1e-5).sqrt();
        for ((x, scale), shift) in row.iter_mut().zip(&self.norm_scale).zip(&self.norm_shift) {
            *x = (*x - mean) / spread * scale + shift;
        }
    }

    /// Rotary position embedding: pairs of numbers turned by an angle that
    /// grows with the position.
    fn turn(&self, mut row: Vec<f32>, position: usize) -> Vec<f32> {
        let pairs = self.head_width / 2;
        for (i, pair) in row.chunks_exact_mut(2).enumerate() {
            let angle = position as f32 / self.max_period.powf(i as f32 / pairs as f32);
            let (sin, cos) = angle.sin_cos();
            let (a, b) = (pair[0], pair[1]);
            (pair[0], pair[1]) = (a * cos - b * sin, a * sin + b * cos);
        }
        row
    }
}

fn project(rows: &[f32], x: &[f32]) -> Vec<f32> {
    rows.chunks_exact(x.len()).map(|row| dot(row, x)).collect()
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(a, b)| a * b).sum()
}

/// When the model turned to each of `count` words, in seconds, and how
/// closely the least read of them was read, from 0 to 1. `of` is each token's
/// word.
pub fn starts(read: &Read, of: &[usize], count: usize, frame: f32) -> (Vec<f32>, f32) {
    // The share of each frame's look at the text that is past each word.
    let past = |at: usize, word: usize| -> f32 {
        let sum: f32 = (0..read.tokens).map(|t| read.look(at, t)).sum();
        let later: f32 = (0..read.tokens).filter(|t| of[*t] > word).map(|t| read.look(at, t)).sum();
        later / sum.max(1e-6)
    };
    let mut starts = vec![0.0f32];
    for word in 0..count - 1 {
        let shares: Vec<f32> = (0..read.frames()).map(|at| past(at, word)).collect();
        starts.push((crossing(&shares) * frame).max(starts[word]));
    }
    let closest = |word: usize| -> f32 {
        let look = |at: usize| (0..read.tokens).filter(|t| of[*t] == word).map(|t| read.look(at, t)).sum::<f32>();
        (0..read.frames()).map(look).fold(0.0, f32::max)
    };
    (starts, (0..count).map(closest).fold(1.0, f32::min))
}

/// The model turns to a word this long before it is heard, in seconds
/// (measured against a speech recogniser's timing).
const AHEAD: f32 = 0.19;
/// Quieter than this under the loudest is no speech, in dB.
const QUIET: f32 = -36.0;
/// How far around a word's start its pause is looked for, in seconds: the
/// model looks past a comma or full stop well before its pause is over.
const BEFORE: f32 = 0.15;
const AFTER: f32 = 0.5;
const AFTER_UNMARKED: f32 = 0.08;
/// The shortest pause at a comma or full stop, and anywhere else: the stop
/// in "p" and "t" is quiet too.
const PAUSE: f32 = 0.05;
const PAUSE_UNMARKED: f32 = 0.12;

/// The start and end of each word as heard: `starts` moved to where the
/// words' sounds are. `said` are the words as given to the model; `loudness`
/// is the take's ([`super::level::loudness`]).
pub fn settle(starts: &[f32], said: &[&str], loudness: &[f32]) -> Vec<(f32, f32)> {
    let marked = |word: &str| word.ends_with(['.', ',', '!', '?']);
    let floor = loudness.iter().copied().fold(f32::MIN, f32::max) + QUIET;
    let quiet = pauses(loudness, floor);
    let end = loudness.len() as f32 * WINDOW;
    let first = quiet.first().filter(|q| q.0 == 0.0).map_or(0.0, |q| q.1);
    let last = quiet.last().filter(|q| q.1 >= end - WINDOW).map_or(end, |q| q.0);

    let mut words = vec![(first, last); starts.len()];
    for i in 1..starts.len() {
        let turn = (starts[i] + AHEAD).clamp(words[i - 1].0, last);
        let (shortest, after) = if marked(said[i - 1]) { (PAUSE, AFTER) } else { (PAUSE_UNMARKED, AFTER_UNMARKED) };
        let near = |q: &&(f32, f32)| {
            q.1 - q.0 >= shortest && q.1 > turn - BEFORE && q.0 < turn + after && q.0 > words[i - 1].0 && q.1 < last
        };
        // The next words' starts are bounds as well.
        let next = starts.get(i + 1).map_or(last, |s| s + AHEAD + 0.2);
        let pause = quiet.iter().filter(near).filter(|q| q.1 < next).max_by(|a, b| (a.1 - a.0).total_cmp(&(b.1 - b.0)));
        let (stop, start) = pause.copied().unwrap_or((turn, turn));
        words[i - 1].1 = stop;
        words[i].0 = start;
    }
    share_out(&mut words, said);
    words
}

/// Where words run into each other, the model's look alone is off by a tenth
/// of a second now and then, and so is going by the words' length. Halfway
/// between the two is closer than either (measured against forced alignment).
fn share_out(words: &mut [(f32, f32)], said: &[&str]) {
    let mut from = 0;
    for to in 1..=words.len() {
        if to < words.len() && words[to].0 <= words[to - 1].1 {
            continue;
        }
        let all: f32 = said[from..to].iter().map(|w| letters(w)).sum();
        let (start, long) = (words[from].0, words[to - 1].1 - words[from].0);
        let mut before = 0.0;
        for i in from + 1..to {
            before += letters(said[i - 1]);
            let middle = (words[i].0 + start + long * before / all.max(1.0)) / 2.0;
            (words[i - 1].1, words[i].0) = (middle, middle);
        }
        from = to;
    }
}

/// How long a word takes to say, in letters. One spelled out, as in "A K",
/// counts for three.
fn letters(said: &str) -> f32 {
    let parts: Vec<usize> = said.split([' ', '-']).map(|p| p.chars().filter(|c| c.is_alphabetic()).count()).collect();
    let spelled = parts.len() > 1;
    parts.iter().map(|n| if spelled && *n == 1 { 3.0 } else { *n as f32 }).sum()
}

/// The stretches quieter than `floor`, in seconds.
fn pauses(loudness: &[f32], floor: f32) -> Vec<(f32, f32)> {
    let mut pauses: Vec<(usize, usize)> = Vec::new();
    for (i, _) in loudness.iter().enumerate().filter(|(_, l)| **l < floor) {
        match pauses.last_mut() {
            Some(last) if last.1 == i => last.1 = i + 1,
            _ => pauses.push((i, i + 1)),
        }
    }
    pauses.into_iter().map(|(a, b)| (a as f32 * WINDOW, b as f32 * WINDOW)).collect()
}

/// Where `shares` goes from 0 to 1, in frames and parts of one: the step that
/// fits best, then as far into the frames around it as they are still at 0.
fn crossing(shares: &[f32]) -> f32 {
    let mut wrong: f32 = shares.iter().map(|s| 1.0 - s).sum();
    let mut best = (wrong, 0);
    for (i, share) in shares.iter().enumerate() {
        wrong += 2.0 * share - 1.0;
        if wrong < best.0 {
            best = (wrong, i + 1);
        }
    }
    let around = best.1.saturating_sub(1)..(best.1 + 1).min(shares.len());
    around.start as f32 + shares[around].iter().map(|s| 1.0 - s).sum::<f32>()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_step_is_found_between_frames() {
        assert_eq!(crossing(&[0.0, 0.0, 1.0, 1.0]), 2.0);
        assert!((crossing(&[0.0, 0.0, 0.25, 1.0]) - 2.75).abs() < 1e-6);
        // One frame that glances ahead moves nothing.
        assert_eq!(crossing(&[0.0, 0.9, 0.0, 0.0, 0.0, 1.0]), 5.0);
        assert_eq!(crossing(&[1.0, 1.0]), 0.0);
        assert_eq!(crossing(&[0.0, 0.0]), 2.0);
    }

    #[test]
    fn words_follow_one_another_and_a_skipped_one_shows() {
        // Three tokens of two words, then one of a word nobody looked at.
        let looks = vec![0.9, 0.0, 0.0, 0.0, 0.1, 0.8, 0.0, 0.0, 0.0, 0.1, 0.8, 0.05];
        let read = Read { tokens: 4, looks };
        let (starts, surest) = starts(&read, &[0, 0, 1, 2], 3, 0.08);
        assert_eq!(starts.len(), 3);
        assert!((starts[1] - 0.17).abs() < 0.02, "{starts:?}");
        assert!(starts.is_sorted());
        assert!(surest < 0.1);
    }

    #[test]
    fn a_word_after_a_pause_starts_with_its_sound() {
        // Quiet, 0.4 s of speech, 0.3 s of nothing, 0.4 s of speech, quiet.
        let piece = |db: f32, seconds: f32| vec![db; (seconds / WINDOW).round() as usize];
        let loudness = [piece(-90.0, 0.1), piece(-20.0, 0.4), piece(-90.0, 0.3), piece(-20.0, 0.4), piece(-90.0, 0.2)].concat();
        let close = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).abs() < 0.011 && (a.1 - b.1).abs() < 0.011;
        // The model turned to the second word while the pause began.
        let words = settle(&[0.0, 0.36], &["one.", "two."], &loudness);
        assert!(close(words[0], (0.1, 0.5)) && close(words[1], (0.8, 1.2)), "{words:?}");
        // Two words without a pause between them meet, halfway between where
        // the model turned (0.3 s) and an even share of the time (0.65 s).
        let words = settle(&[0.0, 0.11], &["one", "two."], &loudness);
        assert!(close(words[0], (0.1, 0.475)) && close(words[1], (0.475, 1.2)), "{words:?}");
    }

    #[test]
    fn letters_said_one_by_one_take_longer() {
        assert_eq!(["A K", "a", "four.", "forty-three", "M four"].map(letters), [6.0, 1.0, 4.0, 10.0, 7.0]);
    }
}
