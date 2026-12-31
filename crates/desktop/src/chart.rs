//! Charts painted on a canvas: a trend line per metric or number of the
//! trainer, and the dot strips on the Compare page.

use std::cell::Cell;
use std::rc::Rc;

use cs2_analysis::MatchResult;
use cs2_analysis::trends::{Metric, Unit};
use cs2_view::format::{date, fmt_to, sensitivity};
use cs2_view::progress::Progress;

use crate::prelude::*;
use crate::ui::{self, fmt, tick};

pub struct Point {
    pub value: Option<f64>,
    pub average: Option<f64>,
    /// Of a match.
    pub result: Option<MatchResult>,
    /// "12 Dec 2026 · Mirage"
    pub label: String,
}

const HEIGHT: f32 = 140.0;
const LEFT: f32 = 46.0;
const RIGHT: f32 = 10.0;
const TOP: f32 = 10.0;

/// A line for the average of the last 5 matches at each point, with single
/// matches as faint dots (win rate: a win/loss strip instead). The same over
/// the trainer's runs.
pub struct Trend {
    label: &'static str,
    unit: Unit,
    kind: Kind,
    points: Rc<Vec<Point>>,
    reference: Option<(String, f64)>,
    /// The point the pointer is nearest to.
    hover: Option<usize>,
    /// Where the chart was last painted.
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

/// What the points of a [`Trend`] are.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Matches,
    WinRate,
    /// A rating: where each match left it.
    Standing,
    /// Runs of a drill.
    Runs,
}

/// Where values and points are on a chart `width` wide.
#[derive(Clone, Copy)]
struct Scale {
    lo: f64,
    hi: f64,
    bottom: f32,
    points: usize,
}

impl Scale {
    fn y(&self, v: f64) -> f32 {
        TOP + (1.0 - (v - self.lo) / (self.hi - self.lo)) as f32 * (HEIGHT - TOP - self.bottom)
    }

    fn x(&self, i: usize, width: f32) -> f32 {
        if self.points <= 1 { LEFT } else { LEFT + i as f32 / (self.points - 1) as f32 * (width - LEFT - RIGHT) }
    }

    fn nearest(&self, x: f32, width: f32) -> Option<usize> {
        (0..self.points).min_by(|&a, &b| (self.x(a, width) - x).abs().total_cmp(&(self.x(b, width) - x).abs()))
    }
}

/// The value range to show for `values`, padded a little.
fn range(kind: Kind, unit: Unit, values: impl Iterator<Item = f64>) -> (f64, f64) {
    if kind == Kind::WinRate {
        return (0.0, 100.0);
    }
    let (mut lo, mut hi) = values.fold((f64::MAX, f64::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
    if hi <= lo {
        let pad = if lo.abs() > 0.0 { lo.abs() * 0.1 } else { 1.0 };
        lo -= pad;
        hi += pad;
    }
    let pad = (hi - lo) * 0.08;
    lo = if lo >= 0.0 { (lo - pad).max(0.0) } else { lo - pad };
    hi = if unit == Unit::Percent { (hi + pad).min(100.0) } else { hi + pad };
    (lo, hi)
}

/// A circle, filled or as a ring of this width.
pub fn dot(window: &mut Window, center: gpui_kit::Point<Pixels>, radius: f32, color: Hsla, ring: Option<f32>) {
    let r = px(radius);
    let bounds = Bounds::new(center - point(r, r), size(r * 2., r * 2.));
    window.paint_quad(match ring {
        None => fill(bounds, color).corner_radii(r),
        Some(width) => outline(bounds, color, BorderStyle::Solid).corner_radii(r).border_widths(px(width)),
    });
}

/// An ✕ reaching `r` to each side.
pub fn cross(window: &mut Window, center: gpui_kit::Point<Pixels>, r: f32, width: f32, color: Hsla) {
    for (x, y) in [(r, r), (r, -r)] {
        line(window, &[center - point(px(x), px(y)), center + point(px(x), px(y))], width, color, None);
    }
}

/// A line through `points`, dashed if asked.
pub fn line(window: &mut Window, points: &[gpui_kit::Point<Pixels>], width: f32, color: Hsla, dash: Option<[f32; 2]>) {
    let Some((first, rest)) = points.split_first() else { return };
    if rest.is_empty() {
        return;
    }
    let mut path = PathBuilder::stroke(px(width));
    if let Some([on, off]) = dash {
        path = path.dash_array(&[px(on), px(off)]);
    }
    path.move_to(*first);
    for p in rest {
        path.line_to(*p);
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// The area between `corners`, filled.
pub fn polygon(window: &mut Window, corners: &[gpui_kit::Point<Pixels>], color: Hsla) {
    let mut path = PathBuilder::fill();
    path.add_polygon(corners, true);
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

/// One line of text, laid out to paint.
pub fn shaped(text: &str, size: f32, bold: bool, color: Hsla, window: &Window) -> ShapedLine {
    let mut font = window.text_style().font();
    font.features = ui::tnum();
    if bold {
        font.weight = FontWeight::BOLD;
    }
    let run = TextRun { len: text.len(), font, color, background_color: None, underline: None, strikethrough: None };
    window.text_system().shape_line(text.to_string().into(), px(size), &[run], None)
}

impl Trend {
    pub fn new(metric: &'static Metric, points: Vec<Point>, reference: Option<(String, f64)>) -> Self {
        let kind = match metric {
            m if m.key == "win_rate" => Kind::WinRate,
            m if m.is_standing() => Kind::Standing,
            _ => Kind::Matches,
        };
        Trend { label: metric.label, unit: metric.unit, kind, points: Rc::new(points), reference, hover: None, bounds: Rc::default() }
    }

    /// One number of a drill over its runs, with a dashed line at the best.
    pub fn of_runs(p: &Progress) -> Self {
        let points = p.runs.iter().map(|run| Point {
            value: Some(run.value),
            average: Some(run.average),
            result: None,
            label: format!("{} · sensitivity {}", date(run.at), sensitivity(run.sensitivity)),
        });
        let best = Some(("Best".to_string(), p.best.value));
        Trend {
            label: p.best.title,
            unit: p.best.unit,
            kind: Kind::Runs,
            points: Rc::new(points.collect()),
            reference: best,
            hover: None,
            bounds: Rc::default(),
        }
    }

    fn win_rate(&self) -> bool {
        self.kind == Kind::WinRate
    }

    /// What a value of this chart reads.
    fn text(&self, value: Option<f64>) -> String {
        match value.filter(|_| self.kind == Kind::Runs) {
            // Heads are whole ones; only their average isn't.
            Some(v) if self.unit == Unit::Number && v.fract() != 0.0 => fmt_to(self.unit, Some(v), 1),
            Some(v) => cs2_drills::text(self.unit, v),
            None => fmt(self.unit, value),
        }
    }

    fn scale(&self) -> Scale {
        let values = self.points.iter().flat_map(|p| [p.average, p.value]).flatten().chain(self.reference.as_ref().map(|r| r.1));
        let (lo, hi) = range(self.kind, self.unit, values);
        Scale { lo, hi, bottom: if self.win_rate() { 24.0 } else { 14.0 }, points: self.points.len() }
    }

    /// What a line of the grid reads. Degrees in the trainer are small.
    fn tick(&self, v: f64) -> String {
        if self.kind == Kind::Runs && self.unit == Unit::Degrees { self.text(Some(v)) } else { tick(self.unit, v) }
    }

    fn tooltip(&self, i: usize, width: f32, cx: &App) -> impl IntoElement {
        let p = &self.points[i];
        let single = if self.win_rate() { p.result.map(ui::result_word).unwrap_or_default().to_string() } else { self.text(p.value) };
        let x = self.scale().x(i, width);
        let line = |label: &str, value: String| {
            div().flex().gap_2().child(ui::caption(label.to_string(), cx).flex_1()).child(div().text_xs().font_semibold().child(value))
        };
        v_flex()
            .absolute()
            .top_0()
            .map(|d| if x < width / 2.0 { d.left(px(x + 10.0)) } else { d.right(px(width - x + 10.0)) })
            .p_2()
            .gap_1()
            .rounded(cx.theme().radius)
            .border_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().popover)
            .child(div().text_xs().whitespace_nowrap().child(p.label.clone()))
            .map(|d| {
                let average = self.text(p.average);
                match self.kind {
                    Kind::Standing => d.child(line("After this match", single)),
                    Kind::Runs => d.child(line("This run", single)).child(line("5-run average", average)),
                    Kind::Matches | Kind::WinRate => d.child(line("This match", single)).child(line("5-match average", average)),
                }
            })
    }
}

impl Render for Trend {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let scale = self.scale();
        let (fg, accent, grid) = (cx.theme().foreground, cx.theme().chart_2, cx.theme().border);
        let ticks = [scale.lo, (scale.lo + scale.hi) / 2.0, scale.hi];
        let label = |y: f32| div().absolute().top(px(y - 8.0)).h(px(16.)).text_size(px(10.)).line_height(px(16.)).whitespace_nowrap();
        let (points, bounds, hover, win_rate) = (self.points.clone(), self.bounds.clone(), self.hover, self.win_rate());
        let reference = self.reference.as_ref().map(|r| r.1);
        let area = canvas(
            move |area, _, _| bounds.set(area),
            move |area, _, window, _| {
                let width = area.size.width.as_f32();
                let at = |x: f32, y: f32| area.origin + point(px(x), px(y));
                for t in ticks {
                    line(window, &[at(LEFT, scale.y(t)), at(width - RIGHT, scale.y(t))], 1.0, grid, None);
                }
                if let Some(v) = reference {
                    line(window, &[at(LEFT, scale.y(v)), at(width - RIGHT, scale.y(v))], 1.5, fg.opacity(0.5), Some([4.0, 3.0]));
                }
                for (i, p) in points.iter().enumerate() {
                    let x = scale.x(i, width);
                    if win_rate {
                        let mark = Bounds::new(at(x - 2.5, HEIGHT - 12.0), size(px(5.), px(8.)));
                        window.paint_quad(match p.result {
                            Some(MatchResult::Win) => fill(mark, accent),
                            Some(MatchResult::Loss) => outline(mark, fg.opacity(0.45), BorderStyle::Solid),
                            Some(MatchResult::Tie) | None => outline(mark, fg.opacity(0.15), BorderStyle::Solid),
                        });
                    } else if let Some(v) = p.value {
                        dot(window, at(x, scale.y(v)), 2.5, accent.opacity(0.4), None);
                    }
                }
                let average: Vec<_> =
                    points.iter().enumerate().filter_map(|(i, p)| Some(at(scale.x(i, width), scale.y(p.average?)))).collect();
                line(window, &average, 2.0, accent, None);
                if let Some(i) = hover {
                    let x = scale.x(i, width);
                    line(window, &[at(x, TOP), at(x, HEIGHT - scale.bottom)], 1.0, fg.opacity(0.5), None);
                    if let Some(v) = points[i].average {
                        dot(window, at(x, scale.y(v)), 4.0, accent, None);
                    }
                }
            },
        )
        .size_full();
        let width = self.bounds.get().size.width.as_f32();
        div()
            .id("trend")
            .relative()
            .w_full()
            .h(px(HEIGHT))
            .role(Role::Image)
            .aria_label(match self.kind {
                Kind::Runs => format!("{}: 5-run average per run", self.label),
                _ => format!("{}: 5-match average per match", self.label),
            })
            .child(area)
            .children(ticks.map(|t| {
                label(scale.y(t)).left_0().w(px(LEFT - 6.0)).text_right().text_color(cx.theme().muted_foreground).child(self.tick(t))
            }))
            .children(self.reference.as_ref().map(|(name, v)| {
                label(scale.y(*v) - 8.0)
                    .right(px(RIGHT))
                    .text_color(cx.theme().muted_foreground)
                    .child(format!("{name} {}", self.text(Some(*v))))
            }))
            .children(self.hover.map(|i| self.tooltip(i, width, cx)))
            .on_mouse_move(cx.listener(|trend, event: &MouseMoveEvent, _, cx| {
                let bounds = trend.bounds.get();
                let x = (event.position.x - bounds.origin.x).as_f32();
                let hover = trend.scale().nearest(x, bounds.size.width.as_f32());
                if hover != trend.hover {
                    trend.hover = hover;
                    cx.notify();
                }
            }))
            .on_hover(cx.listener(|trend, over: &bool, _, cx| {
                if !over {
                    trend.hover = None;
                    cx.notify();
                }
            }))
    }
}

/// A row's dot strip on Compare: the baseline as a hollow dot and you as a
/// filled one, on a scale from zero to the row's largest value, so distance
/// means size.
pub fn strip(metric: &Metric, you: Option<f64>, theirs: Option<f64>, width: f32, cx: &App) -> impl IntoElement + use<> {
    const PAD: f32 = 10.0;
    let values = || theirs.into_iter().chain(you);
    let lo = values().fold(0.0, f64::min);
    let mut hi = values().fold(0.0, f64::max) * 1.05;
    if metric.unit == Unit::Percent {
        hi = hi.min(100.0);
    }
    if hi <= lo {
        hi = lo + 1.0;
    }
    let x = move |v: f64| PAD + ((v - lo) / (hi - lo)) as f32 * (width - 2.0 * PAD);
    let (grid, fg, accent) = (cx.theme().border, cx.theme().muted_foreground, cx.theme().chart_2);
    canvas(
        |_, _, _| (),
        move |area, _, window, _| {
            let mid = area.size.height.as_f32() / 2.0;
            let at = |x: f32| area.origin + point(px(x), px(mid));
            line(window, &[at(PAD), at(width - PAD)], 2.0, grid, None);
            if let Some(v) = theirs {
                dot(window, at(x(v)), 5.0, fg, Some(1.5));
            }
            if let Some(v) = you {
                dot(window, at(x(v)), 5.5, accent, None);
            }
        },
    )
    .w(px(width))
    .h(px(22.))
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;
    use cs2_view::data::metric;

    #[test]
    fn the_range_fits_what_is_shown() {
        let of = |key, values: &[f64]| {
            let trend = Trend::new(metric(key).unwrap(), Vec::new(), None);
            range(trend.kind, trend.unit, values.iter().copied())
        };
        assert_eq!(of("win_rate", &[40.0]), (0.0, 100.0));
        let (lo, hi) = of("adr", &[50.0, 100.0]);
        assert!(lo < 50.0 && hi > 100.0);
        assert_eq!(of("kast", &[60.0, 100.0]).1, 100.0, "no share is above 100%");
        let (lo, hi) = of("adr", &[80.0, 80.0]);
        assert!(lo < 80.0 && hi > 80.0, "one value still has a range");
    }

    #[test]
    fn the_pointer_picks_the_nearest_point() {
        let scale = Scale { lo: 0.0, hi: 1.0, bottom: 14.0, points: 5 };
        let width = LEFT + RIGHT + 400.0;
        assert_eq!(scale.nearest(0.0, width), Some(0));
        assert_eq!(scale.nearest(LEFT + 149.0, width), Some(1));
        assert_eq!(scale.nearest(LEFT + 151.0, width), Some(2));
        assert_eq!(Scale { points: 0, ..scale }.nearest(10.0, width), None);
    }
}
