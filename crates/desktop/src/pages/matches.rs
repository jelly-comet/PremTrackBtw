//! Matches: every saved match, newest first, filterable by map.

use std::rc::Rc;
use std::sync::Arc;

use cs2_view::data::Summary;
use cs2_view::format::map_name;
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{Select, SelectEvent};

use crate::prelude::*;
use crate::state::{Load, State};
use crate::ui::{self, Choice, Choices, Picker};

pub struct Matches {
    state: Entity<State>,
    summary: Load<Arc<Summary>>,
    maps: Picker<Option<String>>,
    /// The map picked; `None` for all of them.
    map: Option<String>,
    /// Of each row shown, to go from one to the next with the arrow keys.
    rows: Rc<[FocusHandle]>,
    scroll: UniformListScrollHandle,
    _load: Task<()>,
    _events: [Subscription; 2],
}

impl Matches {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let maps = ui::picker(vec![Choice::new("All maps", None)], 0, window, cx);
        let events = [
            cx.subscribe_in(&state, window, |page, _, event, window, cx| {
                if *event == crate::state::Event::Reloaded {
                    page.load(window, cx);
                }
            }),
            cx.subscribe(&maps, |page, _, event: &SelectEvent<Choices<Option<String>>>, cx| {
                let SelectEvent::Confirm(picked) = event;
                page.map = picked.clone().flatten();
                cx.notify();
            }),
        ];
        let mut page = Matches { state, summary: Load::Loading, maps, map: None, rows: Rc::default(), scroll: UniformListScrollHandle::new(), _load: Task::ready(()), _events: events };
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
                        let mut choices = vec![Choice::new("All maps", None)];
                        choices.extend(maps.into_iter().map(|map| Choice::new(map.clone(), Some(map))));
                        let picked = choices.iter().position(|choice| choice.value == page.map).unwrap_or(0);
                        page.map = choices[picked].value.clone();
                        page.maps.update(cx, |select, cx| {
                            select.set_items(choices, window, cx);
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

    /// The arrow keys go from match to match, also to those out of view, which
    /// Tab doesn't reach.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let Some(at) = self.rows.iter().position(|row| row.is_focused(window)) else { return };
        let last = self.rows.len() - 1;
        let to = match event.keystroke.key.as_str() {
            "up" => at.saturating_sub(1),
            "down" => (at + 1).min(last),
            "home" => 0,
            "end" => last,
            _ => return,
        };
        self.scroll.scroll_to_item(to, ScrollStrategy::Nearest);
        self.rows[to].focus(window, cx);
        cx.stop_propagation();
        cx.notify();
    }
}

impl Render for Matches {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let summary = match self.summary.ready(cx) {
            Ok(summary) if summary.matches.is_empty() => return super::no_matches(summary.other_modes, cx),
            Ok(summary) => summary.clone(),
            Err(page) => return page,
        };
        let shown: Vec<usize> =
            (0..summary.matches.len()).filter(|&i| self.map.as_ref().is_none_or(|map| *map == map_name(&summary.matches[i].m.map))).collect();
        let about = super::matches(shown.len());
        let filter = div().w(px(160.)).child(Select::new(&self.maps).small().accessibility_label("Map"));
        let width = ui::content_width(window, super::WIDTH);
        let (state, border) = (self.state.clone(), cx.theme().border);
        if self.rows.len() != shown.len() {
            self.rows = shown.iter().map(|_| cx.focus_handle().tab_index(0).tab_stop(true)).collect();
        }
        let rows = self.rows.clone();
        let list = uniform_list("matches", shown.len(), move |range, _, cx| {
            range
                .map(|i| {
                    let row = super::match_row(&summary.matches[shown[i]], &state, width, cx).track_focus(&rows[i]);
                    let row = ui::keyboard(row, cx);
                    div().w_full().when(i > 0, |d| d.border_t_1().border_color(border)).child(row)
                })
                .collect::<Vec<_>>()
        })
        .track_scroll(&self.scroll)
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
                            .on_key_down(cx.listener(Self::key))
                            .child(list),
                    ),
            )
            .into_any_element()
    }
}
