//! PremTrackBtw for GNOME: your match history, skill areas and comparisons in a
//! native libadwaita window. It reads the same database as the `prem-track-btw` command.

mod chart;
mod data;
mod layout;
mod masonry;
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
use cs2_store::{KnownPlayer, Store};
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
/// Something read from the database, and what it was read for.
type Cached<K, V> = RefCell<Option<(K, Rc<V>)>>;

/// A sidebar tab: its name (as the settings save it), title, icon and what
/// renders it.
struct Tab {
    name: &'static str,
    title: &'static str,
    icon: &'static str,
    render: Render,
    /// Under the sidebar's Skills heading.
    skill: bool,
}

const fn tab(name: &'static str, title: &'static str, icon: &'static str, render: Render) -> Tab {
    Tab { name, title, icon, render, skill: false }
}

const fn skill_tab(name: &'static str, title: &'static str, icon: &'static str, render: Render) -> Tab {
    Tab { skill: true, ..tab(name, title, icon, render) }
}

const fn area_tab(page: SkillPage, render: Render) -> Tab {
    skill_tab(page.tab(), page.title(), page.icon(), render)
}

/// The tabs, in the sidebar's order. The skill tabs sit together, under a heading.
const TABS: [Tab; 11] = [
    tab("overview", "Overview", "go-home-symbolic", pages::overview::render),
    tab("matches", "Matches", "view-list-symbolic", pages::matches::render),
    tab("maps", "Maps", "mark-location-symbolic", pages::maps::render),
    tab("weapons", "Weapons", "prem-track-weapons-symbolic", pages::weapons::render),
    tab("crosshair", "Crosshair", "prem-track-crosshair-symbolic", pages::crosshair::render),
    area_tab(SkillPage::Impact, |app| pages::areas::render(app, SkillPage::Impact)),
    area_tab(SkillPage::Aim, |app| pages::areas::render(app, SkillPage::Aim)),
    area_tab(SkillPage::Utility, |app| pages::areas::render(app, SkillPage::Utility)),
    skill_tab("economy", "Economy", pages::economy::ICON, pages::economy::render),
    tab("compare", "Compare", "prem-track-compare-symbolic", pages::compare::render),
    tab("coaching", "Coaching", "document-edit-symbolic", pages::coaching::render),
];

/// Whether tab `i` is under the Skills heading.
fn is_skill_tab(i: usize) -> bool {
    TABS.get(i).is_some_and(|t| t.skill)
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
    app.set_accels_for_action("win.pick-player", &["<Control>p"]);
    app.set_accels_for_action("app.preferences", &["<Control>comma"]);
    app.set_accels_for_action("window.close", &["<Control>w"]);
    app.set_accels_for_action("app.quit", &["<Control>q"]);
    let quit = gio::ActionEntry::builder("quit").activate(|app: &adw::Application, _, _| app.quit()).build();
    app.add_action_entries([quit]);
    app.run()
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
    player_button: gtk::MenuButton,
    sync_button: gtk::Button,
    /// The sidebar's title, whose subtitle shows a sync's progress.
    sidebar_title: adw::WindowTitle,
    /// Over the page: shows a sync's progress while the sidebar is out of sight.
    sync_banner: adw::Banner,
    split: adw::NavigationSplitView,
    /// How far a sync is, while one runs.
    sync_step: Cell<Option<Step>>,
    /// The banners over match pages, which cover the sidebar: they show a
    /// sync's progress whatever the window's width.
    match_banners: RefCell<Vec<glib::WeakRef<adw::Banner>>>,
    syncing: Cell<bool>,
    /// The app itself wrote something the pages already show (see [`App::wrote`]).
    own_write: Cell<bool>,
    player_list: gtk::ListBox,
    pages: Vec<Page>,
    summary: Cached<u64, Summary>,
    /// The skills report per player and number of matches, read once per reload.
    skills: Cached<(u64, usize), cs2_cli::skills::Report>,
    /// The trend charts' reference line per player, read once per reload.
    reference: Cached<u64, Option<data::Group>>,
    /// Opening duels and clutches in each match of the summary they were
    /// read for, read once per reload.
    duels: RefCell<Option<(Rc<Summary>, Rc<Vec<cs2_analysis::duels::Duels>>)>>,
    /// Counts reloads: a read that began before the latest one isn't kept.
    reloads: Cell<u64>,
    players: RefCell<Rc<Vec<KnownPlayer>>>,
    /// Model downloads running, by model name: they outlive the preferences.
    downloads: RefCell<std::collections::HashMap<&'static str, Arc<preferences::Download>>>,
    /// How many model files are in use (a review or suggestions being
    /// written; see [`App::use_model`]): the models stay where they are.
    models_in_use: Cell<usize>,
    /// The models are being moved to another folder: no model is run until
    /// they are there.
    moving_models: Cell<bool>,
    /// The graphics card, once the preferences have looked it up.
    gpu: std::cell::OnceCell<Option<cs2_cli::local::Gpu>>,
    /// Called when the installed models or the AI settings may have changed;
    /// one that returns false is dropped.
    models_changed: RefCell<Vec<Box<dyn Fn() -> bool>>>,
}

impl App {
    fn new(application: &adw::Application) -> Result<Rc<Self>> {
        let db = match std::env::var_os("PREMTRACK_DB") {
            Some(p) => PathBuf::from(p),
            None => cs2_cli::local::default_db_path()?,
        };
        let mut settings = Settings::load();
        settings.style.apply();
        if settings.player.is_none() {
            settings.player = cs2_cli::local::local_steamid().and_then(|s| s.parse().ok());
        }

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
        // The skill tabs under a heading, set apart from the tabs after them.
        sidebar_list.set_header_func(|row, _| {
            let i = row.index() as usize;
            let after_skill = i > 0 && is_skill_tab(i - 1);
            let header: Option<gtk::Widget> = if is_skill_tab(i) && !after_skill {
                let l = ui::styled("Skills", &["caption-heading", "dim-label"]);
                l.set_margin_start(12);
                l.set_margin_top(12);
                l.set_margin_bottom(4);
                Some(l.upcast())
            } else if !is_skill_tab(i) && after_skill {
                let s = gtk::Separator::new(gtk::Orientation::Horizontal);
                s.set_margin_top(6);
                s.set_margin_bottom(6);
                Some(s.upcast())
            } else {
                None
            };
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

        let player_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        player_list.add_css_class("navigation-sidebar");
        let search = gtk::SearchEntry::builder().placeholder_text("Search players").build();
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .max_content_height(420)
            .propagate_natural_height(true)
            .child(&player_list)
            .build();
        let popover_box = ui::vbox(6);
        popover_box.append(&search);
        popover_box.append(&scroller);
        popover_box.set_size_request(280, -1);
        let popover = gtk::Popover::builder().child(&popover_box).build();
        // A long player name is cut short rather than pushing the header wider than the window.
        let player_button = gtk::MenuButton::builder()
            .popover(&popover)
            .tooltip_text("Player (Ctrl+P)")
            .can_shrink(true)
            .child(
                &adw::ButtonContent::builder()
                    .icon_name("avatar-default-symbolic")
                    .label("Player")
                    .can_shrink(true)
                    .build(),
            )
            .build();
        header.pack_start(&player_button);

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
            player_button,
            player_list,
            pages,
            summary: RefCell::new(None),
            skills: RefCell::new(None),
            reference: RefCell::new(None),
            duels: RefCell::new(None),
            reloads: Cell::new(0),
            players: RefCell::new(Rc::new(Vec::new())),
            sync_button,
            sidebar_title,
            sync_banner,
            split,
            sync_step: Cell::new(None),
            match_banners: RefCell::default(),
            syncing: Cell::new(false),
            own_write: Cell::new(false),
            downloads: RefCell::default(),
            models_in_use: Cell::new(0),
            moving_models: Cell::new(false),
            gpu: Default::default(),
            models_changed: RefCell::default(),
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

        let weak = Rc::downgrade(&app);
        search.connect_search_changed(move |entry| {
            if let Some(app) = weak.upgrade() {
                let q = entry.text().to_lowercase();
                let players = app.players.borrow().clone();
                let mut i = 0;
                while let Some(row) = app.player_list.row_at_index(i) {
                    row.set_visible(players.get(i as usize).is_some_and(|p| p.name.to_lowercase().contains(&q)));
                    i += 1;
                }
            }
        });
        let weak = Rc::downgrade(&app);
        search.connect_activate(move |_| {
            if let Some(app) = weak.upgrade() {
                let mut i = 0;
                while let Some(row) = app.player_list.row_at_index(i) {
                    if row.is_visible() {
                        row.activate();
                        return;
                    }
                    i += 1;
                }
            }
        });
        popover.connect_show(move |_| {
            search.set_text("");
            search.grab_focus();
        });
        let weak = Rc::downgrade(&app);
        app.player_list.connect_row_activated(move |_, row| {
            if let Some(app) = weak.upgrade() {
                let player = app.players.borrow().get(row.index() as usize).map(|p| p.steamid);
                if let Some(id) = player {
                    app.player_button.popdown();
                    app.set_player(id);
                }
            }
        });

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

        app.load_players();
        app.render_visible();
        app.watch_database();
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
        let weak = Rc::downgrade(self);
        let pick = gio::ActionEntry::builder("pick-player")
            .activate(move |_: &adw::ApplicationWindow, _, _| {
                if let Some(app) = weak.upgrade() {
                    app.player_button.popup();
                }
            })
            .build();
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
        self.window.add_action_entries([pick, about, open_match, sync]);

        // On the application, as GNOME apps have it: `app.preferences`, and
        // `app.preferences-page` with "general", "steam" or "ai" for one page.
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

    pub fn player(&self) -> Option<u64> {
        self.settings.borrow().player
    }

    fn set_player(self: &Rc<Self>, steamid: u64) {
        {
            let mut s = self.settings.borrow_mut();
            s.player = Some(steamid);
            s.save();
        }
        self.nav.pop_to_tag("main");
        self.reload();
    }

    /// Show how far a sync is: under the sidebar's title, and while the
    /// sidebar is out of sight, in a banner over the page too: a tab's while
    /// the sidebar is collapsed, a match page's always.
    fn show_sync_step(&self) {
        let step = self.sync_step.get();
        self.sidebar_title.set_subtitle(&step.map(sync_step).unwrap_or_default());
        let tooltip = step.map_or_else(|| SYNC_TOOLTIP.to_string(), sync_tooltip);
        self.sync_button.set_tooltip_text(Some(&tooltip));
        let show = |banner: &adw::Banner, revealed: bool| {
            if step.is_some() {
                banner.set_title(&tooltip);
            }
            banner.set_revealed(revealed);
        };
        show(&self.sync_banner, step.is_some() && self.split.is_collapsed());
        // Closed match pages drop out.
        self.match_banners.borrow_mut().retain(|weak| {
            let banner = weak.upgrade();
            if let Some(banner) = &banner {
                show(banner, step.is_some());
            }
            banner.is_some()
        });
    }

    /// A banner for a match page, which shows a sync's progress.
    pub fn sync_banner(&self) -> adw::Banner {
        let banner = adw::Banner::new("");
        self.match_banners.borrow_mut().push(banner.downgrade());
        if let Some(step) = self.sync_step.get() {
            banner.set_title(&sync_tooltip(step));
            banner.set_revealed(true);
        }
        banner
    }

    /// Download new matches from Steam, showing how far it is (see
    /// [`Self::show_sync_step`]) and a spinner on the Sync button, then
    /// reload if anything changed.
    pub fn sync(self: &Rc<Self>) {
        if self.syncing.replace(true) {
            return;
        }
        self.sync_button.set_child(Some(&adw::Spinner::new()));
        self.sync_step.set(Some(Step::Steam));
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
            app.syncing.set(false);
            app.sync_button.set_icon_name(SYNC_ICON);
            app.sync_step.set(None);
            app.show_sync_step();
            match result {
                Ok(synced) => {
                    if synced.added + synced.updated > 0 {
                        app.reload();
                    }
                    for line in sync_report(&synced) {
                        app.toast(&line);
                    }
                }
                Err(e) => app.toast(&format!("Couldn't sync: {e:#}")),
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
                if app.syncing.get() {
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

    /// Forget everything read from the database and render the visible tab again.
    pub fn reload(self: &Rc<Self>) {
        self.reloads.set(self.reloads.get() + 1);
        self.summary.replace(None);
        self.skills.replace(None);
        self.reference.replace(None);
        self.duels.replace(None);
        self.load_players();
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

    /// The selected player, or an error page asking to pick one.
    pub fn require_player(&self) -> Result<u64> {
        self.player().ok_or_else(|| anyhow!("Couldn't tell which Steam account is yours. Pick a player with the button at the top left."))
    }

    /// The selected player's matches, read once per reload.
    pub async fn summary(&self) -> Result<Rc<Summary>> {
        let steamid = self.require_player()?;
        if let Some((id, s)) = self.summary.borrow().as_ref()
            && *id == steamid
        {
            return Ok(s.clone());
        }
        let (db, reloads) = (self.db.clone(), self.reloads.get());
        let s = Rc::new(background(move || data::summary(&db, steamid)).await?);
        // Read before a reload: shown this once, not kept.
        if self.reloads.get() == reloads {
            self.summary.replace(Some((steamid, s.clone())));
        }
        if !s.name.is_empty() {
            self.set_player_label(&s.name);
        }
        Ok(s)
    }

    /// The selected player's last `last` matches ranked against the group,
    /// read once per reload.
    pub async fn skills(&self, last: usize) -> Result<Rc<cs2_cli::skills::Report>> {
        let steamid = self.require_player()?;
        if let Some((key, r)) = self.skills.borrow().as_ref()
            && *key == (steamid, last)
        {
            return Ok(r.clone());
        }
        let (db, reloads) = (self.db.clone(), self.reloads.get());
        let r = Rc::new(background(move || data::skills(&db, steamid, last)).await?);
        if self.reloads.get() == reloads {
            self.skills.replace(Some(((steamid, last), r.clone())));
        }
        Ok(r)
    }

    /// The trend charts' reference line for the selected player, read once
    /// per reload.
    pub async fn reference(&self) -> Result<Rc<Option<data::Group>>> {
        let steamid = self.require_player()?;
        if let Some((id, g)) = self.reference.borrow().as_ref()
            && *id == steamid
        {
            return Ok(g.clone());
        }
        let (db, reloads) = (self.db.clone(), self.reloads.get());
        let g = Rc::new(background(move || data::reference(&db, steamid)).await?);
        if self.reloads.get() == reloads {
            self.reference.replace(Some((steamid, g.clone())));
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

    pub fn players(&self) -> Rc<Vec<KnownPlayer>> {
        self.players.borrow().clone()
    }

    fn set_player_label(&self, name: &str) {
        if let Some(content) = self.player_button.child().and_downcast::<adw::ButtonContent>() {
            content.set_label(name);
        }
    }

    fn load_players(self: &Rc<Self>) {
        let db = self.db.clone();
        let weak = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            let Ok(players) = background(move || data::players(&db)).await else { return };
            let Some(app) = weak.upgrade() else { return };
            app.player_list.remove_all();
            for p in &players {
                let row = adw::ActionRow::builder()
                    .title(glib::markup_escape_text(&p.name).as_str())
                    .subtitle(format!("{} matches", p.matches))
                    .activatable(true)
                    .build();
                if Some(p.steamid) == app.player() {
                    row.add_suffix(&gtk::Image::from_icon_name("object-select-symbolic"));
                    app.set_player_label(&p.name);
                }
                app.player_list.append(&row);
            }
            app.players.replace(Rc::new(players));
        });
    }

    /// Show one match, with every player's numbers.
    /// Call `handler` whenever the installed models or the AI settings may
    /// have changed, for as long as it returns true.
    pub fn on_models_changed(&self, handler: impl Fn() -> bool + 'static) {
        self.models_changed.borrow_mut().push(Box::new(handler));
    }

    pub fn models_changed(&self) {
        // Taken out while they run: a handler may add another.
        let mut handlers = self.models_changed.take();
        handlers.retain(|handler| handler());
        handlers.append(&mut self.models_changed.borrow_mut());
        self.models_changed.replace(handlers);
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

/// Run `f` on a worker thread, so the window stays responsive.
const SYNC_ICON: &str = "emblem-synchronizing-symbolic";
const SYNC_TOOLTIP: &str = "Sync: new matches from Steam (Ctrl+S)";

/// A sync's step, under the sidebar's title: short, because the sidebar is
/// narrow.
fn sync_step(step: Step) -> String {
    match step {
        Step::Steam => "Checking Steam…".into(),
        Step::Analyzing { done, total } => format!("Analyzing {done} of {total}…"),
        Step::Updating { done, total } => format!("Updating {done} of {total}…"),
    }
}

/// The same in full, for the button's tooltip.
fn sync_tooltip(step: Step) -> String {
    match step {
        Step::Steam => "Syncing: checking Steam for new matches".into(),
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
    } else if lines.is_empty() {
        lines.push("No new matches".to_string());
    }
    if !synced.failed.is_empty() {
        lines.push(format!(
            "{} couldn't be fetched or analyzed; run `prem-track-btw fetch` for details",
            plural(synced.failed.len(), "match", "matches")
        ));
    }
    lines
}

pub async fn background<T: Send + 'static>(f: impl FnOnce() -> Result<T> + Send + 'static) -> Result<T> {
    gio::spawn_blocking(f).await.map_err(|_| anyhow!("the database read crashed"))?
}

#[cfg(test)]
mod tests {
    use super::*;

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
        let playing = Synced { cs2_running: true, waiting: 3, ..Default::default() };
        let lines = report(playing);
        assert!(lines[0].starts_with("Close CS2"));
        assert_eq!(lines[1], "3 saved matches are updated once CS2 is closed: sync again then");
    }
}
