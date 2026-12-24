//! A text a model on this computer writes and the app keeps: a match review,
//! the coach report, a map briefing, a round explained. A panel shows the
//! saved one, or offers to write one; nothing is written unasked, since it
//! takes the graphics card for a while.

use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use cs2_cli::habits;
use cs2_cli::review::{Engine, model_title};
use cs2_cli::texts::Written;
use cs2_view::data::{self, TextState};
use cs2_view::format::{date, map_name, plural};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Icon, IconName};

use crate::assets::Lucide;
use crate::prelude::*;
use crate::state::{Event, Failed, Load, Moment, Run, State, Watch, background, load};
use crate::ui;

type Show<T> = Rc<dyn Fn(&Written<T>, &mut App) -> AnyElement>;

/// One kind of text, and which one of it.
pub struct Text<T> {
    /// Tells it from every other text: another panel finds the one being
    /// written by this.
    pub key: String,
    /// "report", "briefing".
    pub what: &'static str,
    /// What the offer to write one says, and its button.
    pub offer: String,
    pub button: &'static str,
    /// The model to write with, as `prem-track-btw review --model` takes it;
    /// `None` for the default from the preferences.
    pub model: Option<String>,
    pub read: Arc<data::ReadText<T>>,
    /// How many matches it doesn't know of yet, given when the newest match
    /// it was written from was played; `None` for one that new matches
    /// don't change.
    pub since: Option<Arc<data::Since>>,
    pub write: Arc<data::WriteText<T>>,
    /// What it looks like.
    pub show: Show<T>,
}

pub struct Panel<T> {
    state: Entity<State>,
    text: Text<T>,
    saved: Load<Arc<TextState<T>>>,
    /// The text being written, and following it.
    run: Option<(Entity<Run>, Subscription)>,
    _load: Task<()>,
    _state: [Subscription; 2],
}

impl<T: Send + Sync + 'static> Panel<T> {
    /// With `write_if_none` it writes a text right away when none is saved,
    /// instead of offering to: for a button that asks for the text.
    pub fn new(state: Entity<State>, text: Text<T>, write_if_none: bool, cx: &mut Context<Self>) -> Self {
        let follow = [
            cx.subscribe(&state, |panel, _, event, cx| {
                if matches!(event, Event::Reloaded | Event::ModelsChanged) && panel.run.is_none() {
                    panel.load(false, cx);
                }
            }),
            // The clock of a moment was read.
            cx.observe(&state, |_, _, cx| cx.notify()),
        ];
        let mut panel = Panel { state, text, saved: Load::Loading, run: None, _load: Task::ready(()), _state: follow };
        match panel.state.read(cx).runs.get(&panel.text.key).cloned() {
            Some(run) => panel.follow(run, cx),
            None => panel.load(write_if_none, cx),
        }
        panel
    }

    fn load(&mut self, write_if_none: bool, cx: &mut Context<Self>) {
        let (db, model) = (self.state.read(cx).db.clone(), self.text.model.clone());
        let (read, since) = (self.text.read.clone(), self.text.since.clone());
        let read = background(cx, move || data::text_state(&db, model.as_deref(), &*read, since.as_deref()));
        self._load = load(cx, read, move |panel, read, cx| {
            panel.saved = read;
            if write_if_none && matches!(&panel.saved, Load::Ready(state) if matches!(**state, TextState::Ready(_))) {
                panel.write(cx);
            }
        });
    }

    fn follow(&mut self, run: Entity<Run>, cx: &mut Context<Self>) {
        let over = cx.observe(&run, |panel, run, cx| {
            match &run.read(cx).over {
                None => {}
                Some(Ok(())) => {
                    panel.run = None;
                    panel.saved = Load::Loading;
                    panel.load(false, cx);
                }
                Some(Err(Failed(why))) => {
                    panel.saved = Load::Failed(why.clone());
                    panel.run = None;
                }
            }
            cx.notify();
        });
        self.run = Some((run, over));
        cx.notify();
    }

    /// Have the model write one.
    fn write(&mut self, cx: &mut Context<Self>) {
        if self.run.is_some() {
            return;
        }
        let started = match data::review_engine(self.text.model.as_deref()) {
            Err(e) => Err(Failed::from(e)),
            Ok(engine) => {
                let (key, write) = (self.text.key.clone(), self.text.write.clone());
                self.state.update(cx, |state, cx| {
                    state.write_text(&key, cx, move |db, pieces| data::write_text(db, &engine, &*write, pieces).map(|_| ()))
                })
            }
        };
        match started {
            Ok(run) => self.follow(run, cx),
            Err(Failed(why)) => self.saved = Load::Failed(why),
        }
        cx.notify();
    }

    pub fn is_writing(&self) -> bool {
        self.run.is_some()
    }

    fn offer(&self, engine: &Engine, cx: &mut Context<Self>) -> AnyElement {
        let about = format!("{} writes it on the graphics card. Nothing leaves this computer.", engine.title());
        let button = Button::new("write").primary().small().label(self.text.button).on_click(cx.listener(|panel, _, _, cx| panel.write(cx)));
        ui::boxed([ui::row(self.text.offer.clone(), Some(about.into()), button, cx)], cx).into_any_element()
    }

    fn failed(&self, why: SharedString, cx: &mut Context<Self>) -> AnyElement {
        let again = Button::new("again").outline().small().label("Try again").on_click(cx.listener(|panel, _, _, cx| {
            panel.saved = Load::Loading;
            panel.load(false, cx);
            cx.notify();
        }));
        let row = ui::row(format!("Couldn't write the {}", self.text.what), Some(why), again, cx);
        ui::boxed([with_icon(IconName::TriangleAlert, cx.theme().red, row)], cx).into_any_element()
    }

    fn written(&self, written: &Written<T>, newer: usize, cx: &mut Context<Self>) -> AnyElement {
        let mut note = format!("Written by {} on {}.", model_title(&written.model), date(written.created_at));
        if newer > 0 {
            note.push_str(&format!(" You played {} since.", plural(newer, "match", "matches")));
        }
        if !written.unsupported.is_empty() {
            note.push_str(&format!(" It mentions numbers that aren't in your stats, so check them: {}.", written.unsupported.join(", ")));
        }
        let again = Button::new("rewrite")
            .ghost()
            .xsmall()
            .icon(Lucide::RefreshCw)
            .tooltip(format!("Write a new {}", self.text.what))
            .on_click(cx.listener(|panel, _, _, cx| panel.write(cx)));
        v_flex()
            .gap_3()
            .child((self.text.show)(written, cx))
            .child(h_flex().gap_2().child(ui::caption(note, cx).flex_1().min_w_0()).child(again))
            .into_any_element()
    }
}

impl<T: Send + Sync + 'static> Render for Panel<T> {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Some((run, _)) = &self.run {
            let pieces = run.read(cx).pieces.load(Ordering::Relaxed);
            return ui::boxed([progress(self.text.what, pieces, cx)], cx).into_any_element();
        }
        let state = match &self.saved {
            Load::Loading => return div().h(px(60.)).into_any_element(),
            Load::Failed(why) => return self.failed(why.clone(), cx),
            Load::Ready(state) => state.clone(),
        };
        match &*state {
            TextState::Saved(written, newer) => self.written(written, *newer, cx),
            TextState::Ready(engine) => self.offer(engine, cx),
            TextState::NoEngine(why) => {
                let title = format!("Nothing to write a {} with", self.text.what);
                ui::boxed([ui::row(title, Some(why.clone().into()), div(), cx)], cx).into_any_element()
            }
        }
    }
}

/// How far the model is with the `what`, from the pieces of it written.
fn progress(what: &str, pieces: usize, cx: &App) -> AnyElement {
    let (title, about) = match pieces {
        0 => ("Loading the model…".to_string(), None),
        // A piece is most of a word; round so the number doesn't flicker.
        n => (format!("Writing the {what}…"), Some(format!("About {} words so far", (n * 7 / 10).div_ceil(10) * 10).into())),
    };
    working(title, about, cx)
}

/// A row for something that takes a while.
pub fn working(title: impl Into<SharedString>, about: Option<SharedString>, cx: &App) -> AnyElement {
    h_flex()
        .pl_4()
        .child(Spinner::new().small())
        .child(div().flex_1().min_w_0().child(ui::row(title.into(), about, div(), cx)))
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

pub fn paragraph(text: &str) -> Div {
    div().text_sm().line_height(relative(1.6)).child(text.to_string())
}

/// A line of a list, after an icon.
pub fn line(text: &str, icon: impl Into<Icon>, color: Hsla, cx: &App) -> AnyElement {
    with_icon(icon, color, ui::row(text.to_string(), None, div(), cx))
}

pub fn good_line(text: &str, cx: &App) -> AnyElement {
    line(text, IconName::Check, cx.theme().green, cx)
}

pub fn warning_line(text: &str, cx: &App) -> AnyElement {
    line(text, IconName::TriangleAlert, cx.theme().yellow, cx)
}

/// Something to work on: what shows it, and what to do about it.
pub fn focus(title: &str, evidence: &str, advice: &str, end: impl IntoElement, cx: &App) -> AnyElement {
    let text = v_flex()
        .gap_1()
        .child(div().font_medium().child(title.to_string()))
        .child(ui::caption(evidence.to_string(), cx))
        .child(h_flex().items_start().gap_1().text_xs().child(div().flex_none().font_semibold().child("Try:")).child(div().flex_1().min_w_0().child(advice.to_string())));
    with_icon(IconName::TriangleAlert, cx.theme().yellow, ui::row(text, None, end, cx))
}

/// What each match is called in a row: "Mirage, 12 Dec 2026".
pub type MatchNames = Rc<HashMap<i64, String>>;

pub fn match_names(summary: &data::Summary) -> MatchNames {
    let name = |m: &cs2_store::PlayerMatch| format!("{}, {}", map_name(&m.map), date(m.played_at));
    Rc::new(summary.matches.iter().map(|r| (r.m.match_id, name(&r.m))).collect())
}

/// A row for a round the model points at, which opens it in the replay.
/// `place` is what goes before the round, for texts about several matches.
pub fn rewatch(state: &Entity<State>, match_id: i64, steamid: u64, place: &str, moment: Moment, cx: &mut App) -> AnyElement {
    let time = state.update(cx, |state, cx| state.clock(match_id, moment.round, &moment.time, cx));
    let round = if place.is_empty() { "Round" } else { "round" };
    let mut name = format!("{place}{round} {}", moment.round);
    if let Some(time) = time {
        name.push_str(&format!(" at {time}"));
    }
    let chevron = Icon::new(IconName::ChevronRight).small().text_color(cx.theme().muted_foreground);
    let row = with_icon(Lucide::Play, cx.theme().blue, ui::row(name, Some(moment.why.clone().into()), chevron, cx));
    let id = SharedString::from(format!("watch-{match_id}-{}-{}", moment.round, moment.time));
    let state = state.clone();
    div()
        .id(id)
        .cursor_pointer()
        .role(Role::Button)
        .hover(|d| d.bg(cx.theme().list_hover))
        .tooltip(ui::tooltip("Watch the round on the map"))
        .on_click(move |_, _, cx| {
            let watch = Watch { match_id, steamid, moment: Some(moment.clone()) };
            state.update(cx, |_, cx| cx.emit(Event::Watch(watch)));
        })
        .child(row)
        .into_any_element()
}

/// A [`rewatch`] row for a moment of one of several matches.
pub fn moment(state: &Entity<State>, steamid: u64, names: &MatchNames, m: &habits::Moment, cx: &mut App) -> AnyElement {
    let place = names.get(&m.match_id).map(|n| format!("{n} · ")).unwrap_or_default();
    let moment = Moment { round: m.round, time: m.time.clone(), why: m.why.clone() };
    rewatch(state, m.match_id, steamid, &place, moment, cx)
}
