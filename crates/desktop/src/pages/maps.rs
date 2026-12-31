//! Maps: your record and numbers on every map you have played, and for the
//! one picked, in tabs: a briefing for your next match there with a heatmap of
//! where you got your kills and where you died, a guide to playing it, and the
//! finder for throws.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use cs2_analysis::trends::Unit;
use cs2_cli::briefing::{self, Briefing};
use cs2_cli::{habits, maps::Radar, playbook::playbook};
use cs2_view::data::{self, EventKind, MapEvent, MapStats, Maps as Data, Side, Summary};
use cs2_view::format::{date, fmt, map_name};
use cs2_view::settings::MapsTab;
use image::{Rgba, RgbaImage};

use crate::ai::{self, MatchNames, Panel, Text};
use crate::prelude::*;
use crate::radar::{self, Level};
use crate::state::{Load, State, background, follow, load};
use crate::ui::{self, Number};
use crate::chart;
use super::finder::Finder;
use super::guide::Guide;

/// Kills and deaths keep these colours wherever they show; told apart by
/// shape too (a dot and a cross).
const KILL_COLOR: [u8; 3] = [0x39, 0x87, 0xe5];
const DEATH_COLOR: [u8; 3] = [0xe6, 0x61, 0x00];
/// The same for the marks, lighter than the heat under them.
const KILL_MARK: u32 = 0x79c7ff;
const DEATH_MARK: u32 = 0xffa140;
/// Cells across the radar in the density grid.
const GRID: usize = 128;
/// How far one kill or death spreads on the heatmap, in game units (a
/// player is 32 wide).
const SPREAD: f32 = 95.0;
/// Pick up the mark this close to the pointer, in screen pixels.
const HOVER: f32 = 12.0;
/// The heatmap is at most this wide and high.
const HEATMAP: Pixels = px(620.);
const TILES: [&str; 6] = ["rating", "kd", "adr", "kast", "hs_kills", "opening_win"];

pub struct Maps {
    state: Entity<State>,
    data: Load<(Arc<Summary>, Arc<Data>)>,
    /// The map whose details show, by its place in the list.
    picked: usize,
    briefing: Option<Entity<Panel<Briefing>>>,
    /// `None` without a radar image for the map.
    heat: Load<Option<Entity<Heat>>>,
    /// Ready with `heat`. `None` for maps without a playbook, or without a
    /// radar image.
    guide: Option<Entity<Guide>>,
    /// `None` for maps without a list of throws, or without a radar image.
    finder: Load<Option<Entity<Finder>>>,
    _load: [Task<()>; 3],
    _reload: Subscription,
}

impl Maps {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow(&state, cx, Self::load);
        let mut page = Maps {
            state,
            data: Load::Loading,
            picked: 0,
            briefing: None,
            heat: Load::Loading,
            guide: None,
            finder: Load::Loading,
            _load: [Task::ready(()), Task::ready(()), Task::ready(())],
            _reload: reload,
        };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (summary, maps) = self.state.update(cx, |state, cx| (state.summary(cx), state.mine(cx, data::maps)));
        self._load[0] = load(cx, async move { Ok((summary.await?, maps.await?)) }, |page, read, cx| {
            page.data = read;
            if let Load::Ready((_, maps)) = &page.data {
                let chosen = page.state.read(cx).settings.maps_map.clone();
                let picked = maps.maps.iter().position(|m| Some(&m.map) == chosen.as_ref()).unwrap_or(0);
                page.pick(picked, cx);
            }
        });
    }

    /// Show a map's details and remember it.
    fn pick(&mut self, index: usize, cx: &mut Context<Self>) {
        let Load::Ready((summary, maps)) = &self.data else { return };
        let Some(m) = maps.maps.get(index) else { return };
        self.picked = index;
        let text = briefing_text(&self.state, summary.steamid, ai::match_names(summary), &m.map);
        self.briefing = Some(cx.new(|cx| Panel::new(self.state.clone(), text, false, cx)));
        // The radar images take a moment to decode.
        let (radar, maps, map) = (m.radar.clone(), maps.clone(), m.map.clone());
        let (db, steamid, drawn) = (self.state.read(cx).db.clone(), summary.steamid, radar.clone());
        let level = background(cx, move || radar.map(|radar| Ok::<_, anyhow::Error>((Level::load(&radar)?, radar))).transpose());
        let throws = background(cx, {
            let map = map.clone();
            move || {
                let Some(radar) = drawn.filter(|_| cs2_cli::finder::has(&map)) else { return Ok(None) };
                let Some(throws) = data::line_ups(&db, steamid, &map)? else { return Ok(None) };
                Ok(Some((Arc::new(throws), Level::load(&radar)?, radar)))
            }
        });
        self.finder = Load::Loading;
        self._load[2] = load(cx, throws, |page, throws, cx| {
            page.finder = throws.map(|throws| {
                let (throws, level, radar) = throws.as_ref().as_ref()?;
                Some(cx.new(|cx| Finder::new(page.state.clone(), throws.clone(), radar.clone(), level.clone(), cx)))
            });
            page.share_throws(cx);
        });
        (self.heat, self.guide) = (Load::Loading, None);
        self._load[1] = load(cx, level, move |page, level, cx| {
            page.heat = level.map(|level| {
                let (level, radar) = level.as_ref().as_ref()?;
                page.guide = playbook(&maps.maps[index].map).map(|book| {
                    cx.new(|cx| Guide::new(page.state.clone(), book, maps.clone(), index, radar.clone(), level.clone(), cx))
                });
                Some(cx.new(|cx| Heat::new(maps, index, radar.clone(), level.clone(), cx)))
            });
            page.share_throws(cx);
        });
        self.state.update(cx, |state, _| {
            if state.settings.maps_map.as_ref() != Some(&map) {
                state.remember(|settings| settings.maps_map = Some(map));
            }
        });
        cx.notify();
    }

    /// Give the guide the finder's throws, once both are there.
    fn share_throws(&self, cx: &mut Context<Self>) {
        let Some(guide) = &self.guide else { return };
        let throws = match &self.finder {
            Load::Ready(Some(finder)) => Load::Ready(finder.read(cx).throws()),
            Load::Failed(why) => Load::Failed(why.clone()),
            Load::Loading | Load::Ready(None) => return,
        };
        guide.update(cx, |guide, cx| guide.set_throws(throws, cx));
    }

    /// What there is to show of a map.
    fn tabs(m: &MapStats) -> Vec<(&'static str, MapsTab)> {
        let mut tabs = vec![("Your numbers", MapsTab::Numbers)];
        if playbook(&m.map).is_some() {
            tabs.push(("Guide", MapsTab::Guide));
        }
        if cs2_cli::finder::has(&m.map) {
            tabs.push(("Find a throw", MapsTab::Throws));
        }
        tabs
    }

    /// The finder.
    fn throws(&self, cx: &App) -> Div {
        let content = match &self.finder {
            Load::Loading => ui::boxed([ui::working("Getting the throws ready", None, cx)], cx).into_any_element(),
            Load::Ready(Some(finder)) => finder.clone().into_any_element(),
            Load::Ready(None) => ui::dim("There is no radar image to pick a spot on.", cx).into_any_element(),
            Load::Failed(why) => ui::dim(format!("Couldn't get the throws ready: {why}"), cx).into_any_element(),
        };
        let about = "Click a spot on the map to see how to smoke it, flash it or burn it";
        ui::group("Find a throw", Some(about.into()), content, cx)
    }

    /// How to play the map.
    fn guide(&self, m: &MapStats, radar_error: Option<&str>, cx: &App) -> Div {
        let content = match (&self.guide, &self.heat) {
            (Some(guide), _) => guide.clone().into_any_element(),
            (None, heat) => without_radar(heat, m, radar_error, cx),
        };
        ui::group("Guide", Some("Where to stand and what to do as CT, and the T side's plans step by step".into()), content, cx)
    }

    /// The picked map: its tabs, and what the one shown has.
    fn detail(&self, m: &MapStats, radar_error: Option<&str>, width: Pixels, cx: &mut Context<Self>) -> Div {
        let tabs = Self::tabs(m);
        let tab = self.state.read(cx).settings.maps_tab;
        // A map without the tab shows its numbers; the next one with it is on it again.
        let tab = if tabs.iter().any(|(_, t)| *t == tab) { tab } else { MapsTab::Numbers };
        let bar = (tabs.len() > 1).then(|| {
            ui::segments("map-tabs", tabs, tab, |page: &mut Maps, tab, cx| {
                page.state.update(cx, |state, _| state.remember(|settings| settings.maps_tab = tab));
                cx.notify();
            }, cx)
        });
        let content = match tab {
            MapsTab::Numbers => self.numbers(m, radar_error, width, cx),
            MapsTab::Guide => self.guide(m, radar_error, cx),
            MapsTab::Throws => self.throws(cx),
        };
        v_flex().gap_4().child(ui::section_title(map_name(&m.map))).children(bar.map(|bar| h_flex().child(bar))).child(content)
    }

    /// The numbers on a map, a briefing and the heatmap.
    fn numbers(&self, m: &MapStats, radar_error: Option<&str>, width: Pixels, cx: &App) -> Div {
        let p = &m.played;
        let number = |key: &str| {
            let metric = super::known(key);
            (metric.label, ui::metric_value(metric, p.values.get(metric)))
        };
        let (label, win_rate) = number("win_rate");
        let mut tiles = vec![ui::tile(label, win_rate, ui::caption(super::record(p), cx), cx)];
        for (title, side) in [("CT rounds won", m.ct), ("T rounds won", m.t)] {
            let rounds = ui::caption(format!("{} of {} rounds", side.won, side.played), cx);
            tiles.push(ui::tile(title, percent(side.win_rate()), rounds, cx));
        }
        for key in TILES.into_iter().filter(|key| p.values.key(key).is_some()) {
            let (label, value) = number(key);
            tiles.push(ui::tile(label, value, ui::caption("all matches here", cx), cx));
        }
        let heat = if m.events.is_empty() {
            ui::dim("No positions recorded for your matches on this map yet.", cx).into_any_element()
        } else {
            match &self.heat {
                Load::Ready(Some(heat)) => heat.clone().into_any_element(),
                heat => without_radar(heat, m, radar_error, cx),
            }
        };
        let about = "How to play both sides here, for your next match";
        v_flex()
            .gap_4()
            .child(ui::grid(ui::fitting(width, px(150.), 5), tiles))
            .children(self.briefing.clone().map(|panel| ui::group("Briefing", Some(about.into()), panel, cx)))
            .child(ui::section_title("Kills and deaths"))
            .child(heat)
    }
}

impl Render for Maps {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (summary, maps) = match self.data.ready(cx) {
            Ok(data) => data.clone(),
            Err(page) => return page,
        };
        let Some(picked) = maps.maps.get(self.picked) else { return super::no_matches(summary.other_modes, cx) };
        let width = ui::content_width(window, super::WIDTH);
        let played: usize = maps.maps.iter().map(|m| m.played.matches).sum();
        let about = format!("{played} matches on {} maps. Pick a map to see where you get kills and where you die.", maps.maps.len());
        let missing = data::Missing { readable: maps.unplaced, lost: maps.lost };
        let rows = maps.maps.iter().enumerate().map(|(i, m)| {
            let row = ui::clickable(("map", i), map_row(m, width, cx), cx)
                .when(i == self.picked, |d| d.bg(cx.theme().list_active))
                .on_click(cx.listener(move |page, _, _, cx| page.pick(i, cx)));
            ui::keyboard(row, cx)
        });
        let rows = rows.collect::<Vec<_>>();
        let content = v_flex()
            .gap_4()
            .child(super::heading("Maps", about, div(), cx))
            .children(super::missing(missing, "kill and death positions", cx))
            .child(ui::boxed(rows, cx))
            .child(self.detail(picked, maps.radar_error.as_deref(), width, cx));
        ui::page("maps", super::WIDTH, content)
    }
}

/// What stands where a map would be, until its radar image is there or for
/// want of one.
fn without_radar(heat: &Load<Option<Entity<Heat>>>, m: &MapStats, radar_error: Option<&str>, cx: &App) -> AnyElement {
    let why = match (heat, radar_error) {
        (Load::Loading, _) => return div().h(HEATMAP).child(ui::spinner_page()).into_any_element(),
        (Load::Failed(why), _) => format!("Couldn't load the radar image: {why}"),
        (Load::Ready(_), Some(e)) => format!("Couldn't download the radar images: {e}"),
        (Load::Ready(_), None) => format!("There is no radar image for {}.", m.map),
    };
    ui::dim(why, cx).into_any_element()
}

fn percent(v: Option<f64>) -> String {
    fmt(Unit::Percent, v)
}

/// One map in the list: its record, and a few numbers in columns. A narrow
/// list drops the CT and T columns first, then K/D and ADR.
fn map_row(m: &MapStats, width: Pixels, cx: &App) -> AnyElement {
    let p = &m.played;
    let played = format!("{} · {} · last played {}", super::matches(p.matches), super::record(p), date(p.last));
    let shown = |key: &str| fmt(super::known(key).unit, p.values.key(key));
    let numbers = vec![
        Number::new("Win rate", shown("win_rate"), 0),
        Number::new("CT rounds", percent(m.ct.win_rate()), 1),
        Number::new("T rounds", percent(m.t.win_rate()), 1),
        Number::new("Rating", shown("rating"), 0).rated(p.values.key("rating")),
        Number::new("K/D", shown("kd"), 2),
        Number::new("ADR", shown("adr"), 2),
    ];
    ui::number_row(map_name(&m.map), played, numbers, width, cx)
}

/// How to play the map next time, written by the model on request.
fn briefing_text(state: &Entity<State>, steamid: u64, names: MatchNames, map: &str) -> Text<Briefing> {
    let [read, since, write] = [map, map, map].map(String::from);
    let state = state.clone();
    Text {
        key: format!("map/{steamid}/{map}"),
        what: "briefing",
        offer: format!("Get ready for {} from your matches there", map_name(map)),
        button: "Write Briefing",
        model: None,
        read: Arc::new(move |store, engine| briefing::saved(store, steamid, &read, engine)),
        since: Some(Arc::new(move |store, written| habits::matches_since(store, steamid, Some(&since), written))),
        write: Arc::new(move |store, engine, on_text| briefing::write(store, steamid, &write, engine, on_text)),
        show: Rc::new(move |written, cx| {
            let mut content = v_flex().gap_3().child(ui::paragraph(&written.answer.summary));
            for (side, plan) in written.answer.sides() {
                let word = div().w(px(28.)).font_bold().child(side.short());
                let focus = div().font_semibold().child(plan.focus.clone());
                let mut rows = vec![h_flex().px_4().py_2().gap_2().text_sm().child(word).child(focus.flex_1().min_w_0()).into_any_element()];
                rows.extend(plan.dos.iter().map(|text| ui::good_line(text, cx)));
                rows.extend(plan.avoid.iter().map(|text| ui::warning_line(text, cx)));
                rows.extend(plan.rewatch.iter().enumerate().map(|(i, m)| ai::moment(&state, i, steamid, &names, m, cx)));
                content = content.child(ui::boxed(rows, cx).id(side.short()));
            }
            content.into_any_element()
        }),
    }
}

/// The heatmap of one map, and the filters that narrow it.
struct Heat {
    maps: Arc<Data>,
    /// Which of `maps` this is.
    index: usize,
    radar: Radar,
    level: Level,
    /// Kills or deaths only, or both.
    show: Option<EventKind>,
    side: Option<Side>,
    lower: bool,
    /// Density of kills and of deaths under the current filters.
    layers: [Option<Arc<RenderImage>>; 2],
    /// The mark the pointer is on, by its place in the map's events.
    hover: Option<usize>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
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
fn picture(grid: &[f32], color: [u8; 3]) -> Arc<RenderImage> {
    let image = RgbaImage::from_fn(GRID as u32, GRID as u32, |x, y| {
        let v = grid[y as usize * GRID + x as usize];
        // Towards white in the busiest spots. The colour is there in clear
        // cells too: the edge between them is blended.
        let lift = 0.45 * v * v;
        let [r, g, b] = color.map(|c| (f32::from(c) + (255.0 - f32::from(c)) * lift).round() as u8);
        let alpha = if v < 0.06 { 0.0 } else { v.powf(0.8) * 0.8 };
        Rgba([r, g, b, (alpha * 255.0).round() as u8])
    });
    radar::picture(image)
}

impl Heat {
    fn new(maps: Arc<Data>, index: usize, radar: Radar, level: Level, cx: &mut Context<Self>) -> Self {
        let mut heat = Heat {
            maps,
            index,
            radar,
            level,
            show: None,
            side: None,
            lower: false,
            layers: [None, None],
            hover: None,
            bounds: Rc::default(),
        };
        heat.update(cx);
        // The graphics card keeps the pictures until told otherwise.
        cx.on_release(|heat, cx| {
            heat.level.release(cx);
            for image in std::mem::take(&mut heat.layers).into_iter().flatten() {
                cx.drop_image(image, None);
            }
        })
        .detach();
        heat
    }

    fn stats(&self) -> &MapStats {
        &self.maps.maps[self.index]
    }

    /// Whether the kind filter lets `kind` through.
    fn includes(&self, kind: EventKind) -> bool {
        self.show.is_none_or(|k| k == kind)
    }

    /// The events the filters leave, on the level shown, with their places
    /// in the map's events.
    fn shown(&self) -> impl Iterator<Item = (usize, &MapEvent)> {
        self.stats().events.iter().enumerate().filter(|(_, e)| {
            self.includes(e.kind) && self.side.is_none_or(|s| s == e.side) && self.level.shows(e.at[2], self.lower)
        })
    }

    fn count(&self, kind: EventKind) -> usize {
        self.shown().filter(|(_, e)| e.kind == kind).count()
    }

    /// Redo the density layers, which the filters change.
    fn update(&mut self, cx: &mut Context<Self>) {
        let cell = self.level.size() / GRID as f32;
        let sigma = SPREAD / self.radar.scale / cell;
        let layer = |kind: EventKind, color| {
            let points: Vec<(f32, f32)> = self
                .shown()
                .filter(|(_, e)| e.kind == kind)
                .map(|(_, e)| {
                    let (x, y) = self.radar.to_image(e.at[0], e.at[1]);
                    (x / cell, y / cell)
                })
                .collect();
            (!points.is_empty()).then(|| picture(&density(&points, sigma), color))
        };
        let layers = [layer(EventKind::Kill, KILL_COLOR), layer(EventKind::Death, DEATH_COLOR)];
        for old in std::mem::replace(&mut self.layers, layers).into_iter().flatten() {
            cx.drop_image(old, None);
        }
        self.hover = None;
        cx.notify();
    }

    /// The places with the most kills or deaths, by the map's own names for them.
    fn places(&self, kind: EventKind, title: &'static str, cx: &App) -> Option<Div> {
        let mut places: Vec<(&str, usize)> = Vec::new();
        for (_, e) in self.shown().filter(|(_, e)| e.kind == kind) {
            let Some(place) = e.place.as_deref() else { continue };
            match places.iter_mut().find(|p| p.0 == place) {
                Some(p) => p.1 += 1,
                None => places.push((place, 1)),
            }
        }
        if places.is_empty() {
            return None;
        }
        let total = self.count(kind);
        places.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        let rows = places.into_iter().take(6).map(|(place, n)| {
            let share = ui::dim(format!("{:.0}%", 100.0 * n as f64 / total as f64), cx);
            let count = div().w(px(32.)).text_right().text_sm().font_semibold().child(n.to_string());
            ui::row(place.to_string(), None, h_flex().font_features(ui::tnum()).child(share).child(count), cx)
        });
        Some(ui::group(title, None, ui::boxed(rows, cx), cx))
    }

    /// The shown event closest to the pointer, if one is within reach.
    fn nearest(&self, pointer: gpui_kit::Point<Pixels>) -> Option<usize> {
        let bounds = self.bounds.get();
        let k = bounds.size.width.as_f32() / self.level.size();
        let distance = |e: &MapEvent| {
            let (x, y) = self.radar.to_image(e.at[0], e.at[1]);
            let at = pointer - bounds.origin;
            (x * k - at.x.as_f32()).hypot(y * k - at.y.as_f32())
        };
        let near = self.shown().map(|(i, e)| (i, distance(e))).filter(|(_, d)| *d <= HOVER);
        near.min_by(|a, b| a.1.total_cmp(&b.1)).map(|(i, _)| i)
    }

    /// What a mark is: "Died to AK-47 at Long Doors".
    fn about(&self, event: usize) -> String {
        let e = &self.stats().events[event];
        let what = match e.kind {
            EventKind::Kill => "Kill with",
            EventKind::Death => "Died to",
        };
        let place = e.place.as_deref().map(|p| format!(" at {p}")).unwrap_or_default();
        let weapon = super::replay::weapon_name(&e.weapon);
        format!("{what} {weapon}{place} · {} side · round {} · {}", e.side.short(), e.round, date(e.played_at))
    }

    fn filters(&self, cx: &mut Context<Self>) -> Div {
        let kinds = [("Kills and deaths", None), ("Kills", Some(EventKind::Kill)), ("Deaths", Some(EventKind::Death))];
        let kinds = ui::segments("kinds", kinds, self.show, |heat: &mut Heat, kind, cx| {
            heat.show = kind;
            heat.update(cx);
        }, cx);
        let sides = [("Both sides", None), ("CT", Some(Side::Ct)), ("T", Some(Side::T))];
        let sides = ui::segments("sides", sides, self.side, |heat: &mut Heat, side, cx| {
            heat.side = side;
            heat.update(cx);
        }, cx);
        let levels = [("Upper level", false), ("Lower level", true)];
        let levels = self.level.lower.is_some().then(|| ui::segments("levels", levels, self.lower, |heat: &mut Heat, lower, cx| {
                heat.lower = lower;
                heat.update(cx);
            }, cx));
        h_flex().flex_wrap().gap_3().child(kinds).child(sides).children(levels)
    }

    fn map(&self, side: Pixels, cx: &mut Context<Self>) -> impl IntoElement {
        let image = self.level.image(self.lower).clone();
        let (layers, bounds, hover) = (self.layers.clone(), self.bounds.clone(), self.hover);
        let size = self.level.size();
        let marks: Vec<(f32, f32, EventKind, bool)> = self
            .shown()
            .map(|(i, e)| {
                let (x, y) = self.radar.to_image(e.at[0], e.at[1]);
                (x / size, y / size, e.kind, Some(i) == hover)
            })
            .collect();
        let area = canvas(
            move |area, _, _| bounds.set(area),
            move |area, _, window, _| {
                window.paint_quad(fill(area, rgb(0x141417)));
                radar::paint(window, area, &image);
                // Dimmed, so the heat stands out from the map's own colours.
                window.paint_quad(fill(area, rgb(0x141417).opacity(0.4)));
                for layer in layers.iter().flatten() {
                    radar::paint(window, area, layer);
                }
                // Marks shrink a little when there are many, to keep the map readable.
                let r = if marks.len() > 600 { 2.0 } else if marks.len() > 200 { 2.6 } else { 3.4 };
                // A dark edge keeps marks apart from each other and from the heat.
                let edge = hsla(0., 0., 0., 0.7);
                for &(x, y, kind, over) in &marks {
                    let at = area.origin + point(area.size.width * x, area.size.height * y);
                    let r = if over { r + 2.5 } else { r };
                    match kind {
                        EventKind::Kill => {
                            chart::dot(window, at, r + 1.0, edge, None);
                            chart::dot(window, at, r, rgb(KILL_MARK).into(), None);
                        }
                        EventKind::Death => {
                            chart::cross(window, at, r, 3.6, edge);
                            chart::cross(window, at, r, 1.6, rgb(DEATH_MARK).into());
                        }
                    }
                }
            },
        )
        .size_full();
        div()
            .id("heatmap")
            .w(side)
            .h(side)
            .rounded(cx.theme().radius_lg)
            .overflow_hidden()
            .role(Role::Image)
            .aria_label(format!("Heatmap of your kills and deaths on {}", map_name(&self.stats().map)))
            .child(area)
            .on_mouse_move(cx.listener(|heat, event: &MouseMoveEvent, _, cx| {
                let hover = heat.nearest(event.position);
                if hover != heat.hover {
                    heat.hover = hover;
                    cx.notify();
                }
            }))
    }
}

impl Render for Heat {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let width = ui::content_width(window, super::WIDTH);
        // The places go under the map where it would get too small beside them.
        let beside = width >= px(720.);
        let side = (if beside { width - px(320.) - px(24.) } else { width }).min(HEATMAP);
        let legend = |mark: &'static str, color: u32, name: &str, kind: EventKind| {
            self.includes(kind).then(|| {
                h_flex().gap_1().text_sm().child(div().text_color(rgb(color)).child(mark)).child(format!("{name} · {}", self.count(kind)))
            })
        };
        let legend = h_flex()
            .gap_5()
            .children(legend("●", KILL_MARK, "Kills", EventKind::Kill))
            .children(legend("✕", DEATH_MARK, "Deaths", EventKind::Death));
        let about = match self.hover {
            Some(event) => self.about(event),
            None => "Each mark is where you stood. Brighter areas are where more of them happened.".into(),
        };
        let places = v_flex()
            .gap_5()
            .children(self.includes(EventKind::Death).then(|| self.places(EventKind::Death, "Where you die most", cx)).flatten())
            .children(self.includes(EventKind::Kill).then(|| self.places(EventKind::Kill, "Where you get most kills", cx)).flatten());
        let map = v_flex().flex_none().w(side).gap_2().child(self.map(side, cx)).child(legend).child(ui::caption(about, cx));
        let both = if beside { h_flex().items_start().gap(px(24.)) } else { v_flex().gap_5() };
        v_flex().gap_4().child(self.filters(cx)).child(both.child(map).child(places.flex_1().min_w_0()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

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
}
