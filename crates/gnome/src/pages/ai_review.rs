//! The "AI review" group on the match page: a review of one player's match
//! written by a model on this computer (see `prem-track-btw review`), shown if one is
//! saved and written on request otherwise.

use std::cell::{Cell, RefCell};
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
    /// The model picked in the header for this match, as `prem-track-btw review
    /// --model` takes it; `None` for the default from the preferences.
    picked: Rc<RefCell<Option<String>>>,
    /// A review is being written.
    busy: Rc<Cell<bool>>,
}

impl Target {
    fn model(&self) -> Option<String> {
        self.picked.borrow().clone()
    }

    /// While a review is being written the model can't be changed.
    fn set_busy(&self, busy: bool) {
        self.busy.set(busy);
        if let Some(picker) = &self.picker {
            picker.set_sensitive(!busy);
        }
    }
}

pub fn section(app: &Rc<App>, match_id: i64, steamid: u64) -> adw::PreferencesGroup {
    let group = ui::group("AI review", None);
    let body = adw::Bin::new();
    group.add(&body);
    let busy = Rc::new(Cell::new(false));
    fill(app, &group, &body, match_id, steamid, &busy);

    // The preferences change which models there are and which is the
    // default: show the group again then, unless a review is being written.
    let (weak_app, weak_group, weak_body) = (Rc::downgrade(app), group.downgrade(), body.downgrade());
    app.on_models_changed(move || {
        let (Some(app), Some(group), Some(body)) = (weak_app.upgrade(), weak_group.upgrade(), weak_body.upgrade())
        else {
            return false;
        };
        if !busy.get() {
            fill(&app, &group, &body, match_id, steamid, &busy);
        }
        true
    });
    group
}

/// The group's header (the model picker and "write again") and its body, from
/// the models installed and the default set now.
fn fill(
    app: &Rc<App>,
    group: &adw::PreferencesGroup,
    body: &adw::Bin,
    match_id: i64,
    steamid: u64,
    busy: &Rc<Cell<bool>>,
) {
    let again = ui::icon_button("view-refresh-symbolic", "Write a new review");
    again.set_visible(false);
    let header = ui::hbox(6);
    let choices = Engine::choices();
    let default = data::review_engine(None).ok().and_then(|e| choices.iter().position(|c| *c == e));
    let picker = (choices.len() > 1).then(|| {
        let titles: Vec<String> = choices.iter().map(Engine::title).collect();
        let model = gtk::StringList::new(&titles.iter().map(String::as_str).collect::<Vec<_>>());
        gtk::DropDown::builder()
            .model(&model)
            .selected(default.unwrap_or(0) as u32)
            .valign(gtk::Align::Center)
            .tooltip_text("Which model writes the review; the default is set in Preferences")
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
        body: body.clone(),
        picker: picker.clone(),
        again: again.clone(),
        // Without a default among the choices, the picker shows the first
        // one: that is then the one used.
        picked: Rc::new(RefCell::new(match (&picker, default) {
            (Some(_), None) => choices.first().map(Engine::id),
            _ => None,
        })),
        busy: busy.clone(),
    };
    if let Some(picker) = picker {
        let t = target.clone();
        picker.connect_selected_notify(move |picker| {
            let Some(engine) = choices.get(picker.selected() as usize) else { return };
            t.picked.replace(Some(engine.id()));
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
}

fn failed(t: &Target, e: &anyhow::Error) {
    let row = adw::ActionRow::builder()
        .title("Couldn't write the review")
        .subtitle(ui::escape(&format!("{e:#}")).as_str())
        .build();
    row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    let retry = gtk::Button::builder().label("Try again").valign(gtk::Align::Center).build();
    let again = t.clone();
    retry.connect_clicked(move |_| load(again.clone()));
    row.add_suffix(&retry);
    t.body.set_child(Some(&ui::single(&row)));
}

/// Show the saved review, or the offer to write one.
fn load(t: Target) {
    t.again.set_visible(false);
    let (db, match_id, steamid, model) = (t.db.clone(), t.match_id, t.steamid, t.model());
    glib::spawn_future_local(async move {
        match background(move || data::review_state(&db, match_id, steamid, model.as_deref())).await {
            Ok(ReviewState::Saved(written)) => show(&t, &written),
            Ok(ReviewState::Ready(engine)) => {
                let row = adw::ActionRow::builder()
                    .title(ui::escape(&format!("Have {} review this match", engine.title())).as_str())
                    .subtitle("Takes about half a minute and uses the graphics card. Nothing leaves this computer.")
                    .build();
                let button = gtk::Button::builder().label("Write review").valign(gtk::Align::Center).build();
                button.add_css_class("suggested-action");
                let target = t.clone();
                button.connect_clicked(move |_| write(target.clone(), engine.clone()));
                row.add_suffix(&button);
                t.body.set_child(Some(&ui::single(&row)));
            }
            Ok(ReviewState::NoEngine(why)) => {
                let row = adw::ActionRow::builder()
                    .title("Nothing to write a review with")
                    .subtitle(ui::escape(&why).as_str())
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
                t.body.set_child(Some(&ui::single(&row)));
            }
            Err(e) => failed(&t, &e),
        }
    });
}

/// Have the engine write a review, showing how far it is.
fn write(t: Target, engine: Engine) {
    let Some(app) = t.app.upgrade() else { return };
    // The model's file may be on its way to another folder.
    if app.moving_models.get() {
        failed(&t, &anyhow::anyhow!("the models are being moved to another folder: try again once they are there"));
        return;
    }
    app.reviews.set(app.reviews.get() + 1);
    t.again.set_visible(false);
    t.set_busy(true);
    let row = adw::ActionRow::builder().title("Loading the model…").build();
    row.add_prefix(&adw::Spinner::new());
    t.body.set_child(Some(&ui::single(&row)));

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
        app.reviews.set(app.reviews.get().saturating_sub(1));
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
            .title(ui::escape(&focus.title).as_str())
            .subtitle(format!("{}\n<b>Try:</b> {}", ui::escape(&focus.evidence), ui::escape(&focus.advice)).as_str())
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
        // A long list of rounds wraps rather than widening the page.
        area.set_max_width_chars(24);
        area.set_xalign(1.0);
        area.set_justify(gtk::Justification::Right);
        row.add_suffix(&area);
        list.append(&row);
    }
    for strength in &review.strengths {
        let row = adw::ActionRow::builder().title(ui::escape(strength).as_str()).build();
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
                .title(ui::escape(&format!("Round {} at {}", r.round, r.time)).as_str())
                .subtitle(ui::escape(&r.why).as_str())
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
            let row = adw::ActionRow::builder().title(ui::escape(step).as_str()).build();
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
