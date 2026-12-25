//! Compare: your recent matches next to the other players in them.

use std::sync::Arc;

use cs2_analysis::trends::METRICS;
use cs2_cli::history::MIN_BASELINE_PLAYERS;
use cs2_view::data::{Group, Summary};
use cs2_view::format::{AREAS, area_name};
use gpui_kit::assets::IconName as Lucide;

use crate::prelude::*;
use crate::state::{Load, State, follow, load};
use crate::{chart, ui};

const LAST: [usize; 4] = [5, 10, 20, 50];
/// How wide the strip and the number columns are.
const STRIP: f32 = 240.0;
const NUMBER: Pixels = px(96.);
const DIFFERENCE: Pixels = px(120.);

pub struct Compare {
    state: Entity<State>,
    data: Load<(Arc<Summary>, Arc<Group>)>,
    _load: Task<()>,
    _reload: Subscription,
}

impl Compare {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow(&state, cx, Self::load);
        let mut page = Compare { state, data: Load::Loading, _load: Task::ready(()), _reload: reload };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (summary, reference) = self.state.update(cx, |state, cx| (state.summary(cx), state.reference(cx)));
        self._load = load(cx, async move { Ok((summary.await?, reference.await?)) }, |page, data, _| page.data = data);
    }
}

impl Render for Compare {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (s, g) = match self.data.ready(cx) {
            Ok((s, _)) if s.matches.is_empty() => return super::no_matches(s.other_modes, cx),
            Ok(data) => data,
            Err(page) => return page,
        };
        let last = self.state.read(cx).settings.compare_last;
        let yours = s.window(0, last);
        let about = format!("Your last {} vs the other players in your matches", super::matches(last.min(s.matches.len())));
        // Everything to compare is read already: the window only draws itself again.
        let picker = super::picker("compare-last", &LAST, last, &self.state, |state, last, cx| {
            state.remember(|settings| settings.compare_last = last);
            cx.notify();
        });
        let head = super::heading("Compare", about, picker, cx);
        if !g.enough {
            let why = format!("There aren't enough matches to compare with yet: {} of {MIN_BASELINE_PLAYERS} player-matches.", g.players);
            return v_flex().size_full().p_6().child(head).child(ui::status(Lucide::Scale, "No baselines yet", why, None, cx)).into_any_element();
        }

        // A narrow page drops the strip, then the difference.
        let width = ui::content_width(window, super::SKILL_WIDTH);
        let (strip, difference) = (width >= px(820.), width >= px(520.));
        let line = || h_flex().px_4().gap_4().min_h(px(30.));
        let number = || div().flex_none().w(NUMBER).text_right().font_features(ui::tnum());
        let header = |text: SharedString| ui::caption(text, cx).font_medium();
        let legend = "The strip runs from 0 to the row's largest value: the filled dot is you, the hollow one the baseline.";
        let mut table = v_flex().py_2().text_sm().child(
            line()
                .child(header("Metric".into()).flex_1())
                .child(header("You".into()).w(NUMBER).text_right())
                .child(header(g.label.clone().into()).w(NUMBER).text_right())
                .when(strip, |d| {
                    d.child(
                        header("● you  ○ them · from 0 to the largest".into()).w(px(STRIP)).id("legend").tooltip(ui::tooltip(legend)),
                    )
                })
                .when(difference, |d| d.child(header("Difference".into()).w(DIFFERENCE))),
        );
        for area in AREAS {
            table = table.child(
                div().mt_2().px_4().py_2().border_t_1().border_color(cx.theme().border).text_sm().font_semibold().child(area_name(area)),
            );
            for metric in METRICS.iter().filter(|m| m.area == area) {
                let (mine, theirs) = (yours.get(metric), g.values.get(metric));
                table = table.child(
                    line()
                        .hover(|d| d.bg(cx.theme().list_hover))
                        .child(div().flex_1().min_w_0().truncate().child(metric.label))
                        .child(number().font_semibold().child(ui::metric_value(metric, mine)))
                        .child(number().text_color(cx.theme().muted_foreground).child(ui::metric_value(metric, theirs)))
                        .when(strip, |d| d.child(chart::strip(metric, mine, theirs, STRIP, cx)))
                        .when(difference, |d| d.child(div().flex_none().w(DIFFERENCE).child(ui::delta(metric, mine, theirs, cx)))),
                );
            }
        }
        let baseline = format!("Baseline: {}, {} players in {} matches", g.label.to_lowercase(), g.players, g.matches);
        let content = v_flex().gap_3().child(head).child(ui::caption(baseline, cx)).child(ui::boxed([table.into_any_element()], cx));
        ui::page("compare", super::SKILL_WIDTH, content)
    }
}
