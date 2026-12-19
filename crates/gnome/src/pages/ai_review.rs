//! The "AI review" group on the match page: a review of one player's match
//! written by Claude or a local model (see `cs2a review`), shown if one is
//! saved and written on request otherwise.

use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use adw::prelude::*;
use cs2_cli::review::{Engine, Written, model_title};
use gtk::glib;

use crate::{App, background};
use crate::pages::replay;
use crate::data::{self, ReviewState};
use crate::ui;

/// Whose match to review. Cheap to clone into callbacks.
#[derive(Clone)]
struct Target {
    /// Weak: these widgets live in the window, which the app owns.
    app: Weak<App>,
    db: PathBuf,
    match_id: i64,
    steamid: u64,
    body: adw::Bin,
    /// Picks the model; `None` when there is only one, or none.
    picker: Option<gtk::DropDown>,
    /// Writes a new review; shown next to a saved one.
    again: gtk::Button,
}

impl Target {
    /// The model picked in the app, as `cs2a review --model` takes it.
    fn model(&self) -> Option<String> {
        self.app.upgrade().and_then(|app| app.settings.borrow().review_model.clone())
    }

    /// While a review is being written the model can't be changed.
    fn set_busy(&self, busy: bool) {
        if let Some(picker) = &self.picker {
            picker.set_sensitive(!busy);
        }
    }
}

pub fn section(app: &Rc<App>, match_id: i64, steamid: u64) -> adw::PreferencesGroup {
    let group = ui::group("AI review", None);
    let body = adw::Bin::new();
    group.add(&body);

    let again = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Write a new review")
        .valign(gtk::Align::Center)
        .visible(false)
        .build();
    again.add_css_class("flat");
    let header = ui::hbox(6);
    let choices = Engine::choices();
    let picker = (choices.len() > 1).then(|| {
        let titles: Vec<String> = choices.iter().map(Engine::title).collect();
        let model = gtk::StringList::new(&titles.iter().map(String::as_str).collect::<Vec<_>>());
        let picked = data::review_engine(app.settings.borrow().review_model.as_deref()).ok();
        let selected = picked.and_then(|e| choices.iter().position(|c| *c == e)).unwrap_or(0);
        gtk::DropDown::builder()
            .model(&model)
            .selected(selected as u32)
            .valign(gtk::Align::Center)
            .tooltip_text("Who writes the review")
            .build()
    });
    if let Some(picker) = &picker {
        header.append(picker);
    }
    header.append(&again);
    group.set_header_suffix(Some(&header));

    let target = Target {
        app: Rc::downgrade(app),
        db: app.db.clone(),
        match_id,
        steamid,
        body,
        picker: picker.clone(),
        again: again.clone(),
    };
    if let Some(picker) = picker {
        let t = target.clone();
        picker.connect_selected_notify(move |picker| {
            let (Some(app), Some(engine)) = (t.app.upgrade(), choices.get(picker.selected() as usize)) else {
                return;
            };
            app.settings.borrow_mut().review_model = Some(engine.id());
            app.settings.borrow().save();
            // Each model keeps its own review of a match.
            load(t.clone());
        });
    }
    let t = target.clone();
    again.connect_clicked(move |_| match data::review_engine(t.model().as_deref()) {
        Ok(engine) => write(t.clone(), engine),
        Err(e) => failed(&t, &e),
    });
    load(target);
    group
}

/// A boxed list holding one row.
fn single(row: &impl IsA<gtk::Widget>) -> gtk::ListBox {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    list.append(row);
    list
}

fn escape(text: &str) -> glib::GString {
    glib::markup_escape_text(text)
}

fn failed(t: &Target, e: &anyhow::Error) {
    let row = adw::ActionRow::builder()
        .title("Couldn't write the review")
        .subtitle(escape(&format!("{e:#}")).as_str())
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    let retry = gtk::Button::builder().label("Try again").valign(gtk::Align::Center).build();
    let again = t.clone();
    retry.connect_clicked(move |_| load(again.clone()));
    row.add_suffix(&retry);
    t.body.set_child(Some(&single(&row)));
}

/// Show the saved review, or the offer to write one.
fn load(t: Target) {
    t.again.set_visible(false);
    let (db, match_id, steamid, model) = (t.db.clone(), t.match_id, t.steamid, t.model());
    glib::spawn_future_local(async move {
        match background(move || data::review_state(&db, match_id, steamid, model.as_deref())).await {
            Ok(ReviewState::Saved(written)) => show(&t, &written),
            Ok(ReviewState::Ready(engine)) => {
                let subtitle = match engine {
                    Engine::Claude(_) => {
                        "Usually takes under a minute. Sends this match's stats to Anthropic through \
                         your Claude account; other players' names are left out."
                    }
                    Engine::Local(_) => {
                        "Takes about 10 seconds and uses the graphics card. Nothing leaves this computer."
                    }
                };
                let row = adw::ActionRow::builder()
                    .title(escape(&format!("Have {} review this match", engine.title())).as_str())
                    .subtitle(subtitle)
                    .build();
                let button = gtk::Button::builder().label("Write review").valign(gtk::Align::Center).build();
                button.add_css_class("suggested-action");
                let target = t.clone();
                button.connect_clicked(move |_| write(target.clone(), engine.clone()));
                row.add_suffix(&button);
                t.body.set_child(Some(&single(&row)));
            }
            Ok(ReviewState::NoEngine(why)) => {
                let row = adw::ActionRow::builder()
                    .title("Nothing to write a review with")
                    .subtitle(escape(&why).as_str())
                    .build();
                t.body.set_child(Some(&single(&row)));
            }
            Err(e) => failed(&t, &e),
        }
    });
}

/// Have the engine write a review, showing how far it is.
fn write(t: Target, engine: Engine) {
    t.again.set_visible(false);
    t.set_busy(true);
    let row = match &engine {
        Engine::Claude(_) => adw::ActionRow::builder()
            .title(escape(&format!("{} is reviewing the match…", engine.title())).as_str())
            .subtitle("This usually takes under a minute.")
            .build(),
        Engine::Local(_) => adw::ActionRow::builder().title("Loading the model…").build(),
    };
    row.add_prefix(&adw::Spinner::new());
    t.body.set_child(Some(&single(&row)));

    // The worker counts the pieces of text it has written; the row shows the count.
    let written = Arc::new(AtomicUsize::new(0));
    let done = Arc::new(AtomicBool::new(false));
    let (count, finished, progress) = (written.clone(), done.clone(), row.clone());
    glib::timeout_add_local(Duration::from_millis(150), move || {
        if finished.load(Ordering::Relaxed) {
            return glib::ControlFlow::Break;
        }
        let n = count.load(Ordering::Relaxed);
        if n > 0 {
            progress.set_title("Writing the review…");
            // A piece is most of a word; round so the number doesn't flicker.
            progress.set_subtitle(&format!("About {} words so far", (n * 7 / 10).div_ceil(10) * 10));
        }
        glib::ControlFlow::Continue
    });

    let (db, match_id, steamid) = (t.db.clone(), t.match_id, t.steamid);
    glib::spawn_future_local(async move {
        let result = background(move || data::write_review(&db, match_id, steamid, &engine, &written)).await;
        done.store(true, Ordering::Relaxed);
        t.set_busy(false);
        match result {
            Ok(written) => show(&t, &written),
            Err(e) => failed(&t, &e),
        }
    });
}

fn show(t: &Target, written: &Written) {
    let review = &written.review;
    let content = ui::vbox(12);

    let summary = ui::styled(&review.summary, &["body"]);
    summary.set_xalign(0.0);
    content.append(&summary);

    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    for focus in &review.focus {
        let row = adw::ActionRow::builder()
            .title(escape(&focus.title).as_str())
            .subtitle(format!("{}\n<b>Try:</b> {}", escape(&focus.evidence), escape(&focus.advice)).as_str())
            .build();
        let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
        icon.add_css_class("warning");
        row.add_prefix(&icon);
        let rounds = match focus.rounds.as_slice() {
            [] => String::new(),
            [one] => format!(" · round {one}"),
            many => format!(" · rounds {}", many.iter().map(i32::to_string).collect::<Vec<_>>().join(", ")),
        };
        let area = ui::styled(&format!("{}{rounds}", capitalize(&focus.area)), &["caption", "dim-label"]);
        area.set_valign(gtk::Align::Start);
        area.set_margin_top(12);
        area.set_wrap(false);
        row.add_suffix(&area);
        list.append(&row);
    }
    for strength in &review.strengths {
        let row = adw::ActionRow::builder().title(escape(strength).as_str()).build();
        let icon = gtk::Image::from_icon_name("object-select-symbolic");
        icon.add_css_class("success");
        row.add_prefix(&icon);
        list.append(&row);
    }
    content.append(&list);

    if !review.rewatch.is_empty() {
        content.append(&ui::styled("Rewatch in the demo", &["heading"]));
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        for r in &review.rewatch {
            let row = adw::ActionRow::builder()
                .title(escape(&format!("Round {} at {}", r.round, r.time)).as_str())
                .subtitle(escape(&r.why).as_str())
                .activatable(true)
                .tooltip_text("Watch the round on the map")
                .build();
            row.add_prefix(&gtk::Image::from_icon_name("media-playback-start-symbolic"));
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            let (app, match_id, steamid) = (t.app.clone(), t.match_id, t.steamid);
            let (round, time, why) = (r.round, r.time.clone(), r.why.clone());
            row.connect_activated(move |row| {
                let Some(app) = app.upgrade() else { return };
                let moment = replay::Moment { match_id, steamid, round, time: time.clone(), why: why.clone() };
                replay::open(&app, row, moment);
            });
            list.append(&row);
        }
        content.append(&list);
    }
    if !review.plan.is_empty() {
        content.append(&ui::styled("Next match", &["heading"]));
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        for (i, step) in review.plan.iter().enumerate() {
            let row = adw::ActionRow::builder().title(escape(step).as_str()).build();
            row.add_prefix(&ui::styled(&(i + 1).to_string(), &["heading", "numeric", "dim-label"]));
            list.append(&row);
        }
        content.append(&list);
    }

    let mut note = format!("Written by {} on {}.", model_title(&written.model), ui::date(written.created_at));
    if !written.unsupported.is_empty() {
        note.push_str(&format!(
            " It mentions numbers that aren't in the match's stats, so check them: {}.",
            written.unsupported.join(", ")
        ));
    }
    let note = ui::styled(&note, &["caption", "dim-label"]);
    note.set_xalign(0.0);
    content.append(&note);
    t.body.set_child(Some(&content));

    t.again.set_visible(true);
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}
