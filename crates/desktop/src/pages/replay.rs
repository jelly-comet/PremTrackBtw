//! A 2D replay of a match, round by round, on the map's radar: everyone's
//! position and view, shots, grenades, smokes, fires, kills and the bomb,
//! with play, pause and a timeline. Opened from a match page, or at a moment
//! a review points at. It can copy console commands that play the same moment
//! in CS2. A bar beside the map and a graph over the timeline show each
//! side's chance to win the round, with the moment it was lost. "Explain" tells
//! what happened in the round and what decided it, under the map: from the demo
//! alone, or by the model on this computer.

use std::cell::Cell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use cs2_analysis::replay::{self, BombAction, GrenadeKind, Replay, Side, State as Now};
use cs2_analysis::win::{self, Curve};
use cs2_cli::deaths::parse_clock;
use cs2_cli::explain::{self, Explanation};
use cs2_cli::maps::Radar;
use cs2_cli::recount;
use cs2_view::data::{self, ReplayDemo};
use cs2_view::format::map_name;
use gpui_kit::component::button::{Button, ButtonVariants as _, Toggle};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent};
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::{Disableable as _, Icon, IconName, IndexPath};

use crate::ai::{Panel, Text};
use crate::assets::Lucide;
use crate::prelude::*;
use crate::radar::{self, FIRE_RADIUS, Level, SMOKE_RADIUS};
use crate::state::{Load, State, Watch, background, load, toast};
use crate::chart;
use crate::ui::{self, Choice, Choices, Picker};

const T_COLOR: u32 = 0xebb54a;
const CT_COLOR: u32 = 0x5ea8ed;
const SPEEDS: [(&str, f64); 5] = [("0.25×", 0.25), ("0.5×", 0.5), ("1×", 1.0), ("2×", 2.0), ("4×", 4.0)];
/// How long a shot's tracer and a kill's line stay on screen, in seconds.
const TRACER_SECONDS: f64 = 0.12;
const KILL_LINE_SECONDS: f64 = 1.5;
const POP_SECONDS: f64 = 0.4;
/// Jump this far with the arrow keys, in seconds.
const STEP_SECONDS: f64 = 5.0;
const MAX_ZOOM: f32 = 8.0;
/// How wide the win-chance bar is, and how high its graph over the timeline.
const BAR_WIDTH: f32 = 40.0;
const GRAPH_HEIGHT: f32 = 48.0;
/// The explanation scrolls beyond this height, leaving room for the map.
const EXPLANATION_HEIGHT: Pixels = px(320.);

/// A demo opened for its rounds, with the map's radar images.
struct Opened {
    demo: Arc<ReplayDemo>,
    /// Every round has the same: none until the first was read.
    level: Level,
}

/// The explanation of the round shown.
enum Explained {
    /// Told from the demo, without a model.
    Told { told: Load<Arc<Explanation>>, _load: Task<()> },
    /// Written by the model, or offered to be.
    Coach(Entity<Panel<Explanation>>),
}

/// A round being shown.
struct Round {
    /// The demo it was read from.
    demo: PathBuf,
    replay: Replay,
    radar: Radar,
    level: Level,
    /// Who is drawn larger.
    focus: Option<u8>,
    /// Each side's chance to win through the round.
    curve: Curve,
}

impl Round {
    /// The side whose win chance rises upwards: the reviewed player's.
    fn ours(&self) -> Side {
        self.focus.map_or(Side::T, |i| self.replay.players[usize::from(i)].side)
    }

    /// The T side's chance as our side's.
    fn our_chance(&self, t: f64) -> f64 {
        if self.ours() == Side::T { t } else { 1.0 - t }
    }
}

/// What of a round is on screen.
#[derive(Clone, Copy)]
struct View {
    /// Where playback is, in ticks.
    tick: f64,
    /// Showing the lower level (Nuke, Train, Vertigo).
    lower: bool,
    /// 1 shows the whole radar, and the radar pixel at the centre.
    zoom: f32,
    center: (f32, f32),
}

/// What the pointer holds, from the press until the button is let go.
#[derive(Clone, Copy)]
enum Drag {
    /// The map, last seen at this point.
    Map(gpui_kit::Point<Pixels>),
    Timeline,
}

pub struct ReplayPage {
    state: Entity<State>,
    watch: Watch,
    /// Shared with the explanations, which read the demo too.
    slot: Arc<data::OpenDemo>,
    opened: Load<Arc<Opened>>,
    round: Option<Rc<Round>>,
    /// Why the round can't be shown.
    error: Option<SharedString>,
    /// Which round is shown, or is to be once the demo is open.
    number: i32,
    view: View,
    /// When the last frame was, while it plays.
    playing: Option<Instant>,
    /// Which of [`SPEEDS`].
    speed: usize,
    rounds: Picker<i32>,
    drag: Option<Drag>,
    map: Rc<Cell<Bounds<Pixels>>>,
    timeline: Rc<Cell<Bounds<Pixels>>>,
    /// The next copy is the command that follows the player.
    follow: bool,
    explanation: Option<Explained>,
    /// Whether explanations are the AI coach's: kept from round to round.
    by_coach: bool,
    focus: FocusHandle,
    _load: Task<()>,
    _pick: Subscription,
}

/// The number of a demo's last round.
fn last_round(opened: &Opened) -> i32 {
    i32::try_from(opened.demo.rounds()).unwrap_or(1).max(1)
}

fn choices(rounds: impl Iterator<Item = i32>) -> Choices<i32> {
    rounds.map(|round| Choice::new(format!("Round {round}"), round)).collect()
}

impl ReplayPage {
    pub fn new(state: Entity<State>, watch: Watch, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let number = watch.moment.as_ref().map_or(1, |m| m.round);
        let rounds = ui::picker(choices(number..=number), 0, window, cx);
        let pick = cx.subscribe_in(&rounds, window, |page, _, event: &SelectEvent<Choices<i32>>, window, cx| {
            let SelectEvent::Confirm(Some(round)) = event else { return };
            page.show(*round, "0:00", window, cx);
        });
        let slot: Arc<data::OpenDemo> = Arc::default();
        let (demo, db, id) = (slot.clone(), state.read(cx).db.clone(), watch.match_id);
        let read = background(cx, move || {
            let demo = data::opened(&demo, &db, id)?;
            let level = Level::load(&demo.round(1)?.radar)?;
            Ok(Opened { demo, level })
        });
        let focus = cx.focus_handle();
        focus.focus(window, cx);
        let load = cx.spawn_in(window, async move |page, cx| {
            let read = read.await;
            let _ = page.update_in(cx, |page: &mut ReplayPage, window, cx| {
                match read {
                    Ok(opened) => {
                        let all = choices(1..=last_round(&opened));
                        page.rounds.update(cx, |rounds, cx| rounds.set_items(all, window, cx));
                        page.opened = Load::Ready(opened);
                        let start = page.watch.moment.as_ref().map_or_else(|| "0:00".into(), |m| m.time.clone());
                        page.show(page.number, &start, window, cx);
                    }
                    Err(e) => page.opened = Load::Failed(e.0),
                }
                cx.notify();
            });
        });
        cx.on_release(|page, cx| {
            if let Load::Ready(opened) = &page.opened {
                opened.level.release(cx);
            }
        })
        .detach();
        ReplayPage {
            state,
            watch,
            slot,
            opened: Load::Loading,
            round: None,
            error: None,
            number,
            view: View { tick: 0.0, lower: false, zoom: 1.0, center: (0.0, 0.0) },
            playing: None,
            speed: 2,
            rounds,
            drag: None,
            map: Rc::default(),
            timeline: Rc::default(),
            follow: false,
            explanation: None,
            by_coach: false,
            focus,
            _load: load,
            _pick: pick,
        }
    }

    /// What the title bar says.
    pub fn title(&self) -> (SharedString, SharedString) {
        match &self.round {
            Some(round) => ("Replay".into(), map_name(&round.replay.map).into()),
            None => ("Replay".into(), "".into()),
        }
    }

    /// Show round `number` from `time` into it.
    fn show(&mut self, number: i32, time: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !matches!(self.opened, Load::Ready(_)) {
            return;
        }
        if self.number != number {
            self.number = number;
            if self.explanation.is_some() {
                self.explain(cx);
            }
        }
        let Load::Ready(opened) = &self.opened else { return };
        (self.round, self.error, self.playing, self.follow, self.drag) = (None, None, None, false, None);
        match opened.demo.round(number) {
            Ok(data) => {
                let size = opened.level.size();
                let tick = f64::from(data.replay.tick_at(parse_clock(time).unwrap_or(0.0)));
                self.view = View { tick, lower: false, zoom: 1.0, center: (size / 2.0, size / 2.0) };
                let focus = data.replay.player_index(self.watch.steamid);
                let curve = Curve::of(&data.replay, win::engine());
                self.round =
                    Some(Rc::new(Round { demo: data.demo, replay: data.replay, radar: data.radar, level: opened.level.clone(), focus, curve }));
                self.follow_level();
            }
            Err(e) => self.error = Some(format!("{e:#}").into()),
        }
        let row = usize::try_from(number - 1).unwrap_or(0);
        self.rounds.update(cx, |rounds, cx| rounds.set_selected_index(Some(IndexPath::default().row(row)), window, cx));
        self.focus.focus(window, cx);
        cx.notify();
    }

    /// The next or previous round, if there is one.
    fn step_round(&mut self, by: i32, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(opened) = &self.opened else { return };
        let to = (self.number + by).clamp(1, last_round(opened));
        if to != self.number {
            self.show(to, "0:00", window, cx);
        }
    }

    fn toggle(&mut self, cx: &mut Context<Self>) {
        let Some(round) = &self.round else { return };
        if self.playing.take().is_none() {
            if self.view.tick >= f64::from(round.replay.last_tick) {
                self.view.tick = f64::from(round.replay.first_tick);
            }
            self.playing = Some(Instant::now());
        }
        cx.notify();
    }

    fn seek(&mut self, tick: f64, cx: &mut Context<Self>) {
        let Some(round) = &self.round else { return };
        self.view.tick = tick.clamp(f64::from(round.replay.first_tick), f64::from(round.replay.last_tick));
        self.follow_level();
        cx.notify();
    }

    /// Jump by seconds.
    fn step(&mut self, seconds: f64, cx: &mut Context<Self>) {
        let Some(round) = &self.round else { return };
        self.seek(self.view.tick + seconds * f64::from(round.replay.tickrate), cx);
    }

    /// Jump to `time` into the round.
    fn jump(&mut self, time: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(round), Some(seconds)) = (&self.round, parse_clock(time)) {
            self.seek(f64::from(round.replay.tick_at(seconds)), cx);
            self.focus.focus(window, cx);
        }
    }

    /// Move playback on by the time since the last frame.
    fn advance(&mut self, window: &mut Window) {
        let (Some(last), Some(round)) = (self.playing, &self.round) else { return };
        let now = Instant::now();
        let end = f64::from(round.replay.last_tick);
        self.view.tick += (now - last).as_secs_f64() * f64::from(round.replay.tickrate) * SPEEDS[self.speed].1;
        if self.view.tick >= end {
            self.view.tick = end;
            self.playing = None;
        } else {
            self.playing = Some(now);
            window.request_animation_frame();
        }
        self.follow_level();
    }

    /// Show the level the reviewed player is on.
    fn follow_level(&mut self) {
        let Some(round) = &self.round else { return };
        let (Some(focus), Some((_, split))) = (round.focus, &round.level.lower) else { return };
        if let Some(me) = round.replay.states_at(self.view.tick).iter().find(|s| s.player == focus) {
            self.view.lower = me.z < *split;
        }
    }

    /// The radar pixel at a point of the window.
    fn image_at(&self, at: gpui_kit::Point<Pixels>, round: &Round) -> (f32, f32) {
        let (area, from) = (self.map.get(), at - self.map.get().center());
        let k = scale(area, round, self.view.zoom);
        (self.view.center.0 + from.x.as_f32() / k, self.view.center.1 + from.y.as_f32() / k)
    }

    /// Zoom at the pointer.
    fn zoom(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let Some(round) = self.round.clone() else { return };
        let notches = match event.delta {
            // A notch of the wheel is three lines.
            ScrollDelta::Lines(lines) => lines.y / 3.0,
            ScrollDelta::Pixels(pixels) => pixels.y.as_f32() / 40.0,
        };
        let before = self.image_at(event.position, &round);
        self.view.zoom = (self.view.zoom * 1.2_f32.powf(notches)).clamp(1.0, MAX_ZOOM);
        let after = self.image_at(event.position, &round);
        self.view.center.0 += before.0 - after.0;
        self.view.center.1 += before.1 - after.1;
        cx.stop_propagation();
        cx.notify();
    }

    /// Have what was pressed follow the pointer, wherever it goes.
    fn drag(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let (Some(drag), Some(round)) = (self.drag, &self.round) else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            self.drag = None;
            return;
        }
        match drag {
            Drag::Map(from) => {
                let k = scale(self.map.get(), round, self.view.zoom);
                self.view.center.0 -= (event.position.x - from.x).as_f32() / k;
                self.view.center.1 -= (event.position.y - from.y).as_f32() / k;
                self.drag = Some(Drag::Map(event.position));
                cx.notify();
            }
            Drag::Timeline => self.seek_to(event.position.x, cx),
        }
    }

    /// Jump to where `x` is on the timeline.
    fn seek_to(&mut self, x: Pixels, cx: &mut Context<Self>) {
        let Some(round) = self.round.clone() else { return };
        let (area, r) = (self.timeline.get(), &round.replay);
        let share = f64::from(((x - area.origin.x) / area.size.width).clamp(0.0, 1.0));
        let length = r.seconds_at(f64::from(r.last_tick)).max(1.0);
        self.seek(f64::from(r.live_tick) + share * length * f64::from(r.tickrate), cx);
    }

    /// Give the page the keyboard: its keys play and jump.
    pub fn focus(&self, window: &mut Window, cx: &mut App) {
        self.focus.focus(window, cx);
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            // On a button or a row, Space presses that.
            "space" if self.focus.is_focused(window) => self.toggle(cx),
            "left" => self.step(-STEP_SECONDS, cx),
            "right" => self.step(STEP_SECONDS, cx),
            "pageup" => self.step_round(-1, window, cx),
            "pagedown" => self.step_round(1, window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    /// Copy the command that plays the demo in CS2 from here; the next copy
    /// follows the player, once it plays.
    fn copy_command(&mut self, cx: &mut Context<Self>) {
        let Some(round) = &self.round else { return };
        let r = &round.replay;
        let name = round.focus.map(|i| r.players[usize::from(i)].name.clone());
        let (command, note) = match (&name, self.follow) {
            (Some(name), true) => {
                (Ok(cs2_cli::cs2::follow_command(name)), format!("Copied: paste it while the demo plays to watch {name}"))
            }
            _ => {
                let lead_in = f64::from(cs2_cli::cs2::LEAD_IN_SECONDS * r.tickrate);
                let note = match &name {
                    Some(_) => "Copied: paste it into CS2's console (~), then copy the follow command",
                    None => "Copied: paste it into CS2's console (~)",
                };
                (cs2_cli::cs2::play_command(&round.demo, (self.view.tick - lead_in) as i32), note.to_string())
            }
        };
        let note = match command {
            Ok(command) => {
                cx.write_to_clipboard(ClipboardItem::new_string(command));
                self.follow = name.is_some() && !self.follow;
                note
            }
            Err(e) => format!("Nothing copied: {e:#}"),
        };
        toast(&self.state, note, cx);
        cx.notify();
    }

    /// Explain the round shown: the demo does at once, the model only offers to.
    fn explain(&mut self, cx: &mut Context<Self>) {
        self.explanation = Some(if self.by_coach { Explained::Coach(self.coach(cx)) } else { self.told(cx) });
        cx.notify();
    }

    fn told(&self, cx: &mut Context<Self>) -> Explained {
        let (match_id, steamid, round) = (self.watch.match_id, self.watch.steamid, self.number);
        let (db, demo) = (self.state.read(cx).db.clone(), self.slot.clone());
        let read = background(cx, move || {
            let demo = data::opened(&demo, &db, match_id)?;
            recount::explain(demo.demo(), &data::open(&db)?, &cs2_cli::maps::default_dir()?, steamid, match_id, round)
        });
        // Another round asked for meanwhile drops this task.
        let _load = load(cx, read, |page, read, _| {
            if let Some(Explained::Told { told, .. }) = &mut page.explanation {
                *told = read;
            }
        });
        Explained::Told { told: Load::Loading, _load }
    }

    fn coach(&self, cx: &mut Context<Self>) -> Entity<Panel<Explanation>> {
        let (match_id, steamid, round) = (self.watch.match_id, self.watch.steamid, self.number);
        // Weak: writing goes on after the replay is closed, and a demo takes a lot of memory.
        let (db, demo) = (self.state.read(cx).db.clone(), Arc::downgrade(&self.slot));
        let page = cx.weak_entity();
        let text = Text {
            key: format!("round/{steamid}/{match_id}/{round}"),
            what: "explanation",
            offer: format!("Have round {round} explained"),
            button: "Explain",
            model: None,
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
            show: Rc::new(move |written, cx| explanation(&page, &written.answer, cx)),
        };
        let state = self.state.clone();
        cx.new(|cx| Panel::new(state, text, false, cx))
    }

    /// The explanation under the map, and who it is by.
    fn explained(&self, cx: &mut Context<Self>) -> Option<Div> {
        let told = match self.explanation.as_ref()? {
            Explained::Coach(panel) => panel.clone().into_any_element(),
            Explained::Told { told: Load::Loading, .. } => ui::boxed([ui::working("Reading the round…", None, cx)], cx).into_any_element(),
            Explained::Told { told: Load::Failed(why), .. } => ui::boxed([ui::warning("Couldn't explain the round", why.clone(), cx)], cx).into_any_element(),
            Explained::Told { told: Load::Ready(told), .. } => explanation(&cx.weak_entity(), told, cx),
        };
        let by = ui::segments("explained-by", [("From the demo", false), ("AI coach", true)], self.by_coach, |page: &mut Self, coach, cx| {
            page.by_coach = coach;
            page.explain(cx);
        }, cx);
        Some(v_flex().gap_3().child(h_flex().child(by)).child(told))
    }

    fn toolbar(&self, cx: &mut Context<Self>) -> Div {
        let shown = self.round.is_some();
        let last = match &self.opened {
            Load::Ready(opened) => last_round(opened),
            _ => 1,
        };
        let copy = if self.follow {
            ("Copy follow command", "Copy the command that watches this player")
        } else {
            ("Copy for CS2", "Copy console commands that play the demo in CS2 from where the replay is, through this player's eyes")
        };
        h_flex()
            .px_4()
            .py_2()
            .gap_2()
            .child(
                Button::new("previous")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronLeft)
                    .tooltip("Previous round (Page Up)")
                    .disabled(self.number <= 1)
                    .on_click(cx.listener(|page, _, window, cx| page.step_round(-1, window, cx))),
            )
            .child(div().w(px(130.)).child(Select::new(&self.rounds).small()))
            .child(
                Button::new("next")
                    .ghost()
                    .small()
                    .icon(IconName::ChevronRight)
                    .tooltip("Next round (Page Down)")
                    .disabled(self.number >= last)
                    .on_click(cx.listener(|page, _, window, cx| page.step_round(1, window, cx))),
            )
            .child(div().flex_1())
            .child(
                Toggle::new("explain")
                    .small()
                    .label("Explain")
                    .checked(self.explanation.is_some())
                    .tooltip("What happened in this round, what decided it and what you could have done")
                    .on_click(cx.listener(|page, on: &bool, _, cx| {
                        page.explanation = None;
                        if *on {
                            page.explain(cx);
                        }
                        cx.notify();
                    })),
            )
            .child(
                Button::new("copy")
                    .outline()
                    .small()
                    .icon(IconName::Copy)
                    .label(copy.0)
                    .tooltip(copy.1)
                    .disabled(!shown)
                    .on_click(cx.listener(|page, _, _, cx| page.copy_command(cx))),
            )
    }

    fn map(&self, round: Rc<Round>, cx: &mut Context<Self>) -> impl IntoElement {
        let (bounds, view) = (self.map.clone(), self.view);
        div()
            .id("map")
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .role(Role::Image)
            .aria_label("Top-down replay of the round")
            .child(canvas(move |area, _, _| bounds.set(area), move |area, _, window, cx| draw(&round, view, area, window, cx)).size_full())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|page, event: &MouseDownEvent, window, cx| {
                    page.focus.focus(window, cx);
                    page.drag = Some(Drag::Map(event.position));
                    if event.click_count == 2 {
                        // The whole map again.
                        if let Some(round) = &page.round {
                            let size = round.level.size();
                            (page.view.zoom, page.view.center) = (1.0, (size / 2.0, size / 2.0));
                            cx.notify();
                        }
                    }
                }),
            )
            .on_scroll(cx.listener(|page, event, _, cx| page.zoom(event, cx)))
    }

    /// The win chance now, as a bar filled from the bottom with our side's.
    fn chance_bar(&self, round: &Rc<Round>, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let ours = round.our_chance(round.curve.at(self.view.tick));
        let (side, other) = (round.ours(), round.ours().other());
        let label = |side: Side, chance: f64| {
            div().text_xs().font_semibold().font_features(ui::tnum()).text_color(rgb(side_color(side))).child(format!("{:.0}%", 100.0 * chance))
        };
        let shown = (100.0 * ours).round() / 100.0;
        let bar = canvas(
            |_, _, _| {},
            move |area, _, window, _| {
                window.paint_quad(fill(area, rgb(side_color(other))).corner_radii(px(4.)));
                let top = area.bottom() - area.size.height * ours as f32;
                let filled = Bounds::from_corners(point(area.left(), top), area.bottom_right());
                window.paint_quad(fill(filled, rgb(side_color(side))).corner_radii(px(4.)));
                let even = Bounds::new(point(area.left(), area.center().y - px(1.)), size(area.size.width, px(2.)));
                window.paint_quad(fill(even, black().opacity(0.6)));
            },
        );
        v_flex()
            .id("win-chance")
            .w(px(BAR_WIDTH))
            .flex_none()
            .py_2()
            .gap_1()
            .items_center()
            .role(Role::Image)
            .aria_label(format!("Win chance: {} {:.0}%, {} {:.0}%", side.short(), 100.0 * shown, other.short(), 100.0 * (1.0 - shown)))
            .tooltip(ui::tooltip(format!("Each side's chance to win the round from here. It goes by {}.", win::engine().basis())))
            .text_color(cx.theme().foreground)
            .child(label(other, 1.0 - shown))
            .child(bar.w(px(16.)).flex_1())
            .child(label(side, shown))
    }

    /// Where the round was lost, which jumps there.
    fn lost(&self, round: &Rc<Round>, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (r, lost) = (&round.replay, round.curve.lost?);
        let when = match r.clock_at(f64::from(lost.tick)).to_string() {
            bomb if bomb.starts_with("C4 ") => format!("{} on the bomb timer", &bomb[3..]),
            round => round,
        };
        let name = |i: u8| r.players[usize::from(i)].name.chars().take(16).collect::<String>();
        let what = win::what_happened(r, &lost, name);
        let what = if what.is_empty() { String::new() } else { format!(": {what}") };
        let fell = format!("from {:.0}% to {:.0}%", 100.0 * lost.before, 100.0 * lost.after);
        let (side, about) = match lost.had_even {
            true => (format!("{} lost the round at {when}", lost.side.short()), "After this they never had an even chance again. Click to go there."),
            false => (format!("{} never had an even chance; their biggest fall was at {when}", lost.side.short()), "Click to go there."),
        };
        let line = h_flex()
            .px_4()
            .py_1()
            .gap_2()
            .text_sm()
            .child(Icon::new(Lucide::Zap).small().text_color(rgb(side_color(lost.side))))
            .child(div().min_w_0().child(format!("{side}, {fell}{what}")));
        // A little before it, to see it come.
        let to = f64::from(lost.from) - f64::from(r.tickrate);
        let line = ui::clickable("lost", line, cx).tooltip(ui::tooltip(about)).on_click(cx.listener(move |page, _, window, cx| {
            page.seek(to, cx);
            page.focus.focus(window, cx);
        }));
        Some(ui::keyboard(line, cx))
    }

    /// Hears of the pointer in the whole window: an element's own handlers stop
    /// at its edge.
    fn follow_pointer(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let page = cx.weak_entity();
        canvas(
            |_, _, _| {},
            move |_, _, window, _| {
                let moved = page.clone();
                window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = moved.update(cx, |page, cx| page.drag(event, cx));
                    }
                });
                window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                    if phase.capture() {
                        let _ = page.update(cx, |page, _| page.drag = None);
                    }
                });
            },
        )
        .size_0()
    }

    /// Play, the clock, the timeline with everyone's deaths, and the speed.
    fn controls(&self, round: &Rc<Round>, cx: &mut Context<Self>) -> Div {
        let r = &round.replay;
        let play = Button::new("play")
            .primary()
            .small()
            .icon(if self.playing.is_some() { Lucide::Pause } else { Lucide::Play })
            .tooltip(if self.playing.is_some() { "Pause (Space)" } else { "Play (Space)" })
            .on_click(cx.listener(|page, _, window, cx| {
                page.toggle(cx);
                page.focus.focus(window, cx);
            }));
        let clock = div()
            .id("clock")
            .w(px(56.))
            .whitespace_nowrap()
            .text_sm()
            .text_right()
            .font_features(ui::tnum())
            .tooltip(ui::tooltip("Round clock, as in the game"))
            .child(r.clock_at(self.view.tick).to_string());
        let length = r.seconds_at(f64::from(r.last_tick)).max(1.0);
        let done = (r.seconds_at(self.view.tick) / length) as f32;
        let deaths: Vec<(f32, bool)> =
            r.kills.iter().map(|k| ((r.seconds_at(f64::from(k.tick)) / length) as f32, Some(k.victim) == round.focus)).collect();
        let bounds = self.timeline.clone();
        let share = move |r: &Replay, tick: i32| (r.seconds_at(f64::from(tick)) / length) as f32;
        let graph: Vec<(f32, f32)> = round.curve.points.iter().map(|&(tick, t)| (share(r, tick), round.our_chance(t) as f32)).collect();
        let lost = round.curve.lost.map(|l| (share(r, l.tick), round.our_chance(round.curve.at(f64::from(l.tick))) as f32, l.side));
        let (ours, theirs) = (round.ours(), round.ours().other());
        let (track, filled, mine, other) = (cx.theme().secondary, cx.theme().foreground, cx.theme().red, cx.theme().muted_foreground);
        let timeline = canvas(
            move |area, _, _| bounds.set(area),
            move |area, _, window, _| {
                let middle = area.origin.y + px(GRAPH_HEIGHT + 14.);
                let at = |share: f32| area.origin.x + area.size.width * share.clamp(0.0, 1.0);
                // The graph: our side's share from below, the other's from above.
                let y = |chance: f32| area.top() + px(4. + (GRAPH_HEIGHT - 4.) * (1.0 - chance));
                let line: Vec<_> = graph.iter().map(|&(share, chance)| point(at(share), y(chance))).collect();
                if let (Some(first), Some(last)) = (line.first(), line.last()) {
                    for (edge, side) in [(y(0.0), ours), (y(1.0), theirs)] {
                        let mut path = PathBuilder::fill();
                        path.move_to(point(first.x, edge));
                        for p in &line {
                            path.line_to(*p);
                        }
                        path.line_to(point(last.x, edge));
                        path.close();
                        if let Ok(path) = path.build() {
                            window.paint_path(path, Hsla::from(rgb(side_color(side))).opacity(0.35));
                        }
                    }
                }
                chart::line(window, &[point(area.left(), y(0.5)), point(area.right(), y(0.5))], 1.0, other.opacity(0.5), Some([3.0, 3.0]));
                chart::line(window, &line, 1.5, filled, None);
                if let Some((share, chance, side)) = lost {
                    chart::line(window, &[point(at(share), y(1.0)), point(at(share), y(0.0))], 1.5, mine, None);
                    chart::dot(window, point(at(share), y(chance)), 5.0, rgb(side_color(side)).into(), None);
                    chart::dot(window, point(at(share), y(chance)), 5.0, mine, Some(1.5));
                }
                chart::line(window, &[point(at(done), y(1.0)), point(at(done), middle)], 1.0, filled, None);
                let bar = |to: Pixels| Bounds::from_corners(point(area.left(), middle - px(2.)), point(to, middle + px(2.)));
                window.paint_quad(fill(bar(area.right()), track).corner_radii(px(2.)));
                window.paint_quad(fill(bar(at(done)), filled).corner_radii(px(2.)));
                for (share, me) in deaths {
                    let (w, h) = if me { (3., 10.) } else { (2., 6.) };
                    let mark = Bounds::new(point(at(share) - px(w / 2.), middle + px(6.)), size(px(w), px(h)));
                    window.paint_quad(fill(mark, if me { mine } else { other }));
                }
                chart::dot(window, point(at(done), middle), 6.0, filled, None);
            },
        )
        .size_full();
        let timeline = div()
            .id("timeline")
            .flex_1()
            .h(px(GRAPH_HEIGHT + 32.))
            .cursor_pointer()
            .role(Role::Slider)
            .aria_label("Where the replay is in the round")
            .tooltip(ui::tooltip(format!(
                "Win chance through the round, {} from below. The red line is where it was lost. Deaths are marked, yours in red.",
                round.ours().short()
            )))
            .child(timeline)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|page, event: &MouseDownEvent, _, cx| {
                    page.drag = Some(Drag::Timeline);
                    page.seek_to(event.position.x, cx);
                }),
            );
        let speeds = TabBar::new("speed").segmented().xsmall().selected_index(self.speed).children(SPEEDS.map(|s| s.0)).on_click(
            cx.listener(|page, i: &usize, window, cx| {
                page.speed = *i;
                page.focus.focus(window, cx);
                cx.notify();
            }),
        );
        h_flex().px_4().py_2().gap_3().child(play).child(clock).child(timeline).child(speeds)
    }
}

impl Render for ReplayPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.advance(window);
        let body = match (&self.opened, &self.round, &self.error) {
            (Load::Failed(why), ..) | (_, _, Some(why)) => v_flex().flex_1().child(ui::error_page(why, cx)),
            (_, Some(round), _) => {
                let round = round.clone();
                let controls = self.controls(&round, cx);
                let (bar, lost) = (self.chance_bar(&round, cx), self.lost(&round, cx));
                let map = h_flex().flex_1().min_h_0().w_full().items_stretch().child(bar).child(self.map(round, cx));
                v_flex().flex_1().min_h_0().child(map).child(controls).children(lost.map(|lost| div().pb_2().child(lost)))
            }
            _ => v_flex().flex_1().items_center().justify_center().gap_3().child(div().h(px(40.)).child(ui::spinner_page())).child(ui::dim("Loading the demo…", cx)),
        };
        // The note is about the moment opened, not about the round after it.
        let why = self.watch.moment.as_ref().filter(|m| m.round == self.number && !m.why.is_empty()).map(|m| m.why.clone());
        v_flex()
            .id("replay")
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .child(self.toolbar(cx))
            .children(why.map(|why| ui::dim(why, cx).px_4().pb_2()))
            .child(body)
            .child(self.follow_pointer(cx))
            .children(self.explained(cx).map(|explained| {
                div()
                    .flex_none()
                    .max_h(EXPLANATION_HEIGHT)
                    .border_t_1()
                    .border_color(cx.theme().border)
                    .child(div().max_h(EXPLANATION_HEIGHT).overflow_y_scrollbar().child(div().p_4().child(explained)))
            }))
    }
}

/// What there is to say about a round. The times jump there in the replay.
fn explanation(page: &WeakEntity<ReplayPage>, e: &Explanation, cx: &mut App) -> AnyElement {
    let at = |i: usize, row: AnyElement, time: Option<&String>, cx: &App| {
        // The model's time may not be one.
        let Some(time) = time.filter(|time| parse_clock(time).is_some()).cloned() else { return row };
        let page = page.clone();
        let row = ui::clickable(("moment", i), row, cx)
            .tooltip(ui::tooltip("Show this moment"))
            .on_click(move |_, window, cx| {
                let _ = page.update(cx, |page, cx| page.jump(&time, window, cx));
            });
        ui::keyboard(row, cx)
    };
    let turning = ui::row("Turning point", Some(e.turning_point.clone().into()), div(), cx);
    let turning = ui::with_icon(Lucide::Zap, cx.theme().blue, turning);
    let mut rows = vec![at(0, turning, e.turning_time.as_ref(), cx)];
    rows.extend(e.better.iter().enumerate().map(|(i, b)| at(i + 1, ui::warning_line(&b.advice, cx), Some(&b.time), cx)));
    rows.extend(e.in_fairness.iter().map(|text| ui::line(text, Lucide::Scale, cx.theme().muted_foreground, cx)));
    rows.extend(e.done_well.iter().map(|text| ui::good_line(text, cx)));
    v_flex().gap_3().child(ui::paragraph(&e.what_happened)).child(ui::boxed(rows, cx)).into_any_element()
}

/// Screen pixels per radar image pixel.
fn scale(area: Bounds<Pixels>, round: &Round, zoom: f32) -> f32 {
    area.size.width.min(area.size.height).as_f32() / round.level.size() * zoom
}

fn draw(round: &Round, view: View, area: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let r = &round.replay;
    let now = view.tick;
    let seconds = |ticks: f64| ticks / f64::from(r.tickrate);
    let k = scale(area, round, view.zoom);
    let middle = area.center();
    let place = |ix: f32, iy: f32| middle + point(px((ix - view.center.0) * k), px((iy - view.center.1) * k));
    let on_screen = |x: f32, y: f32| {
        let (ix, iy) = round.radar.to_image(x, y);
        place(ix, iy)
    };
    let offset = |x: f32, y: f32| point(px(x), px(y));
    let units = |u: f32| u / round.radar.scale * k;
    // Things on the other level are drawn faint.
    let faint = |z: f32| if round.level.shows(z, view.lower) { 1.0 } else { 0.3 };
    let color = |hex: u32, alpha: f32| Hsla::from(rgb(hex)).opacity(alpha);

    window.paint_quad(fill(area, rgb(0x141417)));
    let side = px(round.level.size() * k);
    radar::paint(window, Bounds::new(place(0.0, 0.0), size(side, side)), round.level.image(view.lower));

    // Smokes and fires on the ground.
    for (areas, radius, hex, alpha) in [(&r.fires, FIRE_RADIUS, 0xf27326, 0.4), (&r.smokes, SMOKE_RADIUS, 0xbfbfc7, 0.6)] {
        for a in areas.iter().filter(|a| now >= f64::from(a.start) && now <= f64::from(a.end)) {
            chart::dot(window, on_screen(a.x, a.y), units(radius), color(hex, alpha * faint(a.z)), None);
        }
    }

    // Grenades in the air, with their trail, and a pop where flashes and HEs go off.
    for g in &r.grenades {
        let hex = grenade_color(g.kind);
        if let Some((x, y, z)) = replay::grenade_at(g, now) {
            let at = on_screen(x, y);
            let mut trail: Vec<_> = g.path.iter().take_while(|p| f64::from(p.0) <= now).map(|p| on_screen(p.1, p.2)).collect();
            trail.push(at);
            chart::line(window, &trail, 1.5, color(hex, 0.5 * faint(z)), None);
            chart::dot(window, at, 3.5, color(hex, faint(z)), None);
        } else if matches!(g.kind, GrenadeKind::Flash | GrenadeKind::He)
            && let Some(end) = g.path.last()
            && now > f64::from(end.0)
            && seconds(now - f64::from(end.0)) < POP_SECONDS
        {
            let t = (seconds(now - f64::from(end.0)) / POP_SECONDS) as f32;
            chart::dot(window, on_screen(end.1, end.2), units(60.0 + 200.0 * t), color(hex, 0.6 * (1.0 - t) * faint(end.3)), None);
        }
    }

    // The bomb once planted.
    if let Some(b) = r.bomb.iter().rfind(|b| f64::from(b.tick) <= now) {
        let hex = if b.action == BombAction::Defused { 0x4dcc66 } else { 0xe63333 };
        let bomb = Bounds::new(on_screen(b.x, b.y) - offset(6.0, 6.0), size(px(12.), px(12.)));
        window.paint_quad(fill(bomb, rgb(hex)).border_widths(px(1.5)).border_color(black()));
    }

    let states = r.states_at(now);
    let state_of = |player: u8, tick: f64| r.states_at(tick).into_iter().find(|s| s.player == player);

    // The dead, where they fell, and a line from their killer for a moment.
    for kill in r.kills.iter().filter(|kill| f64::from(kill.tick) <= now) {
        let at = on_screen(kill.x, kill.y);
        let me = Some(kill.victim) == round.focus;
        let (reach, width) = if me { (7.0, 3.0) } else { (5.0, 2.0) };
        chart::cross(window, at, reach, width, color(side_color(r.players[usize::from(kill.victim)].side), 0.85 * faint(kill.z)));
        let age = seconds(now - f64::from(kill.tick));
        if age < KILL_LINE_SECONDS
            && let Some(killer) = kill.killer.and_then(|k| state_of(k, f64::from(kill.tick)))
        {
            let fading = 0.8 * (1.0 - age / KILL_LINE_SECONDS) as f32;
            chart::line(window, &[on_screen(killer.x, killer.y), at], 1.5, color(0xffffff, fading), None);
        }
    }

    // Shots as short tracers along the view.
    let tracer = TRACER_SECONDS * f64::from(r.tickrate);
    for shot in r.shots.iter().filter(|s| f64::from(s.tick) <= now && now - f64::from(s.tick) < tracer) {
        let Some(s) = states.iter().find(|s| s.player == shot.player) else { continue };
        let (at, (dx, dy)) = (on_screen(s.x, s.y), direction(s));
        let line = [at + offset(dx * 10.0, dy * 10.0), at + offset(dx * 60.0, dy * 60.0)];
        chart::line(window, &line, 2.0, color(0xfff299, faint(s.z)), None);
    }

    // Players, the reviewed one last so it is on top.
    let mut order: Vec<&Now> = states.iter().collect();
    order.sort_by_key(|s| Some(s.player) == round.focus);
    for s in order {
        let player = &r.players[usize::from(s.player)];
        let me = Some(s.player) == round.focus;
        let at = on_screen(s.x, s.y);
        let alpha = faint(s.z);
        let radius = if me { 9.0 } else { 7.0 };
        let hex = side_color(player.side);
        // View: a short wedge.
        let (dx, dy) = direction(s);
        let angle = dy.atan2(dx);
        let mut wedge = vec![at];
        wedge.extend((-4..=4).map(|step| {
            let a = angle + 0.35 * step as f32 / 4.0;
            at + offset(a.cos() * (radius + 16.0), a.sin() * (radius + 16.0))
        }));
        chart::polygon(window, &wedge, color(hex, 0.35 * alpha));
        if me {
            chart::dot(window, at, radius + 4.0, color(0xffffff, alpha), Some(2.0));
        }
        chart::dot(window, at, radius + 0.75, color(0x000000, 0.8 * alpha), None);
        chart::dot(window, at, radius - 0.75, color(if s.blinded { 0xffffff } else { hex }, alpha), None);
        // Health as a bar under the dot.
        const BAR: f32 = 22.0;
        let bar = |width: f32| Bounds::new(at + offset(-BAR / 2.0, radius + 4.0), size(px(width), px(3.)));
        window.paint_quad(fill(bar(BAR), color(0x000000, 0.6 * alpha)));
        let health = if s.health > 50 { 0x66d966 } else if s.health > 20 { 0xf2bf33 } else { 0xf24d40 };
        window.paint_quad(fill(bar(BAR * s.health.clamp(0, 100) as f32 / 100.0), color(health, alpha)));
        let name: String = player.name.chars().take(14).collect();
        let label = match s.weapon {
            Some(weapon) if me || k > 1.5 => format!("{name} · {}", weapon_name(weapon)),
            _ => name,
        };
        text(&label, at - offset(0.0, radius + 4.0), me, alpha, window, cx);
    }

    // Round clock and players alive at the top left, recent kills at the top right.
    let alive = |side: Side| states.iter().filter(|s| r.players[usize::from(s.player)].side == side).count();
    let mut header = format!("{} · {} T vs {} CT", r.clock_at(now), alive(Side::T), alive(Side::Ct));
    if round.level.lower.is_some() {
        header.push_str(if view.lower { " · lower level" } else { " · upper level" });
    }
    badge(&header, area.origin + offset(12.0, 12.0), false, window, cx);
    let recent = r.kills.iter().filter(|k| f64::from(k.tick) <= now && r.seconds_at(now) - r.seconds_at(f64::from(k.tick)) < 6.0);
    for (i, kill) in recent.collect::<Vec<_>>().iter().rev().take(5).enumerate() {
        let name = |p: u8| r.players[usize::from(p)].name.chars().take(16).collect::<String>();
        let killer = kill.killer.map_or_else(|| "World".to_string(), name);
        let headshot = if kill.headshot { " HS" } else { "" };
        let line = format!("{killer}  [{}{headshot}]  {}", weapon_name(&kill.weapon), name(kill.victim));
        badge(&line, area.top_right() + offset(-12.0, 12.0 + i as f32 * 28.0), true, window, cx);
    }
}

fn direction(s: &Now) -> (f32, f32) {
    let yaw = s.yaw.to_radians();
    // Screen y points down, game y points up.
    (yaw.cos(), -yaw.sin())
}

pub(super) fn side_color(side: Side) -> u32 {
    match side {
        Side::T => T_COLOR,
        Side::Ct => CT_COLOR,
    }
}

fn grenade_color(kind: GrenadeKind) -> u32 {
    match kind {
        GrenadeKind::Flash => 0xffffff,
        GrenadeKind::Smoke => 0xb3b3bf,
        GrenadeKind::He => 0xf24d40,
        GrenadeKind::Fire => 0xf28026,
        GrenadeKind::Decoy => 0x99cc99,
    }
}

/// The name the game shows ("m4a1_silencer" → "M4A1-S"), with short
/// names for grenades and knives.
pub fn weapon_name(weapon: &str) -> String {
    match weapon {
        "inferno" => "Fire".into(),
        "hegrenade" => "HE".into(),
        "knife" | "knife_t" | "bayonet" => "Knife".into(),
        w if w.starts_with("knife") => "Knife".into(),
        w => cs2_analysis::weapons::display_name(w),
    }
}

/// A name over a player, centred and with a shadow so it reads on any part of the map.
pub(super) fn text(s: &str, bottom: gpui_kit::Point<Pixels>, bold: bool, alpha: f32, window: &mut Window, cx: &mut App) {
    let height = px(15.);
    let size = if bold { 12.0 } else { 11.0 };
    for (shift, color) in [(px(1.), black().opacity(0.8 * alpha)), (px(0.), white().opacity(alpha))] {
        let line = chart::shaped(s, size, bold, color, window);
        let origin = point(bottom.x - line.width() / 2., bottom.y - height) + point(shift, shift);
        let _ = line.paint(origin, height, TextAlign::Left, None, window, cx);
    }
}

/// Text on a dark rounded box, with `corner` its top left, or its top right.
fn badge(s: &str, corner: gpui_kit::Point<Pixels>, right: bool, window: &mut Window, cx: &mut App) {
    let line = chart::shaped(s, 12.5, false, white(), window);
    let (width, height) = (line.width() + px(16.), px(24.));
    let left = if right { corner.x - width } else { corner.x };
    let area = Bounds::new(point(left, corner.y), size(width, height));
    window.paint_quad(fill(area, black().opacity(0.65)).corner_radii(px(6.)));
    let _ = line.paint(area.origin + point(px(8.), px(4.)), px(16.), TextAlign::Left, None, window, cx);
}
