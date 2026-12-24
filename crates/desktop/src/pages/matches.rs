//! Matches: every saved match, newest first, filterable by map.

use std::sync::Arc;

use cs2_view::data::Summary;
use cs2_view::format::map_name;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};
use gpui_kit::component::IndexPath;

use crate::prelude::*;
use crate::state::{Load, State};
use crate::ui;

const ALL: &str = "All maps";

pub struct Matches {
    state: Entity<State>,
    summary: Load<Arc<Summary>>,
    maps: Entity<SelectState<Vec<String>>>,
    map: Option<String>,
    _load: Task<()>,
    _events: [Subscription; 2],
}

impl Matches {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let maps = cx.new(|cx| SelectState::new(vec![ALL.to_string()], Some(IndexPath::default()), window, cx));
        let events = [
            cx.subscribe_in(&state, window, |page, _, event, window, cx| {
                if *event == crate::state::Event::Reloaded {
                    page.load(window, cx);
                }
            }),
            cx.subscribe(&maps, |page, _, event: &SelectEvent<Vec<String>>, cx| {
                let SelectEvent::Confirm(picked) = event;
                page.map = picked.clone().filter(|map| map != ALL);
                cx.notify();
            }),
        ];
        let mut page = Matches { state, summary: Load::Loading, maps, map: None, _load: Task::ready(()), _events: events };
        page.load(window, cx);
        page
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = self.state.update(cx, |state, cx| state.summary(cx));
        self._load = cx.spawn_in(window, async move |page, cx| {
            let read = read.await;
            let _ = page.update_in(cx, |page, window, cx| {
                match read {
                    Ok(summary) => {
                        let mut maps: Vec<String> = summary.matches.iter().map(|m| map_name(&m.m.map)).collect();
                        maps.sort();
                        maps.dedup();
                        maps.insert(0, ALL.into());
                        let picked = page.map.as_ref().and_then(|map| maps.iter().position(|m| m == map)).unwrap_or(0);
                        if picked == 0 {
                            page.map = None;
                        }
                        page.maps.update(cx, |select, cx| {
                            select.set_items(maps, window, cx);
                            select.set_selected_index(Some(IndexPath::default().row(picked)), window, cx);
                        });
                        page.summary = Load::Ready(summary);
                    }
                    Err(e) => page.summary = Load::Failed(e.0),
                }
                cx.notify();
            });
        });
    }
}

impl Render for Matches {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let summary = match &self.summary {
            Load::Loading => return ui::spinner_page(),
            Load::Failed(why) => return ui::error_page(why, cx),
            Load::Ready(summary) if summary.matches.is_empty() => return super::no_matches(summary.other_modes, cx),
            Load::Ready(summary) => summary.clone(),
        };
        let shown: Vec<usize> =
            (0..summary.matches.len()).filter(|&i| self.map.as_ref().is_none_or(|map| *map == map_name(&summary.matches[i].m.map))).collect();
        let about = super::matches(shown.len());
        let filter = div().w(px(160.)).child(Select::new(&self.maps).small().accessibility_label("Map"));
        let width = ui::content_width(window, super::WIDTH);
        let (state, border) = (self.state.clone(), cx.theme().border);
        let list = uniform_list("matches", shown.len(), move |range, _, cx| {
            range
                .map(|i| {
                    let row = super::match_row(&summary.matches[shown[i]], &state, width, cx);
                    div().w_full().when(i > 0, |d| d.border_t_1().border_color(border)).child(row)
                })
                .collect::<Vec<_>>()
        })
        .size_full();
        v_flex()
            .size_full()
            .items_center()
            .child(
                v_flex()
                    .size_full()
                    .max_w(super::WIDTH)
                    .p_6()
                    .gap_4()
                    .child(super::heading("Matches", about, filter, cx))
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .rounded(cx.theme().radius_lg)
                            .border_1()
                            .border_color(border)
                            .bg(cx.theme().list_even)
                            .overflow_hidden()
                            .child(list),
                    ),
            )
            .into_any_element()
    }
}
