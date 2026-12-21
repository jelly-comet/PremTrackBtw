//! What the model writes: asking for it, saving it, and reading it back.
//! Each kind has its own shape, instructions and facts ([`crate::coach`],
//! [`crate::explain`], [`crate::briefing`]). Match reviews are asked for and
//! checked here too, but have a table of their own ([`crate::review`]).

use anyhow::{Context, Result};
#[cfg(feature = "ai")]
use cs2_coach::Depth;
use cs2_store::{SavedReview, Store, TextKey};

use crate::habits::Moment;
use serde::Serialize;
use serde::de::DeserializeOwned;
use serde_json::Value;

#[cfg(feature = "ai")]
use crate::knowledge;
use crate::review::Engine;

/// The shape of an answer.
pub trait Answer: Serialize + DeserializeOwned {
    /// Everything in it that is shown, for the check on its numbers.
    fn texts(&self) -> Vec<&str>;

    /// The rounds it points at, if it points at any: a saved one has their
    /// matches numbered again, as they are numbered now.
    fn moments(&mut self) -> Vec<&mut Moment> {
        Vec::new()
    }
}

/// Which text: of what kind, about whom and what.
#[derive(Debug, Clone)]
pub struct Topic {
    pub kind: &'static str,
    /// Bumped when the prompt, the facts or the shape change.
    pub version: u32,
    pub steamid: u64,
    pub subject: String,
    /// The one match it is about, if it is about one.
    pub match_id: Option<i64>,
    /// When the newest match it is written from was played, if new matches
    /// change it ([`crate::habits::newest`]).
    pub known_until: Option<i64>,
}

/// What the model is asked.
pub struct Request<'a> {
    pub instructions: &'a str,
    pub facts: &'a Value,
    pub schema: Value,
    pub max_tokens: u32,
    /// Whether a capable model also gets the game guide and your notes.
    pub knowledge: bool,
}

/// An answer and where it came from.
#[derive(Debug, Clone)]
pub struct Written<T> {
    pub answer: T,
    /// The name it is saved under; see [`crate::review::model_title`].
    pub model: String,
    /// Unix seconds.
    pub created_at: i64,
    /// Matches played after this are new to it: when the newest match it was
    /// written from was played, else when it was written.
    pub known_until: i64,
    /// Numbers in it that aren't in the facts it was written from.
    pub unsupported: Vec<String>,
}

impl<T: Answer> Written<T> {
    /// One that `model` just wrote from `facts`.
    pub fn new(answer: T, model: String, facts: &Value) -> Self {
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
        let unsupported = cs2_coach::unsupported(answer.texts(), facts);
        let now = now.as_secs() as i64;
        Written { answer, model, created_at: now, known_until: now, unsupported }
    }

    /// One read back from the database, where `kind` names it in errors.
    /// Checked against the facts it was written from: they change as matches are added.
    pub fn read(saved: &SavedReview, model: String, kind: &str) -> Result<Self> {
        let answer = serde_json::from_str(&saved.review).with_context(|| format!("reading the saved {kind}"))?;
        let facts: Value = serde_json::from_str(&saved.facts).with_context(|| format!("reading the saved {kind}'s facts"))?;
        Ok(Written { created_at: saved.created_at, known_until: saved.created_at, ..Self::new(answer, model, &facts) })
    }
}

/// `subject`, kept apart for a store that leaves out some of the player's
/// matches (the app's): it says other things than one with all of them.
pub fn scoped(store: &Store, steamid: u64, subject: &str) -> Result<String> {
    Ok(if store.left_out(steamid)? > 0 { format!("premier/{subject}") } else { subject.into() })
}

/// Ask `engine`, which is loaded for this one answer and unloaded again. A
/// new seed each time gives a different answer to the same request.
pub fn ask<T: DeserializeOwned>(engine: &Engine, request: &Request, on_text: impl FnMut(&str)) -> Result<T> {
    Session::load(engine)?.ask(request, on_text)
}

/// A loaded model, for several requests in a row. Holds its memory until dropped.
#[cfg(feature = "ai")]
pub struct Session {
    coach: cs2_coach::Coach,
    depth: Depth,
}

#[cfg(feature = "ai")]
impl Session {
    pub fn load(engine: &Engine) -> Result<Session> {
        let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().subsec_nanos();
        let options = cs2_coach::Options { seed, context: engine.context, ..Default::default() };
        Ok(Session { coach: cs2_coach::Coach::load(&engine.path, options)?, depth: engine.depth })
    }

    /// Whether the model can read `r` and answer it: its instructions and
    /// facts fit the context.
    pub fn fits(&self, r: &Request) -> Result<bool> {
        self.coach.fits(r.instructions, r.facts, r.max_tokens)
    }

    pub fn ask<T: DeserializeOwned>(&self, r: &Request, on_text: impl FnMut(&str)) -> Result<T> {
        let reference = match self.depth {
            Depth::Full if r.knowledge => Some(knowledge::reference(&crate::local::knowledge_dir()?)),
            _ => None,
        };
        self.coach.answer(r.instructions, r.facts, reference.as_deref(), &r.schema, r.max_tokens, on_text)
    }
}

/// Without llama.cpp there is none to load.
#[cfg(not(feature = "ai"))]
pub enum Session {}

#[cfg(not(feature = "ai"))]
impl Session {
    pub fn load(_: &Engine) -> Result<Session> {
        anyhow::bail!("{}", crate::review::NO_LLAMA)
    }

    pub fn fits(&self, _: &Request) -> Result<bool> {
        match *self {}
    }

    pub fn ask<T: DeserializeOwned>(&self, _: &Request, _: impl FnMut(&str)) -> Result<T> {
        match *self {}
    }
}

/// The text `engine` already wrote on `topic`, if it is saved.
pub fn saved<T: Answer>(store: &Store, topic: &Topic, engine: &Engine) -> Result<Option<Written<T>>> {
    let (model, version) = (engine.key(), topic.version.to_string());
    let Some(saved) = store.text(key(topic, &model, &version))? else { return Ok(None) };
    let mut written: Written<T> = Written::read(&saved.saved, model, topic.kind)?;
    written.known_until = saved.known_until.unwrap_or(written.created_at);
    let moments = written.answer.moments();
    if !moments.is_empty() {
        Moment::renumber(moments, &store.match_ids(topic.steamid)?);
    }
    Ok(Some(written))
}

/// Have `engine` write on `topic`, and save it once `finish` has checked it.
pub fn write<T: Answer>(
    store: &Store,
    topic: &Topic,
    engine: &Engine,
    request: &Request,
    finish: impl FnOnce(&mut T),
    on_text: impl FnMut(&str),
) -> Result<Written<T>> {
    let mut answer: T = ask(engine, request, on_text)?;
    finish(&mut answer);
    let (model, version) = (engine.key(), topic.version.to_string());
    let (text, facts) = (serde_json::to_string(&answer)?, request.facts.to_string());
    store.save_text(key(topic, &model, &version), topic.match_id, topic.known_until, &text, &facts)?;
    let written = Written::new(answer, model, request.facts);
    Ok(Written { known_until: topic.known_until.unwrap_or(written.created_at), ..written })
}

fn key<'a>(topic: &'a Topic, model: &'a str, version: &'a str) -> TextKey<'a> {
    TextKey { kind: topic.kind, steamid: topic.steamid, subject: &topic.subject, model, version }
}
