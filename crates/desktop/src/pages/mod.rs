//! The sidebar's pages, and the match page over them.

mod coach;
mod compare;
mod crosshair;
mod economy;
mod film;
mod finder;
mod gear;
mod guide;
mod hand;
mod lesson;
mod maps;
pub mod match_detail;
mod matches;
mod overview;
mod profile;
pub mod replay;
mod review;
mod sensitivity;
mod skills;
mod smokes;
mod swing;
mod trainer;
mod weapons;

use cs2_analysis::trends::Metric;
use cs2_view::data::{MatchRow, Missing, Played, metric};
use cs2_view::format::{date, fmt, map_name, plural};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::tab::TabBar;

use crate::SetUp;
use crate::prelude::*;
use crate::shell::Tab;
use crate::state::{Event, State};
use crate::ui::{self, Badge};

/// How wide a page's content gets.
const WIDTH: Pixels = px(1100.);
/// The same for those with a chart or a row per skill.
const SKILL_WIDTH: Pixels = px(1300.);

/// The same for those under Coaching, which are mostly text.
pub const COACHING_WIDTH: Pixels = px(820.);

/// The view of a tab's page.
pub fn open(tab: &'static Tab, state: &Entity<State>, window: &mut Window, cx: &mut App) -> AnyView {
    let state = state.clone();
    match tab.name {
        "overview" => cx.new(|cx| overview::Overview::new(state, cx)).into(),
        "matches" => cx.new(|cx| matches::Matches::new(state, window, cx)).into(),
        "impact" => cx.new(|cx| skills::Skills::new(state, skills::Page::Impact, cx)).into(),
        "aim" => cx.new(|cx| skills::Skills::new(state, skills::Page::Aim, cx)).into(),
        "hand" => cx.new(|cx| hand::HandPage::new(state, cx)).into(),
        "utility" => cx.new(|cx| skills::Skills::new(state, skills::Page::Utility, cx)).into(),
        "maps" => cx.new(|cx| maps::Maps::new(state, cx)).into(),
        "report" => cx.new(|cx| coach::Report::new(state, cx)).into(),
        "ask" => cx.new(|cx| coach::Ask::new(state, window, cx)).into(),
        "economy" => cx.new(|cx| economy::Economy::new(state, cx)).into(),
        "weapons" => cx.new(|cx| weapons::Weapons::new(state, cx)).into(),
        "crosshair" => cx.new(|cx| crosshair::Crosshair::new(state, cx)).into(),
        "sensitivity" => cx.new(|cx| sensitivity::Sensitivity::new(state, cx)).into(),
        "gear" => cx.new(|cx| gear::GearPage::new(state, cx)).into(),
        "compare" => cx.new(|cx| compare::Compare::new(state, cx)).into(),
        "trainer" => cx.new(|cx| trainer::TrainerPage::new(state, window, cx)).into(),
        "profile" => cx.new(|cx| profile::ProfilePage::new(state, window, cx)).into(),
        _ => unreachable!("every tab has a page"),
    }
}

/// The page of a player without matches to show. Says so when they have
/// saved matches of other modes: the app leaves those out, and importing
/// them again would change nothing.
fn no_matches(other_modes: usize, cx: &App) -> AnyElement {
    if other_modes == 0 {
        let about = "Once Steam is set up, Sync fetches your matches. To add demos you already have, run prem-track-btw import.";
        let set_up = Button::new("set-up").primary().label("Set Up").on_click(|_, window, cx| window.dispatch_action(Box::new(SetUp), cx));
        return ui::status(Lucide::Trophy, "No matches yet", about, Some(set_up.into_any_element()), cx);
    }
    let yours = match other_modes {
        1 => "Your 1 saved match is".to_string(),
        n => format!("Your {n} saved matches are"),
    };
    let about = format!("{yours} from other modes (Competitive, Wingman or unranked). Only Premier matches are shown here.");
    ui::status(Lucide::Trophy, "No Premier matches yet", about, None, cx)
}

/// The choices of how many recent matches the stats count.
const LAST: [usize; 4] = [5, 10, 20, 30];

/// "Your last N matches": the one choice the Overview and every skill page
/// share, so picking it here changes it there too.
fn last_picker(state: &Entity<State>, cx: &App) -> impl IntoElement {
    let last = state.read(cx).settings.last;
    picker("last", &LAST, last, state, State::count_last)
}

fn picker(
    id: &'static str,
    choices: &'static [usize],
    picked: usize,
    state: &Entity<State>,
    pick: fn(&mut State, usize, &mut Context<State>),
) -> impl IntoElement + use<> {
    let state = state.clone();
    let selected = choices.iter().position(|&n| n == picked).unwrap_or(1);
    TabBar::new(id)
        .segmented()
        .small()
        .selected_index(selected)
        .children(choices.iter().map(|n| format!("Last {n}")))
        .on_click(move |i, _, cx| state.update(cx, |state, cx| pick(state, choices[*i], cx)))
}

/// A page's title, a line about it, and what goes at the far end.
fn heading(title: impl Into<SharedString>, about: impl Into<SharedString>, end: impl IntoElement, cx: &App) -> Div {
    h_flex()
        .gap_4()
        .items_end()
        .justify_between()
        .child(v_flex().flex_1().min_w_0().gap_1().child(ui::title(title)).child(ui::dim(about, cx)))
        .child(div().flex_none().child(end))
}

/// One of the metrics, by its key.
fn known(key: &str) -> &'static Metric {
    metric(key).expect("a metric's key")
}

/// How high a match's row is: every one the same, so a long list only draws
/// those in view.
const MATCH_ROW: Pixels = px(56.);

/// One match as a list row that opens its page. A narrow list drops the
/// match's average rating first, then yours.
fn match_row(row: &MatchRow, state: &Entity<State>, width: Pixels, cx: &App) -> Stateful<Div> {
    let m = &row.m;
    let r = &m.report;
    let dim = cx.theme().muted_foreground;
    let shown = |key: &str| {
        let metric = known(key);
        fmt(metric.unit, row.values.key(key))
    };
    let rating = row.values.key("rating");
    let about = h_flex()
        .text_xs()
        .text_color(dim)
        .whitespace_nowrap()
        .overflow_hidden()
        .child(format!("{} · {}-{}-{} · Rating\u{a0}", date(m.played_at), r.stats.kills, r.stats.deaths, r.stats.assists))
        .child(ui::rated(rating, shown("rating")))
        .child(format!("\u{a0}· ADR {} · HS {} · Xhair {}", shown("adr"), shown("hs_kills"), shown("crosshair")));
    let color = ui::result_color(r.result, cx);
    let id = m.match_id;

    // Matches saved before ranks were read have no badges; the columns stay.
    let yours = h_flex().w(px(116.)).gap_2().when_some(row.standing, |d, standing| {
        d.child(ui::standing_badge(standing, Badge::Row, cx)).children(r.rank.and_then(|rank| rank.change()).map(|c| ui::premier_change(c, cx)))
    });
    let mut note = row
        .standing
        .map(|s| ui::standing_note(s).unwrap_or_else(|| "Your Premier rating after this match, and what you won or lost in it".into()));
    if let Some(note) = note.as_mut().filter(|_| r.rank.is_some_and(|rank| rank.earlier_season)) {
        note.push_str(" (an earlier season)");
    }
    let average = h_flex()
        .w(px(92.))
        .gap_2()
        .justify_end()
        .when_some(row.premier_average, |d, rating| d.child(ui::caption("avg", cx)).child(ui::premier_badge(rating, Badge::Row)));

    let state = state.clone();
    h_flex()
        .id(("match", id as u64))
        .w_full()
        .h(MATCH_ROW)
        .px_4()
        .gap_4()
        .cursor_pointer()
        .hover(|d| d.bg(cx.theme().list_hover))
        .role(Role::Button)
        .aria_label(format!("{}, {} {}–{}", map_name(&m.map), ui::result_word(r.result), r.rounds_won, r.rounds_lost))
        .on_click(move |_, _, cx| state.update(cx, |_, cx| cx.emit(Event::OpenMatch(id))))
        .child(
            div()
                .flex_none()
                .w(px(52.))
                .text_center()
                .font_bold()
                .font_features(ui::tnum())
                .text_color(color)
                .child(format!("{}–{}", r.rounds_won, r.rounds_lost)),
        )
        .child(v_flex().flex_1().min_w_0().child(div().text_sm().font_medium().child(map_name(&m.map))).child(about))
        .when(width >= px(520.), |d| d.child(yours.id("yours").when_some(note, |d, note| d.tooltip(ui::tooltip(note)))))
        .when(width >= px(640.), |d| {
            d.child(average.id("average").tooltip(ui::tooltip("Average Premier rating in this match, going into it")))
        })
        .child(div().flex_none().w(px(36.)).text_right().text_sm().font_semibold().text_color(color).child(ui::result_word(r.result)))
        .child(ui::chevron(cx))
}

/// "10 matches", for headings about your last ones.
pub fn matches(n: usize) -> String {
    plural(n, "match", "matches")
}

pub fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// A row saying that matches lack what a page shows because an older version
/// saved them, with a button to sync, which reads their demos again.
fn resync_row(title: String, about: &'static str, cx: &App) -> Div {
    let button = Button::new("resync").outline().small().label("Sync").on_click(|_, window, cx| window.dispatch_action(Box::new(crate::Sync), cx));
    let row = ui::row(title, Some(about.into()), button, cx);
    ui::boxed([ui::with_icon(Lucide::Info, cx.theme().muted_foreground, row)], cx)
}

/// What a page says about matches saved before what it shows was recorded:
/// a sync row for those it reads again, a note for those whose demo is gone.
fn missing(missing: Missing, what: &str, cx: &App) -> Option<Div> {
    let again = (missing.readable > 0).then(|| {
        let about = "They were saved before it was recorded. A sync reads their demos again.";
        resync_row(format!("{} without {what}", matches(missing.readable)), about, cx)
    });
    let gone = (missing.lost > 0).then(|| {
        let count = plural(missing.lost, "match is", "matches are");
        ui::caption(format!("{count} without {what}: it couldn't be read from the demo, or wasn't recorded yet and the demo is gone."), cx)
    });
    (again.is_some() || gone.is_some()).then(|| v_flex().gap_2().children(again).children(gone))
}

/// The numbers of what you aim with, a crosshair or a mouse, beside its win rate.
const AIM_TILES: [&str; 6] = ["rating", "hs_kills", "kd", "adr", "spray_accuracy", "crosshair"];

/// How you did over the matches played with something: its win rate, then
/// the metrics `keys` that have a value.
fn performance(p: &Played, keys: &[&str], width: Pixels, cx: &App) -> Div {
    let tile = |key: &str, note: String| {
        let metric = known(key);
        ui::tile(metric.label, ui::metric_value(metric, p.values.get(metric)), ui::caption(note, cx), cx)
    };
    let tiles = keys.iter().filter(|key| p.values.key(key).is_some()).map(|key| tile(key, matches(p.matches)));
    ui::grid(ui::fitting(width, px(150.), 3), std::iter::once(tile("win_rate", record(p))).chain(tiles))
}

/// The same in short, for a card: matches, win rate and the metrics `keys`.
fn performance_lines(p: &Played, keys: &[&str], cx: &App) -> Div {
    let win_rate = fmt(known("win_rate").unit, p.values.key("win_rate"));
    let win_rate = if p.matches > 0 { format!("{win_rate} ({})", record(p)) } else { win_rate };
    v_flex()
        .gap_1()
        .child(fact("Matches", div().child(p.matches.to_string()), cx))
        .child(fact("Win rate", div().child(win_rate), cx))
        .children(keys.iter().map(|key| {
            let metric = known(key);
            fact(metric.label, ui::metric_value(metric, p.values.get(metric)), cx)
        }))
}

/// A small line of a card: a dim title, its value at the far end.
fn fact(title: impl Into<SharedString>, value: Div, cx: &App) -> Div {
    h_flex().gap_2().child(ui::caption(title, cx).flex_1().min_w_0()).child(value.flex_none().text_xs())
}

/// The dates of the first and last match.
fn when(first: i64, last: i64) -> String {
    if date(first) == date(last) { date(last) } else { format!("{} – {}", date(first), date(last)) }
}

fn record(p: &Played) -> String {
    ui::record(p.wins, p.losses, p.ties)
}

/// A card to pick one of several things with.
fn choice(picked: bool, cx: &App) -> Div {
    let border = if picked { cx.theme().blue } else { cx.theme().border };
    ui::card(cx).border_color(border).cursor_pointer().hover(|d| d.bg(cx.theme().list_hover))
}

/// A [`choice`] card as a button that picks what it shows.
fn pick_card<V: 'static>(id: impl Into<ElementId>, label: String, card: Div, cx: &mut Context<V>, pick: impl Fn(&mut V) + 'static) -> AnyElement {
    let card = card.id(id).role(Role::Button).aria_label(label).on_click(cx.listener(move |page, _, _, cx| {
        pick(page);
        cx.notify();
    }));
    ui::keyboard(card, cx)
}

/// Marks the card of what is in use.
fn in_use(text: &'static str, cx: &App) -> Div {
    div().flex_none().text_xs().text_color(cx.theme().blue).child(text)
}

/// `main`, given its width, with `side` to its right, or under it where that
/// leaves too little room.
fn beside(width: Pixels, main: impl FnOnce(Pixels) -> Div, side: Div) -> Div {
    const SIDE: Pixels = px(340.);
    const GAP: Pixels = px(12.);
    if width < px(720.) {
        return v_flex().gap(GAP).child(main(width)).child(side);
    }
    h_flex().items_start().gap(GAP).child(main(width - SIDE - GAP).flex_1().min_w_0()).child(side.flex_none().w(SIDE))
}

/// A map on a page is at most this wide and high.
const MAP: Pixels = px(620.);

/// `map`, given its width, with `side` to its right, or under it where the map
/// would get too small.
fn beside_map(window: &Window, map: impl FnOnce(Pixels) -> Div, side: Div) -> Div {
    const SIDE: Pixels = px(320.);
    const GAP: Pixels = px(24.);
    let width = ui::content_width(window, WIDTH);
    let beside = width >= px(720.);
    let (both, room) = if beside { (h_flex().items_start().gap(GAP), width - SIDE - GAP) } else { (v_flex().gap_5(), width) };
    let room = room.min(MAP);
    both.child(map(room).flex_none().w(room).gap_2()).child(side.flex_1().min_w_0())
}
