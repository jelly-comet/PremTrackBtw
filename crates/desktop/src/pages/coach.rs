//! Coaching's Report and Ask pages: what to work on from your last matches
//! and the goals you track, and questions about your matches.

use std::path::Path;
use std::rc::Rc;
use std::sync::Arc;

use anyhow::Result;
use cs2_cli::ask::{Exchange, Reply, Stage};
use cs2_cli::coach::{self, Priority, Report as Answer};
use cs2_cli::goals::{self, Measure, Progress, Verdict};
use cs2_cli::habits;
use cs2_view::advice::drill_for_metric;
use cs2_view::data;
use futures::StreamExt as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{Disableable as _, IconName};

use crate::ai::{self, MatchNames, Panel, Text};
use super::skills::train_button;
use crate::assets::Lucide;
use crate::prelude::*;
use crate::state::{Failed, Load, State, background, follow, follow_last, load, toast};
use crate::ui;

/// More matches than this and the report is about how you used to play.
const MOST_MATCHES: usize = 30;

/// The report and the goals set from it, which change each other: a tracked
/// priority is a goal, and a goal's button in the report is off.
pub struct Report {
    state: Entity<State>,
    /// Whose report shows, over how many matches, and its panel.
    panel: Load<(u64, usize, Entity<Panel<Answer>>)>,
    /// What the matches in the report's examples are called now.
    names: MatchNames,
    goals: Load<Arc<Vec<Progress>>>,
    _load: [Task<()>; 2],
    _reload: Subscription,
}

impl Report {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow_last(&state, cx, Self::load);
        let mut page =
            Report { state, panel: Load::Loading, names: MatchNames::default(), goals: Load::Loading, _load: [Task::ready(()), Task::ready(())], _reload: reload };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.load_goals(cx);
        let last = self.state.read(cx).settings.last.clamp(coach::MIN_MATCHES, MOST_MATCHES);
        let summary = self.state.update(cx, |state, cx| state.summary(cx));
        self._load[0] = load(cx, summary, move |page, summary, cx| {
            if let Load::Ready(now) = &summary {
                page.names = ai::match_names(now);
            }
            let offer = page.offer(last);
            // The panel reads its text again by itself.
            if let (Load::Ready((of, over, panel)), Load::Ready(now)) = (&page.panel, &summary)
                && (*of, *over) == (now.steamid, last)
            {
                return panel.update(cx, |panel, cx| panel.set_offer(offer, cx));
            }
            page.panel = summary.map(|summary| {
                let (me, state) = (summary.steamid, page.state.clone());
                let text = page.text(me, last, offer, cx);
                (me, last, cx.new(|cx| Panel::new(state, text, false, cx)))
            });
        });
    }

    fn load_goals(&mut self, cx: &mut Context<Self>) {
        let goals = self.state.update(cx, |state, cx| state.mine(cx, data::goals));
        self._load[1] = load(cx, goals, |page, goals, cx| {
            page.goals = goals;
            // The report's "Track" buttons go by the goals.
            if let Load::Ready((_, _, panel)) = &page.panel {
                panel.update(cx, |_, cx| cx.notify());
            }
        });
    }

    fn offer(&self, last: usize) -> String {
        format!("Find out what to work on from your last {} matches", self.names.len().min(last))
    }

    fn text(&self, me: u64, last: usize, offer: String, cx: &mut Context<Self>) -> Text<Answer> {
        let (page, state) = (cx.weak_entity(), self.state.clone());
        Text {
            key: format!("report/{me}/{last}"),
            what: "report",
            offer,
            button: "Write Report",
            model: None,
            read: Arc::new(move |store, engine| coach::saved(store, me, last, engine)),
            since: Some(Arc::new(move |store, written| habits::matches_since(store, me, None, written))),
            write: Arc::new(move |store, engine, on_text| coach::write(store, me, last, engine, on_text)),
            show: Rc::new(move |written, cx| show_report(&page, &state, me, &written.answer, cx)),
        }
    }

    /// Change the goals in the database, then show them again.
    fn change(&mut self, change: impl FnOnce(&Path, u64) -> Result<()> + Send + 'static, cx: &mut Context<Self>) {
        self.state.update(cx, |state, cx| state.write(cx, change));
    }

    fn goal(&self, p: &Progress, cx: &mut Context<Self>) -> AnyElement {
        let dim = cx.theme().muted_foreground;
        let (text, color) = match p.verdict {
            Verdict::TooEarly => (format!("{} of {} matches", p.matches.min(goals::ENOUGH), goals::ENOUGH), dim),
            Verdict::Better => ("▲ Better".into(), cx.theme().green),
            Verdict::Same => ("About the same".into(), dim),
            Verdict::Worse => ("▼ Worse".into(), cx.theme().red),
        };
        let id = p.goal.id;
        let early = p.verdict == Verdict::TooEarly;
        let verdict = div()
            .id(("verdict", id as u64))
            .text_sm()
            .text_color(color)
            .child(text)
            .when(early, |d| d.tooltip(ui::tooltip("Matches played since you set it: fewer say little")));
        let done = Button::new(("done", id as u64))
            .ghost()
            .xsmall()
            .icon(IconName::Check)
            .tooltip("Done with this goal")
            .on_click(cx.listener(move |page, _, _, cx| page.change(move |db, me| data::close_goal(db, me, id), cx)));
        let about = format!("{}: {}", p.measure.label(), p.values());
        ui::row(p.goal.title.clone(), Some(about.into()), h_flex().gap_2().child(verdict).child(done), cx)
    }

    /// The button that makes `p` a goal, if it can be measured. A priority
    /// can be tracked once, and only a few at a time.
    fn track_button(&self, i: usize, p: &Priority, page: &WeakEntity<Self>) -> Option<Button> {
        Measure::parse(&p.measure)?;
        let Load::Ready(now) = &self.goals else { return None };
        let tracked = now.iter().any(|goal| goal.goal.measure == p.measure);
        let full = now.len() >= goals::MOST;
        let about = match tracked {
            true => "One of your goals above".to_string(),
            false if full => format!("You already have {} goals: finish one first", goals::MOST),
            false => "Make it a goal: your next matches are compared with those before".to_string(),
        };
        let (page, p) = (page.clone(), p.clone());
        let button = Button::new(("track", i)).outline().small().label(if tracked { "Tracked" } else { "Track" });
        Some(button.tooltip(about).disabled(tracked || full).on_click(move |_, _, cx| {
            let p = p.clone();
            let _ = page.update(cx, |page, cx| page.change(move |db, me| data::add_goal(db, me, &p), cx));
        }))
    }
}

impl Render for Report {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let panel = match self.panel.ready(cx) {
            Ok((_, _, panel)) => panel.clone(),
            Err(page) => return page,
        };
        let goals = match &self.goals {
            Load::Loading => Vec::new(),
            Load::Failed(why) => vec![ui::warning_line(&format!("Couldn't read your goals: {why}"), cx)],
            Load::Ready(goals) if goals.is_empty() => {
                let about = "Track one of the report's priorities, and your next matches show whether it gets better.";
                vec![ui::row("No goals yet", Some(about.into()), div(), cx)]
            }
            Load::Ready(goals) => goals.clone().iter().map(|p| self.goal(p, cx)).collect(),
        };
        let about = "What repeats across your matches, and what to do about it";
        let content = v_flex()
            .gap_6()
            .child(ui::title("Report"))
            .child(ui::group("Your goals", None, ui::boxed(goals, cx), cx))
            .child(ui::group("Coach report", Some(about.into()), panel, cx));
        ui::page("report", super::COACHING_WIDTH, content)
    }
}

fn show_report(page: &WeakEntity<Report>, state: &Entity<State>, me: u64, report: &Answer, cx: &mut App) -> AnyElement {
    let names = page.upgrade().map(|page| page.read(cx).names.clone()).unwrap_or_default();
    let mut content = v_flex().gap_3().child(ui::paragraph(&report.summary));
    if !report.follow_up.is_empty() {
        let lines = report.follow_up.iter().map(|text| ui::line(text, Lucide::MapPin, cx.theme().blue, cx));
        content = content.child(ui::section_title("On your goals")).child(ui::boxed(lines, cx));
    }
    content = content.child(ui::section_title("Work on"));
    for (i, p) in report.priorities.iter().enumerate() {
        let track = page.upgrade().and_then(|entity| entity.read(cx).track_button(i, p, page));
        let drill = match Measure::parse(&p.measure) {
            Some(Measure::Metric(metric)) => drill_for_metric(metric.key).map(|drill| (metric.key, drill)),
            _ => None,
        };
        let train = drill.map(|(key, drill)| train_button(key, drill, state));
        let mut rows = vec![ai::focus(&p.title, &p.evidence, &p.advice, h_flex().gap_2().children(train).children(track), cx)];
        rows.extend(p.examples.iter().enumerate().map(|(row, example)| ai::moment(state, row, me, &names, example, cx)));
        content = content.child(ui::boxed(rows, cx).id(("priority", i)));
    }
    if !report.strengths.is_empty() {
        let lines = report.strengths.iter().map(|text| ui::good_line(text, cx));
        content = content.child(ui::section_title("Keep doing")).child(ui::boxed(lines, cx));
    }
    if !report.plan.is_empty() {
        let lines = report.plan.iter().map(|text| ui::line(text, IconName::ChevronRight, cx.theme().muted_foreground, cx));
        content = content.child(ui::section_title("Next matches")).child(ui::boxed(lines, cx));
    }
    content.into_any_element()
}

const EXAMPLES: [&str; 4] = [
    "What loses me the most rounds?",
    "Why do I lose my T sides?",
    "Which map should I play less?",
    "What went wrong in my last match?",
];

/// Questions about your matches, and the answers since the app was opened.
/// Nothing of it is saved.
pub struct Ask {
    state: Entity<State>,
    names: Load<(u64, MatchNames)>,
    question: Entity<InputState>,
    /// Oldest first.
    done: Vec<(String, std::result::Result<Arc<Reply>, SharedString>)>,
    /// The question being answered, and how far it is.
    pending: Option<(String, Stage)>,
    _load: Task<()>,
    _answer: Task<()>,
    _events: [Subscription; 3],
}

impl Ask {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let question = cx.new(|cx| InputState::new(window, cx).placeholder("Ask about your matches"));
        let events = [
            follow(&state, cx, Self::load),
            // The clock of a moment was read.
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe_in(&question, window, |page, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    page.ask_typed(window, cx);
                }
            }),
        ];
        let mut page = Ask {
            state,
            names: Load::Loading,
            question,
            done: Vec::new(),
            pending: None,
            _load: Task::ready(()),
            _answer: Task::ready(()),
            _events: events,
        };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let summary = self.state.update(cx, |state, cx| state.summary(cx));
        self._load = load(cx, async move { summary.await.map(|s| (s.steamid, s)) }, |page, read, _| {
            let now = read.map(|(me, summary)| (me, ai::match_names(&summary)));
            // Another player's answers aren't this one's; a question still
            // being answered is dropped with them.
            if let (Load::Ready((before, _)), Load::Ready((me, _))) = (&page.names, &now)
                && before != me
            {
                (page.done, page.pending, page._answer) = (Vec::new(), None, Task::ready(()));
            }
            page.names = now;
        });
    }

    fn ask_typed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.question.read(cx).value().trim().to_string();
        if !question.is_empty() && self.ask(question, cx) {
            self.question.update(cx, |input, cx| input.set_value("", window, cx));
        }
    }

    /// Have the model answer. False when it can't be asked now.
    fn ask(&mut self, question: String, cx: &mut Context<Self>) -> bool {
        let ready = if self.pending.is_some() {
            Err(Failed("One question at a time: the last one is still being answered".into()))
        } else {
            data::engine_or_why(None).map_err(|why| Failed(why.into())).and_then(|e| Ok((e, self.state.read(cx).use_model()?)))
        };
        let (engine, in_use) = match ready {
            Ok(ready) => ready,
            Err(Failed(why)) => {
                toast(&self.state, why, cx);
                return false;
            }
        };
        let Load::Ready((me, _)) = self.names else { return false };
        let answered = self.done.iter().filter_map(|(q, r)| Some((q, r.as_ref().ok()?)));
        let before: Vec<Exchange> = answered.map(|(q, r)| Exchange { question: q.clone(), answer: r.answer.clone() }).collect();
        self.pending = Some((question.clone(), Stage::Choosing));
        let (at, mut stages) = futures::channel::mpsc::unbounded();
        let (db, asked) = (self.state.read(cx).db.clone(), question.clone());
        let reply = background(cx, move || {
            let _in_use = in_use;
            data::ask(&db, me, &engine, &asked, &before, |stage| {
                let _ = at.unbounded_send(stage);
            })
        });
        self._answer = cx.spawn(async move |page, cx| {
            // Ends when the model is done and lets go of the sender.
            while let Some(stage) = stages.next().await {
                let _ = page.update(cx, |page, cx| {
                    if let Some((_, at)) = &mut page.pending {
                        *at = stage;
                    }
                    cx.notify();
                });
            }
            let reply = reply.await.map_err(|e| e.0);
            let _ = page.update(cx, |page, cx| {
                page.pending = None;
                page.done.push((question, reply));
                cx.notify();
            });
        });
        cx.notify();
        true
    }

    fn answer(&self, i: usize, question: &str, reply: &std::result::Result<Arc<Reply>, SharedString>, cx: &mut Context<Self>) -> AnyElement {
        let content = v_flex().gap_2().child(div().font_semibold().child(question.to_string()));
        let reply = match reply {
            Ok(reply) => reply,
            Err(why) => return content.child(ui::boxed([ui::warning_line(&format!("Couldn't answer: {why}"), cx)], cx)).into_any_element(),
        };
        let Load::Ready((me, names)) = &self.names else { return div().into_any_element() };
        let rounds: Vec<AnyElement> = reply.rewatch.iter().enumerate().map(|(row, moment)| ai::moment(&self.state, row, *me, names, moment, cx)).collect();
        let mut note = match reply.looked_at.as_slice() {
            [] => "Answered without looking anything up.".to_string(),
            all => format!("Looked at {}.", all.join("; ")),
        };
        if !reply.unsupported.is_empty() {
            note.push_str(&format!(" It mentions numbers that weren't looked up, so check them: {}.", reply.unsupported.join(", ")));
        }
        content
            .child(ui::paragraph(&reply.answer))
            .when(!rounds.is_empty(), |d| d.child(ui::boxed(rounds, cx).id(("answer", i))))
            .child(ui::caption(note, cx))
            .into_any_element()
    }
}

impl Render for Ask {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if let Err(page) = self.names.ready(cx) {
            return page;
        }
        let about = "Ask about your matches, your habits or one round. The model on this computer looks up your stats, then answers. \
                     It can be wrong: the rounds it names open in the replay.";
        let send = Button::new("ask")
            .primary()
            .label("Ask")
            .disabled(self.pending.is_some())
            .on_click(cx.listener(|page, _, window, cx| page.ask_typed(window, cx)));
        let bar = h_flex().gap_2().child(div().flex_1().child(Input::new(&self.question).aria_label("Your question"))).child(send);
        let pending = self.pending.as_ref().map(|(question, stage)| ui::boxed([ui::working(question.clone(), Some(stage.text().into()), cx)], cx));
        let answers: Vec<AnyElement> = self.done.iter().enumerate().rev().map(|(i, (question, reply))| self.answer(i, question, reply, cx)).collect();
        let examples = (self.pending.is_none() && answers.is_empty()).then(|| {
            let rows = EXAMPLES.into_iter().enumerate().map(|(i, example)| {
                let row = ui::clickable(("example", i), ui::row(example, None, ui::chevron(cx), cx), cx).on_click(cx.listener(
                    move |page, _, _, cx| {
                        page.ask(example.into(), cx);
                    },
                ));
                ui::keyboard(row, cx)
            });
            ui::boxed(rows.collect::<Vec<_>>(), cx)
        });
        let content = v_flex()
            .gap_5()
            .child(v_flex().gap_1().child(ui::title("Ask")).child(ui::dim(about, cx)))
            .child(bar)
            .children(pending)
            .children(answers)
            .children(examples);
        ui::page("ask", super::COACHING_WIDTH, content)
    }
}
