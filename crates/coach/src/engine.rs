//! Loading a GGUF model and generating text that follows a JSON schema.

use std::num::NonZeroU32;
use std::path::Path;
use std::sync::{Mutex, MutexGuard};

use anyhow::{Context, Result, anyhow, bail};
use llama_cpp_2::context::params::{KvCacheType, LlamaContextParams};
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
    /// The most tokens a prompt and its answer may take together. Each
    /// answer gets a context just big enough for its prompt and longest
    /// answer, so a short prompt doesn't take the memory of a long one.
    pub context: u32,
    pub temperature: f32,
    pub seed: u32,
}

impl Default for Options {
    fn default() -> Self {
        Options { gpu_layers: 999, context: crate::DEFAULT_CONTEXT, temperature: 0.4, seed: 1 }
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
            .with_context(|| {
                format!(
                    "couldn't load the model {}: it may not fit the graphics card's free memory, \
                     or not be a model this llama.cpp can read",
                    model.display()
                )
            })?;
        Ok(Coach { model, backend, options, _only_one: only_one })
    }

    /// Whether this build can put the model on a GPU.
    pub fn gpu(&self) -> bool {
        self.backend.supports_gpu_offload()
    }

    /// The most tokens a prompt and its answer may take together: the
    /// configured limit, or less if the model was trained on a shorter context.
    pub fn context(&self) -> u32 {
        match self.trained_context() {
            0 => self.options.context,
            trained => self.options.context.min(trained),
        }
    }

    /// The longest context the model was trained on, in tokens.
    pub fn trained_context(&self) -> u32 {
        self.model.n_ctx_train()
    }

    /// How many tokens `text` takes, as plain text.
    pub fn count_tokens(&self, text: &str) -> usize {
        self.model.vocab().tokenize(text.as_bytes(), false, false).len()
    }

    /// Have the model answer a tiny request in JSON, to show that this build
    /// of llama.cpp can run it: its chat template works and it follows a
    /// schema.
    pub fn smoke_test(&self) -> Result<()> {
        let schema = serde_json::json!({
            "type": "object",
            "properties": { "answer": { "type": "string", "maxLength": 40 } },
            "required": ["answer"],
            "additionalProperties": false,
        });
        let answer = self.generate_json(
            "Reply with a JSON object whose `answer` is a short greeting to a Counter-Strike player.",
            &schema,
            64,
            |_| {},
        )?;
        let parsed: serde_json::Value = serde_json::from_str(&answer).context("the answer wasn't JSON")?;
        if !parsed["answer"].is_string() {
            bail!("the answer didn't follow the schema: {answer}");
        }
        Ok(())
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

    /// Answer `prompt` with JSON matching `schema`, in at most `max_tokens`.
    /// `on_text` gets the answer piece by piece as it is written.
    pub fn generate_json(
        &self,
        prompt: &str,
        schema: &serde_json::Value,
        max_tokens: u32,
        mut on_text: impl FnMut(&str),
    ) -> Result<String> {
        let o = &self.options;
        let vocab = self.model.vocab();

        let bos = String::from_utf8_lossy(&vocab.token_to_piece(vocab.bos(), true, None)).into_owned();
        let text = self.chat_prompt(prompt, &bos)?;
        // Most templates write the start-of-text token themselves; add it only if this one didn't.
        let add_bos = bos.is_empty() || !text.starts_with(&bos);
        let tokens = vocab.tokenize(text.as_bytes(), add_bos, true);
        let budget = tokens.len() as u32 + max_tokens;
        if budget > self.context() {
            bail!(
                "the prompt is {} tokens, which with a {max_tokens}-token answer doesn't fit the {}-token context",
                tokens.len(),
                self.context()
            );
        }

        // Models with sliding-window attention (Gemma) look back only a short
        // window in most layers. llama.cpp still caches the whole context for
        // those layers unless told not to, which only pays when a cached prompt
        // is reused, and we never reuse one. For Gemma 4 12B at a full
        // review's size that's gigabytes of video memory.
        //
        // The cache is kept in 8 bits instead of 16, which halves its memory
        // for a barely measurable change in the answer, and the prompt is
        // read 256 tokens at a time instead of 512. With both, Gemma 4 12B
        // (3-bit) writes a full review in 6.7 GB of video memory instead of
        // 7.3, which is what lets it run on an 8 GB card next to a desktop.
        //
        // llama.cpp refuses an 8-bit cache for models whose attention heads
        // aren't a multiple of its 32-value blocks; those get the usual 16 bits.
        let params = |cache: Option<KvCacheType>| {
            let params = LlamaContextParams::default()
                .with_n_ctx(NonZeroU32::new(budget))
                .with_n_batch(budget)
                .with_n_ubatch(256)
                .with_swa_full(false);
            match cache {
                Some(cache) => params.with_type_k(cache).with_type_v(cache),
                None => params,
            }
        };
        let ctx = match self.model.new_context(&self.backend, params(Some(KvCacheType::Q8_0))) {
            Ok(ctx) => Ok(ctx),
            Err(_) => self.model.new_context(&self.backend, params(None)),
        };
        let mut ctx = ctx.with_context(|| {
            format!(
                "couldn't make room for {budget} tokens: the graphics card may be out of memory \
                 (a smaller context size or a smaller model needs less)"
            )
        })?;

        let grammar = json_schema_to_grammar(&schema.to_string()).context("bad JSON schema")?;
        let mut rules = LlamaSampler::grammar(&self.model, &grammar, "root").context("bad grammar")?;
        let mut pick = LlamaSampler::chain_simple([
            LlamaSampler::temp(o.temperature),
            LlamaSampler::top_p(0.95, 1),
            LlamaSampler::dist(o.seed),
        ]);

        let mut batch = LlamaBatch::new(tokens.len(), 1);
        let last = tokens.len() - 1;
        for (i, token) in tokens.iter().enumerate() {
            batch.add(*token, i as i32, &[0], i == last)?;
        }
        ctx.decode(&mut batch)
            .context("the model failed on the prompt; the graphics card may be out of memory")?;

        let mut answer = String::new();
        // Bytes of a character split across tokens, held back until it is whole.
        let mut pending: Vec<u8> = Vec::new();
        let first = tokens.len() as i32;
        let mut finished = false;
        for position in first..first + max_tokens as i32 {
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
            return Err(anyhow!("the answer was cut off after {max_tokens} tokens"));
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
