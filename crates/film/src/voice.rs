//! Speaks the lines: a coach's voice, made on the processor.
//!
//! The speech is Phonon 31m English's, by Gradium (weights and voices under
//! Apache-2.0), run by their `ptts` crate (MIT or Apache-2.0). It reads text
//! as written, no phoneme dictionary in between; [`pronounce`] writes out
//! what it would stumble on. It doesn't say when each word is spoken, so
//! [`timing`] looks at which word the model was reading as it spoke, which
//! also tells a take with a word left out from a good one.

mod files;
mod level;
pub mod pronounce;
mod timing;

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicUsize, Ordering};

use anyhow::{Context, Result, bail};
use ptts::flow_lm::{NormalRng, StepInput};
use ptts::plan::{EosPolicy, frame_budget, seq_budget};
use ptts::tts_model::{TTSConfig, TTSModel};
use xn::quantized::Q80F32;
use xn::{CPU, CpuDevice, Tensor};

use crate::plan::Mono;
pub use files::{fetch, installed};
use pronounce::Word;
use timing::Reader;

type Numbers = Tensor<f32, CpuDevice>;

/// How many tokens are said in one breath. Longer text is cut at a sentence's
/// end: the voice was taught on about this much at a time.
const BREATH_TOKENS: usize = 60;
/// Between two breaths, in seconds.
const BREATH_PAUSE: f32 = 0.28;
/// How lively: the model's own choice. Higher is more varied, and slips more.
const TEMPERATURE: f32 = 0.8;
/// How many times a line is tried when a word was swallowed.
const TAKES: u64 = 4;
/// How sure a take has to be of its least sure word.
const GOOD_TAKE: f32 = 0.35;

/// Who speaks. None is a real, named person: they are voices of Phonon's
/// catalogue, which gives them these names.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Coach {
    /// American, high in energy, pushes and encourages.
    #[default]
    Russell,
    /// American, modern, confident and friendly.
    Harper,
    /// British, young and punchy.
    Alfie,
}

impl Coach {
    pub const ALL: [Coach; 3] = [Coach::Russell, Coach::Harper, Coach::Alfie];

    pub fn name(self) -> &'static str {
        match self {
            Coach::Russell => "russell",
            Coach::Harper => "harper",
            Coach::Alfie => "alfie",
        }
    }
}

/// Something said.
#[derive(Debug, Clone)]
pub struct Speech {
    pub sound: Mono,
    /// `(start, end, word)` in seconds, the words as they were given.
    pub words: Vec<(f32, f32, String)>,
}

pub struct Voice {
    model: TTSModel<Q80F32>,
    tokenizer: tokenizers::Tokenizer,
    reader: Reader,
    /// The coach's voice, as the model's prompt.
    prompt: Numbers,
    frame_rate: f64,
}

/// What the model takes text through; ours, to know each token's word.
struct NoTokenizer;

impl ptts::Tokenizer for NoTokenizer {
    fn encode(&self, _: &str) -> xn::Result<Vec<u32>> {
        xn::bail!("text goes in as tokens")
    }

    fn decode(&self, _: &[u32]) -> xn::Result<String> {
        xn::bail!("text goes in as tokens")
    }
}

/// One try at a breath of text: the model's sound codes, and where in them
/// each word is.
struct Take {
    codes: Numbers,
    /// When the model turned to each word, in seconds from the take's start.
    starts: Vec<f32>,
    /// From 0 to 1: how closely the model read its least read word.
    surest: f32,
}

impl Voice {
    /// The default coach, from the files [`fetch`] put in `dir`.
    pub fn load(dir: &Path) -> Result<Voice> {
        Voice::load_coach(dir, Coach::default())
    }

    pub fn load_coach(dir: &Path, coach: Coach) -> Result<Voice> {
        if !installed(dir) {
            bail!("the coach's voice isn't downloaded yet");
        }
        let config = std::fs::read(dir.join(files::CONFIG)).context("reading the voice's settings")?;
        let config: TTSConfig = serde_json::from_slice(&config).context("reading the voice's settings")?;
        let weights = ptts::loader::load_weights::<Q80F32>(&dir.join(files::WEIGHTS), &CPU)?;
        let model = TTSModel::load(&weights, Box::new(NoTokenizer), &config, &HashMap::new())?;
        let file = dir.join(format!("{}.safetensors", coach.name()));
        let prompt =
            ptts::loader::load_voice_emb(&file, config.embeddings_ext.as_deref(), model.speaker_proj(), &CPU)?;
        let tokenizer = tokenizers::Tokenizer::from_file(dir.join(files::TOKENIZER))
            .map_err(|e| anyhow::anyhow!("reading the voice's vocabulary: {e}"))?;
        let reader = Reader::load(&weights, &config)?;
        Ok(Voice { model, tokenizer, reader, prompt, frame_rate: config.mimi.frame_rate })
    }

    /// Say `spoken`, a line of a sentence or two. The words come back as they
    /// were written, so captions can be given as they are shown: "AK" and
    /// "1v3" are said the way players do ([`pronounce`]). On one computer the
    /// same text always sounds the same.
    pub fn say(&self, spoken: &str) -> Result<Speech> {
        self.say_all(&[spoken])?.pop().context("nothing was said")
    }

    /// Say several lines at once, one on each core: that takes far less time
    /// than one after the other, as a line has little to share out.
    pub fn say_all<S: AsRef<str> + Sync>(&self, lines: &[S]) -> Result<Vec<Speech>> {
        let next = AtomicUsize::new(0);
        let said: Vec<Mutex<Option<Result<Speech>>>> = lines.iter().map(|_| Mutex::new(None)).collect();
        // The model's own threads: what it does inside them it does alone.
        xn::threadpool::dispatch(|_, _| {
            loop {
                let at = next.fetch_add(1, Ordering::Relaxed);
                let Some(line) = lines.get(at) else { break };
                let speech = self.line(line.as_ref());
                *said[at].lock().unwrap_or_else(|e| e.into_inner()) = Some(speech);
            }
        });
        said.into_iter()
            .map(|s| s.into_inner().unwrap_or_else(|e| e.into_inner()).context("a line was not said")?)
            .collect()
    }

    fn line(&self, spoken: &str) -> Result<Speech> {
        let words = pronounce::words(spoken);
        if words.is_empty() {
            bail!("nothing to say in {spoken:?}");
        }
        let rate = self.model.sample_rate() as u32;
        let mut speech = Speech { sound: Mono { rate, samples: Vec::new() }, words: Vec::new() };
        for breath in self.breaths(&words)? {
            if !speech.words.is_empty() {
                let pause = (BREATH_PAUSE * rate as f32) as usize;
                speech.sound.samples.extend(std::iter::repeat_n(0.0, pause));
            }
            let from = speech.sound.samples.len() as f32 / rate as f32;
            let said = self.breath(breath)?;
            speech.sound.samples.extend(said.sound.samples);
            speech.words.extend(said.words.into_iter().map(|(start, end, w)| (from + start, from + end, w)));
        }
        Ok(speech)
    }

    /// The words in pieces of whole sentences, each short enough to be said
    /// in one go. A sentence is never cut.
    fn breaths<'a>(&self, words: &'a [Word]) -> Result<Vec<&'a [Word]>> {
        let mut breaths: Vec<&[Word]> = Vec::new();
        let (mut from, mut filled) = (0, 0);
        let mut start = 0;
        for end in 1..=words.len() {
            if end < words.len() && !words[end - 1].said.ends_with(['.', '!', '?']) {
                continue;
            }
            let tokens = self.tokens(&words[start..end])?.0.len();
            if filled > 0 && filled + tokens > BREATH_TOKENS {
                breaths.push(&words[from..start]);
                (from, filled) = (start, 0);
            }
            filled += tokens;
            start = end;
        }
        breaths.push(&words[from..]);
        Ok(breaths)
    }

    /// The tokens the model reads for `words`, and the word of each.
    fn tokens(&self, words: &[Word]) -> Result<(Vec<u32>, Vec<usize>)> {
        let mut text = String::new();
        let mut starts = Vec::new();
        for word in words {
            if !text.is_empty() {
                text.push(' ');
            }
            starts.push(text.len());
            text.push_str(&word.said);
        }
        // Taught on written text: a capital first, and a mark at the end.
        if let Some(first) = text.get(..1).map(str::to_uppercase) {
            text.replace_range(..1, &first);
        }
        if text.ends_with(char::is_alphanumeric) {
            text.push('.');
        }
        let encoded = self.tokenizer.encode(text, false).map_err(|e| anyhow::anyhow!("reading a line: {e}"))?;
        // A token may take the space before its word along: go by its end.
        let word_at = |end: usize| starts.partition_point(|s| *s < end).saturating_sub(1);
        let of = encoded.get_offsets().iter().map(|(_, end)| word_at(*end)).collect();
        Ok((encoded.get_ids().to_vec(), of))
    }

    /// Say one breath's worth: the best of a few takes, if the first has a
    /// word missing.
    fn breath(&self, words: &[Word]) -> Result<Speech> {
        let (tokens, of) = self.tokens(words)?;
        let mut best: Option<Take> = None;
        for seed in 0..TAKES {
            let take = self.take(&tokens, &of, words.len(), seed)?;
            if best.as_ref().is_none_or(|b| take.surest > b.surest) {
                best = Some(take);
            }
            if best.as_ref().is_some_and(|b| b.surest >= GOOD_TAKE) {
                break;
            }
        }
        let take = best.context("no take")?;
        let samples = self.model.decode_latent(&take.codes, &mut self.model.init_mimi_state(1)?)?.to_vec()?;
        let sound = Mono { rate: self.model.sample_rate() as u32, samples };
        let paused = |w: &Word| w.said.ends_with(['.', ',', '!', '?']);
        let marks: Vec<bool> = words.iter().map(paused).collect();
        let times = timing::settle(&take.starts, &marks, &level::loudness(&sound));
        let words = times.into_iter().zip(words).map(|(at, w)| (at.0, at.1, w.written.clone())).collect();
        Ok(level::finish(Speech { sound, words }))
    }

    fn take(&self, tokens: &[u32], of: &[usize], words: usize, seed: u64) -> Result<Take> {
        let budget = frame_budget(tokens.len(), self.frame_rate);
        let mut state = self.model.init_flow_lm_state(1, seq_budget(tokens.len(), budget))?;
        self.model.prompt_audio(&mut state, &self.prompt)?;
        self.model.prompt_text_and_bos(&mut state, tokens)?;
        let mut rng = NormalRng::new(TEMPERATURE, seed)?;
        // A few frames more than the model asks for, more for few words: it
        // sometimes stops on the last sound.
        let mut stop = EosPolicy::new(if words <= 4 { 3 } else { 2 });
        let mut frames: Vec<Numbers> = Vec::new();
        for _ in 0..budget {
            let input = frames.last().map_or(StepInput::Bos { batch: 1 }, StepInput::Latent);
            let (frame, last) = self.model.generate_step(&mut state, input, &mut rng)?;
            frames.push(frame);
            if stop.should_stop(last) {
                break;
            }
        }
        let codes = Tensor::cat(&frames.iter().collect::<Vec<_>>(), 1)?;
        let read = self.reader.read(&self.model, &self.prompt, tokens, &codes)?;
        let (starts, surest) = timing::starts(&read, of, words, 1.0 / self.frame_rate as f32);
        // Cut off by the budget: it rambled.
        let surest = if stop.saw_eos() { surest } else { 0.0 };
        Ok(Take { codes, starts, surest })
    }
}
