//! Settings for AI reviews, shared by `prem-track-btw review` and the app:
//! `~/.config/prem-track-btw/ai.toml`. Written by the app's preferences and
//! `prem-track-btw model default`; it can be edited by hand.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

pub use cs2_coach::DEFAULT_CONTEXT;
/// The context sizes offered in the app, smallest first.
pub const CONTEXTS: [u32; 4] = [24576, 32768, 65536, 131072];

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// The model reviews are written with when none is named: a known
    /// model's name (`prem-track-btw model list`) or a `.gguf` file. Unset: the best
    /// installed model.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub default_model: Option<String>,
    /// The longest prompt and answer together, in tokens. More leaves more
    /// room for knowledge files and takes more video memory while a review
    /// is written. Unset: [`DEFAULT_CONTEXT`].
    #[serde(skip_serializing_if = "Option::is_none")]
    pub context: Option<u32>,
    /// Model files of your own, wherever they are.
    #[serde(rename = "model", skip_serializing_if = "Vec::is_empty")]
    pub models: Vec<CustomModel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CustomModel {
    pub path: PathBuf,
    /// Whether it gets the full review (every round and death, like the
    /// known Gemma models) instead of the brief one. Only for capable models,
    /// such as Gemma 4 E4B or bigger: weaker ones lose track of the facts.
    #[serde(default)]
    pub full: bool,
}

impl Config {
    pub fn path() -> Result<PathBuf> {
        Ok(crate::local::config_dir()?.join("ai.toml"))
    }

    /// The settings saved at [`Config::path`]; the defaults if there are none.
    pub fn load() -> Result<Config> {
        Self::load_from(&Self::path()?)
    }

    pub fn load_from(path: &Path) -> Result<Config> {
        match std::fs::read_to_string(path) {
            Ok(text) => toml::from_str(&text).with_context(|| format!("reading {}", path.display())),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Config::default()),
            Err(e) => Err(e).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path()?)
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        let text = format!(
            "# Settings for prem-track-btw's AI reviews, written by the app and `prem-track-btw model default`.\n\n{}",
            toml::to_string(self)?
        );
        cs2_fetch::config::write_private(path, text.as_bytes())
    }

    pub fn context(&self) -> u32 {
        self.context.unwrap_or(DEFAULT_CONTEXT)
    }

    /// The custom model at `path`, if it is one.
    pub fn custom(&self, path: &Path) -> Option<&CustomModel> {
        self.models.iter().find(|m| m.path == path)
    }

    /// Add a model file, or change whether it gets the full review.
    pub fn add_model(&mut self, path: PathBuf, full: bool) {
        match self.models.iter_mut().find(|m| m.path == path) {
            Some(model) => model.full = full,
            None => self.models.push(CustomModel { path, full }),
        }
    }

    /// Stop using the known model `name` by default, if it is the default.
    /// True if it was.
    pub fn forget_default(&mut self, name: &str) -> bool {
        let was = self.default_model.as_deref().is_some_and(|d| d.eq_ignore_ascii_case(name));
        if was {
            self.default_model = None;
        }
        was
    }

    /// Forget a model file (the file itself stays), and stop using it by default.
    pub fn remove_model(&mut self, path: &Path) {
        self.models.retain(|m| m.path != path);
        if self.default_model.as_deref().is_some_and(|d| Path::new(d) == path) {
            self.default_model = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_defaults_when_missing() -> Result<()> {
        let dir = std::env::temp_dir().join(format!("cs2-ai-config-{}", std::process::id()));
        let path = dir.join("ai.toml");
        assert_eq!(Config::load_from(&path)?, Config::default());
        assert_eq!(Config::default().context(), DEFAULT_CONTEXT);

        let mut config = Config { default_model: Some("/models/mine.gguf".into()), context: Some(65536), ..Default::default() };
        config.add_model("/models/mine.gguf".into(), false);
        config.add_model("/models/mine.gguf".into(), true);
        config.add_model("/models/other.gguf".into(), false);
        config.save_to(&path)?;
        let back = Config::load_from(&path)?;
        assert_eq!(back, config);
        assert!(back.custom(Path::new("/models/mine.gguf")).is_some_and(|m| m.full), "added once, then changed");

        config.remove_model(Path::new("/models/mine.gguf"));
        assert_eq!((config.models.len(), config.default_model), (1, None), "no longer the default either");
        std::fs::remove_dir_all(dir)?;
        Ok(())
    }
}
