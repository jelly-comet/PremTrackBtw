//! A 2D replay of one round on the map's radar: everyone's position and
//! view, shots, grenades, smokes, fires, kills and the bomb, with play, pause
//! and a timeline. Opened from a review's "Rewatch in the demo" list, at a
//! moment, or from a match page, round by round. It can copy console
//! commands that play the same moment in CS2 and, for a Valve match opened
//! from its page, open the match in CS2 from its share code. "Explain" has
//! the model on this computer tell what happened in the round and what
//! decided it, under the map.

use std::cell::{Cell, RefCell};
use std::f64::consts::TAU;
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;

use adw::prelude::*;
use anyhow::{Context, Result};
use cs2_analysis::replay::{self, BombAction, Clock, GrenadeKind, Replay, Side, State};
use cs2_cli::explain::{self, Explanation};
use cs2_cli::maps::Radar;
use gtk::{cairo, gdk, glib, pango};

use crate::data::{self, ReplayData};
use crate::pages::ai_panel::{Panel, Text, line, paragraph};
use crate::{App, background, ui};

const T_COLOR: (f64, f64, f64) = (0.92, 0.71, 0.29);
const CT_COLOR: (f64, f64, f64) = (0.37, 0.66, 0.93);
const SPEEDS: [(&str, f64); 5] = [("0.25×", 0.25), ("0.5×", 0.5), ("1×", 1.0), ("2×", 2.0), ("4×", 4.0)];
/// Radii in game units: a smoke cloud, a fire.
const SMOKE_RADIUS: f64 = 144.0;
const FIRE_RADIUS: f64 = 110.0;
/// How long a shot's tracer and a kill's line stay on screen, in seconds.
const TRACER_SECONDS: f64 = 0.12;
const KILL_LINE_SECONDS: f64 = 1.5;
const POP_SECONDS: f64 = 0.4;
/// Jump this far with the arrow keys, in seconds.
const STEP_SECONDS: f64 = 5.0;
const MAX_ZOOM: f64 = 8.0;
/// The explanation scrolls beyond this height, leaving room for the map.
const EXPLANATION_HEIGHT: i32 = 320;
/// Wait this long before reading a round, in case another is picked.
const LOAD_DELAY: std::time::Duration = std::time::Duration::from_millis(150);

/// What a "Rewatch" row asks to see.
pub struct Moment {
    pub match_id: i64,
    /// Whose review it is: drawn larger, and followed in CS2.
    pub steamid: u64,
    pub round: i32,
    /// Time into the round, `m:ss`.
    pub time: String,
    pub why: String,
}

/// A whole match, to watch round by round.
pub struct Match {
    pub match_id: i64,
    /// Who is drawn larger, with their deaths marked: you.
    pub steamid: u64,
    /// How many rounds the match is saved with: the demo's own count
    /// replaces it once the demo is open.
    pub rounds: i32,
    /// The match page's title: map and score.
    pub title: String,
    /// For a Valve match: CS2 can download and play it from this.
    pub share_code: Option<String>,
}

/// Open the replay at a review's moment.
pub fn open(app: &Rc<App>, parent: &impl IsA<gtk::Widget>, moment: Moment) {
    let title = format!("Round {}", moment.round);
    let shell = Shell::open(app, parent, moment.match_id, moment.steamid, &title, None, None);
    shell.title.set_subtitle("Loading the demo…");
    shell.load(moment.round, &moment.time, &moment.why);
}

/// Open the replay of a match at its first round, with a round picker and,
/// for a Valve match, a button that watches it in CS2.
pub fn open_match(app: &Rc<App>, parent: &impl IsA<gtk::Widget>, m: Match) {
    let names: Vec<String> = (1..=m.rounds.max(1)).map(|r| format!("Round {r}")).collect();
    let rounds = gtk::DropDown::from_strings(&names.iter().map(String::as_str).collect::<Vec<_>>());
    rounds.set_tooltip_text(Some("Round to watch (Page Up, Page Down)"));
    rounds.set_valign(gtk::Align::Center);
    let shell = Shell::open(app, parent, m.match_id, m.steamid, &m.title, Some(rounds.clone()), m.share_code);
    let s = Rc::downgrade(&shell);
    rounds.connect_selected_notify(move |d| {
        if let Some(s) = s.upgrade() {
            s.load(d.selected() as i32 + 1, "0:00", "");
        }
    });
    shell.load(1, "0:00", "");
}

/// The dialog around the viewer, which changes with the round shown. It
/// holds no strong reference to the dialog, which holds it (see [`Shell::keys`]).
struct Shell {
    app: Weak<App>,
    db: PathBuf,
    match_id: i64,
    steamid: u64,
    title: adw::WindowTitle,
    bin: adw::Bin,
    /// Copies console commands that play the demo in CS2.
    cs2: gtk::Button,
    /// The match page's round picker; a review's moment has none.
    rounds: Option<gtk::DropDown>,
    viewer: RefCell<Option<Rc<Viewer>>>,
    /// The demo, opened once for every round and its explanation.
    demo: Arc<data::OpenDemo>,
    /// The map's radar images, decoded once for every round.
    level: RefCell<Option<Rc<Level>>>,
    /// Counts the rounds asked for: only the last one is loaded and shown.
    loads: Arc<AtomicU32>,
    /// The next copy is the command that follows the player.
    follow: Cell<bool>,
    /// The round shown or being loaded.
    round: Cell<i32>,
    /// Shows the round's explanation in `explanation`, under the map.
    explain: gtk::ToggleButton,
    explanation: gtk::Revealer,
}

impl Shell {
    /// Present the dialog over `parent`, empty until a round is loaded.
    fn open(
        app: &Rc<App>,
        parent: &impl IsA<gtk::Widget>,
        match_id: i64,
        steamid: u64,
        title: &str,
        rounds: Option<gtk::DropDown>,
        share_code: Option<String>,
    ) -> Rc<Self> {
        let window_title = adw::WindowTitle::new(title, "");
        let header = adw::HeaderBar::builder().title_widget(&window_title).build();
        if let Some(rounds) = &rounds {
            header.pack_start(rounds);
        }
        let cs2 = gtk::Button::builder().sensitive(false).build();
        header.pack_end(&cs2);
        let explain = gtk::ToggleButton::builder()
            .label("Explain")
            .tooltip_text("What happened in this round, what decided it and what you could have done")
            .build();
        header.pack_end(&explain);
        if let Some(code) = share_code {
            // Needs nothing from the demo here, so it works whatever a round's load does.
            let watch = gtk::Button::builder()
                .child(&adw::ButtonContent::builder().icon_name("media-playback-start-symbolic").label("Watch in CS2").build())
                .tooltip_text("Open CS2, which downloads this match and plays it from the start")
                .build();
            let title = window_title.clone();
            watch.connect_clicked(move |button| {
                let title = title.clone();
                ui::launch_uri(button, &cs2_cli::cs2::watch_link(&code), move |r| {
                    title.set_subtitle(match r {
                        Ok(()) => "Opening CS2: it downloads the match, then plays it",
                        Err(_) => "Couldn't open Steam: is it installed?",
                    });
                });
            });
            header.pack_end(&watch);
        }
        let bin = adw::Bin::new();
        bin.set_vexpand(true);
        let explanation = gtk::Revealer::builder().transition_type(gtk::RevealerTransitionType::SlideUp).build();
        let content = ui::vbox(0);
        content.append(&bin);
        content.append(&explanation);
        let toolbar = adw::ToolbarView::builder().content(&content).build();
        toolbar.add_top_bar(&header);
        let dialog = adw::Dialog::builder().title(title).content_width(960).content_height(1000).child(&toolbar).build();
        let shell = Rc::new(Shell {
            app: Rc::downgrade(app),
            db: app.db.clone(),
            match_id,
            steamid,
            title: window_title,
            bin,
            cs2,
            rounds,
            viewer: RefCell::new(None),
            demo: Arc::default(),
            level: RefCell::new(None),
            loads: Arc::default(),
            follow: Cell::new(false),
            round: Cell::new(1),
            explain,
            explanation,
        });
        shell.set_cs2_button();
        let s = Rc::downgrade(&shell);
        shell.explain.connect_toggled(move |button| {
            if let Some(s) = s.upgrade() {
                // Pressing it asks for one; showing another round only offers it.
                s.show_explanation(button.is_active());
            }
        });
        let s = Rc::downgrade(&shell);
        shell.cs2.connect_clicked(move |button| {
            if let Some(s) = s.upgrade() {
                s.cs2_clicked(button);
            }
        });
        shell.keys(&dialog);
        dialog.present(Some(parent));
        shell
    }

    /// Show round `round` from `time` into it, with the note `why` above it.
    fn load(self: &Rc<Self>, round: i32, time: &str, why: &str) {
        let load = self.loads.fetch_add(1, Ordering::Relaxed) + 1;
        if self.round.replace(round) != round && self.explain.is_active() {
            self.show_explanation(false);
        }
        self.viewer.replace(None);
        self.bin.set_child(Some(&ui::spinner_page()));
        self.cs2.set_sensitive(false);
        if self.rounds.is_some() {
            self.title.set_subtitle(&format!("Loading round {round}…"));
        }
        let (db, match_id) = (self.db.clone(), self.match_id);
        let (time, why) = (time.to_string(), why.to_string());
        // Weak: closing the dialog while a round loads drops the shell.
        let s = Rc::downgrade(self);
        glib::spawn_future_local(async move {
            // Paging through rounds only reads the one it stops at.
            glib::timeout_future(LOAD_DELAY).await;
            let latest = |s: &Shell| s.loads.load(Ordering::Relaxed) == load;
            let Some((demo, loads)) = s.upgrade().filter(|s| latest(s)).map(|s| (s.demo.clone(), s.loads.clone())) else {
                return;
            };
            let loaded = background(move || {
                let demo = data::opened(&demo, &db, match_id)?;
                // Another round was picked while the demo opened: leave this one unread.
                let data = (loads.load(Ordering::Relaxed) == load).then(|| demo.round(round));
                Ok((demo.rounds(), data))
            })
            .await;
            let Some(s) = s.upgrade() else { return };
            let loaded = loaded.map(|(rounds, data)| {
                s.set_rounds(rounds);
                data
            });
            // After `set_rounds`, which picks another round if this one isn't in the demo.
            if !latest(&s) {
                return;
            }
            let Some(loaded) = loaded.transpose() else { return };
            let loaded = loaded.and_then(|round| round);
            let level = s.level.borrow().clone();
            match loaded.and_then(|d| Viewer::new(d, level, s.steamid, &time)) {
                Ok(viewer) => {
                    if s.rounds.is_none() {
                        // The review counts time from the round start; the title shows the game's clock.
                        s.title.set_title(&format!("Round {round} at {}", round_clock(&viewer.replay, viewer.tick.get())));
                    }
                    s.title.set_subtitle(&ui::map_name(&viewer.replay.map));
                    s.bin.set_child(Some(&viewer.widget(&why)));
                    s.follow.set(false);
                    s.set_cs2_button();
                    s.cs2.set_sensitive(true);
                    viewer.area.grab_focus();
                    s.level.replace(Some(viewer.level.clone()));
                    s.viewer.replace(Some(viewer));
                }
                Err(e) => {
                    s.title.set_subtitle("");
                    s.bin.set_child(Some(&ui::error_page(&e)));
                }
            }
        });
    }

    /// Show the explanation of the round shown, if the button is on; `write`
    /// one if none is saved.
    fn show_explanation(self: &Rc<Self>, write: bool) {
        self.explanation.set_reveal_child(self.explain.is_active());
        let Some(app) = self.app.upgrade().filter(|_| self.explain.is_active()) else { return };
        let (match_id, steamid, round) = (self.match_id, self.steamid, self.round.get());
        let shell = Rc::downgrade(self);
        // Weak: writing goes on after the dialog is closed, and a demo takes a lot of memory.
        let (db, demo) = (self.db.clone(), Arc::downgrade(&self.demo));
        let text = Text {
            key: format!("round/{steamid}/{match_id}/{round}"),
            what: "explanation",
            offer: format!("Have round {round} explained"),
            button: "Explain",
            read: Arc::new(move |store, engine| explain::saved(store, steamid, match_id, round, engine)),
            since: None,
            write: Arc::new(move |store, engine, on_text| {
                let opened = demo.upgrade().and_then(|slot| data::opened(&slot, &db, match_id).ok());
                let facts = match opened {
                    Some(demo) => explain::facts_from(demo.demo(), store, steamid, match_id, round),
                    None => explain::facts(store, steamid, match_id, round),
                }?;
                explain::write(store, steamid, match_id, round, &facts, engine, on_text)
            }),
            show: Box::new(move |written| explanation(&shell, &written.answer)),
        };
        let again = ui::icon_button("view-refresh-symbolic", "Write a new explanation");
        again.set_valign(gtk::Align::Start);
        let body = adw::Bin::builder().hexpand(true).build();
        let row = ui::hbox(6);
        row.set_margin_top(12);
        row.set_margin_bottom(12);
        row.set_margin_start(16);
        row.set_margin_end(16);
        row.append(&body);
        row.append(&again);
        let scroll = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(EXPLANATION_HEIGHT)
            .child(&row)
            .build();
        Panel::attach(&app, &body, &again, text, write);
        self.explanation.set_child(Some(&scroll));
    }

    /// Jump to `time` into the round.
    fn jump(&self, time: &str) {
        let viewer = self.viewer.borrow().clone();
        if let (Some(v), Some(seconds)) = (viewer, parse_clock(time)) {
            v.seek(f64::from(v.replay.tick_at(seconds)));
            // Back to the map, or the list keeps the keys that play and page.
            v.area.grab_focus();
        }
    }

    /// Make the round picker list the `count` rounds the demo has, which
    /// the count the match is saved with can differ from.
    fn set_rounds(&self, count: usize) {
        let Some(names) = self.rounds.as_ref().and_then(|r| r.model()).and_downcast::<gtk::StringList>() else {
            return;
        };
        let (had, count) = (names.n_items(), u32::try_from(count).unwrap_or(u32::MAX).max(1));
        if count < had {
            names.splice(count, had - count, &[]);
        }
        for round in had + 1..=count {
            names.append(&format!("Round {round}"));
        }
    }

    /// Label the copy button for what its next click does.
    fn set_cs2_button(&self) {
        let (label, tooltip) = if self.follow.get() {
            ("Copy follow command", "Copy the command that watches this player")
        } else {
            (
                "Copy for CS2",
                "Copy console commands that play the demo in CS2 from where the replay is, through this player's eyes",
            )
        };
        self.cs2.set_child(Some(&adw::ButtonContent::builder().icon_name("edit-copy-symbolic").label(label).build()));
        self.cs2.set_tooltip_text(Some(tooltip));
    }

    fn cs2_clicked(&self, button: &gtk::Button) {
        let Some(v) = self.viewer.borrow().clone() else { return };
        // First click: the demo from here. Second: follow the player, once it plays.
        let name = v.focus.map(|i| v.replay.players[usize::from(i)].name.clone());
        let (command, note) = match (&name, self.follow.get()) {
            (Some(name), true) => {
                (cs2_cli::cs2::follow_command(name), format!("Copied: paste it while the demo plays to watch {name}"))
            }
            _ => {
                let lead_in = f64::from(cs2_cli::cs2::LEAD_IN_SECONDS * v.replay.tickrate);
                let tick = (v.tick.get() - lead_in) as i32;
                let note = match &name {
                    Some(_) => "Copied: paste it into CS2's console (~), then copy the follow command",
                    None => "Copied: paste it into CS2's console (~)",
                };
                (cs2_cli::cs2::play_command(&v.demo, tick), note.to_string())
            }
        };
        button.clipboard().set_text(&command);
        self.title.set_subtitle(&note);
        self.follow.set(name.is_some() && !self.follow.get());
        self.set_cs2_button();
    }

    /// Space plays and pauses, the arrow keys jump, Page Up and Page Down
    /// change the round. The only strong hold on the shell: the dialog
    /// drops it, and with it the viewer, once closed.
    fn keys(self: &Rc<Self>, dialog: &adw::Dialog) {
        let keys = gtk::EventControllerKey::new();
        let s = self.clone();
        keys.connect_key_pressed(move |_, key, _, _| {
            if let (Some(rounds), gdk::Key::Page_Up | gdk::Key::Page_Down) = (&s.rounds, key) {
                let last = rounds.model().map_or(1, |m| m.n_items()).saturating_sub(1);
                let at = rounds.selected();
                let to = if key == gdk::Key::Page_Up { at.saturating_sub(1) } else { (at + 1).min(last) };
                rounds.set_selected(to);
                return glib::Propagation::Stop;
            }
            let Some(v) = s.viewer.borrow().clone() else { return glib::Propagation::Proceed };
            let step = STEP_SECONDS * f64::from(v.replay.tickrate);
            match key {
                gdk::Key::space => v.toggle(),
                gdk::Key::Left => v.seek(v.tick.get() - step),
                gdk::Key::Right => v.seek(v.tick.get() + step),
                _ => return glib::Propagation::Proceed,
            }
            glib::Propagation::Stop
        });
        dialog.add_controller(keys);
    }
}

/// What the model says about a round. The times jump there in the replay.
fn explanation(shell: &Weak<Shell>, e: &Explanation) -> gtk::Widget {
    let content = ui::vbox(12);
    content.append(&paragraph(&e.what_happened));
    let list = ui::boxed_list();
    let at = |row: &adw::ActionRow, time: &str| {
        // The model's time may not be one.
        if parse_clock(time).is_none() {
            return;
        }
        row.set_activatable(true);
        row.set_tooltip_text(Some("Show this moment"));
        row.add_suffix(&gtk::Image::from_icon_name("media-playback-start-symbolic"));
        let (shell, time) = (shell.clone(), time.to_string());
        row.connect_activated(move |_| {
            if let Some(shell) = shell.upgrade() {
                shell.jump(&time);
            }
        });
    };
    let turning = line(&e.turning_point, "media-record-symbolic", "accent");
    turning.set_title("Turning point");
    turning.set_subtitle(&ui::escape(&e.turning_point));
    if let Some(time) = &e.turning_time {
        at(&turning, time);
    }
    list.append(&turning);
    for better in &e.better {
        let row = line(&better.advice, "dialog-warning-symbolic", "warning");
        at(&row, &better.time);
        list.append(&row);
    }
    for good in &e.done_well {
        list.append(&line(good, "object-select-symbolic", "success"));
    }
    content.append(&list);
    content.upcast()
}

/// "0:25" → 25 seconds.
fn parse_clock(time: &str) -> Option<f32> {
    let (m, s) = time.trim().split_once(':')?;
    Some(m.parse::<f32>().ok()? * 60.0 + s.parse::<f32>().ok()?)
}

/// What CS2's round clock shows at `tick`: "1:30", or "C4 0:32" once the bomb is planted.
fn round_clock(replay: &Replay, tick: f64) -> String {
    match replay.clock_at(tick) {
        Clock::Round(left) => clock(f64::from(left)),
        Clock::Bomb(left) => format!("C4 {}", clock(f64::from(left))),
    }
}

fn clock(seconds: f64) -> String {
    let s = seconds.max(0.0).floor() as i64;
    format!("{}:{:02}", s / 60, s % 60)
}

/// A map's radar images: one, or two for maps with two levels (Nuke,
/// Train, Vertigo).
pub(super) struct Level {
    pub(super) image: cairo::ImageSurface,
    /// The lower level: anything below this height is drawn on it.
    lower: Option<(cairo::ImageSurface, f32)>,
}

impl Level {
    pub(super) fn load(radar: &Radar) -> Result<Level> {
        Ok(Level {
            image: surface(&radar.image)?,
            lower: match &radar.lower {
                Some((path, split)) => Some((surface(path)?, *split)),
                None => None,
            },
        })
    }

    pub(super) fn has_lower(&self) -> bool {
        self.lower.is_some()
    }

    /// Whether height `z` is on the level shown.
    pub(super) fn shows(&self, z: f32, lower: bool) -> bool {
        self.lower.as_ref().is_none_or(|(_, split)| (z < *split) == lower)
    }

    /// The image of the level shown.
    pub(super) fn image(&self, lower: bool) -> &cairo::ImageSurface {
        match &self.lower {
            Some((surface, _)) if lower => surface,
            _ => &self.image,
        }
    }
}

struct Viewer {
    replay: Replay,
    radar: Radar,
    level: Rc<Level>,
    demo: PathBuf,
    focus: Option<u8>,
    /// Where playback is, in ticks.
    tick: Cell<f64>,
    playing: Cell<bool>,
    speed: Cell<f64>,
    last_frame: Cell<Option<i64>>,
    /// Showing the lower level (Nuke, Train, Vertigo).
    lower: Cell<bool>,
    /// View: zoom (1 = whole radar) and the radar pixel at the centre.
    zoom: Cell<f64>,
    center: Cell<(f64, f64)>,
    pointer: Cell<(f64, f64)>,
    area: gtk::DrawingArea,
    scale: gtk::Scale,
    time: gtk::Label,
    play: gtk::Button,
    /// Set while the timeline is moved by playback, not by the user.
    syncing: Cell<bool>,
    drag_start: RefCell<(f64, f64)>,
}

fn surface(path: &Path) -> Result<cairo::ImageSurface> {
    let texture = gdk::Texture::from_filename(path).with_context(|| format!("loading {}", path.display()))?;
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, texture.width(), texture.height())?;
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data()?;
        // GDK's default memory format is cairo's ARGB32 (premultiplied, native endian).
        texture.download(&mut data, stride);
    }
    surface.mark_dirty();
    Ok(surface)
}

impl Viewer {
    /// The viewer of a loaded round, at `time` into it, with `steamid`
    /// drawn larger. `level`: the map's radar images, if already decoded.
    fn new(data: ReplayData, level: Option<Rc<Level>>, steamid: u64, time: &str) -> Result<Rc<Self>> {
        let ReplayData { replay, radar, demo } = data;
        let level = match level {
            Some(level) => level,
            None => Rc::new(Level::load(&radar)?),
        };
        let start = f64::from(replay.tick_at(parse_clock(time).unwrap_or(0.0)));
        let length = replay.seconds_at(f64::from(replay.last_tick));
        let scale = gtk::Scale::with_range(gtk::Orientation::Horizontal, 0.0, length.max(1.0), 0.1);
        scale.set_hexpand(true);
        scale.set_draw_value(false);
        let focus = replay.player_index(steamid);
        for k in &replay.kills {
            let at = replay.seconds_at(f64::from(k.tick));
            let mine = Some(k.victim) == focus;
            scale.add_mark(at, gtk::PositionType::Bottom, mine.then_some("You died"));
        }
        let size = f64::from(level.image.width());
        let viewer = Rc::new(Viewer {
            focus,
            tick: Cell::new(start),
            playing: Cell::new(false),
            speed: Cell::new(1.0),
            last_frame: Cell::new(None),
            lower: Cell::new(false),
            zoom: Cell::new(1.0),
            center: Cell::new((size / 2.0, size / 2.0)),
            pointer: Cell::new((0.0, 0.0)),
            area: gtk::DrawingArea::builder().hexpand(true).vexpand(true).focusable(true).build(),
            scale,
            time: ui::styled("", &["numeric"]),
            play: gtk::Button::from_icon_name("media-playback-start-symbolic"),
            syncing: Cell::new(false),
            drag_start: RefCell::new((0.0, 0.0)),
            replay,
            radar,
            level,
            demo,
        });
        viewer.follow_level();
        viewer.sync();
        Ok(viewer)
    }

    fn widget(self: &Rc<Self>, why: &str) -> gtk::Widget {
        let content = ui::vbox(0);
        if !why.is_empty() {
            let note = ui::styled(why, &["dim-label"]);
            note.set_wrap(true);
            note.set_xalign(0.0);
            note.set_margin_start(16);
            note.set_margin_end(16);
            note.set_margin_bottom(8);
            content.append(&note);
        }

        // Weak in every handler on a widget the viewer owns: a strong one
        // would keep the viewer, its frames and its radar images alive for good.
        let v = Rc::downgrade(self);
        self.area.set_draw_func(move |area, cr, w, h| {
            if let Some(v) = v.upgrade() {
                v.draw(&area.pango_context(), cr, f64::from(w), f64::from(h));
            }
        });
        self.area.set_accessible_role(gtk::AccessibleRole::Img);
        self.area.update_property(&[gtk::accessible::Property::Label("Top-down replay of the round")]);
        self.gestures();
        let v = Rc::downgrade(self);
        self.area.add_tick_callback(move |_, clock| {
            let Some(v) = v.upgrade() else { return glib::ControlFlow::Break };
            v.advance(clock.frame_time());
            glib::ControlFlow::Continue
        });
        content.append(&self.area);

        let bar = ui::hbox(8);
        bar.set_margin_start(12);
        bar.set_margin_end(12);
        bar.set_margin_top(6);
        bar.set_margin_bottom(10);
        self.play.add_css_class("circular");
        self.play.set_tooltip_text(Some("Play (Space)"));
        self.play.set_valign(gtk::Align::Center);
        let v = Rc::downgrade(self);
        self.play.connect_clicked(move |_| {
            if let Some(v) = v.upgrade() {
                v.toggle();
            }
        });
        bar.append(&self.play);
        self.time.set_width_chars(7);
        self.time.set_tooltip_text(Some("Round clock, as in the game"));
        self.time.set_valign(gtk::Align::Center);
        bar.append(&self.time);
        let v = Rc::downgrade(self);
        self.scale.connect_value_changed(move |s| {
            let Some(v) = v.upgrade() else { return };
            if !v.syncing.get() {
                v.seek(f64::from(v.replay.live_tick) + s.value() * f64::from(v.replay.tickrate));
            }
        });
        bar.append(&self.scale);
        let speeds = gtk::DropDown::from_strings(&SPEEDS.map(|s| s.0));
        speeds.set_selected(2);
        speeds.set_valign(gtk::Align::Center);
        speeds.set_tooltip_text(Some("Playback speed"));
        let v = Rc::downgrade(self);
        speeds.connect_selected_notify(move |d| {
            if let Some(v) = v.upgrade() {
                v.speed.set(SPEEDS[d.selected() as usize].1);
            }
        });
        bar.append(&speeds);
        content.append(&bar);
        content.upcast()
    }

    /// Drag to pan, scroll to zoom at the pointer, double-click to see the whole map.
    fn gestures(self: &Rc<Self>) {
        let drag = gtk::GestureDrag::new();
        let v = Rc::downgrade(self);
        drag.connect_drag_begin(move |_, _, _| {
            let Some(v) = v.upgrade() else { return };
            *v.drag_start.borrow_mut() = v.center.get();
        });
        let v = Rc::downgrade(self);
        drag.connect_drag_update(move |_, dx, dy| {
            let Some(v) = v.upgrade() else { return };
            let (cx, cy) = *v.drag_start.borrow();
            let k = v.pixels_per_image_pixel(f64::from(v.area.width()), f64::from(v.area.height()));
            v.center.set((cx - dx / k, cy - dy / k));
            v.area.queue_draw();
        });
        self.area.add_controller(drag);

        let motion = gtk::EventControllerMotion::new();
        let v = Rc::downgrade(self);
        motion.connect_motion(move |_, x, y| {
            if let Some(v) = v.upgrade() {
                v.pointer.set((x, y));
            }
        });
        self.area.add_controller(motion);

        let scroll = gtk::EventControllerScroll::new(gtk::EventControllerScrollFlags::VERTICAL);
        let v = Rc::downgrade(self);
        scroll.connect_scroll(move |_, _, dy| {
            let Some(v) = v.upgrade() else { return glib::Propagation::Proceed };
            let before = v.to_image_from_screen(v.pointer.get());
            v.zoom.set((v.zoom.get() * 1.2_f64.powf(-dy)).clamp(1.0, MAX_ZOOM));
            let after = v.to_image_from_screen(v.pointer.get());
            let (cx, cy) = v.center.get();
            v.center.set((cx + before.0 - after.0, cy + before.1 - after.1));
            v.area.queue_draw();
            glib::Propagation::Stop
        });
        self.area.add_controller(scroll);

        let click = gtk::GestureClick::new();
        let v = Rc::downgrade(self);
        click.connect_pressed(move |_, n, _, _| {
            let Some(v) = v.upgrade() else { return };
            v.area.grab_focus();
            if n == 2 {
                let size = f64::from(v.level.image.width());
                v.zoom.set(1.0);
                v.center.set((size / 2.0, size / 2.0));
                v.area.queue_draw();
            }
        });
        self.area.add_controller(click);
    }

    fn toggle(&self) {
        let playing = !self.playing.get();
        if playing && self.tick.get() >= f64::from(self.replay.last_tick) {
            self.tick.set(f64::from(self.replay.first_tick));
        }
        self.playing.set(playing);
        self.last_frame.set(None);
        self.play.set_icon_name(if playing { "media-playback-pause-symbolic" } else { "media-playback-start-symbolic" });
        self.play.set_tooltip_text(Some(if playing { "Pause (Space)" } else { "Play (Space)" }));
        self.area.queue_draw();
    }

    fn seek(&self, tick: f64) {
        self.tick.set(tick.clamp(f64::from(self.replay.first_tick), f64::from(self.replay.last_tick)));
        self.follow_level();
        self.sync();
    }

    /// Move playback on by the time since the last frame.
    fn advance(&self, frame_time: i64) {
        if !self.playing.get() {
            return;
        }
        let elapsed = self.last_frame.replace(Some(frame_time)).map_or(0, |last| frame_time - last);
        let tick = self.tick.get() + elapsed as f64 / 1e6 * f64::from(self.replay.tickrate) * self.speed.get();
        if tick >= f64::from(self.replay.last_tick) {
            self.tick.set(f64::from(self.replay.last_tick));
            self.toggle();
        } else {
            self.tick.set(tick);
        }
        self.follow_level();
        self.sync();
    }

    /// Show the level the reviewed player is on.
    fn follow_level(&self) {
        let (Some(focus), Some((_, split))) = (self.focus, &self.level.lower) else { return };
        if let Some(me) = self.replay.states_at(self.tick.get()).iter().find(|s| s.player == focus) {
            self.lower.set(me.z < *split);
        }
    }

    /// Bring the timeline and clock up to date, and redraw.
    fn sync(&self) {
        let seconds = self.replay.seconds_at(self.tick.get());
        self.syncing.set(true);
        self.scale.set_value(seconds);
        self.syncing.set(false);
        self.time.set_label(&round_clock(&self.replay, self.tick.get()));
        self.area.queue_draw();
    }

    /// Screen pixels per radar image pixel, in a `w` × `h` view.
    fn pixels_per_image_pixel(&self, w: f64, h: f64) -> f64 {
        w.min(h) / f64::from(self.level.image.width()) * self.zoom.get()
    }

    fn to_image_from_screen(&self, (x, y): (f64, f64)) -> (f64, f64) {
        let (w, h) = (f64::from(self.area.width()), f64::from(self.area.height()));
        let k = self.pixels_per_image_pixel(w, h);
        let (cx, cy) = self.center.get();
        (cx + (x - w / 2.0) / k, cy + (y - h / 2.0) / k)
    }

    fn draw(&self, fonts: &pango::Context, cr: &cairo::Context, w: f64, h: f64) {
        let r = &self.replay;
        let now = self.tick.get();
        let seconds = |ticks: f64| ticks / f64::from(r.tickrate);
        let k = self.pixels_per_image_pixel(w, h);
        let (cx, cy) = self.center.get();
        let on_screen = |x: f32, y: f32| {
            let (ix, iy) = self.radar.to_image(x, y);
            (w / 2.0 + (f64::from(ix) - cx) * k, h / 2.0 + (f64::from(iy) - cy) * k)
        };
        let units = |u: f64| u / f64::from(self.radar.scale) * k;
        let lower = self.lower.get();
        // Things on the other level are drawn faint.
        let here = |z: f32| self.level.shows(z, lower);
        let faint = |z: f32| if here(z) { 1.0 } else { 0.3 };

        cr.set_source_rgb(0.08, 0.08, 0.09);
        let _ = cr.paint();
        let image = self.level.image(lower);
        let _ = cr.save();
        cr.translate(w / 2.0 - cx * k, h / 2.0 - cy * k);
        cr.scale(k, k);
        let _ = cr.set_source_surface(image, 0.0, 0.0);
        cr.source().set_filter(cairo::Filter::Good);
        let _ = cr.paint();
        let _ = cr.restore();

        // Smokes and fires on the ground.
        for (areas, radius, color) in [(&r.fires, FIRE_RADIUS, (0.95, 0.45, 0.15, 0.4)), (&r.smokes, SMOKE_RADIUS, (0.75, 0.75, 0.78, 0.6))] {
            for a in areas.iter().filter(|a| now >= f64::from(a.start) && now <= f64::from(a.end)) {
                let (x, y) = on_screen(a.x, a.y);
                cr.arc(x, y, units(radius), 0.0, TAU);
                cr.set_source_rgba(color.0, color.1, color.2, color.3 * faint(a.z));
                let _ = cr.fill();
            }
        }

        // Grenades in the air, with their trail, and a pop where flashes and HEs go off.
        for g in &r.grenades {
            let color = grenade_color(g.kind);
            if let Some((x, y, z)) = replay::grenade_at(g, now) {
                cr.set_line_width(1.5);
                cr.set_source_rgba(color.0, color.1, color.2, 0.5 * faint(z));
                for (i, p) in g.path.iter().take_while(|p| f64::from(p.0) <= now).enumerate() {
                    let (px, py) = on_screen(p.1, p.2);
                    if i == 0 { cr.move_to(px, py) } else { cr.line_to(px, py) }
                }
                let (sx, sy) = on_screen(x, y);
                cr.line_to(sx, sy);
                let _ = cr.stroke();
                cr.arc(sx, sy, 3.5, 0.0, TAU);
                cr.set_source_rgba(color.0, color.1, color.2, faint(z));
                let _ = cr.fill();
            } else if matches!(g.kind, GrenadeKind::Flash | GrenadeKind::He)
                && let Some(end) = g.path.last()
                && now > f64::from(end.0)
                && seconds(now - f64::from(end.0)) < POP_SECONDS
            {
                let t = seconds(now - f64::from(end.0)) / POP_SECONDS;
                let (x, y) = on_screen(end.1, end.2);
                cr.arc(x, y, units(60.0 + 200.0 * t), 0.0, TAU);
                cr.set_source_rgba(color.0, color.1, color.2, 0.6 * (1.0 - t) * faint(end.3));
                let _ = cr.fill();
            }
        }

        // The bomb once planted.
        if let Some(b) = r.bomb.iter().rfind(|b| f64::from(b.tick) <= now) {
            let (x, y) = on_screen(b.x, b.y);
            let color = if b.action == BombAction::Defused { (0.3, 0.8, 0.4) } else { (0.9, 0.2, 0.2) };
            cr.rectangle(x - 6.0, y - 6.0, 12.0, 12.0);
            cr.set_source_rgb(color.0, color.1, color.2);
            let _ = cr.fill_preserve();
            cr.set_source_rgb(0.0, 0.0, 0.0);
            cr.set_line_width(1.5);
            let _ = cr.stroke();
        }

        let states = r.states_at(now);
        let state_of = |player: u8, tick: f64| r.states_at(tick).into_iter().find(|s| s.player == player);

        // The dead, where they fell, and a line from their killer for a moment.
        for kill in r.kills.iter().filter(|kill| f64::from(kill.tick) <= now) {
            let (x, y) = on_screen(kill.x, kill.y);
            let color = side_color(r.players[usize::from(kill.victim)].side);
            let size = if Some(kill.victim) == self.focus { 7.0 } else { 5.0 };
            cr.set_line_width(if Some(kill.victim) == self.focus { 3.0 } else { 2.0 });
            cr.set_source_rgba(color.0, color.1, color.2, 0.85 * faint(kill.z));
            cr.move_to(x - size, y - size);
            cr.line_to(x + size, y + size);
            cr.move_to(x + size, y - size);
            cr.line_to(x - size, y + size);
            let _ = cr.stroke();
            let age = seconds(now - f64::from(kill.tick));
            if age < KILL_LINE_SECONDS
                && let Some(killer) = kill.killer.and_then(|k| state_of(k, f64::from(kill.tick)))
            {
                let (kx, ky) = on_screen(killer.x, killer.y);
                cr.set_source_rgba(1.0, 1.0, 1.0, 0.8 * (1.0 - age / KILL_LINE_SECONDS));
                cr.set_line_width(1.5);
                cr.move_to(kx, ky);
                cr.line_to(x, y);
                let _ = cr.stroke();
            }
        }

        // Shots as short tracers along the view.
        let tracer = TRACER_SECONDS * f64::from(r.tickrate);
        for shot in r.shots.iter().filter(|s| f64::from(s.tick) <= now && now - f64::from(s.tick) < tracer) {
            let Some(s) = states.iter().find(|s| s.player == shot.player) else { continue };
            let (x, y) = on_screen(s.x, s.y);
            let (dx, dy) = direction(s);
            cr.set_source_rgba(1.0, 0.95, 0.6, faint(s.z));
            cr.set_line_width(2.0);
            cr.move_to(x + dx * 10.0, y + dy * 10.0);
            cr.line_to(x + dx * 60.0, y + dy * 60.0);
            let _ = cr.stroke();
        }

        // Players, the reviewed one last so it is on top.
        let mut order: Vec<&State> = states.iter().collect();
        order.sort_by_key(|s| Some(s.player) == self.focus);
        for s in order {
            let player = &r.players[usize::from(s.player)];
            let me = Some(s.player) == self.focus;
            let (x, y) = on_screen(s.x, s.y);
            let alpha = faint(s.z);
            let radius = if me { 9.0 } else { 7.0 };
            let color = side_color(player.side);
            let (dx, dy) = direction(s);
            // View: a short wedge.
            cr.set_source_rgba(color.0, color.1, color.2, 0.35 * alpha);
            cr.move_to(x, y);
            let angle = dy.atan2(dx);
            cr.arc(x, y, radius + 16.0, angle - 0.35, angle + 0.35);
            cr.close_path();
            let _ = cr.fill();
            cr.arc(x, y, radius, 0.0, TAU);
            if s.blinded {
                cr.set_source_rgba(1.0, 1.0, 1.0, alpha);
            } else {
                cr.set_source_rgba(color.0, color.1, color.2, alpha);
            }
            let _ = cr.fill_preserve();
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.8 * alpha);
            cr.set_line_width(1.5);
            let _ = cr.stroke();
            if me {
                cr.arc(x, y, radius + 3.0, 0.0, TAU);
                cr.set_source_rgba(1.0, 1.0, 1.0, alpha);
                cr.set_line_width(2.0);
                let _ = cr.stroke();
            }
            // Health as a bar under the dot.
            let width = 22.0;
            cr.rectangle(x - width / 2.0, y + radius + 4.0, width, 3.0);
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.6 * alpha);
            let _ = cr.fill();
            cr.rectangle(x - width / 2.0, y + radius + 4.0, width * f64::from(s.health.clamp(0, 100)) / 100.0, 3.0);
            let health = if s.health > 50 { (0.4, 0.85, 0.4) } else if s.health > 20 { (0.95, 0.75, 0.2) } else { (0.95, 0.3, 0.25) };
            cr.set_source_rgba(health.0, health.1, health.2, alpha);
            let _ = cr.fill();
            let name: String = player.name.chars().take(14).collect();
            let label = match s.weapon {
                Some(weapon) if me || k > 1.5 => format!("{name} · {}", weapon_name(weapon)),
                _ => name,
            };
            text(fonts, cr, &label, x, y - radius - 4.0, me, alpha);
        }

        self.overlay(fonts, cr, &states, now, w);
    }

    /// Round clock and players alive at the top left, recent kills at the top right.
    fn overlay(&self, fonts: &pango::Context, cr: &cairo::Context, states: &[State], now: f64, w: f64) {
        let r = &self.replay;
        let alive = |side: Side| states.iter().filter(|s| r.players[usize::from(s.player)].side == side).count();
        let mut header = format!("{} · {} T vs {} CT", round_clock(r, now), alive(Side::T), alive(Side::Ct));
        if self.level.has_lower() {
            header.push_str(if self.lower.get() { " · lower level" } else { " · upper level" });
        }
        badge(fonts, cr, &header, 12.0, 12.0, 0.0);
        let recent = r.kills.iter().filter(|k| f64::from(k.tick) <= now && r.seconds_at(now) - r.seconds_at(f64::from(k.tick)) < 6.0);
        for (i, kill) in recent.collect::<Vec<_>>().iter().rev().take(5).enumerate() {
            let name = |p: u8| r.players[usize::from(p)].name.chars().take(16).collect::<String>();
            let killer = kill.killer.map_or_else(|| "World".to_string(), name);
            let line = format!(
                "{killer}  [{}{}]  {}",
                weapon_name(&kill.weapon),
                if kill.headshot { " HS" } else { "" },
                name(kill.victim)
            );
            badge(fonts, cr, &line, w - 12.0, 12.0 + i as f64 * 26.0, 1.0);
        }
    }
}

fn direction(s: &State) -> (f64, f64) {
    let yaw = f64::from(s.yaw).to_radians();
    // Screen y points down, game y points up.
    (yaw.cos(), -yaw.sin())
}

fn side_color(side: Side) -> (f64, f64, f64) {
    match side {
        Side::T => T_COLOR,
        Side::Ct => CT_COLOR,
    }
}

fn grenade_color(kind: GrenadeKind) -> (f64, f64, f64) {
    match kind {
        GrenadeKind::Flash => (1.0, 1.0, 1.0),
        GrenadeKind::Smoke => (0.7, 0.7, 0.75),
        GrenadeKind::He => (0.95, 0.3, 0.25),
        GrenadeKind::Fire => (0.95, 0.5, 0.15),
        GrenadeKind::Decoy => (0.6, 0.8, 0.6),
    }
}

/// The name the game shows ("m4a1_silencer" → "M4A1-S"), with short
/// names for grenades and knives.
pub(super) fn weapon_name(weapon: &str) -> String {
    match weapon {
        "inferno" => "Fire".into(),
        "hegrenade" => "HE".into(),
        "knife" | "knife_t" | "bayonet" => "Knife".into(),
        w if w.starts_with("knife") => "Knife".into(),
        w => cs2_analysis::weapons::display_name(w),
    }
}

/// A name over a player, centred and with a shadow so it reads on any part of the map.
fn text(fonts: &pango::Context, cr: &cairo::Context, s: &str, x: f64, bottom: f64, bold: bool, alpha: f64) {
    let layout = pango::Layout::new(fonts);
    layout.set_text(s);
    let attrs = pango::AttrList::new();
    attrs.insert(pango::AttrFloat::new_scale(if bold { 0.8 } else { 0.7 }));
    if bold {
        attrs.insert(pango::AttrInt::new_weight(pango::Weight::Bold));
    }
    layout.set_attributes(Some(&attrs));
    let (_, logical) = layout.pixel_extents();
    let (lx, ly) = (x - f64::from(logical.width()) / 2.0, bottom - f64::from(logical.height()));
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.8 * alpha);
    cr.move_to(lx + 1.0, ly + 1.0);
    pangocairo::functions::show_layout(cr, &layout);
    cr.set_source_rgba(1.0, 1.0, 1.0, alpha);
    cr.move_to(lx, ly);
    pangocairo::functions::show_layout(cr, &layout);
}

/// Text on a dark rounded box; `align` 0 puts `x` at its left edge, 1 at its right.
fn badge(fonts: &pango::Context, cr: &cairo::Context, s: &str, x: f64, y: f64, align: f64) {
    let layout = pango::Layout::new(fonts);
    layout.set_text(s);
    let attrs = pango::AttrList::new();
    attrs.insert(pango::AttrFloat::new_scale(0.85));
    attrs.insert(pango::AttrFontFeatures::new("tnum"));
    layout.set_attributes(Some(&attrs));
    let (_, logical) = layout.pixel_extents();
    let (tw, th) = (f64::from(logical.width()), f64::from(logical.height()));
    let (pad_x, pad_y) = (8.0, 3.0);
    let left = x - (tw + 2.0 * pad_x) * align;
    rounded(cr, left, y, tw + 2.0 * pad_x, th + 2.0 * pad_y, 6.0);
    cr.set_source_rgba(0.0, 0.0, 0.0, 0.65);
    let _ = cr.fill();
    cr.set_source_rgb(1.0, 1.0, 1.0);
    cr.move_to(left + pad_x, y + pad_y);
    pangocairo::functions::show_layout(cr, &layout);
}

fn rounded(cr: &cairo::Context, x: f64, y: f64, w: f64, h: f64, r: f64) {
    use std::f64::consts::FRAC_PI_2;
    cr.new_sub_path();
    cr.arc(x + w - r, y + r, r, -FRAC_PI_2, 0.0);
    cr.arc(x + w - r, y + h - r, r, 0.0, FRAC_PI_2);
    cr.arc(x + r, y + h - r, r, FRAC_PI_2, 2.0 * FRAC_PI_2);
    cr.arc(x + r, y + r, r, 2.0 * FRAC_PI_2, 3.0 * FRAC_PI_2);
    cr.close_path();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Draws one frame of a real replay to a PNG, to look at:
    ///
    ///     PREMTRACK_REPLAY="<db> <match id> <steamid> <round> <m:ss> <out.png>" \
    ///         cargo test -p prem-track-gui renders_a_replay_frame -- --ignored
    #[test]
    #[ignore]
    fn renders_a_replay_frame() -> Result<()> {
        let args = std::env::var("PREMTRACK_REPLAY").context("set PREMTRACK_REPLAY")?;
        let [db, match_id, steamid, round, time, out] = args.split(' ').collect::<Vec<_>>()[..] else {
            anyhow::bail!("PREMTRACK_REPLAY needs six values");
        };
        gtk::init()?;
        let moment = Moment {
            match_id: match_id.parse()?,
            steamid: steamid.parse()?,
            round: round.parse()?,
            time: time.into(),
            why: String::new(),
        };
        let viewer = Viewer::new(data::replay(Path::new(db), moment.match_id, moment.round)?, None, moment.steamid, &moment.time)?;
        let (w, h) = (900, 900);
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h)?;
        {
            let cr = cairo::Context::new(&surface)?;
            let fonts = pangocairo::functions::create_context(&cr);
            viewer.draw(&fonts, &cr, f64::from(w), f64::from(h));
        }
        let stride = surface.stride() as usize;
        let bytes = glib::Bytes::from(&surface.take_data().map_err(|e| anyhow::anyhow!("{e:?}"))?[..]);
        let texture = gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::B8g8r8a8Premultiplied, &bytes, stride);
        texture.save_to_png(out)?;
        Ok(())
    }

    #[test]
    fn clocks_read_and_print_as_minutes_and_seconds() {
        assert_eq!(parse_clock("0:25"), Some(25.0));
        assert_eq!(parse_clock("1:05"), Some(65.0));
        assert_eq!(parse_clock("25"), None);
        assert_eq!(clock(65.9), "1:05");
        assert_eq!(clock(-3.0), "0:00");
    }
}
