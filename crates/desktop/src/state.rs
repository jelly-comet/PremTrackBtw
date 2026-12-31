//! What the whole app shares: the settings, your account, and everything read
//! from the match database. A read is kept until the next reload, so pages
//! that need the same data wait for the same read.

use std::collections::HashMap;
use std::future::Future;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::time::Duration;

use anyhow::{Result, anyhow};
use cs2_analysis::duels::Duels;
use cs2_cli::local::Gpu;
use cs2_cli::models::{self, Model};
use cs2_cli::skills::Report;
use cs2_coach::Rewatch;
use cs2_store::Store;
use cs2_view::data::{self, Group, Summary};
use cs2_view::settings::Settings;
use futures::FutureExt as _;
use gpui_kit::{AnyElement, App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, SharedString, Task, WeakEntity};

use crate::films::Films;
use crate::sync::Syncing;
use crate::ui;

/// How often the app checks whether something else, such as `prem-track-btw
/// fetch`, wrote to the database.
const WATCH_EVERY: Duration = Duration::from_secs(1);
/// How long to wait before a moment's time that couldn't be read is asked for
/// again.
const CLOCK_AGAIN: Duration = Duration::from_secs(2);

/// Why something couldn't be read, for everyone who waited for it.
#[derive(Clone, Debug)]
pub struct Failed(pub SharedString);

impl From<anyhow::Error> for Failed {
    fn from(e: anyhow::Error) -> Self {
        Failed(format!("{e:#}").into())
    }
}

pub type Read<T> = std::result::Result<Arc<T>, Failed>;
type Reading<T> = futures::future::Shared<Task<Read<T>>>;

/// What the pages and the window follow.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// Something in the database changed: everything shown is read again.
    Reloaded,
    /// Another number of recent matches counts.
    LastChanged,
    ShowTab(&'static str),
    OpenMatch(i64),
    /// Watch a match on the map, or one moment of it.
    Watch(Watch),
    /// The installed models or the AI settings changed.
    ModelsChanged,
    /// Open the preferences.
    Preferences,
    /// Open the setup.
    SetUp,
    /// A sync ended, and what it says about that, a line each.
    Synced(Vec<String>),
    Toast(SharedString),
}

/// A model download. It carries on when the page it was started on closes.
#[derive(Default)]
pub struct Download {
    pub done: AtomicU64,
    pub checking: AtomicBool,
    pub cancel: AtomicBool,
}

/// What to watch in the replay.
#[derive(Clone, Debug, PartialEq)]
pub struct Watch {
    pub match_id: i64,
    /// Who is drawn larger, with their deaths marked, and followed in CS2.
    pub steamid: u64,
    /// The moment to start at; else the first round, with all to pick from.
    pub moment: Option<Rewatch>,
}

/// A text a model is writing. It outlives the panel that started it.
pub struct Run {
    /// Pieces of text written so far.
    pub pieces: Arc<AtomicUsize>,
    /// Set once it is over, with what went wrong if anything did.
    pub over: Option<std::result::Result<(), Failed>>,
    _tick: Task<()>,
}

/// What the game's clock showed at a moment: `None` until it is read, or if
/// the match doesn't say. Dropping it stops the read.
struct Clock {
    time: Option<String>,
    _read: Task<()>,
}

pub struct State {
    pub db: PathBuf,
    pub settings: Settings,
    /// Your SteamID64, looked up again on every reload. Everything is read by
    /// it, never by name: a Steam name can change at any time.
    pub player: Option<u64>,
    summary: Option<Reading<Summary>>,
    skills: HashMap<usize, Reading<Report>>,
    reference: Option<Reading<Group>>,
    duels: Option<Reading<Vec<Duels>>>,
    /// The texts being written, by [`crate::ai::Text::key`].
    pub runs: HashMap<String, Entity<Run>>,
    /// What the game's clock showed at moments, by match, round and time.
    clocks: HashMap<(i64, i32, String), Clock>,
    /// Held by everything that runs a model.
    model: Arc<()>,
    /// The models are being moved to another folder: none is run until they
    /// are there.
    pub moving_models: bool,
    /// The model downloads running, by the model's name.
    pub downloads: HashMap<&'static str, Arc<Download>>,
    /// The graphics card, if there is one; `None` until it was looked up.
    pub gpu: Option<Option<Gpu>>,
    pub sync: Syncing,
    pub films: Films,
    /// The trainer is open.
    pub training: bool,
    /// The app wrote to the database itself since the last check.
    own_write: bool,
    _watch: Task<()>,
}

impl EventEmitter<Event> for State {}

/// What `f` gives; a panic in it is an error like any other. Everything that
/// runs on a worker thread goes through this: waiting for a task that
/// panicked would take the app down.
pub fn caught<T>(f: impl FnOnce() -> Result<T>) -> std::result::Result<T, Failed> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(done) => done.map_err(Failed::from),
        Err(panic) => {
            let why = panic.downcast_ref::<&str>().map(|why| why.to_string()).or_else(|| panic.downcast_ref::<String>().cloned());
            Err(Failed(format!("it crashed: {}", why.as_deref().unwrap_or("no reason given")).into()))
        }
    }
}

/// Run `f` on a worker thread, so the window stays responsive.
pub fn background<T: Send + Sync + 'static>(cx: &App, f: impl FnOnce() -> Result<T> + Send + 'static) -> Task<Read<T>> {
    cx.background_spawn(async move { caught(f).map(Arc::new) })
}

impl State {
    pub fn new(db: PathBuf, settings: Settings, cx: &mut Context<Self>) -> Self {
        State {
            db,
            settings,
            player: cs2_cli::local::my_steamid(),
            summary: None,
            skills: HashMap::new(),
            reference: None,
            duels: None,
            runs: HashMap::new(),
            clocks: HashMap::new(),
            model: Arc::new(()),
            moving_models: false,
            downloads: HashMap::new(),
            gpu: None,
            sync: Syncing::default(),
            films: Films::default(),
            training: false,
            own_write: false,
            _watch: cx.spawn(async move |this, cx| watch_database(this, cx).await),
        }
    }

    /// Forget everything read from the database and have the pages read again.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.summary = None;
        self.skills.clear();
        self.reference = None;
        self.duels = None;
        self.clocks.clear();
        self.player = cs2_cli::local::my_steamid();
        cx.emit(Event::Reloaded);
    }

    /// Count your last `last` matches; the pages that go by it read again.
    pub fn count_last(&mut self, last: usize, cx: &mut Context<Self>) {
        self.remember(|settings| settings.last = last);
        cx.emit(Event::LastChanged);
    }

    /// Change a setting nothing is read again for, and save it.
    pub fn remember(&mut self, change: impl FnOnce(&mut Settings)) {
        change(&mut self.settings);
        self.settings.save();
    }

    /// Change something of your account in the database, then have everything
    /// read again. A failure shows as a toast.
    pub fn write(&self, cx: &mut Context<Self>, f: impl FnOnce(&std::path::Path, u64) -> Result<()> + Send + 'static) {
        let written = self.mine(cx, f);
        cx.spawn(async move |state, cx| {
            let written = written.await;
            let _ = state.update(cx, |state, cx| match written {
                Ok(_) => {
                    state.own_write = true;
                    state.reload(cx);
                }
                Err(Failed(why)) => cx.emit(Event::Toast(why)),
            });
        })
        .detach();
    }

    /// What there is to say as the app opens: `carried_over` from an earlier
    /// version, and once, that FACEIT matches are gone from the history but
    /// their demos aren't.
    pub fn notes(&mut self, carried_over: Option<String>, cx: &mut Context<Self>) {
        if let Some(note) = carried_over {
            cx.emit(Event::Toast(note.into()));
        }
        if !self.settings.told_about_faceit_demos
            && let Some(dir) = cs2_cli::local::leftover_faceit_demos()
        {
            cx.emit(Event::Toast(format!("FACEIT demos are no longer used: you can delete {}", dir.display()).into()));
            self.remember(|settings| settings.told_about_faceit_demos = true);
        }
    }

    /// Reload if your account is another one now, after a change to the Steam
    /// settings or login: the pages show that one's matches.
    pub fn follow_account(&mut self, cx: &mut Context<Self>) {
        if cs2_cli::local::my_steamid() != self.player {
            self.reload(cx);
        }
    }

    /// Look the graphics card up, once a run: `nvidia-smi` takes a moment.
    pub fn look_up_gpu(&self, cx: &mut Context<Self>) {
        if self.gpu.is_some() {
            return;
        }
        let gpu = background(cx, || Ok(cs2_cli::local::gpu()));
        cx.spawn(async move |state, cx| {
            let gpu = gpu.await.ok().and_then(|gpu| (*gpu).clone());
            let _ = state.update(cx, |state, cx| {
                state.gpu = Some(gpu);
                cx.notify();
            });
        })
        .detach();
    }

    /// Download `model` to `dir`.
    pub fn download(&mut self, model: &'static Model, dir: PathBuf, cx: &mut Context<Self>) {
        let download = Arc::new(Download::default());
        self.downloads.insert(model.name, download.clone());
        cx.notify();
        let state = download.clone();
        let pulled = background(cx, move || {
            models::pull(&dir, model, &state.cancel, |progress| match progress {
                models::Progress::Downloading(n) => state.done.store(n, Ordering::Relaxed),
                models::Progress::Checking(n) => {
                    state.checking.store(true, Ordering::Relaxed);
                    state.done.store(n, Ordering::Relaxed);
                }
            })
        });
        cx.spawn(async move |state: WeakEntity<State>, cx| {
            let mut pulled = pulled.fuse();
            let pulled = loop {
                let mut tick = cx.background_executor().timer(Duration::from_millis(250)).fuse();
                futures::select_biased! {
                    pulled = pulled => break pulled,
                    _ = tick => { let _ = state.update(cx, |_, cx| cx.notify()); }
                }
            };
            let said = match pulled {
                Ok(_) => format!("{} is ready", model.title),
                Err(_) if download.cancel.load(Ordering::Relaxed) => format!("Stopped downloading {}", model.title),
                Err(Failed(why)) => format!("Couldn't download {}: {why}", model.title),
            };
            let _ = state.update(cx, |state, cx| {
                state.downloads.remove(model.name);
                cx.emit(Event::Toast(said.into()));
                cx.emit(Event::ModelsChanged);
                cx.notify();
            });
        })
        .detach();
    }

    /// A read about your account, or an error saying where to enter it.
    pub fn mine<T: Send + Sync + 'static>(&self, cx: &App, f: impl FnOnce(&std::path::Path, u64) -> Result<T> + Send + 'static) -> Reading<T> {
        let (db, player) = (self.db.clone(), self.player);
        background(cx, move || {
            let player = player.ok_or_else(|| {
                anyhow!("Couldn't tell which Steam account is yours. Log in, or enter your SteamID64, under Preferences → Steam.")
            })?;
            f(&db, player)
        })
        .shared()
    }

    /// Mark a model file as in use for as long as what this gives is held, so
    /// the models aren't moved meanwhile; an error while they are being moved.
    pub fn use_model(&self) -> std::result::Result<Arc<()>, Failed> {
        if self.moving_models {
            return Err(Failed("the models are being moved to another folder: try again once they are there".into()));
        }
        Ok(self.model.clone())
    }

    /// Whether a model is running.
    pub fn model_in_use(&self) -> bool {
        Arc::strong_count(&self.model) > 1
    }

    /// Have a model write something, which `key` tells from everything else.
    /// `write` counts the pieces of text it has written.
    pub fn write_text(
        &mut self,
        key: &str,
        cx: &mut Context<Self>,
        write: impl FnOnce(&std::path::Path, &AtomicUsize) -> Result<()> + Send + 'static,
    ) -> std::result::Result<Entity<Run>, Failed> {
        let in_use = self.use_model()?;
        let pieces: Arc<AtomicUsize> = Arc::default();
        let (db, count) = (self.db.clone(), pieces.clone());
        let written = background(cx, move || write(&db, &count));
        let run = cx.new(|cx| Run {
            pieces,
            over: None,
            _tick: cx.spawn(async move |run: WeakEntity<Run>, cx| {
                while run.update(cx, |_, cx| cx.notify()).is_ok() {
                    cx.background_executor().timer(Duration::from_millis(150)).await;
                }
            }),
        });
        self.runs.insert(key.into(), run.clone());
        let (key, writing) = (key.to_string(), run.clone());
        cx.spawn(async move |state, cx| {
            let result = written.await.map(|_| ());
            drop(in_use);
            let _ = state.update(cx, |state, _| {
                state.runs.remove(&key);
                // No other page shows it: no reason to read everything again.
                state.own_write |= result.is_ok();
            });
            writing.update(cx, |run, cx| {
                run.over = Some(result);
                run._tick = Task::ready(());
                cx.notify();
            });
        })
        .detach();
        Ok(run)
    }

    /// What the game's clock showed `time` into a round of a match. Models
    /// point at moments by the time since the round began; how long the clock
    /// runs and when the bomb was planted, which restarts it, are read from
    /// the match: `None` until then, and if it can't be.
    pub fn clock(&mut self, match_id: i64, round: i32, time: &str, cx: &mut Context<Self>) -> Option<String> {
        let key = (match_id, round, time.to_string());
        if let Some(known) = self.clocks.get(&key) {
            return known.time.clone();
        }
        let seconds = cs2_cli::deaths::parse_clock(time)?;
        let db = self.db.clone();
        let read = background(cx, move || data::moment_time(&db, match_id, round, seconds));
        let asked = key.clone();
        let read = cx.spawn(async move |state: WeakEntity<State>, cx| {
            let read = read.await;
            if read.is_err() {
                // The database may be busy, with a sync say.
                cx.background_executor().timer(CLOCK_AGAIN).await;
            }
            let _ = state.update(cx, |state, cx| {
                match read {
                    Ok(time) => {
                        if let Some(clock) = state.clocks.get_mut(&asked) {
                            clock.time = (*time).clone();
                        }
                    }
                    // Read again by the next row that shows it.
                    Err(_) => drop(state.clocks.remove(&asked)),
                }
                cx.notify();
            });
        });
        self.clocks.insert(key, Clock { time: None, _read: read });
        None
    }

    /// Your matches.
    pub fn summary(&mut self, cx: &App) -> Reading<Summary> {
        if self.summary.is_none() {
            self.summary = Some(self.mine(cx, data::summary));
        }
        self.summary.clone().expect("just set")
    }

    /// Your last `last` matches ranked against the group.
    pub fn skills(&mut self, last: usize, cx: &App) -> Reading<Report> {
        if let Some(reading) = self.skills.get(&last) {
            return reading.clone();
        }
        let reading = self.mine(cx, move |db, player| data::skills(db, player, last));
        self.skills.insert(last, reading.clone());
        reading
    }

    /// The other players in your matches.
    pub fn reference(&mut self, cx: &App) -> Reading<Group> {
        if self.reference.is_none() {
            self.reference = Some(self.mine(cx, data::reference));
        }
        self.reference.clone().expect("just set")
    }

    /// Opening duels and clutches in each of your matches, in the summary's order.
    pub fn duels(&mut self, cx: &App) -> Reading<Vec<Duels>> {
        if let Some(reading) = &self.duels {
            return reading.clone();
        }
        let (db, summary) = (self.db.clone(), self.summary(cx));
        let reading = cx
            .background_spawn(async move {
                let summary = summary.await?;
                let ids = summary.matches.iter().map(|r| r.m.match_id).collect();
                caught(|| data::duels(&db, summary.steamid, ids)).map(Arc::new)
            })
            .shared();
        self.duels = Some(reading.clone());
        reading
    }
}

/// Reload whenever something else writes to the database: `prem-track-btw fetch`,
/// another window. A batch of writes reloads once, when it has been quiet for
/// a check.
async fn watch_database(this: WeakEntity<State>, cx: &mut AsyncApp) {
    // One connection for as long as the app runs: the version only tells it
    // apart from other connections. It goes back and forth to a worker
    // thread, so a busy database never holds up the window.
    let mut store: Option<Store> = None;
    let (mut seen, mut changed) = (None, false);
    loop {
        cx.background_executor().timer(WATCH_EVERY).await;
        let Ok(db) = this.read_with(cx, |state, _| state.db.clone()) else { return };
        let taken = store.take();
        let checked = cx
            .background_spawn(async move {
                caught(|| {
                    let store = match taken {
                        Some(store) => store,
                        None => Store::open(&db)?,
                    };
                    let version = store.data_version()?;
                    Ok((store, version))
                })
            })
            .await;
        // On an error, try again with a new connection next time.
        let Ok((open, version)) = checked else { continue };
        store = Some(open);
        let Ok((own_write, syncing)) = this.update(cx, |state, _| (std::mem::take(&mut state.own_write), state.syncing())) else { return };
        if syncing {
            // It reloads by itself: start counting again once it is done.
            (seen, changed) = (None, false);
            continue;
        }
        if own_write {
            // Its own write is no change to show. One from outside that was
            // seen before it still is, and the next round reloads for it.
            seen = None;
            continue;
        }
        if seen.is_some_and(|s| s != version) {
            changed = true;
        } else if changed {
            changed = false;
            if this.update(cx, |state, cx| state.reload(cx)).is_err() {
                return;
            }
        }
        seen = Some(version);
    }
}

/// What a page shows: nothing yet, what was read, or why it couldn't be.
pub enum Load<T> {
    Loading,
    Ready(T),
    Failed(SharedString),
}

impl<T> Load<T> {
    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Load<U> {
        match self {
            Load::Loading => Load::Loading,
            Load::Ready(read) => Load::Ready(f(read)),
            Load::Failed(why) => Load::Failed(why),
        }
    }

    /// What was read, or what a page shows while there is nothing.
    pub fn ready(&self, cx: &App) -> std::result::Result<&T, AnyElement> {
        match self {
            Load::Loading => Err(ui::spinner_page()),
            Load::Failed(why) => Err(ui::error_page(why, cx)),
            Load::Ready(read) => Ok(read),
        }
    }
}

/// Show `text` as a message over the window.
pub fn toast(state: &Entity<State>, text: impl Into<SharedString>, cx: &mut App) {
    let text = text.into();
    state.update(cx, |_, cx| cx.emit(Event::Toast(text)));
}

/// Wait for `read`, then have `view` show it. Dropping the task drops the
/// load: a page keeps only its latest, so an older one never shows last.
pub fn load<V: 'static, T: 'static>(
    cx: &mut Context<V>,
    read: impl Future<Output = std::result::Result<T, Failed>> + 'static,
    show: impl FnOnce(&mut V, Load<T>, &mut Context<V>) + 'static,
) -> Task<()> {
    cx.spawn(async move |view, cx| {
        let loaded = match read.await {
            Ok(read) => Load::Ready(read),
            Err(Failed(why)) => Load::Failed(why),
        };
        let _ = view.update(cx, |view, cx| {
            show(view, loaded, cx);
            cx.notify();
        });
    })
}

/// Have `reload` run whenever everything is to be read again.
pub fn follow<V: 'static>(state: &Entity<State>, cx: &mut Context<V>, reload: fn(&mut V, &mut Context<V>)) -> gpui_kit::Subscription {
    cx.subscribe(state, move |view, _, event, cx| {
        if *event == Event::Reloaded {
            reload(view, cx);
        }
    })
}

/// [`follow`] for a page that goes by how many recent matches count.
pub fn follow_last<V: 'static>(state: &Entity<State>, cx: &mut Context<V>, reload: fn(&mut V, &mut Context<V>)) -> gpui_kit::Subscription {
    cx.subscribe(state, move |view, _, event, cx| {
        if matches!(event, Event::Reloaded | Event::LastChanged) {
            reload(view, cx);
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn a_panic_is_an_error() {
        let why = |done: std::result::Result<(), Failed>| done.unwrap_err().0;
        assert_eq!(why(caught(|| panic!("bad demo"))), "it crashed: bad demo");
        assert_eq!(why(caught(|| panic!("bad demo {}", 5))), "it crashed: bad demo 5");
        assert_eq!(why(caught(|| Err(anyhow!("no such match")))), "no such match");
        assert_eq!(caught(|| Ok(3)).ok(), Some(3));
    }
}
