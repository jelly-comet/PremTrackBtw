//! Coaching: the coach's report and your questions (see [`super::coach`]),
//! and your profile as a form (your role, where you play each map,
//! what you are working on, your strengths, other notes), which full AI
//! reviews read as `my-profile.md` next to the match. Your stats fill in
//! what is empty, and a local model can suggest your role and focus.
//! Below it, the other note files in the knowledge folder.

use std::cell::RefCell;
use std::rc::{Rc, Weak};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use adw::prelude::*;
use anyhow::Result;
use cs2_cli::profile::{self, MAX_LINES, MapNotes, Profile, Queue, Saved, Stats};
use cs2_cli::{knowledge, local};
use gtk::glib;

use super::coach;
use crate::ui;
use crate::{App, LocalFuture, background, data};

/// What the page keeps while it is built again (a sync builds every tab
/// again) and while you look at other tabs.
struct Session {
    /// The view that is open, by name.
    view: &'static str,
    /// The answers being edited; `None` before the page is first shown.
    profile: Option<Profile>,
    /// Why the model suggested the roles it did.
    why: Option<String>,
    /// The model is writing suggestions.
    drafting: bool,
    /// Whose stats the answers were first filled in from, and what that
    /// gave, when nothing was saved yet: another player's stats fill them
    /// in again, unless they were changed since.
    prefill: Option<(u64, Profile)>,
}

thread_local! {
    static SESSION: RefCell<Session> =
        const { RefCell::new(Session { view: VIEWS[0].0, profile: None, why: None, drafting: false, prefill: None }) };
}

/// The page's views, by name, with their titles.
const VIEWS: [(&str, &str); 3] = [("report", "Report"), ("ask", "Ask"), ("profile", "Profile")];

/// The answers being edited.
fn current() -> Profile {
    SESSION.with_borrow(|s| s.profile.clone().unwrap_or_default())
}

/// Look at the answers being edited without copying them.
fn with_profile<R>(f: impl FnOnce(&Profile) -> R) -> R {
    SESSION.with_borrow(|s| f(s.profile.as_ref().unwrap_or(&Profile::default())))
}

fn drafting() -> bool {
    SESSION.with_borrow(|s| s.drafting)
}

const SUGGEST_TOOLTIP: &str = "Have the local model suggest your role, what to work on and your strengths from your stats";

/// The titles of the entries for "working on" and "strengths".
const LINE_TITLES: [&str; MAX_LINES] = ["First", "Second", "Third"];

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let steamid = app.require_player()?;
        let last = app.settings.borrow().last;
        let areas = app.skills(last).await?.families.clone();
        let db = app.db.clone();
        // Answers that can't be read don't stand in the way of the page.
        let (stats, saved) = background(move || Ok((data::coaching_stats(&db, steamid, areas)?, Profile::load()))).await?;
        let names = super::ai_panel::match_names(&*app.summary().await?);

        let content = ui::vbox(6);
        content.append(&ui::styled("Coaching", &["title-1"]));
        let toggles = adw::ToggleGroup::builder().halign(gtk::Align::Start).margin_top(6).margin_bottom(12).build();
        // Each view as wide as it needs: the Profile form is wider than a narrow window.
        let stack = gtk::Stack::builder().hhomogeneous(false).vhomogeneous(false).build();
        let views =
            [coach::report_view(&app, steamid, names.clone()), coach::ask_view(&app, steamid, names), Editor::view(&app, steamid, stats, saved)];
        for ((name, title), view) in VIEWS.into_iter().zip(views) {
            toggles.add(adw::Toggle::builder().name(name).label(title).build());
            stack.add_named(&view, Some(name));
        }
        let open = SESSION.with_borrow(|s| s.view);
        toggles.set_active_name(Some(open));
        stack.set_visible_child_name(open);
        let shown = stack.clone();
        toggles.connect_active_name_notify(move |t| {
            let Some((name, _)) = VIEWS.into_iter().find(|(name, _)| t.active_name().is_some_and(|n| n == *name)) else { return };
            SESSION.with_borrow_mut(|s| s.view = name);
            shown.set_visible_child_name(name);
        });
        content.append(&toggles);
        content.append(&stack);
        Ok(ui::page(&content, 760).upcast())
    })
}

struct Editor {
    app: Weak<App>,
    stats: Stats,
    /// The answers as saved, `None` before the first save.
    saved: RefCell<Option<Profile>>,
    /// The form, built again when suggestions fill it in.
    form: adw::Bin,
    /// What the model is doing, or what was filled in.
    status: adw::Bin,
    preview: gtk::Label,
    save: gtk::Button,
    save_state: gtk::Label,
    fill: gtk::Button,
    suggest: gtk::Button,
}

impl Editor {
    /// The Profile view, holding its editor.
    fn view(app: &Rc<App>, steamid: u64, stats: Stats, saved: Result<Option<Profile>>) -> gtk::Widget {
        let (saved, unreadable) = match saved {
            Ok(saved) => (saved, None),
            Err(e) => (None, Some(e)),
        };
        let saved = saved.map(|mut p| {
            p.drop_empty_maps();
            p
        });
        // A first visit starts from your stats, and so does the first with
        // another player picked, while those of the one before are untouched.
        let mut prefilled = false;
        SESSION.with_borrow_mut(|s| {
            let stale = saved.is_none()
                && s.prefill.as_ref().is_some_and(|(id, filled)| *id != steamid && s.profile.as_ref() == Some(filled));
            if stale {
                s.profile = None;
            }
            if s.profile.is_none() {
                s.prefill = None;
                s.profile = Some(saved.clone().unwrap_or_else(|| {
                    let mut p = Profile::default();
                    prefilled = profile::prefill(&mut p, &stats);
                    s.prefill = Some((steamid, p.clone()));
                    p
                }));
            }
        });

        let content = ui::vbox(6);
        let intro = ui::styled(
            "What full AI reviews know about you. Saving writes my-profile.md to your notes folder, which every full review reads next to the match.",
            &["dim-label"],
        );
        intro.set_xalign(0.0);
        content.append(&intro);

        let buttons = ui::hbox(6);
        buttons.set_margin_top(12);
        let fill = gtk::Button::builder()
            .label("Fill From My Stats")
            .tooltip_text("Fill in what is still empty from your saved matches")
            .build();
        let suggest = gtk::Button::builder()
            .label("Suggest With AI")
            .tooltip_text(SUGGEST_TOOLTIP)
            .build();
        let spacer = gtk::Box::builder().hexpand(true).build();
        let save_state = ui::styled("", &["caption", "dim-label"]);
        save_state.set_valign(gtk::Align::Center);
        save_state.set_wrap(false);
        let save = gtk::Button::builder().label("Save").build();
        save.add_css_class("suggested-action");
        for b in [fill.upcast_ref::<gtk::Widget>(), suggest.upcast_ref(), spacer.upcast_ref(), save_state.upcast_ref(), save.upcast_ref()] {
            buttons.append(b);
        }
        content.append(&buttons);
        let status = adw::Bin::new();
        content.append(&status);
        let form = adw::Bin::new();
        content.append(&form);

        let preview = ui::styled("", &["monospace"]);
        preview.set_xalign(0.0);
        preview.set_selectable(true);
        preview.set_margin_top(12);
        preview.set_margin_bottom(12);
        preview.set_margin_start(12);
        preview.set_margin_end(12);
        let preview_group = ui::group("Preview", Some("my-profile.md as full reviews will read it"));
        preview_group.set_margin_top(18);
        let preview_row = adw::ExpanderRow::builder().title("Show the file").build();
        preview_row.add_row(&preview);
        preview_group.add(&preview_row);
        content.append(&preview_group);
        content.append(&other_notes());

        let editor = Rc::new(Editor {
            app: Rc::downgrade(app),
            stats,
            saved: RefCell::new(saved),
            form,
            status,
            preview,
            save,
            save_state,
            fill,
            suggest,
        });
        editor.save.connect_clicked(glib::clone!(
            #[weak]
            editor,
            move |_| editor.save_now(false)
        ));
        editor.fill.connect_clicked(glib::clone!(
            #[weak]
            editor,
            move |_| editor.fill_from_stats()
        ));
        editor.suggest.connect_clicked(glib::clone!(
            #[weak]
            editor,
            move |_| editor.draft()
        ));
        editor.can_suggest();
        // The preferences change which models there are.
        let weak = Rc::downgrade(&editor);
        app.on_models_changed(move || {
            weak.upgrade().is_some_and(|editor| {
                editor.can_suggest();
                true
            })
        });
        editor.build();
        editor.changed();
        if drafting() {
            editor.show_progress().set_title("The model is writing suggestions…");
        } else if let Some(e) = unreadable {
            editor.show_status(&ui::error_row("Couldn't read your saved answers. Saving replaces them", &e));
        } else if prefilled {
            editor.note("Filled in from your stats. Check it, change what isn't right, then save.");
        }

        // The page holds the editor; the editor holds none of the page's
        // ancestors, so both go when the page does.
        let held = RefCell::new(Some(editor));
        content.connect_destroy(move |_| drop(held.take()));
        content.upcast()
    }

    fn toast(&self, text: &str) {
        if let Some(app) = self.app.upgrade() {
            app.toast(text);
        }
    }

    /// Change the answers being edited, and show the change.
    fn edit(&self, change: impl FnOnce(&mut Profile)) {
        SESSION.with_borrow_mut(|s| change(s.profile.get_or_insert_default()));
        self.changed();
    }

    /// The preview and whether there is anything to save.
    fn changed(&self) {
        let (text, dirty) = with_profile(|p| {
            let text = p.to_markdown();
            let dirty = match &*self.saved.borrow() {
                Some(saved) => saved != p,
                None => text.is_some(),
            };
            (text, dirty)
        });
        self.preview.set_label(text.as_deref().unwrap_or("Nothing to write yet."));
        self.save.set_sensitive(dirty);
        self.save_state.set_label(match (dirty, self.saved.borrow().is_some()) {
            (true, _) => "Not saved",
            (false, true) => "Saved",
            (false, false) => "",
        });
    }

    fn note(&self, text: &str) {
        let label = ui::styled(text, &["caption", "dim-label"]);
        label.set_xalign(0.0);
        label.set_margin_top(6);
        self.status.set_child(Some(&label));
    }

    /// Show `row` in a list under the buttons.
    fn show_status(&self, row: &adw::ActionRow) {
        let list = ui::single(row);
        list.set_margin_top(12);
        self.status.set_child(Some(&list));
    }

    /// The suggest button is on only with a model to run.
    fn can_suggest(&self) {
        let why = if !cs2_cli::review::CAN_RUN_MODELS {
            Some("This build of PremTrackBtw can't run models")
        } else if cs2_cli::review::Engine::choices().is_empty() {
            Some("No model installed yet: download one under Preferences → AI Models")
        } else {
            None
        };
        self.suggest.set_sensitive(why.is_none() && !drafting());
        self.suggest.set_tooltip_text(Some(why.unwrap_or(SUGGEST_TOOLTIP)));
    }

    /// Build the form from the answers being edited.
    fn build(self: &Rc<Self>) {
        let form = ui::vbox(18);
        form.set_margin_top(18);
        let groups = with_profile(|p| {
            [
                self.roles(p),
                self.maps(p),
                self.lines("What you're working on", "Up to three things. Reviews look for them in your matches.", &p.working_on, |p| {
                    &mut p.working_on
                }),
                self.lines("Your strengths", "Up to three. Reviews point out when you play to them.", &p.strengths, |p| {
                    &mut p.strengths
                }),
                self.notes(p),
            ]
        });
        for group in groups {
            form.append(&group);
        }
        self.form.set_child(Some(&form));
    }

    fn roles(self: &Rc<Self>, p: &Profile) -> adw::PreferencesGroup {
        let description = match SESSION.with_borrow(|s| s.why.clone()) {
            Some(why) => format!("What you do in a team. Suggested because: {why}"),
            None => "What you do in a team. Reviews judge your play against it.".into(),
        };
        let group = ui::group("Your role", Some(&description));
        let summary = |roles: &[String]| match roles.join(", ") {
            s if s.is_empty() => "None picked".to_string(),
            s => s,
        };
        let expander = adw::ExpanderRow::builder().title("Roles").subtitle(ui::escape(&summary(&p.roles)).as_str()).build();
        for (name, what) in knowledge::roles() {
            let check = gtk::CheckButton::builder().active(p.roles.iter().any(|r| r == name)).valign(gtk::Align::Center).build();
            let row = adw::ActionRow::builder()
                .title(ui::escape(name).as_str())
                .subtitle(ui::escape(what).as_str())
                .activatable_widget(&check)
                .build();
            row.add_prefix(&check);
            check.connect_toggled(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                #[weak]
                expander,
                move |check| {
                    let on = check.is_active();
                    editor.edit(|p| {
                        p.roles.retain(|r| r != name);
                        if on {
                            p.roles.push(name.to_string());
                        }
                    });
                    expander.set_subtitle(&ui::escape(&with_profile(|p| summary(&p.roles))));
                }
            ));
            expander.add_row(&row);
        }
        group.add(&expander);

        let mut items = vec!["Not said".to_string()];
        items.extend(Queue::ALL.iter().map(|q| q.label().to_string()));
        let selected = p.queue.and_then(|q| Queue::ALL.iter().position(|x| *x == q)).map_or(0, |i| i + 1);
        let weak = Rc::downgrade(self);
        group.add(&ui::combo_row("You queue", &items, selected, move |i| {
            if let Some(e) = weak.upgrade() {
                e.edit(|p| p.queue = i.checked_sub(1).map(|i| Queue::ALL[i]));
            }
        }));
        group
    }

    /// A row per map: those you played most first, then the other maps with a guide.
    fn maps(self: &Rc<Self>, p: &Profile) -> adw::PreferencesGroup {
        let group = ui::group(
            "Where you play",
            Some(
                "Your usual spots on each side, by the game's names for places. Your stats fill in where \
                 your kills and deaths happen most.",
            ),
        );
        let mut maps: Vec<(String, usize)> = self.stats.maps.iter().map(|m| (m.map.clone(), m.matches)).collect();
        for map in knowledge::guide_maps().map(String::from).chain(p.maps.iter().map(|m| m.map.clone())) {
            if !maps.iter().any(|(m, _)| *m == map) {
                maps.push((map, 0));
            }
        }
        for (map, matches) in maps {
            let notes = p.maps.iter().find(|m| m.map == map).cloned().unwrap_or_default();
            let subtitle = move |notes: &MapNotes| {
                let played = match matches {
                    0 => "No matches saved".to_string(),
                    n => ui::plural(n, "match", "matches"),
                };
                let parts: Vec<String> =
                    std::iter::once(played).chain(notes.sides().map(|(side, text)| format!("{side}: {text}"))).collect();
                ui::escape(&parts.join(" · ")).to_string()
            };
            let expander = adw::ExpanderRow::builder()
                .title(ui::escape(&ui::map_name(&map)).as_str())
                .subtitle(subtitle(&notes).as_str())
                .build();
            for (title, ct) in [("On T", false), ("On CT", true)] {
                let entry = adw::EntryRow::builder().title(title).text(if ct { &notes.ct } else { &notes.t }).build();
                let map = map.clone();
                entry.connect_changed(glib::clone!(
                    #[weak(rename_to = editor)]
                    self,
                    #[weak]
                    expander,
                    move |entry| {
                        let text = entry.text().to_string();
                        editor.edit(|p| {
                            let notes = p.map_mut(&map);
                            if ct { notes.ct = text } else { notes.t = text }
                            // Emptied again isn't a change.
                            p.drop_empty_maps();
                        });
                        let line = with_profile(|p| p.maps.iter().find(|m| m.map == map).map(subtitle));
                        expander.set_subtitle(&line.unwrap_or_else(|| subtitle(&MapNotes::default())));
                    }
                ));
                expander.add_row(&entry);
            }
            group.add(&expander);
        }
        group
    }

    /// Up to [`MAX_LINES`] lines, one entry each, starting from `lines` and
    /// edited in the profile's `field`.
    fn lines(
        self: &Rc<Self>,
        title: &str,
        description: &str,
        lines: &[String],
        field: fn(&mut Profile) -> &mut Vec<String>,
    ) -> adw::PreferencesGroup {
        let group = ui::group(title, Some(description));
        for (i, name) in LINE_TITLES.into_iter().enumerate() {
            let entry = adw::EntryRow::builder().title(name).text(lines.get(i).map_or("", String::as_str)).build();
            entry.connect_changed(glib::clone!(
                #[weak(rename_to = editor)]
                self,
                move |entry| {
                    let text = entry.text().to_string();
                    editor.edit(|p| {
                        let lines = field(p);
                        if lines.len() <= i {
                            lines.resize(i + 1, String::new());
                        }
                        lines[i] = text;
                        // Empty lines at the end aren't a change.
                        while lines.last().is_some_and(|l| l.is_empty()) {
                            lines.pop();
                        }
                    });
                }
            ));
            group.add(&entry);
        }
        group
    }

    fn notes(self: &Rc<Self>, p: &Profile) -> adw::PreferencesGroup {
        let group = ui::group(
            "Other notes",
            Some("Callouts your team uses, line-ups you know, how your team plays: anything else a coach should know."),
        );
        let view = gtk::TextView::builder()
            .wrap_mode(gtk::WrapMode::WordChar)
            .top_margin(12)
            .bottom_margin(12)
            .left_margin(12)
            .right_margin(12)
            .height_request(140)
            .accepts_tab(false)
            .build();
        view.buffer().set_text(&p.notes);
        view.add_css_class("inline");
        view.buffer().connect_changed(glib::clone!(
            #[weak(rename_to = editor)]
            self,
            move |buffer| {
                let text = buffer.text(&buffer.start_iter(), &buffer.end_iter(), false).to_string();
                editor.edit(|p| p.notes = text);
            }
        ));
        let frame = gtk::Frame::builder().child(&view).build();
        frame.add_css_class("view");
        group.add(&frame);
        group
    }

    fn fill_from_stats(self: &Rc<Self>) {
        let filled = SESSION.with_borrow_mut(|s| profile::prefill(s.profile.get_or_insert_default(), &self.stats));
        if filled {
            self.build();
            self.changed();
            self.note("Filled in what was empty from your stats. Check it, then save.");
        } else {
            self.toast("Nothing empty that your stats can fill in");
        }
    }

    fn save_now(self: &Rc<Self>, overwrite: bool) {
        let p = current();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let to_save = p.clone();
            let result = background(move || to_save.save(overwrite)).await;
            let Some(e) = weak.upgrade() else { return };
            match result {
                Ok(Saved::Written(_)) => {
                    let empty = p.to_markdown().is_none();
                    e.saved.replace(Some(p));
                    e.changed();
                    e.toast(if empty {
                        "Saved. With nothing in it, my-profile.md is gone"
                    } else {
                        "Saved. Full reviews now read your profile"
                    });
                }
                Ok(Saved::EditedByHand(path)) => e.ask_overwrite(&path),
                Err(err) => e.toast(&format!("Not saved: {err:#}")),
            }
        });
    }

    fn ask_overwrite(self: &Rc<Self>, path: &std::path::Path) {
        let body = format!(
            "{} was changed outside this page. Saving replaces it with your answers here, and the changes made to it are lost.",
            path.display()
        );
        let dialog = ui::confirm_dialog("Replace my-profile.md?", &body, "replace", "_Replace");
        let weak = Rc::downgrade(self);
        dialog.connect_response(Some("replace"), move |_, _| {
            if let Some(e) = weak.upgrade() {
                e.save_now(true);
            }
        });
        dialog.present(Some(&self.save));
    }

    fn show_progress(&self) -> adw::ActionRow {
        let row = adw::ActionRow::builder().title("Loading the model…").build();
        row.add_prefix(&adw::Spinner::new());
        self.show_status(&row);
        self.suggest.set_sensitive(false);
        row
    }

    /// Have the default model suggest roles, what to work on and strengths.
    fn draft(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else { return };
        let engine = match data::review_engine(None) {
            Ok(engine) => engine,
            Err(e) => return self.toast(&format!("No model to suggest with: {e:#}")),
        };
        let in_use = match app.use_model() {
            Ok(in_use) => in_use,
            Err(e) => return self.toast(&format!("{e:#}")),
        };
        SESSION.with_borrow_mut(|s| s.drafting = true);
        let row = self.show_progress();
        row.set_title(&ui::escape(&format!("Loading {}…", engine.title())));
        row.set_subtitle("Uses the graphics card for about half a minute. Nothing leaves this computer.");

        // The worker says when the model starts writing; the row shows it.
        let started = Arc::new(AtomicBool::new(false));
        let (writing, progress) = (started.clone(), row.downgrade());
        glib::timeout_add_local(Duration::from_millis(150), move || {
            let Some(progress) = progress.upgrade().filter(|_| drafting()) else {
                return glib::ControlFlow::Break;
            };
            if writing.load(Ordering::Relaxed) {
                progress.set_title("Writing suggestions…");
                return glib::ControlFlow::Break;
            }
            glib::ControlFlow::Continue
        });

        let (stats, p, model) = (self.stats.clone(), current(), engine.title());
        let before = p.clone();
        let weak = Rc::downgrade(self);
        let weak_app = Rc::downgrade(&app);
        glib::spawn_future_local(async move {
            let result =
                background(move || profile::draft(&engine, &stats, &p, |_| started.store(true, Ordering::Relaxed))).await;
            drop(in_use);
            SESSION.with_borrow_mut(|s| s.drafting = false);
            let Some(app) = weak_app.upgrade() else { return };
            let editor = weak.upgrade();
            match result {
                Ok(draft) => {
                    // What you changed while the model wrote stays yours.
                    let all = SESSION.with_borrow_mut(|s| {
                        let all = draft.apply_unchanged(s.profile.get_or_insert_default(), &before);
                        s.why = (!draft.why.is_empty() && s.profile.as_ref().is_some_and(|p| p.roles == draft.roles))
                            .then(|| draft.why.clone());
                        all
                    });
                    match editor {
                        Some(e) => {
                            e.build();
                            e.changed();
                            e.can_suggest();
                            e.note(&if all {
                                format!(
                                    "{model} suggested your role, what to work on and your strengths. Change what isn't right, then save."
                                )
                            } else {
                                format!("{model} made suggestions; what you changed meanwhile was kept. Check it, then save.")
                            });
                        }
                        // The page was built again meanwhile: build it once more, with the suggestions.
                        None => app.refresh("coaching"),
                    }
                }
                Err(err) => match editor {
                    Some(e) => {
                        e.can_suggest();
                        e.show_status(&ui::error_row("Couldn't suggest anything", &err));
                    }
                    None => app.toast(&format!("Couldn't suggest anything: {err:#}")),
                },
            }
        });
    }
}

/// The other note files in the knowledge folder, which full reviews read too.
fn other_notes() -> adw::PreferencesGroup {
    let group = ui::group(
        "Your other notes",
        Some("Every .md and .txt file in your notes folder is read by full reviews, next to your profile."),
    );
    group.set_margin_top(18);
    let Ok(dir) = local::knowledge_dir() else { return group };
    let open = ui::icon_button("folder-open-symbolic", "Open the notes folder");
    let folder = dir.clone();
    open.connect_clicked(move |button| {
        let _ = ui::open_folder(button, &folder);
    });
    group.set_header_suffix(Some(&open));
    let files: Vec<_> = knowledge::note_files(&dir)
        .into_iter()
        .filter(|f| f.file_name().is_none_or(|n| n != profile::FILE_NAME))
        .collect();
    if files.is_empty() {
        let row = adw::ActionRow::builder()
            .title("No other notes")
            .subtitle(ui::escape(&format!("Put .md or .txt files in {}: map callouts, line-ups, anything you want reviews to know.", dir.display())).as_str())
            .build();
        group.add(&row);
    }
    for file in files {
        let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let size = std::fs::metadata(&file).map(|m| ui::size(m.len())).unwrap_or_default();
        let row = adw::ActionRow::builder().title(ui::escape(&name).as_str()).subtitle(size.as_str()).activatable(true).build();
        row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
        row.connect_activated(move |row| ui::open_path(row, &file));
        group.add(&row);
    }
    group
}
