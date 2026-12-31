//! On the Maps page: how to play a map (see [`cs2_cli::playbook`]). Pick where
//! you stand as CT for what to do there, or walk through a plan of the T side.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use cs2_analysis::thrown::Kind;
use cs2_cli::finder::LineUps;
use cs2_cli::maps::Radar;
use cs2_cli::playbook::{Playbook, Point, Position, Throw};
use cs2_cli::smokes::place_name;
use cs2_view::data::{Maps, Side};
use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use super::replay::{side_color, text};
use crate::chart;
use crate::prelude::*;
use crate::radar::{self, FIRE_RADIUS, Level, SMOKE_RADIUS};
use crate::state::{Load, State};
use crate::ui;

/// The map is at most this wide and high.
const MAP: Pixels = px(620.);
/// What is picked, as in the finder.
const PICKED: u32 = 0xff7a3d;
/// A click picks the mark this close to it, in screen pixels.
const REACH: f32 = 18.0;
/// The radius of a position's mark: of the usual ones, and of the others.
const USUAL: f32 = 9.0;
const OTHER: f32 = 6.5;
/// The names of two throws this close beside each other would overlap, in screen pixels.
const NAME: f32 = 34.0;
/// Half as wide as what a position watches is drawn, in radians.
const CONE: f32 = 0.07;

/// What a click on the map picks.
#[derive(Clone, Copy, PartialEq)]
enum Mark {
    Position(usize),
    Throw(usize),
}

pub struct Guide {
    state: Entity<State>,
    book: &'static Playbook,
    maps: Arc<Maps>,
    /// Which of `maps` this is.
    index: usize,
    radar: Radar,
    level: Level,
    /// Showing the lower level, on a map with two.
    lower: bool,
    throws: Load<Arc<LineUps>>,
    /// The finder's throw for each of the playbook, by its place in the kind's list.
    found: Vec<(&'static Throw, usize)>,
    side: Side,
    /// The position picked, and what happens in it.
    position: Option<usize>,
    case: usize,
    plan: usize,
    step: usize,
    /// Which of the shown throws is open.
    throw: Option<usize>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Guide {
    pub fn new(state: Entity<State>, book: &'static Playbook, maps: Arc<Maps>, index: usize, radar: Radar, level: Level, cx: &mut Context<Self>) -> Self {
        // The graphics card keeps the pictures until told otherwise.
        cx.on_release(|guide, cx| guide.level.release(cx)).detach();
        Guide {
            state,
            book,
            maps,
            index,
            radar,
            level,
            lower: false,
            throws: Load::Loading,
            found: Vec::new(),
            side: Side::Ct,
            position: None,
            case: 0,
            plan: 0,
            step: 0,
            throw: None,
            bounds: Rc::default(),
        }
    }

    /// The map's throws, which take longer to read than the rest.
    pub fn set_throws(&mut self, throws: Load<Arc<LineUps>>, cx: &mut Context<Self>) {
        if let Load::Ready(all) = &throws {
            self.found = self.book.throws().filter_map(|throw| Some((throw, self.book.find(throw, all)?))).collect();
        }
        self.throws = throws;
        cx.notify();
    }

    fn pick_position(&mut self, position: Option<usize>, cx: &mut Context<Self>) {
        (self.position, self.case, self.throw) = (position, 0, None);
        if let Some(p) = self.position() {
            self.lower = self.book.lower(p.at);
        }
        cx.notify();
    }

    fn pick_plan(&mut self, plan: usize, cx: &mut Context<Self>) {
        self.plan = plan;
        self.pick_step(0, cx);
    }

    /// Opens a step of the plan, on the level where most of it happens.
    fn pick_step(&mut self, step: usize, cx: &mut Context<Self>) {
        (self.step, self.throw) = (step, None);
        let step = &self.book.plans[self.plan].steps[step];
        let points = self.book.step_routes(step).into_iter().flatten().chain(&step.players).copied();
        let points = points.chain(self.book.step_throws(step).into_iter().map(|throw| throw.to));
        let lower: Vec<bool> = points.map(|point| self.book.lower(point)).collect();
        self.lower = 2 * lower.iter().filter(|lower| **lower).count() > lower.len();
        cx.notify();
    }

    /// Whether the level shown has a point.
    fn shows(&self, point: Point) -> bool {
        self.book.lower(point) == self.lower
    }

    fn position(&self) -> Option<&'static Position> {
        self.position.map(|i| &self.book.positions[i])
    }

    /// The throws of what is picked.
    fn shown_throws(&self) -> Vec<&'static Throw> {
        match self.side {
            Side::Ct => self.position().map(|p| self.book.position_throws(p)).unwrap_or_default(),
            Side::T => self.book.step_throws(&self.book.plans[self.plan].steps[self.step]),
        }
    }

    /// Where a point is on the map, as a share of its width and height.
    fn place(&self, at: [f64; 2]) -> (f32, f32) {
        let (x, y) = self.radar.to_image(at[0] as f32, at[1] as f32);
        (x / self.level.size(), y / self.level.size())
    }

    /// The mark under the pointer.
    fn mark(&self, pointer: gpui_kit::Point<Pixels>) -> Option<Mark> {
        let area = self.bounds.get();
        let marks: Vec<(Mark, Point)> = match self.side {
            Side::Ct => self.book.positions.iter().enumerate().map(|(i, p)| (Mark::Position(i), p.at)).collect(),
            Side::T => self.shown_throws().iter().enumerate().map(|(i, t)| (Mark::Throw(i), t.to)).collect(),
        };
        let at = pointer - area.origin;
        let away = |to: Point| {
            let (x, y) = self.place(to.at);
            (area.size.width.as_f32() * x - at.x.as_f32()).hypot(area.size.height.as_f32() * y - at.y.as_f32())
        };
        let near = marks.into_iter().filter(|(_, to)| self.shows(*to)).map(|(mark, to)| (mark, away(to))).filter(|(_, away)| *away <= REACH);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(mark, _)| mark)
    }

    fn click(&mut self, pointer: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
        match self.mark(pointer) {
            Some(Mark::Position(i)) => self.pick_position(Some(i), cx),
            Some(Mark::Throw(i)) => {
                self.throw = (self.throw != Some(i)).then_some(i);
                cx.notify();
            }
            None => {}
        }
    }

    fn filters(&self, cx: &mut Context<Self>) -> Div {
        let sides = [("CT side", Side::Ct), ("T side", Side::T)];
        let sides = ui::segments("guide-sides", sides, self.side, |guide: &mut Guide, side, cx| {
            guide.side = side;
            // The level goes with what shows there.
            match (side, guide.position) {
                (Side::T, _) => guide.pick_step(guide.step, cx),
                (Side::Ct, Some(position)) => guide.pick_position(Some(position), cx),
                (Side::Ct, None) => (guide.lower, guide.throw) = (false, None),
            }
            cx.notify();
        }, cx);
        let levels = [("Upper level", false), ("Lower level", true)];
        let levels = self.level.lower.is_some().then(|| ui::segments("guide-levels", levels, self.lower, |guide: &mut Guide, lower, cx| {
            guide.lower = lower;
            cx.notify();
        }, cx));
        let plans = (self.side == Side::T).then(|| buttons("plan", self.book.plans.iter().map(|plan| plan.name.as_str()), self.plan, Guide::pick_plan, cx));
        v_flex().gap_3().child(h_flex().flex_wrap().gap_3().child(sides).children(levels)).children(plans)
    }

    fn map(&self, side: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let (image, bounds) = (self.level.image(self.lower).clone(), self.bounds.clone());
        // The parts of the ways that are on the level shown.
        let ways = |ways: &[&[Point]]| -> Vec<Vec<(f32, f32)>> {
            let parts = ways.iter().flat_map(|way| way.chunk_by(|a, b| self.book.lower(*a) == self.book.lower(*b)));
            parts.filter(|part| self.shows(part[0])).map(|part| part.iter().map(|point| self.place(point.at)).collect()).collect()
        };
        let step = &self.book.plans[self.plan].steps[self.step];
        let ct = self.side == Side::Ct;
        let position = self.position().filter(|_| ct);
        let watching = position.filter(|p| self.shows(p.at));
        let (routes, players) = match position {
            Some(p) => (ways(&[&p.cases[self.case].go]), Vec::new()),
            None if ct => (Vec::new(), Vec::new()),
            None => (ways(&self.book.step_routes(step)), step.players.iter().filter(|at| self.shows(**at)).map(|at| self.place(at.at)).collect()),
        };
        let watched: Vec<_> = watching.iter().flat_map(|p| p.aim.iter().map(|to| (self.place(p.at.at), self.place(to.at)))).collect();
        // Those of a position would hide its marks: only the open one shows.
        let throws = self.shown_throws().into_iter().enumerate().filter(|(i, throw)| self.shows(throw.to) && (!ct || self.throw == Some(*i)));
        let throws: Vec<_> = throws
            .map(|(i, throw)| {
                let found = self.found(throw);
                let from = found.map(|(throws, t)| throws.spot(t).feet).map(|feet| self.place([feet[0], feet[1]]));
                let to = found.map_or(throw.to.at, |(_, t)| [t.at[0], t.at[1]]);
                let (radius, color) = if throw.kind == Kind::Fire { (FIRE_RADIUS, PICKED) } else { (SMOKE_RADIUS, 0xffffff) };
                (from, self.place(to), radius / self.radar.scale / self.level.size(), color, throw.on.as_str(), self.throw == Some(i))
            })
            .collect();
        let positions: Vec<_> = if ct {
            let all = self.book.positions.iter().enumerate().filter(|(_, p)| self.shows(p.at));
            all.map(|(i, p)| (self.place(p.at.at), p.name.as_str(), p.usual, self.position == Some(i))).collect()
        } else {
            Vec::new()
        };
        let (picked, color) = (position.is_some(), side_color(self.side));
        let area = canvas(
            move |area, _, _| bounds.set(area),
            move |area, _, window, cx| {
                window.paint_quad(fill(area, rgb(0x141417)));
                radar::paint(window, area, &image);
                window.paint_quad(fill(area, rgb(0x141417).opacity(0.25)));
                let at = |(x, y): (f32, f32)| area.origin + point(area.size.width * x, area.size.height * y);
                let below = |at: gpui_kit::Point<Pixels>, by: f32| at + point(px(0.), px(by));
                let edge = hsla(0., 0., 0., 0.7);
                for (from, to) in &watched {
                    cone(window, at(*from), at(*to), rgb(color).opacity(0.35).into());
                }
                for (from, to, radius, color, _, open) in &throws {
                    if let Some(from) = from {
                        let line: Hsla = rgb(if *open { PICKED } else { 0xffffff }).into();
                        chart::line(window, &[at(*from), at(*to)], if *open { 2.0 } else { 1.0 }, line.opacity(if *open { 1.0 } else { 0.4 }), Some([4.0, 4.0]));
                        chart::dot(window, at(*from), 4.5, edge, None);
                        chart::dot(window, at(*from), 3.5, line, None);
                    }
                    chart::dot(window, at(*to), area.size.width.as_f32() * radius, rgb(*color).opacity(0.5).into(), None);
                }
                for way in &routes {
                    let way: Vec<_> = way.iter().map(|p| at(*p)).collect();
                    arrow(window, &way, rgb(color).into(), ct);
                }
                for player in &players {
                    chart::dot(window, at(*player), 7.5, edge, None);
                    chart::dot(window, at(*player), 6.0, rgb(color).into(), None);
                }
                for (place, _, usual, on) in &positions {
                    let r = if *usual { USUAL } else { OTHER };
                    let color: Hsla = rgb(if *on { PICKED } else { color }).into();
                    let alpha = if *on { 1.0 } else if picked { 0.4 } else if *usual { 1.0 } else { 0.65 };
                    chart::dot(window, at(*place), r + 1.5, edge, None);
                    chart::dot(window, at(*place), r, color.opacity(alpha), None);
                }
                // The names last, so nothing covers them.
                let mut named: Vec<gpui_kit::Point<Pixels>> = Vec::new();
                for (_, to, _, _, on, open) in &throws {
                    let place = below(at(*to), 8.0);
                    // A smoke wall's are close together: every other one goes higher.
                    let taken = named.iter().any(|other| (other.x - place.x).as_f32().abs() < NAME && (other.y - place.y).as_f32().abs() < 14.0);
                    let place = if taken { below(place, -17.0) } else { place };
                    text(on, place, *open, 1.0, window, cx);
                    named.push(place);
                }
                for (place, name, _, on) in &positions {
                    text(name, below(at(*place), 25.0), *on, if picked && !on { 0.6 } else { 1.0 }, window, cx);
                }
            },
        )
        .size_full();
        let about = if ct { "The map, with where CTs stand. Click a position to see how to play it." } else { "The map, with the picked step of the plan." };
        div()
            .id("guide-map")
            .w(side)
            .h(side)
            .rounded(cx.theme().radius_lg)
            .overflow_hidden()
            .cursor_pointer()
            .role(Role::Image)
            .aria_label(about)
            .child(area)
            .on_mouse_down(MouseButton::Left, cx.listener(|guide, event: &MouseDownEvent, _, cx| guide.click(event.position, cx)))
    }

    /// The finder's throw for one of the playbook, once they are read.
    fn found(&self, throw: &Throw) -> Option<(&LineUps, &cs2_cli::finder::LineUp)> {
        let Load::Ready(throws) = &self.throws else { return None };
        let (_, i) = self.found.iter().find(|(known, _)| std::ptr::eq(*known, throw))?;
        Some((throws, throws.get(throw.kind, *i)))
    }

    /// The positions to pick from: the default setup, then the others.
    fn positions(&self, cx: &mut Context<Self>) -> Div {
        let stats = &self.maps.maps[self.index];
        let list = |usual: bool, cx: &mut Context<Self>| {
            let rows = self.book.positions.iter().enumerate().filter(|(_, p)| p.usual == usual).map(|(i, p)| {
                let fights = stats.fights(Side::Ct, Some(&p.place));
                let end = ui::dim(format!("{} – {}", fights.kills, fights.deaths), cx).font_features(ui::tnum());
                let row = ui::row(p.name.clone(), Some(p.job.clone().into()), end, cx);
                let row = ui::clickable(("position", i), row, cx).on_click(cx.listener(move |guide, _, _, cx| guide.pick_position(Some(i), cx)));
                ui::keyboard(row, cx)
            });
            let rows: Vec<_> = rows.collect();
            ui::boxed(rows, cx)
        };
        let usual = list(true, cx);
        let others = list(false, cx);
        v_flex()
            .gap_5()
            .child(ui::group("The usual setup", Some("With your kills and deaths there as CT".into()), usual, cx))
            .child(ui::group("Other positions", Some("To switch to, so you aren't always in the same place".into()), others, cx))
    }

    /// One position: its job, what to do when something happens, and how your
    /// fights there went.
    fn position_detail(&self, p: &'static Position, cx: &mut Context<Self>) -> Div {
        let back = Button::new("all-positions").ghost().small().icon(IconName::ChevronLeft).label("All positions");
        let back = back.on_click(cx.listener(|guide, _, _, cx| guide.pick_position(None, cx)));
        let cases = buttons("case", p.cases.iter().map(|case| case.when.as_str()), self.case, |guide, case, cx| {
            guide.case = case;
            cx.notify();
        }, cx);
        let case = &p.cases[self.case];
        let lines = case.dos.iter().map(|line| ui::good_line(line, cx)).chain(case.avoid.iter().map(|line| ui::warning_line(line, cx)));
        let lines = ui::boxed(lines.collect::<Vec<_>>(), cx);
        v_flex()
            .gap_4()
            .child(h_flex().child(back))
            .child(v_flex().gap_1().child(div().text_lg().font_semibold().child(p.name.clone())).child(ui::dim(p.job.clone(), cx)))
            .child(cases)
            .child(lines)
            .child(ui::caption(self.yours(p), cx))
    }

    /// "Your matches: 12 kills and 18 deaths in Connector as CT, 24% of your CT deaths here."
    fn yours(&self, p: &Position) -> String {
        let stats = &self.maps.maps[self.index];
        let place = place_name(&p.place);
        let (here, all) = (stats.fights(Side::Ct, Some(&p.place)), stats.fights(Side::Ct, None));
        if here.kills + here.deaths == 0 {
            return format!("You had no fights in {place} as CT yet.");
        }
        let share = if here.deaths > 0 { format!(", {:.0}% of your CT deaths on this map", 100.0 * here.deaths as f64 / all.deaths as f64) } else { String::new() };
        let count = |n, one, many| cs2_view::format::plural(n, one, many);
        format!("Your matches: {} and {} in {place} as CT{share}.", count(here.kills, "kill", "kills"), count(here.deaths, "death", "deaths"))
    }

    /// The picked plan's steps, the current one open, and what comes after it.
    fn plan(&self, cx: &mut Context<Self>) -> Div {
        let plan = &self.book.plans[self.plan];
        let rows = plan.steps.iter().enumerate().map(|(i, step)| {
            let open = i == self.step;
            let title = div().font_semibold().child(step.title.clone());
            let words = v_flex().flex_1().min_w_0().gap_1().child(title).when(open, |d| d.child(ui::paragraph(&step.text)));
            let number = ui::digits(format!("{}.", i + 1)).flex_none().text_color(cx.theme().muted_foreground);
            let row = h_flex().items_start().px_4().py_3().gap_3().text_sm().child(number).child(words);
            let row = ui::clickable(("step", i), row, cx).when(open, |d| d.bg(cx.theme().list_active)).on_click(cx.listener(move |guide, _, _, cx| guide.pick_step(i, cx)));
            ui::keyboard(row, cx)
        });
        let rows = ui::boxed(rows.collect::<Vec<_>>(), cx);
        let next = self.book.step_next(&plan.steps[self.step]);
        let next = (!next.is_empty()).then(|| {
            let buttons = next.into_iter().map(|i| {
                let button = Button::new(("next", i)).small().outline().label(self.book.plans[i].name.clone());
                button.on_click(cx.listener(move |guide, _, _, cx| guide.pick_plan(i, cx)))
            });
            let buttons = h_flex().flex_wrap().gap_2().children(buttons.collect::<Vec<_>>());
            ui::group("Go on with", None, buttons, cx)
        });
        v_flex()
            .gap_4()
            .child(v_flex().gap_1().child(div().text_lg().font_semibold().child(plan.name.clone())).child(ui::dim(plan.about.clone(), cx)))
            .child(rows)
            .children(next)
    }

    /// The throws of what is picked, each with its steps when opened.
    fn throw_list(&self, cx: &mut Context<Self>) -> Option<Div> {
        let throws = self.shown_throws();
        if throws.is_empty() {
            return None;
        }
        let rows: Vec<AnyElement> = match &self.throws {
            Load::Loading => vec![ui::working("Getting the throws ready", None, cx)],
            Load::Failed(why) => vec![ui::warning("Couldn't get the throws ready", why.clone(), cx)],
            Load::Ready(all) => throws
                .into_iter()
                .enumerate()
                .filter_map(|(i, throw)| {
                    let (_, t) = self.found(throw)?;
                    let kind = match throw.kind {
                        Kind::Smoke => "Smoke",
                        Kind::Flash => "Flash",
                        Kind::Fire => "Molotov",
                    };
                    let open = self.throw == Some(i);
                    let inside = if open { vec![div().py_3().pr_4().child(super::finder::steps(all, throw.kind, t, &self.state, cx)).into_any_element()] } else { Vec::new() };
                    let toggle = cx.listener(move |guide: &mut Guide, _: &ClickEvent, _, cx| {
                        guide.throw = (guide.throw != Some(i)).then_some(i);
                        cx.notify();
                    });
                    Some(ui::expander(("guide-throw", i), format!("{kind} for {}", throw.on), format!("{} · {}", all.title(t), all.about(t)), open, inside, toggle, cx))
                })
                .collect(),
        };
        Some(ui::group("Throws for this", None, ui::boxed(rows, cx), cx))
    }
}

/// Buttons to pick one of several things with, on as many lines as they need.
fn buttons(id: &'static str, names: impl Iterator<Item = &'static str>, picked: usize, set: fn(&mut Guide, usize, &mut Context<Guide>), cx: &mut Context<Guide>) -> Div {
    let buttons = names.enumerate().map(|(i, name)| {
        let button = Button::new((id, i)).small().label(name);
        let button = if i == picked { button.primary() } else { button.outline() };
        button.on_click(cx.listener(move |guide, _, _, cx| set(guide, i, cx)))
    });
    h_flex().flex_wrap().gap_2().children(buttons.collect::<Vec<_>>())
}

/// What someone at `from` watches when they aim at `to`.
fn cone(window: &mut Window, from: gpui_kit::Point<Pixels>, to: gpui_kit::Point<Pixels>, color: Hsla) {
    let (x, y) = ((to.x - from.x).as_f32(), (to.y - from.y).as_f32());
    let (angle, far) = (y.atan2(x), x.hypot(y));
    let end = |turn: f32| from + point(px(far * (angle + turn).cos()), px(far * (angle + turn).sin()));
    let mut path = PathBuilder::fill();
    path.add_polygon(&[from, end(-CONE), end(CONE)], true);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// A way to go, with a head at its end; dashed if someone only goes there when they have to.
fn arrow(window: &mut Window, way: &[gpui_kit::Point<Pixels>], color: Hsla, dashed: bool) {
    const HEAD: f32 = 11.0;
    let [.., before, end] = way else { return };
    chart::line(window, way, 5.0, hsla(0., 0., 0., 0.55), None);
    chart::line(window, way, 3.0, color, dashed.then_some([7.0, 5.0]));
    let angle = (end.y - before.y).as_f32().atan2((end.x - before.x).as_f32());
    let corner = |turn: f32, far: f32| *end + point(px(far * (angle + turn).cos()), px(far * (angle + turn).sin()));
    let mut head = PathBuilder::fill();
    head.add_polygon(&[corner(0.0, HEAD * 0.7), corner(2.5, HEAD), corner(-2.5, HEAD)], true);
    if let Ok(head) = head.build() {
        window.paint_path(head, color);
    }
}

impl Render for Guide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = ui::content_width(window, super::WIDTH);
        // The advice goes under the map where it would get too small beside it.
        let beside = width >= px(720.);
        let side = (if beside { width - px(320.) - px(24.) } else { width }).min(MAP);
        let about = match (self.side, self.position()) {
            (Side::Ct, None) => "Click a position to see how to play it. The larger ones are the usual setup.",
            (Side::Ct, Some(p)) if p.cases[self.case].go.is_empty() => "The cones are what to watch from there.",
            (Side::Ct, Some(_)) => "The cones are what to watch, the dashed line is where to go.",
            (Side::T, _) => "Arrows are the ways to go and dots are players in place. A smoke is as large as it is in the game, with a line from where it is thrown.",
        };
        let ways = match (self.side, self.position()) {
            (Side::Ct, position) => position.map(|p| p.cases[self.case].go.as_slice()).into_iter().collect(),
            (Side::T, _) => self.book.step_routes(&self.book.plans[self.plan].steps[self.step]),
        };
        let crosses = ways.iter().any(|way| way.iter().any(|at| self.shows(*at)) && !way.iter().all(|at| self.shows(*at)));
        let about = if crosses { format!("{about} A way here goes on on the other level.") } else { about.to_string() };
        let advice = match (self.side, self.position()) {
            (Side::Ct, None) => self.positions(cx),
            (Side::Ct, Some(position)) => self.position_detail(position, cx),
            (Side::T, _) => self.plan(cx),
        };
        let advice = v_flex().gap_4().child(advice).children(self.throw_list(cx));
        let map = v_flex().flex_none().w(side).gap_2().child(self.map(side, cx)).child(ui::caption(about, cx));
        let both = if beside { h_flex().items_start().gap(px(24.)) } else { v_flex().gap_5() };
        v_flex().gap_4().child(self.filters(cx)).child(both.child(map).child(advice.flex_1().min_w_0()))
    }
}
