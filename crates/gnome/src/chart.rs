//! Charts drawn with Cairo: a trend line per metric and the dot strips on
//! the Compare tab. Colours come from the current style, so they follow
//! dark mode and the accent colour.

use std::cell::Cell;
use std::rc::Rc;

use adw::prelude::*;
use cs2_analysis::MatchResult;
use cs2_analysis::trends::{Metric, Unit};
use gtk::{cairo, gdk, pango};

use crate::ui::{fmt, tick};

pub struct Point {
    pub value: Option<f64>,
    pub average: Option<f64>,
    pub result: MatchResult,
    /// "Dec 12, 2026 · Mirage"
    pub label: String,
}

struct Trend {
    metric: &'static Metric,
    points: Vec<Point>,
    reference: Option<(String, f64)>,
}

const HEIGHT: i32 = 140;
const LEFT: f64 = 46.0;
const RIGHT: f64 = 10.0;
const TOP: f64 = 10.0;

impl Trend {
    fn win_rate(&self) -> bool {
        self.metric.key == "win_rate"
    }

    fn bottom(&self) -> f64 {
        if self.win_rate() { 24.0 } else { 14.0 }
    }

    fn x(&self, i: usize, width: f64) -> f64 {
        let n = self.points.len();
        if n <= 1 { LEFT } else { LEFT + i as f64 / (n - 1) as f64 * (width - LEFT - RIGHT) }
    }

    /// The value range shown, padded a little.
    fn range(&self) -> (f64, f64) {
        if self.win_rate() {
            return (0.0, 100.0);
        }
        let values: Vec<f64> = self
            .points
            .iter()
            .flat_map(|p| [p.average, p.value])
            .flatten()
            .chain(self.reference.as_ref().map(|r| r.1))
            .collect();
        let (mut lo, mut hi) = values.iter().fold((f64::MAX, f64::MIN), |(lo, hi), &v| (lo.min(v), hi.max(v)));
        if hi <= lo {
            let pad = if lo.abs() > 0.0 { lo.abs() * 0.1 } else { 1.0 };
            lo -= pad;
            hi += pad;
        }
        let pad = (hi - lo) * 0.08;
        lo = if lo >= 0.0 { (lo - pad).max(0.0) } else { lo - pad };
        hi = if self.metric.unit == Unit::Percent { (hi + pad).min(100.0) } else { hi + pad };
        (lo, hi)
    }

    fn nearest(&self, x: f64, width: f64) -> Option<usize> {
        (0..self.points.len()).min_by(|&a, &b| (self.x(a, width) - x).abs().total_cmp(&(self.x(b, width) - x).abs()))
    }
}

pub(crate) fn set(cr: &cairo::Context, c: &gdk::RGBA, alpha: f32) {
    cr.set_source_rgba(c.red() as f64, c.green() as f64, c.blue() as f64, (c.alpha() * alpha) as f64);
}

pub(crate) fn accent() -> gdk::RGBA {
    adw::StyleManager::default().accent_color_rgba()
}

/// Small text at (x, y); `align` 0 = left, 0.5 = centre, 1 = right edge at x.
fn text(widget: &impl IsA<gtk::Widget>, cr: &cairo::Context, s: &str, x: f64, y: f64, align: f64) {
    let layout = widget.create_pango_layout(Some(s));
    let attrs = pango::AttrList::new();
    attrs.insert(pango::AttrFloat::new_scale(0.75));
    attrs.insert(pango::AttrFontFeatures::new("tnum"));
    layout.set_attributes(Some(&attrs));
    let (_, logical) = layout.pixel_extents();
    cr.move_to(x - logical.width() as f64 * align, y - logical.height() as f64 / 2.0);
    pangocairo::functions::show_layout(cr, &layout);
}

/// A line for the average of the last 5 matches at each point, with single
/// matches as faint dots (win rate: a win/loss strip instead).
pub fn trend(metric: &'static Metric, points: Vec<Point>, reference: Option<(String, f64)>) -> gtk::DrawingArea {
    let data = Rc::new(Trend { metric, points, reference });
    let hover: Rc<Cell<Option<f64>>> = Rc::default();
    let area = gtk::DrawingArea::builder().content_height(HEIGHT).hexpand(true).has_tooltip(true).build();
    area.update_property(&[gtk::accessible::Property::Label(&format!("{}: 5-match average per match", metric.label))]);

    let (d, h) = (data.clone(), hover.clone());
    area.set_draw_func(move |area, cr, width, height| {
        let (w, hgt) = (width as f64, height as f64);
        let fg = area.color();
        let accent = accent();
        let (lo, hi) = d.range();
        let bottom = d.bottom();
        let y = |v: f64| TOP + (1.0 - (v - lo) / (hi - lo)) * (hgt - TOP - bottom);
        cr.set_line_width(1.0);

        for t in [lo, (lo + hi) / 2.0, hi] {
            set(cr, &fg, 0.1);
            cr.move_to(LEFT, y(t).round() + 0.5);
            cr.line_to(w - RIGHT, y(t).round() + 0.5);
            let _ = cr.stroke();
            set(cr, &fg, 0.55);
            text(area, cr, &tick(d.metric.unit, t), LEFT - 6.0, y(t), 1.0);
        }

        if let Some((label, v)) = &d.reference {
            set(cr, &fg, 0.5);
            cr.set_line_width(1.5);
            cr.set_dash(&[4.0, 3.0], 0.0);
            cr.move_to(LEFT, y(*v));
            cr.line_to(w - RIGHT, y(*v));
            let _ = cr.stroke();
            cr.set_dash(&[], 0.0);
            set(cr, &fg, 0.7);
            text(area, cr, &format!("{label} {}", fmt(d.metric.unit, Some(*v))), w - RIGHT, y(*v) - 8.0, 1.0);
        }

        if d.win_rate() {
            for (i, p) in d.points.iter().enumerate() {
                let (cx, cy) = (d.x(i, w), hgt - 8.0);
                cr.rectangle(cx - 2.5, cy - 4.0, 5.0, 8.0);
                match p.result {
                    MatchResult::Win => {
                        set(cr, &accent, 1.0);
                        let _ = cr.fill();
                    }
                    MatchResult::Loss => {
                        set(cr, &fg, 0.45);
                        cr.set_line_width(1.2);
                        let _ = cr.stroke();
                    }
                    MatchResult::Tie => {
                        set(cr, &fg, 0.15);
                        let _ = cr.stroke();
                    }
                }
            }
        } else {
            set(cr, &accent, 0.3);
            for (i, p) in d.points.iter().enumerate() {
                if let Some(v) = p.value {
                    cr.arc(d.x(i, w), y(v), 2.5, 0.0, std::f64::consts::TAU);
                    let _ = cr.fill();
                }
            }
        }

        set(cr, &accent, 1.0);
        cr.set_line_width(2.0);
        cr.set_line_join(cairo::LineJoin::Round);
        cr.set_line_cap(cairo::LineCap::Round);
        let mut first = true;
        for (i, p) in d.points.iter().enumerate() {
            let Some(v) = p.average else { continue };
            if first {
                cr.move_to(d.x(i, w), y(v));
                first = false;
            } else {
                cr.line_to(d.x(i, w), y(v));
            }
        }
        let _ = cr.stroke();

        if let Some(i) = h.get().and_then(|x| d.nearest(x, w)) {
            let x = d.x(i, w).round() + 0.5;
            set(cr, &fg, 0.5);
            cr.set_line_width(1.0);
            cr.move_to(x, TOP);
            cr.line_to(x, hgt - bottom);
            let _ = cr.stroke();
            if let Some(v) = d.points[i].average {
                set(cr, &accent, 1.0);
                cr.arc(x, y(v), 4.0, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        }
    });

    let motion = gtk::EventControllerMotion::new();
    let (a, h) = (area.clone(), hover.clone());
    motion.connect_motion(move |_, x, _| {
        h.set(Some(x));
        a.queue_draw();
    });
    let (a, h) = (area.clone(), hover);
    motion.connect_leave(move |_| {
        h.set(None);
        a.queue_draw();
    });
    area.add_controller(motion);

    let d = data;
    area.connect_query_tooltip(move |area, x, _, _, tooltip| {
        let Some(i) = d.nearest(x as f64, area.width() as f64) else { return false };
        let p = &d.points[i];
        let single = if d.win_rate() { crate::ui::result_word(p.result).to_string() } else { fmt(d.metric.unit, p.value) };
        let label = gtk::glib::markup_escape_text(&p.label);
        let single = gtk::glib::markup_escape_text(&single);
        tooltip.set_markup(Some(&if d.metric.is_standing() {
            format!("{label}\nAfter this match: <b>{single}</b>")
        } else {
            let average = fmt(d.metric.unit, p.average);
            format!("{label}\nThis match: <b>{single}</b>\n5-match average: <b>{}</b>", gtk::glib::markup_escape_text(&average))
        }));
        true
    });
    area
}

/// A row's dot strip on Compare: baselines as hollow dots and you as a filled
/// dot, on a scale from zero to the row's largest value, so distance means size.
pub fn strip(metric: &'static Metric, you: Option<f64>, groups: Vec<(String, Option<f64>)>) -> gtk::DrawingArea {
    const W: f64 = 220.0;
    const P: f64 = 10.0;
    let values: Vec<f64> = groups.iter().filter_map(|g| g.1).chain(you).collect();
    let lo = values.iter().copied().fold(0.0, f64::min);
    let mut hi = values.iter().copied().fold(0.0, f64::max) * 1.05;
    if metric.unit == Unit::Percent {
        hi = hi.min(100.0);
    }
    if hi <= lo {
        hi = lo + 1.0;
    }
    let x = move |v: f64| P + (v - lo) / (hi - lo) * (W - 2.0 * P);
    let area = gtk::DrawingArea::builder().content_width(W as i32).content_height(22).has_tooltip(true).valign(gtk::Align::Center).build();
    if values.is_empty() {
        return area;
    }
    let groups = Rc::new(groups);
    let g = groups.clone();
    area.set_draw_func(move |area, cr, _, height| {
        let fg = area.color();
        let mid = height as f64 / 2.0;
        set(cr, &fg, 0.12);
        cr.set_line_width(2.0);
        cr.move_to(P, mid);
        cr.line_to(W - P, mid);
        let _ = cr.stroke();
        for v in g.iter().filter_map(|g| g.1) {
            cr.arc(x(v), mid, 4.5, 0.0, std::f64::consts::TAU);
            set(cr, &fg, 0.5);
            let _ = cr.stroke();
        }
        if let Some(v) = you {
            cr.arc(x(v), mid, 5.5, 0.0, std::f64::consts::TAU);
            set(cr, &accent(), 1.0);
            let _ = cr.fill();
        }
    });
    area.connect_query_tooltip(move |_, px, _, _, tooltip| {
        let px = px as f64;
        let mut lines: Vec<String> = Vec::new();
        if let Some(v) = you.filter(|&v| (x(v) - px).abs() <= 7.0) {
            lines.push(format!("You: {}", fmt(metric.unit, Some(v))));
        }
        for (label, v) in groups.iter() {
            if let Some(v) = v.filter(|&v| (x(v) - px).abs() <= 7.0) {
                lines.push(format!("{label}: {}", fmt(metric.unit, Some(v))));
            }
        }
        if lines.is_empty() {
            return false;
        }
        tooltip.set_text(Some(&lines.join("\n")));
        true
    });
    area
}
