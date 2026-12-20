//! Preferences (Ctrl+,): the Steam settings fetching needs and the Steam
//! login, and the models AI reviews are written with.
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
use cs2_cli::review::{CAN_RUN_MODELS, Engine};
use cs2_cli::{ai, knowledge, models};
use cs2_fetch::config::Config as SteamConfig;
use cs2_fetch::gc::{self, CodeSender, CodeWanted, LoginFiles, SavedLoginInfo};
use gtk::{gio, glib};

use crate::ui::{self, escape};
use crate::{App, background};

const API_KEY_PAGE: &str = "https://steamcommunity.com/dev/apikey";
const MATCH_HISTORY_PAGE: &str =
    "https://help.steampowered.com/en/wizard/HelpWithGameIssue/?appid=730&issueid=128";

/// A model download, running in the background: it carries on when the
/// dialog closes, and a dialog opened again shows it.
#[derive(Default)]
pub struct Download {
    done: AtomicU64,
    checking: AtomicBool,
    cancel: AtomicBool,
}

/// Open the preferences, on the page named `page` ("steam" or "ai") if given.
pub fn open(app: &Rc<App>, page: Option<&str>) {
    let dialog = adw::PreferencesDialog::builder().search_enabled(false).build();
    let steam = match Steam::new(app, &dialog) {
        Ok(steam) => Some(steam),
        Err(e) => {
            app.toast(&format!("Couldn't read the Steam settings: {e:#}"));
            None
        }
    };
    let ai = AiPage::new(app, &dialog);
    if let Some(page) = page {
        dialog.set_visible_page_name(page);
    }
    // Holds both pages' state while the dialog is open.
    let held = RefCell::new(Some((steam, ai)));
    let weak = Rc::downgrade(app);
    dialog.connect_closed(move |_| {
        if let Some((Some(steam), _)) = held.take()
            && let Err(e) = steam.save()
            && let Some(app) = steam.app.upgrade()
        {
            app.toast(&format!("Not saved: {e:#}"));
        }
        // An open match page shows the models and the default as they are now.
        if let Some(app) = weak.upgrade() {
            app.models_changed();
        }
    });
    dialog.present(Some(&app.window));
}

fn link_button(uri: &'static str, tooltip: &str) -> gtk::Button {
    let button = ui::icon_button("adw-external-link-symbolic", tooltip);
    button.connect_clicked(move |button| {
        let window = button.root().and_downcast::<gtk::Window>();
        gtk::UriLauncher::new(uri).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
    });
    button
}

/// A dialog asking for one line of text in `entry`, answered with `ok`
/// ("_Log In") or cancelled. The caller connects its responses and presents it.
fn entry_dialog(heading: &str, body: &str, entry: &adw::EntryRow, ok: &str) -> adw::AlertDialog {
    let ask = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .extra_child(&ui::single(entry))
        .default_response("ok")
        .close_response("cancel")
        .build();
    ask.add_responses(&[("cancel", "_Cancel"), ("ok", ok)]);
    ask.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    entry.set_activates_default(true);
    ask
}

// ---------------------------------------------------------------- Steam

struct Steam {
    app: Weak<App>,
    dialog: adw::PreferencesDialog,
    paths: cs2_fetch::Paths,
    /// The settings as last read or saved, to save only what changed.
    saved: RefCell<SteamConfig>,
    /// The saved Steam login, as last read.
    login: RefCell<Option<SavedLoginInfo>>,
    /// The SteamID64 logged in to Steam on this computer.
    detected: Option<String>,
    account: adw::EntryRow,
    api_key: adw::PasswordEntryRow,
    auth_code: adw::EntryRow,
    share_code: adw::EntryRow,
    steam_id: adw::EntryRow,
    login_row: adw::ActionRow,
    login_button: gtk::Button,
    check_row: adw::ActionRow,
    check_button: gtk::Button,
}

impl Steam {
    fn new(app: &Rc<App>, dialog: &adw::PreferencesDialog) -> Result<Rc<Steam>> {
        let paths = local::fetch_paths()?;
        let config = SteamConfig::read(&paths.config)?;
        let page = adw::PreferencesPage::builder().title("Steam").icon_name("network-server-symbolic").name("steam").build();

        let entry = |title: &str, value: &str| {
            let row = adw::EntryRow::builder().title(title).text(value).build();
            row.set_input_hints(gtk::InputHints::NO_SPELLCHECK);
            row
        };
        let account = entry("Steam login name", &config.account_name);
        let login_row = adw::ActionRow::builder().title("Not logged in").build();
        let login_button = gtk::Button::builder().label("Log In").valign(gtk::Align::Center).build();
        login_row.add_suffix(&login_button);
        let login = ui::group(
            "Login",
            Some(
                "Sync asks CS2's Game Coordinator for your demos' download links, which needs your \
                 Steam account logged in. You log in once; the login is kept for about 200 days, \
                 and your password is never stored.",
            ),
        );
        login.add(&account);
        login.add(&login_row);
        page.add(&login);

        let api_key = adw::PasswordEntryRow::builder().title("Steam Web API key").text(&config.steam_api_key).build();
        api_key.add_suffix(&link_button(API_KEY_PAGE, "Get a key on steamcommunity.com"));
        let auth_code = entry("Match history authentication code", &config.auth_code);
        auth_code.add_suffix(&link_button(MATCH_HISTORY_PAGE, "Create the code on Steam's match history page"));
        let share_code = entry("Share code of a recent match", &config.known_share_code);
        share_code.add_suffix(&link_button(MATCH_HISTORY_PAGE, "Copy one from Steam's match history page"));
        let steam_id = entry("SteamID64", &config.steam_id.map(|id| id.to_string()).unwrap_or_default());
        steam_id.set_input_purpose(gtk::InputPurpose::Digits);
        let check_row = adw::ActionRow::builder()
            .title("Check with Steam")
            .subtitle("Asks the Steam Web API whether it accepts these settings")
            .build();
        let check_button = gtk::Button::builder().label("Check").valign(gtk::Align::Center).build();
        check_row.add_suffix(&check_button);
        let detected = local::local_steamid();
        let description = format!(
            "How Sync finds your new matches. The key, the authentication code and a share code \
             come from the pages behind the link buttons. Leave the SteamID64 empty for the \
             account logged in to Steam on this computer{}.",
            detected.as_ref().map(|id| format!(" ({id})")).unwrap_or_default()
        );
        let history = ui::group("Match history", Some(&description));
        for row in [api_key.upcast_ref::<gtk::Widget>(), auth_code.upcast_ref(), share_code.upcast_ref(), steam_id.upcast_ref(), check_row.upcast_ref()] {
            history.add(row);
        }
        page.add(&history);
        dialog.add(&page);

        let steam = Rc::new(Steam {
            app: Rc::downgrade(app),
            dialog: dialog.clone(),
            paths,
            saved: RefCell::new(config),
            login: RefCell::default(),
            detected,
            account,
            api_key,
            auth_code,
            share_code,
            steam_id,
            login_row,
            login_button,
            check_row,
            check_button,
        });
        steam.reread_login();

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
            let logged_in = steam.login.borrow().as_ref().is_some_and(|saved| {
                saved.account_name == steam.account.text().trim() && !expired(saved)
            });
            if logged_in { steam.log_out() } else { steam.ask_password() }
        });
        let weak = Rc::downgrade(&steam);
        steam.check_button.connect_clicked(move |_| {
            if let Some(steam) = weak.upgrade() {
                steam.check();
            }
        });
        Ok(steam)
    }

    /// The SteamID64 as typed: `None` when left empty.
    fn typed_steam_id(&self) -> Result<Option<u64>> {
        let id = self.steam_id.text();
        match id.trim() {
            "" => Ok(None),
            id => id
                .parse::<u64>()
                .ok()
                .filter(|_| local::is_steamid64(id))
                .map(Some)
                .context("the SteamID64 is a 17-digit number starting with 7656"),
        }
    }

    /// Save the settings if they changed. A SteamID64 that isn't one is an
    /// error, but doesn't hold back the rest: they are saved with the
    /// SteamID64 as it was.
    fn save(&self) -> Result<SteamConfig> {
        let steam_id = self.typed_steam_id();
        let config = SteamConfig {
            steam_api_key: self.api_key.text().trim().into(),
            auth_code: self.auth_code.text().trim().into(),
            known_share_code: self.share_code.text().trim().into(),
            account_name: self.account.text().trim().into(),
            steam_id: *steam_id.as_ref().unwrap_or(&self.saved.borrow().steam_id),
        };
        if config != *self.saved.borrow() {
            config.save(&self.paths.config)?;
            self.saved.replace(config.clone());
        }
        steam_id.map(|_| config)
    }

    fn save_or_say(&self) -> Option<SteamConfig> {
        match self.save() {
            Ok(config) => Some(config),
            Err(e) => {
                self.dialog.add_toast(adw::Toast::new(&format!("Not saved: {e:#}")));
                None
            }
        }
    }

    /// Read the saved login again, after logging in or out, and show it.
    fn reread_login(&self) {
        self.login.replace(gc::saved_login(&self.paths.login));
        self.show_login();
    }

    fn show_login(&self) {
        let account = self.account.text();
        let account = account.trim();
        match &*self.login.borrow() {
            Some(saved) if saved.account_name == account && expired(saved) => {
                self.login_row.set_title(&escape(&format!("The login as {account} has expired")));
                self.login_row.set_subtitle("Sync can't fetch new matches until you log in again.");
                self.login_button.set_label("Log In");
                self.login_button.add_css_class("suggested-action");
            }
            Some(saved) if saved.account_name == account => {
                self.login_row.set_title(&escape(&format!("Logged in as {account}")));
                let until = match saved.expires {
                    Some(at) => format!("Until {}", ui::date(at)),
                    None => "Saved on this computer".into(),
                };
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
    }

    fn log_out(self: &Rc<Self>) {
        if let Err(e) = gc::log_out(&self.paths.login) {
            self.dialog.add_toast(adw::Toast::new(&format!("Couldn't log out: {e:#}")));
        }
        self.reread_login();
    }

    fn ask_password(self: &Rc<Self>) {
        let Some(config) = self.save_or_say() else { return };
        if config.account_name.is_empty() {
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
        ask.present(Some(&self.dialog));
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
        let weak = Rc::downgrade(self);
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
            let Some(steam) = weak.upgrade() else { return };
            steam.login_row.remove(&spinner);
            steam.login_button.set_sensitive(true);
            steam.reread_login();
            match result {
                Ok(()) => steam.dialog.add_toast(adw::Toast::new("Logged in to Steam")),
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
        ask.present(Some(&self.dialog));
        entry.grab_focus();
    }

    fn check(self: &Rc<Self>) {
        let Some(config) = self.save_or_say() else { return };
        self.check_button.set_sensitive(false);
        self.check_row.set_subtitle("Asking Steam…");
        let (weak, me) = (Rc::downgrade(self), self.detected.as_ref().and_then(|id| id.parse().ok()));
        glib::spawn_future_local(async move {
            let result = background(move || cs2_fetch::check(&config, me)).await;
            let Some(steam) = weak.upgrade() else { return };
            steam.check_button.set_sensitive(true);
            let said = match result {
                Ok(true) => "Steam accepts these settings, and there are matches after that share code.".into(),
                Ok(false) => "Steam accepts these settings.".into(),
                Err(e) => format!("{e:#}"),
            };
            steam.check_row.set_subtitle(&escape(&said));
        });
    }
}

/// Whether a saved login is past the time its token says it works until.
fn expired(saved: &SavedLoginInfo) -> bool {
    saved.expires.is_some_and(|at| at < now())
}

fn now() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

// ---------------------------------------------------------------- AI models

/// A model file's test: running, or what it found.
enum Test {
    Running,
    Done(Result<String, String>),
}

struct AiPage {
    app: Weak<App>,
    dialog: adw::PreferencesDialog,
    page: adw::PreferencesPage,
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
}

impl AiPage {
    fn new(app: &Rc<App>, dialog: &adw::PreferencesDialog) -> Rc<AiPage> {
        let page = adw::PreferencesPage::builder()
            .title("AI Models")
            .icon_name("applications-engineering-symbolic")
            .name("ai")
            .build();
        dialog.add(&page);
        let (config, unreadable) = match ai::Config::load() {
            Ok(config) => (config, None),
            Err(e) => (ai::Config::default(), Some(format!("{e:#}"))),
        };
        let ai = Rc::new(AiPage {
            app: Rc::downgrade(app),
            dialog: dialog.clone(),
            page,
            groups: RefCell::default(),
            config: RefCell::new(config),
            unreadable,
            tests: RefCell::default(),
            expanded: RefCell::default(),
            filling: Cell::new(false),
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
        self.dialog.add_toast(adw::Toast::new(text));
    }

    /// Build the page from what is installed and set now.
    fn fill(self: &Rc<Self>) {
        self.filling.set(true);
        for group in self.groups.take() {
            self.page.remove(&group);
        }
        let config = self.config.borrow().clone();
        let groups = match local::models_dir() {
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
            Ok(dir) => vec![self.computer(), self.defaults(&config, &dir), self.suggested(&dir), self.own(&config, &dir), self.notes()],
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
                "Not found. The models need a graphics card with 8 GB of video memory or more; on \
                 the processor alone a review takes many minutes.",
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
        // Rebuilt after the combo row's own handler is done.
        let weak = Rc::downgrade(self);
        glib::idle_add_local_once(move || {
            if let Some(ai) = weak.upgrade() {
                ai.fill();
            }
        });
    }

    fn suggested(self: &Rc<Self>, dir: &Path) -> adw::PreferencesGroup {
        let group = ui::group(
            "Suggested models",
            Some("Both write full reviews: every round and death, rounds to rewatch and a plan."),
        );
        let gpu = self.gpu();
        let suggested = models::suggested(gpu.as_ref().and_then(Option::as_ref));
        let Some(app) = self.app.upgrade() else { return group };
        for model in models::MODELS {
            let path = model.path(dir);
            let row = adw::ActionRow::builder().title(model.title).build();
            let mut subtitle = format!("{} · {:.1} GB", model.note, model.size as f64 / 1e9);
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
        let (Some(app), Ok(dir)) = (self.app.upgrade(), local::models_dir()) else { return };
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
        let ask = adw::AlertDialog::builder()
            .heading(format!("Delete {}?", model.title))
            .body(format!(
                "This frees {:.1} GB. Its saved reviews stay, and you can download it again.",
                model.size as f64 / 1e9
            ))
            .default_response("cancel")
            .close_response("cancel")
            .build();
        ask.add_responses(&[("cancel", "_Cancel"), ("delete", "_Delete")]);
        ask.set_response_appearance("delete", adw::ResponseAppearance::Destructive);
        let weak = Rc::downgrade(self);
        ask.connect_response(Some("delete"), move |_, _| {
            let Some(ai) = weak.upgrade() else { return };
            if let Err(e) = local::models_dir().and_then(|dir| models::remove(&dir, model)) {
                ai.toast(&format!("Couldn't delete it: {e:#}"));
                ai.fill();
                return;
            }
            // Shows the page again, without the model as the default.
            ai.change(|config| {
                config.forget_default(model.name);
            });
        });
        ask.present(Some(&self.dialog));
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
                 on, what went well) unless you turn on full reviews, which only models of about \
                 12B parameters or more handle well.",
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
            .title(escape(&name).as_str())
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

    fn notes(self: &Rc<Self>) -> adw::PreferencesGroup {
        let group = ui::group("Coaching notes", None);
        let Ok(dir) = local::knowledge_dir() else { return group };
        let subtitle = match knowledge::note_files(&dir).len() {
            0 => format!(
                "Put .md or .txt files in {}: map callouts, line-ups, your role, what you are \
                 working on. Full reviews read them next to the match.",
                dir.display()
            ),
            n => format!("{} in {}. Full reviews read them next to the match.", ui::plural(n, "file", "files"), dir.display()),
        };
        let row = adw::ActionRow::builder().title("Your notes").subtitle(escape(&subtitle).as_str()).build();
        let open = gtk::Button::builder().label("Open Folder").valign(gtk::Align::Center).build();
        let weak = Rc::downgrade(self);
        open.connect_clicked(move |button| {
            let Some(ai) = weak.upgrade() else { return };
            if let Err(e) = std::fs::create_dir_all(&dir) {
                ai.toast(&format!("Couldn't create {}: {e}", dir.display()));
                return;
            }
            let window = button.root().and_downcast::<gtk::Window>();
            gtk::FileLauncher::new(Some(&gio::File::for_path(&dir))).launch(window.as_ref(), gio::Cancellable::NONE, |_| {});
        });
        row.add_suffix(&open);
        group.add(&row);
        group
    }
}
