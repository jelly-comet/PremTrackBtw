//! Preferences (Ctrl+,): the app's style and folders, the Steam settings
//! fetching needs and the Steam login, and the models AI reviews are
//! written with.
//!
//! Each page's state lives in an `Rc` held by the dialog's `closed` handler,
//! which lets go of it when the dialog closes; widgets hold weak references.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use anyhow::{Context, Result};
use cs2_cli::local::{self, Gpu};
use cs2_cli::review::{CAN_RUN_MODELS, Engine, model_title};
use cs2_cli::{ai, models, sync};
use cs2_fetch::config::Config as SteamConfig;
use cs2_fetch::gc::{self, CodeSender, CodeWanted, LoginFiles, SavedLoginInfo};
use gtk::{gio, glib};

use crate::settings::Style;
use crate::ui::{self, escape};
use crate::{App, background};

const API_KEY_PAGE: &str = "https://steamcommunity.com/dev/apikey";
const MATCH_HISTORY_PAGE: &str =
    "https://help.steampowered.com/en/wizard/HelpWithGameIssue/?appid=730&issueid=128";

/// Why the app needs a Steam login.
const WHY_LOG_IN: &str = "Sync asks CS2's Game Coordinator for your demos' download links, which needs your \
                              Steam account logged in. You log in once; the login is kept for about 200 days, \
                              and your password is never stored.";

/// A model download, running in the background: it carries on when the
/// dialog closes, and a dialog opened again shows it.
#[derive(Default)]
pub struct Download {
    done: AtomicU64,
    checking: AtomicBool,
    cancel: AtomicBool,
}

/// The dialog a page is shown in: the preferences, or the setup of a new
/// database, which has the same Steam settings and models.
#[derive(Clone)]
pub struct Host {
    pub dialog: adw::Dialog,
    pub toast: Rc<dyn Fn(adw::Toast)>,
}

impl Host {
    fn preferences(dialog: &adw::PreferencesDialog) -> Host {
        let toasts = dialog.clone();
        Host { dialog: dialog.clone().upcast(), toast: Rc::new(move |toast| toasts.add_toast(toast)) }
    }

    fn say(&self, text: &str) {
        (self.toast)(adw::Toast::new(text));
    }
}

/// Open the preferences, on the page named `page` ("general", "steam" or
/// "ai") if given.
pub fn open(app: &Rc<App>, page: Option<&str>) {
    let dialog = adw::PreferencesDialog::builder().search_enabled(false).build();
    // General comes first, and shows the AI page's models folder.
    let host = Host::preferences(&dialog);
    let ai = AiPage::new(app, &host, None);
    let general = General::new(app, &dialog, &ai);
    let steam = match Steam::new(app, &host) {
        Ok(steam) => {
            dialog.add(&steam.page());
            Some(steam)
        }
        Err(e) => {
            app.toast(&format!("Couldn't read the Steam settings: {e:#}"));
            None
        }
    };
    dialog.add(&ai.page);
    if let Some(page) = page {
        dialog.set_visible_page_name(page);
    }
    // Holds the pages' state while the dialog is open.
    let held = RefCell::new(Some((general, steam, ai)));
    let weak = Rc::downgrade(app);
    dialog.connect_closed(move |_| {
        if let Some((_, Some(steam), _)) = held.take() {
            steam.save_on_close();
        }
        // An open match page shows the models and the default as they are now.
        if let Some(app) = weak.upgrade() {
            app.models_changed();
        }
    });
    dialog.present(Some(&app.window));
}

/// A row showing the folder `dir()` gives, the size of what is in it and a
/// button opening it, saying in `dialog` if it can't. The caller sets the
/// subtitle; [`FolderSize::show`] fills in the size.
fn folder_row(dialog: &adw::PreferencesDialog, dir: impl Fn() -> Result<PathBuf> + 'static) -> (adw::ActionRow, FolderSize) {
    let row = adw::ActionRow::builder().title("Folder").build();
    row.add_css_class("property");
    let size = ui::styled("", &["dim-label", "numeric"]);
    size.set_valign(gtk::Align::Center);
    size.set_wrap(false);
    row.add_suffix(&size);
    let open = ui::icon_button("folder-open-symbolic", "Open Folder");
    let dialog = dialog.downgrade();
    open.connect_clicked(move |button| {
        if let Err(e) = dir().and_then(|dir| ui::open_folder(button, &dir))
            && let Some(dialog) = dialog.upgrade()
        {
            dialog.add_toast(adw::Toast::new(&format!("Couldn't open it: {e:#}")));
        }
    });
    row.add_suffix(&open);
    (row, FolderSize { label: size, counts: Rc::default() })
}

/// The label of a [`folder_row`] that shows the folder's size.
struct FolderSize {
    label: gtk::Label,
    /// How many counts were started: only the latest one is shown.
    counts: Rc<Cell<u32>>,
}

impl FolderSize {
    /// Show how much the files in `dir` take up, counted in the background.
    fn show(&self, dir: Result<PathBuf>) {
        let count = self.counts.get() + 1;
        self.counts.set(count);
        let Ok(dir) = dir else {
            self.label.set_text("");
            return;
        };
        self.label.set_text("…");
        let (weak, counts) = (self.label.downgrade(), self.counts.clone());
        glib::spawn_future_local(async move {
            let bytes = background(move || Ok(local::folder_size(&dir))).await;
            // A count started since is of another folder, or of this one later.
            if let (Some(label), Ok(bytes), true) = (weak.upgrade(), bytes, counts.get() == count) {
                label.set_text(&ui::size(bytes));
            }
        });
    }
}

/// A dialog asking whether to delete something, answered with "delete" or
/// cancelled. The caller connects its response and presents it.
fn delete_dialog(heading: &str, body: &str) -> adw::AlertDialog {
    ui::confirm_dialog(heading, body, "delete", "_Delete")
}

fn link_button(uri: &'static str, tooltip: &str) -> gtk::Button {
    let button = ui::icon_button("adw-external-link-symbolic", tooltip);
    button.connect_clicked(move |button| ui::launch_uri(button, uri));
    button
}

/// A dialog asking for one line of text in `entry`, answered with `ok`
/// ("_Log In") or cancelled. The caller connects its responses and presents it.
fn entry_dialog(heading: &str, body: &str, entry: &adw::EntryRow, ok: &str) -> adw::AlertDialog {
    let ask = ui::ask_dialog(heading, body, ok);
    ask.set_extra_child(Some(&ui::single(entry)));
    entry.set_activates_default(true);
    ask
}

// ---------------------------------------------------------------- General

struct General {
    app: Weak<App>,
    dialog: adw::PreferencesDialog,
    ai: Rc<AiPage>,
    demos_size: FolderSize,
    demos_row: adw::ActionRow,
    clean_button: gtk::Button,
    /// The demos in the download folder, as last counted.
    demos: RefCell<Option<sync::Downloaded>>,
    models_row: adw::ActionRow,
    models_size: FolderSize,
    change_button: gtk::Button,
    reset_button: gtk::Button,
}

impl General {
    fn new(app: &Rc<App>, dialog: &adw::PreferencesDialog, ai: &Rc<AiPage>) -> Rc<General> {
        let page = adw::PreferencesPage::builder().title("General").icon_name("preferences-system-symbolic").name("general").build();

        let toggles = adw::ToggleGroup::builder().valign(gtk::Align::Center).build();
        for style in Style::ALL {
            toggles.add(adw::Toggle::builder().name(style.name()).label(style.title()).build());
        }
        toggles.set_active_name(Some(app.settings.borrow().style.name()));
        let weak = Rc::downgrade(app);
        toggles.connect_active_name_notify(move |toggles| {
            let name = toggles.active_name();
            let (Some(app), Some(style)) = (weak.upgrade(), Style::ALL.into_iter().find(|s| Some(s.name()) == name.as_deref())) else {
                return;
            };
            style.apply();
            let mut settings = app.settings.borrow_mut();
            settings.style = style;
            settings.save();
        });
        let style = adw::ActionRow::builder().title("Style").build();
        style.add_suffix(&toggles);
        let appearance = ui::group("Appearance", None);
        appearance.add(&style);
        page.add(&appearance);

        let (folder, demos_size) = folder_row(dialog, local::fetched_demos_dir);
        match local::fetched_demos_dir() {
            Ok(dir) => folder.set_subtitle(&escape(&dir.display().to_string())),
            Err(e) => folder.set_subtitle(&escape(&format!("{e:#}"))),
        }
        let demos_row = adw::ActionRow::builder().title("Analyzed demos").subtitle("Counting…").build();
        let clean_button = gtk::Button::builder().label("Clean Up…").valign(gtk::Align::Center).sensitive(false).build();
        demos_row.add_suffix(&clean_button);
        let demos = ui::group(
            "Demos",
            Some(
                "Sync downloads your matches' demos here. A match keeps its stats and reviews \
                 without its demo, but replaying it, watching it in CS2 and updating it when the \
                 analysis improves need the demo.",
            ),
        );
        demos.add(&folder);
        demos.add(&demos_row);
        page.add(&demos);

        let weak_ai = Rc::downgrade(ai);
        let (models_row, models_size) = folder_row(dialog, move || {
            weak_ai.upgrade().context("the preferences are closed")?.config.borrow().models_dir()
        });
        let reset_button = ui::icon_button("edit-undo-symbolic", "Use the Default Folder");
        let change_button = gtk::Button::builder().label("Change…").valign(gtk::Align::Center).build();
        models_row.add_suffix(&reset_button);
        models_row.add_suffix(&change_button);
        let models = ui::group(
            "AI models",
            Some("Models are downloaded here, and model files you put here are found by themselves."),
        );
        models.add(&models_row);
        page.add(&models);
        dialog.add(&page);

        let general = Rc::new(General {
            app: Rc::downgrade(app),
            dialog: dialog.clone(),
            ai: ai.clone(),
            demos_size,
            demos_row,
            clean_button,
            demos: RefCell::default(),
            models_row,
            models_size,
            change_button,
            reset_button,
        });
        general.count_demos();
        general.show_models();
        // A model downloaded or deleted changes the models folder's size.
        let weak = Rc::downgrade(&general);
        app.on_models_changed(move || {
            let Some(general) = weak.upgrade() else { return false };
            general.show_models();
            true
        });

        general.clean_button.connect_clicked(glib::clone!(
            #[weak]
            general,
            move |_| general.ask_clean()
        ));
        general.change_button.connect_clicked(glib::clone!(
            #[weak]
            general,
            move |_| general.pick_models_dir()
        ));
        general.reset_button.connect_clicked(glib::clone!(
            #[weak]
            general,
            move |_| {
                if let Ok(dir) = local::default_models_dir() {
                    general.move_models(dir);
                }
            }
        ));
        general
    }

    /// In the dialog while it is open, else in the window.
    fn toast(&self, text: &str) {
        match self.app.upgrade().filter(|_| self.dialog.root().is_none()) {
            Some(app) => app.toast(text),
            None => self.dialog.add_toast(adw::Toast::new(text)),
        }
    }

    /// Count the demos in the download folder, and show them.
    fn count_demos(self: &Rc<Self>) {
        self.demos_size.show(local::fetched_demos_dir());
        let (Some(app), Ok(dir)) = (self.app.upgrade(), local::fetched_demos_dir()) else {
            self.demos_row.set_subtitle("No demos folder");
            return;
        };
        let db = app.db.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let counted = background(move || {
                if db.exists() {
                    sync::Downloaded::find(&dir, &cs2_store::Store::open(&db)?)
                } else {
                    sync::Downloaded::find_with(&dir, &HashSet::new(), |_| Ok(false))
                }
            })
            .await;
            let Some(general) = weak.upgrade() else { return };
            match counted {
                Ok(demos) => {
                    let mut subtitle = match demos.analyzed.len() {
                        0 => "None".to_string(),
                        n => format!("{} · {}", ui::plural(n, "demo", "demos"), ui::size(demos.analyzed_size())),
                    };
                    if demos.unanalyzed > 0 {
                        let kept = if demos.unanalyzed == 1 { "is kept" } else { "are kept" };
                        subtitle.push_str(&format!(" · {} not analyzed yet {kept}", demos.unanalyzed));
                    }
                    general.demos_row.set_subtitle(&escape(&subtitle));
                    general.clean_button.set_sensitive(!demos.analyzed.is_empty());
                    general.demos.replace(Some(demos));
                }
                Err(e) => general.demos_row.set_subtitle(&escape(&format!("Couldn't count them: {e:#}"))),
            }
        });
    }

    fn ask_clean(self: &Rc<Self>) {
        let (count, bytes) = match &*self.demos.borrow() {
            Some(demos) if !demos.analyzed.is_empty() => (demos.analyzed.len(), demos.analyzed_size()),
            _ => return,
        };
        let body = format!(
            "This deletes {} and frees {}. Their matches stay in your history, but can't be \
             replayed, watched in CS2 or updated any more. Valve keeps demos for a few weeks \
             only, so older ones can't be downloaded again.",
            ui::plural(count, "demo", "demos"),
            ui::size(bytes)
        );
        let ask = delete_dialog("Delete the Analyzed Demos?", &body);
        ask.connect_response(
            Some("delete"),
            glib::clone!(
                #[weak(rename_to = general)]
                self,
                move |_, _| general.clean()
            ),
        );
        ask.present(Some(&self.dialog));
    }

    /// Delete the analyzed demos as last counted.
    fn clean(self: &Rc<Self>) {
        let Some(app) = self.app.upgrade() else { return };
        // A sync may be analyzing one of them right now.
        if app.syncing() {
            self.toast("Wait until the sync is done");
            return;
        }
        let Some(demos) = self.demos.take() else { return };
        self.clean_button.set_sensitive(false);
        self.demos_row.set_subtitle("Deleting…");
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let deleted = background(move || sync::remove_demos(&demos.analyzed)).await;
            let Some(general) = weak.upgrade() else { return };
            match deleted {
                Ok((count, bytes)) => general.toast(&format!("Deleted {}, freeing {}", ui::plural(count, "demo", "demos"), ui::size(bytes))),
                Err(e) => general.toast(&format!("Couldn't delete them all: {e:#}")),
            }
            general.count_demos();
            // Replays are no longer offered for those matches.
            if let Some(app) = general.app.upgrade() {
                app.invalidate();
            }
        });
    }

    /// Show the models folder as the AI settings have it.
    fn show_models(&self) {
        let config = self.ai.config.borrow();
        let subtitle = match config.models_dir() {
            Ok(dir) if config.models_dir.is_none() => format!("{} (the default)", dir.display()),
            Ok(dir) => dir.display().to_string(),
            Err(e) => format!("{e:#}"),
        };
        self.models_row.set_subtitle(&escape(&subtitle));
        let moving = self.ai.moving.get();
        if moving {
            self.models_row.set_subtitle("Moving the models…");
        } else {
            self.models_size.show(config.models_dir());
        }
        let editable = self.ai.unreadable.is_none() && !moving;
        self.change_button.set_sensitive(editable);
        self.reset_button.set_sensitive(editable);
        self.reset_button.set_visible(config.models_dir.is_some());
    }

    fn pick_models_dir(self: &Rc<Self>) {
        let chooser = gtk::FileDialog::builder().title("Choose the Models Folder").modal(true).build();
        if let Ok(dir) = self.ai.config.borrow().models_dir()
            && dir.is_dir()
        {
            chooser.set_initial_folder(Some(&gio::File::for_path(dir)));
        }
        let window = self.dialog.root().and_downcast::<gtk::Window>();
        let weak = Rc::downgrade(self);
        chooser.select_folder(window.as_ref(), gio::Cancellable::NONE, move |folder| {
            if let (Some(general), Ok(Some(dir))) = (weak.upgrade(), folder.map(|f| f.path())) {
                general.move_models(dir);
            }
        });
    }

    /// Make `dir` the models folder, asking first whether the model files
    /// in the folder now go along.
    fn move_models(self: &Rc<Self>, dir: PathBuf) {
        let Ok(from) = self.ai.config.borrow().models_dir() else { return };
        if dir == from {
            return;
        }
        if self.app.upgrade().is_some_and(|app| !app.downloads.borrow().is_empty()) {
            self.toast("Wait until the model downloads are done, or stop them");
            return;
        }
        // A review or suggestions read their model's file, and keep its path.
        if self.app.upgrade().is_some_and(|app| app.models_in_use.get() > 0) {
            self.toast("Wait until the model is done writing");
            return;
        }
        let files = models::files_to_move(&from);
        if files.is_empty() {
            self.use_models_dir(&dir);
            return;
        }
        let bytes = files.iter().map(|(_, size)| size).sum();
        let ask = adw::AlertDialog::builder()
            .heading("Move Your Models Too?")
            .body(format!(
                "{} ({}) {} in {}. Moved, they keep working; left there, the app doesn't find \
                 them any more.",
                ui::plural(files.len(), "model file", "model files"),
                ui::size(bytes),
                if files.len() == 1 { "is" } else { "are" },
                from.display()
            ))
            .default_response("move")
            .close_response("cancel")
            .build();
        ask.add_responses(&[("cancel", "_Cancel"), ("leave", "_Leave Them"), ("move", "_Move")]);
        ask.set_response_appearance("move", adw::ResponseAppearance::Suggested);
        let weak = Rc::downgrade(self);
        ask.connect_response(None, move |_, response| {
            let Some(general) = weak.upgrade() else { return };
            match response {
                "leave" => general.use_models_dir(&dir),
                "move" => general.move_files(from.clone(), dir.clone()),
                _ => {}
            }
        });
        ask.present(Some(&self.dialog));
    }

    /// Move the model files from `from` to `to`, then make it the models
    /// folder. The page is held until then, should the dialog close meanwhile.
    fn move_files(self: &Rc<Self>, from: PathBuf, to: PathBuf) {
        // Until it is over, the AI page starts nothing in the old folder.
        self.ai.moving.set(true);
        if let Some(app) = self.app.upgrade() {
            app.moving_models.set(true);
        }
        self.show_models();
        let spinner = adw::Spinner::new();
        self.models_row.add_prefix(&spinner);
        let general = self.clone();
        glib::spawn_future_local(async move {
            let (source, target) = (from.clone(), to.clone());
            match background(move || models::move_files(&source, &target)).await {
                Ok(done) => match general.set_models_dir(&to, &done.moved) {
                    Ok(()) if done.left.is_empty() => {}
                    Ok(()) => general.toast(&format!(
                        "{} stayed in {}: the new folder has {} of the same name",
                        ui::plural(done.left.len(), "file", "files"),
                        from.display(),
                        if done.left.len() == 1 { "one" } else { "files" }
                    )),
                    // The settings still name the old folder: the files go back there.
                    Err(e) => {
                        let moved = done.moved;
                        let _ = background(move || {
                            models::move_back(&moved);
                            Ok(())
                        })
                        .await;
                        general.toast(&format!("Couldn't save the AI settings, so the models stay where they were: {e:#}"));
                    }
                },
                Err(e) => general.toast(&format!("Couldn't move the models: {e:#}")),
            }
            general.models_row.remove(&spinner);
            general.ai.moving.set(false);
            if let Some(app) = general.app.upgrade() {
                app.moving_models.set(false);
            }
            general.show_models();
        });
    }

    /// Make `dir` the models folder, leaving the model files where they are.
    fn use_models_dir(self: &Rc<Self>, dir: &Path) {
        if let Err(e) = self.set_models_dir(dir, &[]) {
            self.toast(&format!("Couldn't save the AI settings: {e:#}"));
        }
    }

    /// Make `dir` the models folder in the AI settings, with the files
    /// `moved` there. Nothing changes if the settings can't be saved.
    fn set_models_dir(self: &Rc<Self>, dir: &Path, moved: &[(PathBuf, PathBuf)]) -> Result<()> {
        self.ai.try_change(|config| config.set_models_dir(dir, moved))?;
        // Shows the new folder here too.
        if let Some(app) = self.app.upgrade() {
            app.models_changed();
        }
        Ok(())
    }
}

// ---------------------------------------------------------------- Steam

type LoginShown = Box<dyn Fn(bool)>;

/// The Steam settings and login. Its rows are put on a page by
/// [`Steam::page`] in the preferences, and by the setup on several.
pub struct Steam {
    app: Weak<App>,
    host: Host,
    paths: cs2_fetch::Paths,
    /// The settings as last read or saved, to save only what changed.
    saved: RefCell<SteamConfig>,
    /// The saved Steam login, as last read.
    login: RefCell<Option<SavedLoginInfo>>,
    /// The accounts Steam remembers on this computer: SteamID64 and login name.
    accounts: Vec<(u64, String)>,
    account: adw::EntryRow,
    pub api_key: adw::PasswordEntryRow,
    pub auth_code: adw::EntryRow,
    pub share_code: adw::EntryRow,
    pub steam_id: adw::EntryRow,
    login_row: adw::ActionRow,
    login_button: gtk::Button,
    check_row: adw::ActionRow,
    check_button: gtk::Button,
    /// Told whether the login works, whenever that may have changed.
    login_shown: RefCell<Option<LoginShown>>,
}

impl Steam {
    pub fn new(app: &Rc<App>, host: &Host) -> Result<Rc<Steam>> {
        let paths = local::fetch_paths()?;
        let config = SteamConfig::read(&paths.config)?;
        let login = gc::saved_login(&paths.login);
        let entry = |title: &str, value: &str| {
            let row = adw::EntryRow::builder().title(title).text(value).build();
            row.set_input_hints(gtk::InputHints::NO_SPELLCHECK);
            row
        };
        let account = entry("Steam login name or SteamID64", &config.account_name);
        let login_row = adw::ActionRow::builder().title("Not logged in").build();
        let login_button = gtk::Button::builder().label("Log In").valign(gtk::Align::Center).build();
        login_row.add_suffix(&login_button);
        let api_key = adw::PasswordEntryRow::builder().title("Steam Web API key").text(&config.steam_api_key).build();
        api_key.add_suffix(&link_button(API_KEY_PAGE, "Get a key on steamcommunity.com"));
        let auth_code = entry("Match history authentication code", &config.auth_code);
        auth_code.add_suffix(&link_button(MATCH_HISTORY_PAGE, "Create the code on Steam's match history page"));
        let share_code = entry("Share code of a recent match", &config.known_share_code);
        share_code.add_suffix(&link_button(MATCH_HISTORY_PAGE, "Copy one from Steam's match history page"));
        let steam_id = entry("SteamID64 or login name (optional)", &config.steam_id.map(|id| id.to_string()).unwrap_or_default());
        let check_row = adw::ActionRow::builder()
            .title("Check with Steam")
            .subtitle("Asks the Steam Web API whether it accepts these settings")
            .build();
        let check_button = gtk::Button::builder().label("Check").valign(gtk::Align::Center).build();
        check_row.add_suffix(&check_button);

        let steam = Rc::new(Steam {
            app: Rc::downgrade(app),
            host: host.clone(),
            paths,
            saved: RefCell::new(config),
            login: RefCell::new(login),
            accounts: local::steam_accounts(),
            account,
            api_key,
            auth_code,
            share_code,
            steam_id,
            login_row,
            login_button,
            check_row,
            check_button,
            login_shown: RefCell::default(),
        });
        steam.show_login();

        for row in [&steam.account, steam.api_key.upcast_ref(), &steam.auth_code, &steam.share_code, &steam.steam_id] {
            let weak = Rc::downgrade(&steam);
            row.connect_entry_activated(move |_| {
                if let Some(steam) = weak.upgrade() {
                    steam.save_or_say();
                }
            });
        }
        let weak = Rc::downgrade(&steam);
        steam.account.connect_changed(move |_| {
            if let Some(steam) = weak.upgrade() {
                steam.show_login();
            }
        });
        let weak = Rc::downgrade(&steam);
        steam.login_button.connect_clicked(move |_| {
            let Some(steam) = weak.upgrade() else { return };
            if steam.logged_in() { steam.log_out() } else { steam.ask_password() }
        });
        let weak = Rc::downgrade(&steam);
        steam.check_button.connect_clicked(move |_| {
            let weak = weak.clone();
            glib::spawn_future_local(async move { Steam::check(weak).await.ok() });
        });
        Ok(steam)
    }

    /// Everything on one page, for the preferences.
    fn page(&self) -> adw::PreferencesPage {
        let page = adw::PreferencesPage::builder().title("Steam").icon_name("network-server-symbolic").name("steam").build();
        page.add(&self.login_group("Login"));

        let history = ui::group(
            "Match history",
            Some(
                "How Sync finds your new matches. The key, the authentication code and a share code \
                 come from the pages behind the link buttons. The app shows the matches of the \
                 account you log in with: enter a SteamID64 only for another one.",
            ),
        );
        history.add(&self.api_key);
        for row in [&self.auth_code, &self.share_code, &self.steam_id] {
            history.add(row);
        }
        history.add(&self.check_row);
        page.add(&history);
        page
    }

    /// The login name and the login, under `title`.
    pub fn login_group(&self, title: &str) -> adw::PreferencesGroup {
        let group = ui::group(title, Some(WHY_LOG_IN));
        group.add(&self.account);
        group.add(&self.login_row);
        group
    }

    /// Whether there is a login that still works for the account typed.
    pub fn logged_in(&self) -> bool {
        let saved = self.login.borrow();
        saved.as_ref().is_some_and(|saved| saved.account_name == self.account_name() && !expired(saved))
    }

    /// The accounts known by SteamID64 and login name: the saved login's, and
    /// those Steam remembers on this computer.
    fn known_accounts(&self) -> Vec<(u64, String)> {
        let login = self.login.borrow();
        let login = login.as_ref().and_then(|saved| Some((saved.steam_id?, saved.account_name.clone())));
        login.into_iter().chain(self.accounts.iter().cloned()).collect()
    }

    /// The login name typed, or that of the SteamID64 typed in its place;
    /// one of an unknown account is left as it is.
    fn account_name(&self) -> String {
        name_of(self.account.text().trim(), &self.known_accounts())
    }

    /// Fill in the login name if it is empty and Steam remembers a single
    /// account on this computer.
    pub fn suggest_account(&self) {
        if let ([(_, name)], true) = (self.accounts.as_slice(), self.account.text().trim().is_empty()) {
            self.account.set_text(name);
        }
    }

    /// Call `shown` with whether the login works, now and whenever that may
    /// have changed.
    pub fn on_login_shown(&self, shown: impl Fn(bool) + 'static) {
        shown(self.logged_in());
        self.login_shown.replace(Some(Box::new(shown)));
    }

    /// The SteamID64 typed, or that of the login name typed in its place:
    /// `None` when left empty.
    fn typed_steam_id(&self) -> Result<Option<u64>> {
        id_of(self.steam_id.text().trim(), &self.known_accounts())
    }

    /// The settings as typed, with `steam_id`.
    fn typed(&self, steam_id: Option<u64>) -> SteamConfig {
        SteamConfig {
            steam_api_key: self.api_key.text().trim().into(),
            auth_code: self.auth_code.text().trim().into(),
            known_share_code: self.share_code.text().trim().into(),
            account_name: self.account_name(),
            steam_id,
        }
    }

    /// Whether everything [`Steam::check`] needs is filled in.
    pub fn ready_to_check(&self) -> bool {
        self.typed(None).missing_for_web_api().is_empty()
    }

    /// Save the settings if they changed. A SteamID64 that isn't one is an
    /// error, but doesn't hold back the rest: they are saved with the
    /// SteamID64 as it was.
    pub fn save(&self) -> Result<SteamConfig> {
        let steam_id = self.typed_steam_id();
        let config = self.typed(*steam_id.as_ref().unwrap_or(&self.saved.borrow().steam_id));
        if config != *self.saved.borrow() {
            config.save(&self.paths.config)?;
            self.saved.replace(config.clone());
            if let Some(app) = self.app.upgrade() {
                app.follow_account();
            }
        }
        steam_id.map(|_| config)
    }

    fn save_or_say(&self) -> Option<SteamConfig> {
        match self.save() {
            Ok(config) => Some(config),
            Err(e) => {
                self.host.say(&format!("Not saved: {e:#}"));
                None
            }
        }
    }

    /// Save as the dialog closes, and say in the window if that fails.
    pub fn save_on_close(&self) {
        if let Err(e) = self.save()
            && let Some(app) = self.app.upgrade()
        {
            app.toast(&format!("Not saved: {e:#}"));
        }
    }

    /// Read the saved login again, after logging in or out, and show it.
    fn reread_login(&self) {
        self.login.replace(gc::saved_login(&self.paths.login));
        self.show_login();
        // The account is the one logged in with, unless another is set.
        if let Some(app) = self.app.upgrade() {
            app.follow_account();
        }
    }

    fn show_login(&self) {
        let account = self.account_name();
        match &*self.login.borrow() {
            Some(saved) if saved.account_name == account && expired(saved) => {
                self.login_row.set_title(&escape(&format!("The login as {account} has expired")));
                self.login_row.set_subtitle("Sync can't fetch new matches until you log in again.");
                self.login_button.set_label("Log In");
                self.login_button.add_css_class("suggested-action");
            }
            Some(saved) if saved.account_name == account => {
                self.login_row.set_title(&escape(&format!("Logged in as {account}")));
                let mut until = match saved.expires {
                    Some(at) => format!("Until {}", ui::date(at)),
                    None => "Saved on this computer".into(),
                };
                if let Some(id) = saved.steam_id {
                    until.push_str(&format!(" · SteamID64 {id}"));
                }
                self.login_row.set_subtitle(&until);
                self.login_button.set_label("Log Out");
                self.login_button.remove_css_class("suggested-action");
            }
            _ => {
                self.login_row.set_title("Not logged in");
                self.login_row.set_subtitle(if account.is_empty() {
                    "Fill in your Steam login name, then log in."
                } else {
                    "Sync can't fetch new matches until you log in."
                });
                self.login_button.set_label("Log In");
                self.login_button.add_css_class("suggested-action");
            }
        }
        if let Some(shown) = &*self.login_shown.borrow() {
            shown(self.logged_in());
        }
    }

    fn log_out(self: &Rc<Self>) {
        if let Err(e) = gc::log_out(&self.paths.login) {
            self.host.say(&format!("Couldn't log out: {e:#}"));
        }
        self.reread_login();
    }

    fn ask_password(self: &Rc<Self>) {
        let Some(config) = self.save_or_say() else { return };
        if config.account_name.is_empty() {
            self.account.grab_focus();
            return;
        }
        if local::is_steamid64(&config.account_name) {
            self.host.say("Steam doesn't remember that account on this computer: type its login name instead");
            self.account.grab_focus();
            return;
        }
        let password = adw::PasswordEntryRow::builder().title("Password").build();
        let body = format!(
            "As {}. The password goes to Steam only and isn't stored. Steam may then ask you to \
             approve the login in its mobile app or to type a Steam Guard code.",
            config.account_name
        );
        let ask = entry_dialog("Log In to Steam", &body, password.upcast_ref(), "_Log In");
        let weak = Rc::downgrade(self);
        let typed = password.clone();
        ask.connect_response(Some("ok"), move |_, _| {
            let password = typed.text().to_string();
            typed.set_text("");
            if let (Some(steam), false) = (weak.upgrade(), password.is_empty()) {
                steam.log_in(config.account_name.clone(), password);
            }
        });
        ask.present(Some(&self.host.dialog));
        password.grab_focus();
    }

    fn log_in(self: &Rc<Self>, account: String, password: String) {
        self.login_button.set_sensitive(false);
        self.login_row.set_title("Logging in…");
        self.login_row.set_subtitle("If you use the Steam Guard mobile app, approve the login there.");
        let spinner = adw::Spinner::new();
        self.login_row.add_prefix(&spinner);

        let (codes, receiver) = gc::code_channel();
        let codes = Rc::new(RefCell::new(Some(codes)));
        let asking: Rc<RefCell<Option<adw::AlertDialog>>> = Rc::default();
        // The login runs on a worker thread and says here when Steam wants a
        // code. Checked until the login ends or is cancelled, which takes `codes`.
        let wanted: Arc<Mutex<Option<CodeWanted>>> = Arc::default();
        let (weak, want, sender, slot) = (Rc::downgrade(self), wanted.clone(), codes.clone(), asking.clone());
        glib::timeout_add_local(Duration::from_millis(150), move || {
            if sender.borrow().is_none() {
                return glib::ControlFlow::Break;
            }
            let kind = want.lock().ok().and_then(|mut w| w.take());
            if let (Some(kind), Some(steam)) = (kind, weak.upgrade()) {
                steam.ask_code(kind, sender.clone(), slot.clone());
            }
            glib::ControlFlow::Continue
        });

        let files = LoginFiles { token: self.paths.login.token.clone(), guard: self.paths.login.guard.clone() };
        let (weak, app) = (Rc::downgrade(self), self.app.clone());
        glib::spawn_future_local(async move {
            let result = background(move || {
                gc::log_in(&account, &password, &files, receiver, move |kind| {
                    if let Ok(mut w) = wanted.lock() {
                        *w = Some(kind);
                    }
                })
            })
            .await;
            codes.take();
            if let Some(asking) = asking.take() {
                asking.force_close();
            }
            let Some(steam) = weak.upgrade() else {
                // The dialog was closed meanwhile: the pages still follow.
                if let Some(app) = app.upgrade() {
                    app.follow_account();
                }
                return;
            };
            steam.login_row.remove(&spinner);
            steam.login_button.set_sensitive(true);
            steam.reread_login();
            match result {
                Ok(()) => steam.host.say("Logged in to Steam"),
                Err(e) => steam.login_row.set_subtitle(&escape(&format!("Couldn't log in: {e:#}"))),
            }
        });
    }

    /// Ask for the Steam Guard code; cancelling cancels the login.
    fn ask_code(
        self: &Rc<Self>,
        kind: CodeWanted,
        codes: Rc<RefCell<Option<CodeSender>>>,
        slot: Rc<RefCell<Option<adw::AlertDialog>>>,
    ) {
        let entry = adw::EntryRow::builder().title("Steam Guard code").build();
        entry.set_input_hints(gtk::InputHints::NO_SPELLCHECK | gtk::InputHints::UPPERCASE_CHARS);
        let body = match kind {
            CodeWanted::App => "Approve the login in the Steam mobile app, or type the code it shows.",
            CodeWanted::Email => "Steam emailed a code to your account's address. Type it here.",
        };
        let ask = entry_dialog("Confirm the Login", body, &entry, "_Log In");
        let typed = entry.clone();
        ask.connect_response(None, move |_, response| {
            if response == "ok" && !typed.text().trim().is_empty() {
                if let Some(codes) = codes.borrow().as_ref() {
                    codes.send(&typed.text());
                }
            } else {
                // No code: the login stops.
                codes.take();
            }
        });
        slot.replace(Some(ask.clone()));
        ask.present(Some(&self.host.dialog));
        entry.grab_focus();
    }

    /// Ask the Steam Web API whether it accepts the settings, and show what
    /// it says. Steam may be slow to answer: a dialog closed meanwhile isn't
    /// kept for it.
    pub async fn check(steam: Weak<Steam>) -> Result<()> {
        let saved = {
            let Some(steam) = steam.upgrade() else { return Ok(()) };
            steam.check_button.set_sensitive(false);
            steam.check_row.set_subtitle("Asking Steam…");
            steam.save().context("Not saved")
        };
        let result = match saved {
            Ok(config) => background(move || cs2_fetch::check(&config, local::my_steamid())).await,
            Err(e) => Err(e),
        };
        if let Some(steam) = steam.upgrade() {
            steam.check_button.set_sensitive(true);
            let said = match &result {
                Ok(true) => "Steam accepts these settings, and there are matches after that share code.".into(),
                Ok(false) => "Steam accepts these settings.".into(),
                Err(e) => format!("{e:#}"),
            };
            steam.check_row.set_subtitle(&escape(&said));
        }
        result.map(drop)
    }
}

/// The login name of the account `typed`, which is that name or a SteamID64
/// of one of `accounts`. Steam logs in by name only, so a SteamID64 that
/// isn't among them stays as it is.
fn name_of(typed: &str, accounts: &[(u64, String)]) -> String {
    let known = accounts.iter().find(|(id, _)| id.to_string() == typed);
    known.map_or(typed, |(_, name)| name).to_string()
}

/// The SteamID64 of the account `typed`, which is that ID or the login name
/// of one of `accounts`; `None` when empty.
fn id_of(typed: &str, accounts: &[(u64, String)]) -> Result<Option<u64>> {
    if typed.is_empty() {
        return Ok(None);
    }
    if local::is_steamid64(typed) {
        return Ok(Some(typed.parse()?));
    }
    let known = accounts.iter().find(|(_, name)| name.eq_ignore_ascii_case(typed));
    known.map(|(id, _)| Some(*id)).context(
        "the SteamID64 is a 17-digit number starting with 7656; a login name works for an account Steam remembers on this computer",
    )
}

/// Whether a saved login is past the time its token says it works until.
fn expired(saved: &SavedLoginInfo) -> bool {
    saved.expires.is_some_and(|at| crate::data::now().is_ok_and(|now| at < now))
}

// ---------------------------------------------------------------- AI models

/// A model file's test: running, or what it found.
enum Test {
    Running,
    Done(Result<String, String>),
}

/// The models: every setting for them in the preferences, only the ones to
/// download in the setup.
pub struct AiPage {
    app: Weak<App>,
    host: Host,
    pub page: adw::PreferencesPage,
    /// Show the settings and your own model files too.
    everything: bool,
    groups: RefCell<Vec<adw::PreferencesGroup>>,
    /// The AI settings as last read or saved.
    config: RefCell<ai::Config>,
    /// Why the settings file couldn't be read. Nothing is saved over it then.
    unreadable: Option<String>,
    tests: RefCell<HashMap<PathBuf, Test>>,
    /// Model files whose expander row is open, to keep it open when the page is rebuilt.
    expanded: RefCell<HashSet<PathBuf>>,
    /// While a page is rebuilt, its combo rows report a selection: not a change.
    filling: Cell<bool>,
    /// The models are being moved to another folder (on the General page):
    /// nothing is downloaded, deleted or tested until they are there.
    moving: Cell<bool>,
}

impl AiPage {
    /// With `intro`, the page of the setup: these groups, then the models to
    /// download. Else the page of the preferences.
    pub fn new(app: &Rc<App>, host: &Host, intro: Option<&[adw::PreferencesGroup]>) -> Rc<AiPage> {
        let page = adw::PreferencesPage::builder()
            .title("AI Models")
            .icon_name("applications-engineering-symbolic")
            .name("ai")
            .build();
        for group in intro.unwrap_or_default() {
            page.add(group);
        }
        let (config, unreadable) = match ai::Config::load() {
            Ok(config) => (config, None),
            Err(e) => (ai::Config::default(), Some(format!("{e:#}"))),
        };
        let ai = Rc::new(AiPage {
            app: Rc::downgrade(app),
            host: host.clone(),
            page,
            everything: intro.is_none(),
            groups: RefCell::default(),
            config: RefCell::new(config),
            unreadable,
            tests: RefCell::default(),
            expanded: RefCell::default(),
            filling: Cell::new(false),
            moving: Cell::new(false),
        });
        ai.fill();
        // Looked up once a run: `nvidia-smi` takes a moment.
        if app.gpu.get().is_none() {
            let (weak_app, weak) = (Rc::downgrade(app), Rc::downgrade(&ai));
            glib::spawn_future_local(async move {
                let gpu = background(|| Ok(local::gpu())).await.ok().flatten();
                let Some(app) = weak_app.upgrade() else { return };
                let _ = app.gpu.set(gpu);
                if let Some(ai) = weak.upgrade() {
                    ai.fill();
                }
            });
        }
        ai
    }

    /// The graphics card: `None` until looked up, then the card if there is one.
    fn gpu(&self) -> Option<Option<Gpu>> {
        self.app.upgrade()?.gpu.get().cloned()
    }

    fn toast(&self, text: &str) {
        self.host.say(text);
    }

    /// Build the page from what is installed and set now.
    fn fill(self: &Rc<Self>) {
        self.filling.set(true);
        for group in self.groups.take() {
            self.page.remove(&group);
        }
        let config = self.config.borrow().clone();
        let groups = match config.models_dir() {
            Ok(_) if self.unreadable.is_some() => {
                let group = ui::group("AI settings", Some("Fix the file by hand, or delete it to start over, then open the preferences again."));
                let why = self.unreadable.as_deref().unwrap_or_default();
                let row = adw::ActionRow::builder().title("The AI settings can't be read").subtitle(escape(why).as_str()).build();
                let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
                icon.add_css_class("warning");
                row.add_prefix(&icon);
                group.add(&row);
                vec![self.computer(), group]
            }
            // Nothing to download for a build that can't run it.
            Ok(_) if !self.everything && !CAN_RUN_MODELS => vec![self.computer()],
            Ok(dir) if !self.everything => vec![self.computer(), self.suggested(&dir)],
            Ok(dir) => vec![self.computer(), self.defaults(&config, &dir), self.suggested(&dir), self.own(&config, &dir)],
            Err(e) => {
                let group = ui::group("AI models", None);
                group.add(&adw::ActionRow::builder().title(escape(&format!("{e:#}")).as_str()).build());
                vec![group]
            }
        };
        for group in &groups {
            self.page.add(group);
        }
        self.groups.replace(groups);
        self.filling.set(false);
    }

    fn computer(&self) -> adw::PreferencesGroup {
        let group = ui::group(
            "This computer",
            Some("Reviews are written by a model running on this computer, so nothing leaves it."),
        );
        let row = adw::ActionRow::builder().title("Graphics card").build();
        row.add_prefix(&gtk::Image::from_icon_name("computer-symbolic"));
        match self.gpu() {
            None => row.set_subtitle("Looking…"),
            Some(Some(gpu)) => row.set_subtitle(&escape(&format!("{} with {:.0} GB of video memory", gpu.name, gpu.gigabytes()))),
            Some(None) => row.set_subtitle(
                "Not found. The models need a graphics card; on the processor alone a review \
                 takes many minutes.",
            ),
        }
        group.add(&row);
        if !CAN_RUN_MODELS {
            let row = adw::ActionRow::builder()
                .title("This build can't run models")
                .subtitle("Install PremTrackBtw with its default features, which build llama.cpp for the graphics card (Vulkan).")
                .build();
            let icon = gtk::Image::from_icon_name("dialog-warning-symbolic");
            icon.add_css_class("warning");
            row.add_prefix(&icon);
            group.add(&row);
        }
        group
    }

    fn defaults(self: &Rc<Self>, config: &ai::Config, dir: &Path) -> adw::PreferencesGroup {
        let group = ui::group("Reviews", None);
        let choices = Engine::choices_with(config, dir);
        let mut items = vec!["Best installed".to_string()];
        items.extend(choices.iter().map(Engine::title));
        let selected = config
            .default_model
            .as_ref()
            .and_then(|_| Engine::resolve_with(config, dir, None).ok())
            .and_then(|default| choices.iter().position(|c| *c == default))
            .map_or(0, |i| i + 1);
        let weak = Rc::downgrade(self);
        let model = ui::combo_row("Default model", &items, selected, move |i| {
            let Some(ai) = weak.upgrade().filter(|ai| !ai.filling.get()) else { return };
            ai.change(|config| config.default_model = i.checked_sub(1).and_then(|i| choices.get(i)).map(Engine::id));
        });
        let best = (selected == 0).then(|| Engine::best(config, dir).ok()).flatten();
        let subtitle = match (selected, best) {
            (0, Some(best)) => format!("Now {}. Writes the reviews in the app and for prem-track-btw review.", best.title()),
            _ => "Writes the reviews in the app and for prem-track-btw review.".into(),
        };
        model.set_subtitle(&escape(&subtitle));
        group.add(&model);

        let contexts: Vec<String> = ai::CONTEXTS.iter().map(|c| format!("{}k", c / 1024)).collect();
        let selected = ai::CONTEXTS.iter().position(|c| *c >= config.context()).unwrap_or(ai::CONTEXTS.len() - 1);
        let weak = Rc::downgrade(self);
        let context = ui::combo_row("Context size", &contexts, selected, move |i| {
            let Some(ai) = weak.upgrade().filter(|ai| !ai.filling.get()) else { return };
            ai.change(|config| config.context = ai::CONTEXTS.get(i).copied().filter(|c| *c != ai::DEFAULT_CONTEXT));
        });
        context.set_subtitle(&format!(
            "Tokens the model reads at once: the match and your coaching notes. More needs more \
             video memory; {}k is the default.",
            ai::DEFAULT_CONTEXT / 1024
        ));
        group.add(&context);
        group
    }

    /// Change the AI settings and show the page again.
    fn change(self: &Rc<Self>, edit: impl FnOnce(&mut ai::Config)) {
        if self.unreadable.is_some() {
            return;
        }
        edit(&mut self.config.borrow_mut());
        if let Err(e) = self.config.borrow().save() {
            self.toast(&format!("Couldn't save: {e:#}"));
        }
        self.fill_later();
    }

    /// Change the AI settings only if the change can be saved, and show the
    /// page again: for a change that mustn't be shown without being kept.
    fn try_change(self: &Rc<Self>, edit: impl FnOnce(&mut ai::Config)) -> Result<()> {
        if let Some(why) = &self.unreadable {
            anyhow::bail!("{why}");
        }
        let mut config = self.config.borrow().clone();
        edit(&mut config);
        config.save()?;
        self.config.replace(config);
        self.fill_later();
        Ok(())
    }

    /// Rebuild the page once the handler running now (a combo row's own, say) is done.
    fn fill_later(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(ai) = weak.upgrade() {
                ai.fill();
            }
        });
    }

    /// Whether the models are being moved, saying so if they are.
    fn busy_moving(&self) -> bool {
        if self.moving.get() {
            self.toast("Wait until the models are moved");
        }
        self.moving.get()
    }

    fn suggested(self: &Rc<Self>, dir: &Path) -> adw::PreferencesGroup {
        let group = ui::group(
            "Suggested models",
            Some("All write full reviews: every round and death, rounds to rewatch and a plan."),
        );
        let gpu = self.gpu();
        let suggested = models::suggested(gpu.as_ref().and_then(Option::as_ref));
        let Some(app) = self.app.upgrade() else { return group };
        for model in models::MODELS {
            let path = model.path(dir);
            let row = adw::ActionRow::builder().title(model.title).build();
            let mut subtitle = format!("{} · {}", model.note, ui::size(model.size));
            if let Some(test) = self.test_line(&path) {
                subtitle.push('\n');
                subtitle.push_str(&test);
            }
            row.set_subtitle(&escape(&subtitle));
            if model.name == suggested.name && gpu.is_some() {
                let tag = ui::styled("Suggested", &["caption-heading", "accent"]);
                tag.set_valign(gtk::Align::Center);
                row.add_suffix(&tag);
            }
            let download = app.downloads.borrow().get(model.name).cloned();
            if let Some(download) = download {
                self.show_download(&row, model, download);
            } else if model.installed(dir) {
                row.add_suffix(&self.test_button(&path));
                let delete = ui::icon_button("user-trash-symbolic", "Delete");
                let weak = Rc::downgrade(self);
                delete.connect_clicked(move |_| {
                    if let Some(ai) = weak.upgrade() {
                        ai.ask_delete(model);
                    }
                });
                row.add_suffix(&delete);
            } else {
                let button = gtk::Button::builder().label("Download").valign(gtk::Align::Center).build();
                if model.name == suggested.name {
                    button.add_css_class("suggested-action");
                }
                let weak = Rc::downgrade(self);
                button.connect_clicked(move |_| {
                    if let Some(ai) = weak.upgrade() {
                        ai.download(model);
                    }
                });
                row.add_suffix(&button);
            }
            group.add(&row);
        }
        group
    }

    fn show_download(self: &Rc<Self>, row: &adw::ActionRow, model: &'static models::Model, download: Arc<Download>) {
        let bar = gtk::ProgressBar::builder().valign(gtk::Align::Center).width_request(140).show_text(true).build();
        let stop = ui::icon_button("process-stop-symbolic", "Stop; the download continues from here next time");
        let state = download.clone();
        stop.connect_clicked(move |button| {
            state.cancel.store(true, Ordering::Relaxed);
            button.set_sensitive(false);
        });
        row.add_suffix(&bar);
        row.add_suffix(&stop);
        let update = move || {
            let done = download.done.load(Ordering::Relaxed);
            let what = if download.checking.load(Ordering::Relaxed) { "Checking" } else { "Downloading" };
            bar.set_fraction(done as f64 / model.size as f64);
            bar.set_text(Some(&format!("{what} {:.0}%", 100.0 * done as f64 / model.size as f64)));
        };
        update();
        let (weak, weak_ai) = (row.downgrade(), Rc::downgrade(self));
        glib::timeout_add_local(Duration::from_millis(250), move || {
            // Stops when the page is rebuilt or the dialog closes.
            if weak.upgrade().filter(|row| row.root().is_some()).is_none() {
                return glib::ControlFlow::Break;
            }
            let Some(ai) = weak_ai.upgrade() else { return glib::ControlFlow::Break };
            let running = ai.app.upgrade().is_some_and(|app| app.downloads.borrow().contains_key(model.name));
            if running {
                update();
                return glib::ControlFlow::Continue;
            }
            // Over, and whoever started it (an earlier dialog) can't say so here.
            ai.fill();
            glib::ControlFlow::Break
        });
    }

    fn download(self: &Rc<Self>, model: &'static models::Model) {
        if self.busy_moving() {
            return;
        }
        let (Some(app), Ok(dir)) = (self.app.upgrade(), self.config.borrow().models_dir()) else { return };
        let download = Arc::new(Download::default());
        app.downloads.borrow_mut().insert(model.name, download.clone());
        self.fill();
        let (weak_app, weak) = (Rc::downgrade(&app), Rc::downgrade(self));
        glib::spawn_future_local(async move {
            let state = download.clone();
            let result = background(move || {
                models::pull(&dir, model, &state.cancel, |progress| match progress {
                    models::Progress::Downloading(n) => state.done.store(n, Ordering::Relaxed),
                    models::Progress::Checking(n) => {
                        state.checking.store(true, Ordering::Relaxed);
                        state.done.store(n, Ordering::Relaxed);
                    }
                })
            })
            .await;
            let Some(app) = weak_app.upgrade() else { return };
            app.downloads.borrow_mut().remove(model.name);
            let said = match &result {
                Ok(_) => format!("{} is ready", model.title),
                Err(_) if download.cancel.load(Ordering::Relaxed) => format!("Stopped downloading {}", model.title),
                Err(e) => format!("Couldn't download {}: {e:#}", model.title),
            };
            // In the dialog if it is still open, else in the window.
            match weak.upgrade().filter(|ai| ai.page.root().is_some()) {
                Some(ai) => {
                    ai.toast(&said);
                    ai.fill();
                }
                None => app.toast(&said),
            }
            app.models_changed();
        });
    }

    fn ask_delete(self: &Rc<Self>, model: &'static models::Model) {
        if self.busy_moving() {
            return;
        }
        let body = format!("This frees {}. Its saved reviews stay, and you can download it again.", ui::size(model.size));
        let ask = delete_dialog(&format!("Delete {}?", model.title), &body);
        let weak = Rc::downgrade(self);
        ask.connect_response(Some("delete"), move |_, _| {
            let Some(ai) = weak.upgrade() else { return };
            let dir = ai.config.borrow().models_dir();
            if let Err(e) = dir.and_then(|dir| models::remove(&dir, model)) {
                ai.toast(&format!("Couldn't delete it: {e:#}"));
                ai.fill();
                return;
            }
            // Shows the page again, without the model as the default.
            ai.change(|config| {
                config.forget_default(model.name);
            });
            // The models folder is smaller now, and the model can't be picked.
            if let Some(app) = ai.app.upgrade() {
                app.models_changed();
            }
        });
        ask.present(Some(&self.host.dialog));
    }

    /// What the last test of the file at `path` found, as one line.
    fn test_line(&self, path: &Path) -> Option<String> {
        match self.tests.borrow().get(path)? {
            Test::Running => Some("Testing…".into()),
            Test::Done(Ok(line)) => Some(line.clone()),
            Test::Done(Err(e)) => Some(format!("Doesn't work: {e}")),
        }
    }

    fn test_button(self: &Rc<Self>, path: &Path) -> gtk::Button {
        let button = gtk::Button::builder()
            .label("Test")
            .tooltip_text("Load the model and have it answer, to check that it runs")
            .valign(gtk::Align::Center)
            .build();
        let running = self.tests.borrow().values().any(|t| matches!(t, Test::Running));
        button.set_sensitive(CAN_RUN_MODELS && !running && path.is_file());
        let (weak, path) = (Rc::downgrade(self), path.to_path_buf());
        button.connect_clicked(move |_| {
            if let Some(ai) = weak.upgrade() {
                ai.test(path.clone());
            }
        });
        button
    }

    fn test(self: &Rc<Self>, path: PathBuf) {
        if self.busy_moving() {
            return;
        }
        self.tests.borrow_mut().insert(path.clone(), Test::Running);
        self.fill();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let file = path.clone();
            let result = background(move || models::test(&file)).await;
            let Some(ai) = weak.upgrade() else { return };
            let found = result.map(|t| format!("Works: {}", t.summary())).map_err(|e| format!("{e:#}"));
            ai.tests.borrow_mut().insert(path, Test::Done(found));
            ai.fill();
        });
    }

    fn own(self: &Rc<Self>, config: &ai::Config, dir: &Path) -> adw::PreferencesGroup {
        let group = ui::group(
            "Your model files",
            Some(
                "Any chat model in GGUF format. It writes a brief review (a summary, what to work \
                 on, what went well) unless you turn on full reviews, which only capable models, \
                 such as Gemma 4 E2B or bigger, handle well.",
            ),
        );
        for path in models::own(dir, config) {
            group.add(&self.own_row(config, dir, &path));
        }
        let add = adw::ButtonRow::builder().title("Add Model File…").start_icon_name("list-add-symbolic").build();
        let weak = Rc::downgrade(self);
        add.connect_activated(move |_| {
            if let Some(ai) = weak.upgrade() {
                ai.pick_file();
            }
        });
        group.add(&add);
        group
    }

    fn own_row(self: &Rc<Self>, config: &ai::Config, dir: &Path, path: &Path) -> adw::ExpanderRow {
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let mut subtitle = path.parent().map(|p| p.display().to_string()).unwrap_or_default();
        if !path.is_file() {
            subtitle.push_str(" · missing");
        }
        let row = adw::ExpanderRow::builder()
            .title(escape(&model_title(&name)).as_str())
            .subtitle(escape(&subtitle).as_str())
            .expanded(self.expanded.borrow().contains(path))
            .build();
        let (weak, file) = (Rc::downgrade(self), path.to_path_buf());
        row.connect_expanded_notify(move |row| {
            if let Some(ai) = weak.upgrade() {
                let mut expanded = ai.expanded.borrow_mut();
                if row.is_expanded() {
                    expanded.insert(file.clone());
                } else {
                    expanded.remove(&file);
                }
            }
        });

        // A model we know always writes its own kind of review.
        if models::by_file(&name).is_none() {
            let full = adw::SwitchRow::builder()
                .title("Full reviews")
                .subtitle("Every round and death, rounds to rewatch and a plan")
                .active(config.custom(path).is_some_and(|m| m.full))
                .build();
            let (weak, file) = (Rc::downgrade(self), path.to_path_buf());
            full.connect_active_notify(move |switch| {
                if let Some(ai) = weak.upgrade().filter(|ai| !ai.filling.get()) {
                    let on = switch.is_active();
                    ai.change(|config| config.add_model(file.clone(), on));
                }
            });
            row.add_row(&full);
        }

        let test = adw::ActionRow::builder()
            .title("Test with llama.cpp")
            .subtitle(escape(&self.test_line(path).unwrap_or_else(|| "Not tested yet".into())).as_str())
            .build();
        test.add_suffix(&self.test_button(path));
        row.add_row(&test);

        // Files in the models folder are found by themselves; others can be forgotten.
        if path.parent() != Some(dir) {
            let forget = adw::ButtonRow::builder().title("Remove From the List").build();
            forget.add_css_class("destructive-action");
            let (weak, file) = (Rc::downgrade(self), path.to_path_buf());
            forget.connect_activated(move |_| {
                if let Some(ai) = weak.upgrade() {
                    ai.change(|config| config.remove_model(&file));
                }
            });
            row.add_row(&forget);
        }
        row
    }

    fn pick_file(self: &Rc<Self>) {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some("GGUF models"));
        filter.add_suffix("gguf");
        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&filter);
        let chooser = gtk::FileDialog::builder().title("Add a Model File").filters(&filters).modal(true).build();
        let window = self.app.upgrade().map(|app| app.window.clone());
        let weak = Rc::downgrade(self);
        chooser.open(window.as_ref(), gio::Cancellable::NONE, move |file| {
            let (Some(ai), Ok(Some(path))) = (weak.upgrade(), file.map(|f| f.path())) else { return };
            ai.expanded.borrow_mut().insert(path.clone());
            ai.change(|config| config.add_model(path.clone(), false));
            if CAN_RUN_MODELS {
                ai.test(path);
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_is_known_by_its_login_name_or_steamid() {
        let accounts = [(76561198000000001, "me".to_string())];
        assert_eq!(name_of("me", &accounts), "me");
        assert_eq!(name_of("76561198000000001", &accounts), "me");
        assert_eq!(name_of("someone", &accounts), "someone", "typed for the first time");
        assert_eq!(name_of("76561198000000002", &accounts), "76561198000000002", "unknown");

        assert_eq!(id_of("", &accounts).unwrap(), None);
        assert_eq!(id_of("76561198000000002", &accounts).unwrap(), Some(76561198000000002));
        assert_eq!(id_of("Me", &accounts).unwrap(), Some(76561198000000001));
        assert!(id_of("someone", &accounts).is_err());
    }
}
