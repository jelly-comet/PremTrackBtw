//! Loading a GGUF model and generating text that follows a JSON schema.

use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result, anyhow, bail};
use llama_cpp_2::context::params::LlamaContextParams;
use llama_cpp_2::llama_backend::LlamaBackend;
use llama_cpp_2::llama_batch::LlamaBatch;
use llama_cpp_2::model::params::LlamaModelParams;
use llama_cpp_2::model::{LlamaChatMessage, LlamaModel};
use llama_cpp_2::sampling::LlamaSampler;
use llama_cpp_2::token::LlamaToken;
use llama_cpp_2::token::data::LlamaTokenData;
use llama_cpp_2::token::data_array::LlamaTokenDataArray;
use llama_cpp_2::{LogOptions, json_schema_to_grammar, send_logs_to_tracing};

#[derive(Debug, Clone)]
pub struct Options {
    /// Layers to run on the GPU. The default puts the whole model there;
    /// builds without a GPU backend ignore it.
    pub gpu_layers: u32,
    /// Context size in tokens: the prompt plus the answer must fit.
    pub context: u32,
    /// Longest answer, in tokens.
    pub max_tokens: u32,
    pub temperature: f32,
    pub seed: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options { gpu_layers: 999, context: 8192, max_tokens: 900, temperature: 0.4, seed: 1 }
    }
}

impl Options {
    /// Room for a review of `depth`. A full one gets every round and death,
    /// which with its instructions comes to 7,000 tokens for a short match and
    /// 12,700 for a 30-round one with 24 deaths (about 300 more a round), and
    /// a much longer answer. 32k leaves room for overtime and long matches;
    /// Gemma 4 12B (4-bit) then takes about 8 GB of video memory.
    pub fn for_depth(depth: crate::Depth) -> Self {
        match depth {
            crate::Depth::Brief => Options::default(),
            crate::Depth::Full => Options { context: 32768, max_tokens: 4000, ..Options::default() },
        }
    }
}

/// A loaded model, holding several GB of memory until it is dropped.
/// llama.cpp allows one backend per process, so there is only ever one
/// `Coach`: loading a second waits until the first is dropped.
pub struct Coach {
    // Dropped in this order: the model before the backend it lives in, and
    // the lock last, so the next `load` finds llama.cpp fully shut down.
    model: LlamaModel,
    backend: LlamaBackend,
    options: Options,
    _only_one: MutexGuard<'static, ()>,
}

/// Held by the one `Coach` that exists; a second `load` waits for it.
static ONLY_ONE: Mutex<()> = Mutex::new(());

impl Coach {
    pub fn load(model: &Path, options: Options) -> Result<Self> {
        if !model.is_file() {
            bail!("no model file at {}", model.display());
        }
        let only_one = ONLY_ONE.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        // llama.cpp is chatty on stderr; route it to tracing (RUST_LOG=llama_cpp_2=info shows it).
        send_logs_to_tracing(LogOptions::default());
        let backend = LlamaBackend::init().context("couldn't start llama.cpp")?;
        let params = LlamaModelParams::default().with_n_gpu_layers(options.gpu_layers);
        let model = LlamaModel::load_from_file(&backend, model, &params)
            .with_context(|| format!("couldn't load the model {}", model.display()))?;
        Ok(Coach { model, backend, options, _only_one: only_one })
    }

    /// Whether this build can put the model on a GPU.
    pub fn gpu(&self) -> bool {
        self.backend.supports_gpu_offload()
    }

    /// `prompt` as one user message in the model's own chat format, ready for
    /// the answer. The format is a Jinja template stored in the model file;
    /// llama.cpp's built-in matcher only knows older models, so render it here
    /// and fall back to the built-in one.
    fn chat_prompt(&self, prompt: &str, bos: &str) -> Result<String> {
        let template = self.model.chat_template(None).context("the model has no chat template")?;
        let rendered = (|| -> Result<String> {
            let mut env = minijinja::Environment::new();
            // What Python's Jinja does for Hugging Face chat templates.
            env.set_syntax(
                minijinja::syntax::SyntaxConfig::builder().trim_blocks(true).lstrip_blocks(true).build()?,
            );
            env.set_unknown_method_callback(minijinja_contrib::pycompat::unknown_method_callback);
            env.add_function("raise_exception", |message: String| -> Result<String, minijinja::Error> {
                Err(minijinja::Error::new(minijinja::ErrorKind::InvalidOperation, message))
            });
            Ok(env.template_from_str(template.to_str()?)?.render(minijinja::context! {
                messages => [minijinja::context! { role => "user", content => prompt }],
                add_generation_prompt => true,
                enable_thinking => false,
                bos_token => bos,
            })?)
        })();
        match rendered {
            Ok(text) => Ok(text),
            Err(jinja) => {
                let message = LlamaChatMessage::new("user".into(), prompt.into())?;
                self.model
                    .apply_chat_template(&template, &[message], true)
                    .map_err(|_| jinja.context("couldn't apply the model's chat template"))
            }
        }
    }

    /// Answer `prompt` with JSON matching `schema`. `on_text` gets the answer
    /// piece by piece as it is written.
    pub fn generate_json(
        &self,
        prompt: &str,
        schema: &serde_json::Value,
        mut on_text: impl FnMut(&str),
    ) -> Result<String> {
        let o = &self.options;
        let vocab = self.model.vocab();

        let bos = String::from_utf8_lossy(&vocab.token_to_piece(vocab.bos(), true, None)).into_owned();
        let text = self.chat_prompt(prompt, &bos)?;
        // Most templates write the start-of-text token themselves; add it only if this one didn't.
        let add_bos = bos.is_empty() || !text.starts_with(&bos);
        let tokens = vocab.tokenize(text.as_bytes(), add_bos, true);
        let budget = tokens.len() + o.max_tokens as usize;
        if budget > o.context as usize {
            bail!(
                "the prompt is {} tokens, which with a {}-token answer doesn't fit the {}-token context",
                tokens.len(),
                o.max_tokens,
                o.context
            );
        }

        // Models with sliding-window attention (Gemma) look back only a short
        // window in most layers. llama.cpp still caches the whole context for
        // those layers unless told not to, which only pays when a cached prompt
        // is reused, and we never reuse one. For Gemma 4 12B at 16k tokens
        // that's gigabytes of video memory.
        let params = LlamaContextParams::default()
            .with_n_ctx(NonZeroU32::new(o.context))
            .with_n_batch(o.context)
            .with_swa_full(false);
        let mut ctx = self.model.new_context(&self.backend, params).context("couldn't create a context")?;

        let grammar = json_schema_to_grammar(&schema.to_string()).context("bad JSON schema")?;
        let mut rules = LlamaSampler::grammar(&self.model, &grammar, "root").context("bad grammar")?;
        let mut pick = LlamaSampler::chain_simple([
            LlamaSampler::temp(o.temperature),
            LlamaSampler::top_p(0.95, 1),
            LlamaSampler::dist(o.seed),
        ]);

        let mut batch = LlamaBatch::new(o.context as usize, 1);
        let last = tokens.len() - 1;
        for (i, token) in tokens.iter().enumerate() {
            batch.add(*token, i as i32, &[0], i == last)?;
        }
        ctx.decode(&mut batch).context("the model failed on the prompt")?;

        let mut answer = String::new();
        // Bytes of a character split across tokens, held back until it is whole.
        let mut pending: Vec<u8> = Vec::new();
        let first = tokens.len() as i32;
        let mut finished = false;
        for position in first..first + o.max_tokens as i32 {
            let token = next_token(&ctx.token_data_array_ith(batch.n_tokens() - 1), &mut rules, &mut pick)?;
            rules.accept(token);
            if vocab.is_eog(token) {
                finished = true;
                break;
            }
            pending.extend(vocab.token_to_piece(token, false, None));
            let whole = match std::str::from_utf8(&pending) {
                Ok(s) => s.len(),
                Err(e) => e.valid_up_to(),
            };
            if whole > 0 {
                let piece = std::str::from_utf8(&pending[..whole]).expect("checked above");
                on_text(piece);
                answer.push_str(piece);
                pending.drain(..whole);
            }
            batch.clear();
            batch.add(token, position, &[0], true)?;
            ctx.decode(&mut batch).context("the model failed while answering")?;
        }
        if !finished {
            return Err(anyhow!("the answer was cut off after {} tokens", o.max_tokens));
        }
        Ok(answer)
    }
}

/// Pick the next token from `candidates` so that it follows the grammar.
///
/// Checking every token in the vocabulary against the grammar costs more
/// than running the model, so pick freely first: the model almost always
/// wants a token the grammar allows, and checking that one token is cheap.
/// Only when it doesn't are all candidates filtered.
fn next_token(
    candidates: &LlamaTokenDataArray,
    rules: &mut LlamaSampler,
    pick: &mut LlamaSampler,
) -> Result<LlamaToken> {
    let free = candidates.clone().with_sampler(pick).selected_token().context("no token to pick")?;
    let mut check = LlamaTokenDataArray::new(vec![LlamaTokenData::new(free, 1.0, 0.0)], false);
    check.apply_sampler(rules);
    if check.data.first().is_some_and(|t| t.logit().is_finite()) {
        return Ok(free);
    }
    candidates
        .clone()
        .with_sampler(rules)
        .with_sampler(pick)
        .selected_token()
        .context("the grammar allows no token here")
}
