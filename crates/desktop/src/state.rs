//! What the whole app shares: the settings, your account, and everything read
//! from the match database. A read is kept until the next reload, so pages
//! that need the same data wait for the same read.

use std::collections::HashMap;
use std::future::Future;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::AtomicUsize;
use std::time::Duration;

use anyhow::{Result, anyhow};
use cs2_analysis::duels::Duels;
use cs2_cli::skills::Report;
use cs2_store::Store;
use cs2_view::data::{self, Group, Summary};
use cs2_view::settings::Settings;
use futures::FutureExt as _;
use gpui_kit::{App, AppContext as _, AsyncApp, Context, Entity, EventEmitter, SharedString, Task, WeakEntity};

/// How often the app checks whether something else, such as `prem-track-btw
/// fetch`, wrote to the database.
const WATCH_EVERY: Duration = Duration::from_secs(1);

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
    /// Something in the database or the choices of what counts changed:
    /// everything shown is read again.
    Reloaded,
    ShowTab(&'static str),
    OpenMatch(i64),
    /// Watch a match on the map, or one moment of it.
    Watch(Watch),
    /// The installed models or the AI settings changed.
    ModelsChanged,
    Toast(SharedString),
}

/// What to watch in the replay.
#[derive(Clone, Debug, PartialEq)]
pub struct Watch {
    pub match_id: i64,
    /// Who is drawn larger, with their deaths marked, and followed in CS2.
    pub steamid: u64,
    /// The moment to start at; else the first round, with all to pick from.
    pub moment: Option<Moment>,
}

/// A moment a model points at.
#[derive(Clone, Debug, PartialEq)]
pub struct Moment {
    pub round: i32,
    /// Time into the round, `m:ss`.
    pub time: String,
    pub why: String,
}

/// A text a model is writing. It outlives the panel that started it.
pub struct Run {
    /// Pieces of text written so far.
    pub pieces: Arc<AtomicUsize>,
    /// Set once it is over, with what went wrong if anything did.
    pub over: Option<std::result::Result<(), Failed>>,
    _tick: Task<()>,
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
    /// What the game's clock showed at moments, once read.
    clocks: HashMap<(i64, i32, String), Option<String>>,
    /// Held by everything that runs a model.
    model: Arc<()>,
    /// The models are being moved to another folder: none is run until they
    /// are there.
    pub moving_models: bool,
    _watch: Task<()>,
}

impl EventEmitter<Event> for State {}

/// Run `f` on a worker thread, so the window stays responsive.
pub fn background<T: Send + Sync + 'static>(cx: &App, f: impl FnOnce() -> Result<T> + Send + 'static) -> Task<Read<T>> {
    cx.background_spawn(async move { f().map(Arc::new).map_err(Failed::from) })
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
            _watch: cx.spawn(async move |this, cx| watch_database(this, cx).await),
        }
    }

    /// Forget everything read from the database and have the pages read again.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.summary = None;
        self.skills.clear();
        self.reference = None;
        self.duels = None;
        self.player = cs2_cli::local::my_steamid();
        cx.emit(Event::Reloaded);
    }

    /// Change a setting and save it; the pages that go by it read again.
    pub fn set(&mut self, change: impl FnOnce(&mut Settings), cx: &mut Context<Self>) {
        change(&mut self.settings);
        self.settings.save();
        cx.emit(Event::Reloaded);
    }

    /// Change a setting nothing else goes by, and save it.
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
                Ok(_) => state.reload(cx),
                Err(Failed(why)) => cx.emit(Event::Toast(why)),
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
            let _ = state.update(cx, |state, _| state.runs.remove(&key));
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
            return known.clone();
        }
        self.clocks.insert(key.clone(), None);
        let seconds = cs2_cli::deaths::parse_clock(time)?;
        let db = self.db.clone();
        let read = background(cx, move || data::moment_time(&db, match_id, round, seconds));
        cx.spawn(async move |state, cx| {
            let Ok(time) = read.await else { return };
            let _ = state.update(cx, |state, cx| {
                state.clocks.insert(key, (*time).clone());
                cx.notify();
            });
        })
        .detach();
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
                data::duels(&db, summary.steamid, ids).map(Arc::new).map_err(Failed::from)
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
                let store = match taken {
                    Some(store) => store,
                    None => Store::open(&db)?,
                };
                let version = store.data_version()?;
                Ok::<_, anyhow::Error>((store, version))
            })
            .await;
        // On an error, try again with a new connection next time.
        let Ok((open, version)) = checked else { continue };
        store = Some(open);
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

/// Have `reload` run now and whenever everything is to be read again.
pub fn follow<V: 'static>(state: &Entity<State>, cx: &mut Context<V>, reload: fn(&mut V, &mut Context<V>)) -> gpui_kit::Subscription {
    cx.subscribe(state, move |view, _, event, cx| {
        if *event == Event::Reloaded {
            reload(view, cx);
        }
    })
}
