//! Crosshair: the crosshair you played each match with, read from the
//! demos, and how you did with each. The newest is your current one.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::crosshair::{Crosshair, Outline, Shape};
use gtk::cairo;

use crate::data::{self, CrosshairUse, metric};
use crate::ui::{self, date, plural};
use crate::{App, LocalFuture, background, layout};

/// The numbers of a crosshair, beside its win rate.
const TILES: [&str; 6] = ["rating", "hs_kills", "kd", "adr", "spray_accuracy", "crosshair"];
/// How much larger than on a 1080p screen the crosshairs are drawn.
const ZOOM_LARGE: f64 = 3.0;
const ZOOM_SMALL: f64 = 2.0;

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        if s.matches.is_empty() {
            return Ok(super::no_matches("prem-track-crosshair-symbolic", s.other_modes));
        }
        let (db, steamid) = (app.db.clone(), s.steamid);
        let x = background(move || data::crosshairs(&db, steamid)).await?;
        let content = ui::vbox(6);
        content.append(&ui::styled("Crosshair", &["title-1"]));
        let intro = match x.uses.len() {
            0 => "The crosshair you play each match with, read from its demo, and how you do with it.".to_string(),
            n => format!(
                "{} you played with, read from the demos, and how you did with each. Pick one to see its numbers.",
                plural(n, "crosshair", "crosshairs")
            ),
        };
        content.append(&ui::styled(&intro, &["dim-label"]));
        super::append_missing(&content, &app, x.missing, "a crosshair");
        if x.uses.is_empty() {
            let none = ui::styled("No crosshair recorded in your matches yet.", &["dim-label"]);
            none.set_margin_top(18);
            content.append(&none);
            return Ok(ui::page(&content, 1100).upcast());
        }

        let uses = Rc::new(x.uses);
        let detail = adw::Bin::new();
        content.append(&detail);
        content.append(&ui::section_title("Every crosshair"));
        let cards = ui::flow();
        cards.set_margin_top(6);
        let buttons: Rc<Vec<gtk::Button>> = Rc::new((0..uses.len()).map(|i| card(&uses[i], i == 0)).collect());
        let show = {
            let (uses, detail, buttons, weak) = (uses.clone(), detail.clone(), buttons.clone(), Rc::downgrade(&app));
            move |i: usize| {
                let Some(app) = weak.upgrade() else { return };
                detail.set_child(Some(&crosshair_detail(&app, &uses[i], i == 0)));
                for (j, b) in buttons.iter().enumerate() {
                    if j == i {
                        b.add_css_class("chosen");
                    } else {
                        b.remove_css_class("chosen");
                    }
                }
            }
        };
        let show = Rc::new(show);
        for (i, b) in buttons.iter().enumerate() {
            let show = show.clone();
            b.connect_clicked(move |_| show(i));
            ui::flow_add(&cards, b, 200);
        }
        content.append(&cards);
        show(0);
        Ok(ui::page(&content, 1100).upcast())
    })
}

fn record(u: &CrosshairUse) -> String {
    ui::record(u.wins, u.losses, u.ties)
}

fn when(u: &CrosshairUse) -> String {
    if date(u.first_used) == date(u.last_used) {
        date(u.last_used)
    } else {
        format!("{} – {}", date(u.first_used), date(u.last_used))
    }
}

/// The crosshair picked: drawn large with its code, its numbers, and its settings.
fn crosshair_detail(app: &Rc<App>, u: &CrosshairUse, current: bool) -> gtk::Widget {
    let content = ui::vbox(6);
    let title = if current { "Your current crosshair".to_string() } else { format!("Used {}", when(u)) };
    content.append(&ui::section_title(&title));

    let shown = ui::card();
    shown.append(&preview(u.crosshair.clone(), 220, ZOOM_LARGE));
    let code = ui::hbox(6);
    let text = ui::styled(&u.code, &["monospace", "caption"]);
    text.set_selectable(true);
    text.set_hexpand(true);
    text.set_wrap(false);
    text.set_ellipsize(gtk::pango::EllipsizeMode::Middle);
    code.append(&text);
    let copy = ui::icon_button("edit-copy-symbolic", "Copy the crosshair code, to paste it into the game");
    let (weak, value) = (Rc::downgrade(app), u.code.clone());
    copy.connect_clicked(move |b| {
        b.clipboard().set_text(&value);
        if let Some(app) = weak.upgrade() {
            app.toast("Crosshair code copied");
        }
    });
    code.append(&copy);
    shown.append(&code);

    let tiles = ui::flow();
    tiles.set_max_children_per_line(3);
    let note = |text: &str| ui::styled(text, &["caption", "dim-label"]).upcast::<gtk::Widget>();
    let value = |key: &str| ui::metric_label(metric(key).expect("known metric"), u.values.key(key), &["value", "numeric"]);
    ui::flow_add(&tiles, &ui::tile_with("Win rate", &value("win_rate"), &note(&record(u))), 130);
    let played = plural(u.matches, "match", "matches");
    for key in TILES.into_iter().filter(|key| u.values.key(key).is_some()) {
        let label = metric(key).expect("known metric").label;
        ui::flow_add(&tiles, &ui::tile_with(label, &value(key), &note(&played)), 130);
    }
    content.append(&layout::beside(&tiles, &shown, 360, 420, 12));

    match &u.crosshair {
        Some(c) => {
            content.append(&ui::section_title("Settings"));
            content.append(&settings(c));
        }
        None => content.append(&ui::styled("This app can't read this crosshair code, so it can't draw it or show its settings.", &["dim-label"])),
    }
    content.upcast()
}

/// The crosshair's settings as small tiles, as the game names them.
fn settings(c: &Crosshair) -> gtk::FlowBox {
    let yes_no = |b: bool| if b { "On" } else { "Off" }.to_string();
    let outline = match c.outline {
        Outline::None => "Off".to_string(),
        Outline::Full => "On".to_string(),
        Outline::Half => "Half".to_string(),
    };
    let [r, g, b, a] = c.color;
    let rows = [
        ("Style", c.style_name().to_string(), String::new()),
        ("Colour", c.hex(), format!("{r}, {g}, {b}")),
        ("Alpha", format!("{a}"), "of 255".into()),
        ("Length", format!("{}", c.length), String::new()),
        ("Thickness", format!("{}", c.thickness), String::new()),
        ("Gap", format!("{}", c.gap), String::new()),
        ("Outline", outline, String::new()),
        ("Centre dot", yes_no(c.center_dot), String::new()),
        ("T style", yes_no(c.t_style), String::new()),
        ("Follow recoil", yes_no(c.follow_recoil), String::new()),
        ("Screen height", format!("{}", c.screen_height), "pixels it was made on".into()),
    ];
    let flow = ui::flow();
    for (title, value, note) in rows {
        let note = ui::styled(&note, &["caption", "dim-label"]);
        let tile = ui::tile_with(title, &ui::styled(&value, &["heading", "numeric"]), &note.upcast());
        ui::flow_add(&flow, &tile, 130);
    }
    flow
}

/// A crosshair in the list: drawn small, when it was used last, and how you did.
fn card(u: &CrosshairUse, current: bool) -> gtk::Button {
    let b = ui::vbox(6);
    let top = ui::hbox(6);
    let when = ui::vbox(0);
    when.set_hexpand(true);
    when.append(&ui::styled("Last used", &["caption", "dim-label"]));
    when.append(&ui::styled(&date(u.last_used), &["heading"]));
    top.append(&when);
    if current {
        let badge = ui::styled("Current", &["caption", "accent"]);
        badge.set_valign(gtk::Align::Start);
        top.append(&badge);
    }
    b.append(&top);
    b.append(&preview(u.crosshair.clone(), 110, ZOOM_SMALL));
    let line = |title: &str, value: gtk::Label| {
        let row = ui::hbox(6);
        let t = ui::styled(title, &["caption", "dim-label"]);
        t.set_hexpand(true);
        row.append(&t);
        value.set_wrap(false);
        value.add_css_class("caption");
        row.append(&value);
        b.append(&row);
    };
    let value = |key: &str| ui::metric_label(metric(key).expect("known metric"), u.values.key(key), &["numeric"]);
    line("Matches", ui::styled(&u.matches.to_string(), &["numeric"]));
    line("Win rate", ui::styled(&format!("{} ({})", ui::fmt(metric("win_rate").expect("known metric").unit, u.values.key("win_rate")), record(u)), &["numeric"]));
    line("Rating", value("rating"));
    line("Headshot kills", value("hs_kills"));
    let button = gtk::Button::builder().child(&b).build();
    button.add_css_class("card");
    button.add_css_class("crosshair-card");
    button.update_property(&[gtk::accessible::Property::Label(&format!(
        "Crosshair last used {}, {}",
        date(u.last_used),
        plural(u.matches, "match", "matches")
    ))]);
    button
}

/// The crosshair over a plain scene, `zoom` times its size on a 1080p screen.
fn preview(c: Option<Crosshair>, height: i32, zoom: f64) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder().content_height(height).hexpand(true).build();
    area.add_css_class("crosshair-scene");
    area.update_property(&[gtk::accessible::Property::Label(&match &c {
        Some(c) => format!("Crosshair preview: {}, {}", c.style_name(), c.hex()),
        None => "No preview: unreadable crosshair code".to_string(),
    })]);
    area.set_draw_func(move |_, cr, w, h| {
        let (w, h) = (w as f64, h as f64);
        // A wall and a floor, in the muted colours of a map.
        let scene = cairo::LinearGradient::new(0.0, 0.0, 0.0, h);
        scene.add_color_stop_rgb(0.0, 0.42, 0.45, 0.50);
        scene.add_color_stop_rgb(0.58, 0.56, 0.53, 0.47);
        scene.add_color_stop_rgb(0.62, 0.44, 0.40, 0.34);
        scene.add_color_stop_rgb(1.0, 0.33, 0.30, 0.26);
        let _ = cr.set_source(&scene);
        let _ = cr.paint();
        if let Some(c) = &c {
            draw_crosshair(cr, c, (w / 2.0).floor(), (h / 2.0).floor(), zoom);
        }
    });
    area
}

/// Draw `c` centred on (cx, cy). The game draws at rest what this draws:
/// a dynamic crosshair opens up while moving and shooting.
fn draw_crosshair(cr: &cairo::Context, c: &Crosshair, cx: f64, cy: f64, zoom: f64) {
    // One of the crosshair's pixels, on this screen.
    let px = zoom * 1080.0 / c.screen_height as f64;
    let thick = (c.thickness as f64 * px).max(1.0).round();
    // As the game draws it: each arm starts `gap` pixels from the centre
    // pixel, so the hole between them is `2 × gap − 1` wide and a gap of 0
    // closes the cross. A negative gap only shortens the arms.
    let reach = ((c.gap as f64 - 0.5 + c.length as f64) * px).max(0.0);
    let gap = ((c.gap as f64 - 0.5) * px).clamp(0.0, reach);
    let length = reach - gap;
    let outline = match c.outline {
        Outline::None => 0.0,
        Outline::Full => px.max(1.0).round(),
        Outline::Half => (px / 2.0).max(1.0).round(),
    };
    let rgba = |[r, g, b, a]: [u8; 4]| (r as f64 / 255.0, g as f64 / 255.0, b as f64 / 255.0, a as f64 / 255.0);
    let (fill, edge) = (rgba(c.color), rgba(c.outline_color));
    let half = (thick / 2.0).floor();
    // The middle of the arms' bands, on a pixel's centre when they are odd.
    let (mx, my) = (cx - half + thick / 2.0, cy - half + thick / 2.0);
    // From `from` to `to` away from `mid`, in whole pixels.
    let span = |mid: f64, from: f64, to: f64| {
        let (a, b) = ((mid + from).round(), (mid + to).round());
        (a.min(b), (a - b).abs())
    };
    let mut rects: Vec<(f64, f64, f64, f64)> = Vec::new();
    let mut ring: Option<(f64, Shape)> = None;
    match c.shape() {
        Shape::Cross if length > 0.0 => {
            for (from, to) in [(gap, reach), (-gap, -reach)] {
                let (x, w) = span(mx, from, to);
                rects.push((x, cy - half, w, thick));
            }
            let (y, h) = span(my, gap, reach);
            rects.push((cx - half, y, thick, h));
            if !c.t_style {
                let (y, h) = span(my, -gap, -reach);
                rects.push((cx - half, y, thick, h));
            }
        }
        Shape::Circle | Shape::Square => ring = Some((gap + length / 2.0, c.shape())),
        Shape::Quad if length > 0.0 => {
            // An L at each corner of a square around the centre.
            let r = gap + length;
            let arm = (length / 2.0).max(thick);
            for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                let (x, y) = ((mx + sx * r).round(), (my + sy * r).round());
                let left = if sx < 0.0 { x } else { x - arm };
                let top = if sy < 0.0 { y } else { y - thick };
                rects.push((left, top, arm, thick));
                let left = if sx < 0.0 { x } else { x - thick };
                let top = if sy < 0.0 { y } else { y - arm };
                rects.push((left, top, thick, arm));
            }
        }
        _ => {}
    }
    if c.center_dot || c.shape() == Shape::Dot {
        rects.push((cx - half, cy - half, thick, thick));
    }

    let paint = |(r, g, b, a): (f64, f64, f64, f64)| cr.set_source_rgba(r, g, b, a);
    if let Some((radius, shape)) = ring {
        let path = |extra: f64| {
            cr.new_path();
            match shape {
                Shape::Circle => cr.arc(mx, my, radius, 0.0, std::f64::consts::TAU),
                _ => cr.rectangle(mx - radius, my - radius, 2.0 * radius, 2.0 * radius),
            }
            cr.set_line_width(thick + 2.0 * extra);
        };
        if outline > 0.0 {
            path(outline);
            paint(edge);
            let _ = cr.stroke();
        }
        path(0.0);
        paint(fill);
        let _ = cr.stroke();
    }
    if outline > 0.0 {
        paint(edge);
        for (x, y, w, h) in &rects {
            cr.rectangle(x - outline, y - outline, w + 2.0 * outline, h + 2.0 * outline);
        }
        let _ = cr.fill();
    }
    paint(fill);
    for (x, y, w, h) in &rects {
        cr.rectangle(*x, *y, *w, *h);
    }
    let _ = cr.fill();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `code` drawn at the size the game draws it, as rows of `#` (crosshair)
    /// and `.` (background).
    fn pixels(c: &Crosshair, size: i32) -> Vec<String> {
        let surface = cairo::ImageSurface::create(cairo::Format::Rgb24, size, size).expect("surface");
        {
            let cr = cairo::Context::new(&surface).expect("context");
            draw_crosshair(&cr, c, (size / 2) as f64, (size / 2) as f64, c.screen_height as f64 / 1080.0);
        }
        let stride = surface.stride() as usize;
        let data = surface.take_data().expect("data");
        (0..size as usize)
            .map(|y| (0..size as usize).map(|x| if data[y * stride + x * 4 + 1] > 128 { '#' } else { '.' }).collect())
            .collect()
    }

    #[test]
    fn draws_the_gap_as_the_game_does() {
        // Static cross, thickness 3, length 3, gap 2, as the game's own
        // preview draws it: a hole as wide as an arm is thick.
        let mut c = Crosshair::decode("CSheQOJAj3EcmR3M4E85wODx6QVOXP3E8Dat2KjUE3UFTY").expect("valid code");
        let current = pixels(&c, 15);
        let expected = [
            "...............",
            "...............",
            "...............",
            "......###......",
            "......###......",
            "......###......",
            "...###...###...",
            "...###...###...",
            "...###...###...",
            "......###......",
            "......###......",
            "......###......",
            "...............",
            "...............",
            "...............",
        ];
        assert_eq!(current, expected);

        // A gap of 0 closes the cross: each arm starts on the centre pixel.
        c.gap = 0;
        let closed = pixels(&c, 15);
        assert_eq!(closed[7], ".....#####.....");
        assert_eq!(closed[4], "...............");
        assert_eq!(closed[5], "......###......");
    }
}
