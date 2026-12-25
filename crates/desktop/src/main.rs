//! PremTrackBtw's desktop app: your match history, skill areas and comparisons
//! in a native window drawn with GPUI. It reads the same database as the
//! `prem-track-btw` command.

// No console window beside the app's own on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod ai;
mod assets;
mod chart;
mod pages;
mod preferences;
mod prelude;
mod radar;
mod setup;
mod shell;
mod state;
mod sync;
mod ui;

use std::path::PathBuf;

use cs2_view::settings::Settings;
use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::{AppContext as _, Bounds, TaskExt as _, KeyBinding, WindowBounds, WindowOptions, actions, px, size};

use crate::shell::Shell;
use crate::state::{Event, PreferencesPage, State};

const APP_ID: &str = "io.github.PremTrackBtw";

actions!(app, [Quit, Back, Sync, Preferences, SetUp]);

fn main() -> anyhow::Result<()> {
    if let Err(e) = cs2_cli::local::move_old_folders() {
        eprintln!("prem-track-desktop: {e:#}");
    }
    let db = match std::env::var_os("PREMTRACK_DB") {
        Some(path) => PathBuf::from(path),
        None => cs2_cli::local::default_db_path()?,
    };
    // Asked before anything opens it, which creates it.
    let new_db = !db.exists();
    let mut settings = Settings::load();
    let carried_over = settings.player.take().and_then(|picked| {
        // Saved without it: this happens once.
        settings.save();
        cs2_view::steam::carry_over_player(picked)
    });
    gpui_kit::application().with_assets(assets::Assets).run(move |cx| {
        #[cfg(target_os = "linux")]
        assets::add_font(cx);
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        // At the top, messages would cover the pages' buttons, and right at
        // the bottom the replay's time bar.
        let messages = &mut Theme::global_mut(cx).notification;
        messages.placement = gpui_kit::Anchor::BottomCenter;
        messages.margins.bottom = px(64.);
        cx.bind_keys([
            KeyBinding::new("ctrl-q", Quit, None),
            KeyBinding::new("ctrl-w", Quit, None),
            KeyBinding::new("ctrl-s", Sync, None),
            KeyBinding::new("ctrl-,", Preferences, None),
            KeyBinding::new("alt-left", Back, None),
            KeyBinding::new("escape", Back, Some("Over")),
        ]);
        cx.on_action(|_: &Quit, cx| cx.quit());
        cx.on_window_closed(|cx, _| cx.quit()).detach();

        let bounds = Bounds::centered(None, size(px(settings.width.max(480) as f32), px(settings.height.max(400) as f32)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(480.), px(400.))),
            app_id: Some(APP_ID.into()),
            ..TitleBar::window_options()
        };
        let state = cx.new(|cx| State::new(db, settings, cx));
        // The page and the window's size: the title bar's button closes the
        // window without asking, so there is no earlier moment for all ways.
        let closing = state.clone();
        cx.on_app_quit(move |cx| {
            closing.read(cx).settings.save();
            async {}
        })
        .detach();
        // On the app: they work wherever the focus is.
        let shared = state.clone();
        cx.on_action(move |_: &Sync, cx| shared.update(cx, |state, cx| state.sync(cx)));
        let shared = state.clone();
        cx.on_action(move |_: &Preferences, cx| shared.update(cx, |_, cx| cx.emit(Event::Preferences(PreferencesPage::Steam))));
        let shared = state.clone();
        cx.on_action(move |_: &SetUp, cx| shared.update(cx, |_, cx| cx.emit(Event::SetUp)));
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("PremTrackBtw");
            setup::offer(&state, new_db, cx);
            let shell = cx.new(|cx| Shell::new(state.clone(), window, cx));
            state.update(cx, |state, cx| state.notes(carried_over, cx));
            shell
        })
        .detach_and_log_err(cx);
    });
    Ok(())
}
