//! PremTrackBtw's aim trainer: a first-person room drawn with Bevy, where the
//! mouse turns the view as it does in CS2. The app starts it with a [`Setup`]
//! as its one argument, and finds a finished run in the match database. It is
//! a program of its own because GPUI can't lock the mouse to a window.

// No console window beside the trainer's own on Windows.
#![cfg_attr(windows, windows_subsystem = "windows")]

mod film;
mod hud;
mod mouse;
mod room;
mod screen;
mod sound;

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use bevy::input::ButtonState;
use bevy::input::keyboard::KeyboardInput;
use bevy::input::mouse::MouseButtonInput;
use bevy::prelude::*;
use bevy::window::{MonitorSelection, WindowEvent, WindowMode, WindowResolution};
use bevy::winit::{UpdateMode, WinitSettings};
use cs2_analysis::crosshair::Crosshair;
use cs2_analysis::inputs::button;
use cs2_drills::{Drill, Session, Setup};
use cs2_store::{Store, Training};

/// The app's, so that the desktop shows its icon.
const APP_ID: &str = "io.github.PremTrackBtw";
/// How long clicks do nothing after a run, in seconds: they were shots.
const STRAY: f64 = 0.8;

/// Where the trainer is.
#[derive(Debug, Clone, PartialEq)]
enum Stage {
    /// Says what to do, until a click.
    Ready,
    Running,
    Paused,
    Over(Ended),
}

/// A run that ended.
#[derive(Debug, Clone, PartialEq)]
struct Ended {
    /// When, in seconds since the program started.
    at: f64,
    /// The runs of the same drill before it, newest first, or why it isn't saved.
    before: Result<Vec<Training>, String>,
}

#[derive(Resource)]
struct Trainer {
    setup: Setup,
    /// The player's crosshair, if it is known.
    crosshair: Option<Crosshair>,
    session: Session,
    /// Which drill of the playlist it is, from 0.
    place: usize,
    stage: Stage,
    /// How long the run has been going, without its pauses.
    clock: f64,
    /// Which triggers are down: the left button, and either Ctrl.
    held: [bool; 3],
}

/// Where each trigger is in [`Trainer::held`].
const MOUSE: usize = 0;
const LEFT_CTRL: usize = 1;
const RIGHT_CTRL: usize = 2;

impl Trainer {
    fn new(mut setup: Setup) -> Self {
        setup.drill = setup.playlist.first().copied().unwrap_or(setup.drill);
        let (crosshair, session) = (setup.crosshair.as_deref().and_then(Crosshair::decode), Session::new(setup.clone(), seed()));
        Trainer { setup, crosshair, session, place: 0, stage: Stage::Ready, clock: 0.0, held: [false; 3] }
    }

    /// The playlist's next drill, unless this was its last.
    fn coming(&self) -> Option<Drill> {
        self.setup.playlist.get(self.place + 1).copied()
    }

    /// Go on to the playlist's next drill, or play the same again.
    fn go_on(&mut self) {
        self.place = if self.coming().is_some() { self.place + 1 } else { 0 };
        self.setup.drill = self.setup.playlist.get(self.place).copied().unwrap_or(self.setup.drill);
        self.session = Session::new(self.setup.clone(), seed());
        self.clock = 0.0;
    }

    fn running(&self) -> bool {
        self.stage == Stage::Running
    }

    /// A trigger goes down or up. Two at once are one long press.
    fn trigger(&mut self, which: usize, state: ButtonState, now: f64) {
        let before = self.held.contains(&true);
        self.held[which] = state.is_pressed();
        match (before, self.held.contains(&true)) {
            (false, true) => self.press(now),
            (true, false) => self.release(),
            _ => {}
        }
    }

    /// The trigger goes down: a shot, or outside a run its start.
    fn press(&mut self, now: f64) {
        match &self.stage {
            Stage::Running => return self.session.press(self.clock),
            Stage::Over(ended) if now < ended.at + STRAY => return,
            Stage::Over(_) => self.go_on(),
            Stage::Ready | Stage::Paused => {}
        }
        self.stage = Stage::Running;
    }

    fn release(&mut self) {
        if self.running() {
            self.session.release(self.clock);
        }
    }

    fn key(&mut self, key: u64, state: ButtonState) {
        if self.running() {
            self.session.key(self.clock, key, state.is_pressed());
        }
    }

    /// The frame ends, and with it perhaps the run.
    fn advance(&mut self, now: f64) {
        if self.running() {
            self.session.advance(self.clock);
            if self.session.over() {
                self.stage = Stage::Over(Ended { at: now, before: end(&self.setup, &self.session) });
            }
        }
    }

    fn pause(&mut self) {
        if self.running() {
            self.session.let_go(self.clock);
            self.stage = Stage::Paused;
        }
    }
}

fn main() -> AppExit {
    let argument = std::env::args().nth(1);
    if argument.as_deref() == Some("--version") {
        println!("prem-track-trainer {}", env!("CARGO_PKG_VERSION"));
        return AppExit::Success;
    }
    if argument.as_deref() == Some("film") {
        std::process::exit(film::run(std::env::args_os().skip(2)).into());
    }
    let setup = match argument.map(|json| serde_json::from_str::<Setup>(&json)) {
        None => Setup::default(),
        Some(Ok(setup)) => setup,
        Some(Err(e)) => {
            eprintln!("prem-track-trainer: can't read what the app says to train: {e}");
            std::process::exit(2);
        }
    };
    let window = Window {
        title: if setup.playlist.is_empty() { format!("PremTrackBtw: {}", setup.drill.title()) } else { "PremTrackBtw: Trainer".into() },
        name: Some(APP_ID.into()),
        mode: WindowMode::BorderlessFullscreen(MonitorSelection::Current),
        // The screen's own pixels, as the game draws its crosshair.
        resolution: WindowResolution::new(1280, 720).with_scale_factor_override(1.0),
        present_mode: screen::present_mode(&setup.graphics),
        ..default()
    };
    let plugins = DefaultPlugins.set(WindowPlugin { primary_window: Some(window), ..default() });
    // How it ended is for the app: after an error it says so.
    App::new()
        .add_plugins(plugins)
        .insert_resource(sound::Sound::open(setup.volume))
        .insert_resource(Trainer::new(setup))
        .add_systems(Startup, (screen::build, (screen::show, room::build, hud::build)).chain())
        .add_systems(Update, (play, sound::play, mouse::hold, rest, screen::fit, room::look, room::show, room::follow, room::lead, hud::crosshair, hud::speed, hud::text).chain())
        .run()
}

/// What the mouse and the keys did since the last frame, in order, so that a
/// shot goes where the mouse was as the button went down.
fn play(mut trainer: ResMut<Trainer>, mut events: MessageReader<WindowEvent>, mut window: Single<&mut Window>, time: Res<Time<Real>>, mut exit: MessageWriter<AppExit>) {
    let now = time.elapsed_secs_f64();
    if trainer.running() {
        trainer.clock += time.delta_secs_f64();
    }
    for event in events.read() {
        match event {
            WindowEvent::MouseMotion(moved) if trainer.running() => trainer.session.turn(moved.delta.x.into(), moved.delta.y.into()),
            WindowEvent::MouseButtonInput(MouseButtonInput { button: MouseButton::Left, state, .. }) => trainer.trigger(MOUSE, *state, now),
            WindowEvent::KeyboardInput(KeyboardInput { key_code: KeyCode::ControlLeft, state, .. }) => trainer.trigger(LEFT_CTRL, *state, now),
            WindowEvent::KeyboardInput(KeyboardInput { key_code: KeyCode::ControlRight, state, .. }) => trainer.trigger(RIGHT_CTRL, *state, now),
            // By where they are on the keyboard, as in the game.
            WindowEvent::KeyboardInput(KeyboardInput { key_code: KeyCode::KeyA | KeyCode::ArrowLeft, state, .. }) => trainer.key(button::LEFT, *state),
            WindowEvent::KeyboardInput(KeyboardInput { key_code: KeyCode::KeyD | KeyCode::ArrowRight, state, .. }) => trainer.key(button::RIGHT, *state),
            WindowEvent::KeyboardInput(KeyboardInput { key_code, state: ButtonState::Pressed, repeat: false, .. }) => match key_code {
                KeyCode::Escape if trainer.running() => trainer.pause(),
                KeyCode::Escape => {
                    exit.write(AppExit::Success);
                }
                KeyCode::F11 => {
                    window.mode = match window.mode {
                        WindowMode::Windowed => WindowMode::BorderlessFullscreen(MonitorSelection::Current),
                        _ => WindowMode::Windowed,
                    }
                }
                _ => {}
            },
            WindowEvent::WindowFocused(focus) if !focus.focused => {
                trainer.pause();
                // Nobody says when they go up elsewhere.
                trainer.held = [false; 3];
            }
            _ => {}
        }
    }
    trainer.advance(now);
}

/// Save a finished run, and find those before it.
fn end(setup: &Setup, session: &Session) -> Result<Vec<Training>, String> {
    let db = setup.db.as_ref().ok_or("Not saved: open the trainer from the app to keep your runs.")?;
    let outcome = session.outcome();
    if outcome.is_empty() {
        return Err("Not saved: there was no shot.".into());
    }
    let saved = Store::open(db).and_then(|store| {
        let same = |t: &Training| t.outcome.is_of(outcome.drill, outcome.gun.as_deref().unwrap_or_default());
        let before = store.trainings(setup.steamid)?.into_iter().filter(same).collect();
        let at = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64);
        store.save_training(setup.steamid, &Training { at, outcome: outcome.clone() })?;
        Ok(before)
    });
    saved.map_err(|e| {
        eprintln!("prem-track-trainer: {e:#}");
        format!("Not saved: {e:#}")
    })
}

/// Draw as often as the graphics card can during a run, and seldom otherwise.
fn rest(trainer: Res<Trainer>, mut winit: ResMut<WinitSettings>) {
    let seldom = UpdateMode::reactive_low_power(Duration::from_millis(100));
    let focused = if trainer.running() { UpdateMode::Continuous } else { seldom };
    if winit.focused_mode != focused {
        *winit = WinitSettings { focused_mode: focused, unfocused_mode: seldom };
    }
}

/// Other heads each time.
fn seed() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(1, |d| d.as_nanos() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_right_after_a_run_doesn_t_start_another() {
        let mut trainer = Trainer::new(Setup { drill: Drill::Fixes, ..default() });
        trainer.stage = Stage::Over(Ended { at: 60.0, before: Ok(Vec::new()) });
        trainer.clock = 60.0;
        trainer.press(60.1);
        assert!(!trainer.running());
        // The next one starts anew, and doesn't end with the frame it starts in.
        trainer.press(61.0);
        trainer.advance(61.0);
        assert!(trainer.running() && trainer.session.left() == 60.0);
    }

    #[test]
    fn ctrl_shoots_like_the_left_button() {
        use ButtonState::{Pressed, Released};
        let mut trainer = Trainer::new(Setup::default());
        trainer.trigger(LEFT_CTRL, Pressed, 0.0);
        assert!(trainer.running(), "it starts a run");
        trainer.trigger(LEFT_CTRL, Released, 0.0);
        trainer.clock = 1.0;
        trainer.trigger(LEFT_CTRL, Pressed, 1.0);
        // A held key repeats, and the button beside it changes nothing.
        trainer.trigger(LEFT_CTRL, Pressed, 1.0);
        trainer.trigger(MOUSE, Pressed, 1.0);
        trainer.trigger(MOUSE, Released, 1.0);
        trainer.clock = 1.5;
        trainer.advance(1.5);
        assert!(trainer.session.is_spraying() && trainer.session.marks().len() == 6, "{}", trainer.session.marks().len());
        trainer.trigger(LEFT_CTRL, Released, 1.5);
        assert!(!trainer.session.is_spraying());
    }

    #[test]
    fn a_playlist_goes_from_drill_to_drill() {
        let mut trainer = Trainer::new(Setup { playlist: vec![Drill::Track, Drill::Fixes, Drill::Fixes], ..default() });
        let mut played = Vec::new();
        for _ in 0..4 {
            trainer.press(0.0);
            assert!(trainer.running() && trainer.clock == 0.0 && trainer.session.outcome().drill == trainer.setup.drill);
            played.push((trainer.setup.drill, trainer.coming().is_some()));
            trainer.stage = Stage::Over(Ended { at: -1.0, before: Ok(Vec::new()) });
            trainer.clock = 60.0;
        }
        // From the start again after the last one.
        assert_eq!(played, [(Drill::Track, true), (Drill::Fixes, true), (Drill::Fixes, false), (Drill::Track, true)]);
    }

    #[test]
    fn a_run_is_saved_and_the_next_one_finds_it() {
        let dir = std::env::temp_dir().join(format!("prem-track-trainer-{}", std::process::id()));
        let setup = Setup { steamid: 7, db: Some(dir.join("matches.db")), ..default() };
        let played = |setup: &Setup| {
            let mut session = Session::new(setup.clone(), 1);
            session.press(0.1);
            session.advance(4.0);
            session
        };
        let session = played(&setup);
        assert_eq!(end(&setup, &session), Ok(vec![]));
        assert_eq!(end(&setup, &session).unwrap().iter().map(|t| &t.outcome).collect::<Vec<_>>(), [session.outcome()]);
        // Another gun's sprays are no comparison.
        let famas = Setup { gun: "famas".into(), ..setup };
        assert_eq!(end(&famas, &played(&famas)), Ok(vec![]));
        assert!(end(&famas, &Session::new(famas.clone(), 1)).is_err(), "nothing to save");
        std::fs::remove_dir_all(dir).unwrap();
    }
}
