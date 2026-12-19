//! The "AI review" group on the match page: a review of one player's match
//! written by a local model (see `cs2a review`), shown if one is saved and
//! written on request otherwise.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;

use adw::prelude::*;
use cs2_cli::review::Written;
use gtk::glib;

use crate::background;
use crate::data::{self, ReviewState};
use crate::ui;

/// Whose match to review. Cheap to clone into callbacks.
#[derive(Clone)]
struct Target {
    db: PathBuf,
    match_id: i64,
    steamid: u64,
    group: adw::PreferencesGroup,
    body: adw::Bin,
}

pub fn section(db: PathBuf, match_id: i64, steamid: u64) -> adw::PreferencesGroup {
    let group = ui::group("AI review", None);
    let body = adw::Bin::new();
    group.add(&body);
    let target = Target { db, match_id, steamid, group: group.clone(), body };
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
    t.group.set_header_suffix(gtk::Widget::NONE);
    let (db, match_id, steamid) = (t.db.clone(), t.match_id, t.steamid);
    glib::spawn_future_local(async move {
        match background(move || data::review_state(&db, match_id, steamid)).await {
            Ok(ReviewState::Saved(written)) => show(&t, &written),
            Ok(ReviewState::Ready { model }) => {
                let row = adw::ActionRow::builder()
                    .title(escape(&format!("Have {model} review this match")).as_str())
                    .subtitle("Takes about 10 seconds and uses the graphics card. Nothing leaves this computer.")
                    .build();
                let button = gtk::Button::builder().label("Write review").valign(gtk::Align::Center).build();
                button.add_css_class("suggested-action");
                let target = t.clone();
                button.connect_clicked(move |_| write(target.clone()));
                row.add_suffix(&button);
                t.body.set_child(Some(&single(&row)));
            }
            Ok(ReviewState::NoModel) => {
                let row = adw::ActionRow::builder()
                    .title("No model installed")
                    .subtitle("Run “cs2a model pull” in a terminal to download one (6.7 GB), then reopen this match.")
                    .build();
                t.body.set_child(Some(&single(&row)));
            }
            Err(e) => failed(&t, &e),
        }
    });
}

/// Have the model write a review, showing how far it is.
fn write(t: Target) {
    t.group.set_header_suffix(gtk::Widget::NONE);
    let row = adw::ActionRow::builder().title("Loading the model…").build();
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
        let result = background(move || data::write_review(&db, match_id, steamid, &written)).await;
        done.store(true, Ordering::Relaxed);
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
        let area = ui::styled(&capitalize(&focus.area), &["caption", "dim-label"]);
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

    let mut note = format!("Written by {} on {}.", data::model_title(&written.model), ui::date(written.created_at));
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

    let again = gtk::Button::builder()
        .icon_name("view-refresh-symbolic")
        .tooltip_text("Write a new review")
        .valign(gtk::Align::Center)
        .build();
    again.add_css_class("flat");
    let target = t.clone();
    again.connect_clicked(move |_| write(target.clone()));
    t.group.set_header_suffix(Some(&again));
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}
