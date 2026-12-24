//! The "AI review" group on the match page: a review of one player's match
//! written by a model on this computer (see `prem-track-btw review`), shown if
//! one is saved and written on request otherwise.

use std::rc::Rc;
use std::sync::Arc;

use cs2_cli::review::{self, Engine};
use cs2_coach::Review as Answer;
use cs2_view::data;
use gpui_kit::component::IndexPath;
use gpui_kit::component::select::{Select, SelectEvent, SelectState};

use crate::ai::{self, Panel, Text};
use crate::prelude::*;
use crate::state::{Event, Moment, State};
use crate::ui;

pub struct Review {
    state: Entity<State>,
    match_id: i64,
    steamid: u64,
    /// Picks the model; `None` when there is only one, or none.
    picker: Option<Entity<SelectState<Vec<String>>>>,
    panel: Entity<Panel<Answer>>,
    _models: Subscription,
    _pick: Option<Subscription>,
}

impl Review {
    pub fn new(state: Entity<State>, match_id: i64, steamid: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let models = cx.subscribe_in(&state, window, |review, _, event, window, cx| {
            // Shown again with the models there are now, unless one is writing.
            if *event == Event::ModelsChanged && !review.panel.read(cx).is_writing() {
                review.fill(window, cx);
            }
        });
        let panel = cx.new(|cx| Panel::new(state.clone(), text(&state, match_id, steamid, None), false, cx));
        let mut review = Review { state, match_id, steamid, picker: None, panel, _models: models, _pick: None };
        review.fill(window, cx);
        review
    }

    /// The model picker and the panel, from the models installed and the
    /// default set now.
    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choices = Engine::choices();
        let default = data::review_engine(None).ok().and_then(|e| choices.iter().position(|c| *c == e));
        (self.picker, self._pick) = (None, None);
        if choices.len() > 1 {
            let titles: Vec<String> = choices.iter().map(Engine::title).collect();
            let picked = IndexPath::default().row(default.unwrap_or(0));
            let picker = cx.new(|cx| SelectState::new(titles.clone(), Some(picked), window, cx));
            let ids: Vec<String> = choices.iter().map(Engine::id).collect();
            self._pick = Some(cx.subscribe(&picker, move |review, _, event: &SelectEvent<Vec<String>>, cx| {
                let SelectEvent::Confirm(Some(title)) = event else { return };
                let Some(i) = titles.iter().position(|t| t == title) else { return };
                // Each model keeps its own review of a match.
                review.show(Some(ids[i].clone()), cx);
            }));
            self.picker = Some(picker);
        }
        // Without a default among the choices, the picker shows the first
        // one: that is then the one used.
        let model = if self.picker.is_some() && default.is_none() { choices.first().map(Engine::id) } else { None };
        self.show(model, cx);
    }

    fn show(&mut self, model: Option<String>, cx: &mut Context<Self>) {
        let (state, text) = (self.state.clone(), text(&self.state, self.match_id, self.steamid, model));
        self.panel = cx.new(|cx| Panel::new(state, text, false, cx));
        cx.notify();
    }
}

impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let writing = self.panel.read(cx).is_writing();
        let picker = self.picker.as_ref().map(|picker| div().w(px(260.)).child(Select::new(picker).small().disabled(writing)));
        v_flex()
            .gap_2()
            .child(h_flex().min_h(px(28.)).justify_between().child(div().font_semibold().child("AI review")).children(picker))
            .child(self.panel.clone())
    }
}

fn text(state: &Entity<State>, match_id: i64, steamid: u64, model: Option<String>) -> Text<Answer> {
    let state = state.clone();
    Text {
        key: format!("review/{steamid}/{match_id}/{}", model.as_deref().unwrap_or_default()),
        what: "review",
        offer: "Have this match reviewed".into(),
        button: "Write Review",
        model,
        read: Arc::new(move |store, engine| review::saved(store, &data::review_facts(store, match_id, steamid, engine)?, engine)),
        since: None,
        write: Arc::new(move |store, engine, on_text| {
            review::write(store, &data::review_facts(store, match_id, steamid, engine)?, engine, on_text)
        }),
        show: Rc::new(move |written, cx| show(&state, match_id, steamid, &written.answer, cx)),
    }
}

fn show(state: &Entity<State>, match_id: i64, steamid: u64, review: &Answer, cx: &mut App) -> AnyElement {
    let mut rows = Vec::new();
    for focus in &review.focus {
        let rounds = match focus.rounds.as_slice() {
            [] => String::new(),
            [one] => format!(" · round {one}"),
            many => format!(" · rounds {}", many.iter().map(i32::to_string).collect::<Vec<_>>().join(", ")),
        };
        let area = ui::caption(format!("{}{rounds}", capitalize(&focus.area)), cx).max_w(px(180.)).text_right();
        rows.push(ai::focus(&focus.title, &focus.evidence, &focus.advice, area, cx));
    }
    rows.extend(review.strengths.iter().map(|s| ai::good_line(s, cx)));
    let rewatch: Vec<AnyElement> = review
        .rewatch
        .iter()
        .map(|r| {
            let moment = Moment { round: r.round, time: r.time.clone(), why: r.why.clone() };
            ai::rewatch(state, match_id, steamid, "", moment, cx)
        })
        .collect();
    let plan = review.plan.iter().enumerate().map(|(i, step)| {
        let number = ui::dim((i + 1).to_string(), cx).pl_4().font_semibold();
        h_flex().child(number).child(div().flex_1().min_w_0().child(ui::row(step.clone(), None, div(), cx))).into_any_element()
    });
    let plan: Vec<AnyElement> = plan.collect();
    v_flex()
        .gap_3()
        .child(ai::paragraph(&review.summary))
        .child(ui::boxed(rows, cx))
        .when(!rewatch.is_empty(), |d| d.child(ui::group("Rewatch in the demo", None, ui::boxed(rewatch, cx), cx)))
        .when(!plan.is_empty(), |d| d.child(ui::group("Next match", None, ui::boxed(plan, cx), cx)))
        .into_any_element()
}

fn capitalize(word: &str) -> String {
    let mut chars = word.chars();
    chars.next().map(|first| first.to_uppercase().chain(chars).collect()).unwrap_or_default()
}
