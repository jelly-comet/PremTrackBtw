//! Hand: what your mouse and keys did in your last matches, read from the
//! demos' input data. The habit to train, every number next to players 5,000
//! Premier points higher, and the moments behind each, which open in the
//! replay.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use cs2_analysis::hand::coach::{self, NUMBERS, Number, Standing, Verdict};
use cs2_analysis::trends::Unit;
use cs2_cli::cs2::LEAD_IN_SECONDS;
use cs2_coach::Rewatch;
use cs2_drills::Drill;
use cs2_view::data::{self, HandMoment};
use cs2_view::format::{date, fmt_to, map_name, plural};
use gpui_kit::component::button::{Button, ButtonVariants as _};

use super::lesson;
use crate::assets::Lucide;
use crate::prelude::*;
use crate::state::{Event, Load, State, Watch, follow_last, load};
use crate::{ai, ui};

/// How many moments show at first, and how many more with each press.
const MOMENTS: usize = 8;
/// Up to this width there is less next to each other.
const NARROW: Pixels = px(720.);

pub struct HandPage {
    state: Entity<State>,
    data: Load<Arc<data::Hand>>,
    /// The number whose lesson and moments show; else the habit's.
    picked: Option<&'static str>,
    /// How many of them.
    shown: usize,
    /// How often a number's lesson was started: each starts it anew.
    plays: usize,
    scroll: ScrollHandle,
    /// How high the open lesson is.
    lesson_height: Rc<Cell<Pixels>>,
    _load: Task<()>,
    _reload: Subscription,
}

impl HandPage {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow_last(&state, cx, Self::load);
        let mut page = HandPage {
            state,
            data: Load::Loading,
            picked: None,
            shown: MOMENTS,
            plays: 0,
            scroll: ScrollHandle::new(),
            lesson_height: Rc::default(),
            _load: Task::ready(()),
            _reload: reload,
        };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let hand = self.state.update(cx, |state, cx| {
            let last = state.settings.last;
            state.mine(cx, move |db, me| data::hand(db, me, last))
        });
        self._load = load(cx, hand, |page, read, _| page.data = read);
    }

    /// Every number next to those higher up. A click shows what it means, and
    /// its moments below.
    fn numbers(&self, d: &data::Hand, picked: usize, width: Pixels, cx: &mut Context<Self>) -> Div {
        let rows = NUMBERS.iter().enumerate().map(|(i, n)| {
            let row = number_row(n, n.standing(&d.stats, d.rating), i == picked, width, cx);
            let row = ui::clickable(("number", i), row, cx).when(i != picked, |d| d.tooltip(ui::tooltip("Show what it means, and its moments below")));
            let row = row.on_click(cx.listener(move |page, _, _, cx| {
                (page.picked, page.shown) = (Some(n.key), MOMENTS);
                page.plays += 1;
                if i > picked {
                    // The lesson above it closes: the row stays where it was clicked.
                    let at = page.scroll.offset();
                    page.scroll.set_offset(point(at.x, (at.y + page.lesson_height.get()).min(px(0.))));
                }
                cx.notify();
            }));
            v_flex().child(ui::keyboard(row, cx)).when(i == picked, |d| d.children(self.lesson(n, width, cx))).into_any_element()
        });
        ui::boxed(rows.collect::<Vec<_>>(), cx)
    }

    /// What `number` means, under its row.
    fn lesson(&self, number: &Number, width: Pixels, cx: &mut Context<Self>) -> Option<Div> {
        let again = Button::new("play-again").ghost().xsmall().icon(Lucide::RefreshCw).label("Play again").on_click(cx.listener(|page, _, _, cx| {
            page.plays += 1;
            cx.notify();
        }));
        let lesson = lesson::view(number.key, self.plays, width >= NARROW, again, cx)?;
        let height = self.lesson_height.clone();
        let measure = canvas(move |area, _, _| height.set(area.size.height), |_, _, _, _| ()).absolute().top_0().left_0().size_full();
        Some(div().relative().child(measure).px_4().pt_2().pb_4().border_l_2().border_color(cx.theme().blue).child(lesson))
    }

    /// The moments that show `number`'s habit, newest first.
    fn moments(&self, number: &Number, moments: &[HandMoment], cx: &mut Context<Self>) -> Div {
        let about = match moments.len() {
            0 => "None in these matches.".to_string(),
            n => format!("{}, newest match first. Each opens in the replay, {LEAD_IN_SECONDS:.0} seconds before it.", plural(n, "moment", "moments")),
        };
        let me = self.state.read(cx).player;
        let rows: Vec<AnyElement> = me.iter().flat_map(|me| moments.iter().take(self.shown).enumerate().map(|(i, m)| self.moment(i, *me, m, cx))).collect();
        let left = moments.len().saturating_sub(self.shown);
        let more = (left > 0).then(|| {
            ui::more("more-moments", format!("Show {} more", left.min(MOMENTS))).on_click(cx.listener(|page, _, _, cx| {
                page.shown += MOMENTS;
                cx.notify();
            }))
        });
        v_flex()
            .gap_3()
            .child(v_flex().gap_1().child(ui::section_title(format!("Moments: {}", moments_of(number)))).child(ui::dim(about, cx)))
            .when(!rows.is_empty(), |d| d.child(ui::boxed(rows, cx)))
            .children(more.map(|more| h_flex().child(more)))
    }

    fn moment(&self, i: usize, steamid: u64, m: &HandMoment, cx: &App) -> AnyElement {
        let place = format!("{}, {} · round {} at {}", map_name(&m.map), date(m.played_at), m.round, m.clock);
        let moment = Rewatch { round: m.round, time: replay_time(m.seconds), why: format!("At {}: {}.", m.clock, lower_first(&m.what)) };
        ai::watch(&self.state, i, m.what.clone(), place, Watch { match_id: m.match_id, steamid, moment: Some(moment) }, cx)
    }
}

impl Render for HandPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let d = match self.data.ready(cx) {
            Ok(d) => d.clone(),
            Err(page) => return page,
        };
        let width = ui::content_width(window, super::SKILL_WIDTH);
        let about = "What your mouse and keys did, read from the input data in your demos, next to players with a higher Premier rating.";
        let content = v_flex()
            .gap_4()
            .child(super::heading("Hand", about, super::last_picker(&self.state, cx), cx))
            .children(super::missing(d.missing, "your hand", cx))
            .children(notes(&d, cx));
        if d.stats.commands == 0 {
            let (title, about) = if d.no_input > 0 {
                ("No input data", "These matches' demos don't say what your mouse and keys did, so there is nothing to coach here.")
            } else {
                ("Nothing read yet", "Your hand shows here once a match is analyzed with it.")
            };
            return ui::page("hand", super::SKILL_WIDTH, content.child(ui::boxed([ui::info(Lucide::Hand, title, about, cx)], cx)));
        }
        let habit = coach::habit(&d.stats, d.rating);
        let found = |key: &str| NUMBERS.iter().position(|n| n.key == key);
        let nearest = coach::nearest(&d.stats, d.rating);
        let picked = self.picked.or(habit.or(nearest).map(|(n, _)| n.key)).and_then(found).unwrap_or(0);
        let players = d.rating.and_then(higher_players);
        let against = match (d.rating, &players) {
            (Some(rating), Some(players)) => format!(
                "You are at {}. The orange line is what {players} do; the pale range is how far your number can be off by luck.",
                thousands(rating)
            ),
            (Some(rating), None) => format!("You are at {}, higher than the players there are numbers from.", thousands(rating)),
            (None, _) => "You have no Premier rating this season yet, so there is nobody to compare you with.".to_string(),
        };
        let content = content
            .child(habit_card(habit, nearest, d.rating, players.as_deref(), &self.state, cx))
            .child(v_flex().gap_1().child(ui::section_title(players.map_or("Your numbers".into(), |p| format!("Next to {p}")))).child(ui::dim(format!("{against} Pick a number to see what it means and its moments."), cx)))
            .child(self.numbers(&d, picked, width, cx))
            .child(self.moments(&NUMBERS[picked], &d.moments[picked], cx))
            .child(ui::caption(
                "What players higher up do comes from 109 other Premier matches. Each number here differs with rating in 57 more that were kept sealed until it was final.",
                cx,
            ));
        ui::page_at("hand", super::SKILL_WIDTH, &self.scroll, content)
    }
}

/// Matches that don't count, or only in part, and why.
fn notes(d: &data::Hand, cx: &App) -> Vec<Div> {
    let mut notes = Vec::new();
    if d.no_input > 0 && d.stats.commands > 0 {
        notes.push(ui::caption(format!("{}: no input data in the demo, so not counted here.", super::matches(d.no_input)), cx));
    }
    if d.not_by_mouse > 0 {
        let count = super::matches(d.not_by_mouse);
        notes.push(ui::caption(format!("{count} without flicks and sprays: something else than the mouse turned your view, a turn key or a controller for example."), cx));
    }
    notes
}

/// The habit to train, or that none stands out, with what comes nearest to one.
fn habit_card(habit: Option<(&'static Number, Standing)>, nearest: Option<(&'static Number, Standing)>, rating: Option<i32>, players: Option<&str>, state: &Entity<State>, cx: &App) -> Div {
    let headline = |text: &'static str| div().text_xl().font_bold().child(text);
    let higher_up = players.unwrap_or("players higher up");
    let compared = |n: &Number, s: Standing| {
        let higher = s.higher.map(|h| value(n.unit, h)).unwrap_or_default();
        let over = plural(s.events as usize, n.over.0, n.over.1);
        format!("{}: {} for you, over {over}. For {higher_up}: {higher}.", n.title, value(n.unit, s.value))
    };
    let advice = |n: &Number| {
        h_flex().items_start().gap_1().text_sm().child(div().flex_none().font_semibold().child("Try:")).child(div().flex_1().min_w_0().child(n.advice))
    };
    if let Some((n, s)) = habit {
        return ui::card(cx)
            .border_color(cx.theme().yellow)
            .child(ui::caption("Train this first", cx))
            .child(headline(n.habit))
            .child(ui::dim(compared(n, s), cx))
            .child(advice(n))
            .children(Drill::of_number(n.key).map(|drill| {
                let state = state.clone();
                let train = Button::new("train").small().icon(Lucide::Dumbbell).label(format!("Train it: {}", drill.title()));
                h_flex().child(train.on_click(move |_, _, cx| state.update(cx, |_, cx| cx.emit(Event::ShowTab("trainer")))))
            }));
    }
    if players.is_none() {
        let (title, about) = match rating {
            None => ("No rating to compare with", "Once you have a Premier rating, this names the habit to train."),
            Some(_) => ("Nobody higher to compare with", "The habit to train comes from players rated higher than you, and there are none in the data."),
        };
        return ui::card(cx).child(headline(title)).child(ui::dim(about, cx));
    }
    let card = ui::card(cx)
        .child(headline("No habit stands out"))
        .child(ui::dim(format!("Nothing here is worse than for {higher_up} by more than luck could explain."), cx));
    match nearest {
        Some((n, s)) => card.child(ui::dim(format!("The nearest to one, which may be luck. {}", compared(n, s)), cx)).child(advice(n)),
        None => card,
    }
}

fn number_row(n: &Number, s: Option<Standing>, picked: bool, width: Pixels, cx: &App) -> Div {
    let words = v_flex().flex_1().min_w_0().child(div().text_sm().font_medium().child(n.title)).child(ui::caption(n.about, cx));
    let narrow = width < NARROW;
    let end = v_flex().flex_none().w(px(170.));
    let end = match s {
        None => end.child(ui::caption(format!("No {} in these matches", n.over.1), cx)),
        Some(s) => {
            let against = s.higher.map(|h| ui::caption(format!("against {}", value(n.unit, h)), cx));
            end.child(
                h_flex().items_baseline().gap_2().child(div().font_semibold().font_features(ui::tnum()).child(value(n.unit, s.value))).children(against),
            )
            .child(h_flex().gap_1().child(verdict(s.verdict, cx)).child(ui::caption(format!("· {}", plural(s.events as usize, n.over.0, n.over.1)), cx)))
        }
    };
    let bar = s.map(|s| bar(n, s, cx));
    h_flex()
        .px_4()
        .py_3()
        .gap_4()
        .border_l_2()
        .border_color(if picked { cx.theme().blue } else { transparent_black() })
        .child(words)
        .when(!narrow, |d| d.child(div().flex_none().w(relative(0.3)).children(bar)))
        .child(end)
}

fn verdict(v: Verdict, cx: &App) -> Div {
    let (text, color) = match v {
        Verdict::Worse => ("Clearly worse", cx.theme().yellow),
        Verdict::Better => ("Clearly better", cx.theme().green),
        Verdict::TooLow => ("Pulled too far", cx.theme().yellow),
        Verdict::WithinLuck => ("Within luck", cx.theme().muted_foreground),
        Verdict::TooFew => ("Too few to say", cx.theme().muted_foreground),
        Verdict::Unrated => ("", cx.theme().muted_foreground),
    };
    div().text_xs().text_color(color).child(text)
}

/// Where the number is, how far luck can move it, and where players higher up are.
fn bar(n: &Number, s: Standing, cx: &App) -> Div {
    let share = |v: f64| ((v - n.least) / (n.most - n.least)).clamp(0.0, 1.0);
    let at = |v: f64| relative(share(v) as f32);
    let sure = share(s.value + s.luck) - share(s.value - s.luck);
    let line = |color: Hsla| div().absolute().top(px(9.)).h(px(6.)).rounded_full().bg(color);
    div()
        .relative()
        .h(px(24.))
        .w_full()
        .child(line(cx.theme().border).left_0().right_0())
        .child(line(cx.theme().muted_foreground.opacity(0.45)).left(at(s.value - s.luck)).w(relative(sure as f32)))
        .children(s.higher.map(|h| div().absolute().top(px(2.)).left(at(h)).ml(px(-1.5)).w(px(3.)).h(px(20.)).bg(rgb(0xf08c3c))))
        .child(div().absolute().top(px(6.)).left(at(s.value)).ml(px(-6.)).size(px(12.)).rounded_full().bg(cx.theme().foreground))
}

fn value(unit: Unit, v: f64) -> String {
    let (v, decimals) = match unit {
        Unit::Percent => (100.0 * v, 0),
        Unit::Millis => (v, 0),
        _ => (v, 2),
    };
    fmt_to(unit, Some(v), decimals)
}

/// Whom a player at `rating` is held against, in words: `None` if there is nobody higher.
fn higher_players(rating: i32) -> Option<String> {
    let higher = coach::against(rating)?;
    Some(if higher - rating == coach::HIGHER { "players 5,000 points higher".into() } else { format!("players at {}", thousands(higher)) })
}

fn thousands(n: i32) -> String {
    if n < 1000 { n.to_string() } else { format!("{},{:03}", n / 1000, n % 1000) }
}

/// Where the replay starts for a moment, as it reads times.
pub(super) fn replay_time(seconds: f32) -> String {
    let start = (seconds - LEAD_IN_SECONDS).max(0.0);
    format!("{}:{:04.1}", (start / 60.0) as i32, start % 60.0)
}

fn moments_of(n: &Number) -> String {
    lower_first(n.title)
}

fn lower_first(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn a_moment_opens_a_little_before_it() {
        let read = |seconds| cs2_cli::deaths::parse_clock(&replay_time(seconds)).expect("a time the replay reads");
        assert!((read(75.3) - 73.3).abs() < 0.06);
        assert_eq!(read(1.0), 0.0, "not before the round");
    }

    #[test]
    fn says_whom_it_really_compares_with() {
        assert_eq!(higher_players(16_000).as_deref(), Some("players 5,000 points higher"));
        assert_eq!(higher_players(26_000).as_deref(), Some("players at 29,000"));
        assert_eq!(higher_players(31_000), None);
    }

    #[test]
    fn numbers_read_as_players_write_them() {
        assert_eq!((thousands(950), thousands(16_057)), ("950".into(), "16,057".into()));
        assert_eq!((value(Unit::Percent, 0.326), value(Unit::Degrees, -0.024)), ("33%".into(), "-0.02°".into()));
    }
}
