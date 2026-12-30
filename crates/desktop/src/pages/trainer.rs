//! Trainer: drills for the habits the Hand page finds, played in a window of
//! their own with your sensitivity and crosshair, how your runs went and what
//! that comes to over time, and how the trainer is drawn.

use std::sync::Arc;

use cs2_analysis::crosshair::Crosshair;
use cs2_analysis::trends::Better;
use cs2_analysis::weapons::display_name;
use cs2_cli::skills::Report;
use cs2_drills::finder::{self, Found, Verdict};
use cs2_drills::{Drill, GUNS, Outcome, Playlist, Setup, Volume};
use cs2_store::Training;
use cs2_view::advice::{Advice, advice};
use cs2_view::data;
use cs2_view::format::{self, date, plural};
use cs2_view::progress::{Progress, ROLLING, progress};
use cs2_view::settings::{self, RESOLUTIONS, Resolution, resolution_name};
use gpui_kit::component::{Disableable as _, Selectable as _};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::input::{InputEvent, InputState, NumberInput};
use gpui_kit::component::select::{Select, SelectEvent};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::tab::TabBar;

use crate::assets::Lucide;
use crate::chart::Trend;
use crate::prelude::*;
use crate::state::{Load, State, follow_last, load};
use crate::ui::{self, Choice, Choices, Picker};

use super::gear;

/// How many runs show at first, and how many more with each press.
const RUNS: usize = 8;

/// As far as the game lets it go.
const SENSITIVITY: gear::Field = gear::field("Custom sensitivity", "", (0.01, 8.0, 0.05), 3);

#[derive(Clone, Copy, PartialEq)]
enum View {
    Drills,
    Settings,
}

pub struct TrainerPage {
    state: Entity<State>,
    data: Load<Arc<data::Trainer>>,
    /// The drills for what you are weak in, most important first.
    advice: Vec<Advice>,
    view: View,
    gun: Picker<String>,
    /// Made anew when the resolution CS2 is played at is read.
    resolution: Option<(Picker<Resolution>, Subscription)>,
    /// To type a sensitivity of one's own. Made anew when it changes elsewhere.
    sensitivity: Option<(Entity<InputState>, Subscription)>,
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
            advice: Vec::new(),
            view: View::Drills,
            gun,
            resolution: None,
            sensitivity: None,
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
        let (read, skills) = self.state.update(cx, |state, cx| {
            let last = state.settings.last;
            (state.mine(cx, move |db, me| data::trainer(db, me, last)), state.skills(last, cx))
        });
        // The drills are there without the skills too.
        let read = async move { Ok((read.await?, skills.await.ok())) };
        self._load = load(cx, read, |page, read, cx| {
            let advised = |d: &data::Trainer, skills: Option<&Report>| advice(&d.habits, skills.map_or(&[], |s| &s.families));
            page.advice = if let Load::Ready((d, skills)) = &read { advised(d, skills.as_deref()) } else { Vec::new() };
            (page.data, page.resolution) = (read.map(|(d, _)| d), None);
            page.make_charts(cx);
        });
    }

    /// The drill whose progress shows.
    fn following(&self) -> Drill {
        let newest = match &self.data {
            Load::Ready(d) => d.runs.iter().map(|run| run.outcome.drill).find(|drill| Drill::ALL.contains(drill)),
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
        let drills = Drill::ALL.map(|d| {
            Button::new(("followed", d as usize)).label(d.title()).small().ghost().selected(d == drill).on_click(cx.listener(move |page, _, _, cx| {
                page.followed = Some(d);
                page.make_charts(cx);
                cx.notify();
            }))
        });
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
        let columns = columns(width, px(300.), cards.len());
        v_flex()
            .gap_2()
            .child(ui::section_title("Your progress"))
            .child(h_flex().flex_wrap().gap_1().children(drills))
            .child(ui::dim(about, cx))
            .when(runs > 1, |d| d.child(ui::grid(columns, cards)))
    }

    fn change(&mut self, change: impl FnOnce(&mut settings::Trainer), cx: &mut Context<Self>) {
        self.state.update(cx, |state, _| state.remember(|settings| change(&mut settings.trainer)));
        cx.notify();
    }

    /// What to start a drill with, but for the gun.
    fn setup(&self, d: &data::Trainer, drill: Drill, cx: &App) -> Setup {
        let settings = &self.state.read(cx).settings.trainer;
        let sensitivity = settings.sensitivity.unwrap_or(d.setup.sensitivity);
        Setup { drill, gun: settings.gun.clone(), graphics: settings.graphics(d.game), volume: settings.volume, sensitivity, ..d.setup.clone() }
    }

    /// The button that opens the trainer.
    fn start(&self, d: &data::Trainer, drill: Drill, cx: &mut Context<Self>) -> Button {
        self.opens(("start", drill as usize), self.setup(d, drill, cx), cx)
    }

    fn opens(&self, id: impl Into<ElementId>, setup: Setup, cx: &mut Context<Self>) -> Button {
        let start = Button::new(id).label("Start").icon(Lucide::Play).small().disabled(self.state.read(cx).training);
        start.on_click(cx.listener(move |page, _, _, cx| page.state.update(cx, |state, cx| state.train(setup.clone(), cx))))
    }

    /// The drills for what you are weak in.
    fn recommended(&self, d: &data::Trainer, cx: &mut Context<Self>) -> Option<Div> {
        let row = |(i, a): (usize, &Advice)| {
            let start = self.opens(("advised", i), self.setup(d, a.drill, cx), cx);
            ui::row(a.drill.title(), Some(a.why.join(" · ").into()), if i == 0 { start.primary() } else { start }, cx)
        };
        let rows: Vec<_> = self.advice.iter().enumerate().map(row).collect();
        let about = format!("For what your last {} show, the most important first.", super::matches(self.state.read(cx).settings.last));
        (!rows.is_empty()).then(|| ui::group("Recommended for you", Some(about.into()), ui::boxed(rows, cx), cx))
    }

    /// Drills one after the other.
    fn playlist(&self, d: &data::Trainer, list: Playlist, cx: &mut Context<Self>) -> AnyElement {
        let advised: Vec<Drill> = self.advice.iter().map(|a| a.drill).collect();
        let drills = list.drills(&advised);
        let about = match list {
            Playlist::WarmUp => "Before you play: from calm to quick, one of each.",
            Playlist::Training if advised.is_empty() => "Every drill, most of them twice.",
            Playlist::Training => "Every drill, and more of those recommended for you.",
        };
        let setup = Setup { playlist: drills.clone(), ..self.setup(d, drills[0], cx) };
        ui::card(cx)
            .child(div().font_semibold().child(format!("{}, about {} minutes", list.title(), drills.len())))
            .child(ui::dim(about, cx))
            .child(ui::caption(in_words(&drills), cx))
            .child(div().flex_1())
            .child(h_flex().child(self.opens(("playlist", list as usize), setup, cx)))
            .into_any_element()
    }

    /// What the finder is, and what it found.
    fn finder(&self, d: &data::Trainer, cx: &mut Context<Self>) -> Div {
        let used = self.setup(d, Drill::Finder, cx).sensitivity;
        let found = finder::find(d.runs.iter().map(|run| (run.outcome.sensitivity, run.outcome.rounds.as_slice())));
        let best = found.as_ref().and_then(|found| match found.verdict {
            Verdict::Try { best, .. } => Some((best * 100.0).round() / 100.0),
            _ => None,
        });
        let train = best.filter(|best| (best - used).abs() > 1e-6).map(|best| {
            Button::new("train-with").label(format!("Train with {}", finder::short(best))).small().on_click(cx.listener(move |page, _, _, cx| {
                page.sensitivity = None;
                page.change(|trainer| trainer.sensitivity = Some(best), cx);
            }))
        });
        let about = format!(
            "Heads near and far in {} short rounds, at five sensitivities from {} to {}. You aren't told which one a round has. It takes 6 minutes.",
            finder::ROUNDS,
            finder::short(used * finder::LEAST.exp2()),
            finder::short(used * finder::MOST.exp2()),
        );
        ui::card(cx)
            .child(div().font_semibold().child(Drill::Finder.title()))
            .child(ui::dim(about, cx))
            .children(found.map(|found| found_box(&found, cx)))
            .child(h_flex().gap_2().child(self.start(d, Drill::Finder, cx)).children(train))
    }

    /// One drill: what it trains, how your last run went, and its start.
    fn drill(&self, d: &data::Trainer, drill: Drill, cx: &mut Context<Self>) -> AnyElement {
        let state = self.state.read(cx);
        let gun = (drill == Drill::Spray).then(|| state.settings.trainer.gun.clone());
        let start = self.start(d, drill, cx);
        let last = d.runs.iter().find(|run| run.outcome.drill == drill && run.outcome.gun == gun);
        let numbers = match last {
            None => vec![ui::caption("No run yet", cx)],
            Some(run) => [ui::caption(format!("Last run, {}", date(run.at)), cx)]
                .into_iter()
                .chain(run.outcome.numbers().iter().map(|n| super::fact(n.title, ui::digits(n.text()), cx)))
                .collect(),
        };
        ui::card(cx)
            .child(div().font_semibold().child(drill.title()))
            .child(ui::dim(drill.task(), cx))
            .child(ui::caption(trains(drill), cx))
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
        let playlists = Playlist::ALL.map(|list| self.playlist(d, list, cx));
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
            .child(played_with(d, self.state.read(cx).settings.trainer.sensitivity, cx))
            .children(self.recommended(d, cx))
            .child(v_flex().gap_2().child(ui::section_title("Playlists")).child(ui::grid(ui::fitting(width, px(280.), 2), playlists)))
            .child(v_flex().gap_2().child(ui::section_title("Drills")).child(ui::grid(columns(width, px(280.), cards.len()), cards)))
            .child(self.finder(d, cx))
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

    fn make_sensitivity_input(&mut self, d: &data::Trainer, window: &mut Window, cx: &mut Context<Self>) {
        let value = self.state.read(cx).settings.trainer.sensitivity.unwrap_or(d.setup.sensitivity);
        let value = SENSITIVITY.read(&value.to_string()).unwrap_or(1.0);
        let input = cx.new(|cx| gear::number_input(&SENSITIVITY, value, window, cx));
        let typed = cx.subscribe_in(&input, window, |page, input, event: &InputEvent, window, cx| {
            if matches!(event, InputEvent::Change) {
                input.update(cx, |input, cx| gear::point_for_comma(input, window, cx));
                // Until a number is there, the last one stays.
                if let Some(typed) = SENSITIVITY.read(&input.read(cx).value()) {
                    page.change(|trainer| trainer.sensitivity = trainer.sensitivity.and(Some(typed)), cx);
                }
            }
        });
        self.sensitivity = Some((input, typed));
    }

    /// Which sensitivity to train with.
    fn mouse(&self, d: &data::Trainer, cx: &mut Context<Self>) -> Div {
        let own = self.state.read(cx).settings.trainer.sensitivity;
        let newest = if d.known { format!("Newest match: {}", format::sensitivity(d.setup.sensitivity)) } else { "Newest match".into() };
        let which = TabBar::new("sensitivity").segmented().small().selected_index(usize::from(own.is_some())).children([newest, "Custom".to_string()]);
        let which = which.on_click(cx.listener(|page, i: &usize, _, cx| {
            let typed = page.sensitivity.as_ref().and_then(|(input, _)| SENSITIVITY.read(&input.read(cx).value()));
            page.change(|trainer| trainer.sensitivity = typed.filter(|_| *i == 1), cx);
        }));
        let input = self.sensitivity.as_ref().filter(|_| own.is_some());
        let input = input.map(|(input, _)| div().w(px(130.)).child(NumberInput::new(input).small().accessibility_label(SENSITIVITY.title)));
        let about = match (own, d.known) {
            (Some(_), _) => "Used by all drills until you go back to your newest match's.",
            (None, true) => "Changes by itself when you change it in CS2 and play a match.",
            (None, false) => "No match shows yours yet, so the trainer turns as at 1.",
        };
        let row = ui::row("Sensitivity", Some(about.into()), h_flex().gap_2().children(input).child(which), cx);
        ui::group("Mouse", None, ui::boxed([row], cx), cx)
    }

    fn sound(&self, cx: &mut Context<Self>) -> Div {
        let volume = self.state.read(cx).settings.trainer.volume;
        let volumes = TabBar::new("volume")
            .segmented()
            .small()
            .selected_index(Volume::ALL.iter().position(|v| *v == volume).unwrap_or(0))
            .children(Volume::ALL.map(Volume::title))
            .on_click(cx.listener(|page, i: &usize, _, cx| page.change(|trainer| trainer.volume = Volume::ALL[*i], cx)));
        let about = "A soft tick for each bullet that hits, and a small chime for the last one at a head.";
        ui::group("Sound", None, ui::boxed([ui::row("Hits", Some(about.into()), volumes, cx)], cx), cx)
    }

    fn graphics(&self, game: Option<[u32; 2]>, cx: &mut Context<Self>) -> Div {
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
                Some("Always CS2's 90, which is the width at 4:3. 16:9 is as high and shows more to the sides, 106° across, in CS2 as here.".into()),
                ui::dim("90, as in CS2", cx),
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
        if self.sensitivity.is_none() {
            self.make_sensitivity_input(&d, window, cx);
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
            View::Settings => content.child(self.mouse(&d, cx)).child(self.sound(cx)).child(self.graphics(d.game, cx)),
        };
        ui::page("trainer", super::WIDTH, content)
    }
}

/// How many cards go side by side: four in rows of three would leave one alone.
fn columns(width: Pixels, least: Pixels, cards: usize) -> usize {
    match ui::fitting(width, least, 3) {
        3 if cards == 4 => 2,
        columns => columns,
    }
}

/// Which of the Hand page's numbers a drill is for.
fn trains(drill: Drill) -> &'static str {
    match drill {
        Drill::Spray => "Trains spray jumps, and climb or sink, per bullet.",
        Drill::Fixes => "Trains the distance from the head at your shots.",
        Drill::Flicks => "Trains flicks that end low, and the distance from the head.",
        Drill::Strafes => "Trains shots fired too fast, the wait after a stop, and a late opposite key.",
        Drill::Angles => "Trains your reaction, with the crosshair already waiting at head height.",
        Drill::Moving => "Trains the timing of your shots at someone who dodges.",
        Drill::Many => "Trains going from one head to the next without a stop in between.",
        Drill::Track => "Trains a steady hand, for sprays and for players who run.",
        Drill::Finder => "",
    }
}

/// "Tracking, Many heads, Small fixes ×2"
fn in_words(drills: &[Drill]) -> String {
    let group = |same: &[Drill]| match same.len() {
        1 => same[0].title().to_string(),
        times => format!("{} ×{times}", same[0].title()),
    };
    drills.chunk_by(|a, b| a == b).map(group).collect::<Vec<_>>().join(", ")
}

/// The sensitivity and crosshair the drills are played with.
fn played_with(d: &data::Trainer, own: Option<f64>, cx: &App) -> Div {
    let crosshair = d.setup.crosshair.as_deref().and_then(Crosshair::decode);
    let about = match (d.known, &crosshair) {
        _ if own.is_some() => "The sensitivity is the one you set under Settings, the crosshair that of your newest match.",
        (true, Some(_)) => "Both are from your newest matches.",
        (true, None) => "Your sensitivity is from your newest match. No crosshair was found, so the trainer draws a plain green one.",
        (false, Some(_)) => "Your crosshair is from your newest match. No sensitivity was found yet, so the trainer turns as at 1. Sync a match first to train with yours.",
        (false, None) => "No match shows your sensitivity or crosshair yet, so the trainer turns as at 1 with a plain green cross. Sync a match first to train with yours.",
    };
    let words = v_flex()
        .flex_1()
        .min_w_0()
        .child(ui::caption("Sensitivity", cx))
        .child(ui::digits(own.or(d.known.then_some(d.setup.sensitivity)).map_or("–".into(), format::sensitivity)).text_2xl().font_bold())
        .child(ui::caption(about, cx));
    ui::card(cx).child(h_flex().gap_4().child(words).children(
        crosshair.map(|crosshair| div().flex_none().w(px(180.)).child(super::crosshair::preview(Some(crosshair), px(80.), 1.5, cx))),
    ))
}

/// The sensitivities tried, the fastest one marked, and what they come to.
fn found_box(found: &Found, cx: &App) -> Div {
    let fastest = found.tried.iter().map(|t| t.1).fold(f64::INFINITY, f64::min);
    let tried = found.tried.iter().map(|&(sensitivity, seconds)| {
        let color = if seconds == fastest { cx.theme().green } else { cx.theme().foreground };
        let own = if (sensitivity / found.own - 1.0).abs() < 1e-3 { " (yours)" } else { "" };
        v_flex()
            .child(ui::caption(format!("{}{own}", finder::short(sensitivity)), cx))
            .child(ui::digits(format!("{seconds:.2} s")).font_semibold().text_color(color))
    });
    v_flex()
        .gap_2()
        .child(ui::caption("Time per head, by sensitivity", cx))
        .child(h_flex().flex_wrap().gap_6().children(tried))
        .child(div().text_sm().child(found.text()))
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
        "Fired before slowing down" => "Too fast",
        "Fired right after stopping" => "On stop",
        "Wait from stop to shot" => "Wait",
        "Opposite key came late" => "Late key",
        "Bullets in the circle" => "In circle",
        "Time to the hit" => "Hit after",
        "Time on the head" => "On head",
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
            let keys = cs2_analysis::hand::keys::Sums { shots: 1, waits: 1, counters: 1, ..Default::default() };
            let outcome = Outcome { shots: 1, cleared: 1, peeks: 1, aimed: 1.0, firsts: 1, flicks: 1, keys, ..Outcome::new(drill, None, 1.0) };
            assert!(outcome.numbers().iter().all(|n| short(n.title).len() <= 10), "{drill:?}");
        }
    }

    #[test]
    fn a_playlist_counts_what_repeats() {
        assert_eq!(in_words(&[Drill::Track, Drill::Fixes, Drill::Fixes, Drill::Spray]), "Tracking, Small fixes ×2, Spray control");
    }

    #[test]
    fn a_run_names_its_gun() {
        assert_eq!(run_title(&Outcome::new(Drill::Spray, Some("m4a1_silencer".into()), 1.0)), "Spray control, M4A1-S");
        assert_eq!(run_title(&Outcome::new(Drill::Flicks, None, 1.0)), "Head-height flicks");
    }
}
