//! Coaching's Report and Ask pages: what to work on from your last matches
//! and the goals you track, and questions about your matches.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use adw::prelude::*;
use anyhow::Result;
use cs2_cli::ask::{Exchange, Reply, Stage};
use cs2_cli::coach::{self, Priority, Report};
use cs2_cli::goals::{self, Measure, Progress, Verdict};
use cs2_cli::habits;
use gtk::glib;

use super::ai_panel::{MatchNames, Panel, Text, caption, focus_row, line, lines, match_names, moment_row, paragraph};
use crate::ui::{self, boxed_list};
use crate::{App, LocalFuture, background, data};

/// More matches than this and the report is about how you used to play.
const MOST_MATCHES: usize = 30;

pub fn render_report(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    render(app, "Report", report_view)
}

pub fn render_ask(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    render(app, "Ask", ask_view)
}

/// A page with `view` under its title.
fn render(app: Rc<App>, title: &'static str, view: fn(&Rc<App>, u64, MatchNames) -> gtk::Widget) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let steamid = app.require_player()?;
        let names = match_names(&*app.summary().await?);
        let content = ui::vbox(12);
        content.append(&ui::styled(title, &["title-1"]));
        content.append(&view(&app, steamid, names));
        Ok(ui::page(&content, super::COACHING_WIDTH).upcast())
    })
}

/// The report and the goals set from it, which change each other: a tracked
/// priority is a goal, and a goal's button in the report is off.
struct Goals {
    app: Weak<App>,
    steamid: u64,
    list: glib::WeakRef<adw::Bin>,
    now: RefCell<Vec<Progress>>,
    /// The report's "Track" buttons, by what they would measure.
    track: RefCell<Vec<(String, glib::WeakRef<gtk::Button>)>>,
}

impl Goals {
    fn load(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else { return };
        let (db, steamid, weak) = (app.db.clone(), self.steamid, Rc::downgrade(self));
        glib::spawn_future_local(async move {
            let goals = background(move || data::goals(&db, steamid)).await;
            let Some(this) = weak.upgrade() else { return };
            match goals {
                Ok(goals) => {
                    this.now.replace(goals);
                    this.show();
                }
                Err(e) => this.toast(&format!("Couldn't read your goals: {e:#}")),
            }
        });
    }

    fn toast(&self, text: &str) {
        if let Some(app) = self.app.upgrade() {
            app.toast(text);
        }
    }

    fn show(self: &Rc<Self>) {
        let Some(bin) = self.list.upgrade() else { return };
        let list = boxed_list();
        let now = self.now.borrow();
        if now.is_empty() {
            list.append(
                &adw::ActionRow::builder()
                    .title("No goals yet")
                    .subtitle("Track one of the report's priorities, and your next matches show whether it gets better.")
                    .build(),
            );
        }
        for p in now.iter() {
            list.append(&self.row(p));
        }
        bin.set_child(Some(&list));
        self.update_buttons();
    }

    fn row(self: &Rc<Self>, p: &Progress) -> adw::ActionRow {
        let row = adw::ActionRow::builder()
            .title(ui::escape(&p.goal.title).as_str())
            .subtitle(ui::escape(&format!("{}: {}", p.measure.label(), p.values())).as_str())
            .build();
        let (text, class) = match p.verdict {
            Verdict::TooEarly => (format!("{} of {} matches", p.matches.min(goals::ENOUGH), goals::ENOUGH), "dim-label"),
            Verdict::Better => ("▲ Better".into(), "success"),
            Verdict::Same => ("About the same".into(), "dim-label"),
            Verdict::Worse => ("▼ Worse".into(), "error"),
        };
        let verdict = ui::styled(&text, &[class]);
        verdict.set_wrap(false);
        verdict.set_valign(gtk::Align::Center);
        if p.verdict == Verdict::TooEarly {
            verdict.set_tooltip_text(Some("Matches played since you set it: fewer say little"));
        }
        row.add_suffix(&verdict);
        let close = ui::icon_button("object-select-symbolic", "Done with this goal");
        let (weak, id) = (Rc::downgrade(self), p.goal.id);
        close.connect_clicked(move |button| {
            let Some(this) = weak.upgrade() else { return };
            button.set_sensitive(false);
            this.change(move |db, steamid| data::close_goal(db, steamid, id));
        });
        row.add_suffix(&close);
        row
    }

    /// Change the goals in the database, then show them again.
    fn change(self: &Rc<Self>, change: impl FnOnce(&std::path::Path, u64) -> anyhow::Result<()> + Send + 'static) {
        let Some(app) = self.app.upgrade() else { return };
        let weak = Rc::downgrade(self);
        app.write(self.steamid, change, move |_| {
            if let Some(this) = weak.upgrade() {
                this.load();
            }
        });
    }

    /// A priority can be tracked once, and only a few at a time.
    fn update_buttons(&self) {
        let now = self.now.borrow();
        self.track.borrow_mut().retain(|(measure, button)| {
            let Some(button) = button.upgrade() else { return false };
            let tracked = now.iter().any(|p| p.goal.measure == *measure);
            button.set_label(if tracked { "Tracked" } else { "Track" });
            button.set_sensitive(!tracked && now.len() < goals::MOST);
            button.set_tooltip_text(Some(&match tracked {
                true => "One of your goals above".to_string(),
                false if now.len() >= goals::MOST => format!("You already have {} goals: finish one first", goals::MOST),
                false => "Make it a goal: your next matches are compared with those before".to_string(),
            }));
            true
        });
    }

    /// The button that makes `p` a goal, if it can be measured.
    fn track_button(self: &Rc<Self>, p: &Priority) -> Option<gtk::Button> {
        Measure::parse(&p.measure)?;
        let button = gtk::Button::builder().label("Track").valign(gtk::Align::Center).build();
        let (weak, p) = (Rc::downgrade(self), p.clone());
        self.track.borrow_mut().push((p.measure.clone(), button.downgrade()));
        button.connect_clicked(move |button| {
            let Some(this) = weak.upgrade() else { return };
            button.set_sensitive(false);
            let p = p.clone();
            this.change(move |db, steamid| data::add_goal(db, steamid, &p));
        });
        Some(button)
    }
}

fn report_view(app: &Rc<App>, steamid: u64, names: MatchNames) -> gtk::Widget {
    let content = ui::vbox(24);
    let list = adw::Bin::new();
    let goals_group = ui::group("Your goals", None);
    goals_group.add(&list);
    let goals = Rc::new(Goals {
        app: Rc::downgrade(app),
        steamid,
        list: list.downgrade(),
        now: RefCell::default(),
        track: RefCell::default(),
    });
    goals.load();

    let last = app.settings.borrow().last.clamp(coach::MIN_MATCHES, MOST_MATCHES);
    let played = names.len().min(last);
    let weak = Rc::downgrade(app);
    let show_goals = goals.clone();
    let text = Text {
        key: format!("report/{steamid}/{last}"),
        what: "report",
        offer: format!("Find out what to work on from your last {played} matches"),
        button: "Write Report",
        read: Arc::new(move |store, engine| coach::saved(store, steamid, last, engine)),
        since: Some(Arc::new(move |store, written| habits::matches_since(store, steamid, None, written))),
        write: Arc::new(move |store, engine, on_text| coach::write(store, steamid, last, engine, on_text)),
        show: Box::new(move |written| show_report(&weak, steamid, &names, &show_goals, &written.answer)),
    };
    let report = Panel::group(app, "Coach report", Some("What repeats across your matches, and what to do about it"), text);
    content.append(&goals_group);
    content.append(&report);
    let held = RefCell::new(Some(goals));
    content.connect_destroy(move |_| drop(held.take()));
    content.upcast()
}

fn show_report(app: &Weak<App>, steamid: u64, names: &MatchNames, goals: &Rc<Goals>, report: &Report) -> gtk::Widget {
    let content = ui::vbox(12);
    content.append(&paragraph(&report.summary));
    if !report.follow_up.is_empty() {
        content.append(&ui::section_title("On your goals"));
        content.append(&lines(&report.follow_up, "mark-location-symbolic", "accent"));
    }
    content.append(&ui::section_title("Work on"));
    for p in &report.priorities {
        let list = boxed_list();
        let row = focus_row(&p.title, &p.evidence, &p.advice);
        if let Some(track) = goals.track_button(p) {
            row.add_suffix(&track);
        }
        list.append(&row);
        for example in &p.examples {
            list.append(&moment_row(app, steamid, names, example));
        }
        content.append(&list);
    }
    goals.update_buttons();
    if !report.strengths.is_empty() {
        content.append(&ui::section_title("Keep doing"));
        content.append(&lines(&report.strengths, "object-select-symbolic", "success"));
    }
    if !report.plan.is_empty() {
        content.append(&ui::section_title("Next matches"));
        content.append(&lines(&report.plan, "go-next-symbolic", "dim-label"));
    }
    content.upcast()
}

/// The questions asked since the app was opened, kept while the page is
/// built again. Nothing of it is saved.
#[derive(Default)]
struct Asked {
    steamid: u64,
    /// Oldest first.
    done: Vec<(String, Result<Reply, String>)>,
    /// The question being answered, and how far it is.
    pending: Option<(String, Arc<Mutex<Stage>>)>,
    /// What is typed in the entry.
    typed: String,
    /// The answers on the page as it is now.
    list: glib::WeakRef<gtk::Box>,
}

thread_local! {
    static ASKED: RefCell<Asked> = RefCell::default();
}

const EXAMPLES: [&str; 4] = [
    "What loses me the most rounds?",
    "Why do I lose my T sides?",
    "Which map should I play less?",
    "What went wrong in my last match?",
];

fn ask_view(app: &Rc<App>, steamid: u64, names: MatchNames) -> gtk::Widget {
    let content = ui::vbox(12);
    content.append(&caption(
        "Ask about your matches, your habits or one round. The model on this computer looks up your stats, then answers. \
         It can be wrong: the rounds it names open in the replay.",
    ));
    let entry = gtk::Entry::builder().hexpand(true).placeholder_text("Ask about your matches").build();
    entry.update_property(&[gtk::accessible::Property::Label("Your question")]);
    let send = gtk::Button::builder().label("Ask").build();
    send.add_css_class("suggested-action");
    let bar = ui::hbox(6);
    bar.append(&entry);
    bar.append(&send);
    content.append(&bar);
    let list = ui::vbox(18);
    list.set_margin_top(6);
    content.append(&list);

    ASKED.with_borrow_mut(|a| {
        // Another player's answers aren't this one's; a question still
        // being answered is dropped with them.
        if a.steamid != steamid {
            *a = Asked { steamid, ..Default::default() };
        }
        a.list = list.downgrade();
        entry.set_text(&a.typed);
    });
    entry.connect_changed(|entry| ASKED.with_borrow_mut(|a| a.typed = entry.text().into()));
    let weak = Rc::downgrade(app);
    let ask = Rc::new(glib::clone!(
        #[weak]
        entry,
        #[strong]
        names,
        move |question: &str| {
            if let Some(app) = weak.upgrade()
                && start(&app, steamid, question, &names)
            {
                entry.set_text("");
            }
        }
    ));
    let a = ask.clone();
    entry.connect_activate(move |entry| a(&entry.text()));
    let a = ask.clone();
    send.connect_clicked(glib::clone!(
        #[weak]
        entry,
        move |_| a(&entry.text())
    ));
    show_answers(&Rc::downgrade(app), steamid, &names);
    content.upcast()
}

/// Have the model answer `question`. False when it can't be asked now.
fn start(app: &Rc<App>, steamid: u64, question: &str, names: &MatchNames) -> bool {
    let question = question.trim().to_string();
    if question.is_empty() {
        return false;
    }
    if ASKED.with_borrow(|a| a.pending.is_some()) {
        app.toast("One question at a time: the last one is still being answered");
        return false;
    }
    let engine = match data::engine_or_why(None) {
        Ok(engine) => engine,
        Err(why) => {
            app.toast(&why);
            return false;
        }
    };
    let in_use = match app.use_model() {
        Ok(in_use) => in_use,
        Err(e) => {
            app.toast(&format!("{e:#}"));
            return false;
        }
    };
    let stage = Arc::new(Mutex::new(Stage::Choosing));
    let before: Vec<Exchange> = ASKED.with_borrow_mut(|a| {
        a.pending = Some((question.clone(), stage.clone()));
        let answered = a.done.iter().filter_map(|(q, r)| Some((q, r.as_ref().ok()?)));
        answered.map(|(question, r)| Exchange { question: question.clone(), answer: r.answer.clone() }).collect()
    });
    let weak = Rc::downgrade(app);
    show_answers(&weak, steamid, names);
    let (db, names, asked, at) = (app.db.clone(), names.clone(), question.clone(), stage.clone());
    glib::spawn_future_local(async move {
        let reply = background(move || {
            data::ask(&db, steamid, &engine, &asked, &before, |s| {
                *at.lock().unwrap_or_else(PoisonError::into_inner) = s;
            })
        })
        .await;
        drop(in_use);
        let mine = ASKED.with_borrow_mut(|a| {
            // Another player was picked meanwhile.
            let mine = a.pending.as_ref().is_some_and(|(_, s)| Arc::ptr_eq(s, &stage));
            if mine {
                a.pending = None;
                a.done.push((question, reply.map_err(|e| format!("{e:#}"))));
            }
            mine
        });
        if mine {
            show_answers(&weak, steamid, &names);
        }
    });
    true
}

/// Fill the page's list: the question being answered, then the answers, newest first.
fn show_answers(app: &Weak<App>, steamid: u64, names: &MatchNames) {
    let Some(list) = ASKED.with_borrow(|a| a.list.upgrade()) else { return };
    while let Some(child) = list.first_child() {
        list.remove(&child);
    }
    ASKED.with_borrow(|a| {
        if let Some((question, stage)) = &a.pending {
            let row = adw::ActionRow::builder().title(ui::escape(question).as_str()).subtitle(Stage::Choosing.text()).build();
            row.add_prefix(&adw::Spinner::new());
            list.append(&ui::single(&row));
            let (row, stage) = (row.downgrade(), Arc::downgrade(stage));
            glib::timeout_add_local(Duration::from_millis(150), move || {
                let (Some(row), Some(stage)) = (row.upgrade(), stage.upgrade()) else { return glib::ControlFlow::Break };
                row.set_subtitle(stage.lock().unwrap_or_else(PoisonError::into_inner).text());
                glib::ControlFlow::Continue
            });
        }
        for (question, reply) in a.done.iter().rev() {
            list.append(&answer(app, steamid, names, question, reply));
        }
        if a.pending.is_none() && a.done.is_empty() {
            let examples = boxed_list();
            for example in EXAMPLES {
                let row = adw::ActionRow::builder().title(example).activatable(true).build();
                row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
                let (app, names) = (app.clone(), names.clone());
                row.connect_activated(move |_| {
                    if let Some(app) = app.upgrade() {
                        start(&app, steamid, example, &names);
                    }
                });
                examples.append(&row);
            }
            list.append(&examples);
        }
    });
}

fn answer(app: &Weak<App>, steamid: u64, names: &MatchNames, question: &str, reply: &Result<Reply, String>) -> gtk::Widget {
    let content = ui::vbox(8);
    let title = ui::styled(question, &["heading"]);
    title.set_xalign(0.0);
    content.append(&title);
    match reply {
        Ok(reply) => {
            content.append(&paragraph(&reply.answer));
            if !reply.rewatch.is_empty() {
                let rounds = boxed_list();
                for moment in &reply.rewatch {
                    rounds.append(&moment_row(app, steamid, names, moment));
                }
                content.append(&rounds);
            }
            let mut note = match reply.looked_at.as_slice() {
                [] => "Answered without looking anything up.".to_string(),
                all => format!("Looked at {}.", all.join("; ")),
            };
            if !reply.unsupported.is_empty() {
                note.push_str(&format!(" It mentions numbers that weren't looked up, so check them: {}.", reply.unsupported.join(", ")));
            }
            content.append(&caption(&note));
        }
        Err(e) => content.append(&ui::single(&line(&format!("Couldn't answer: {e}"), "dialog-warning-symbolic", "warning"))),
    }
    content.upcast()
}
