//! The setup of a new database: connects Steam, runs the first sync, and
//! says what the AI features and the pages are for. It opens by itself while
//! no match is saved and it wasn't finished, and from the empty pages'
//! "Set Up" button (`win.setup`).
//!
//! The Steam settings and the models are the preferences' own
//! ([`Steam`], [`AiPage`]), put on the setup's pages.

use std::cell::RefCell;
use std::path::Path;
use std::rc::{Rc, Weak};

use adw::prelude::*;
use anyhow::Result;
use cs2_store::Store;
use gtk::glib;

use crate::preferences::{AiPage, Host, Steam};
use crate::ui::{self, escape, main_button};
use crate::{APP_ID, App, SYNC_ICON, background, sync_tooltip};

/// The pages after the welcome, in order: their tags and titles.
const STEPS: [(&str, &str); 5] = [
    ("login", "Log In to Steam"),
    ("history", "Your Match History"),
    ("sync", "The First Sync"),
    ("ai", "The AI Coach"),
    ("tour", "Where Things Are"),
];

/// The first step's button.
const CHECK: &str = "Check and Continue";

/// Open the setup if this database needs it: `new_db` says there was none
/// when the app started.
pub fn offer(app: &Rc<App>, new_db: bool) {
    if new_db {
        app.settings.borrow_mut().setup_done = false;
    }
    if app.settings.borrow().setup_done {
        return;
    }
    let (db, weak) = (app.db.clone(), Rc::downgrade(app));
    glib::spawn_future_local(async move {
        let empty = background(move || is_empty(&db)).await;
        let Some(app) = weak.upgrade() else { return };
        match empty {
            Ok(true) => open(&app),
            Ok(false) => done(&app),
            // The page behind says what is wrong with the database.
            Err(_) => {}
        }
    });
}

fn is_empty(db: &Path) -> Result<bool> {
    Ok(!db.exists() || Store::open(db)?.match_count()? == 0)
}

/// Don't offer the setup again.
fn done(app: &App) {
    let mut settings = app.settings.borrow_mut();
    settings.setup_done = true;
    settings.save();
}

struct Setup {
    app: Weak<App>,
    dialog: adw::Dialog,
    nav: adw::NavigationView,
    steam: Rc<Steam>,
    /// Held for its page.
    _ai: Rc<AiPage>,
    /// Checks the match history settings, and goes on.
    history_next: gtk::Button,
    /// Why Steam doesn't accept them.
    rejected: adw::Banner,
    /// How far the first sync is, on its own page and on the last one.
    sync_rows: [SyncRow; 2],
    /// Starts the sync; goes on once it runs.
    sync_button: gtk::Button,
    /// Goes on without a sync.
    skip_button: gtk::Button,
}

/// Open the setup, at its start: what was filled in before is still there.
pub fn open(app: &Rc<App>) {
    let toasts = adw::ToastOverlay::new();
    let dialog = adw::Dialog::builder().title("Set Up PremTrackBtw").content_width(620).content_height(720).child(&toasts).build();
    let shown = toasts.downgrade();
    let toast = move |toast| {
        if let Some(toasts) = shown.upgrade() {
            toasts.add_toast(toast);
        }
    };
    let host = Host { app: Rc::downgrade(app), dialog: dialog.clone(), toast: Rc::new(toast) };
    let steam = match Steam::new(app, &host) {
        Ok(steam) => steam,
        Err(e) => {
            app.toast(&format!("Couldn't read the Steam settings: {e:#}"));
            return;
        }
    };
    let ai = AiPage::new(app, &host, Some(&ai_intro()));
    let nav = adw::NavigationView::new();
    toasts.set_child(Some(&nav));

    let sync_rows = [SyncRow::new(), SyncRow::new()];
    let [login_next, history_next, sync_button, ai_next, finish] =
        ["Next", CHECK, SyncState::NotStarted.button(), "Next", "Done"].map(main_button);
    let skip_button = gtk::Button::builder().label("Do It Later").css_classes(["pill"]).build();
    let start = main_button("Set Up");
    let rejected = adw::Banner::builder().use_markup(false).build();

    nav.add(&welcome_page(&start));
    nav.add(&step_page("login", &login_page(&steam), &[&login_next]));
    nav.add(&step_page("history", &history_page(&steam, &rejected), &[&history_next]));
    nav.add(&step_page("sync", &sync_page(&sync_rows[0]), &[&skip_button, &sync_button]));
    nav.add(&step_page("ai", &ai.page, &[&ai_next]));
    nav.add(&step_page("tour", &tour_page(&sync_rows[1]), &[&finish]));

    let setup = Rc::new(Setup {
        app: Rc::downgrade(app),
        dialog: dialog.clone(),
        nav,
        steam,
        _ai: ai,
        history_next,
        rejected,
        sync_rows,
        sync_button,
        skip_button,
    });

    let steps = [(&start, "login"), (&login_next, "history"), (&setup.skip_button, "ai"), (&ai_next, "tour")];
    for (button, tag) in steps {
        let weak = Rc::downgrade(&setup);
        button.connect_clicked(move |_| {
            if let Some(setup) = weak.upgrade() {
                setup.show(tag);
            }
        });
    }
    setup.steam.on_login_shown(move |logged_in| login_next.set_sensitive(logged_in));
    setup.show_history_filled();
    let steam = &setup.steam;
    let fields: [&gtk::Editable; 3] = [steam.api_key.upcast_ref(), steam.auth_code.upcast_ref(), steam.share_code.upcast_ref()];
    for field in fields {
        let weak = Rc::downgrade(&setup);
        field.connect_changed(move |_| {
            if let Some(setup) = weak.upgrade() {
                setup.show_history_filled();
            }
        });
    }
    let weak = Rc::downgrade(&setup);
    setup.history_next.connect_clicked(move |_| {
        if let Some(setup) = weak.upgrade() {
            setup.check_history();
        }
    });
    let weak = Rc::downgrade(&setup);
    setup.sync_button.connect_clicked(move |_| {
        if let Some(setup) = weak.upgrade() {
            setup.sync_or_go_on();
        }
    });
    let weak = Rc::downgrade(&setup);
    app.on_sync_changed(move || {
        weak.upgrade().is_some_and(|setup| {
            setup.show_sync();
            true
        })
    });
    setup.show_sync();
    let weak = Rc::downgrade(&setup);
    finish.connect_clicked(move |_| {
        let Some(setup) = weak.upgrade() else { return };
        if let Some(app) = setup.app.upgrade() {
            done(&app);
        }
        setup.dialog.close();
    });

    // Holds the setup while the dialog is open.
    let held = RefCell::new(Some(setup));
    dialog.connect_closed(move |_| {
        let Some(setup) = held.take() else { return };
        let Some(app) = setup.app.upgrade() else { return };
        app.setup_open.set(false);
        setup.steam.save_on_close();
    });
    app.setup_open.set(true);
    dialog.present(Some(&app.window));
    ui::keep_focus(&app.window, &dialog);
}

impl Setup {
    fn show(&self, tag: &str) {
        self.nav.push_by_tag(tag);
    }

    /// The match history can be checked once its settings are filled in.
    fn show_history_filled(&self) {
        self.history_next.set_sensitive(self.steam.ready_to_check());
    }

    /// Ask Steam about the match history settings, and go on if it accepts
    /// them; else the page says why.
    fn check_history(self: &Rc<Self>) {
        self.history_next.set_sensitive(false);
        self.history_next.set_label("Asking Steam…");
        let (weak, steam) = (Rc::downgrade(self), Rc::downgrade(&self.steam));
        glib::spawn_future_local(async move {
            let checked = Steam::check(steam).await;
            let Some(setup) = weak.upgrade() else { return };
            setup.history_next.set_label(CHECK);
            setup.show_history_filled();
            if let Err(why) = &checked {
                setup.rejected.set_title(&format!("{why:#}"));
            }
            setup.rejected.set_revealed(checked.is_err());
            if checked.is_ok()
                && let Some(app) = setup.app.upgrade()
            {
                // An earlier sync may have been for another account, or found
                // nothing with other settings: it can be started again, and
                // one still running is followed by one with these.
                app.sync_settings_changed();
                setup.show_sync();
            }
            // Unless the page was left meanwhile.
            if checked.is_ok() && setup.nav.visible_page_tag().is_some_and(|tag| tag == "history") {
                setup.show("sync");
            }
        });
    }

    fn sync_or_go_on(&self) {
        let Some(app) = self.app.upgrade() else { return };
        if SyncState::of(&app).goes_on() {
            self.show("ai");
        } else {
            app.sync();
        }
    }

    fn show_sync(&self) {
        let Some(app) = self.app.upgrade() else { return };
        let state = SyncState::of(&app);
        for row in &self.sync_rows {
            row.show(&state);
        }
        self.sync_button.set_label(state.button());
        self.skip_button.set_visible(!state.goes_on());
    }
}

/// Where the first sync is, and what there is to say about it.
enum SyncState {
    NotStarted,
    Running(String),
    /// It fetched what there was.
    Done(String),
    Failed(String),
}

impl SyncState {
    fn of(app: &App) -> SyncState {
        match (app.sync_step.get(), &*app.sync_end.borrow()) {
            (Some(step), _) => SyncState::Running(sync_tooltip(step)),
            (None, Some(end)) if end.fetched => SyncState::Done(end.lines.join("\n")),
            (None, Some(end)) => SyncState::Failed(end.lines.join("\n")),
            (None, None) => SyncState::NotStarted,
        }
    }

    /// Whether the setup can go on: the sync runs by itself, or is done.
    fn goes_on(&self) -> bool {
        matches!(self, SyncState::Running(_) | SyncState::Done(_))
    }

    fn button(&self) -> &'static str {
        match self {
            SyncState::NotStarted => "Start the First Sync",
            SyncState::Running(_) | SyncState::Done(_) => "Next",
            SyncState::Failed(_) => "Try Again",
        }
    }

    fn title(&self) -> &'static str {
        match self {
            SyncState::NotStarted => "Not synced yet",
            SyncState::Running(_) => "The first sync is running",
            SyncState::Done(_) => "The first sync is done",
            SyncState::Failed(_) => "The first sync couldn't fetch your matches",
        }
    }

    fn details(&self) -> &str {
        match self {
            SyncState::NotStarted => "Your matches show up in the app once they are analyzed.",
            SyncState::Running(said) | SyncState::Done(said) | SyncState::Failed(said) => said,
        }
    }
}

struct SyncRow {
    row: adw::ActionRow,
    icon: adw::Bin,
}

impl SyncRow {
    fn new() -> SyncRow {
        let icon = adw::Bin::new();
        let row = adw::ActionRow::new();
        row.add_prefix(&icon);
        SyncRow { row, icon }
    }

    fn show(&self, state: &SyncState) {
        self.row.set_title(state.title());
        self.row.set_subtitle(&escape(state.details()));
        let image = |name: &str, class: &str| -> gtk::Widget {
            let image = gtk::Image::from_icon_name(name);
            image.add_css_class(class);
            image.upcast()
        };
        match state {
            // The spinner goes on turning from one step to the next.
            SyncState::Running(_) if self.icon.child().is_some_and(|c| c.is::<adw::Spinner>()) => {}
            SyncState::Running(_) => self.icon.set_child(Some(&adw::Spinner::new())),
            SyncState::NotStarted => self.icon.set_child(Some(&image(SYNC_ICON, "dim-label"))),
            SyncState::Done(_) => self.icon.set_child(Some(&image("object-select-symbolic", "success"))),
            SyncState::Failed(_) => self.icon.set_child(Some(&image("dialog-warning-symbolic", "warning"))),
        }
    }
}

// ----------------------------------------------------------------- Pages

/// `content` under a header, over `buttons`.
fn page(tag: &str, title: &str, header: &adw::HeaderBar, content: &impl IsA<gtk::Widget>, buttons: &[&gtk::Button]) -> adw::NavigationPage {
    let bar = ui::hbox(12);
    bar.set_halign(gtk::Align::Center);
    bar.set_margin_top(12);
    bar.set_margin_bottom(18);
    for button in buttons {
        bar.append(*button);
    }
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(header);
    toolbar.set_content(Some(content));
    toolbar.add_bottom_bar(&bar);
    adw::NavigationPage::builder().title(title).tag(tag).child(&toolbar).build()
}

/// The page of the step tagged `tag`.
fn step_page(tag: &str, content: &adw::PreferencesPage, buttons: &[&gtk::Button]) -> adw::NavigationPage {
    let step = STEPS.iter().position(|(t, _)| *t == tag).expect("a step of the setup");
    let title = STEPS[step].1;
    let heading = adw::WindowTitle::new(title, &format!("Step {} of {}", step + 1, STEPS.len()));
    page(tag, title, &adw::HeaderBar::builder().title_widget(&heading).build(), content, buttons)
}

fn welcome_page(start: &gtk::Button) -> adw::NavigationPage {
    let steps = ui::boxed_list();
    for (icon, title, subtitle) in [
        (
            "network-server-symbolic",
            "Connect Steam",
            "With your Steam login, a Web API key and two codes from Steam's match history page. You do this once.",
        ),
        (SYNC_ICON, "Fetch your matches", "The app downloads their demos from Valve and analyzes them here."),
        ("applications-engineering-symbolic", "Choose an AI coach", "Optional: a model that runs on your graphics card."),
    ] {
        steps.append(&info_row(icon, title, subtitle));
    }
    let content = adw::StatusPage::builder()
        .icon_name(APP_ID)
        .title("Welcome to PremTrackBtw")
        .description("Your CS2 Premier matches, from your own demos: how you aim, move and trade, and what to work on next.")
        .child(&adw::Clamp::builder().maximum_size(480).child(&steps).build())
        .build();
    let header = adw::HeaderBar::builder().show_title(false).build();
    page("welcome", "Welcome", &header, &content, &[start])
}

/// The settings Steam finds matches by. `rejected` says why it doesn't
/// accept them, at the top, where it can't be missed.
fn history_page(steam: &Steam, rejected: &adw::Banner) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let key = ui::group(
        "Steam Web API key",
        Some(
            "Lets the app ask Steam which matches you played. The button in the row opens Steam's \
             page for it; if that asks for a domain name, any will do, such as localhost.",
        ),
    );
    key.add(&steam.api_key);
    page.add(&key);

    let codes = ui::group(
        "Match history codes",
        Some(
            "Both are on Steam's match history page, which the buttons open: create the \
             authentication code there, and copy the share code of a recent match (it starts with \
             CSGO-).",
        ),
    );
    codes.add(&steam.auth_code);
    codes.add(&steam.share_code);
    page.add(&codes);

    let account = ui::group(
        "Another account",
        Some(
            "The app shows the matches of the account you logged in with, so you can leave this \
             empty. If you enter another one, the codes above must be that account's.",
        ),
    );
    account.add(&steam.steam_id);
    page.add(&account);
    page.set_banner(Some(rejected));
    page
}

fn login_page(steam: &Steam) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    steam.suggest_account();
    page.add(&steam.login_group("Your Steam login"));
    page.add(&info_group(
        "Good to know",
        None,
        &[
            (
                "avatar-default-symbolic",
                "Use the account you play on",
                "Type the name you log in to Steam with, not your profile name. The SteamID64 works too for an account Steam remembers on this computer.",
            ),
            (
                "security-high-symbolic",
                "Your settings stay on this computer",
                "The key, the codes and the login are saved in files only you can read, and are sent to Steam only.",
            ),
        ],
    ));
    page
}

fn sync_page(sync: &SyncRow) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let what = ui::group(
        "Fetch your matches",
        Some(
            "Downloads the demos of your recent matches and the map data, then analyzes them. \
             Valve deletes demos after about a month, so older matches can't be fetched.",
        ),
    );
    what.add(&sync.row);
    page.add(&what);
    let know = info_group(
        "Good to know",
        None,
        &[
            (
                "dialog-warning-symbolic",
                "Close CS2 before a sync",
                "The app logs your account in to CS2 for a few seconds, which could drop you from a match.",
            ),
            (
                "document-open-recent-symbolic",
                "The first one takes a while",
                "Go on with the setup meanwhile. A demo takes 100 to 300 MB; you can delete analyzed ones under Preferences → Steam.",
            ),
            (
                "view-list-symbolic",
                "Only Premier matches are shown",
                "Competitive and Wingman matches are saved, but left out of your stats. FACEIT matches can't be fetched.",
            ),
        ],
    );
    page.add(&know);
    page
}

/// What the AI features are, over the models to download.
fn ai_intro() -> [adw::PreferencesGroup; 2] {
    let what = info_group(
        "What it does",
        Some(
            "Your stats need no AI. With a model, the app also puts them into words. The app counts \
             the facts; the model picks what matters and explains it. It writes only when you ask it to.",
        ),
        &[
            ("view-list-symbolic", "Match review", "On a match's page: what to work on, with the rounds it showed in, and rounds to rewatch."),
            ("media-playback-start-symbolic", "Explain a round", "In a match's replay: what decided the round, and what you could have done."),
            ("x-office-document-symbolic", "Report", "What repeats over your last matches. Track a priority as a goal, and the app checks whether it gets better."),
            ("dialog-question-symbolic", "Ask", "Answers questions about your matches, such as “Why do I lose my T sides?”"),
            ("mark-location-symbolic", "Map briefing", "On the Maps page: a short plan for both sides, before you queue."),
            ("avatar-default-symbolic", "Profile", "Tell it your role and your spots on each map: reviews and reports take them into account."),
        ],
    );
    let trust = info_group(
        "How far to trust it",
        None,
        &[(
            "dialog-information-symbolic",
            "Check it against the rounds it names",
            "A small model can misread its facts. Numbers in a review that aren't in the facts are flagged below it.",
        )],
    );
    [what, trust]
}

fn tour_page(sync: &SyncRow) -> adw::PreferencesPage {
    let page = adw::PreferencesPage::new();
    let state = ui::group("Your matches", None);
    state.add(&sync.row);
    page.add(&state);
    let places = info_group(
        "In the sidebar",
        None,
        &[
            ("go-home-symbolic", "Overview", "Your last matches at a glance, and what to work on first."),
            ("view-list-symbolic", "Matches", "Every match, with its scoreboard, your deaths, replays and the AI review."),
            ("prem-track-aim-symbolic", "Skills", "Impact, aim, utility and economy, next to the other players in your matches."),
            ("x-office-document-symbolic", "Coaching", "The AI report, your questions and your profile."),
            (SYNC_ICON, "Sync", "The button at the top, or Ctrl+S: fetches the matches you played since."),
            ("emblem-system-symbolic", "Preferences", "Everything you set up here, to change later."),
        ],
    );
    page.add(&places);
    page
}

/// A group of [`info_row`]s: icon, title and subtitle.
fn info_group(title: &str, description: Option<&str>, rows: &[(&str, &str, &str)]) -> adw::PreferencesGroup {
    let group = ui::group(title, description);
    for (icon, title, subtitle) in rows {
        group.add(&info_row(icon, title, subtitle));
    }
    group
}

fn info_row(icon: &str, title: &str, subtitle: &str) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(escape(title).as_str()).subtitle(escape(subtitle).as_str()).build();
    row.add_prefix(&gtk::Image::from_icon_name(icon));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_database_without_matches_is_empty() -> Result<()> {
        let db = std::env::temp_dir().join(format!("prem-track-setup-{}.db", std::process::id()));
        assert!(is_empty(&db)?, "none yet");
        assert!(!db.exists(), "asking doesn't create it");
        drop(Store::open(&db)?);
        assert!(is_empty(&db)?, "created, but nothing saved");
        std::fs::remove_file(db)?;
        Ok(())
    }

    #[test]
    fn the_setup_goes_on_while_the_sync_runs_but_not_without_matches() {
        assert!(!SyncState::NotStarted.goes_on());
        assert!(SyncState::Running("Syncing".into()).goes_on());
        assert_eq!(SyncState::Done("3 new matches".into()).button(), "Next");
        let failed = SyncState::Failed("Couldn't fetch new matches: no network".into());
        assert_eq!((failed.goes_on(), failed.button()), (false, "Try Again"));
        assert!(failed.details().contains("no network"), "it says why");
    }
}
