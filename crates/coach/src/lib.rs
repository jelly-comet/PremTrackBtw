//! AI match reviews written by a local model, run in-process with llama.cpp.
//!
//! The model never sees a demo. It gets a short list of facts the analysis
//! already worked out (see `cs2a review --facts`) and only has to pick what
//! matters and say it well. Its answer is forced into the [`Review`] shape by
//! a grammar, so it always parses.

mod engine;
mod review;

pub use engine::{Coach, Options};
pub use review::{Focus, PROMPT_VERSION, Review, prompt, schema, unsupported_numbers};
