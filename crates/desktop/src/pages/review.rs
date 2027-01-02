//! The "Review" group on the match page (see `prem-track-btw review`): one
//! player's match reviewed from its saved facts, at once and without a model,
//! or by a model on this computer, shown if one is saved and written on
//! request otherwise.

use std::rc::Rc;
use std::sync::Arc;

use cs2_cli::review::{self, Engine};
use cs2_coach::Review as Answer;
use cs2_view::data;
use gpui_kit::component::select::{Select, SelectEvent};

use crate::ai::{self, Panel, Text};
use crate::prelude::*;
use crate::state::{Event, Load, State, background, follow, load};
use crate::ui::{self, Choice, Choices, Picker};

pub struct Review {
    state: Entity<State>,
    match_id: i64,
    steamid: u64,
    /// The review without a model.
    told: Load<Arc<Answer>>,
    /// Whether the AI coach's shows instead.
    by_coach: bool,
    /// Picks the model; `None` when there is only one, or none.
    picker: Option<(Picker<String>, Subscription)>,
    panel: Entity<Panel<Answer>>,
    _models: Subscription,
    _load: Task<()>,
    _reload: Subscription,
}

impl Review {
    pub fn new(state: Entity<State>, match_id: i64, steamid: u64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let models = cx.subscribe_in(&state, window, |review, _, event, window, cx| {
            // Shown again with the models there are now, unless one is writing.
            if *event == Event::ModelsChanged && !review.panel.read(cx).is_writing() {
                let (picker, model) = pick_model(window, cx);
                review.picker = picker;
                review.show(model, cx);
            }
        });
        let (picker, model) = pick_model(window, cx);
        let panel = panel(&state, match_id, steamid, model, cx);
        let reload = follow(&state, cx, Self::tell);
        let mut review =
            Review { state, match_id, steamid, told: Load::Loading, by_coach: false, picker, panel, _models: models, _load: Task::ready(()), _reload: reload };
        review.tell(cx);
        review
    }

    fn tell(&mut self, cx: &mut Context<Self>) {
        let (db, match_id, steamid) = (self.state.read(cx).db.clone(), self.match_id, self.steamid);
        let read = background(cx, move || data::debrief(&db, match_id, steamid));
        self._load = load(cx, read, |review, told, _| review.told = told);
    }

    fn show(&mut self, model: Option<String>, cx: &mut Context<Self>) {
        self.panel = panel(&self.state, self.match_id, self.steamid, model, cx);
        cx.notify();
    }
}

/// The model picker, from the models installed and the default set now, and
/// the model to start with; `None` for the default.
fn pick_model(window: &mut Window, cx: &mut Context<Review>) -> (Option<(Picker<String>, Subscription)>, Option<String>) {
    let engines = Engine::choices();
    if engines.len() < 2 {
        return (None, None);
    }
    let default = data::review_engine(None).ok().and_then(|e| engines.iter().position(|c| *c == e));
    // Without a default among them, the picker shows the first one: that is
    // then the one used.
    let model = if default.is_none() { Some(engines[0].id()) } else { None };
    let choices: Choices<String> = engines.iter().map(|engine| Choice::new(engine.title(), engine.id())).collect();
    let picker = ui::picker(choices, default.unwrap_or(0), window, cx);
    let pick = cx.subscribe(&picker, |review, _, event: &SelectEvent<Choices<String>>, cx| {
        // Each model keeps its own review of a match.
        let SelectEvent::Confirm(Some(model)) = event else { return };
        review.show(Some(model.clone()), cx);
    });
    (Some((picker, pick)), model)
}

fn panel(state: &Entity<State>, match_id: i64, steamid: u64, model: Option<String>, cx: &mut App) -> Entity<Panel<Answer>> {
    let text = text(state, match_id, steamid, model);
    cx.new(|cx| Panel::new(state.clone(), text, false, cx))
}

impl Render for Review {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let writing = self.panel.read(cx).is_writing();
        let picker = self.picker.as_ref().filter(|_| self.by_coach).map(|(picker, _)| div().w(px(260.)).child(Select::new(picker).small().disabled(writing)));
        let shown = match &self.told {
            _ if self.by_coach => self.panel.clone().into_any_element(),
            Load::Loading => ui::boxed([ui::working("Reviewing the match…", None, cx)], cx).into_any_element(),
            Load::Failed(why) => ui::boxed([ui::warning("Couldn't review the match", why.clone(), cx)], cx).into_any_element(),
            Load::Ready(told) => show(&self.state, self.match_id, self.steamid, told, cx),
        };
        let by = ui::segments("reviewed-by", [("From the demo", false), ("AI coach", true)], self.by_coach, |review: &mut Self, coach, cx| {
            review.by_coach = coach;
            cx.notify();
        }, cx);
        v_flex()
            .gap_2()
            .child(h_flex().min_h(px(28.)).justify_between().child(h_flex().gap_3().child(div().font_semibold().child("Review")).child(by)).children(picker))
            .child(shown)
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
        let area = ui::caption(format!("{}{rounds}", super::capitalize(&focus.area)), cx).max_w(px(180.)).text_right();
        rows.push(ai::focus(&focus.title, &focus.evidence, &focus.advice, area, cx));
    }
    rows.extend(review.strengths.iter().map(|s| ui::good_line(s, cx)));
    let rewatch = review.rewatch.iter().enumerate();
    let rewatch: Vec<AnyElement> = rewatch.map(|(i, moment)| ai::rewatch(state, i, match_id, steamid, "", moment.clone(), cx)).collect();
    let plan = review.plan.iter().enumerate().map(|(i, step)| {
        let number = ui::dim((i + 1).to_string(), cx).pl_4().font_semibold();
        h_flex().child(number).child(div().flex_1().min_w_0().child(ui::row(step.clone(), None, div(), cx))).into_any_element()
    });
    let plan: Vec<AnyElement> = plan.collect();
    v_flex()
        .gap_3()
        .child(ui::paragraph(&review.summary))
        .child(ui::boxed(rows, cx))
        .when(!rewatch.is_empty(), |d| d.child(ui::group("Rewatch in the demo", None, ui::boxed(rewatch, cx), cx)))
        .when(!plan.is_empty(), |d| d.child(ui::group("Next match", None, ui::boxed(plan, cx), cx)))
        .into_any_element()
}
