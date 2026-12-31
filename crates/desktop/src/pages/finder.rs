//! On the Maps page: pick a spot on the radar and get throws for it (see
//! [`cs2_cli::finder`]).

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use cs2_analysis::thrown::Kind;
use cs2_cli::finder::{self, LineUp, LineUps, MOST, Move, Place, Query};
use cs2_cli::maps::Radar;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{Select, SelectEvent};

use crate::chart;
use crate::prelude::*;
use crate::radar::{self, FIRE_RADIUS, Level, SMOKE_RADIUS};
use crate::state::State;
use crate::ui::{self, Choice, Choices, Picker};

/// The map is at most this wide and high.
const MAP: Pixels = px(620.);
/// The list scrolls beyond this height.
const LIST: Pixels = px(330.);
/// The picked throw, and the others.
const PICKED: u32 = 0xff7a3d;
const OTHERS: u32 = 0xffffff;

/// What a click on the map picks.
#[derive(Clone, Copy, PartialEq)]
enum Click {
    Target,
    Stand,
}

pub struct Finder {
    state: Entity<State>,
    throws: Arc<LineUps>,
    radar: Radar,
    level: Level,
    lower: bool,
    click: Click,
    /// Its places are on the level that was shown when they were picked.
    query: Query,
    /// The throws found, best first, and which of them is picked.
    found: Vec<usize>,
    picked: usize,
    /// The view a smoke should close. Made when first drawn: it needs the window.
    view: Option<Picker<Option<[u8; 2]>>>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
    _events: Vec<Subscription>,
}

impl Finder {
    pub fn new(state: Entity<State>, throws: Arc<LineUps>, radar: Radar, level: Level, cx: &mut Context<Self>) -> Self {
        // The graphics card keeps the pictures until told otherwise.
        cx.on_release(|finder, cx| finder.level.release(cx)).detach();
        Finder {
            state,
            throws,
            radar,
            level,
            lower: false,
            click: Click::Target,
            query: Query { kind: Kind::Smoke, to: None, from: None, between: None, how: None, level: None },
            found: Vec::new(),
            picked: 0,
            view: None,
            bounds: Rc::default(),
            _events: Vec::new(),
        }
    }

    /// The level the map shows, if it has two.
    fn shown(&self) -> Option<finder::Level> {
        self.level.lower.as_ref().map(|(_, split)| finder::Level { split: f64::from(*split), lower: self.lower })
    }

    /// Look again, after something about the question changed.
    fn update(&mut self, cx: &mut Context<Self>) {
        self.query.level = self.shown();
        self.found = self.throws.search(&self.query);
        self.picked = 0;
        cx.notify();
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        (self.query.to, self.query.from, self.query.between) = (None, None, None);
        if let Some(picker) = &self.view {
            picker.update(cx, |picker, cx| picker.set_selected_value(&None, window, cx));
        }
        self.update(cx);
    }

    /// The spot on the map under the pointer.
    fn pick(&mut self, pointer: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
        let bounds = self.bounds.get();
        let k = self.level.size() / bounds.size.width.as_f32();
        let at = pointer - bounds.origin;
        let (x, y) = self.radar.to_game(at.x.as_f32() * k, at.y.as_f32() * k);
        let spot = Some(Place { at: [f64::from(x), f64::from(y)], level: self.shown() });
        match self.click {
            Click::Target => self.query.to = spot,
            Click::Stand => self.query.from = spot,
        }
        self.update(cx);
    }

    fn throw(&self, i: usize) -> &LineUp {
        self.throws.get(self.query.kind, self.found[i])
    }

    /// The select for the view, made the first time.
    fn view(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Picker<Option<[u8; 2]>> {
        if let Some(picker) = &self.view {
            return picker.clone();
        }
        let choices: Choices<Option<[u8; 2]>> = std::iter::once(Choice::new("Any view", None))
            .chain(self.throws.closed().into_iter().map(|(name, places)| Choice::new(name, Some(places))))
            .collect();
        let picker = ui::picker(choices, 0, window, cx);
        self._events.push(cx.subscribe(&picker, |finder, _, event: &SelectEvent<Choices<Option<[u8; 2]>>>, cx| {
            let SelectEvent::Confirm(picked) = event;
            finder.query.between = picked.flatten();
            // Any smoke that closes it, wherever it lands; a click after this narrows it down.
            if finder.query.between.is_some() {
                finder.query.to = None;
            }
            finder.update(cx);
            // With a place to stand, both levels were looked at.
            if finder.query.between.is_some() && finder.query.from.is_none() && finder.found.is_empty() && finder.level.lower.is_some() {
                // Its smokes land on the other level.
                finder.lower = !finder.lower;
                finder.update(cx);
            }
        }));
        self.view = Some(picker.clone());
        picker
    }

    fn filters(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Div {
        let kinds = [("Smokes", Kind::Smoke), ("Flashes", Kind::Flash), ("Molotovs", Kind::Fire)];
        let kinds = ui::segments("grenades", kinds, self.query.kind, |finder: &mut Finder, kind, cx| {
            finder.query.kind = kind;
            finder.update(cx);
        }, cx);
        let ways = [
            ("Any way", None),
            ("Standing", Some(Move::Stand)),
            ("Crouched", Some(Move::Crouch)),
            ("Jump throw", Some(Move::Jump)),
            ("Running", Some(Move::Run)),
            ("Running jump", Some(Move::RunJump)),
        ];
        let ways = ui::segments("ways", ways, self.query.how, |finder: &mut Finder, how, cx| {
            finder.query.how = how;
            finder.update(cx);
        }, cx);
        let clicks = [("Spot to hit", Click::Target), ("Where I stand", Click::Stand)];
        let clicks = ui::segments("clicks", clicks, self.click, |finder: &mut Finder, click, cx| {
            finder.click = click;
            cx.notify();
        }, cx);
        let levels = [("Upper level", false), ("Lower level", true)];
        let levels = self.level.lower.is_some().then(|| {
            ui::segments("finder-levels", levels, self.lower, |finder: &mut Finder, lower, cx| {
                finder.lower = lower;
                finder.update(cx);
            }, cx)
        });
        let clear = Button::new("clear").ghost().small().label("Clear").on_click(cx.listener(|finder, _, window, cx| finder.clear(window, cx)));
        let between = (self.query.kind == Kind::Smoke).then(|| {
            let view = Select::new(&self.view(window, cx)).small().accessibility_label("View to close");
            h_flex().flex_wrap().gap_2().text_sm().child("Close the view between").child(div().w(px(260.)).child(view))
        });
        let top = h_flex().flex_wrap().gap_3().child(kinds).child(ways);
        let bottom = h_flex().flex_wrap().gap_3().child(clicks).children(levels).when(self.query.asks(), |d| d.child(clear));
        v_flex().gap_3().child(top).children(between).child(bottom)
    }

    fn map(&self, side: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let (image, bounds, size) = (self.level.image(self.lower).clone(), self.bounds.clone(), self.level.size());
        let place = |at: [f64; 2]| {
            let (x, y) = self.radar.to_image(at[0] as f32, at[1] as f32);
            (x / size, y / size)
        };
        // The picked one last, over the others.
        let mut lines: Vec<_> = (0..self.found.len())
            .rev()
            .map(|i| {
                let t = self.throw(i);
                let feet = self.throws.spot(t).feet;
                (place([feet[0], feet[1]]), place([t.at[0], t.at[1]]), i == self.picked)
            })
            .collect();
        lines.sort_by_key(|(_, _, picked)| *picked);
        let marks = [(self.query.to, PICKED), (self.query.from, OTHERS)].map(|(picked, color)| (picked.map(|p| place(p.at)), color));
        let reach = match self.query.kind {
            Kind::Smoke => Some((SMOKE_RADIUS, 0xffffff)),
            Kind::Fire => Some((FIRE_RADIUS, PICKED)),
            Kind::Flash => None,
        };
        let reach = reach.map(|(radius, color)| (radius / self.radar.scale / size, color));
        let area = canvas(
            move |area, _, _| bounds.set(area),
            move |area, _, window, _| {
                window.paint_quad(fill(area, rgb(0x141417)));
                radar::paint(window, area, &image);
                window.paint_quad(fill(area, rgb(0x141417).opacity(0.25)));
                let at = |(x, y): (f32, f32)| area.origin + point(area.size.width * x, area.size.height * y);
                let edge = hsla(0., 0., 0., 0.7);
                for (from, to, picked) in &lines {
                    let (from, to) = (at(*from), at(*to));
                    let color: Hsla = rgb(if *picked { PICKED } else { OTHERS }).into();
                    if let (true, Some((radius, color))) = (*picked, reach) {
                        chart::dot(window, to, area.size.width.as_f32() * radius, rgb(color).opacity(0.45).into(), None);
                    }
                    chart::line(window, &[from, to], if *picked { 2.5 } else { 1.0 }, color.opacity(if *picked { 1.0 } else { 0.4 }), None);
                    let r = if *picked { 5.0 } else { 3.0 };
                    chart::dot(window, from, r + 1.0, edge, None);
                    chart::dot(window, from, r, color, None);
                    if *picked {
                        chart::cross(window, to, 4.0, 2.0, color);
                    }
                }
                for (mark, color) in marks {
                    if let Some(mark) = mark {
                        chart::dot(window, at(mark), 9.0, edge, Some(4.0));
                        chart::dot(window, at(mark), 8.0, rgb(color).into(), Some(2.0));
                    }
                }
            },
        )
        .size_full();
        div()
            .id("finder-map")
            .w(side)
            .h(side)
            .rounded(cx.theme().radius_lg)
            .overflow_hidden()
            .cursor_crosshair()
            .role(Role::Image)
            .aria_label("The map, with the throws found. Click a spot to find throws for it.")
            .child(area)
            .on_mouse_down(MouseButton::Left, cx.listener(|finder, event: &MouseDownEvent, _, cx| finder.pick(event.position, cx)))
    }

    /// The throws found, to pick one.
    fn list(&self, cx: &mut Context<Self>) -> Div {
        if self.found.is_empty() {
            let nothing = match (self.query.asks(), self.query.view()) {
                (false, _) => "Click a spot on the map.",
                (true, Some(_)) => "No smoke like that closes this view. Try another way of throwing, or clear the spot.",
                (true, None) => "No throw found here. Try a spot nearby, or another way of throwing.",
            };
            return ui::boxed([ui::nothing(nothing, cx)], cx);
        }
        let rows: Vec<AnyElement> = (0..self.found.len())
            .map(|i| {
                let t = self.throw(i);
                let end = ui::dim(format!("{:.1} s", self.throws.seconds(t)), cx).text_sm().font_features(ui::tnum());
                let row = ui::row(self.throws.title(t), Some(self.throws.about(t).into()), end, cx);
                let row = ui::clickable(("throw", i), row, cx).when(i == self.picked, |d| d.bg(cx.theme().list_active)).on_click(cx.listener(move |finder, _, _, cx| {
                    finder.picked = i;
                    cx.notify();
                }));
                ui::keyboard(row, cx)
            })
            .collect();
        let n = self.found.len();
        let count = if n == MOST { format!("The {n} best throws, best first") } else { format!("{n} {}, best first", if n == 1 { "throw" } else { "throws" }) };
        v_flex().gap_2().child(ui::caption(count, cx)).child(div().max_h(LIST).overflow_y_scrollbar().child(ui::boxed(rows, cx)))
    }

    /// The throws it looks through.
    pub fn throws(&self) -> Arc<LineUps> {
        self.throws.clone()
    }
}

/// A throw step by step, with its console commands to copy.
pub fn steps(throws: &LineUps, kind: Kind, t: &LineUp, state: &Entity<State>, cx: &App) -> Div {
    let steps = throws.steps(t).into_iter().enumerate().map(|(i, step)| {
        h_flex().items_start().gap_2().text_sm().child(ui::digits(format!("{}.", i + 1)).flex_none()).child(div().flex_1().min_w_0().child(step))
    });
    let notes = throws.notes(kind, t).into_iter().map(|note| ui::caption(note, cx));
    let copy = Button::new("copy-throw").small().label("Copy practice commands");
    let copy = ui::copies_practice(copy, state, throws.practice(t));
    v_flex().gap_2().children(steps).children(notes).child(h_flex().pt_1().child(copy))
}

impl Render for Finder {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = ui::content_width(window, super::WIDTH);
        // The list goes under the map where it would get too small beside it.
        let beside = width >= px(720.);
        let side = (if beside { width - px(320.) - px(24.) } else { width }).min(MAP);
        let changed = self.throws.changed.then(|| {
            ui::boxed([ui::warning("This map has changed since its throws were worked out", "Some of them may no longer land. Try one in a practice match first.", cx)], cx)
        });
        let filters = self.filters(window, cx);
        let map = v_flex().flex_none().w(side).gap_2().child(self.map(side, cx)).child(ui::caption(self.throws.tested.clone(), cx));
        let picked = (self.picked < self.found.len()).then(|| {
            let t = self.throw(self.picked);
            let title = div().font_semibold().child(self.throws.title(t));
            ui::card(cx).child(title).child(steps(&self.throws, self.query.kind, t, &self.state, cx))
        });
        let found = v_flex().gap_4().child(self.list(cx)).children(picked);
        let both = if beside { h_flex().items_start().gap(px(24.)) } else { v_flex().gap_5() };
        v_flex().gap_4().children(changed).child(filters).child(both.child(map).child(found.flex_1().min_w_0()))
    }
}
