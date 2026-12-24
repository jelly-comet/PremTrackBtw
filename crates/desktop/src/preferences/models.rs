//! The models that write reviews: every setting for them in the preferences,
//! only the ones to download in the setup.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;

use anyhow::Result;
use cs2_cli::models::{self, Model};
use cs2_cli::review::{CAN_RUN_MODELS, Engine, model_title};
use cs2_cli::{ai as settings, local};
use cs2_view::format::{plural, size as bytes};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogButtonProps, DialogFooter};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, IconName, IndexPath, WindowExt as _};

use super::folder_button;
use crate::assets::Lucide;
use crate::prelude::*;
use crate::state::{Event, State, background};
use crate::{ai, ui};

/// A model file's test: running, or what it found.
enum Test {
    Running,
    Done(std::result::Result<String, SharedString>),
}

/// What is in the models folder, and what can write reviews.
struct Found {
    dir: PathBuf,
    /// Which of [`models::MODELS`] are installed.
    installed: Vec<bool>,
    /// Your own model files, and whether each is still there.
    own: Vec<(PathBuf, bool)>,
    choices: Vec<Engine>,
    /// The default among the choices.
    default: Option<usize>,
    /// What writes when there is no default.
    best: Option<String>,
}

impl Found {
    fn look(config: &settings::Config) -> Result<Found> {
        let dir = config.models_dir()?;
        let choices = Engine::choices_with(config, &dir);
        let default = config.default_model.as_ref().and_then(|_| Engine::resolve_with(config, &dir, None).ok());
        Ok(Found {
            installed: models::MODELS.iter().map(|m| m.installed(&dir)).collect(),
            own: models::own(&dir, config).into_iter().map(|path| (path.clone(), path.is_file())).collect(),
            default: default.and_then(|default| choices.iter().position(|c| *c == default)),
            best: Engine::best(config, &dir).ok().map(|e| e.title()),
            choices,
            dir,
        })
    }
}

type Picker = Entity<SelectState<Vec<String>>>;

pub struct Models {
    state: Entity<State>,
    /// Show the settings, your own model files and the models folder too.
    everything: bool,
    /// The AI settings; why the file can't be read otherwise: nothing is
    /// saved over it then.
    config: std::result::Result<settings::Config, SharedString>,
    found: std::result::Result<Found, SharedString>,
    /// How much the files in the models folder take up, once counted.
    folder_size: Option<u64>,
    tests: HashMap<PathBuf, Test>,
    /// Your model files whose settings show.
    open: HashSet<PathBuf>,
    /// Pick the default model and the context size: made again when what
    /// there is to pick changes.
    pickers: Option<([Picker; 2], [Subscription; 2])>,
    _count: Task<()>,
    _follow: [Subscription; 2],
}

impl Models {
    pub fn new(state: Entity<State>, everything: bool, cx: &mut Context<Self>) -> Self {
        let follow = [
            cx.subscribe(&state, |page, _, event, cx| {
                if *event == Event::ModelsChanged {
                    page.refresh(cx);
                }
            }),
            // A download gets further, or the graphics card was found.
            cx.observe(&state, |_, _, cx| cx.notify()),
        ];
        state.update(cx, |state, cx| state.look_up_gpu(cx));
        let mut page = Models {
            state,
            everything,
            config: Err("".into()),
            found: Err("".into()),
            folder_size: None,
            tests: HashMap::new(),
            open: HashSet::new(),
            pickers: None,
            _count: Task::ready(()),
            _follow: follow,
        };
        page.refresh(cx);
        page
    }

    /// Show what is installed and set now.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        let why = |e: anyhow::Error| SharedString::from(format!("{e:#}"));
        self.config = settings::Config::load().map_err(why);
        self.found = Found::look(self.config.as_ref().unwrap_or(&settings::Config::default())).map_err(why);
        self.pickers = None;
        if let (true, Ok(found)) = (self.everything, &self.found) {
            let dir = found.dir.clone();
            let counted = cx.background_spawn(async move { local::folder_size(&dir) });
            self._count = cx.spawn(async move |page, cx| {
                let counted = counted.await;
                let _ = page.update(cx, |page, cx| {
                    page.folder_size = Some(counted);
                    cx.notify();
                });
            });
        }
        cx.notify();
    }

    fn say(&self, text: impl Into<SharedString>, cx: &mut App) {
        let text = text.into();
        self.state.update(cx, |_, cx| cx.emit(Event::Toast(text)));
    }

    /// Tell every page, this one too, to look at the models again.
    fn changed(&self, cx: &mut App) {
        self.state.update(cx, |_, cx| cx.emit(Event::ModelsChanged));
    }

    /// Change the AI settings.
    fn change(&mut self, edit: impl FnOnce(&mut settings::Config), cx: &mut Context<Self>) {
        let Ok(config) = &mut self.config else { return };
        edit(config);
        if let Err(e) = config.save() {
            self.say(format!("Couldn't save: {e:#}"), cx);
        }
        self.changed(cx);
    }

    /// Whether the models are being moved to another folder, saying so if
    /// they are: nothing is downloaded, deleted or tested until they are there.
    fn busy_moving(&self, cx: &mut App) -> bool {
        let moving = self.state.read(cx).moving_models;
        if moving {
            self.say("Wait until the models are moved", cx);
        }
        moving
    }

    fn download(&mut self, model: &'static Model, cx: &mut Context<Self>) {
        let Ok(found) = &self.found else { return };
        let dir = found.dir.clone();
        if !self.busy_moving(cx) {
            self.state.update(cx, |state, cx| state.download(model, dir, cx));
        }
    }

    fn ask_delete(&mut self, model: &'static Model, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy_moving(cx) {
            return;
        }
        let about = format!("This frees {}. Its saved reviews stay, and you can download it again.", bytes(model.size));
        let page = cx.entity();
        ui::confirm(format!("Delete {}?", model.title), about, "Delete", true, window, cx, move |_, cx| {
            page.update(cx, |page, cx| {
                let Ok(found) = &page.found else { return };
                match models::remove(&found.dir, model) {
                    Ok(_) => page.change(|config| {
                        config.forget_default(model.name);
                    }, cx),
                    Err(e) => page.say(format!("Couldn't delete it: {e:#}"), cx),
                }
            });
        });
    }

    fn test(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.busy_moving(cx) {
            return;
        }
        // The models stay where they are until the test is over, even if the
        // page closes meanwhile.
        let Ok(in_use) = self.state.read(cx).use_model() else { return };
        self.tests.insert(path.clone(), Test::Running);
        cx.notify();
        let file = path.clone();
        let tested = background(cx, move || {
            let _in_use = in_use;
            models::test(&file)
        });
        cx.spawn(async move |page, cx| {
            let tested = tested.await.map(|t| format!("Works: {}", t.summary())).map_err(|e| e.0);
            let _ = page.update(cx, |page, cx| {
                page.tests.insert(path, Test::Done(tested));
                cx.notify();
            });
        })
        .detach();
    }

    /// What the last test of the file at `path` found, as one line.
    fn test_line(&self, path: &Path) -> Option<String> {
        match self.tests.get(path)? {
            Test::Running => Some("Testing…".into()),
            Test::Done(Ok(line)) => Some(line.clone()),
            Test::Done(Err(e)) => Some(format!("Doesn't work: {e}")),
        }
    }

    fn test_button(&self, id: ElementId, path: &Path, there: bool, cx: &mut Context<Self>) -> Button {
        let running = self.tests.values().any(|t| matches!(t, Test::Running));
        let path = path.to_path_buf();
        Button::new(id)
            .outline()
            .small()
            .label("Test")
            .tooltip("Load the model and have it answer, to check that it runs")
            .disabled(!CAN_RUN_MODELS || running || !there)
            .on_click(cx.listener(move |page, _, _, cx| page.test(path.clone(), cx)))
    }

    // ------------------------------------------------------------ the groups

    fn computer(&self, cx: &App) -> Div {
        let about: SharedString = match &self.state.read(cx).gpu {
            None => "Looking…".into(),
            Some(Some(gpu)) => format!("{} with {:.0} GB of video memory", gpu.name, gpu.gigabytes()).into(),
            Some(None) => "Not found. The models need a graphics card; on the processor alone a review takes many minutes.".into(),
        };
        let card = ai::with_icon(Lucide::Cpu, cx.theme().muted_foreground, ui::row("Graphics card", Some(about), div(), cx));
        let cannot = (!CAN_RUN_MODELS).then(|| {
            let about = "Install PremTrackBtw with its default features, which build llama.cpp for the graphics card (Vulkan).";
            ai::with_icon(IconName::TriangleAlert, cx.theme().yellow, ui::row("This build can't run models", Some(about.into()), div(), cx))
        });
        let about = "Reviews are written by a model running on this computer, so nothing leaves it.";
        ui::group("This computer", Some(about.into()), ui::boxed([card].into_iter().chain(cannot), cx), cx)
    }

    fn make_pickers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (Ok(config), Ok(found)) = (&self.config, &self.found) else { return };
        let mut titles = vec!["Best installed".to_string()];
        titles.extend(found.choices.iter().map(Engine::title));
        let default = found.default.map_or(0, |i| i + 1);
        let contexts: Vec<String> = settings::CONTEXTS.iter().map(|c| format!("{}k", c / 1024)).collect();
        let context = settings::CONTEXTS.iter().position(|c| *c >= config.context()).unwrap_or(settings::CONTEXTS.len() - 1);
        let ids: Vec<String> = found.choices.iter().map(Engine::id).collect();
        let mut picker = |items: &[String], at: usize| {
            let (items, at) = (items.to_vec(), IndexPath::default().row(at));
            cx.new(|cx| SelectState::new(items, Some(at), window, cx))
        };
        let pickers = [picker(&titles, default), picker(&contexts, context)];
        let picked = |event: &SelectEvent<Vec<String>>, items: &[String]| match event {
            SelectEvent::Confirm(Some(title)) => items.iter().position(|t| t == title),
            _ => None,
        };
        let follow = [
            cx.subscribe(&pickers[0], move |page, _, event, cx| {
                let Some(i) = picked(event, &titles) else { return };
                page.change(|config| config.default_model = i.checked_sub(1).and_then(|i| ids.get(i)).cloned(), cx);
            }),
            cx.subscribe(&pickers[1], move |page, _, event, cx| {
                let Some(i) = picked(event, &contexts) else { return };
                page.change(|config| config.context = settings::CONTEXTS.get(i).copied().filter(|c| *c != settings::DEFAULT_CONTEXT), cx);
            }),
        ];
        self.pickers = Some((pickers, follow));
    }

    fn defaults(&self, found: &Found, cx: &App) -> Option<Div> {
        let ([model, context], _) = self.pickers.as_ref()?;
        let writes = "Writes the reviews in the app and for prem-track-btw review.";
        let about = match (found.default, &found.best) {
            (None, Some(best)) => format!("Now {best}. {writes}"),
            _ => writes.into(),
        };
        let more = format!(
            "Tokens the model reads at once: the match and your coaching notes. More needs more video memory; {}k is the default.",
            settings::DEFAULT_CONTEXT / 1024
        );
        let rows = [
            ui::row("Default model", Some(about.into()), div().w(px(240.)).child(Select::new(model).small()), cx),
            ui::row("Context size", Some(more.into()), div().w(px(100.)).child(Select::new(context).small()), cx),
        ];
        Some(ui::group("Reviews", None, ui::boxed(rows, cx), cx))
    }

    fn suggested(&self, found: &Found, cx: &mut Context<Self>) -> Div {
        let gpu = self.state.read(cx).gpu.clone();
        let suggested = models::suggested(gpu.as_ref().and_then(Option::as_ref));
        let rows: Vec<AnyElement> = models::MODELS
            .iter()
            .enumerate()
            .map(|(i, model)| {
                let path = model.path(&found.dir);
                let best = model.name == suggested.name;
                let mut about = format!("{} · {}", model.note, bytes(model.size));
                if let Some(test) = self.test_line(&path) {
                    about.push_str(&format!(" · {test}"));
                }
                let tag = (best && gpu.is_some()).then(|| div().text_xs().font_semibold().text_color(cx.theme().blue).child("Suggested"));
                let end = h_flex().gap_2().children(tag);
                let download = self.state.read(cx).downloads.get(model.name).cloned();
                let end = if let Some(download) = download {
                    let share = 100.0 * download.done.load(Ordering::Relaxed) as f32 / model.size as f32;
                    let what = if download.checking.load(Ordering::Relaxed) { "Checking" } else { "Downloading" };
                    let bar = div().w(px(120.)).child(Progress::new(("download", i)).value(share).accessibility_label(what));
                    let stopping = download.cancel.load(Ordering::Relaxed);
                    let stop = Button::new(("stop", i))
                        .ghost()
                        .small()
                        .icon(IconName::Close)
                        .tooltip("Stop; the download continues from here next time")
                        .disabled(stopping)
                        .on_click(cx.listener(move |_, _, _, cx| {
                            download.cancel.store(true, Ordering::Relaxed);
                            cx.notify();
                        }));
                    end.child(ui::caption(format!("{what} {share:.0}%"), cx).font_features(ui::tnum())).child(bar).child(stop)
                } else if found.installed[i] {
                    let delete = Button::new(("delete", i))
                        .ghost()
                        .small()
                        .icon(Lucide::Trash)
                        .tooltip("Delete")
                        .on_click(cx.listener(move |page, _, window, cx| page.ask_delete(model, window, cx)));
                    end.child(self.test_button(("test", i).into(), &path, true, cx)).child(delete)
                } else {
                    let button = Button::new(("get", i)).small().label("Download").on_click(cx.listener(move |page, _, _, cx| page.download(model, cx)));
                    end.child(if best { button.primary() } else { button.outline() })
                };
                ui::row(model.title, Some(about.into()), end, cx)
            })
            .collect();
        let about = "All write full reviews: every round and death, rounds to rewatch and a plan.";
        ui::group("Suggested models", Some(about.into()), ui::boxed(rows, cx), cx)
    }

    fn own(&self, config: &settings::Config, found: &Found, cx: &mut Context<Self>) -> Div {
        let mut rows: Vec<AnyElement> = Vec::new();
        for (i, (path, there)) in found.own.iter().enumerate() {
            let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
            let mut about = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
            if !there {
                about.push_str(" · missing");
            }
            let mut inside = Vec::new();
            // A model we know always writes its own kind of review.
            if models::by_file(&name).is_none() {
                let file = path.clone();
                let full = Switch::new(("full", i))
                    .checked(config.custom(path).is_some_and(|m| m.full))
                    .accessibility_label("Full reviews")
                    .on_click(cx.listener(move |page, on: &bool, _, cx| {
                        let (file, on) = (file.clone(), *on);
                        page.change(|config| config.add_model(file, on), cx);
                    }));
                inside.push(ui::row("Full reviews", Some("Every round and death, rounds to rewatch and a plan".into()), full, cx));
            }
            let tested = self.test_line(path).unwrap_or_else(|| "Not tested yet".into());
            let test = self.test_button(("test-own", i).into(), path, *there, cx);
            inside.push(ui::row("Test with llama.cpp", Some(tested.into()), test, cx));
            // Files in the models folder are found by themselves; others can be forgotten.
            if path.parent() != Some(&found.dir) {
                let file = path.clone();
                let forget = Button::new(("forget", i))
                    .outline()
                    .small()
                    .label("Remove")
                    .on_click(cx.listener(move |page, _, _, cx| page.change(|config| config.remove_model(&file), cx)));
                inside.push(ui::row("Remove from the list", Some("The file stays where it is".into()), forget, cx));
            }
            let file = path.clone();
            let toggle = cx.listener(move |page: &mut Self, _: &ClickEvent, _, cx| {
                if !page.open.remove(&file) {
                    page.open.insert(file.clone());
                }
                cx.notify();
            });
            rows.push(ui::expander(("own", i), model_title(&name), about, self.open.contains(path), inside, toggle, cx));
        }
        let add = Button::new("add-file")
            .ghost()
            .small()
            .icon(Lucide::Plus)
            .label("Add Model File…")
            .on_click(cx.listener(|page, _, window, cx| page.pick_file(window, cx)));
        rows.push(h_flex().justify_center().py_2().child(add).into_any_element());
        let about = "Any chat model in GGUF format. It writes a brief review (a summary, what to work on, what went well) unless \
                     you turn on full reviews, which only capable models, such as Gemma 4 E2B or bigger, handle well.";
        ui::group("Your model files", Some(about.into()), ui::boxed(rows, cx), cx)
    }

    /// Have the desktop ask for a file or folder, then call `picked` with it.
    fn pick(&self, folder: bool, title: &'static str, window: &mut Window, cx: &mut Context<Self>, picked: fn(&mut Self, PathBuf, &mut Window, &mut Context<Self>)) {
        let options = PathPromptOptions { files: !folder, directories: folder, multiple: false, prompt: Some(title.into()) };
        let paths = cx.prompt_for_paths(options);
        cx.spawn_in(window, async move |page, cx| {
            let answer = paths.await;
            let _ = page.update_in(cx, |page, window, cx| match answer {
                Ok(Ok(Some(paths))) => {
                    if let Some(path) = paths.into_iter().next() {
                        picked(page, path, window, cx);
                    }
                }
                Ok(Err(e)) => page.say(format!("Couldn't open the file dialog: {e:#}"), cx),
                // Cancelled.
                _ => {}
            });
        })
        .detach();
    }

    fn pick_file(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick(false, "Add a Model File", window, cx, |page, path, _, cx| {
            if path.extension().is_none_or(|e| !e.eq_ignore_ascii_case("gguf")) {
                return page.say("That isn't a GGUF model file", cx);
            }
            page.open.insert(path.clone());
            let file = path.clone();
            page.change(|config| config.add_model(file, false), cx);
            if CAN_RUN_MODELS {
                page.test(path, cx);
            }
        });
    }

    fn folder(&self, config: &settings::Config, found: &Found, cx: &mut Context<Self>) -> Div {
        let moving = self.state.read(cx).moving_models;
        let row = if moving {
            ai::working("Moving the models…", None, cx)
        } else {
            let default = if config.models_dir.is_none() { " (the default)" } else { "" };
            let reset = config.models_dir.is_some().then(|| {
                Button::new("reset").ghost().small().icon(Lucide::Undo2).tooltip("Use the default folder").on_click(cx.listener(|page, _, window, cx| {
                    if let Ok(dir) = local::default_models_dir() {
                        page.move_models(dir, window, cx);
                    }
                }))
            });
            let change = Button::new("change-folder").outline().small().label("Change…").on_click(
                cx.listener(|page, _, window, cx| page.pick(true, "Choose the Models Folder", window, cx, Self::move_models)),
            );
            let end = h_flex()
                .gap_2()
                .child(ui::dim(self.folder_size.map(bytes).unwrap_or_default(), cx))
                .child(folder_button(&self.state, found.dir.clone()))
                .children(reset)
                .child(change);
            ui::row("Folder", Some(format!("{}{default}", found.dir.display()).into()), end, cx)
        };
        let about = "Models are downloaded here, and model files you put here are found by themselves.";
        ui::group("Models folder", Some(about.into()), ui::boxed([row], cx), cx)
    }

    // ------------------------------------------------------------ moving the folder

    /// Make `dir` the models folder, asking first whether the model files
    /// in the folder now go along.
    fn move_models(&mut self, dir: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(found) = &self.found else { return };
        let from = found.dir.clone();
        if dir == from {
            return;
        }
        let state = self.state.read(cx);
        if !state.downloads.is_empty() {
            return self.say("Wait until the model downloads are done, or stop them", cx);
        }
        // A review, suggestions or a test read their model's file, and keep its path.
        if state.model_in_use() {
            return self.say("Wait until the model is done writing or being tested", cx);
        }
        let files = models::files_to_move(&from);
        if files.is_empty() {
            return self.use_folder(&dir, cx);
        }
        let about = format!(
            "{} ({}) {} in {}. Moved, they keep working; left there, the app doesn't find them any more.",
            plural(files.len(), "model file", "model files"),
            bytes(files.iter().map(|(_, size)| size).sum()),
            if files.len() == 1 { "is" } else { "are" },
            from.display()
        );
        let page = cx.entity();
        window.open_dialog(cx, move |dialog, _, cx| {
            let act = |act: fn(&mut Self, PathBuf, PathBuf, &mut Context<Self>)| {
                let (page, from, dir) = (page.clone(), from.clone(), dir.clone());
                move |cx: &mut App| page.update(cx, |page, cx| act(page, from.clone(), dir.clone(), cx))
            };
            let (leave, go, enter) = (act(|page, _, to, cx| page.use_folder(&to, cx)), act(Self::move_files), act(Self::move_files));
            let footer = DialogFooter::new()
                .child(Button::new("cancel").outline().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                .child(Button::new("leave").outline().label("Leave Them").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    leave(cx);
                }))
                .child(Button::new("move").primary().label("Move").on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    go(cx);
                }));
            let buttons = DialogButtonProps::default().on_ok(move |_, _, cx| {
                enter(cx);
                true
            });
            dialog.title("Move Your Models Too?").w(px(460.)).button_props(buttons).child(ui::dim(about.clone(), cx)).footer(footer)
        });
    }

    /// Move the model files from `from` to `to`, then make it the models
    /// folder. It goes on should the page close meanwhile.
    fn move_files(&mut self, from: PathBuf, to: PathBuf, cx: &mut Context<Self>) {
        // Until it is over, nothing is started in the old folder.
        self.state.update(cx, |state, cx| {
            state.moving_models = true;
            cx.notify();
        });
        let (source, target, state) = (from.clone(), to.clone(), self.state.clone());
        let moved = cx.background_spawn(async move {
            let done = models::move_files(&source, &target).map_err(|e| format!("Couldn't move the models: {e:#}"))?;
            if let Err(e) = set_folder(&target, &done.moved) {
                // The settings still name the old folder: the files go back there.
                models::move_back(&done.moved);
                return Err(format!("Couldn't save the AI settings, so the models stay where they were: {e:#}"));
            }
            Ok(done.left.len())
        });
        cx.spawn(async move |_, cx| {
            let said = match moved.await {
                Ok(0) => None,
                Ok(left) => Some(format!(
                    "{} stayed in {}: the new folder has {} of the same name",
                    plural(left, "file", "files"),
                    from.display(),
                    if left == 1 { "one" } else { "files" }
                )),
                Err(why) => Some(why),
            };
            state.update(cx, |state, cx| {
                state.moving_models = false;
                if let Some(said) = said {
                    cx.emit(Event::Toast(said.into()));
                }
                cx.emit(Event::ModelsChanged);
                cx.notify();
            });
        })
        .detach();
    }

    /// Make `dir` the models folder, leaving the model files where they are.
    fn use_folder(&mut self, dir: &Path, cx: &mut Context<Self>) {
        match set_folder(dir, &[]) {
            Ok(()) => self.changed(cx),
            Err(e) => self.say(format!("Couldn't save the AI settings: {e:#}"), cx),
        }
    }
}

/// Make `dir` the models folder in the AI settings, with the files `moved`
/// there. They are read again first: they may have changed during a move.
fn set_folder(dir: &Path, moved: &[(PathBuf, PathBuf)]) -> Result<()> {
    let mut config = settings::Config::load()?;
    config.set_models_dir(dir, moved);
    config.save()
}

impl Render for Models {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.everything && self.pickers.is_none() {
            self.make_pickers(window, cx);
        }
        let content = v_flex().gap_6().child(self.computer(cx));
        let config = match &self.config {
            Ok(config) => config,
            Err(why) => {
                let about = "Fix the file by hand, or delete it to start over, then open the preferences again.";
                let row = ui::row("The AI settings can't be read", Some(why.clone()), div(), cx);
                let row = ai::with_icon(IconName::TriangleAlert, cx.theme().yellow, row);
                return content.child(ui::group("AI settings", Some(about.into()), ui::boxed([row], cx), cx));
            }
        };
        let found = match &self.found {
            Ok(found) => found,
            Err(why) => return content.child(ui::boxed([ai::warning_line(why, cx)], cx)),
        };
        if !self.everything {
            // Nothing to download for a build that can't run it.
            return content.when(CAN_RUN_MODELS, |d| d.child(self.suggested(found, cx)));
        }
        content
            .children(self.defaults(found, cx))
            .child(self.suggested(found, cx))
            .child(self.folder(config, found, cx))
            .child(self.own(config, found, cx))
    }
}
