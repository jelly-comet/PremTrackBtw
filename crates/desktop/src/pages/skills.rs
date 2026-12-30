//! The skill areas' pages (Impact with Positioning, Aim with Movement,
//! Utility): the focus areas with what to practise, a percentile per metric
//! against a group of players and a chart per metric, both over your last
//! matches.

use std::sync::Arc;

use cs2_analysis::Area;
use cs2_analysis::trends::{Better, METRICS, Metric};
use cs2_cli::skills::{Baseline, FamilyScore, Report, Score, verdict};
use cs2_drills::Drill;
use cs2_view::advice::drill_for;
use cs2_view::data::{Group, MatchRow, ROLLING, Summary};
use cs2_view::format::{date, fmt, map_name};

use gpui_kit::component::button::Button;

use crate::assets::Lucide;
use crate::prelude::*;
use crate::chart::{Point, Trend};
use crate::state::{Event, Load, State, follow_last, load};
use crate::ui;

/// A skill page. Positioning is part of Impact's and Movement of Aim's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Page {
    Impact,
    Aim,
    Utility,
}

impl Page {
    /// The page that shows `area`.
    pub const fn of(area: Area) -> Self {
        match area {
            Area::Impact | Area::Positioning => Self::Impact,
            Area::Aim | Area::Movement => Self::Aim,
            Area::Utility => Self::Utility,
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Impact => "Impact",
            Self::Aim => "Aim",
            Self::Utility => "Utility",
        }
    }

    /// The page's tab, as the sidebar and the settings name it.
    pub const fn tab(self) -> &'static str {
        match self {
            Self::Impact => "impact",
            Self::Aim => "aim",
            Self::Utility => "utility",
        }
    }
}

struct Data {
    summary: Arc<Summary>,
    report: Arc<Report>,
    /// How many matches the stats count.
    last: usize,
    trends: Vec<TrendCard>,
}

/// One metric's chart: its headline is your latest value or the average of
/// your last [`ROLLING`] matches. No chart without two points to draw.
struct TrendCard {
    metric: &'static Metric,
    headline: Option<f64>,
    chart: Result<Entity<Trend>, &'static str>,
}

pub struct Skills {
    state: Entity<State>,
    page: Page,
    data: Load<Data>,
    _load: Task<()>,
    _reload: Subscription,
}

impl Skills {
    pub fn new(state: Entity<State>, page: Page, cx: &mut Context<Self>) -> Self {
        let reload = follow_last(&state, cx, Self::load);
        let mut view = Skills { state, page, data: Load::Loading, _load: Task::ready(()), _reload: reload };
        view.load(cx);
        view
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (last, summary, report, reference) = self.state.update(cx, |state, cx| {
            let last = state.settings.last;
            (last, state.summary(cx), state.skills(last, cx), state.reference(cx))
        });
        let read = async move { Ok((summary.await?, report.await?, reference.await?)) };
        self._load = load(cx, read, move |view, loaded, cx| {
            let page = view.page;
            view.data = loaded.map(|(summary, report, reference)| {
                let shown = &summary.matches[..summary.matches.len().min(last)];
                let reference = Some(&*reference).filter(|g| g.enough);
                let trends = METRICS.iter().filter(|m| Page::of(m.area) == page).map(|m| trend(shown, m, reference, cx)).collect();
                Data { summary, report, last, trends }
            });
        });
    }
}

/// `metric`'s chart over `shown`, newest first.
fn trend(shown: &[MatchRow], metric: &'static Metric, reference: Option<&Group>, cx: &mut App) -> TrendCard {
    let headline = if metric.is_standing() {
        shown.iter().find_map(|m| m.values.get(metric))
    } else {
        shown.first().and_then(|m| m.rolling.get(metric))
    };
    // Oldest first.
    let points: Vec<Point> = shown
        .iter()
        .rev()
        .map(|m| Point {
            value: m.values.get(metric),
            average: if metric.is_standing() { m.values.get(metric) } else { m.rolling.get(metric) },
            result: Some(m.m.report.result),
            label: format!("{} · {}", date(m.m.played_at), map_name(&m.m.map)),
        })
        .collect();
    let known = points.iter().filter(|p| p.average.is_some()).count();
    let chart = match known {
        0 if metric.is_standing() => Err("No rating yet this season"),
        0 | 1 => Err("Not enough data"),
        _ => {
            let line = reference.and_then(|g| Some((g.label.clone(), g.values.get(metric)?)));
            Ok(cx.new(|_| Trend::new(metric, points, line)))
        }
    };
    TrendCard { metric, headline, chart }
}

impl Render for Skills {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let data = match self.data.ready(cx) {
            Ok(data) if data.summary.matches.is_empty() => return super::no_matches(data.summary.other_modes, cx),
            Ok(data) => data,
            Err(page) => return page,
        };
        let r = &data.report;
        let width = ui::content_width(window, super::SKILL_WIDTH);
        let mut about = format!(
            "Your last {} against {}: {} player-matches from {}. “Better than” counts the group's single matches you beat",
            super::matches(r.recent),
            cs2_cli::skills::GROUP,
            r.group_players,
            super::matches(r.group_matches as usize),
        );
        if let Some(b) = r.baseline {
            about.push_str(&format!("; “{}” is {}", b.noun(), b.describe()));
        }
        about.push('.');
        let mut content = v_flex().gap_3().child(super::heading(self.page.title(), about, super::last_picker(&self.state, cx), cx));

        let scores: Vec<&Score> = r.scores.iter().filter(|s| Page::of(s.metric.area) == self.page && s.you.is_some()).collect();
        if scores.iter().any(|s| s.percentile.is_some()) {
            // Weakest first, as on the Overview.
            let focus: Vec<AnyElement> = r
                .families
                .iter()
                .filter(|f| Page::of(f.family.area) == self.page)
                .map(|f| {
                    let train = drill_for(f).map(|drill| train_button(f.family.key, drill, &self.state));
                    focus_card(f, r.baseline, cx).children(train.map(|train| h_flex().child(train))).into_any_element()
                })
                .collect();
            if !focus.is_empty() {
                content = content
                    .child(ui::section_title("Focus areas"))
                    .child(ui::dim("Weakest first, with what to practise.", cx))
                    .child(ui::masonry(ui::fitting(width, px(300.), 3), focus));
            }
            let cards = scores.into_iter().map(|s| skill_card(s, r.baseline, cx));
            content = content.child(ui::section_title("Skills")).child(ui::grid(ui::fitting(width, px(250.), 4), cards));
        } else {
            content = content
                .child(ui::section_title("Skills"))
                .child(ui::dim("Not enough matches yet: play or import more to rank your skills.", cx));
        }

        content = content.child(ui::section_title("Trends"));
        // As many matches as the stats count.
        let shown = data.summary.matches.len().min(data.last);
        content = if shown < 2 {
            content.child(ui::dim(format!("Trends need at least 2 matches; you have {shown}."), cx))
        } else {
            // A point's average also counts the matches just before it, older
            // ones included: the line starts at the first match shown.
            let about = format!(
                "Your last {}, oldest to newest. Lines are the average of {ROLLING} matches up to each one; dots are single matches. \
                 A dashed line is the average of the other players in your matches.",
                super::matches(shown),
            );
            let cards = data.trends.iter().map(|t| trend_card(t, cx));
            content.child(ui::dim(about, cx)).child(ui::grid(ui::fitting(width, px(300.), 3), cards))
        };
        ui::page(self.page.tab(), super::SKILL_WIDTH, content)
    }
}

fn trend_card(t: &TrendCard, cx: &App) -> AnyElement {
    let better = if t.metric.better == Better::Higher { "Higher is better" } else { "Lower is better" };
    let chart = match &t.chart {
        Ok(chart) => chart.clone().into_any_element(),
        Err(why) => div().h(px(140.)).flex().items_center().justify_center().child(ui::dim(*why, cx)).into_any_element(),
    };
    ui::card(cx)
        .child(
            // Takes what a taller card beside it leaves, so that their charts line up.
            v_flex()
                .flex_1()
                .child(title_row(t.metric.label, Some(ui::metric_value(t.metric, t.headline).flex_none().font_semibold())))
                .child(ui::caption(better, cx)),
        )
        .child(chart)
        .into_any_element()
}

/// A card's title, which wraps when it is too long to fit before `end`.
fn title_row(title: &'static str, end: Option<Div>) -> Div {
    h_flex().gap_2().items_start().child(div().flex_1().min_w_0().font_semibold().child(title)).children(end)
}

fn skill_card(s: &Score, baseline: Option<Baseline>, cx: &App) -> AnyElement {
    let notes = h_flex().gap_2().justify_between().child(ui::caption(
        s.percentile.map_or("not enough group data".into(), |p| format!("Better than {p:.0}%")),
        cx,
    ));
    let moved = s.percentile.zip(s.previous_percentile).map(|(now, before)| {
        // "Up from" only against older matches: all your matches include the
        // last ones.
        let earlier = baseline.is_none_or(|b| b.is_earlier());
        if (now - before).abs() < 5.0 {
            format!("≈ same as {}", baseline.map_or("before", |b| b.noun()))
        } else if earlier {
            format!("{} from {before:.0}%", if now > before { "▲ up" } else { "▼ down" })
        } else {
            format!("{} your average {before:.0}%", if now > before { "▲ above" } else { "▼ below" })
        }
    });
    ui::card(cx)
        .child(title_row(s.metric.label, s.percentile.map(|p| ui::verdict(verdict(p), cx))))
        .child(
            h_flex()
                .justify_between()
                .child(div().text_xl().font_bold().font_features(ui::tnum()).child(fmt(s.metric.unit, s.you)))
                .child(ui::caption(format!("group {}", fmt(s.metric.unit, s.group_avg)), cx)),
        )
        .child(ui::percentile_bar(s.metric.key, s.percentile, cx))
        .child(notes.children(moved.map(|m| ui::caption(m, cx))))
        .into_any_element()
}

/// Goes to the Trainer page, for `drill`. `id` tells it from others on the page.
pub fn train_button(id: &'static str, drill: Drill, state: &Entity<State>) -> Button {
    let state = state.clone();
    let button = Button::new(format!("train-{id}")).small().icon(Lucide::Dumbbell).label(format!("Train it: {}", drill.title()));
    button.on_click(move |_, _, cx| state.update(cx, |_, cx| cx.emit(Event::ShowTab("trainer"))))
}

/// `baseline` is what the report's "before" percentiles count.
pub fn focus_card(f: &FamilyScore, baseline: Option<Baseline>, cx: &App) -> Div {
    let mut what = format!("{} Better than {:.0}%", f.family.what, f.percentile);
    if let Some(before) = f.previous_percentile {
        what.push_str(&format!(" ({}: {before:.0}%)", baseline.map_or("before", |b| b.noun())));
    }
    what.push('.');
    ui::card(cx)
        .child(title_row(f.family.title, Some(ui::verdict(verdict(f.percentile), cx))))
        .child(ui::dim(what, cx))
        .child(ui::percentile_bar(f.family.key, Some(f.percentile), cx))
        .child(v_flex().pt_1().gap_2().text_sm().children(f.family.advice.iter().map(|advice| {
            h_flex().items_start().gap_2().child(ui::dim("•", cx)).child(div().flex_1().min_w_0().child(*advice))
        })))
}
