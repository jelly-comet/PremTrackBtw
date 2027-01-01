//! Elements the pages share, in the components' own dark theme. Only colours
//! that mean something in CS2 are set here: Premier tiers and grades.

use cs2_analysis::rank::{Rank, Standing};
use cs2_analysis::trends::{Better, Metric, Unit};
use cs2_analysis::{Insight, MatchResult, Verdict};
pub use cs2_view::format::*;
use gpui_kit::base::{A11yDisabledExt as _, InteractiveElementExt as _};
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::progress::Progress;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::select::{SelectItem, SelectState};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::window_paddings;
use gpui_kit::component::tooltip::Tooltip;
use gpui_kit::component::{Icon, IconName, IndexPath, WindowExt as _};

use crate::assets::Lucide;
use crate::prelude::*;
use crate::state::{State, toast};

/// How wide the sidebar is, and as only icons.
pub const SIDEBAR: Pixels = px(220.);
pub const SIDEBAR_ICONS: Pixels = px(48.);
/// Up to this window width the sidebar shows only its icons.
pub const NARROW: Pixels = px(860.);
/// Between cards.
const GAP: Pixels = px(12.);
/// Around a page's content.
const PAGE_PADDING: Pixels = px(24.);

/// How wide the window is, without the shadow some desktops have the app draw around it.
pub fn window_width(window: &Window) -> Pixels {
    let shadow = window_paddings(window);
    window.viewport_size().width - shadow.left - shadow.right
}

/// How wide a page's content is, when it gets at most `max`.
pub fn content_width(window: &Window, max: Pixels) -> Pixels {
    let window = window_width(window);
    let sidebar = if window < NARROW { SIDEBAR_ICONS } else { SIDEBAR };
    (window - sidebar).min(max) - PAGE_PADDING * 2.
}

/// How many cards at least `min` wide fit next to each other, up to `most`.
pub fn fitting(width: Pixels, min: Pixels, most: usize) -> usize {
    (((width + GAP) / (min + GAP)).floor() as usize).clamp(1, most)
}

/// Digits that are all as wide, so numbers line up.
pub fn tnum() -> FontFeatures {
    FontFeatures(std::sync::Arc::new(vec![("tnum".into(), 1)]))
}

/// A page: scrolls, centred, at most `max` wide.
pub fn page(id: &'static str, max: Pixels, content: impl IntoElement) -> AnyElement {
    div().id(id).size_full().child(div().size_full().overflow_y_scrollbar().id(id).child(centred(max, content))).into_any_element()
}

/// [`page`], where the caller keeps how far it is scrolled.
pub fn page_at(id: &'static str, max: Pixels, scroll: &ScrollHandle, content: impl IntoElement) -> AnyElement {
    div()
        .relative()
        .size_full()
        .child(div().id(id).size_full().track_scroll(scroll).overflow_y_scroll().lock_scroll_axis().child(centred(max, content)))
        .vertical_scrollbar(scroll)
        .into_any_element()
}

fn centred(max: Pixels, content: impl IntoElement) -> Div {
    h_flex().w_full().justify_center().items_start().child(div().w_full().max_w(max).p(PAGE_PADDING).pb(px(48.)).child(content))
}

pub fn spinner_page() -> AnyElement {
    div().size_full().flex().items_center().justify_center().child(Spinner::new().large()).into_any_element()
}

/// A page that says something instead of showing it, with what to do about it.
pub fn status(icon: impl Into<Icon>, title: impl Into<SharedString>, about: impl Into<SharedString>, action: Option<AnyElement>, cx: &App) -> AnyElement {
    v_flex()
        .size_full()
        .items_center()
        .justify_center()
        .gap_3()
        .p_8()
        .child(Icon::new(icon).size_10().text_color(cx.theme().muted_foreground))
        .child(div().text_xl().font_semibold().child(title.into()))
        .child(div().max_w(px(480.)).text_center().text_sm().text_color(cx.theme().muted_foreground).child(about.into()))
        .children(action.map(|a| div().pt_2().child(a)))
        .into_any_element()
}

pub fn error_page(why: &SharedString, cx: &App) -> AnyElement {
    status(IconName::TriangleAlert, "Couldn't load this", why.clone(), None, cx)
}

pub fn title(text: impl Into<SharedString>) -> Div {
    div().text_2xl().font_semibold().child(text.into())
}

pub fn section_title(text: impl Into<SharedString>) -> Div {
    div().pt_4().text_lg().font_semibold().child(text.into())
}

pub fn dim(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_sm().text_color(cx.theme().muted_foreground).child(text.into())
}

/// Text whose digits are all as wide.
pub fn digits(text: impl Into<SharedString>) -> Div {
    div().font_features(tnum()).child(text.into())
}

pub fn caption(text: impl Into<SharedString>, cx: &App) -> Div {
    div().text_xs().text_color(cx.theme().muted_foreground).child(text.into())
}

/// A bordered box.
pub fn card(cx: &App) -> Div {
    v_flex().min_w_0().p_4().gap_2().rounded(cx.theme().radius_lg).border_1().border_color(cx.theme().border).bg(cx.theme().list_even)
}

/// `items` in `columns` columns as wide as each other, row by row.
pub fn grid(columns: usize, items: impl IntoIterator<Item = AnyElement>) -> Div {
    div().grid().grid_cols(columns as u16).gap(GAP).children(items)
}

/// `items` in `columns` columns, each as high as it is: the next one goes
/// under the one above it.
pub fn masonry(columns: usize, items: impl IntoIterator<Item = AnyElement>) -> Div {
    let mut stacks: Vec<Vec<AnyElement>> = (0..columns).map(|_| Vec::new()).collect();
    for (i, item) in items.into_iter().enumerate() {
        stacks[i % columns].push(item);
    }
    h_flex().items_start().gap(GAP).children(stacks.into_iter().map(|stack| v_flex().flex_1().min_w_0().gap(GAP).children(stack)))
}

/// A stat: a small label, a big value and a note under it.
pub fn tile(label: impl Into<SharedString>, value: impl IntoElement, note: impl IntoElement, cx: &App) -> AnyElement {
    card(cx)
        .gap_1()
        .child(caption(label, cx).truncate())
        .child(div().text_2xl().font_bold().font_features(tnum()).child(value))
        .child(div().text_xs().child(note))
        .into_any_element()
}

/// Rows in a bordered box, a line between them.
pub fn boxed(rows: impl IntoIterator<Item = AnyElement>, cx: &App) -> Div {
    let border = cx.theme().border;
    v_flex().rounded(cx.theme().radius_lg).border_1().border_color(border).bg(cx.theme().list_even).overflow_hidden().children(
        rows.into_iter().enumerate().map(|(i, row)| div().when(i > 0, |d| d.border_t_1().border_color(border)).child(row)),
    )
}

/// A titled list, with a line about it.
pub fn group(title: impl Into<SharedString>, about: Option<SharedString>, content: impl IntoElement, cx: &App) -> Div {
    v_flex()
        .gap_2()
        .child(v_flex().child(div().font_semibold().child(title.into())).children(about.map(|a| caption(a, cx))))
        .child(content)
}

/// A row: a title over a dim line, and what is at its end.
pub fn row(title: impl IntoElement, subtitle: Option<SharedString>, end: impl IntoElement, cx: &App) -> AnyElement {
    h_flex()
        .px_4()
        .py_2()
        .gap_3()
        .min_h(px(44.))
        .child(v_flex().flex_1().min_w_0().text_sm().child(title).children(subtitle.map(|s| caption(s, cx))))
        .child(div().flex_none().child(end))
        .into_any_element()
}

/// `row` after an icon.
pub fn with_icon(icon: impl Into<Icon>, color: Hsla, row: AnyElement) -> AnyElement {
    h_flex()
        .pl_4()
        .child(Icon::new(icon).small().flex_none().text_color(color))
        .child(div().flex_1().min_w_0().child(row))
        .into_any_element()
}

/// An icon, a title and a line about it.
pub fn info(icon: impl Into<Icon>, title: impl Into<SharedString>, about: impl Into<SharedString>, cx: &App) -> AnyElement {
    with_icon(icon, cx.theme().muted_foreground, row(title.into(), Some(about.into()), div(), cx))
}

/// The same for something that went wrong.
pub fn warning(title: impl Into<SharedString>, about: impl Into<SharedString>, cx: &App) -> AnyElement {
    with_icon(IconName::TriangleAlert, cx.theme().yellow, row(title.into(), Some(about.into()), div(), cx))
}

/// A line of a list, after an icon.
pub fn line(text: &str, icon: impl Into<Icon>, color: Hsla, cx: &App) -> AnyElement {
    with_icon(icon, color, row(text.to_string(), None, div(), cx))
}

pub fn good_line(text: &str, cx: &App) -> AnyElement {
    line(text, IconName::Check, cx.theme().green, cx)
}

pub fn warning_line(text: &str, cx: &App) -> AnyElement {
    line(text, IconName::TriangleAlert, cx.theme().yellow, cx)
}

/// A row for something that takes a while.
pub fn working(title: impl Into<SharedString>, about: Option<SharedString>, cx: &App) -> AnyElement {
    h_flex()
        .pl_4()
        .child(Spinner::new().small())
        .child(div().flex_1().min_w_0().child(row(title.into(), about, div(), cx)))
        .into_any_element()
}

/// What a list says when nothing is in it.
pub fn nothing(text: &'static str, cx: &App) -> AnyElement {
    div().px_4().py_3().child(dim(text, cx)).into_any_element()
}

pub fn paragraph(text: &str) -> Div {
    div().text_sm().line_height(relative(1.6)).child(text.to_string())
}

/// `row` as something to click: what a click does is up to the caller, who
/// passes it through [`keyboard`] then.
pub fn clickable(id: impl Into<ElementId>, row: impl IntoElement, cx: &App) -> Stateful<Div> {
    div().id(id).cursor_pointer().role(Role::Button).hover(|d| d.bg(cx.theme().list_hover)).child(row)
}

/// Something with a click of its own, reached with Tab and pressed with Enter
/// or Space like the kit's buttons, and scrolled into view then. A press with
/// the mouse leaves the focus where it is.
pub fn keyboard(pressed: Stateful<Div>, cx: &App) -> AnyElement {
    let ring = BoxShadow::new(px(0.), px(0.), cx.theme().ring).spread_radius(px(2.)).inset();
    pressed
        .tab_index(0)
        .focus_visible(|d| d.shadow(vec![ring]))
        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
        .a11y_disabled(false)
        .into_any_element()
}

/// At the end of a row that opens something.
pub fn chevron(cx: &App) -> Icon {
    Icon::new(IconName::ChevronRight).small().text_color(cx.theme().muted_foreground)
}

/// Something to pick in a select: its title, and what picking it gives.
#[derive(Clone)]
pub struct Choice<T> {
    pub title: SharedString,
    pub value: T,
}

impl<T> Choice<T> {
    pub fn new(title: impl Into<SharedString>, value: T) -> Self {
        Choice { title: title.into(), value }
    }
}

impl<T: Clone + PartialEq> SelectItem for Choice<T> {
    type Value = T;

    fn title(&self) -> SharedString {
        self.title.clone()
    }

    fn value(&self) -> &T {
        &self.value
    }
}

pub type Choices<T> = Vec<Choice<T>>;
pub type Picker<T> = Entity<SelectState<Choices<T>>>;

/// A select of `choices`, with the one at `picked` picked.
pub fn picker<T: Clone + PartialEq + 'static>(choices: Choices<T>, picked: usize, window: &mut Window, cx: &mut App) -> Picker<T> {
    cx.new(|cx| SelectState::new(choices, Some(IndexPath::default().row(picked)), window, cx))
}

/// The columns that fit, by index, given when each is dropped: 1 goes first,
/// 0 always stays. Those with the same number go together.
pub fn fitting_columns(drops: &[usize], fits: impl Fn(&[usize]) -> bool) -> Vec<usize> {
    let mut shown: Vec<usize> = (0..drops.len()).collect();
    for drop in 1..=drops.iter().copied().max().unwrap_or(0) {
        if fits(&shown) {
            break;
        }
        shown.retain(|&i| drops[i] != drop);
    }
    shown
}

/// A number of a row: what it is, itself, and when a narrow list drops it: 1
/// goes first, 0 always stays.
pub struct Number {
    name: SharedString,
    value: String,
    drop: usize,
    rating: Option<f64>,
}

impl Number {
    pub fn new(name: impl Into<SharedString>, value: String, drop: usize) -> Self {
        Number { name: name.into(), value, drop, rating: None }
    }

    /// In the colour of this rating's step.
    pub fn rated(self, rating: Option<f64>) -> Self {
        Number { rating, ..self }
    }
}

/// How wide a number of a row is, and what stays for the row's title.
const NUMBER: f32 = 76.;
const NUMBER_TITLE: f32 = 190.;

/// The numbers that fit in a row `width` wide, by index.
fn numbers_fitting(numbers: &[Number], width: f32) -> Vec<usize> {
    let drops: Vec<usize> = numbers.iter().map(|n| n.drop).collect();
    fitting_columns(&drops, |shown| NUMBER_TITLE + shown.len() as f32 * NUMBER <= width)
}

/// A title over a dim line, then numbers over their names, in columns that
/// line up from row to row.
pub fn number_row(title: impl Into<SharedString>, about: impl Into<SharedString>, numbers: Vec<Number>, width: Pixels, cx: &App) -> AnyElement {
    let shown = numbers_fitting(&numbers, width.as_f32());
    let columns = numbers.into_iter().enumerate().filter(|(i, _)| shown.contains(i)).map(|(_, n)| {
        v_flex()
            .flex_none()
            .w(px(NUMBER))
            .items_end()
            .child(div().text_sm().font_semibold().child(rated(n.rating, n.value)))
            .child(caption(n.name, cx).whitespace_nowrap())
    });
    h_flex()
        .px_4()
        .py_2()
        .child(v_flex().flex_1().min_w_0().child(div().text_sm().child(title.into())).child(caption(about, cx)))
        .children(columns)
        .into_any_element()
}

/// Ask before doing something: `ok` names what is done, in red if it `deletes`.
pub fn confirm(
    title: impl Into<SharedString>,
    about: impl Into<SharedString>,
    ok: &'static str,
    deletes: bool,
    window: &mut Window,
    cx: &mut App,
    act: impl Fn(&mut Window, &mut App) + 'static,
) {
    let (title, about, act) = (title.into(), about.into(), std::rc::Rc::new(act));
    window.open_alert_dialog(cx, move |alert, _, _| {
        let act = act.clone();
        alert
            .title(title.clone())
            .description(about.clone())
            .show_cancel(true)
            .ok_text(ok)
            .ok_variant(if deletes { ButtonVariant::Danger } else { ButtonVariant::Primary })
            .on_ok(move |_, window, cx| {
                act(window, cx);
                true
            })
    });
}

/// A row that shows `inside` when it is `open`, toggled by a click.
pub fn expander(
    id: impl Into<ElementId>,
    title: impl Into<SharedString>,
    subtitle: impl Into<SharedString>,
    open: bool,
    inside: Vec<AnyElement>,
    toggle: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    cx: &App,
) -> AnyElement {
    let chevron = Icon::new(if open { IconName::ChevronUp } else { IconName::ChevronDown }).small().text_color(cx.theme().muted_foreground);
    let head = clickable(id, row(title.into(), Some(subtitle.into()), chevron, cx), cx).on_click(toggle);
    let head = keyboard(head, cx);
    let border = cx.theme().border;
    v_flex()
        .child(head)
        .when(open, |d| d.children(inside.into_iter().map(|row| div().pl_4().border_t_1().border_color(border).child(row))))
        .into_any_element()
}

/// A text field under its name, and what is next to it.
pub fn field(name: &'static str, input: impl IntoElement, end: Option<AnyElement>, cx: &App) -> AnyElement {
    v_flex()
        .px_4()
        .py_2()
        .gap_1()
        .child(caption(name, cx))
        .child(h_flex().gap_2().child(div().flex_1().min_w_0().child(input)).children(end))
        .into_any_element()
}

/// A button that opens a folder with the desktop's app for it, creating it
/// if need be.
pub fn folder_button(state: &Entity<State>, dir: std::path::PathBuf) -> Button {
    let state = state.clone();
    Button::new("open-folder").ghost().small().icon(Lucide::FolderOpen).on_click(move |_, _, cx| match std::fs::create_dir_all(&dir) {
        Ok(()) => cx.open_with_system(&dir),
        Err(e) => toast(&state, format!("Couldn't open it: creating {}: {e}", dir.display()), cx),
    })
}

/// A flat button that leads to more of what it is next to.
pub fn more(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Button {
    Button::new(id).ghost().small().label(label)
}

/// The button under a list that goes on: "Show 8 more", in steps of `step`, as
/// long as some are `left`.
pub fn show_more<V: 'static>(id: &'static str, left: usize, step: usize, more_shown: fn(&mut V), cx: &mut Context<V>) -> Option<Div> {
    (left > 0).then(|| {
        h_flex().child(more(id, format!("Show {} more", left.min(step))).on_click(cx.listener(move |view, _, _, cx| {
            more_shown(view);
            cx.notify();
        })))
    })
}

pub fn tooltip(text: impl Into<SharedString>) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| Tooltip::new(text.clone()).build(window, cx)
}

/// What is better or worse than something is green or red.
pub fn good(better: bool, cx: &App) -> Hsla {
    if better { cx.theme().green } else { cx.theme().red }
}

pub fn result_color(r: MatchResult, cx: &App) -> Hsla {
    match r {
        MatchResult::Win => cx.theme().green,
        MatchResult::Loss => cx.theme().red,
        MatchResult::Tie => cx.theme().muted_foreground,
    }
}

/// The colour of a rating's step: gold, green, light green, then light red,
/// red, dark red; none near average.
pub fn rating_color(rating: Option<f64>) -> Option<Hsla> {
    const COLOURS: [u32; 6] = [0xf6d32d, 0x33d17a, 0x8ff0a4, 0xff9f9f, 0xf66151, 0xd0353f];
    rating.and_then(rating_step).map(|step| rgb(COLOURS[step]).into())
}

/// `text` in the colour of `rating`'s step, and bold when it has one.
pub fn rated(rating: Option<f64>, text: impl Into<SharedString>) -> Div {
    let text = div().font_features(tnum()).child(text.into());
    match rating_color(rating) {
        Some(color) => text.text_color(color).font_bold(),
        None => text,
    }
}

/// A metric's value, coloured when it is the rating.
pub fn metric_value(m: &Metric, v: Option<f64>) -> Div {
    rated(v.filter(|_| m.key == "rating"), fmt(m.unit, v))
}

/// A scoreboard value in the colour of how good it is for the metric `m`:
/// dark green, green, light green, plain near average, then light red, red,
/// dark red.
pub fn graded(m: &Metric, v: Option<f64>) -> Div {
    const COLOURS: [u32; 6] = [0x26a269, 0x33d17a, 0x8ff0a4, 0xff9f9f, 0xf66151, 0xe5383f];
    let text = grades(m.key).map_or_else(|| fmt(m.unit, v), |(decimals, _)| fmt_to(m.unit, v, decimals));
    let step = v.and_then(|v| grade_step(m, v));
    div().when_some(step, |d, step| d.text_color(rgb(COLOURS[step]))).child(text)
}

/// "▲ 1.2% better" comparing `mine` with `theirs`, coloured by which way is better.
pub fn delta(m: &Metric, mine: Option<f64>, theirs: Option<f64>, cx: &App) -> Div {
    delta_in(m.unit, m.better, mine, theirs, cx)
}

/// [`delta`] for a number that isn't one of the tracked metrics.
pub fn delta_in(unit: Unit, better: Better, mine: Option<f64>, theirs: Option<f64>, cx: &App) -> Div {
    let dim = cx.theme().muted_foreground;
    let (text, color) = match (mine, theirs) {
        (Some(mine), Some(theirs)) => {
            let diff = mine - theirs;
            if diff.abs() < 0.005 * theirs.abs().max(1.0) {
                ("≈ same".to_string(), dim)
            } else {
                let better = match better {
                    Better::Higher => diff > 0.0,
                    Better::Lower => diff < 0.0,
                };
                let arrow = if diff > 0.0 { "▲" } else { "▼" };
                let word = if better { "better" } else { "worse" };
                (format!("{arrow} {} {word}", fmt(unit, Some(diff.abs()))), good(better, cx))
            }
        }
        _ => ("–".to_string(), dim),
    };
    div().flex_none().text_xs().whitespace_nowrap().text_color(color).child(text)
}

/// How large a Premier badge is.
#[derive(Clone, Copy, PartialEq)]
pub enum Badge {
    Row,
    Tile,
}

/// A Premier rating as the game shows it: the number without a thousands
/// separator, on a badge in the colour of its tier.
pub fn premier_badge(rating: i32, at: Badge) -> Div {
    const TIERS: [(u32, bool); 7] = [
        (0xb0c3d9, false),
        (0x5e98d9, false),
        (0x4b69ff, true),
        (0x8847ff, true),
        (0xd32ce6, true),
        (0xeb4b4b, true),
        (0xffd700, false),
    ];
    let (tier, light) = TIERS[premier_tier(rating) as usize];
    badge(at).bg(rgb(tier)).text_color(rgb(if light { 0xffffff } else { 0x16181d })).child(rating.to_string())
}

fn badge(at: Badge) -> Div {
    let badge = div().flex_none().flex().items_center().justify_center().rounded(px(4.)).font_bold().font_features(tnum());
    match at {
        Badge::Row => badge.w(px(58.)).h(px(22.)).text_sm(),
        Badge::Tile => badge.w(px(92.)).h(px(32.)).text_xl(),
    }
}

/// Where a player stands in Premier: their rating's badge, or in its place
/// how far the placements are, or that the rating has expired.
pub fn standing_badge(standing: Standing, at: Badge, cx: &App) -> Div {
    let text = match standing {
        Standing::Rated(rating) => return premier_badge(rating, at),
        Standing::Placement(wins) => format!("{wins}/{}", Rank::PLACEMENT_WINS),
        Standing::Placed => format!("{0}/{0}", Rank::PLACEMENT_WINS),
        Standing::Expired => "Expired".into(),
        Standing::Back => "Back".into(),
    };
    badge(at).text_xs().bg(cx.theme().secondary).text_color(cx.theme().secondary_foreground).child(text)
}

/// Premier rating won (green) or lost (red) in a match.
pub fn premier_change(change: i32, cx: &App) -> Div {
    let (text, color) = match change {
        c if c > 0 => (format!("+{c}"), cx.theme().green),
        c if c < 0 => (format!("−{}", c.abs()), cx.theme().red),
        _ => ("±0".into(), cx.theme().muted_foreground),
    };
    div().text_sm().font_features(tnum()).text_color(color).child(text)
}

/// "▲ Good", coloured by how good, always with its word.
pub fn verdict(word: &'static str, cx: &App) -> Div {
    let (icon, color) = match word {
        "Poor" | "Subpar" => ("▼", cx.theme().red),
        "Average" => ("●", cx.theme().muted_foreground),
        _ => ("▲", cx.theme().green),
    };
    div().flex_none().text_xs().font_semibold().text_color(color).child(format!("{icon} {word}"))
}

/// A 0–100 bar: yellow when weak, blue when fine, green when strong.
pub fn percentile_bar(id: impl Into<ElementId>, p: Option<f64>, cx: &App) -> Progress {
    let p = p.unwrap_or(0.0);
    let color = match p {
        p if p < 40.0 => cx.theme().yellow,
        p if p < 80.0 => cx.theme().blue,
        _ => cx.theme().green,
    };
    Progress::new(id).value(p as f32).color(color).accessibility_label(format!("Better than {p:.0}%"))
}

/// Insights as a list, or a line when there are none.
pub fn insights<'a>(list: impl IntoIterator<Item = &'a Insight>, empty: &'static str, cx: &App) -> Div {
    let mut rows: Vec<AnyElement> = list
        .into_iter()
        .map(|i| {
            let (icon, color) = match i.verdict {
                Verdict::Improve => (IconName::TriangleAlert, cx.theme().yellow),
                Verdict::Strength => (IconName::Check, cx.theme().green),
            };
            h_flex()
                .px_4()
                .py_2()
                .gap_3()
                .child(Icon::new(icon).small().text_color(color))
                .child(v_flex().flex_1().min_w_0().text_sm().child(i.message.clone()).child(caption(area_name(i.area), cx)))
                .into_any_element()
        })
        .collect();
    if rows.is_empty() {
        rows.push(nothing(empty, cx));
    }
    boxed(rows, cx)
}

/// One of the filters: what there is to pick, and which is `picked`.
pub fn segments<V: 'static, T: Copy + PartialEq + 'static>(
    id: &'static str,
    choices: impl IntoIterator<Item = (&'static str, T)>,
    picked: T,
    set: fn(&mut V, T, &mut Context<V>),
    cx: &mut Context<V>,
) -> TabBar {
    let (names, values): (Vec<_>, Vec<_>) = choices.into_iter().unzip();
    TabBar::new(id)
        .segmented()
        .small()
        .selected_index(values.iter().position(|value| *value == picked).unwrap_or(0))
        .children(names)
        .on_click(cx.listener(move |view, i: &usize, _, cx| set(view, values[*i], cx)))
}

/// Has `button` copy console commands that put a player somewhere with an aim.
pub fn copies_practice(button: Button, state: &Entity<State>, commands: String) -> Button {
    let state = state.clone();
    button
        .icon(IconName::Copy)
        .tooltip("The commands that put you there with this aim, for CS2's console in a practice match with cheats on")
        .on_click(move |_, _, cx| {
            // It may be on a row that does something else.
            cx.stop_propagation();
            cx.write_to_clipboard(ClipboardItem::new_string(commands.clone()));
            toast(&state, "Copied: paste it into CS2's console (~) in a practice match with cheats on", cx);
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn a_narrow_row_drops_numbers_in_their_order() {
        let numbers: Vec<Number> = [0, 2, 1, 1].map(|drop| Number::new("", String::new(), drop)).into();
        assert_eq!(numbers_fitting(&numbers, 1000.0), [0, 1, 2, 3]);
        assert_eq!(numbers_fitting(&numbers, NUMBER_TITLE + 3.0 * NUMBER), [0, 1]);
        assert_eq!(numbers_fitting(&numbers, 0.0), [0]);
    }
}
