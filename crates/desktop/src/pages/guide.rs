//! On the Maps page: how to play a map (see [`cs2_cli::playbook`]). Pick where
//! you stand as CT for what to do there, or walk through a plan of the T side.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use cs2_analysis::thrown::Kind;
use cs2_cli::finder::{LineUp, LineUps};
use cs2_cli::maps::Radar;
use cs2_cli::playbook::{Found, Playbook, Point, Position, Step, Throw};
use cs2_cli::smokes::place_name;
use cs2_view::data::{Maps, Side};
use cs2_view::format::plural;
use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use super::finder::{PICKED, changed, reach, steps};
use super::replay::{side_color, text};
use crate::chart;
use crate::prelude::*;
use crate::radar::{self, Level};
use crate::state::{Load, State};
use crate::ui;

/// A click picks the mark this close to it, in screen pixels.
const REACH: f32 = 18.0;
/// The radius of a position's mark: of the usual ones, and of the others.
const USUAL: f32 = 9.0;
const OTHER: f32 = 6.5;
/// Half as wide as what a position watches is drawn, in radians.
const CONE: f32 = 0.07;

/// A throw on the map: places are a share of the map's width and height.
struct Thrown {
    /// Where it is thrown from, once the finder's throws are read.
    from: Option<(f32, f32)>,
    to: (f32, f32),
    /// How far it reaches, and in which colour.
    reach: Option<(f32, u32)>,
    on: &'static str,
    open: bool,
}

/// A position's mark on the map.
struct Mark {
    at: (f32, f32),
    name: &'static str,
    usual: bool,
    picked: bool,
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
    /// The finder's throws, and which of them are the playbook's.
    throws: Load<(Arc<LineUps>, Found)>,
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
            side: Side::Ct,
            position: None,
            case: 0,
            plan: 0,
            step: 0,
            throw: None,
            bounds: Rc::default(),
        }
    }

    /// The map it is for, as demos name it.
    pub fn map_name(&self) -> &str {
        &self.maps.maps[self.index].map
    }

    /// The same map read again: what is picked stays.
    pub fn refresh(&mut self, maps: Arc<Maps>, index: usize, radar: Radar, level: Level, cx: &mut Context<Self>) {
        (self.maps, self.index, self.radar) = (maps, index, radar);
        std::mem::replace(&mut self.level, level).release(cx);
        cx.notify();
    }

    /// The map's throws, which take longer to read than the rest.
    pub fn set_throws(&mut self, throws: Load<(Arc<LineUps>, Found)>, cx: &mut Context<Self>) {
        self.throws = throws;
        cx.notify();
    }

    fn pick_position(&mut self, position: Option<usize>, cx: &mut Context<Self>) {
        (self.position, self.case, self.throw) = (position, 0, None);
        self.show_level();
        cx.notify();
    }

    fn pick_plan(&mut self, plan: usize, cx: &mut Context<Self>) {
        self.plan = plan;
        self.pick_step(0, cx);
    }

    fn pick_step(&mut self, step: usize, cx: &mut Context<Self>) {
        (self.step, self.throw) = (step, None);
        self.show_level();
        cx.notify();
    }

    /// Opens one of the shown throws, or closes it.
    fn toggle_throw(&mut self, i: usize, cx: &mut Context<Self>) {
        self.throw = (self.throw != Some(i)).then_some(i);
        cx.notify();
    }

    /// Changes to the level of the picked position, or where most of the step happens.
    fn show_level(&mut self) {
        let points: Vec<Point> = match (self.side, self.position()) {
            (Side::Ct, None) => return,
            (Side::Ct, Some(p)) => vec![p.at],
            (Side::T, _) => {
                let throws = self.shown_throws().into_iter().map(|throw| throw.to);
                self.ways().into_iter().flatten().chain(&self.step().players).copied().chain(throws).collect()
            }
        };
        self.lower = 2 * points.iter().filter(|point| self.lower(**point)).count() > points.len();
    }

    /// Whether a point is on the lower level.
    fn lower(&self, point: Point) -> bool {
        point.lower(self.radar.split())
    }

    /// Whether the level shown has a point.
    fn shows(&self, point: Point) -> bool {
        self.lower(point) == self.lower
    }

    fn position(&self) -> Option<&'static Position> {
        self.position.map(|i| &self.book.positions[i])
    }

    /// The picked step of the picked plan.
    fn step(&self) -> &'static Step {
        &self.book.plans[self.plan].steps[self.step]
    }

    /// The ways to go in what is picked.
    fn ways(&self) -> Vec<&'static [Point]> {
        match self.side {
            Side::Ct => self.position().map(|p| p.cases[self.case].go.as_slice()).into_iter().collect(),
            Side::T => self.book.step_routes(self.step()),
        }
    }

    /// The throws of what is picked.
    fn shown_throws(&self) -> Vec<&'static Throw> {
        match self.side {
            Side::Ct => self.position().map(|p| self.book.position_throws(p)).unwrap_or_default(),
            Side::T => self.book.step_throws(self.step()),
        }
    }

    /// Where a point is on the map, as a share of its width and height.
    fn place(&self, at: [f64; 2]) -> (f32, f32) {
        self.level.place(&self.radar, at[0] as f32, at[1] as f32)
    }

    /// Picks the position or the throw under the pointer.
    fn click(&mut self, pointer: gpui_kit::Point<Pixels>, cx: &mut Context<Self>) {
        let marks: Vec<Point> = match self.side {
            Side::Ct => self.book.positions.iter().map(|p| p.at).collect(),
            Side::T => self.shown_throws().iter().map(|throw| throw.to).collect(),
        };
        let marks = marks.into_iter().enumerate().filter(|(_, at)| self.shows(*at)).map(|(i, at)| (i, self.place(at.at)));
        match (radar::nearest(self.bounds.get(), pointer, marks, REACH), self.side) {
            (Some(i), Side::Ct) => self.pick_position(Some(i), cx),
            (Some(i), Side::T) => self.toggle_throw(i, cx),
            (None, _) => {}
        }
    }

    fn filters(&self, cx: &mut Context<Self>) -> Div {
        let sides = [("CT side", Side::Ct), ("T side", Side::T)];
        let sides = ui::segments("guide-sides", sides, self.side, |guide: &mut Guide, side, cx| {
            (guide.side, guide.throw, guide.lower) = (side, None, false);
            guide.show_level();
            cx.notify();
        }, cx);
        let levels = self.level.switch("guide-levels", self.lower, |guide: &mut Guide, lower, cx| {
            guide.lower = lower;
            cx.notify();
        }, cx);
        let plans = (self.side == Side::T).then(|| buttons("plan", self.book.plans.iter().map(|plan| plan.name.as_str()), self.plan, Guide::pick_plan, cx));
        v_flex().gap_3().child(h_flex().flex_wrap().gap_3().child(sides).children(levels)).children(plans)
    }

    /// The shown throws that are on the level shown.
    fn thrown(&self) -> Vec<Thrown> {
        // Those of a position would hide its marks: only the open one shows.
        let all = self.shown_throws().into_iter().enumerate().map(|(i, throw)| (throw, self.throw == Some(i)));
        let shown = all.filter(|(throw, open)| self.shows(throw.to) && (self.side == Side::T || *open));
        let thrown = shown.map(|(throw, open)| {
            let found = self.found(throw);
            let from = found.map(|(throws, t)| throws.spot(t).feet).map(|feet| self.place([feet[0], feet[1]]));
            let to = self.place(found.map_or(throw.to.at, |(_, t)| [t.at[0], t.at[1]]));
            let reach = reach(throw.kind).map(|(radius, color)| (radius / self.radar.scale / self.level.size(), color));
            Thrown { from, to, reach, on: &throw.on, open }
        });
        thrown.collect()
    }

    fn map(&self, side: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let (image, bounds) = (self.level.image(self.lower).clone(), self.bounds.clone());
        // The parts of the ways that are on the level shown.
        let ways = self.ways();
        let parts = ways.iter().flat_map(|way| way.chunk_by(|a, b| self.lower(*a) == self.lower(*b))).filter(|part| self.shows(part[0]));
        let routes: Vec<Vec<(f32, f32)>> = parts.map(|part| part.iter().map(|point| self.place(point.at)).collect()).collect();
        let ct = self.side == Side::Ct;
        let (position, marks, players) = if ct {
            let all = self.book.positions.iter().enumerate().filter(|(_, p)| self.shows(p.at));
            let marks = all.map(|(i, p)| Mark { at: self.place(p.at.at), name: &p.name, usual: p.usual, picked: self.position == Some(i) });
            (self.position(), marks.collect(), Vec::new())
        } else {
            let players = self.step().players.iter().filter(|at| self.shows(**at)).map(|at| self.place(at.at));
            (None, Vec::new(), players.collect())
        };
        let watching = position.filter(|p| self.shows(p.at));
        let watched: Vec<_> = watching.iter().flat_map(|p| p.aim.iter().map(|to| (self.place(p.at.at), self.place(to.at)))).collect();
        let (throws, picked, color) = (self.thrown(), position.is_some(), side_color(self.side));
        let area = canvas(
            move |area, _, _| bounds.set(area),
            move |area, _, window, cx| {
                radar::backdrop(window, area, &image, 0.25);
                let at = |(x, y): (f32, f32)| area.origin + point(area.size.width * x, area.size.height * y);
                let edge = hsla(0., 0., 0., 0.7);
                for (from, to) in &watched {
                    cone(window, at(*from), at(*to), rgb(color).opacity(0.35).into());
                }
                for Thrown { from, to, reach, open, .. } in &throws {
                    if let Some(from) = from {
                        let line: Hsla = rgb(if *open { PICKED } else { 0xffffff }).into();
                        chart::line(window, &[at(*from), at(*to)], if *open { 2.0 } else { 1.0 }, line.opacity(if *open { 1.0 } else { 0.4 }), Some([4.0, 4.0]));
                        chart::dot(window, at(*from), 4.5, edge, None);
                        chart::dot(window, at(*from), 3.5, line, None);
                    }
                    if let Some((radius, color)) = reach {
                        chart::dot(window, at(*to), area.size.width.as_f32() * radius, rgb(*color).opacity(0.5).into(), None);
                    }
                }
                for way in &routes {
                    let way: Vec<_> = way.iter().map(|p| at(*p)).collect();
                    arrow(window, &way, rgb(color).into(), ct);
                }
                for player in &players {
                    chart::dot(window, at(*player), 7.5, edge, None);
                    chart::dot(window, at(*player), 6.0, rgb(color).into(), None);
                }
                for mark in &marks {
                    let r = if mark.usual { USUAL } else { OTHER };
                    let color: Hsla = rgb(if mark.picked { PICKED } else { color }).into();
                    let alpha = if mark.picked { 1.0 } else if picked { 0.4 } else if mark.usual { 1.0 } else { 0.65 };
                    chart::dot(window, at(mark.at), r + 1.5, edge, None);
                    chart::dot(window, at(mark.at), r, color.opacity(alpha), None);
                }
                // The names last, so nothing covers them.
                throw_names(throws.iter().map(|throw| (throw, at(throw.to))), window, cx);
                for mark in &marks {
                    text(mark.name, at(mark.at) + point(px(0.), px(25.)), mark.picked, if picked && !mark.picked { 0.6 } else { 1.0 }, window, cx);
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
    fn found(&self, throw: &Throw) -> Option<(&LineUps, &LineUp)> {
        let Load::Ready((throws, found)) = &self.throws else { return None };
        let (_, i) = found.iter().find(|(known, _)| std::ptr::eq(*known, throw))?;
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
        format!("Your matches: {} and {} in {place} as CT{share}.", plural(here.kills, "kill", "kills"), plural(here.deaths, "death", "deaths"))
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
        let next = self.book.step_next(self.step());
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
            Load::Ready((all, _)) => throws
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
                    let inside = if open { vec![div().py_3().pr_4().child(steps(all, throw.kind, t, &self.state, cx)).into_any_element()] } else { Vec::new() };
                    let toggle = cx.listener(move |guide: &mut Guide, _: &ClickEvent, _, cx| guide.toggle_throw(i, cx));
                    Some(ui::expander(("guide-throw", i), format!("{kind} for {}", throw.on), format!("{} · {}", all.title(t), all.about(t)), open, inside, toggle, cx))
                })
                .collect(),
        };
        let changed = match &self.throws {
            Load::Ready((all, _)) => changed(all, cx),
            _ => None,
        };
        let content = v_flex().gap_2().children(changed).child(ui::boxed(rows, cx));
        Some(ui::group("Throws for this", None, content, cx))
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

/// How high the name of a throw is.
const NAME: Pixels = px(15.);

/// Where a name goes that belongs at `name`: there, or above the `others` it would overlap.
fn clear_of(others: &[Bounds<Pixels>], mut name: Bounds<Pixels>) -> Bounds<Pixels> {
    while let Some(under) = others.iter().find(|other| other.intersects(&name)) {
        // The gap is more than rounding can take away, or they could overlap forever.
        name.origin.y = under.origin.y - NAME - px(1.);
    }
    name
}

/// The names of throws, each on where it lands, or above the others where they would overlap.
fn throw_names<'a>(throws: impl Iterator<Item = (&'a Thrown, gpui_kit::Point<Pixels>)>, window: &mut Window, cx: &mut App) {
    let mut names: Vec<Bounds<Pixels>> = Vec::new();
    for (throw, to) in throws {
        let width = chart::shaped(throw.on, 12.0, throw.open, white(), window).width();
        let name = clear_of(&names, Bounds::new(to + point(-width / 2., px(8.) - NAME), size(width, NAME)));
        text(throw.on, point(to.x, name.bottom()), throw.open, 1.0, window, cx);
        names.push(name);
    }
}

/// What someone at `from` watches when they aim at `to`.
fn cone(window: &mut Window, from: gpui_kit::Point<Pixels>, to: gpui_kit::Point<Pixels>, color: Hsla) {
    let (x, y) = ((to.x - from.x).as_f32(), (to.y - from.y).as_f32());
    let (angle, far) = (y.atan2(x), x.hypot(y));
    chart::polygon(window, &[from, toward(from, angle - CONE, far), toward(from, angle + CONE, far)], color);
}

/// The point this far from `from` in a direction.
fn toward(from: gpui_kit::Point<Pixels>, angle: f32, far: f32) -> gpui_kit::Point<Pixels> {
    from + point(px(far * angle.cos()), px(far * angle.sin()))
}

/// A way to go, with a head at its end; dashed if someone only goes there when they have to.
fn arrow(window: &mut Window, way: &[gpui_kit::Point<Pixels>], color: Hsla, dashed: bool) {
    const HEAD: f32 = 11.0;
    let [.., before, end] = way else { return };
    chart::line(window, way, 5.0, hsla(0., 0., 0., 0.55), None);
    chart::line(window, way, 3.0, color, dashed.then_some([7.0, 5.0]));
    let angle = (end.y - before.y).as_f32().atan2((end.x - before.x).as_f32());
    chart::polygon(window, &[toward(*end, angle, HEAD * 0.7), toward(*end, angle + 2.5, HEAD), toward(*end, angle - 2.5, HEAD)], color);
}

impl Render for Guide {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let about = match (self.side, self.position()) {
            (Side::Ct, None) => "Click a position to see how to play it. The larger ones are the usual setup.",
            (Side::Ct, Some(p)) if p.cases[self.case].go.is_empty() => "The cones are what to watch from there.",
            (Side::Ct, Some(_)) => "The cones are what to watch, the dashed line is where to go.",
            (Side::T, _) => "Arrows are the ways to go and dots are players in place. A smoke is as large as it is in the game, with a line from where it is thrown.",
        };
        let crosses = self.ways().iter().any(|way| way.windows(2).any(|part| self.lower(part[0]) != self.lower(part[1])));
        let about = if crosses { format!("{about} A way here goes on on the other level.") } else { about.to_string() };
        let advice = match (self.side, self.position()) {
            (Side::Ct, None) => self.positions(cx),
            (Side::Ct, Some(position)) => self.position_detail(position, cx),
            (Side::T, _) => self.plan(cx),
        };
        let advice = v_flex().gap_4().child(advice).children(self.throw_list(cx));
        let both = super::beside_map(window, |side| v_flex().child(self.map(side, cx)).child(ui::caption(about, cx)), advice);
        v_flex().gap_4().child(self.filters(cx)).child(both)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn names_end_up_apart_wherever_the_map_is_scrolled_to() {
        for i in -40_000..40_000 {
            let y = i as f32 * 0.0137;
            let mut names: Vec<Bounds<Pixels>> = Vec::new();
            for (x, down) in [(0., 0.), (17., 3.3), (34., 6.1), (5., -9.7)] {
                let name = clear_of(&names, Bounds::new(point(px(x), px(y + down)), size(px(40.), NAME)));
                assert!(names.iter().all(|other| !other.intersects(&name)), "at {y}");
                names.push(name);
            }
        }
    }
}
