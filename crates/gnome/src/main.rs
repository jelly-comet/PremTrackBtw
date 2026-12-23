//! PremTrackBtw for GNOME: your match history, skill areas and comparisons in a
//! native libadwaita window. It reads the same database as the `prem-track-btw` command.

// No console window beside the app's own on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod chart;
mod data;
mod layout;
mod masonry;
mod onboarding;
mod pages;
mod preferences;
mod settings;
mod ui;

use std::cell::{Cell, RefCell};
use std::future::Future;
use std::path::PathBuf;
use std::pin::Pin;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use adw::prelude::*;
use anyhow::{Result, anyhow};
use pages::areas::SkillPage;
use cs2_cli::sync::{Step, Synced};
use cs2_fetch::config::Config as SteamConfig;
use cs2_store::Store;
use gtk::{gio, glib};

use crate::data::Summary;
use crate::settings::Settings;
use crate::ui::plural;

const APP_ID: &str = "io.github.PremTrackBtw";
/// The app's own icon in one colour, for rows and buttons.
const APP_ICON_SYMBOLIC: &str = "io.github.PremTrackBtw-symbolic";
/// Up to this window width the sidebar and the page take turns, as in GNOME
/// Settings: the sidebar first, a page after picking it. Above it they are
/// side by side, which leaves the page at least ~480 wide next to the sidebar.
const NARROW: i32 = 720;
/// How often the app checks whether something else, such as `prem-track-btw fetch`,
/// wrote to the database.
const WATCH_EVERY: Duration = Duration::from_secs(1);

type LocalFuture<T> = Pin<Box<dyn Future<Output = T>>>;
type Render = fn(Rc<App>) -> LocalFuture<Result<gtk::Widget>>;

/// A sidebar tab: its name (as the settings save it), title, icon and what
/// renders it.
struct Tab {
    name: &'static str,
    title: &'static str,
    icon: &'static str,
    render: Render,
    /// The sidebar heading it is under, if any.
    group: Option<&'static str>,
}

const SKILLS: &str = "Skills";
const COACHING: &str = "Coaching";

const fn tab(name: &'static str, title: &'static str, icon: &'static str, render: Render) -> Tab {
    Tab { name, title, icon, render, group: None }
}

const fn tab_in(group: &'static str, tab: Tab) -> Tab {
    Tab { group: Some(group), ..tab }
}

const fn area_tab(page: SkillPage, render: Render) -> Tab {
    tab_in(SKILLS, tab(page.tab(), page.title(), page.icon(), render))
}

/// The tabs, in the sidebar's order. Those of a group sit together, under its
/// heading, after the tabs without one.
const TABS: [Tab; 14] = [
    tab("overview", "Overview", "go-home-symbolic", pages::overview::render),
    tab("matches", "Matches", "view-list-symbolic", pages::matches::render),
    tab("maps", "Maps", "mark-location-symbolic", pages::maps::render),
    tab("weapons", "Weapons", "prem-track-weapons-symbolic", pages::weapons::render),
    tab("crosshair", "Crosshair", "prem-track-crosshair-symbolic", pages::crosshair::render),
    tab("gear", "Gear", "input-mouse-symbolic", pages::gear::render),
    area_tab(SkillPage::Impact, |app| pages::areas::render(app, SkillPage::Impact)),
    area_tab(SkillPage::Aim, |app| pages::areas::render(app, SkillPage::Aim)),
    area_tab(SkillPage::Utility, |app| pages::areas::render(app, SkillPage::Utility)),
    tab_in(SKILLS, tab("economy", "Economy", pages::economy::ICON, pages::economy::render)),
    tab_in(SKILLS, tab("compare", "Compare", pages::compare::ICON, pages::compare::render)),
    tab_in(COACHING, tab("report", "Report", "x-office-document-symbolic", pages::coach::render_report)),
    tab_in(COACHING, tab("ask", "Ask", "dialog-question-symbolic", pages::coach::render_ask)),
    tab_in(COACHING, tab("profile", "Profile", "avatar-default-symbolic", pages::profile::render)),
];

/// The heading above tab `i` in the sidebar: its group's, on the group's first tab.
fn heading(i: usize) -> Option<&'static str> {
    let group = |i: usize| TABS.get(i).and_then(|t| t.group);
    let before = i.checked_sub(1).and_then(group);
    group(i).filter(|g| before != Some(*g))
}

fn main() -> glib::ExitCode {
    if let Err(e) = cs2_cli::local::move_old_folders() {
        eprintln!("prem-track-gui: {e:#}");
    }
    gio::resources_register_include!("prem-track.gresource").expect("bundled resources");
    let app = adw::Application::builder().application_id(APP_ID).build();
    // The window's state lives as long as the application; closures hold weak references to it.
    let state: RefCell<Option<Rc<App>>> = RefCell::new(None);
    app.connect_activate(move |app| {
        if let Some(window) = app.active_window() {
            window.present();
            return;
        }
        match App::new(app) {
            Ok(a) => {
                a.window.present();
                state.replace(Some(a));
            }
            Err(e) => eprintln!("prem-track-gui: {e:#}"),
        }
    });
    app.set_accels_for_action("win.sync", &["<Control>s"]);
    app.set_accels_for_action("app.preferences", &["<Control>comma"]);
    app.set_accels_for_action("window.close", &["<Control>w"]);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
    let quit = gio::ActionEntry::builder("quit").activate(|app: &adw::Application, _, _| app.quit()).build();
    app.add_action_entries([quit]);
    app.run()
}

/// Called in turn when something changed; one that returns false is dropped.
#[derive(Default)]
struct Handlers(RefCell<Vec<Box<dyn Fn() -> bool>>>);

impl Handlers {
    fn add(&self, handler: impl Fn() -> bool + 'static) {
        self.0.borrow_mut().push(Box::new(handler));
    }

    fn call(&self) {
        // Taken out while they run: a handler may add another.
        let mut handlers = self.0.take();
        handlers.retain(|handler| handler());
        handlers.append(&mut self.0.borrow_mut());
        self.0.replace(handlers);
    }
}

/// How a sync ended.
pub struct SyncEnd {
    /// Whether it got what there was from Steam (see [`Synced::fetched`]).
    pub fetched: bool,
    /// What it did, a line each (see [`sync_report`]).
    pub lines: Vec<String>,
}

/// What a sync goes by: `fetch.toml`, and your SteamID64.
type SyncSettings = (SteamConfig, Option<u64>);

/// The settings a sync started now would have; `None` if they can't be read.
fn sync_settings() -> Option<SyncSettings> {
    let config = SteamConfig::read(&cs2_cli::local::fetch_paths().ok()?.config).ok()?;
    Some((config, cs2_cli::local::my_steamid()))
}

/// One tab of the main window, rendered when first shown after a change.
struct Page {
    name: &'static str,
    bin: adw::Bin,
    render: Render,
    dirty: Cell<bool>,
    generation: Cell<u64>,
}

pub struct App {
    pub db: PathBuf,
    pub settings: RefCell<Settings>,
    window: adw::ApplicationWindow,
    nav: adw::NavigationView,
    toasts: adw::ToastOverlay,
    stack: adw::ViewStack,
    sync_button: gtk::Button,
    /// The sidebar's title, whose subtitle shows a sync's progress.
    sidebar_title: adw::WindowTitle,
    /// Over the page: shows a sync's progress while the sidebar is out of sight.
    sync_banner: adw::Banner,
    split: adw::NavigationSplitView,
    /// How far a sync is, while one runs.
    sync_step: Cell<Option<Step>>,
    /// How the last sync since the app was opened ended.
    sync_end: RefCell<Option<SyncEnd>>,
    /// The Steam settings the last sync started with, and whose matches it
    /// fetches.
    sync_settings: RefCell<Option<SyncSettings>>,
    /// The running sync has settings that were changed since: another one
    /// follows it (see [`App::sync_settings_changed`]).
    sync_again: Cell<bool>,
    /// The setup is open: it says itself how a sync ended.
    setup_open: Cell<bool>,
    /// Called when a sync starts, gets further or ends.
    sync_changed: Handlers,
    /// The app itself wrote something the pages already show (see [`App::wrote`]).
    own_write: Cell<bool>,
    /// Your SteamID64, looked up again on every reload. Everything is read by
    /// it, never by name: a Steam name can change at any time.
    player: Cell<Option<u64>>,
    pages: Vec<Page>,
    summary: RefCell<Option<Rc<Summary>>>,
    /// The skills report and the number of matches it is for, read once per reload.
    skills: RefCell<Option<(usize, Rc<cs2_cli::skills::Report>)>>,
    /// The other players in your matches, read once per reload.
    reference: RefCell<Option<Rc<data::Group>>>,
    /// Opening duels and clutches in each match of the summary they were
    /// read for, read once per reload.
    duels: RefCell<Option<(Rc<Summary>, Rc<Vec<cs2_analysis::duels::Duels>>)>>,
    /// Counts reloads: a read that began before the latest one isn't kept.
    reloads: Cell<u64>,
    /// Model downloads running, by model name: they outlive the preferences.
    downloads: RefCell<std::collections::HashMap<&'static str, Arc<preferences::Download>>>,
    /// How many model files are in use (a review or suggestions being
    /// written, or a test; see [`App::use_model`]): the models stay where
    /// they are.
    models_in_use: Cell<usize>,
    /// The models are being moved to another folder: no model is run until
    /// they are there.
    moving_models: Cell<bool>,
    /// The graphics card, once the preferences have looked it up.
    gpu: std::cell::OnceCell<Option<cs2_cli::local::Gpu>>,
    /// Called when the installed models or the AI settings may have changed.
    models_changed: Handlers,
}

impl App {
    fn new(application: &adw::Application) -> Result<Rc<Self>> {
        let db = match std::env::var_os("PREMTRACK_DB") {
            Some(p) => PathBuf::from(p),
            None => cs2_cli::local::default_db_path()?,
        };
        // Asked before anything opens it, which creates it.
        let new_db = !db.exists();
        let mut settings = Settings::load();
        adw::StyleManager::default().set_color_scheme(adw::ColorScheme::ForceDark);
        let carried_over = settings.player.take().and_then(|picked| {
            // Saved without it: this happens once.
            settings.save();
            carry_over_player(picked)
        });

        let stack = adw::ViewStack::builder().vexpand(true).build();
        let pages = TABS
            .iter()
            .map(|&Tab { name, render, .. }| {
                let bin = adw::Bin::new();
                stack.add_named(&bin, Some(name));
                Page { name, bin, render, dirty: Cell::new(true), generation: Cell::new(0) }
            })
            .collect();

        // The tabs in a sidebar, as GNOME Settings has them.
        let sidebar_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Single).build();
        sidebar_list.add_css_class("navigation-sidebar");
        for t in &TABS {
            sidebar_list.append(&sidebar_row(t.title, t.icon, 16));
        }
        sidebar_list.set_header_func(|row, _| {
            let header = heading(row.index() as usize).map(|title| {
                let l = ui::styled(title, &["caption-heading", "dim-label"]);
                l.set_margin_start(12);
                l.set_margin_top(12);
                l.set_margin_bottom(4);
                l
            });
            row.set_header(header.as_ref());
        });
        let sidebar_title = adw::WindowTitle::new("PremTrackBtw", "");
        let sidebar_header = adw::HeaderBar::builder().title_widget(&sidebar_title).build();
        let sync_button = gtk::Button::builder()
            .icon_name(SYNC_ICON)
            .action_name("win.sync")
            .tooltip_text(SYNC_TOOLTIP)
            .build();
        sidebar_header.pack_start(&sync_button);

        // Preferences and About at the bottom of the sidebar, as rows like the tabs.
        let extras_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        extras_list.add_css_class("navigation-sidebar");
        // The app's own icon is drawn a little larger: at 16px its crosshair
        // is hard to make out.
        for (title, icon, size, action) in [
            ("Preferences", "emblem-system-symbolic", 16, "app.preferences"),
            ("About", APP_ICON_SYMBOLIC, 20, "win.about"),
        ] {
            let row = sidebar_row(title, icon, size);
            row.set_action_name(Some(action));
            extras_list.append(&row);
        }
        let extras = ui::vbox(0);
        extras.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        extras.append(&extras_list);

        let sidebar_toolbar = adw::ToolbarView::new();
        sidebar_toolbar.add_top_bar(&sidebar_header);
        sidebar_toolbar.add_bottom_bar(&extras);
        sidebar_toolbar.set_content(Some(
            &gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .child(&sidebar_list)
                .build(),
        ));
        let sidebar_page = adw::NavigationPage::builder().title("PremTrackBtw").tag("sidebar").child(&sidebar_toolbar).build();

        // Shows the title of the page it is on, the tab's.
        let header = adw::HeaderBar::new();
        let sync_banner = adw::Banner::new("");

        let toolbar = adw::ToolbarView::new();
        toolbar.add_top_bar(&header);
        toolbar.add_top_bar(&sync_banner);
        toolbar.set_content(Some(&stack));
        let content_page = adw::NavigationPage::builder().title("PremTrackBtw").tag("content").child(&toolbar).build();
        let split = adw::NavigationSplitView::builder()
            .sidebar(&sidebar_page)
            .content(&content_page)
            .min_sidebar_width(200.0)
            .max_sidebar_width(260.0)
            .show_content(true)
            .build();
        let main_page = adw::NavigationPage::builder().title("PremTrackBtw").tag("main").child(&split).build();
        let nav = adw::NavigationView::new();
        nav.add(&main_page);
        let toasts = adw::ToastOverlay::new();
        toasts.set_child(Some(&nav));

        let window = adw::ApplicationWindow::builder()
            .application(application)
            .title("PremTrackBtw")
            .default_width(settings.width.max(360))
            .default_height(settings.height.max(400))
            .width_request(360)
            .height_request(400)
            .content(&toasts)
            .build();
        let narrow = adw::Breakpoint::new(
            adw::BreakpointCondition::parse(&format!("max-width: {NARROW}sp")).expect("valid condition"),
        );
        narrow.add_setter(&split, "collapsed", Some(&true.to_value()));
        window.add_breakpoint(narrow);

        let app = Rc::new(App {
            db,
            settings: RefCell::new(settings),
            window,
            nav,
            toasts,
            stack,
            player: Cell::new(cs2_cli::local::my_steamid()),
            pages,
            summary: RefCell::new(None),
            skills: RefCell::new(None),
            reference: RefCell::new(None),
            duels: RefCell::new(None),
            reloads: Cell::new(0),
            sync_button,
            sidebar_title,
            sync_banner,
            split,
            sync_step: Cell::new(None),
            sync_end: RefCell::default(),
            sync_settings: RefCell::default(),
            sync_again: Cell::new(false),
            sync_changed: Handlers::default(),
            setup_open: Cell::new(false),
            own_write: Cell::new(false),
            downloads: RefCell::default(),
            models_in_use: Cell::new(0),
            moving_models: Cell::new(false),
            gpu: Default::default(),
            models_changed: Handlers::default(),
        });

        // The sidebar and the page title follow the stack, however it changed.
        let show_tab = glib::clone!(
            #[weak]
            sidebar_list,
            #[weak]
            content_page,
            move |stack: &adw::ViewStack| {
                let name = stack.visible_child_name();
                let Some(i) = TABS.iter().position(|t| Some(t.name) == name.as_deref()) else { return };
                content_page.set_title(TABS[i].title);
                sidebar_list.select_row(sidebar_list.row_at_index(i as i32).as_ref());
            }
        );
        let tab = app.settings.borrow().tab.clone();
        if app.pages.iter().any(|p| p.name == tab) {
            app.stack.set_visible_child_name(&tab);
        }
        show_tab(&app.stack);
        let weak = Rc::downgrade(&app);
        app.stack.connect_visible_child_name_notify(move |stack| {
            show_tab(stack);
            if let (Some(app), Some(name)) = (weak.upgrade(), stack.visible_child_name()) {
                app.settings.borrow_mut().tab = name.to_string();
                app.render_visible();
            }
        });
        // Activated, not selected: a narrow window shows the page even when
        // its row was already selected.
        sidebar_list.connect_row_activated(glib::clone!(
            #[weak(rename_to = stack)]
            app.stack,
            #[weak(rename_to = split)]
            app.split,
            move |_, row| {
                if let Some(t) = TABS.get(row.index() as usize) {
                    stack.set_visible_child_name(t.name);
                }
                split.set_show_content(true);
            }
        ));

        // Progress moves between the sidebar and the banner over the page with it.
        let weak = Rc::downgrade(&app);
        app.split.connect_collapsed_notify(move |_| {
            if let Some(app) = weak.upgrade() {
                app.show_sync_step();
            }
        });

        app.add_actions();
        let weak = Rc::downgrade(&app);
        app.window.connect_close_request(move |w| {
            if let Some(app) = weak.upgrade() {
                let mut s = app.settings.borrow_mut();
                (s.width, s.height) = w.default_size();
                s.save();
            }
            glib::Propagation::Proceed
        });

        app.render_visible();
        app.watch_database();
        onboarding::offer(&app, new_db);
        if let Some(note) = carried_over {
            app.toast(&note);
        }
        // Once: FACEIT matches are gone from the history, their demos aren't.
        if !app.settings.borrow().told_about_faceit_demos
            && let Some(dir) = cs2_cli::local::leftover_faceit_demos()
        {
            app.toast(&format!("FACEIT demos are no longer used: you can delete {}", dir.display()));
            let mut settings = app.settings.borrow_mut();
            settings.told_about_faceit_demos = true;
            settings.save();
        }
        Ok(app)
    }

    fn add_actions(self: &Rc<Self>) {
        let about = gio::ActionEntry::builder("about")
            .activate(|window: &adw::ApplicationWindow, _, _| {
                adw::AboutDialog::builder()
                    .application_name("PremTrackBtw")
                    .application_icon(APP_ID)
                    .version(env!("CARGO_PKG_VERSION"))
                    .comments("Your CS2 matches, skills and trends, from your own demos.")
                    .license_type(gtk::License::MitX11)
                    .build()
                    .present(Some(window));
            })
            .build();
        let weak = Rc::downgrade(self);
        let open_match = gio::ActionEntry::builder("open-match")
            .parameter_type(Some(&i64::static_variant_type()))
            .activate(move |_: &adw::ApplicationWindow, _, id| {
                if let (Some(app), Some(id)) = (weak.upgrade(), id.and_then(|v| v.get::<i64>())) {
                    app.open_match(id);
                }
            })
            .build();
        let weak = Rc::downgrade(self);
        let sync = gio::ActionEntry::builder("sync")
            .activate(move |_: &adw::ApplicationWindow, _, _| {
                if let Some(app) = weak.upgrade() {
                    app.sync();
                }
            })
            .build();
        let weak = Rc::downgrade(self);
        let setup = gio::ActionEntry::builder("setup")
            .activate(move |_: &adw::ApplicationWindow, _, _| {
                if let Some(app) = weak.upgrade() {
                    onboarding::open(&app);
                }
            })
            .build();
        self.window.add_action_entries([about, open_match, sync, setup]);

        // On the application, as GNOME apps have it: `app.preferences`, and
        // `app.preferences-page` with "steam" or "ai" for one page.
        let weak = Rc::downgrade(self);
        let preferences = gio::ActionEntry::builder("preferences")
            .activate(move |_: &adw::Application, _, _| {
                if let Some(app) = weak.upgrade() {
                    preferences::open(&app, None);
                }
            })
            .build();
        let weak = Rc::downgrade(self);
        let preferences_page = gio::ActionEntry::builder("preferences-page")
            .parameter_type(Some(&String::static_variant_type()))
            .activate(move |_: &adw::Application, _, page| {
                if let (Some(app), Some(page)) = (weak.upgrade(), page.and_then(|p| p.get::<String>())) {
                    preferences::open(&app, Some(&page));
                }
            })
            .build();
        if let Some(application) = self.window.application().and_downcast::<adw::Application>() {
            application.add_action_entries([preferences, preferences_page]);
        }
    }

    /// Show how far a sync is: under the sidebar's title, and while the
    /// sidebar is out of sight, in a banner over the page too: a tab's while
    /// the sidebar is collapsed, a match page's always.
    fn show_sync_step(&self) {
        let step = self.sync_step.get();
        self.sidebar_title.set_subtitle(&step.map(sync_step).unwrap_or_default());
        let tooltip = step.map_or_else(|| SYNC_TOOLTIP.to_string(), sync_tooltip);
        self.sync_button.set_tooltip_text(Some(&tooltip));
        if step.is_some() {
            self.sync_banner.set_title(&tooltip);
        }
        self.sync_banner.set_revealed(step.is_some() && self.split.is_collapsed());
        self.sync_changed.call();
    }

    /// A banner for a match page, which covers the sidebar: it shows a
    /// sync's progress whatever the window's width.
    pub fn sync_banner(self: &Rc<Self>) -> adw::Banner {
        let banner = adw::Banner::new("");
        let (weak, shown) = (Rc::downgrade(self), banner.downgrade());
        let show = move || {
            let (Some(app), Some(banner)) = (weak.upgrade(), shown.upgrade()) else { return false };
            let step = app.sync_step.get();
            if let Some(step) = step {
                banner.set_title(&sync_tooltip(step));
            }
            banner.set_revealed(step.is_some());
            true
        };
        show();
        self.on_sync_changed(show);
        banner
    }

    /// Whether a sync is running.
    pub fn syncing(&self) -> bool {
        self.sync_step.get().is_some()
    }

    /// The setup's settings were accepted by Steam: how an earlier sync ended
    /// may not be true for them, so it is forgotten. A sync that is running
    /// with other settings is followed by one with these.
    pub fn sync_settings_changed(&self) {
        self.sync_end.replace(None);
        self.sync_again.set(self.syncing() && *self.sync_settings.borrow() != sync_settings());
    }

    /// Download new matches from Steam, showing how far it is (see
    /// [`Self::show_sync_step`]) and a spinner on the Sync button, then
    /// reload if anything changed.
    pub fn sync(self: &Rc<Self>) {
        if self.syncing() {
            return;
        }
        self.sync_button.set_child(Some(&adw::Spinner::new()));
        self.sync_step.set(Some(Step::Steam));
        self.sync_end.replace(None);
        self.sync_settings.replace(sync_settings());
        self.show_sync_step();

        // The worker reports its step; the window shows it.
        let step = Arc::new(Mutex::new(Step::Steam));
        let done = Arc::new(AtomicBool::new(false));
        let (shown, finished, weak) = (step.clone(), done.clone(), Rc::downgrade(self));
        glib::timeout_add_local(Duration::from_millis(150), move || {
            let Some(app) = weak.upgrade().filter(|_| !finished.load(Ordering::Relaxed)) else {
                return glib::ControlFlow::Break;
            };
            if let Ok(step) = shown.lock()
                && app.sync_step.get() != Some(*step)
            {
                app.sync_step.set(Some(*step));
                app.show_sync_step();
            }
            glib::ControlFlow::Continue
        });

        let db = self.db.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let result = background(move || {
                let maps = match std::env::var_os("PREMTRACK_MAPS") {
                    Some(dir) => PathBuf::from(dir),
                    None => cs2_cli::maps::default_dir()?,
                };
                cs2_cli::sync::run(&db, &maps, |s| {
                    if let Ok(mut step) = step.lock() {
                        *step = s;
                    }
                })
            })
            .await;
            done.store(true, Ordering::Relaxed);
            let Some(app) = weak.upgrade() else { return };
            app.sync_button.set_icon_name(SYNC_ICON);
            app.sync_step.set(None);
            let (end, changed) = match result {
                Ok(synced) => (
                    SyncEnd { fetched: synced.fetched(), lines: sync_report(&synced) },
                    synced.added + synced.updated > 0 || !synced.maps.is_empty(),
                ),
                Err(e) => (SyncEnd { fetched: false, lines: vec![format!("Couldn't sync: {e:#}")] }, false),
            };
            if app.sync_again.take() {
                // How this one ended says nothing about the settings now.
                if changed {
                    app.reload();
                }
                app.sync();
                return;
            }
            if !app.setup_open.get() {
                for line in &end.lines {
                    app.toast(line);
                }
            }
            app.sync_end.replace(Some(end));
            app.show_sync_step();
            if changed {
                app.reload();
            }
        });
    }

    /// Reload whenever something else writes to the database: `prem-track-btw fetch`,
    /// `prem-track-btw import`, another window. A batch of writes reloads once, when it
    /// has been quiet for a check. A sync reloads by itself, so its writes
    /// are left out.
    fn watch_database(self: &Rc<Self>) {
        let weak = Rc::downgrade(self);
        let db = self.db.clone();
        glib::spawn_future_local(async move {
            // One connection for as long as the window is open: the version only
            // tells it apart from other connections. It goes back and forth to
            // a worker thread, so a busy database never holds up the window.
            let mut store: Option<Store> = None;
            let (mut seen, mut changed) = (None, false);
            loop {
                glib::timeout_future(WATCH_EVERY).await;
                let db = db.clone();
                let checked = background(move || {
                    let store = match store {
                        Some(s) => s,
                        None => Store::open(&db)?,
                    };
                    let version = store.data_version();
                    Ok((store, version))
                })
                .await;
                let Some(app) = weak.upgrade() else { return };
                let version = match checked {
                    Ok((s, Ok(version))) => {
                        store = Some(s);
                        version
                    }
                    // Try again with a new connection next time.
                    _ => {
                        store = None;
                        continue;
                    }
                };
                let own_write = app.own_write.take();
                if app.syncing() {
                    // Start counting again once the sync is done.
                    (seen, changed) = (None, false);
                    continue;
                }
                if own_write {
                    // Its own write is no change to show. One from outside
                    // that was seen before it still is: `changed` stays, and
                    // the next round reloads for it.
                    seen = None;
                    continue;
                }
                if seen.is_some_and(|s| s != version) {
                    changed = true;
                } else if changed {
                    changed = false;
                    app.reload();
                }
                seen = Some(version);
            }
        });
    }

    /// The app wrote something to the database that no other page shows, a
    /// coach's text or a goal: that is no reason to build every tab again.
    pub fn wrote(&self) {
        self.own_write.set(true);
    }

    /// Write to the database something that no other page shows (see
    /// [`App::wrote`]), or say why it failed; then call `done`, either way.
    pub fn write(
        self: &Rc<Self>,
        steamid: u64,
        write: impl FnOnce(&std::path::Path, u64) -> Result<()> + Send + 'static,
        done: impl FnOnce(&Rc<App>) + 'static,
    ) {
        let (db, weak) = (self.db.clone(), Rc::downgrade(self));
        glib::spawn_future_local(async move {
            let written = background(move || write(&db, steamid)).await;
            let Some(app) = weak.upgrade() else { return };
            match written {
                Ok(()) => app.wrote(),
                Err(e) => app.toast(&format!("{e:#}")),
            }
            done(&app);
        });
    }

    /// Reload if your account is another one now, after a change to the Steam
    /// settings or login: the pages show that one's matches.
    pub fn follow_account(self: &Rc<Self>) {
        if cs2_cli::local::my_steamid() != self.player.get() {
            self.reload();
        }
    }

    /// Forget everything read from the database and render the visible tab again.
    pub fn reload(self: &Rc<Self>) {
        self.reloads.set(self.reloads.get() + 1);
        self.summary.replace(None);
        self.skills.replace(None);
        self.reference.replace(None);
        self.duels.replace(None);
        let player = cs2_cli::local::my_steamid();
        if self.player.replace(player) != player {
            // A match page open for the account before: it would go on
            // showing that one as you.
            self.nav.pop_to_tag("main");
        }
        self.invalidate();
    }

    /// Mark every tab for rendering again; the visible one renders now.
    pub fn invalidate(self: &Rc<Self>) {
        for p in &self.pages {
            p.dirty.set(true);
        }
        self.render_visible();
    }

    /// Render one tab again, now if visible, else when next shown.
    pub fn refresh(self: &Rc<Self>, name: &str) {
        if let Some(p) = self.pages.iter().find(|p| p.name == name) {
            p.dirty.set(true);
        }
        self.render_visible();
    }

    fn render_visible(self: &Rc<Self>) {
        let visible = self.stack.visible_child_name();
        let Some(page) = self.pages.iter().find(|p| Some(p.name) == visible.as_deref()) else { return };
        if !page.dirty.replace(false) {
            return;
        }
        let generation = page.generation.get() + 1;
        page.generation.set(generation);
        let name = page.name;
        // Keep the old content up for a moment, so quick reloads don't flash.
        let pending = Rc::new(Cell::new(true));
        let bin = page.bin.clone();
        if bin.child().is_none() {
            bin.set_child(Some(&ui::spinner_page()));
        } else {
            let pending = pending.clone();
            let bin = bin.clone();
            let weak = Rc::downgrade(self);
            glib::timeout_add_local_once(Duration::from_millis(250), move || {
                // Only for the render the page is waiting for: a newer one may
                // already have shown its result, which must stay.
                let current = weak
                    .upgrade()
                    .and_then(|app| app.pages.iter().find(|p| p.name == name).map(|p| p.generation.get()));
                if pending.get() && current == Some(generation) {
                    bin.set_child(Some(&ui::spinner_page()));
                }
            });
        }
        let future = (page.render)(self.clone());
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let widget = future.await.unwrap_or_else(|e| ui::error_page(&e));
            pending.set(false);
            let Some(app) = weak.upgrade() else { return };
            let current = app.pages.iter().find(|p| p.name == name).map(|p| p.generation.get());
            if current == Some(generation) {
                bin.set_child(Some(&widget));
            }
        });
    }

    pub fn show_tab(&self, name: &str) {
        self.stack.set_visible_child_name(name);
    }

    pub fn toast(&self, text: &str) {
        self.toasts.add_toast(adw::Toast::new(text));
    }

    /// Your SteamID64, or an error page saying where to enter it.
    pub fn require_player(&self) -> Result<u64> {
        self.player.get().ok_or_else(|| {
            anyhow!("Couldn't tell which Steam account is yours. Log in, or enter your SteamID64, under Preferences → Steam.")
        })
    }

    /// Your matches, read once per reload.
    pub async fn summary(&self) -> Result<Rc<Summary>> {
        let steamid = self.require_player()?;
        if let Some(s) = self.summary.borrow().as_ref() {
            return Ok(s.clone());
        }
        let (db, reloads) = (self.db.clone(), self.reloads.get());
        let s = Rc::new(background(move || data::summary(&db, steamid)).await?);
        // Read before a reload: shown this once, not kept.
        if self.reloads.get() == reloads {
            self.summary.replace(Some(s.clone()));
        }
        Ok(s)
    }

    /// Your last `last` matches ranked against the group,
    /// read once per reload.
    pub async fn skills(&self, last: usize) -> Result<Rc<cs2_cli::skills::Report>> {
        let steamid = self.require_player()?;
        if let Some((of, r)) = self.skills.borrow().as_ref()
            && *of == last
        {
            return Ok(r.clone());
        }
        let (db, reloads) = (self.db.clone(), self.reloads.get());
        let r = Rc::new(background(move || data::skills(&db, steamid, last)).await?);
        if self.reloads.get() == reloads {
            self.skills.replace(Some((last, r.clone())));
        }
        Ok(r)
    }

    /// The other players in your matches, read once per reload.
    pub async fn reference(&self) -> Result<Rc<data::Group>> {
        let steamid = self.require_player()?;
        if let Some(g) = self.reference.borrow().as_ref() {
            return Ok(g.clone());
        }
        let (db, reloads) = (self.db.clone(), self.reloads.get());
        let g = Rc::new(background(move || data::reference(&db, steamid)).await?);
        if self.reloads.get() == reloads {
            self.reference.replace(Some(g.clone()));
        }
        Ok(g)
    }

    /// Opening duels and clutches in each of `summary`'s matches, in their
    /// order, read once per reload.
    pub async fn duels(&self, summary: &Rc<Summary>) -> Result<Rc<Vec<cs2_analysis::duels::Duels>>> {
        if let Some((s, d)) = self.duels.borrow().as_ref()
            && Rc::ptr_eq(s, summary)
        {
            return Ok(d.clone());
        }
        let (db, reloads, steamid) = (self.db.clone(), self.reloads.get(), summary.steamid);
        let ids = summary.matches.iter().map(|r| r.m.match_id).collect();
        let d = Rc::new(background(move || data::duels(&db, steamid, ids)).await?);
        if self.reloads.get() == reloads {
            self.duels.replace(Some((summary.clone(), d.clone())));
        }
        Ok(d)
    }

    /// Call `handler` whenever the installed models or the AI settings may
    /// have changed, for as long as it returns true.
    pub fn on_models_changed(&self, handler: impl Fn() -> bool + 'static) {
        self.models_changed.add(handler);
    }

    pub fn models_changed(&self) {
        self.models_changed.call();
    }

    /// Call `handler` whenever a sync starts, gets further or ends, for as
    /// long as it returns true.
    pub fn on_sync_changed(&self, handler: impl Fn() -> bool + 'static) {
        self.sync_changed.add(handler);
    }

    /// Mark a model file as in use until the guard is dropped, so the models
    /// aren't moved meanwhile; an error while they are being moved.
    pub fn use_model(self: &Rc<Self>) -> Result<ModelInUse> {
        if self.moving_models.get() {
            return Err(anyhow!("the models are being moved to another folder: try again once they are there"));
        }
        self.models_in_use.set(self.models_in_use.get() + 1);
        Ok(ModelInUse(Rc::downgrade(self)))
    }

    /// Show one match, with every player's numbers.
    pub fn open_match(self: &Rc<Self>, id: i64) {
        let page = pages::match_detail::page(self.clone(), id);
        self.nav.push(&page);
    }
}

/// A model file in use, from [`App::use_model`].
pub struct ModelInUse(std::rc::Weak<App>);

impl Drop for ModelInUse {
    fn drop(&mut self) {
        if let Some(app) = self.0.upgrade() {
            app.models_in_use.set(app.models_in_use.get().saturating_sub(1));
        }
    }
}

/// A row of the sidebar: an icon and a title.
/// A sidebar row with an icon of `size` pixels. Every icon sits centred in a
/// slot as wide as the largest, so icons and labels line up whatever the size.
fn sidebar_row(title: &str, icon: &str, size: i32) -> gtk::ListBoxRow {
    const ICON_SLOT: i32 = 20;
    let content = ui::hbox(8);
    content.append(&gtk::Image::builder().icon_name(icon).pixel_size(size).width_request(ICON_SLOT).build());
    content.append(&gtk::Label::builder().label(title).xalign(0.0).build());
    gtk::ListBoxRow::builder().child(&content).build()
}

const SYNC_ICON: &str = "view-refresh-symbolic";
const SYNC_TOOLTIP: &str = "Sync: new matches from Steam (Ctrl+S)";

/// An earlier version showed the player picked in the app, `picked`. Now the
/// app shows your own account: when nothing else says which that is, it is
/// the one picked, written to `fetch.toml` like the SteamID64 under
/// Preferences → Steam. Returns what there is to say about it, if anything.
fn carry_over_player(picked: u64) -> Option<String> {
    use cs2_cli::local;
    match local::my_steamid() {
        Some(mine) if mine == picked => None,
        Some(_) => Some(
            "The app now shows your own Steam account: for another one, enter its SteamID64 under Preferences → Steam"
                .into(),
        ),
        None if local::is_steamid64(&picked.to_string()) => local::set_my_steamid(picked)
            .err()
            .map(|e| format!("Couldn't keep the account picked before: {e:#}. Enter its SteamID64 under Preferences → Steam")),
        None => None,
    }
}

/// A sync's step, under the sidebar's title: short, because the sidebar is
/// narrow.
fn sync_step(step: Step) -> String {
    match step {
        Step::Steam => "Checking Steam…".into(),
        Step::Demos { done, total } => format!("Demos: {done} of {total}…"),
        Step::Maps { done, total } => format!("Maps: {done} of {total}…"),
        Step::Analyzing { done, total } => format!("Analyzing {done} of {total}…"),
        Step::Updating { done, total } => format!("Updating {done} of {total}…"),
    }
}

/// The same in full, for the button's tooltip.
fn sync_tooltip(step: Step) -> String {
    match step {
        Step::Steam => "Syncing: checking Steam for new matches".into(),
        Step::Demos { done, total } => format!("Syncing: downloading demos, {done} of {total} done"),
        Step::Maps { done, total } => format!("Syncing: downloading new map data, {done} of {total} done"),
        Step::Analyzing { done, total } => format!("Syncing: analyzing new matches, {done} of {total} done"),
        Step::Updating { done, total } => {
            format!("Syncing: analyzing saved matches again after an update, {done} of {total} done")
        }
    }
}

/// What a sync did, a toast per line.
fn sync_report(synced: &Synced) -> Vec<String> {
    let mut lines = Vec::new();
    // Why nothing was fetched, if so: the rest of the sync still ran.
    if synced.cs2_running {
        lines.push("Close CS2 to fetch new matches: fetching logs your account in and could drop you from a match".to_string());
        if synced.waiting > 0 {
            lines.push(format!(
                "{} updated once CS2 is closed: sync again then",
                match synced.waiting {
                    1 => "1 saved match is".to_string(),
                    n => format!("{n} saved matches are"),
                }
            ));
        }
    } else if let Some(error) = &synced.fetch_error {
        lines.push(format!("Couldn't fetch new matches: {error}"));
    }
    if let Some(error) = &synced.recent_error {
        lines.push(format!("Couldn't fetch your recent matches: {error}"));
    }
    let mut done = Vec::new();
    if synced.added > 0 {
        let mut added = plural(synced.added, "new match", "new matches");
        // The app shows Premier matches only: say so, or they seem lost.
        if synced.added_other_modes > 0 {
            added.push_str(&format!(" ({} not Premier, not shown)", synced.added_other_modes));
        }
        done.push(added);
    }
    if synced.updated > 0 {
        done.push(format!("{} updated", plural(synced.updated, "saved match", "saved matches")));
    }
    if !done.is_empty() {
        lines.push(done.join(" · "));
    } else if lines.is_empty() && synced.failed.is_empty() {
        lines.push("No new matches".to_string());
    }
    match synced.maps.as_slice() {
        [] => {}
        maps @ ([_] | [_, _] | [_, _, _]) => {
            let names: Vec<String> = maps.iter().map(|m| ui::map_name(m)).collect();
            lines.push(format!("New map data for {}", names.join(", ")));
        }
        maps => lines.push(format!("New map data for {} maps", maps.len())),
    }
    if let Some(error) = &synced.maps_error {
        lines.push(format!("Couldn't check for new map data: {error}"));
    }
    if !synced.failed.is_empty() {
        lines.push(format!(
            "{} couldn't be fetched or analyzed; run `prem-track-btw fetch` for details",
            plural(synced.failed.len(), "match", "matches")
        ));
    }
    lines
}

/// Run `f` on a worker thread, so the window stays responsive.
pub async fn background<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    gio::spawn_blocking(f).await.map_err(|_| anyhow!("the database read crashed"))?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_group_has_one_heading() {
        let headings: Vec<_> = (0..TABS.len()).filter_map(|i| Some((heading(i)?, TABS[i].name))).collect();
        assert_eq!(headings, [(SKILLS, "impact"), (COACHING, "report")]);
        let first = TABS.iter().position(|t| t.group.is_some()).unwrap();
        assert!(TABS[first..].iter().all(|t| t.group.is_some()), "a tab without a group would look like one of the group's");
    }

    #[test]
    fn a_sync_says_why_nothing_was_fetched_and_what_it_still_did() {
        let report = |synced: Synced| sync_report(&synced);
        assert_eq!(report(Synced::default()), ["No new matches"]);
        assert_eq!(report(Synced { added: 1, updated: 2, ..Default::default() }), ["1 new match · 2 saved matches updated"]);
        let mixed = Synced { added: 3, added_other_modes: 1, ..Default::default() };
        assert_eq!(report(mixed), ["3 new matches (1 not Premier, not shown)"]);
        let offline = Synced { fetch_error: Some("no network".into()), updated: 1, ..Default::default() };
        assert_eq!(report(offline), ["Couldn't fetch new matches: no network", "1 saved match updated"]);
        let failed = Synced { fetch_error: Some("no network".into()), failed: vec!["a.dem: broken".into()], ..Default::default() };
        assert_eq!(report(failed).len(), 2, "no \"No new matches\" when Steam wasn't asked");
        let failed = Synced { failed: vec!["CSGO-x: no answer".into()], ..Default::default() };
        assert_eq!(report(failed), ["1 match couldn't be fetched or analyzed; run `prem-track-btw fetch` for details"]);
        let unlisted = Synced { recent_error: Some("no answer".into()), added: 1, ..Default::default() };
        assert_eq!(report(unlisted), ["Couldn't fetch your recent matches: no answer", "1 new match"]);
        let maps = |maps: &[&str]| Synced { maps: maps.iter().map(|m| m.to_string()).collect(), ..Default::default() };
        assert_eq!(report(maps(&["de_cache", "de_nuke"])), ["No new matches", "New map data for Cache, Nuke"]);
        assert_eq!(report(maps(&["a", "b", "c", "d"]))[1], "New map data for 4 maps");
        let no_maps = |fetch_error| Synced { maps_error: Some("no network".into()), fetch_error, ..Default::default() };
        assert_eq!(report(no_maps(None)), ["No new matches", "Couldn't check for new map data: no network"]);
        // Whatever kept the matches from being fetched, this is said too.
        assert_eq!(
            report(no_maps(Some("no fetch.toml".into()))),
            ["Couldn't fetch new matches: no fetch.toml", "Couldn't check for new map data: no network"]
        );
        let playing = Synced { cs2_running: true, waiting: 3, ..Default::default() };
        let lines = report(playing);
        assert!(lines[0].starts_with("Close CS2"));
        assert_eq!(lines[1], "3 saved matches are updated once CS2 is closed: sync again then");
    }
}
