//! Trainer: drills for the habits the Hand page finds, played in a window of
//! their own with your sensitivity and crosshair, how your runs went and what
//! that comes to over time, and how the trainer is drawn.

use std::sync::Arc;

use cs2_analysis::crosshair::Crosshair;
use cs2_analysis::trends::Better;
use cs2_analysis::weapons::display_name;
use cs2_drills::{Drill, GUNS, Outcome, Setup};
use cs2_store::Training;
use cs2_view::data;
use cs2_view::format::{self, date, plural};
use cs2_view::progress::{Progress, ROLLING, progress};
use cs2_view::settings::{self, RESOLUTIONS, Resolution, resolution_name};
use gpui_kit::component::Disableable as _;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::select::{Select, SelectEvent};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::TabBar;

use crate::assets::Lucide;
use crate::chart::Trend;
use crate::prelude::*;
use crate::state::{Load, State, follow_last, load};
use crate::ui::{self, Choice, Choices, Picker};

/// How many runs show at first, and how many more with each press.
const RUNS: usize = 8;

#[derive(Clone, Copy, PartialEq)]
enum View {
    Drills,
    Settings,
}

pub struct TrainerPage {
    state: Entity<State>,
    data: Load<Arc<data::Trainer>>,
    view: View,
    gun: Picker<String>,
    /// Made anew when the resolution CS2 is played at is read.
    resolution: Option<(Picker<Resolution>, Subscription)>,
    /// The drill whose progress shows, else that of the newest run; and its charts.
    followed: Option<Drill>,
    charts: Vec<(Progress, Entity<Trend>)>,
    /// How many runs show.
    shown: usize,
    _load: Task<()>,
    _follow: [Subscription; 3],
}

impl TrainerPage {
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let picked = &state.read(cx).settings.trainer.gun;
        let picked = GUNS.iter().position(|gun| gun == picked).unwrap_or(0);
        let gun = ui::picker(GUNS.map(|gun| Choice::new(display_name(gun), gun.to_string())).to_vec(), picked, window, cx);
        let follow = [
            follow_last(&state, cx, Self::load),
            // The trainer opens or closes.
            cx.observe(&state, |_, _, cx| cx.notify()),
            cx.subscribe(&gun, |page, _, event: &SelectEvent<Choices<String>>, cx| {
                let SelectEvent::Confirm(Some(gun)) = event else { return };
                page.change(|trainer| trainer.gun = gun.clone(), cx);
                page.make_charts(cx);
            }),
        ];
        let mut page = TrainerPage {
            state,
            data: Load::Loading,
            view: View::Drills,
            gun,
            resolution: None,
            followed: None,
            charts: Vec::new(),
            shown: RUNS,
            _load: Task::ready(()),
            _follow: follow,
        };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let read = self.state.update(cx, |state, cx| {
            let last = state.settings.last;
            state.mine(cx, move |db, me| data::trainer(db, me, last))
        });
        self._load = load(cx, read, |page, read, cx| {
            (page.data, page.resolution) = (read, None);
            page.make_charts(cx);
        });
    }

    /// The drill whose progress shows.
    fn following(&self) -> Drill {
        let newest = match &self.data {
            Load::Ready(d) => d.runs.first().map(|run| run.outcome.drill),
            _ => None,
        };
        self.followed.or(newest).unwrap_or(Drill::Spray)
    }

    fn make_charts(&mut self, cx: &mut Context<Self>) {
        let Load::Ready(d) = &self.data else { return };
        let gun = &self.state.read(cx).settings.trainer.gun;
        let all = progress(&d.runs, self.following(), gun);
        let chart = |p: Progress| {
            let chart = cx.new(|_| Trend::of_runs(&p));
            (p, chart)
        };
        self.charts = all.into_iter().map(chart).collect();
    }

    /// How a drill goes from run to run.
    fn progress(&self, width: Pixels, cx: &mut Context<Self>) -> Div {
        let drill = self.following();
        let drills = TabBar::new("followed")
            .segmented()
            .small()
            .selected_index(Drill::ALL.iter().position(|d| *d == drill).unwrap_or(0))
            .children(Drill::ALL.map(Drill::title))
            .on_click(cx.listener(|page, i: &usize, _, cx| {
                page.followed = Some(Drill::ALL[*i]);
                page.make_charts(cx);
                cx.notify();
            }));
        let what = match drill {
            Drill::Spray => format!("{} with the {}", drill.title(), display_name(&self.state.read(cx).settings.trainer.gun)),
            _ => drill.title().to_string(),
        };
        // A number can be missing from a run, such as one without a flick.
        let runs = self.charts.iter().map(|(p, _)| p.runs.len()).max().unwrap_or(0);
        let about = match runs {
            0 | 1 => format!("{what}: {} so far. Your progress shows from the second one on.", plural(runs, "run", "runs")),
            _ => format!(
                "{what}, {}, oldest to newest. Lines are the average of {ROLLING} runs up to each one, dots are single runs, \
                 and the dashed line is your best.",
                plural(runs, "run", "runs"),
            ),
        };
        let cards = self.charts.iter().map(|(p, chart)| progress_card(p, chart, cx)).collect::<Vec<_>>();
        // Four in rows of three would leave one alone.
        let columns = match ui::fitting(width, px(300.), 3) {
            3 if cards.len() == 4 => 2,
            columns => columns,
        };
        v_flex()
            .gap_2()
            .child(h_flex().flex_wrap().items_end().gap_2().justify_between().child(ui::section_title("Your progress")).child(drills))
            .child(ui::dim(about, cx))
            .when(runs > 1, |d| d.child(ui::grid(columns, cards)))
    }

    fn change(&mut self, change: impl FnOnce(&mut settings::Trainer), cx: &mut Context<Self>) {
        self.state.update(cx, |state, _| state.remember(|settings| change(&mut settings.trainer)));
        cx.notify();
    }

    /// One drill: what it trains, how your last run went, and its start.
    fn drill(&self, d: &data::Trainer, drill: Drill, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let (settings, open) = (&state.settings.trainer, state.training);
        let gun = (drill == Drill::Spray).then(|| settings.gun.clone());
        let setup = Setup { drill, gun: settings.gun.clone(), graphics: settings.graphics(d.game), ..d.setup.clone() };
        let habit = d.habit.filter(|(trains, _)| *trains == drill);
        let start = Button::new(("start", drill as usize)).label("Start").icon(Lucide::Play).small().disabled(open);
        let start = if habit.is_some() { start.primary() } else { start };
        let start = start.on_click(cx.listener(move |page, _, _, cx| page.state.update(cx, |state, cx| state.train(setup.clone(), cx))));
        let last = d.runs.iter().find(|run| run.outcome.drill == drill && run.outcome.gun == gun);
        let numbers = match last {
            None => vec![ui::caption("No run yet", cx)],
            Some(run) => [ui::caption(format!("Last run, {}", date(run.at)), cx)]
                .into_iter()
                .chain(run.outcome.numbers().iter().map(|n| super::fact(n.title, ui::digits(n.text()), cx)))
                .collect(),
        };
        ui::card(cx)
            .when(habit.is_some(), |card| card.border_color(cx.theme().yellow))
            .child(div().font_semibold().child(drill.title()))
            .child(ui::dim(drill.task(), cx))
            .child(ui::caption(trains(drill), cx))
            .children(habit.map(|(_, habit)| div().text_xs().text_color(cx.theme().yellow).child(format!("Train this first: {habit}"))))
            .child(div().flex_1())
            .child(v_flex().gap_1().children(numbers))
            .child(
                h_flex()
                    .gap_2()
                    .child(start)
                    .when(gun.is_some(), |row| row.child(div().w(px(130.)).child(Select::new(&self.gun).small().accessibility_label("Gun")))),
            )
            .into_any_element()
    }

    fn drills(&self, d: &data::Trainer, width: Pixels, cx: &mut Context<Self>) -> Div {
        let cards = Drill::ALL.map(|drill| self.drill(d, drill, cx));
        let left = d.runs.len().saturating_sub(self.shown);
        let more = (left > 0).then(|| {
            ui::more("more-runs", format!("Show {} more", left.min(RUNS))).on_click(cx.listener(|page, _, _, cx| {
                page.shown += RUNS;
                cx.notify();
            }))
        });
        let runs: Vec<_> = match d.runs.len() {
            0 => vec![ui::nothing("A run shows here once you finish it.", cx)],
            _ => d.runs.iter().take(self.shown).map(|run| run_row(run, width, cx)).collect(),
        };
        v_flex()
            .gap_4()
            .child(played_with(d, cx))
            .child(ui::grid(ui::fitting(width, px(280.), 3), cards))
            .child(self.progress(width, cx))
            .child(v_flex().gap_2().child(ui::section_title("Your runs")).child(ui::boxed(runs, cx)).children(more.map(|more| h_flex().child(more))))
            .child(ui::caption(
                "The numbers are counted as on the Hand page. Runs aren't matches, so they don't count there: what matters is whether those numbers get better.",
                cx,
            ))
    }

    fn make_resolution_picker(&mut self, game: Option<[u32; 2]>, window: &mut Window, cx: &mut Context<Self>) {
        let as_game = match game {
            Some(size) => format!("As in CS2: {}", resolution_name(size)),
            None => "As in CS2 (not found)".to_string(),
        };
        let mut choices = vec![Choice::new(as_game, Resolution::Game), Choice::new("Your screen's", Resolution::Screen)];
        choices.extend(RESOLUTIONS.map(|size| Choice::new(resolution_name(size), Resolution::Fixed(size))));
        let set = self.state.read(cx).settings.trainer.resolution;
        let picked = choices.iter().position(|choice| choice.value == set).unwrap_or(0);
        let picker = ui::picker(choices, picked, window, cx);
        let pick = cx.subscribe(&picker, |page, _, event: &SelectEvent<Choices<Resolution>>, cx| {
            let SelectEvent::Confirm(Some(resolution)) = event else { return };
            page.change(|trainer| trainer.resolution = *resolution, cx);
        });
        self.resolution = Some((picker, pick));
    }

    fn settings(&self, game: Option<[u32; 2]>, cx: &mut Context<Self>) -> Div {
        let trainer = self.state.read(cx).settings.trainer.clone();
        let resolution = self.resolution.as_ref().map(|(picker, _)| div().w(px(280.)).child(Select::new(picker).small().accessibility_label("Resolution")));
        let format = TabBar::new("format")
            .segmented()
            .small()
            .selected_index(usize::from(trainer.black_bars))
            .children(["Stretched", "Black bars"])
            .on_click(cx.listener(|page, i: &usize, _, cx| page.change(|trainer| trainer.black_bars = *i == 1, cx)));
        let switch = |id: &'static str, label: &'static str, on: bool, set: fn(&mut settings::Trainer, bool)| {
            Switch::new(id).checked(on).accessibility_label(label).on_click(cx.listener(move |page, on: &bool, _, cx| page.change(|trainer| set(trainer, *on), cx)))
        };
        let smooth = switch("smooth", "Smooth edges", trainer.smooth, |trainer, on| trainer.smooth = on);
        let vsync = switch("vsync", "V-Sync", trainer.vsync, |trainer, on| trainer.vsync = on);
        let size = match (trainer.resolution, game) {
            (Resolution::Game, None) => "CS2's wasn't found on this computer, so the trainer uses your screen's.",
            _ => "The trainer fills the whole screen at any of them.",
        };
        let rows = [
            ui::row("Resolution", Some(size.into()), div().children(resolution), cx),
            ui::row("Format", Some("How a resolution of another format than your screen's, such as 4:3, fills it.".into()), format, cx),
            ui::row("Smooth edges", Some("4× MSAA. Costs a little speed on a slow graphics card.".into()), smooth, cx),
            ui::row("V-Sync", Some("No torn pictures, but the view follows your mouse a little later.".into()), vsync, cx),
            ui::row(
                "Field of view",
                Some("Always as in CS2, so a flick is as long here as there: 90° across at 4:3, 106° at 16:9.".into()),
                ui::dim("As in CS2", cx),
                cx,
            ),
        ];
        ui::group("Graphics", Some("They count from the next start on.".into()), ui::boxed(rows, cx), cx)
    }
}

impl Render for TrainerPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let d = match self.data.ready(cx) {
            Ok(d) => d.clone(),
            Err(page) => return page,
        };
        if self.resolution.is_none() {
            self.make_resolution_picker(d.game, window, cx);
        }
        let width = ui::content_width(window, super::WIDTH);
        let views = TabBar::new("views")
            .segmented()
            .small()
            .selected_index(self.view as usize)
            .children(["Drills", "Settings"])
            .on_click(cx.listener(|page, i: &usize, _, cx| {
                page.view = [View::Drills, View::Settings][*i];
                cx.notify();
            }));
        let about = "Short drills for what the Hand page finds, in a window of their own with your own sensitivity and crosshair.";
        let content = v_flex().gap_4().child(super::heading("Trainer", about, views, cx));
        let content = match self.view {
            View::Drills => content.child(self.drills(&d, width, cx)),
            View::Settings => content.child(self.settings(d.game, cx)),
        };
        ui::page("trainer", super::WIDTH, content)
    }
}

/// Which of the Hand page's numbers a drill is for.
fn trains(drill: Drill) -> &'static str {
    match drill {
        Drill::Spray => "Trains spray jumps, and climb or sink, per bullet.",
        Drill::Fixes => "Trains the distance from the head at your shots.",
        Drill::Flicks => "Trains flicks that end low, and the distance from the head.",
    }
}

/// The sensitivity and crosshair the drills are played with.
fn played_with(d: &data::Trainer, cx: &App) -> Div {
    let crosshair = d.setup.crosshair.as_deref().and_then(Crosshair::decode);
    let about = match (d.known, &crosshair) {
        (true, Some(_)) => "Both are from your newest matches.",
        (true, None) => "Your sensitivity is from your newest match. No crosshair was found, so the trainer draws a plain green one.",
        (false, Some(_)) => "Your crosshair is from your newest match. No sensitivity was found yet, so the trainer turns as at 1. Sync a match first to train with yours.",
        (false, None) => "No match shows your sensitivity or crosshair yet, so the trainer turns as at 1 with a plain green cross. Sync a match first to train with yours.",
    };
    let words = v_flex()
        .flex_1()
        .min_w_0()
        .child(ui::caption("Sensitivity", cx))
        .child(ui::digits(if d.known { format::sensitivity(d.setup.sensitivity) } else { "–".into() }).text_2xl().font_bold())
        .child(ui::caption(about, cx));
    ui::card(cx).child(h_flex().gap_4().child(words).children(
        crosshair.map(|crosshair| div().flex_none().w(px(180.)).child(super::crosshair::preview(Some(crosshair), px(80.), 1.5, cx))),
    ))
}

/// One number's chart, under what it is now and was at first.
fn progress_card(p: &Progress, chart: &Entity<Trend>, cx: &App) -> AnyElement {
    let now = p.now();
    let change = match p.at_first() {
        Some(first) if first.text() == now.text() => ("As in your first 5 runs".to_string(), cx.theme().muted_foreground),
        Some(first) if now.beats(&first) => (format!("Better: {} in your first 5 runs", first.text()), cx.theme().green),
        Some(first) => (format!("Worse: {} in your first 5 runs", first.text()), cx.theme().yellow),
        None => {
            let better = if p.better == Better::Higher { "Higher is better" } else { "Lower is better" };
            (better.to_string(), cx.theme().muted_foreground)
        }
    };
    ui::card(cx)
        .child(ui::caption(p.title, cx))
        .child(
            h_flex()
                .gap_2()
                .items_baseline()
                .child(ui::digits(now.text()).text_xl().font_bold())
                .child(ui::caption(format!("best {}", p.best.text()), cx)),
        )
        .child(div().text_xs().text_color(change.1).child(change.0))
        .child(chart.clone())
        .into_any_element()
}

fn run_row(run: &Training, width: Pixels, cx: &App) -> AnyElement {
    let numbers = run.outcome.numbers();
    let last = numbers.len();
    // The last ones go first where there is little room.
    let numbers = numbers.iter().enumerate().map(|(i, n)| ui::Number::new(short(n.title), n.text(), last - 1 - i)).collect();
    let about = format!("{} · sensitivity {}", date(run.at), format::sensitivity(run.outcome.sensitivity));
    ui::number_row(run_title(&run.outcome), about, numbers, width, cx)
}

fn run_title(outcome: &Outcome) -> String {
    match &outcome.gun {
        Some(gun) => format!("{}, {}", outcome.drill.title(), display_name(gun)),
        None => outcome.drill.title().into(),
    }
}

/// A number's name in a narrow column.
fn short(title: &'static str) -> &'static str {
    match title {
        "Spray jumps per bullet" => "Jumps",
        "Climb or sink per bullet" => "Climb",
        "Distance from the head" => "Distance",
        "Flicks that end low" => "End low",
        "Shots that hit" => "Hits",
        "Bullets in the circle" => "In circle",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn every_number_fits_its_column() {
        for drill in Drill::ALL {
            let outcome = Outcome { shots: 1, firsts: 1, flicks: 1, ..Outcome::new(drill, None, 1.0) };
            assert!(outcome.numbers().iter().all(|n| short(n.title).len() <= 10), "{drill:?}");
        }
    }

    #[test]
    fn a_run_names_its_gun() {
        assert_eq!(run_title(&Outcome::new(Drill::Spray, Some("m4a1_silencer".into()), 1.0)), "Spray control, M4A1-S");
        assert_eq!(run_title(&Outcome::new(Drill::Flicks, None, 1.0)), "Head-height flicks");
    }
}
