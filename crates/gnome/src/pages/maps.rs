//! Maps: your record and numbers on every map you have played, and for the
//! one picked, a briefing for your next match there, and a heatmap of where
//! you got your kills and where you died.

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::Arc;

use adw::prelude::*;
use anyhow::Result;
use cs2_cli::{briefing, habits};
use gtk::{cairo, glib};

use crate::data::{self, EventKind, MapEvent, MapStats, Maps, Side, metric};
use crate::ui::{self, boxed_list, date, fmt, map_name, plural};
use cs2_analysis::trends::Unit;
use super::ai_panel::{MatchNames, Panel, Text, line, moment_row, paragraph};
use super::replay::Level;
use crate::{App, LocalFuture, background};

/// Kills and deaths keep these colours wherever they show; told apart by
/// shape too (a dot and a cross).
const KILL_COLOR: (f64, f64, f64) = (0.224, 0.529, 0.898);
const DEATH_COLOR: (f64, f64, f64) = (0.902, 0.380, 0.0);
/// Cells across the radar in the density grid.
const GRID: usize = 128;
/// How far one kill or death spreads on the heatmap, in game units (a
/// player is 32 wide).
const SPREAD: f32 = 95.0;
/// Pick up the mark this close to the pointer, in screen pixels.
const HOVER: f64 = 12.0;
const TILES: [&str; 6] = ["rating", "kd", "adr", "kast", "hs_kills", "opening_win"];

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        let (db, steamid) = (app.db.clone(), s.steamid);
        let maps = background(move || data::maps(&db, steamid)).await?;
        if maps.maps.is_empty() {
            return Ok(super::no_matches("mark-location-symbolic", s.other_modes));
        }
        let content = ui::vbox(6);
        content.append(&ui::styled("Maps", &["title-1"]));
        let played: usize = maps.maps.iter().map(|m| m.matches).sum();
        content.append(&ui::styled(
            &format!("{played} matches on {} maps. Pick a map to see where you get kills and where you die.", maps.maps.len()),
            &["dim-label"],
        ));
        if maps.unplaced > 0 {
            content.append(&super::resync_row(
                &app,
                &format!("{} without kill and death positions", plural(maps.unplaced, "match", "matches")),
                "They were saved before positions were recorded. A sync reads their demos again.",
            ));
        }
        if maps.lost > 0 {
            let lost = ui::styled(
                &format!(
                    "{} without kill and death positions: saved before positions were recorded, and the demo is gone or can't be read again.",
                    plural(maps.lost, "match is", "matches are")
                ),
                &["caption", "dim-label"],
            );
            lost.set_max_width_chars(-1);
            content.append(&lost);
        }

        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Single).margin_top(12).build();
        list.add_css_class("boxed-list");
        for m in &maps.maps {
            list.append(&map_row(m));
        }
        content.append(&list);

        let detail = adw::Bin::new();
        content.append(&detail);
        let chosen = app.settings.borrow().maps_map.clone();
        let selected = maps.maps.iter().position(|m| Some(&m.map) == chosen.as_ref()).unwrap_or(0);
        let maps = Rc::new(maps);
        let names = super::ai_panel::match_names(&s);
        let (weak, bin, all) = (Rc::downgrade(&app), detail.clone(), maps.clone());
        // Built once per map: the radar images take a moment to decode.
        let built: RefCell<std::collections::HashMap<usize, gtk::Widget>> = RefCell::default();
        list.connect_row_selected(move |_, row| {
            let Some(index) = row.map(|r| r.index() as usize).filter(|i| *i < all.maps.len()) else { return };
            let m = &all.maps[index];
            let widget = built.borrow_mut().entry(index).or_insert_with(|| map_detail(&weak, steamid, &names, &all, index)).clone();
            bin.set_child(Some(&widget));
            if let Some(app) = weak.upgrade() {
                let changed = app.settings.borrow().maps_map.as_deref() != Some(m.map.as_str());
                if changed {
                    app.settings.borrow_mut().maps_map = Some(m.map.clone());
                    app.settings.borrow().save();
                }
            }
        });
        list.select_row(list.row_at_index(selected as i32).as_ref());
        Ok(ui::page(&content, 1100).upcast())
    })
}

fn record(m: &MapStats) -> String {
    ui::record(m.wins, m.losses, m.ties)
}

/// A metric's value over the map's matches: the rating in its colour.
fn value(m: &MapStats, key: &str, classes: &[&str]) -> gtk::Label {
    ui::metric_label(metric(key).expect("known metric"), m.values.key(key), classes)
}

fn percent(v: Option<f64>) -> String {
    fmt(Unit::Percent, v)
}

/// "#3987e5" for a colour.
fn hex((r, g, b): (f64, f64, f64)) -> String {
    let byte = |c: f64| (c * 255.0).round() as u8;
    format!("#{:02x}{:02x}{:02x}", byte(r), byte(g), byte(b))
}

/// One map in the list: its record, and a few numbers in columns. A narrow
/// list drops the CT and T columns first, then K/D and ADR.
fn map_row(m: &MapStats) -> gtk::ListBoxRow {
    let played = format!("{} · {} · last played {}", plural(m.matches, "match", "matches"), record(m), date(m.last_played));
    let title = ui::row_title(&map_name(&m.map), &played);
    let column = &["metric-value"];
    let columns = [
        ("Win rate", value(m, "win_rate", column)),
        ("CT rounds", ui::styled(&percent(m.ct.win_rate()), column)),
        ("T rounds", ui::styled(&percent(m.t.win_rate()), column)),
        ("Rating", value(m, "rating", column)),
        ("K/D", value(m, "kd", column)),
        ("ADR", value(m, "adr", column)),
    ]
    .map(|(label, number)| ui::number_column(&number, label, 64));
    // By index in the columns above: CT and T rounds, then K/D and ADR.
    ui::number_row(&title, &columns, &[&[1, 2], &[4, 5]], 150)
}

/// How to play the map next time, written by the model on request.
fn briefing_group(app: &Rc<App>, steamid: u64, names: &MatchNames, map: &str) -> gtk::Widget {
    let (weak, names) = (Rc::downgrade(app), names.clone());
    let [read, since, write] = [map, map, map].map(String::from);
    let text = Text {
        key: format!("map/{steamid}/{map}"),
        what: "briefing",
        offer: format!("Get ready for {} from your matches there", map_name(map)),
        button: "Write Briefing",
        read: Arc::new(move |store, engine| briefing::saved(store, steamid, &read, engine)),
        since: Some(Arc::new(move |store, written| habits::matches_since(store, steamid, Some(&since), written))),
        write: Arc::new(move |store, engine, on_text| briefing::write(store, steamid, &write, engine, on_text)),
        show: Box::new(move |written| {
            let content = ui::vbox(12);
            content.append(&paragraph(&written.answer.summary));
            for (side, plan) in written.answer.sides() {
                let list = boxed_list();
                let focus = adw::ActionRow::builder().title(ui::escape(&plan.focus).as_str()).build();
                focus.add_css_class("heading");
                let word = ui::styled(side.short(), &["heading"]);
                word.set_width_chars(3);
                focus.add_prefix(&word);
                list.append(&focus);
                plan.dos.iter().for_each(|text| list.append(&line(text, "object-select-symbolic", "success")));
                plan.avoid.iter().for_each(|text| list.append(&line(text, "dialog-warning-symbolic", "warning")));
                plan.rewatch.iter().for_each(|m| list.append(&moment_row(&weak, steamid, &names, m)));
                content.append(&list);
            }
            content.upcast()
        }),
    };
    let group = Panel::group(app, "Briefing", Some("How to play both sides here, for your next match"), text);
    group.set_margin_top(18);
    group.upcast()
}

/// The picked map: its numbers, a briefing, then the heatmap.
fn map_detail(app: &Weak<App>, steamid: u64, names: &MatchNames, maps: &Rc<Maps>, index: usize) -> gtk::Widget {
    let m = &maps.maps[index];
    let radar_error = maps.radar_error.as_deref();
    let content = ui::vbox(6);
    content.append(&ui::section_title(&map_name(&m.map)));
    let note = |text: &str| ui::styled(text, &["caption", "dim-label"]).upcast::<gtk::Widget>();
    let tiles = ui::flow();
    let tile_value = &["value", "numeric"];
    ui::flow_add(&tiles, &ui::tile_with("Win rate", &value(m, "win_rate", tile_value), &note(&record(m))), 150);
    for (title, side) in [("CT rounds won", m.ct), ("T rounds won", m.t)] {
        let rounds = note(&format!("{} of {} rounds", side.won, side.played));
        ui::flow_add(&tiles, &ui::tile(title, &percent(side.win_rate()), &rounds), 150);
    }
    for key in TILES.into_iter().filter(|key| m.values.key(key).is_some()) {
        let label = metric(key).expect("known metric").label;
        ui::flow_add(&tiles, &ui::tile_with(label, &value(m, key, tile_value), &note("all matches here")), 150);
    }
    content.append(&tiles);
    if let Some(app) = app.upgrade() {
        content.append(&briefing_group(&app, steamid, names, &m.map));
    }

    content.append(&ui::section_title("Kills and deaths"));
    if m.events.is_empty() {
        content.append(&ui::styled("No positions recorded for your matches on this map yet.", &["dim-label"]));
        return content.upcast();
    }
    match Heat::new(maps.clone(), index) {
        Ok(Some(heat)) => content.append(&heat.widget()),
        Ok(None) => content.append(&ui::styled(
            &match radar_error {
                Some(e) => format!("Couldn't download the radar images: {e}"),
                None => format!("There is no radar image for {}.", m.map),
            },
            &["dim-label"],
        )),
        Err(e) => content.append(&ui::styled(&format!("Couldn't load the radar image: {e:#}"), &["dim-label"])),
    }
    content.upcast()
}

/// What picking one of a filter's choices, by name, does to the heatmap.
type Changed = Box<dyn Fn(&Heat, &str)>;

/// The heatmap of one map, and the filters that narrow it.
struct Heat {
    maps: Rc<Maps>,
    /// Which of `maps` this is.
    index: usize,
    radar: cs2_cli::maps::Radar,
    level: Level,
    /// Kills or deaths only, or both.
    show: Cell<Option<EventKind>>,
    side: Cell<Option<Side>>,
    lower: Cell<bool>,
    /// Density of kills and of deaths under the current filters.
    layers: RefCell<[Option<cairo::ImageSurface>; 2]>,
    area: gtk::DrawingArea,
    legend: gtk::Label,
    places: adw::Bin,
}

/// Where a square radar lands in a `w` × `h` view: its left, top and size.
fn fit(w: f64, h: f64) -> (f64, f64, f64) {
    let size = w.min(h);
    ((w - size) / 2.0, (h - size) / 2.0, size)
}

/// How densely `points` (in grid cells) fall on a [`GRID`] × [`GRID`] grid,
/// each spread over `sigma` cells; the fullest cell is 1.
fn density(points: &[(f32, f32)], sigma: f32) -> Vec<f32> {
    let mut grid = vec![0.0f32; GRID * GRID];
    let reach = (sigma * 3.0).ceil() as i32;
    for &(px, py) in points {
        let (cx, cy) = (px.floor() as i32, py.floor() as i32);
        for y in (cy - reach).max(0)..=(cy + reach).min(GRID as i32 - 1) {
            for x in (cx - reach).max(0)..=(cx + reach).min(GRID as i32 - 1) {
                let (dx, dy) = (x as f32 + 0.5 - px, y as f32 + 0.5 - py);
                grid[y as usize * GRID + x as usize] += (-(dx * dx + dy * dy) / (2.0 * sigma * sigma)).exp();
            }
        }
    }
    let max = grid.iter().copied().fold(0.0, f32::max);
    if max > 0.0 {
        for v in &mut grid {
            *v /= max;
        }
    }
    grid
}

/// A density grid as a picture in one hue: clear where nothing happened,
/// brighter and more solid the more did.
fn paint(grid: &[f32], (r, g, b): (f64, f64, f64)) -> Result<cairo::ImageSurface> {
    let mut surface = cairo::ImageSurface::create(cairo::Format::ARgb32, GRID as i32, GRID as i32)?;
    let stride = surface.stride() as usize;
    {
        let mut data = surface.data()?;
        for (i, &v) in grid.iter().enumerate() {
            if v < 0.06 {
                continue;
            }
            let v = f64::from(v);
            let alpha = v.powf(0.8) * 0.8;
            // Towards white in the busiest spots.
            let lift = 0.45 * v * v;
            let channel = |c: f64| ((c + (1.0 - c) * lift) * alpha * 255.0).round() as u8;
            let at = (i / GRID) * stride + (i % GRID) * 4;
            // Premultiplied ARGB in native byte order.
            let pixel = u32::from_be_bytes([(alpha * 255.0).round() as u8, channel(r), channel(g), channel(b)]);
            data[at..at + 4].copy_from_slice(&pixel.to_ne_bytes());
        }
    }
    surface.mark_dirty();
    Ok(surface)
}

impl Heat {
    /// `None` without a radar image for the map.
    fn new(maps: Rc<Maps>, index: usize) -> Result<Option<Rc<Self>>> {
        let m = &maps.maps[index];
        let Some(radar) = m.radar.clone() else { return Ok(None) };
        let level = Level::load(&radar)?;
        let area = gtk::DrawingArea::builder().has_tooltip(true).build();
        area.set_accessible_role(gtk::AccessibleRole::Img);
        area.update_property(&[gtk::accessible::Property::Label(&format!(
            "Heatmap of your kills and deaths on {}",
            map_name(&m.map)
        ))]);
        let legend = gtk::Label::builder().xalign(0.0).use_markup(true).wrap(true).build();
        let heat = Rc::new(Heat {
            maps,
            index,
            radar,
            level,
            show: Cell::new(None),
            side: Cell::new(None),
            lower: Cell::new(false),
            layers: RefCell::default(),
            area,
            legend,
            places: adw::Bin::new(),
        });
        heat.update();
        Ok(Some(heat))
    }

    /// Whether the kind filter lets `kind` through.
    fn includes(&self, kind: EventKind) -> bool {
        self.show.get().is_none_or(|k| k == kind)
    }

    /// The events the filters leave, on the level shown.
    fn shown(&self) -> impl Iterator<Item = &MapEvent> {
        let (side, lower) = (self.side.get(), self.lower.get());
        self.maps.maps[self.index].events.iter().filter(move |e| {
            self.includes(e.kind) && side.is_none_or(|s| s == e.side) && self.level.shows(e.at[2], lower)
        })
    }

    /// Redo everything the filters change: the density layers, the legend
    /// and the lists of places.
    fn update(&self) {
        let width = self.level.image.width() as f32;
        let cell = width / GRID as f32;
        let sigma = SPREAD / self.radar.scale / cell;
        let layer = |kind: EventKind, color| {
            let points: Vec<(f32, f32)> = self
                .shown()
                .filter(|e| e.kind == kind)
                .map(|e| {
                    let (x, y) = self.radar.to_image(e.at[0], e.at[1]);
                    (x / cell, y / cell)
                })
                .collect();
            if points.is_empty() { None } else { paint(&density(&points, sigma), color).ok() }
        };
        self.layers.replace([layer(EventKind::Kill, KILL_COLOR), layer(EventKind::Death, DEATH_COLOR)]);

        let count = |kind| self.shown().filter(|e| e.kind == kind).count();
        let mut legend = Vec::new();
        if self.includes(EventKind::Kill) {
            legend.push(format!("<span foreground=\"{}\">●</span> Kills · {}", hex(KILL_COLOR), count(EventKind::Kill)));
        }
        if self.includes(EventKind::Death) {
            legend.push(format!("<span foreground=\"{}\">✕</span> Deaths · {}", hex(DEATH_COLOR), count(EventKind::Death)));
        }
        self.legend.set_markup(&legend.join("      "));
        self.places.set_child(Some(&self.place_lists()));
        self.area.queue_draw();
    }

    /// The places with the most kills and the most deaths, by the map's own
    /// names for them.
    fn place_lists(&self) -> gtk::Box {
        let column = ui::vbox(18);
        for (kind, title) in [(EventKind::Death, "Where you die most"), (EventKind::Kill, "Where you get most kills")] {
            if !self.includes(kind) {
                continue;
            }
            let mut places: Vec<(&str, usize)> = Vec::new();
            let mut total = 0;
            for e in self.shown().filter(|e| e.kind == kind) {
                total += 1;
                let Some(place) = e.place.as_deref() else { continue };
                match places.iter_mut().find(|p| p.0 == place) {
                    Some(p) => p.1 += 1,
                    None => places.push((place, 1)),
                }
            }
            if places.is_empty() {
                continue;
            }
            places.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
            let group = ui::group(title, None);
            for (place, n) in places.into_iter().take(6) {
                let row = adw::ActionRow::builder().title(glib::markup_escape_text(place).as_str()).build();
                let share = ui::styled(&format!("{:.0}%", 100.0 * n as f64 / total as f64), &["dim-label", "numeric"]);
                row.add_suffix(&share);
                row.add_suffix(&ui::styled(&n.to_string(), &["metric-value"]));
                group.add(&row);
            }
            column.append(&group);
        }
        column
    }

    fn widget(self: &Rc<Self>) -> gtk::Widget {
        let content = ui::vbox(10);
        let filters = adw::WrapBox::builder().child_spacing(12).line_spacing(8).build();
        // Weak in every handler on a widget the heatmap owns, so closing the
        // page frees its images.
        let toggles = |names: &[(&str, &str)], changed: Changed| {
            let group = adw::ToggleGroup::new();
            for (name, label) in names {
                group.add(adw::Toggle::builder().name(*name).label(*label).build());
            }
            let heat = Rc::downgrade(self);
            group.connect_active_name_notify(move |g| {
                if let (Some(heat), Some(name)) = (heat.upgrade(), g.active_name()) {
                    changed(&heat, &name);
                    heat.update();
                }
            });
            group
        };
        filters.append(&toggles(
            &[("both", "Kills and deaths"), ("kills", "Kills"), ("deaths", "Deaths")],
            Box::new(|heat, name| {
                heat.show.set(match name {
                    "kills" => Some(EventKind::Kill),
                    "deaths" => Some(EventKind::Death),
                    _ => None,
                })
            }),
        ));
        filters.append(&toggles(
            &[("both", "Both sides"), ("ct", "CT"), ("t", "T")],
            Box::new(|heat, name| {
                heat.side.set(match name {
                    "ct" => Some(Side::Ct),
                    "t" => Some(Side::T),
                    _ => None,
                })
            }),
        ));
        if self.level.has_lower() {
            filters.append(&toggles(
                &[("upper", "Upper level"), ("lower", "Lower level")],
                Box::new(|heat, name| heat.lower.set(name == "lower")),
            ));
        }
        content.append(&filters);

        let heat = Rc::downgrade(self);
        self.area.set_draw_func(move |_, cr, w, h| {
            if let Some(heat) = heat.upgrade() {
                heat.draw(cr, f64::from(w), f64::from(h));
            }
        });
        let heat = Rc::downgrade(self);
        self.area.connect_query_tooltip(move |area, x, y, _, tooltip| {
            let Some(heat) = heat.upgrade() else { return false };
            let Some(e) = heat.nearest(f64::from(x), f64::from(y), f64::from(area.width()), f64::from(area.height())) else {
                return false;
            };
            let what = match e.kind {
                EventKind::Kill => "Kill with",
                EventKind::Death => "Died to",
            };
            let place = e.place.as_deref().map(|p| format!(" at {p}")).unwrap_or_default();
            tooltip.set_markup(Some(&format!(
                "<b>{}</b>\n{} side · round {} · {}",
                glib::markup_escape_text(&format!("{what} {}{place}", super::replay::weapon_name(&e.weapon))),
                e.side.short(),
                e.round,
                glib::markup_escape_text(&date(e.played_at)),
            )));
            true
        });
        // Each mark has its own tooltip: ask again as the pointer moves.
        let motion = gtk::EventControllerMotion::new();
        let area = self.area.clone();
        motion.connect_motion(move |_, _, _| area.trigger_tooltip_query());
        self.area.add_controller(motion);

        let map = ui::vbox(8);
        // As wide as there is room for, up to 480.
        let frame = crate::layout::square(&self.area, 200, 480);
        frame.set_halign(gtk::Align::Center);
        frame.add_css_class("heatmap");
        frame.set_overflow(gtk::Overflow::Hidden);
        map.append(&frame);
        map.append(&self.legend);
        map.append(&ui::styled(
            "Each mark is where you stood. Brighter areas are where more of them happened.",
            &["caption", "dim-label"],
        ));
        self.places.set_size_request(280, -1);
        self.places.set_valign(gtk::Align::Start);
        // The places go under the map when it would be narrower than 360.
        content.append(&crate::layout::beside(&map, &self.places, 360, 320, 18));
        // The handlers above only borrow the heatmap: the widget keeps it
        // alive, and lets go of it when the page is replaced.
        let heat = self.clone();
        content.connect_destroy(move |_| {
            let _ = &heat;
        });
        content.upcast()
    }

    fn on_screen(&self, e: &MapEvent, w: f64, h: f64) -> (f64, f64) {
        let (left, top, size) = fit(w, h);
        let k = size / f64::from(self.level.image.width());
        let (x, y) = self.radar.to_image(e.at[0], e.at[1]);
        (left + f64::from(x) * k, top + f64::from(y) * k)
    }

    /// The shown event closest to the pointer, if one is within reach.
    fn nearest(&self, x: f64, y: f64, w: f64, h: f64) -> Option<&MapEvent> {
        let distance = |e: &MapEvent| {
            let (ex, ey) = self.on_screen(e, w, h);
            (ex - x).hypot(ey - y)
        };
        self.shown().map(|e| (distance(e), e)).filter(|(d, _)| *d <= HOVER).min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, e)| e)
    }

    fn draw(&self, cr: &cairo::Context, w: f64, h: f64) {
        let (left, top, size) = fit(w, h);
        cr.set_source_rgb(0.08, 0.08, 0.09);
        let _ = cr.paint();
        let image = self.level.image(self.lower.get());
        let stretched = |surface: &cairo::ImageSurface, alpha: f64| {
            let _ = cr.save();
            cr.translate(left, top);
            let k = size / f64::from(surface.width());
            cr.scale(k, k);
            let _ = cr.set_source_surface(surface, 0.0, 0.0);
            let _ = cr.paint_with_alpha(alpha);
            let _ = cr.restore();
        };
        // Dimmed, so the heat stands out from the map's own colours.
        stretched(image, 0.6);
        for layer in self.layers.borrow().iter().flatten() {
            stretched(layer, 1.0);
        }

        // Marks shrink a little when there are many, to keep the map readable.
        let count = self.shown().count();
        let r = if count > 600 { 2.0 } else if count > 200 { 2.6 } else { 3.4 };
        for e in self.shown() {
            let (x, y) = self.on_screen(e, w, h);
            let mark = |cr: &cairo::Context| match e.kind {
                EventKind::Kill => cr.arc(x, y, r, 0.0, std::f64::consts::TAU),
                EventKind::Death => {
                    cr.move_to(x - r, y - r);
                    cr.line_to(x + r, y + r);
                    cr.move_to(x + r, y - r);
                    cr.line_to(x - r, y + r);
                }
            };
            // A dark edge keeps marks apart from each other and from the heat.
            cr.set_source_rgba(0.0, 0.0, 0.0, 0.7);
            cr.set_line_cap(cairo::LineCap::Round);
            match e.kind {
                EventKind::Kill => {
                    cr.set_line_width(2.0);
                    mark(cr);
                    let _ = cr.stroke();
                    let (cr_, cg, cb) = KILL_COLOR;
                    cr.set_source_rgb(cr_ + 0.25, cg + 0.25, cb + 0.1);
                    mark(cr);
                    let _ = cr.fill();
                }
                EventKind::Death => {
                    cr.set_line_width(3.6);
                    mark(cr);
                    let _ = cr.stroke();
                    let (cr_, cg, cb) = DEATH_COLOR;
                    cr.set_source_rgb(cr_ + 0.1, cg + 0.25, cb + 0.25);
                    cr.set_line_width(1.6);
                    mark(cr);
                    let _ = cr.stroke();
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Context;
    use gtk::gdk;

    #[test]
    fn density_peaks_where_the_points_are() {
        let grid = density(&[(10.5, 20.5), (10.5, 20.5), (100.5, 100.5)], 2.0);
        let at = |x: usize, y: usize| grid[y * GRID + x];
        assert_eq!(at(10, 20), 1.0);
        assert!((at(100, 100) - 0.5).abs() < 1e-3);
        assert!(at(12, 20) < at(11, 20) && at(11, 20) < 1.0);
        assert_eq!(at(60, 60), 0.0);
        assert!(density(&[], 2.0).iter().all(|v| *v == 0.0));
    }

    /// Draws a real heatmap to a PNG, to look at:
    ///
    ///     PREMTRACK_HEATMAP="<db> <steamid> <map> <out.png>" \
    ///         cargo test -p prem-track-gui renders_a_heatmap -- --ignored
    #[test]
    #[ignore]
    fn renders_a_heatmap() -> Result<()> {
        let args = std::env::var("PREMTRACK_HEATMAP").context("set PREMTRACK_HEATMAP")?;
        let [db, steamid, map, out] = args.split(' ').collect::<Vec<_>>()[..] else {
            anyhow::bail!("PREMTRACK_HEATMAP needs four values");
        };
        gtk::init()?;
        adw::init()?;
        let maps = Rc::new(data::maps(std::path::Path::new(db), steamid.parse()?)?);
        let index = maps.maps.iter().position(|m| m.map == map).context("no matches on that map")?;
        let heat = Heat::new(maps, index)?.context("no radar image")?;
        let (w, h) = (900, 900);
        let surface = cairo::ImageSurface::create(cairo::Format::ARgb32, w, h)?;
        heat.draw(&cairo::Context::new(&surface)?, f64::from(w), f64::from(h));
        let stride = surface.stride() as usize;
        let bytes = glib::Bytes::from(&surface.take_data().map_err(|e| anyhow::anyhow!("{e:?}"))?[..]);
        gdk::MemoryTexture::new(w, h, gdk::MemoryFormat::B8g8r8a8Premultiplied, &bytes, stride).save_to_png(out)?;
        Ok(())
    }
}
