//! Coaching's Profile page: your profile as a form (your role, where you play
//! each map, what you are working on, your strengths, other notes), which full
//! AI reviews read as `my-profile.md` next to the match. Your stats fill in
//! what is empty, and a local model can suggest your role and focus.
//! Below it, the other note files in the knowledge folder.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use cs2_cli::profile::{self, MAX_LINES, MapNotes, Profile, Queue, Saved, Stats};
use cs2_cli::{knowledge, local};
use cs2_view::data;
use cs2_view::format::{map_name, size as bytes};
use futures::StreamExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::select::{Select, SelectEvent};
use gpui_kit::component::Disableable as _;

use crate::assets::Lucide;
use crate::prelude::*;
use crate::state::{Event, Failed, Load, State, background, caught, load, toast};
use crate::ui::{self, Choice, Choices, Picker};

const SUGGEST: &str = "Have the local model suggest your role, what to work on and your strengths from your stats";

/// The names of the entries for "working on" and "strengths".
const LINES: [&str; MAX_LINES] = ["First", "Second", "Third"];

/// What the page says under its buttons.
enum Status {
    Nothing,
    Note(SharedString),
    /// The model with this name is loading, or writing already.
    Drafting(String, bool),
    Failed(&'static str, SharedString),
}

/// The entries, made again when something else fills the answers in.
struct Form {
    queue: Picker<Option<Queue>>,
    /// Your spots on each map, on T and on CT, and how many matches you have there.
    maps: Vec<(String, usize, [Entity<InputState>; 2])>,
    working_on: [Entity<InputState>; MAX_LINES],
    strengths: [Entity<InputState>; MAX_LINES],
    notes: Entity<TextareaState>,
    _typed: Vec<Subscription>,
}

/// What is on this computer that the page goes by.
#[derive(Default)]
struct Found {
    /// Why no model can suggest anything, if so.
    cannot: Option<&'static str>,
    /// The notes folder, and the files in it next to your profile with their sizes.
    notes: Option<(PathBuf, Vec<(PathBuf, String)>)>,
}

impl Found {
    fn look() -> Self {
        let cannot = if !cs2_cli::review::CAN_RUN_MODELS {
            Some("This build of PremTrackBtw can't run models")
        } else if cs2_cli::review::Engine::choices().is_empty() {
            Some("No model installed yet: download one under Preferences → AI Models")
        } else {
            None
        };
        let notes = local::knowledge_dir().ok().map(|dir| {
            let files = knowledge::note_files(&dir).into_iter().filter(|f| f.file_name().is_none_or(|n| n != profile::FILE_NAME));
            let size = |file: &Path| std::fs::metadata(file).map(|m| bytes(m.len())).unwrap_or_default();
            let files = files.map(|file| (file.clone(), size(&file))).collect();
            (dir, files)
        });
        Found { cannot, notes }
    }
}

pub struct ProfilePage {
    state: Entity<State>,
    found: Found,
    /// Your stats, which fill in what is empty.
    stats: Load<Stats>,
    /// The answers as saved; `None` before the first save.
    saved: Option<Profile>,
    /// The answers being edited; `None` before they are first shown.
    profile: Option<Profile>,
    /// Whose stats the answers were first filled in from, and what that
    /// gave, when nothing was saved yet: another player's stats fill them in
    /// again, unless they were changed since.
    prefill: Option<(u64, Profile)>,
    form: Option<Form>,
    status: Status,
    /// Why the model suggested the roles it did.
    why: Option<String>,
    /// The rows that show what is in them.
    open: HashSet<String>,
    _load: Task<()>,
    _look: Task<()>,
    _follow: [Subscription; 2],
}

impl ProfilePage {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let follow = [
            cx.subscribe(&state, |page, _, event, cx| match event {
                Event::Reloaded | Event::LastChanged => page.load(cx),
                Event::ModelsChanged => page.look(cx),
                _ => {}
            }),
            // Notes are added and changed in other apps.
            cx.observe_window_activation(window, |page, window, cx| {
                if window.is_window_active() {
                    page.look(cx);
                }
            }),
        ];
        let mut page = ProfilePage {
            state,
            found: Found::default(),
            stats: Load::Loading,
            saved: None,
            profile: None,
            prefill: None,
            form: None,
            status: Status::Nothing,
            why: None,
            open: HashSet::new(),
            _load: Task::ready(()),
            _look: Task::ready(()),
            _follow: follow,
        };
        page.load(cx);
        page.look(cx);
        page
    }

    fn look(&mut self, cx: &mut Context<Self>) {
        let found = cx.background_spawn(async { caught(|| Ok(Found::look())) });
        self._look = cx.spawn(async move |page, cx| {
            let Ok(found) = found.await else { return };
            let _ = page.update(cx, |page, cx| {
                page.found = found;
                cx.notify();
            });
        });
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let last = self.state.read(cx).settings.last;
        let (db, me) = (self.state.read(cx).db.clone(), self.state.read(cx).player.unwrap_or_default());
        let skills = self.state.update(cx, |state, cx| state.skills(last, cx));
        let read = cx.background_spawn(async move {
            let areas = skills.await?.families.clone();
            caught(|| {
                let stats = data::profile_stats(&db, me, areas)?;
                // Answers that can't be read don't stand in the way of the page.
                Ok((stats, Profile::load().map_err(|e| SharedString::from(format!("{e:#}")))))
            })
        });
        self._load = load(cx, read, move |page, read, _| {
            page.stats = read.map(|(stats, saved)| {
                page.fill(me, &stats, saved);
                stats
            });
        });
    }

    /// Show what was read. A first visit starts from your stats, and so does
    /// the first with another player picked, while those of the one before
    /// are untouched.
    fn fill(&mut self, me: u64, stats: &Stats, saved: std::result::Result<Option<Profile>, SharedString>) {
        match saved {
            Ok(saved) => {
                self.saved = saved.map(|mut p| {
                    p.drop_empty_maps();
                    p
                });
            }
            Err(why) => self.status = Status::Failed("Couldn't read your saved answers. Saving replaces them", why),
        }
        let stale = self.saved.is_none()
            && self.prefill.as_ref().is_some_and(|(id, filled)| *id != me && self.profile.as_ref() == Some(filled));
        if stale {
            self.profile = None;
        }
        if self.profile.is_none() {
            self.prefill = None;
            self.form = None;
            let start = self.saved.clone().unwrap_or_else(|| {
                let mut p = Profile::default();
                if profile::prefill(&mut p, stats) && matches!(self.status, Status::Nothing) {
                    self.status = Status::Note("Filled in from your stats. Check it, change what isn't right, then save.".into());
                }
                self.prefill = Some((me, p.clone()));
                p
            });
            self.profile = Some(start);
        }
        // The maps to fill in go by the stats: made again if they changed.
        if let Some(form) = &self.form
            && !form.maps.iter().map(|(map, n, _)| (map, *n)).eq(maps(stats, self.profile.as_ref()).iter().map(|(map, n)| (map, *n)))
        {
            self.form = None;
        }
    }

    fn make_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Load::Ready(stats), Some(p)) = (&self.stats, &self.profile) else { return };
        let mut typed = Vec::new();
        let mut entry = |text: &str, cx: &mut Context<Self>| {
            let input = cx.new(|cx| InputState::new(window, cx).default_value(text.to_string()));
            typed.push(cx.subscribe(&input, |page: &mut Self, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    page.read_form(cx);
                }
            }));
            input
        };
        let maps = maps(stats, Some(p));
        let maps = maps
            .into_iter()
            .map(|(map, matches)| {
                let notes = p.maps.iter().find(|m| m.map == map).cloned().unwrap_or_default();
                (map, matches, [entry(&notes.t, cx), entry(&notes.ct, cx)])
            })
            .collect();
        let working_on = std::array::from_fn(|i| entry(p.working_on.get(i).map_or("", String::as_str), cx));
        let strengths = std::array::from_fn(|i| entry(p.strengths.get(i).map_or("", String::as_str), cx));
        let notes = cx.new(|cx| TextareaState::new(window, cx).default_value(p.notes.clone()));
        typed.push(cx.subscribe(&notes, |page, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                page.read_form(cx);
            }
        }));
        let mut queues: Choices<_> = vec![Choice::new("Not said", None)];
        queues.extend(Queue::ALL.into_iter().map(|queue| Choice::new(queue.label(), Some(queue))));
        let at = queues.iter().position(|choice| choice.value == p.queue).unwrap_or(0);
        let queue = ui::picker(queues, at, window, cx);
        typed.push(cx.subscribe(&queue, |page, _, event: &SelectEvent<Choices<Option<Queue>>>, cx| {
            let SelectEvent::Confirm(Some(queue)) = event else { return };
            page.edit(|p| p.queue = *queue, cx);
        }));
        self.form = Some(Form { queue, maps, working_on, strengths, notes, _typed: typed });
    }

    fn edit(&mut self, change: impl FnOnce(&mut Profile), cx: &mut Context<Self>) {
        change(self.profile.get_or_insert_default());
        cx.notify();
    }

    /// Take over what is typed in the entries.
    fn read_form(&mut self, cx: &mut Context<Self>) {
        let (Some(form), Some(p)) = (&self.form, &mut self.profile) else { return };
        let text = |input: &Entity<InputState>| input.read(cx).value().to_string();
        for (map, _, [t, ct]) in &form.maps {
            let notes = p.map_mut(map);
            (notes.t, notes.ct) = (text(t), text(ct));
        }
        // Emptied again isn't a change.
        p.drop_empty_maps();
        let lines = |inputs: &[Entity<InputState>]| {
            let mut lines: Vec<String> = inputs.iter().map(text).collect();
            // Empty lines at the end aren't a change.
            while lines.last().is_some_and(|l| l.is_empty()) {
                lines.pop();
            }
            lines
        };
        (p.working_on, p.strengths) = (lines(&form.working_on), lines(&form.strengths));
        p.notes = form.notes.read(cx).value().to_string();
        cx.notify();
    }

    fn say(&self, text: impl Into<SharedString>, cx: &mut App) {
        toast(&self.state, text, cx);
    }

    fn fill_from_stats(&mut self, cx: &mut Context<Self>) {
        let Load::Ready(stats) = &self.stats else { return };
        if profile::prefill(self.profile.get_or_insert_default(), stats) {
            self.form = None;
            self.status = Status::Note("Filled in what was empty from your stats. Check it, then save.".into());
            cx.notify();
        } else {
            self.say("Nothing empty that your stats can fill in", cx);
        }
    }

    fn save(&mut self, overwrite: bool, window: &mut Window, cx: &mut Context<Self>) {
        let p = self.profile.clone().unwrap_or_default();
        let to_save = p.clone();
        let saved = background(cx, move || to_save.save(overwrite));
        cx.spawn_in(window, async move |page, cx| {
            let saved = saved.await;
            let _ = page.update_in(cx, |page, window, cx| match saved.as_deref() {
                Ok(Saved::Written(_)) => {
                    let empty = p.to_markdown().is_none();
                    page.saved = Some(p);
                    page.status = Status::Nothing;
                    page.say(if empty { "Saved. With nothing in it, my-profile.md is gone" } else { "Saved. Full reviews now read your profile" }, cx);
                    cx.notify();
                }
                Ok(Saved::EditedByHand(path)) => page.ask_overwrite(path, window, cx),
                Err(Failed(why)) => page.say(format!("Not saved: {why}"), cx),
            });
        })
        .detach();
    }

    fn ask_overwrite(&mut self, path: &Path, window: &mut Window, cx: &mut Context<Self>) {
        let about = format!(
            "{} was changed outside this page. Saving replaces it with your answers here, and the changes made to it are lost.",
            path.display()
        );
        let page = cx.weak_entity();
        ui::confirm("Replace my-profile.md?", about, "Replace", true, window, cx, move |window, cx| {
            let _ = page.update(cx, |page, cx| page.save(true, window, cx));
        });
    }

    /// Have the default model suggest roles, what to work on and strengths.
    fn draft(&mut self, cx: &mut Context<Self>) {
        let Load::Ready(stats) = &self.stats else { return };
        let ready = data::review_engine(None).map_err(Failed::from).and_then(|engine| Ok((engine, self.state.read(cx).use_model()?)));
        let (engine, in_use) = match ready {
            Ok(ready) => ready,
            Err(Failed(why)) => return self.say(format!("No model to suggest with: {why}"), cx),
        };
        let (stats, before, model) = (stats.clone(), self.profile.clone().unwrap_or_default(), engine.title());
        self.status = Status::Drafting(model.clone(), false);
        cx.notify();
        // Says when the model starts writing.
        let (at, mut writing) = futures::channel::mpsc::unbounded();
        let p = before.clone();
        let draft = background(cx, move || {
            let _in_use = in_use;
            profile::draft(&engine, &stats, &p, |_| {
                let _ = at.unbounded_send(());
            })
        });
        cx.spawn(async move |page, cx| {
            if writing.next().await.is_some() {
                let _ = page.update(cx, |page, cx| {
                    page.status = Status::Drafting(model.clone(), true);
                    cx.notify();
                });
            }
            let draft = draft.await;
            let _ = page.update(cx, |page, cx| {
                match draft {
                    Ok(draft) => {
                        let p = page.profile.get_or_insert_default();
                        // What you changed while the model wrote stays yours.
                        let all = draft.apply_unchanged(p, &before);
                        page.why = (!draft.why.is_empty() && p.roles == draft.roles).then(|| draft.why.clone());
                        page.form = None;
                        page.status = Status::Note(
                            if all {
                                format!("{model} suggested your role, what to work on and your strengths. Change what isn't right, then save.")
                            } else {
                                format!("{model} made suggestions; what you changed meanwhile was kept. Check it, then save.")
                            }
                            .into(),
                        );
                    }
                    Err(Failed(why)) => page.status = Status::Failed("Couldn't suggest anything", why),
                }
                cx.notify();
            });
        })
        .detach();
    }

    // ------------------------------------------------------------ the groups

    /// A row that shows `inside` when it was opened.
    fn expander(
        &self,
        key: String,
        title: String,
        about: String,
        inside: impl FnOnce(&mut Context<Self>) -> Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let open = self.open.contains(&key);
        let id = SharedString::from(key.clone());
        let toggle = cx.listener(move |page: &mut Self, _: &ClickEvent, _, cx| {
            if !page.open.remove(&key) {
                page.open.insert(key.clone());
            }
            cx.notify();
        });
        let inside = if open { inside(cx) } else { Vec::new() };
        ui::expander(id, title, about, open, inside, toggle, cx)
    }

    fn buttons(&self, p: &Profile, cx: &mut Context<Self>) -> Div {
        let drafting = matches!(self.status, Status::Drafting(..));
        let cannot = self.found.cannot;
        let dirty = match &self.saved {
            Some(saved) => saved != p,
            None => p.to_markdown().is_some(),
        };
        let state = match (dirty, self.saved.is_some()) {
            (true, _) => "Not saved",
            (false, true) => "Saved",
            (false, false) => "",
        };
        h_flex()
            .flex_wrap()
            .gap_2()
            .child(
                Button::new("fill")
                    .outline()
                    .small()
                    .label("Fill From My Stats")
                    .tooltip("Fill in what is still empty from your saved matches")
                    .on_click(cx.listener(|page, _, _, cx| page.fill_from_stats(cx))),
            )
            .child(
                Button::new("suggest")
                    .outline()
                    .small()
                    .icon(Lucide::Sparkles)
                    .label("Suggest With AI")
                    .tooltip(cannot.unwrap_or(SUGGEST))
                    .disabled(cannot.is_some() || drafting)
                    .on_click(cx.listener(|page, _, _, cx| page.draft(cx))),
            )
            .child(div().flex_1())
            .child(ui::caption(state, cx))
            .child(
                Button::new("save")
                    .primary()
                    .small()
                    .label("Save")
                    .disabled(!dirty)
                    .on_click(cx.listener(|page, _, window, cx| page.save(false, window, cx))),
            )
    }

    fn roles(&self, form: &Form, p: &Profile, cx: &mut Context<Self>) -> Div {
        let about = match &self.why {
            Some(why) => format!("What you do in a team. Suggested because: {why}"),
            None => "What you do in a team. Reviews judge your play against it.".into(),
        };
        let role = |(name, what): (&'static str, &'static str), cx: &mut Context<Self>| {
            let check = Checkbox::new(name)
                .checked(p.roles.iter().any(|r| r == name))
                .accessibility_label(name)
                .on_click(cx.listener(move |page, on: &bool, _, cx| {
                    let on = *on;
                    page.edit(
                        |p| {
                            p.roles.retain(|r| r != name);
                            if on {
                                p.roles.push(name.to_string());
                            }
                        },
                        cx,
                    );
                }));
            ui::row(name, Some(what.into()), check, cx)
        };
        let inside = |cx: &mut Context<Self>| knowledge::roles().map(|named| role(named, cx)).collect();
        let picked = if p.roles.is_empty() { "None picked".to_string() } else { p.roles.join(", ") };
        let roles = self.expander("roles".into(), "Roles".into(), picked, inside, cx);
        let queue = ui::row("You queue", None, div().w(px(220.)).child(Select::new(&form.queue).small()), cx);
        ui::group("Your role", Some(about.into()), ui::boxed([roles, queue], cx), cx)
    }

    /// A row per map: those you played most first, then the other maps with a guide.
    fn maps(&self, form: &Form, p: &Profile, cx: &mut Context<Self>) -> Div {
        let rows: Vec<AnyElement> = form
            .maps
            .iter()
            .map(|(map, matches, [t, ct])| {
                let played = match matches {
                    0 => "No matches saved".to_string(),
                    n => super::matches(*n),
                };
                let none = MapNotes::default();
                let notes = p.maps.iter().find(|m| m.map == *map).unwrap_or(&none);
                let sides = notes.sides().map(|(side, text)| format!("{side}: {text}"));
                let about = std::iter::once(played).chain(sides).collect::<Vec<_>>().join(" · ");
                let inside = |cx: &mut Context<Self>| {
                    [("On T", t), ("On CT", ct)].map(|(name, input)| ui::field(name, Input::new(input).small().aria_label(name), None, cx)).into()
                };
                self.expander(format!("map-{map}"), map_name(map), about, inside, cx)
            })
            .collect();
        let about = "Your usual spots on each side, by the game's names for places. Your stats fill in where your kills and deaths happen most.";
        ui::group("Where you play", Some(about.into()), ui::boxed(rows, cx), cx)
    }

    /// The other note files in the knowledge folder, which full reviews read too.
    fn other_notes(&self, cx: &App) -> Option<Div> {
        let (dir, files) = self.found.notes.as_ref()?;
        let mut rows: Vec<AnyElement> = files
            .iter()
            .enumerate()
            .map(|(i, (file, size))| {
                let name = file.file_name().unwrap_or_default().to_string_lossy().into_owned();
                let file = file.clone();
                let row = ui::clickable(("note", i), ui::info(Lucide::FileText, name, size.clone(), cx), cx)
                    .on_click(move |_, _, cx| cx.open_with_system(&file));
                ui::keyboard(row, cx)
            })
            .collect();
        if rows.is_empty() {
            let about = format!("Put .md or .txt files in {}: map callouts, line-ups, anything you want reviews to know.", dir.display());
            rows.push(ui::row("No other notes", Some(about.into()), div(), cx));
        }
        let open = ui::folder_button(&self.state, dir.clone()).label("Open the notes folder");
        rows.push(h_flex().justify_center().py_1().child(open).into_any_element());
        let about = "Every .md and .txt file in your notes folder is read by full reviews, next to your profile.";
        Some(ui::group("Your other notes", Some(about.into()), ui::boxed(rows, cx), cx))
    }
}

/// The maps to fill in: those you played, most first, then the other maps
/// with a guide, and those with notes already.
fn maps(stats: &Stats, p: Option<&Profile>) -> Vec<(String, usize)> {
    let mut maps: Vec<(String, usize)> = stats.maps.iter().map(|m| (m.map.clone(), m.matches)).collect();
    let noted = p.into_iter().flat_map(|p| &p.maps).map(|m| m.map.clone());
    for map in knowledge::guide_maps().map(String::from).chain(noted) {
        if !maps.iter().any(|(m, _)| *m == map) {
            maps.push((map, 0));
        }
    }
    maps
}

/// Up to [`MAX_LINES`] lines, one entry each.
fn lines(title: &'static str, about: &'static str, inputs: &[Entity<InputState>; MAX_LINES], cx: &App) -> Div {
    let rows = inputs.iter().zip(LINES).map(|(input, name)| ui::field(name, Input::new(input).small().aria_label(name), None, cx));
    ui::group(title, Some(about.into()), ui::boxed(rows.collect::<Vec<_>>(), cx), cx)
}

impl Render for ProfilePage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.form.is_none() {
            self.make_form(window, cx);
        }
        let (form, p) = match (&self.stats, &self.form, &self.profile) {
            (Load::Failed(why), ..) => return ui::error_page(why, cx),
            (Load::Ready(_), Some(form), Some(p)) => (form, p),
            _ => return ui::spinner_page(),
        };
        let status = match &self.status {
            Status::Nothing => None,
            Status::Note(note) => Some(ui::caption(note.clone(), cx).into_any_element()),
            Status::Drafting(_, true) => Some(ui::boxed([ui::working("Writing suggestions…", None, cx)], cx).into_any_element()),
            Status::Drafting(model, false) => {
                let about = "Uses the graphics card for about half a minute. Nothing leaves this computer.";
                Some(ui::boxed([ui::working(format!("Loading {model}…"), Some(about.into()), cx)], cx).into_any_element())
            }
            Status::Failed(what, why) => {
                Some(ui::boxed([ui::warning(*what, why.clone(), cx)], cx).into_any_element())
            }
        };
        let about = "What full AI reviews know about you. Saving writes my-profile.md to your notes folder, which every full review reads next \
                     to the match.";
        let notes = ui::boxed([div().p_2().child(Textarea::new(&form.notes).h(px(140.)).aria_label("Other notes")).into_any_element()], cx);
        let notes_about = "Callouts your team uses, line-ups you know, how your team plays: anything else a coach should know.";
        let file = |cx: &mut Context<Self>| {
            let file = p.to_markdown().unwrap_or_else(|| "Nothing to write yet.".into());
            let lines = file.lines().map(|line| div().min_h(px(18.)).child(line.to_string()));
            vec![v_flex().p_4().text_xs().font_family(cx.theme().mono_font_family.clone()).children(lines).into_any_element()]
        };
        let preview = self.expander("preview".into(), "Show the file".into(), "my-profile.md as full reviews will read it".into(), file, cx);
        let content = v_flex()
            .gap_6()
            .child(v_flex().gap_1().child(ui::title("Profile")).child(ui::dim(about, cx)))
            .child(v_flex().gap_3().child(self.buttons(p, cx)).children(status))
            .child(self.roles(form, p, cx))
            .child(self.maps(form, p, cx))
            .child(lines("What you're working on", "Up to three things. Reviews look for them in your matches.", &form.working_on, cx))
            .child(lines("Your strengths", "Up to three. Reviews point out when you play to them.", &form.strengths, cx))
            .child(ui::group("Other notes", Some(notes_about.into()), notes, cx))
            .child(ui::group("Preview", None, ui::boxed([preview], cx), cx))
            .children(self.other_notes(cx));
        ui::page("profile", super::COACHING_WIDTH, content)
    }
}
