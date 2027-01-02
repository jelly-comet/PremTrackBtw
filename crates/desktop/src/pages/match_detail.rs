//! One match: both teams' scoreboards, and a breakdown of the player picked.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use anyhow::Result;
use cs2_analysis::duels::{CLUTCH_SIZES, Clutch, Duels};
use cs2_analysis::metrics::USEFUL_BLIND_SECONDS;
use cs2_analysis::rating::Part;
use cs2_analysis::timeline::Timeline;
use cs2_analysis::trends::{METRICS, Metric};
use cs2_analysis::{MatchResult, PlayerReport};
use cs2_store::StoredMatch;
use cs2_view::data::{self, Summary, Teams, Values};
use cs2_view::format::{self, AREAS, area_name, date, map_name, plural};
use cs2_view::settings::FilmShow as Show;
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use crate::prelude::*;
use crate::state::{Event, Load, State, Watch, caught, follow, load};
use crate::ui::{self, Badge};
use crate::assets;
use super::film::{MatchFilm, file_name};
use super::gear::MatchGear;
use super::review::Review;
use super::smokes::MatchSmokes;

/// How wide the scoreboards get.
const WIDTH: Pixels = px(1300.);
/// How much further from the one before a column that starts a group stands.
const GROUP_GAP: f32 = 14.0;
/// The width a scoreboard keeps for the name and the Steam button.
const NAME_MIN: f32 = 130.0;
/// What a player's sensitivity is, where it shows.
const SENSITIVITY: &str = "In-game sensitivity, worked out from how far each mouse count turned the view. A demo doesn't show the mouse's DPI";
/// Between the columns.
const COLUMN_GAP: f32 = 8.0;

struct Data {
    m: StoredMatch,
    timeline: Option<Timeline>,
    teams: Vec<Team>,
    /// Each player's, by SteamID64.
    numbers: HashMap<u64, Numbers>,
    /// The demo, if it is still there.
    demo: Option<PathBuf>,
    /// Your matches, to compare your numbers with; none when they can't be read.
    summary: Option<Arc<Summary>>,
}

impl Data {
    /// Reads the match: not for the window's thread.
    fn read(db: &Path, id: i64, summary: Option<Arc<Summary>>) -> Result<Self> {
        let (m, timeline, sensitivities) = data::stored_match(db, id)?;
        let sides = timeline.as_ref().map(Timeline::teams).unwrap_or_default();
        let numbers = |r: &PlayerReport| Numbers {
            values: Values::of([r]),
            duels: duel_counts(r, timeline.as_ref()),
            sensitivity: sensitivities.get(&r.steamid).copied(),
        };
        Ok(Data {
            teams: teams(&m, &sides),
            numbers: m.players.iter().map(|r| (r.steamid, numbers(r))).collect(),
            demo: data::demo(db, id),
            m,
            timeline,
            summary,
        })
    }

    /// Names the files of a player's films.
    fn film_name(&self, steamid: u64) -> impl Fn(Show, bool) -> String {
        let (m, me) = (&self.m, self.summary.as_ref().map(|s| s.steamid));
        move |show, tall| file_name(&m.map, m.played_at, steamid, me, &m.players, show, tall)
    }
}

/// What the scoreboard and the breakdown show of a player.
struct Numbers {
    values: Values,
    duels: DuelCounts,
    /// The in-game setting their turns show, if they show one.
    sensitivity: Option<f64>,
}

/// One of the match's teams.
struct Team {
    won: i32,
    lost: i32,
    /// By their place in the match's players.
    players: Vec<usize>,
}

pub struct MatchPage {
    state: Entity<State>,
    id: i64,
    data: Load<Data>,
    /// The player whose breakdown shows.
    picked: Option<u64>,
    gear: Entity<MatchGear>,
    /// The picked player's film.
    film: Option<(u64, Entity<MatchFilm>)>,
    /// The picked player's review.
    review: Option<(u64, Entity<Review>)>,
    /// Your own smokes.
    smokes: Option<Entity<MatchSmokes>>,
    _load: Task<()>,
    _reload: Subscription,
}

impl MatchPage {
    pub fn new(state: Entity<State>, id: i64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let reload = follow(&state, cx, Self::load);
        let gear = cx.new(|cx| MatchGear::new(state.clone(), id, window, cx));
        let mut page = MatchPage { state, id, data: Load::Loading, picked: None, gear, film: None, review: None, smokes: None, _load: Task::ready(()), _reload: reload };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (db, id) = (self.state.read(cx).db.clone(), self.id);
        let summary = self.state.update(cx, |state, cx| state.summary(cx));
        let read = cx.background_spawn(async move {
            let summary = summary.await.ok();
            caught(|| Data::read(&db, id, summary))
        });
        self._load = load(cx, read, |page, data, cx| {
            // Worked out again: other matches may have come with their line-ups.
            page.smokes = match &data {
                Load::Ready(data) => data.summary.as_ref().map(|s| s.steamid).filter(|me| data.m.players.iter().any(|p| p.steamid == *me)).map(|me| {
                    let (state, id, has_demo) = (page.state.clone(), page.id, data.demo.is_some());
                    cx.new(|cx| MatchSmokes::new(state, id, me, has_demo, cx))
                }),
                _ => None,
            };
            if let (Load::Ready(data), None) = (&data, page.picked) {
                let me = data.summary.as_ref().map(|s| s.steamid);
                page.picked = data.m.players.iter().find(|p| Some(p.steamid) == me).or(data.m.players.first()).map(|p| p.steamid);
            }
            page.data = data;
            if let (Some((of, film)), Load::Ready(data)) = (&page.film, &page.data) {
                film.update(cx, |film, cx| film.renew(data.demo.clone(), data.film_name(*of), cx));
            }
        });
    }

    /// What the title bar says: the map and score, and when it was.
    pub fn title(&self) -> (SharedString, SharedString) {
        let Load::Ready(Data { m, teams, .. }) = &self.data else { return ("Match".into(), "".into()) };
        let score = teams.iter().map(|t| t.won.to_string()).collect::<Vec<_>>().join(" : ");
        let about = format!("{} · {} rounds · {} min", date(m.played_at), m.rounds, (m.duration_s / 60.0).round());
        (format!("{} · {score}", map_name(&m.map)).into(), about.into())
    }

    /// Show what is behind the picked player's round swing, or their impact
    /// rating without the swing's `weight`.
    fn open_swing(&self, weight: Option<f32>, window: &mut Window, cx: &mut Context<Self>) {
        let Load::Ready(data) = &self.data else { return };
        if let Some(r) = data.m.players.iter().find(|p| Some(p.steamid) == self.picked) {
            super::swing::open(r, weight, &data.m, data.timeline.as_ref(), window, cx);
        }
    }

    /// The film of the picked player's match.
    fn film(&mut self, cx: &mut Context<Self>) -> Option<Entity<MatchFilm>> {
        let (picked, Load::Ready(data)) = (self.picked?, &self.data) else { return None };
        if self.film.as_ref().is_none_or(|(of, _)| *of != picked) {
            let (state, map, demo, name) = (self.state.clone(), data.m.map.clone(), data.demo.clone(), data.film_name(picked));
            self.film = Some((picked, cx.new(|cx| MatchFilm::new(state, picked, map, demo, name, cx))));
        }
        self.film.as_ref().map(|(_, film)| film.clone())
    }

    /// The review of the picked player's match.
    fn review(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<Entity<Review>> {
        let picked = self.picked?;
        if self.review.as_ref().is_none_or(|(of, _)| *of != picked) {
            let (state, id) = (self.state.clone(), self.id);
            self.review = Some((picked, cx.new(|cx| Review::new(state, id, picked, window, cx))));
        }
        self.review.as_ref().map(|(_, review)| review.clone())
    }

    fn watch_button(&self, data: &Data) -> Button {
        let (state, me) = (self.state.clone(), data.summary.as_ref().map_or(0, |s| s.steamid));
        let watch = Watch { match_id: self.id, steamid: me, moment: None };
        let has_demo = data.demo.is_some();
        let about = if has_demo {
            "Watch the match on the map, round by round"
        } else {
            "This match's demo is no longer saved, so it can't be watched"
        };
        Button::new("watch")
            .outline()
            .small()
            .icon(assets::Lucide::Play)
            .label("Watch")
            .tooltip(about)
            .disabled(!has_demo)
            .on_click(move |_, _, cx| state.update(cx, |_, cx| cx.emit(Event::Watch(watch.clone()))))
    }

    fn boards(&self, data: &Data, width: Pixels, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let me = data.summary.as_ref().map(|s| s.steamid);
        let columns = columns(average_rating(&data.m.players).is_some(), data.numbers.values().any(|n| n.sensitivity.is_some()));
        let shown = shown(&columns, width.as_f32() - 34.0);
        let columns: Vec<&Column> = shown.iter().map(|&i| &columns[i]).collect();
        // The header and every line have the same columns, as wide.
        let place = |cell: Div, column: &Column| {
            cell.flex_none().w(px(column.width)).flex().justify_end().whitespace_nowrap().when(column.starts_group, |d| d.ml(px(GROUP_GAP)))
        };
        let boards = data.teams.iter().map(|&Team { won, lost, ref players }| {
            let players = players.iter().map(|&i| &data.m.players[i]);
            let (word, result) = match won.cmp(&lost) {
                std::cmp::Ordering::Greater => ("Won", MatchResult::Win),
                std::cmp::Ordering::Less => ("Lost", MatchResult::Loss),
                std::cmp::Ordering::Equal => ("Tied", MatchResult::Tie),
            };
            let average = average_rating(players.clone()).map(|average| {
                h_flex()
                    .id(("average", won as u64 * 100 + lost as u64))
                    .gap_2()
                    .tooltip(ui::tooltip("Average Premier rating of this team, going into the match"))
                    .child(ui::dim("Team average", cx))
                    .child(ui::premier_badge(average, Badge::Row))
            });
            let header = h_flex()
                .px_4()
                .h(px(34.))
                .gap(px(COLUMN_GAP))
                .bg(cx.theme().table_head)
                .child(ui::caption("Player", cx).flex_1().min_w_0())
                .children(columns.iter().map(|c| {
                    let name = ui::caption(c.name.clone(), cx);
                    place(name, c).id(SharedString::from(c.name.clone())).when_some(c.about.clone(), |d, about| d.tooltip(ui::tooltip(about)))
                }));
            let lines = players.map(|r| {
                let line = Line { r, numbers: &data.numbers[&r.steamid] };
                let (id, uri) = (r.steamid, format!("https://steamcommunity.com/profiles/{}", r.steamid));
                let steam = Button::new("steam")
                    .ghost()
                    .xsmall()
                    .icon(assets::own("steam"))
                    .tooltip(format!("Open {}'s Steam profile", r.name))
                    .on_click(move |_, _, cx| {
                        cx.stop_propagation();
                        cx.open_url(&uri);
                    });
                h_flex()
                    .id(("player", id))
                    .role(Role::Button)
                    .aria_label(r.name.clone())
                    .px_4()
                    .h(px(44.))
                    .gap(px(COLUMN_GAP))
                    .text_sm()
                    .font_features(ui::tnum())
                    .cursor_pointer()
                    .when(Some(id) == me, |d| d.bg(cx.theme().blue.opacity(0.12)))
                    .when(Some(id) == self.picked, |d| d.bg(cx.theme().list_active))
                    .hover(|d| d.bg(cx.theme().list_hover))
                    .on_click(cx.listener(move |page, _, _, cx| {
                        page.picked = Some(id);
                        cx.notify();
                    }))
                    .child(h_flex().flex_1().min_w_0().gap_1().child(div().min_w_0().truncate().child(r.name.clone())).child(steam))
                    .children(columns.iter().map(|c| place((c.cell)(&line, cx), c)))
                    .map(|line| ui::keyboard(line, cx))
            });
            let rows: Vec<AnyElement> = std::iter::once(header.into_any_element()).chain(lines).collect();
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .justify_between()
                        .child(div().font_semibold().text_color(ui::result_color(result, cx)).child(format!("{word} {won}–{lost}")))
                        .children(average),
                )
                .child(ui::boxed(rows, cx))
        });
        v_flex().gap_5().children(boards.collect::<Vec<_>>())
    }
}

impl Render for MatchPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let review = self.review(window, cx);
        let film = self.film(cx);
        let data = match self.data.ready(cx) {
            Ok(data) => data,
            Err(page) => return page,
        };
        let width = ui::content_width(window, WIDTH);
        let page = cx.weak_entity();
        let average = average_rating(&data.m.players).map(|average| {
            h_flex()
                .gap_2()
                .child(ui::dim("Average Premier rating in this match, going into it:", cx))
                .child(ui::premier_badge(average, Badge::Row))
        });
        let picked = data.m.players.iter().find(|p| Some(p.steamid) == self.picked);
        let parts = Parts { gear: self.gear.clone(), smokes: self.smokes.clone(), film, review };
        let content = v_flex()
            .gap_4()
            .child(h_flex().justify_between().child(div().children(average)).child(self.watch_button(data)))
            .child(self.boards(data, width, cx))
            .child(ui::caption("Pick a player to see their breakdown.", cx))
            .children(picked.map(|r| breakdown(r, data, parts, &page, width, cx)));
        ui::page("match", WIDTH, content)
    }
}

/// The parts of a breakdown that load on their own. The gear and the smokes
/// are your own, and only show in yours.
struct Parts {
    gear: Entity<MatchGear>,
    smokes: Option<Entity<MatchSmokes>>,
    film: Option<Entity<MatchFilm>>,
    review: Option<Entity<Review>>,
}

/// `r` is one of the match's players.
fn breakdown(r: &PlayerReport, data: &Data, Parts { gear, smokes, film, review }: Parts, page: &WeakEntity<MatchPage>, width: Pixels, cx: &App) -> impl IntoElement + use<> {
    let me = data.summary.as_ref().filter(|s| s.steamid == r.steamid);
    let mine = me.filter(|s| s.matches.len() > 1);
    let Numbers { values, sensitivity, .. } = &data.numbers[&r.steamid];
    let premier = r.rank.and_then(|rank| Some((rank, rank.standing_before()?))).map(|(rank, standing)| {
        let about = ui::standing_note(standing)
            .unwrap_or_else(|| "Rating going into the match, and what the game predicted for its result".into());
        h_flex()
            .id("premier")
            .gap_2()
            .tooltip(ui::tooltip(about))
            .child(ui::standing_badge(standing, Badge::Row, cx))
            .when_some(rank.after.zip(rank.change()), |d, (after, change)| {
                d.child(ui::dim("→", cx)).child(ui::premier_badge(after, Badge::Row)).child(ui::premier_change(change, cx))
            })
    });
    let sensitivity = sensitivity.map(|s| {
        h_flex().id("sensitivity").gap_2().tooltip(ui::tooltip(SENSITIVITY)).child(ui::dim("Sensitivity", cx)).child(div().text_sm().font_semibold().child(format::sensitivity(s)))
    });
    let rating = r.metrics.rating;
    let parts = (rating.rounds > 0).then(|| {
        let total = f64::from(rating.rating);
        let tiles = rating.parts().into_iter().map(|(part, value, weight)| {
            let value = f64::from(value);
            let opens = part == Part::Swing && r.metrics.impact.rounds > 0;
            let more = if opens { " ›" } else { "" };
            let note = ui::caption(format!("{:.0}% of the rating{more}", weight * 100.0), cx);
            let tile = ui::tile(part.name(), ui::rated(Some(value), format!("{value:.2}")), note, cx);
            if opens { opening("swing", Some(weight), page, tile, cx) } else { tile }
        });
        v_flex()
            .gap_2()
            .child(h_flex().gap_2().font_semibold().child("Rating").child(ui::rated(Some(total), format!("{total:.2}"))))
            .child(ui::caption("1.00 is an average match. Six parts, each rated the same way, weighted by the share shown.", cx))
            .child(ui::grid(ui::fitting(width, px(150.), 6), tiles))
    });
    // One match has no win rate, and its Premier rating is in the header.
    let per_match = |m: &&Metric| m.key != "win_rate" && !m.is_standing();
    let mut groups: Vec<AnyElement> = AREAS
        .into_iter()
        .map(|area| {
            let rows = METRICS.iter().filter(|m| m.area == area).filter(per_match).map(|m| {
                let end = h_flex()
                    .gap_3()
                    .children(mine.map(|s| ui::delta(m, values.get(m), s.all.get(m), cx).id(m.key).tooltip(ui::tooltip("vs your average"))))
                    .child(div().min_w(px(52.)).text_right().text_sm().font_semibold().child(ui::metric_value(m, values.get(m))));
                let row = ui::row(m.label, None, end, cx);
                if m.key == "impact" && r.metrics.impact.rounds > 0 { opening("impact", None, page, row, cx) } else { row }
            });
            ui::group(area_name(area), None, ui::boxed(rows, cx), cx).into_any_element()
        })
        .collect();
    if let Some(t) = &data.timeline {
        groups.push(clutches(&cs2_analysis::duels::clutches(t, r.steamid), cx));
    }
    v_flex()
        .gap_4()
        .pt_2()
        .child(h_flex().flex_wrap().gap_3().child(div().text_xl().font_semibold().child(r.name.clone())).children(premier).children(sensitivity))
        .children(film)
        .children(review)
        .children(parts)
        .children(me.map(|_| gear))
        .child(ui::group("Insights", None, ui::insights(&r.insights, "No insights.", cx), cx))
        .children(me.and(smokes))
        .children(match data.timeline.as_ref().and_then(|t| cs2_analysis::economy::rounds(t, r.steamid)) {
            Some(rounds) => Some(super::economy::match_section(&rounds, cx)),
            None => data.m.can_reanalyze.then(|| {
                let about = "It was saved before they were. A sync reads its demo again.";
                super::resync_row("Buys weren't recorded for this match".into(), about, cx).into_any_element()
            }),
        })
        .child(ui::masonry(ui::fitting(width, px(340.), 3), groups))
}

/// `shown`, opening the breakdown of the picked player's round swing or
/// impact rating (see [`MatchPage::open_swing`]).
fn opening(id: &'static str, weight: Option<f32>, page: &WeakEntity<MatchPage>, shown: AnyElement, cx: &App) -> AnyElement {
    let page = page.clone();
    let shown = div()
        .id(id)
        .cursor_pointer()
        .role(Role::Button)
        .tooltip(ui::tooltip("Show the kills, deaths and plants behind it"))
        .on_click(move |_, window, cx| {
            let _ = page.update(cx, |page, cx| page.open_swing(weight, window, cx));
        })
        .child(shown);
    ui::keyboard(shown, cx)
}

/// The rounds the player was left alone in: how many they won, then each.
fn clutches(clutches: &[Clutch], cx: &App) -> AnyElement {
    let won = clutches.iter().filter(|c| c.won).count();
    let total = div().text_sm().font_semibold().child(format!("{won} of {}", clutches.len()));
    let first = ui::row("Clutches won", Some("Rounds you were the last one alive".into()), total, cx);
    let rows = clutches.iter().map(|c| {
        let (word, result) = match (c.won, c.saved) {
            (true, _) => ("Won", MatchResult::Win),
            (false, true) => ("Saved", MatchResult::Tie),
            (false, false) => ("Lost", MatchResult::Loss),
        };
        let end = h_flex()
            .gap_3()
            .child(ui::caption(plural(c.kills as usize, "kill", "kills"), cx))
            .child(div().text_sm().font_semibold().text_color(ui::result_color(result, cx)).child(word));
        ui::row(format!("Round {} · 1v{}", c.round, c.opponents), None, end, cx)
    });
    ui::group("Clutches", None, ui::boxed(std::iter::once(first).chain(rows), cx), cx).into_any_element()
}

/// A column of the scoreboards.
struct Column {
    name: String,
    /// What it means, where its name doesn't say.
    about: Option<String>,
    /// When a narrow scoreboard drops it: 1 goes first, 0 always stays.
    drop: usize,
    starts_group: bool,
    width: f32,
    cell: Cell,
}

type Cell = Box<dyn Fn(&Line, &App) -> Div>;

impl Column {
    fn new(name: &str, about: &str, drop: usize, width: f32, cell: impl Fn(&Line, &App) -> Div + 'static) -> Self {
        let about = (!about.is_empty()).then(|| about.to_owned());
        Column { name: name.to_owned(), about, drop, starts_group: false, width, cell: Box::new(cell) }
    }

    fn starting_group(self) -> Self {
        Column { starts_group: true, ..self }
    }
}

/// What the cells of a player's line are made from.
struct Line<'a> {
    r: &'a PlayerReport,
    numbers: &'a Numbers,
}

/// The scoreboards' columns, with the Premier ratings if `premier` and the
/// sensitivities if `sensitivity`.
fn columns(premier: bool, sensitivity: bool) -> Vec<Column> {
    let mut columns = Vec::new();
    if premier {
        columns.push(Column::new("Premier", "Premier rating going into the match", 0, 60.0, |l, cx| {
            match l.r.rank.and_then(|rank| rank.standing_before()) {
                Some(standing) => div().child(ui::standing_badge(standing, Badge::Row, cx)),
                None => ui::dim("–", cx),
            }
        }));
    }
    let flashed = format!("Enemies flashed, for at least {USEFUL_BLIND_SECONDS} seconds");
    let opened = "First kill difference: opening duels won, minus opening duels lost";
    let strafe = "Counter-strafing: rifle shots with an enemy in view, not crouched, that you had slowed down enough for";
    let xhair = "Crosshair placement: how far from the head it is when an enemy comes into view";
    columns.extend([
        Column::new("K", "Kills", 0, 24.0, |l, _| number(l.r.stats.kills)),
        Column::new("D", "Deaths", 0, 24.0, |l, _| number(l.r.stats.deaths)),
        Column::new("A", "Assists", 4, 20.0, |l, _| number(l.r.stats.assists)),
        Column::new("K/D", "Kills per death", 4, 36.0, |l, _| ui::graded(super::known("kd"), kills_per_death(l.r))),
        Column::new("ADR", "Average damage per round", 6, 34.0, |l, _| graded(l, "adr")),
        Column::new("KAST", "Rounds with a kill, an assist, survived or traded", 4, 40.0, |l, _| graded(l, "kast")),
        Column::new("HS%", "Headshot kills: the share of kills that were headshots", 5, 40.0, |l, _| graded(l, "hs_kills")),
        Column::new("S. Acc", "Spotted accuracy: shots that hit, of those fired with an enemy in view", 5, 42.0, |l, _| {
            graded(l, "spotted_accuracy")
        }),
        Column::new("C-Str", strafe, 5, 40.0, |l, _| graded(l, "counter_strafe")),
        Column::new("Xhair", xhair, 5, 44.0, |l, _| graded(l, "crosshair")),
        Column::new("TTD", "Time to damage", 5, 56.0, |l, _| graded(l, "ttd")),
        Column::new("Rating", "", 0, 42.0, |l, _| ui::metric_value(super::known("rating"), l.numbers.values.key("rating"))),
        Column::new("EF", &flashed, 3, 24.0, |l, cx| count(l.r.metrics.utility.enemies_flashed_long as i32, cx)).starting_group(),
        Column::new("FKD", opened, 3, 30.0, |l, cx| match l.numbers.duels.first_kills {
            0 => count(0, cx),
            fkd => div().child(format!("{fkd:+}").replace('-', "−")),
        }),
    ]);
    for size in (1..=CLUTCH_SIZES).rev() {
        let about = format!("Clutches won against {size}");
        let column = Column::new(&format!("1v{size}"), &about, 1, 24.0, move |l, cx| count(l.numbers.duels.clutches[size - 1], cx));
        columns.push(if size == CLUTCH_SIZES { column.starting_group() } else { column });
    }
    columns.extend([
        Column::new("5K", "Rounds with 5 kills", 2, 20.0, |l, cx| count(l.r.stats.multikill_5k, cx)).starting_group(),
        Column::new("4K", "Rounds with 4 kills", 2, 20.0, |l, cx| count(l.r.stats.multikill_4k, cx)),
        Column::new("3K", "Rounds with 3 kills", 2, 20.0, |l, cx| count(l.r.stats.multikill_3k, cx)),
    ]);
    if sensitivity {
        let sens = Column::new("Sens", SENSITIVITY, 2, 42.0, |l, cx| match l.numbers.sensitivity {
            Some(s) => div().child(format::sensitivity(s)),
            None => ui::dim("–", cx),
        });
        columns.push(sens.starting_group());
    }
    columns
}

/// The columns that fit in `width` next to the names, by index: the least
/// important ones go first.
fn shown(columns: &[Column], width: f32) -> Vec<usize> {
    let drops: Vec<usize> = columns.iter().map(|c| c.drop).collect();
    let taken = |i: &usize| columns[*i].width + COLUMN_GAP + if columns[*i].starts_group { GROUP_GAP } else { 0.0 };
    ui::fitting_columns(&drops, |shown| NAME_MIN + shown.iter().map(taken).sum::<f32>() <= width)
}

fn number(n: i32) -> Div {
    div().child(n.to_string())
}

/// A count that is mostly 0: only the others stand out.
fn count(n: i32, cx: &App) -> Div {
    number(n).when(n == 0, |d| d.text_color(cx.theme().muted_foreground.opacity(0.6)))
}

/// The player's `key` metric, in the colour of how good it is.
fn graded(l: &Line, key: &str) -> Div {
    ui::graded(super::known(key), l.numbers.values.key(key))
}

/// A player's opening duels and clutches.
#[derive(Debug, PartialEq)]
struct DuelCounts {
    /// Opening duels won, minus those lost.
    first_kills: i32,
    /// Clutches won, 1v1 first.
    clutches: [i32; CLUTCH_SIZES],
}

/// Players by team with the team's rounds won and lost, the winners first.
/// `sides` says who played together; a player it doesn't know (a match
/// analyzed before rounds were recorded) is grouped by their score, which
/// can't tell the teams of a tie apart.
fn teams(m: &StoredMatch, sides: &Teams) -> Vec<Team> {
    let mut teams: Vec<(Option<u8>, Team)> = Vec::new();
    for (i, p) in m.players.iter().enumerate() {
        let (won, lost) = (p.rounds_won, p.rounds_lost);
        let side = sides.get(&p.steamid).copied();
        let same = |(of, t): &&mut (Option<u8>, Team)| if side.is_some() { *of == side } else { of.is_none() && (t.won, t.lost) == (won, lost) };
        match teams.iter_mut().find(same) {
            Some((_, t)) => {
                // The score of whoever was there longest: late joiners saw fewer rounds.
                if won + lost > t.won + t.lost {
                    (t.won, t.lost) = (won, lost);
                }
                t.players.push(i);
            }
            None => teams.push((side, Team { won, lost, players: vec![i] })),
        }
    }
    let mut teams: Vec<Team> = teams.into_iter().map(|(_, team)| team).collect();
    teams.sort_by_key(|t| std::cmp::Reverse(t.won));
    teams
}

/// `r`'s K/D. Without a death it is their kills, as if they had died once:
/// the metric has no value then, which would read as if nothing was known.
fn kills_per_death(r: &PlayerReport) -> Option<f64> {
    let (kills, deaths) = (r.stats.kills, r.stats.deaths);
    (kills > 0 || deaths > 0).then(|| f64::from(kills) / f64::from(deaths.max(1)))
}

/// `r`'s opening duels and clutches: as the Overview and the breakdown count
/// them, or as the demo's own statistics had them for a match without a
/// timeline. Those take a teamkill or a fall for an opening duel too.
fn duel_counts(r: &PlayerReport, timeline: Option<&Timeline>) -> DuelCounts {
    match timeline {
        Some(t) => {
            let d = Duels::of(t, r.steamid);
            DuelCounts {
                first_kills: d.opening_kills as i32 - d.opening_deaths as i32,
                clutches: d.clutches.map(|c| c.won as i32),
            }
        }
        None => {
            let s = &r.stats;
            DuelCounts {
                first_kills: s.opening_kills - s.opening_deaths,
                clutches: [s.clutch_1v1, s.clutch_1v2, s.clutch_1v3, s.clutch_1v4, s.clutch_1v5],
            }
        }
    }
}

/// The average Premier rating going into the match, of the players that had one.
fn average_rating<'a>(players: impl IntoIterator<Item = &'a PlayerReport>) -> Option<i32> {
    let ratings: Vec<i32> = players.into_iter().filter_map(|p| p.rank?.premier_before()).collect();
    (!ratings.is_empty()).then(|| (ratings.iter().map(|r| f64::from(*r)).sum::<f64>() / ratings.len() as f64).round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn a_narrow_scoreboard_drops_the_same_columns_with_and_without_premier() {
        for premier in [false, true] {
            let columns = columns(premier, true);
            let dropped = |at| columns.iter().filter(|c| c.drop == at).map(|c| c.name.as_str()).collect::<Vec<_>>();
            let names: Vec<Vec<&str>> = (1..=6).map(dropped).collect();
            assert_eq!(
                names,
                [
                    vec!["1v5", "1v4", "1v3", "1v2", "1v1"],
                    vec!["5K", "4K", "3K", "Sens"],
                    vec!["EF", "FKD"],
                    vec!["A", "K/D", "KAST"],
                    vec!["HS%", "S. Acc", "C-Str", "Xhair", "TTD"],
                    vec!["ADR"],
                ]
            );
        }
    }

    #[test]
    fn a_scoreboard_keeps_what_fits_and_always_the_basics() {
        let columns = columns(true, true);
        assert_eq!(shown(&columns, 2000.0).len(), columns.len());
        let names = |width| shown(&columns, width).into_iter().map(|i| columns[i].name.as_str()).collect::<Vec<_>>();
        assert_eq!(names(0.0), ["Premier", "K", "D", "Rating"]);
        assert!(!names(800.0).contains(&"1v5") && names(800.0).contains(&"ADR"));
        // The clutches make room for the sensitivity.
        assert!(!names(1000.0).contains(&"1v5") && names(1000.0).contains(&"Sens"));
    }

    #[test]
    fn a_match_without_input_data_has_no_sensitivity_column() {
        assert!(columns(true, false).iter().all(|c| c.name != "Sens"));
    }

    fn report(steamid: u64, stats: cs2_analysis::stats::PlayerStats) -> PlayerReport {
        PlayerReport {
            steamid,
            name: String::new(),
            rounds_won: 3,
            rounds_lost: 0,
            result: cs2_analysis::MatchResult::Win,
            stats,
            metrics: Default::default(),
            insights: Vec::new(),
            rank: None,
            crosshair: None,
        }
    }

    #[test]
    fn a_player_without_a_death_has_a_kd() {
        let kd = |kills, deaths| kills_per_death(&report(1, cs2_analysis::stats::PlayerStats { kills, deaths, ..Default::default() }));
        assert_eq!(kd(6, 0), Some(6.0));
        assert_eq!(kd(0, 0), None);
        // Otherwise it is the metric.
        assert_eq!(kd(6, 3), Some(2.0));
        assert_eq!(kd(0, 3), Some(0.0));
    }

    #[test]
    fn a_teamkill_or_a_fall_is_no_opening_duel() {
        use cs2_analysis::timeline::{Death, RoundInfo, RoundPlayer};

        let (me, mate, enemy) = (1, 2, 3);
        let player = |steamid, side: &str| RoundPlayer { steamid, side: side.into(), ..Default::default() };
        let round = |number| RoundInfo {
            number,
            winner: "T".into(),
            players: vec![player(me, "T"), player(mate, "T"), player(enemy, "CT")],
            ..Default::default()
        };
        let death = |round, victim, side: &str, killer| Death {
            round,
            victim,
            victim_side: side.into(),
            killer,
            opening: true,
            teamkill: killer == Some(me) && victim == mate,
            ..Default::default()
        };
        let t = Timeline {
            rounds: vec![round(1), round(2), round(3)],
            deaths: vec![death(1, mate, "T", Some(me)), death(2, me, "T", None), death(3, enemy, "CT", Some(me))],
            ..Default::default()
        };
        let report = |steamid, opening_kills, opening_deaths| {
            report(steamid, cs2_analysis::stats::PlayerStats { opening_kills, opening_deaths, ..Default::default() })
        };
        // The demo's own statistics count the teamkill and the fall.
        let (mine, mates) = (report(me, 2, 2), report(mate, 0, 1));
        assert_eq!(duel_counts(&mine, Some(&t)).first_kills, 1);
        assert_eq!(duel_counts(&mates, Some(&t)).first_kills, 0);
        // Without a timeline they are all there is.
        assert_eq!(duel_counts(&mine, None).first_kills, 0);
        assert_eq!(duel_counts(&mates, None).first_kills, -1);
    }
}
