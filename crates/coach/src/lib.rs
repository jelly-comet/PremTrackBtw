//! AI match reviews: the shape of a review, the prompts that ask for one, and
//! (with the `local` feature) a model run in-process with llama.cpp to write it.
//!
//! The model never sees a demo. It gets facts the analysis already worked out
//! (see `cs2a review --facts`) and has to pick what matters and say it well.
//! Its answer is forced into the [`Review`] shape, so it always parses.

#[cfg(feature = "local")]
mod engine;
mod review;

#[cfg(feature = "local")]
pub use engine::{Coach, Options};
pub use review::{Depth, Focus, PROMPT_VERSION, Review, Rewatch, instructions, prompt, schema, unsupported_numbers};
