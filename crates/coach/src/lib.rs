//! AI match reviews: the shape of a review, the prompts that ask for one, and
//! (with the `local` feature) a model run in-process with llama.cpp to write it.
//!
//! The model never sees a demo. It gets facts the analysis already worked out
//! (see `prem-track-btw review --facts`) and has to pick what matters and say it well.
//! Its answer is forced into the [`Review`] shape, so it always parses.

#[cfg(feature = "local")]
mod engine;
mod review;

#[cfg(feature = "local")]
pub use engine::{Coach, Options};
pub use review::{Depth, Focus, PROMPT_VERSION, Review, Rewatch, instructions, max_tokens, prompt, schema, unsupported};

/// The longest prompt and answer together, in tokens, unless set otherwise.
/// A full review's prompt comes to 7,000 tokens for a short match and 12,700
/// for a 30-round one with 24 deaths (about 300 more a round); 32k leaves
/// room for overtime, long matches and coaching notes.
pub const DEFAULT_CONTEXT: u32 = 32768;
