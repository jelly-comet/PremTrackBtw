//! A text a model on this computer writes and the app keeps: the coach
//! report, a map briefing, a round explained. A panel shows the saved one,
//! or offers to write one; nothing is written unasked, since it takes the
//! graphics card for a while.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use adw::prelude::*;
use anyhow::Result;
use cs2_cli::deaths::parse_clock;
use cs2_cli::habits::Moment;
use cs2_cli::review::{Engine, model_title};
use cs2_cli::texts::Written;
use gtk::glib;

use cs2_view::data::{self, TextState};
use crate::pages::replay;
use crate::{App, background, ui};

type Show<T> = Box<dyn Fn(&Written<T>) -> gtk::Widget>;

/// One kind of text, and which one of it.
pub struct Text<T> {
    /// Tells it from every other text: a page built again while it is being
    /// written finds it by this.
    pub key: String,
    /// "report", "briefing".
    pub what: &'static str,
    /// What the offer to write one says, and its button.
    pub offer: String,
    pub button: &'static str,
    pub read: Arc<data::ReadText<T>>,
    /// How many matches it doesn't know of yet, given when the newest match
    /// it was written from was played; `None` for one that new matches
    /// don't change.
    pub since: Option<Arc<data::Since>>,
    pub write: Arc<data::WriteText<T>>,
    /// What it looks like.
    pub show: Show<T>,
}

/// A text being written. It outlives the panel that started it.
struct Run {
    /// Pieces of text written so far.
    pieces: Arc<AtomicUsize>,
    /// Set once it is over, with what went wrong if anything did.
    over: RefCell<Option<Result<(), Rc<anyhow::Error>>>>,
}

thread_local! {
    static RUNS: RefCell<HashMap<String, Rc<Run>>> = RefCell::default();
}

/// Holds none of its widgets strongly: the body holds the panel.
pub struct Panel<T> {
    app: Weak<App>,
    db: PathBuf,
    text: Text<T>,
    body: glib::WeakRef<adw::Bin>,
    again: glib::WeakRef<gtk::Button>,
}

impl<T: Send + 'static> Panel<T> {
    /// Put a panel in `body`, with `again` writing a new text next to a
    /// saved one. With `write_if_none` it writes one right away when none is
    /// saved, instead of offering to: for a button that asks for the text.
    pub fn attach(app: &Rc<App>, body: &adw::Bin, again: &gtk::Button, text: Text<T>, write_if_none: bool) {
        let panel = Rc::new(Panel {
            app: Rc::downgrade(app),
            db: app.db.clone(),
            text,
            body: body.downgrade(),
            again: again.downgrade(),
        });
        again.set_visible(false);
        let weak = Rc::downgrade(&panel);
        again.connect_clicked(move |_| {
            if let Some(panel) = weak.upgrade() {
                panel.write();
            }
        });
        let weak = Rc::downgrade(&panel);
        app.on_models_changed(move || {
            weak.upgrade().is_some_and(|panel| {
                panel.load(false);
                true
            })
        });
        let held = RefCell::new(Some(panel.clone()));
        body.connect_destroy(move |_| drop(held.take()));
        panel.load(write_if_none);
    }

    /// A titled group holding a panel.
    pub fn group(app: &Rc<App>, title: &str, description: Option<&str>, text: Text<T>) -> adw::PreferencesGroup {
        let group = ui::group(title, description);
        let again = ui::icon_button("view-refresh-symbolic", &format!("Write a new {}", text.what));
        group.set_header_suffix(Some(&again));
        let body = adw::Bin::new();
        group.add(&body);
        Self::attach(app, &body, &again, text, false);
        group
    }

    fn set(&self, child: &impl IsA<gtk::Widget>, again: bool) {
        if let Some(body) = self.body.upgrade() {
            body.set_child(Some(child));
        }
        if let Some(button) = self.again.upgrade() {
            button.set_visible(again);
        }
    }

    /// Show the text being written or the saved one, else offer to write
    /// one, or write it if `write_if_none`.
    fn load(self: &Rc<Self>, write_if_none: bool) {
        if let Some(run) = RUNS.with_borrow(|runs| runs.get(&self.text.key).cloned()) {
            return self.follow(run);
        }
        let (db, read, since) = (self.db.clone(), self.text.read.clone(), self.text.since.clone());
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let state = background(move || data::text_state(&db, None, &*read, since.as_deref())).await;
            let Some(panel) = weak.upgrade() else { return };
            // Writing one was started meanwhile.
            if RUNS.with_borrow(|runs| runs.contains_key(&panel.text.key)) {
                return;
            }
            match state {
                Ok(TextState::Saved(written, newer)) => panel.show(&written, newer),
                Ok(TextState::Ready(_)) if write_if_none => panel.write(),
                Ok(TextState::Ready(engine)) => panel.offer(&engine),
                Ok(TextState::NoEngine(why)) => panel.set(&ui::single(&no_engine_row(panel.text.what, &why)), false),
                Err(e) => panel.failed(&e),
            }
        });
    }

    fn offer(self: &Rc<Self>, engine: &Engine) {
        let row = adw::ActionRow::builder()
            .title(ui::escape(&self.text.offer).as_str())
            .subtitle(
                ui::escape(&format!("{} writes it on the graphics card. Nothing leaves this computer.", engine.title())).as_str(),
            )
            .build();
        let button = gtk::Button::builder().label(self.text.button).valign(gtk::Align::Center).build();
        button.add_css_class("suggested-action");
        let weak = Rc::downgrade(self);
        button.connect_clicked(move |_| {
            if let Some(panel) = weak.upgrade() {
                panel.write();
            }
        });
        row.add_suffix(&button);
        self.set(&ui::single(&row), false);
    }

    fn failed(self: &Rc<Self>, e: &anyhow::Error) {
        let weak = Rc::downgrade(self);
        let row = failed_row(self.text.what, e, move || {
            if let Some(panel) = weak.upgrade() {
                panel.load(false);
            }
        });
        self.set(&ui::single(&row), false);
    }

    /// Have the default model write one.
    fn write(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else { return };
        if RUNS.with_borrow(|runs| runs.contains_key(&self.text.key)) {
            return;
        }
        let engine = match data::review_engine(None) {
            Ok(engine) => engine,
            Err(e) => return self.failed(&e),
        };
        // The model's file may be on its way to another folder.
        let in_use = match app.use_model() {
            Ok(in_use) => in_use,
            Err(e) => return self.failed(&e),
        };
        let run = Rc::new(Run { pieces: Arc::default(), over: RefCell::new(None) });
        let key = self.text.key.clone();
        RUNS.with_borrow_mut(|runs| runs.insert(key.clone(), run.clone()));
        self.follow(run.clone());
        let (db, write, pieces, app) = (self.db.clone(), self.text.write.clone(), run.pieces.clone(), self.app.clone());
        glib::spawn_future_local(async move {
            let result = background(move || data::write_text(&db, &engine, &*write, &pieces)).await;
            drop(in_use);
            if let (Ok(_), Some(app)) = (&result, app.upgrade()) {
                app.wrote();
            }
            RUNS.with_borrow_mut(|runs| runs.remove(&key));
            run.over.replace(Some(result.map(|_| ()).map_err(Rc::new)));
        });
    }

    /// Show how far `run` is, then what came of it.
    fn follow(self: &Rc<Self>, run: Rc<Run>) {
        let row = adw::ActionRow::builder().title("Loading the model…").build();
        row.add_prefix(&adw::Spinner::new());
        self.set(&ui::single(&row), false);
        let weak = Rc::downgrade(self);
        glib::timeout_add_local(Duration::from_millis(150), move || {
            let Some(panel) = weak.upgrade() else { return glib::ControlFlow::Break };
            if let Some(over) = &*run.over.borrow() {
                match over {
                    Ok(()) => panel.load(false),
                    Err(e) => panel.failed(e),
                }
                return glib::ControlFlow::Break;
            }
            let n = run.pieces.load(Ordering::Relaxed);
            if n > 0 {
                show_progress(&row, panel.text.what, n);
            }
            glib::ControlFlow::Continue
        });
    }

    fn show(self: &Rc<Self>, written: &Written<T>, newer: usize) {
        let content = ui::vbox(12);
        content.append(&(self.text.show)(written));
        let mut note = format!("Written by {} on {}.", model_title(&written.model), ui::date(written.created_at));
        if newer > 0 {
            note.push_str(&format!(" You played {} since.", ui::plural(newer, "match", "matches")));
        }
        if !written.unsupported.is_empty() {
            note.push_str(&format!(
                " It mentions numbers that aren't in your stats, so check them: {}.",
                written.unsupported.join(", ")
            ));
        }
        content.append(&caption(&note));
        self.set(&content, true);
    }
}

/// A row saying there is no model to write with, and where to get one.
pub fn no_engine_row(what: &str, why: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .title(format!("Nothing to write a {what} with"))
        .subtitle(ui::escape(why).as_str())
        .build();
    if cs2_cli::review::CAN_RUN_MODELS {
        let open = gtk::Button::builder()
            .label("Get a model")
            .valign(gtk::Align::Center)
            .action_name("app.preferences-page")
            .action_target(&"ai".to_variant())
            .build();
        row.add_suffix(&open);
    }
    row
}

/// Say in `row` how far the model is with the `what`, from the pieces of it written.
pub fn show_progress(row: &adw::ActionRow, what: &str, pieces: usize) {
    row.set_title(&format!("Writing the {what}…"));
    // A piece is most of a word; round so the number doesn't flicker.
    row.set_subtitle(&format!("About {} words so far", (pieces * 7 / 10).div_ceil(10) * 10));
}

/// A row saying that the `what` couldn't be written, with a button to try `again`.
pub fn failed_row(what: &str, e: &anyhow::Error, again: impl Fn() + 'static) -> adw::ActionRow {
    let row = ui::error_row(&format!("Couldn't write the {what}"), e);
    let retry = gtk::Button::builder().label("Try again").valign(gtk::Align::Center).build();
    retry.connect_clicked(move |_| again());
    row.add_suffix(&retry);
    row
}

/// A row for something to work on: what shows it, and what to do about it.
pub fn focus_row(title: &str, evidence: &str, advice: &str) -> adw::ActionRow {
    let row = line(title, "dialog-warning-symbolic", "warning");
    row.set_subtitle(&format!("{}\n<b>Try:</b> {}", ui::escape(evidence), ui::escape(advice)));
    row
}

pub fn caption(text: &str) -> gtk::Label {
    let label = ui::styled(text, &["caption", "dim-label"]);
    label.set_xalign(0.0);
    label
}

pub fn paragraph(text: &str) -> gtk::Label {
    let label = ui::styled(text, &["body"]);
    label.set_xalign(0.0);
    label.set_selectable(true);
    label
}

/// Lines as a boxed list, each with an icon in the colour of `class`.
pub fn lines(texts: &[String], icon: &str, class: &str) -> gtk::ListBox {
    let list = ui::boxed_list();
    for text in texts {
        list.append(&line(text, icon, class));
    }
    list
}

pub fn line(text: &str, icon: &str, class: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(ui::escape(text).as_str()).build();
    let icon = gtk::Image::from_icon_name(icon);
    icon.add_css_class(class);
    row.add_prefix(&icon);
    row
}

/// What each match is called in a row: "Mirage, 12 Dec 2026".
pub type MatchNames = Rc<HashMap<i64, String>>;

pub fn match_names(summary: &data::Summary) -> MatchNames {
    let name = |m: &cs2_store::PlayerMatch| format!("{}, {}", ui::map_name(&m.map), ui::date(m.played_at));
    Rc::new(summary.matches.iter().map(|r| (r.m.match_id, name(&r.m))).collect())
}

/// Title a row that opens a moment of a round: `name`, then the moment as
/// the game's clock showed it. Models point at moments by the time since the
/// round began; how long the clock runs and when the bomb was planted, which
/// restarts it, are read from the match.
fn title_moment(row: &adw::ActionRow, app: &Weak<App>, name: String, moment: &replay::Moment) {
    // Until the match is read, and if it can't be: the round without a time.
    row.set_title(&ui::escape(&name));
    let (Some(app), Some(seconds)) = (app.upgrade(), parse_clock(&moment.time)) else { return };
    let (db, row, match_id, round) = (app.db.clone(), row.downgrade(), moment.match_id, moment.round);
    glib::spawn_future_local(async move {
        let time = background(move || data::moment_time(&db, match_id, round, seconds)).await;
        if let (Ok(Some(time)), Some(row)) = (time, row.upgrade()) {
            row.set_title(&ui::escape(&format!("{name} at {time}")));
        }
    });
}

/// A row for a round the model points at, called `name`, which opens it in
/// the replay.
pub fn rewatch_row(app: &Weak<App>, name: String, moment: replay::Moment) -> adw::ActionRow {
    let row = adw::ActionRow::builder()
        .subtitle(ui::escape(&moment.why).as_str())
        .activatable(true)
        .tooltip_text("Watch the round on the map")
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("media-playback-start-symbolic"));
    row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    title_moment(&row, app, name, &moment);
    let app = app.clone();
    row.connect_activated(move |row| {
        let Some(app) = app.upgrade() else { return };
        replay::open(&app, row, moment.clone());
    });
    row
}

/// A [`rewatch_row`] that also names the match, for texts about several.
pub fn moment_row(app: &Weak<App>, steamid: u64, names: &MatchNames, moment: &Moment) -> adw::ActionRow {
    let Moment { match_id, round, time, why, .. } = moment.clone();
    let place = names.get(&match_id).map(|n| format!("{n} · ")).unwrap_or_default();
    rewatch_row(app, format!("{place}round {round}"), replay::Moment { match_id, steamid, round, time, why })
}
