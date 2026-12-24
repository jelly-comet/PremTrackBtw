//! PremTrackBtw's desktop app: your match history, skill areas and comparisons
//! in a native window drawn with GPUI. It reads the same database as the
//! `prem-track-btw` command.

// No console window beside the app's own on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod ai;
mod assets;
mod chart;
mod pages;
mod prelude;
mod radar;
mod shell;
mod state;
mod ui;

use std::path::PathBuf;

use cs2_view::settings::Settings;
use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::{AppContext as _, Bounds, TaskExt as _, KeyBinding, WindowBounds, WindowOptions, actions, px, size};

use crate::shell::Shell;
use crate::state::State;

const APP_ID: &str = "io.github.PremTrackBtw";

actions!(app, [Quit, Back]);

fn main() -> anyhow::Result<()> {
    if let Err(e) = cs2_cli::local::move_old_folders() {
        eprintln!("prem-track-desktop: {e:#}");
    }
    let db = match std::env::var_os("PREMTRACK_DB") {
        Some(path) => PathBuf::from(path),
        None => cs2_cli::local::default_db_path()?,
    };
    let settings = Settings::load();
    gpui_kit::application().with_assets(assets::Assets).run(move |cx| {
        gpui_kit::init(cx);
        Theme::change(ThemeMode::Dark, None, cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-q", Quit, None),
            KeyBinding::new("ctrl-w", Quit, None),
            KeyBinding::new("alt-left", Back, None),
            KeyBinding::new("escape", Back, Some("Match")),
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
        gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("PremTrackBtw");
            cx.new(|cx| Shell::new(state, window, cx))
        })
        .detach_and_log_err(cx);
    });
    Ok(())
}
