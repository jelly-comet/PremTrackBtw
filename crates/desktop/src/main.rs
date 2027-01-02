//! PremTrackBtw's desktop app: your match history, skill areas and comparisons
//! in a native window drawn with GPUI. It reads the same database as the
//! `prem-track-btw` command.

// No console window beside the app's own on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod ai;
mod assets;
mod chart;
mod films;
mod instance;
mod pages;
mod preferences;
mod prelude;
mod radar;
mod setup;
mod shell;
mod state;
mod sync;
mod training;
mod ui;

use std::path::PathBuf;
use std::time::Duration;

use cs2_view::settings::Settings;
use gpui_kit::component::{Theme, ThemeMode, TitleBar};
use gpui_kit::{AppContext as _, Bounds, KeyBinding, WindowBounds, WindowOptions, actions, px, size};

use crate::instance::Instance;
use crate::shell::Shell;
use crate::state::{Event, State};

const APP_ID: &str = "io.github.PremTrackBtw";
/// How often the app checks whether it was started again.
const ASKED_EVERY: Duration = Duration::from_millis(300);

actions!(app, [Quit, Back, Sync, Preferences, SetUp]);

fn main() -> anyhow::Result<()> {
    if let Err(e) = cs2_cli::local::move_old_folders() {
        eprintln!("prem-track-gui: {e:#}");
    }
    let instance = match cs2_cli::local::data_dir().and_then(|dir| Ok(Instance::take(&dir)?)) {
        Ok(Some(instance)) => Some(instance),
        Ok(None) => {
            eprintln!("prem-track-gui: already running, so its window is shown");
            return Ok(());
        }
        // Better two copies than none, on a disk that can't lock files.
        Err(e) => {
            eprintln!("prem-track-gui: can't tell whether the app already runs: {e:#}");
            None
        }
    };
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
            let state = closing.read(cx);
            state.settings.save();
            state.films.stop();
            async {}
        })
        .detach();
        // On the app: they work wherever the focus is.
        let shared = state.clone();
        cx.on_action(move |_: &Sync, cx| shared.update(cx, |state, cx| state.sync(cx)));
        let shared = state.clone();
        cx.on_action(move |_: &Preferences, cx| shared.update(cx, |_, cx| cx.emit(Event::Preferences)));
        let shared = state.clone();
        cx.on_action(move |_: &SetUp, cx| shared.update(cx, |_, cx| cx.emit(Event::SetUp)));
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            window.set_window_title("PremTrackBtw");
            setup::offer(&state, new_db, cx);
            let shell = cx.new(|cx| Shell::new(state.clone(), window, cx));
            state.update(cx, |state, cx| state.notes(carried_over, cx));
            shell
        });
        cx.spawn(async move |cx| {
            let window = match opened.await {
                Ok((window, _)) => window,
                Err(e) => no_window(&e),
            };
            let Some(instance) = instance else { return };
            loop {
                cx.background_executor().timer(ASKED_EVERY).await;
                if instance.asked() && window.update(cx, |_, window, _| window.activate_window()).is_err() {
                    return;
                }
            }
        })
        .detach();
    });
    Ok(())
}

/// Say that the window can't be opened and why, then end the app: without a
/// window it would go on running unseen.
fn no_window(why: &anyhow::Error) -> ! {
    let title = "PremTrackBtw can't open its window";
    let about = format!("It needs a graphics driver with Vulkan or OpenGL (Direct3D 11 on Windows). {why:#}");
    eprintln!("prem-track-gui: {title}. {about}");
    show_message(title, &about);
    std::process::exit(1)
}

/// Started from a launcher, nobody sees what the app prints.
#[cfg(not(windows))]
fn show_message(title: &str, about: &str) {
    // Not every desktop has it, and there is nothing else to try.
    let _ = std::process::Command::new("notify-send").args(["--app-name=PremTrackBtw", "--icon", APP_ID, title, about]).status();
}

#[cfg(windows)]
fn show_message(title: &str, about: &str) {
    use std::ffi::c_void;
    #[link(name = "user32")]
    unsafe extern "system" {
        fn MessageBoxW(window: *mut c_void, text: *const u16, title: *const u16, kind: u32) -> i32;
    }
    const ERROR: u32 = 0x10;
    let wide = |text: &str| text.encode_utf16().chain([0]).collect::<Vec<u16>>();
    // SAFETY: both texts end in a zero and live until the call returns.
    unsafe { MessageBoxW(std::ptr::null_mut(), wide(about).as_ptr(), wide(title).as_ptr(), ERROR) };
}
