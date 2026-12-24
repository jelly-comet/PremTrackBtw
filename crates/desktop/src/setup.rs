//! The setup of a new database: connects Steam, runs the first sync, and
//! says what the AI features and the pages are for. It opens by itself while
//! no match is saved and it wasn't finished, and from the empty pages'
//! "Set Up" button.
//!
//! The Steam settings and the models are the preferences' own.

use cs2_view::data::is_empty;
use cs2_view::sync::SyncState;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::spinner::Spinner;
use gpui_kit::component::{Disableable as _, IconName};

use crate::ai::{warning_line, with_icon};
use crate::assets::Lucide;
use crate::pages::COACHING_WIDTH;
use crate::preferences::models::Models;
use crate::preferences::steam::Steam;
use crate::prelude::*;
use crate::state::{Event, State};
use crate::ui;

/// The pages, in order.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Step {
    Welcome,
    Login,
    History,
    Sync,
    Ai,
    Tour,
}

const STEPS: [(Step, &str); 6] = [
    (Step::Welcome, "Welcome to PremTrackBtw"),
    (Step::Login, "Log In to Steam"),
    (Step::History, "Your Match History"),
    (Step::Sync, "The First Sync"),
    (Step::Ai, "The AI Coach"),
    (Step::Tour, "Where Things Are"),
];

/// The setup is over.
pub struct Finished;

pub struct Setup {
    state: Entity<State>,
    step: Step,
    /// Why the Steam settings can't be read, if so.
    steam: std::result::Result<Entity<Steam>, SharedString>,
    models: Entity<Models>,
    _follow: Vec<Subscription>,
}

impl EventEmitter<Finished> for Setup {}

/// Open the setup if this database needs it: `new_db` says there was none
/// when the app started.
pub fn offer(state: &Entity<State>, new_db: bool, cx: &mut App) {
    state.update(cx, |state, cx| {
        if new_db {
            state.settings.setup_done = false;
        }
        if state.settings.setup_done {
            return;
        }
        let db = state.db.clone();
        let empty = cx.background_spawn(async move { is_empty(&db) });
        cx.spawn(async move |state, cx| {
            let empty = empty.await;
            let _ = state.update(cx, |state, cx| match empty {
                Ok(true) => cx.emit(Event::SetUp),
                Ok(false) => state.remember(|settings| settings.setup_done = true),
                // The page behind says what is wrong with the database.
                Err(_) => {}
            });
        })
        .detach();
    });
}

impl Setup {
    /// At its start: what was filled in before is still there.
    pub fn new(state: Entity<State>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let steam = Steam::open(&state, window, cx).map_err(|e| SharedString::from(format!("{e:#}")));
        let mut follow = vec![cx.observe(&state, |_, _, cx| cx.notify())];
        if let Ok(steam) = &steam {
            follow.push(cx.observe(steam, |_, _, cx| cx.notify()));
            steam.update(cx, |steam, cx| steam.suggest_account(window, cx));
        }
        state.update(cx, |state, _| state.setup_open = true);
        cx.on_release(|setup, cx| setup.state.update(cx, |state, _| state.setup_open = false)).detach();
        let models = cx.new(|cx| Models::new(state.clone(), false, cx));
        Setup { state, step: Step::Welcome, steam, models, _follow: follow }
    }

    fn go(&mut self, step: Step, cx: &mut Context<Self>) {
        self.step = step;
        cx.notify();
    }

    /// Ask Steam about the match history settings, and go on if it accepts
    /// them; else the page says why.
    fn check_history(&mut self, cx: &mut Context<Self>) {
        let Ok(steam) = &self.steam else { return };
        let checked = steam.update(cx, |steam, cx| steam.check(cx));
        cx.spawn(async move |setup, cx| {
            if !checked.await {
                return;
            }
            let _ = setup.update(cx, |setup, cx| {
                // An earlier sync may have been for another account, or found
                // nothing with other settings: it can be started again, and
                // one still running is followed by one with these.
                setup.state.update(cx, |state, cx| state.sync_settings_changed(cx));
                // Unless the page was left meanwhile.
                if setup.step == Step::History {
                    setup.go(Step::Sync, cx);
                }
            });
        })
        .detach();
    }

    fn finish(&mut self, cx: &mut Context<Self>) {
        self.state.update(cx, |state, _| state.remember(|settings| settings.setup_done = true));
        cx.emit(Finished);
    }

    /// Where the first sync is.
    fn sync_row(&self, cx: &App) -> Div {
        let sync = self.state.read(cx).sync.state();
        let row = ui::row(sync.title(), None, div(), cx);
        let row = match &sync {
            SyncState::Running(_) => h_flex().pl_4().child(Spinner::new().small()).child(div().flex_1().child(row)).into_any_element(),
            SyncState::NotStarted => with_icon(Lucide::RefreshCw, cx.theme().muted_foreground, row),
            SyncState::Done(_) => with_icon(IconName::Check, cx.theme().green, row),
            SyncState::Failed(_) => with_icon(IconName::TriangleAlert, cx.theme().yellow, row),
        };
        // It may be several lines.
        let details = sync.details().lines().map(|line| ui::caption(line.to_string(), cx)).collect::<Vec<_>>();
        ui::boxed([v_flex().child(row).child(v_flex().px_4().pb_3().children(details)).into_any_element()], cx)
    }

    fn content(&self, cx: &mut Context<Self>) -> Div {
        let steam = match (&self.steam, self.step) {
            (Err(why), Step::Login | Step::History) => {
                let row = ui::row("The Steam settings can't be read", Some(why.clone()), div(), cx);
                return v_flex().child(ui::boxed([with_icon(IconName::TriangleAlert, cx.theme().yellow, row)], cx));
            }
            (steam, _) => steam.as_ref().ok().cloned(),
        };
        let info = |icon: Lucide, title, about, cx: &App| ui::info(icon, title, about, cx);
        match self.step {
            Step::Welcome => v_flex()
                .gap_4()
                .items_center()
                .child(img("app/logo.svg").size(px(96.)))
                .child(ui::dim("Your CS2 Premier matches, from your own demos: how you aim, move and trade, and what to work on next.", cx).text_center())
                .child(div().w_full().child(ui::boxed(
                    [
                        info(
                            Lucide::ShieldCheck,
                            "Connect Steam",
                            "With your Steam login, a Web API key and two codes from Steam's match history page. You do this once.",
                            cx,
                        ),
                        info(Lucide::RefreshCw, "Fetch your matches", "The app downloads their demos from Valve and analyzes them here.", cx),
                        info(Lucide::Cpu, "Choose an AI coach", "Optional: a model that runs on your graphics card.", cx),
                    ],
                    cx,
                ))),
            Step::Login => {
                let login = steam.map(|steam| steam.update(cx, |steam, cx| steam.login_group("Your Steam login", cx)));
                let know = [
                    info(
                        Lucide::UserRound,
                        "Use the account you play on",
                        "Type the name you log in to Steam with, not your profile name. The SteamID64 works too for an account Steam \
                         remembers on this computer.",
                        cx,
                    ),
                    info(
                        Lucide::ShieldCheck,
                        "Your settings stay on this computer",
                        "The key, the codes and the login are saved in files only you can read, and are sent to Steam only.",
                        cx,
                    ),
                ];
                v_flex().gap_6().children(login).child(ui::group("Good to know", None, ui::boxed(know, cx), cx))
            }
            Step::History => {
                let Some(steam) = steam else { return v_flex() };
                let steam = steam.read(cx);
                let key = "Lets the app ask Steam which matches you played. The button in the row opens Steam's page for it; if that asks \
                           for a domain name, any will do, such as localhost.";
                let codes = "Both are on Steam's match history page, which the buttons open: create the authentication code there, and copy \
                             the share code of a recent match (it starts with CSGO-).";
                let other = "The app shows the matches of the account you logged in with, so you can leave this empty. If you enter another \
                             one, the codes above must be that account's.";
                v_flex()
                    .gap_6()
                    .children(steam.rejected().map(|why| ui::boxed([warning_line(&why, cx)], cx)))
                    .child(ui::group("Steam Web API key", Some(key.into()), ui::boxed([steam.api_key_row(cx)], cx), cx))
                    .child(ui::group("Match history codes", Some(codes.into()), ui::boxed(steam.code_rows(cx), cx), cx))
                    .child(ui::group("Another account", Some(other.into()), ui::boxed([steam.steam_id_row(cx)], cx), cx))
            }
            Step::Sync => {
                let about = "Downloads the demos of your recent matches and the map data, then analyzes them. Valve deletes demos after \
                             about a month, so older matches can't be fetched.";
                let know = [
                    ui::info(
                        IconName::TriangleAlert,
                        "Close CS2 before a sync",
                        "The app logs your account in to CS2 for a few seconds, which could drop you from a match.",
                        cx,
                    ),
                    info(
                        Lucide::Calendar,
                        "The first one takes a while",
                        "Go on with the setup meanwhile. A demo takes 100 to 300 MB; you can delete analyzed ones under Preferences → Steam.",
                        cx,
                    ),
                    info(
                        Lucide::List,
                        "Only Premier matches are shown",
                        "Competitive and Wingman matches are saved, but left out of your stats. FACEIT matches can't be fetched.",
                        cx,
                    ),
                ];
                v_flex()
                    .gap_6()
                    .child(ui::group("Fetch your matches", Some(about.into()), self.sync_row(cx), cx))
                    .child(ui::group("Good to know", None, ui::boxed(know, cx), cx))
            }
            Step::Ai => {
                let about = "Your stats need no AI. With a model, the app also puts them into words. The app counts the facts; the model picks \
                             what matters and explains it. It writes only when you ask it to.";
                let what = [
                    info(Lucide::List, "Match review", "On a match's page: what to work on, with the rounds it showed in, and rounds to rewatch.", cx),
                    info(Lucide::Play, "Explain a round", "In a match's replay: what decided the round, and what you could have done.", cx),
                    info(
                        Lucide::ScrollText,
                        "Report",
                        "What repeats over your last matches. Track a priority as a goal, and the app checks whether it gets better.",
                        cx,
                    ),
                    info(Lucide::CircleQuestionMark, "Ask", "Answers questions about your matches, such as “Why do I lose my T sides?”", cx),
                    info(Lucide::MapPin, "Map briefing", "On the Maps page: a short plan for both sides, before you queue.", cx),
                    info(Lucide::UserRound, "Profile", "Tell it your role and your spots on each map: reviews and reports take them into account.", cx),
                ];
                let trust = info(
                    Lucide::Info,
                    "Check it against the rounds it names",
                    "A small model can misread its facts. Numbers in a review that aren't in the facts are flagged below it.",
                    cx,
                );
                v_flex()
                    .gap_6()
                    .child(ui::group("What it does", Some(about.into()), ui::boxed(what, cx), cx))
                    .child(ui::group("How far to trust it", None, ui::boxed([trust], cx), cx))
                    .child(self.models.clone())
            }
            Step::Tour => {
                let places = [
                    info(Lucide::House, "Overview", "Your last matches at a glance, and what to work on first.", cx),
                    info(Lucide::List, "Matches", "Every match, with its scoreboard, your deaths, replays and the AI review.", cx),
                    info(Lucide::Target, "Skills", "Impact, aim, utility and economy, next to the other players in your matches.", cx),
                    info(Lucide::ScrollText, "Coaching", "The AI report, your questions and your profile.", cx),
                    info(Lucide::RefreshCw, "Sync", "The button at the top, or Ctrl+S: fetches the matches you played since.", cx),
                    info(Lucide::Settings, "Preferences", "Everything you set up here, to change later.", cx),
                ];
                v_flex()
                    .gap_6()
                    .child(ui::group("Your matches", None, self.sync_row(cx), cx))
                    .child(ui::group("In the window", None, ui::boxed(places, cx), cx))
            }
        }
    }

    fn buttons(&self, cx: &mut Context<Self>) -> Div {
        let next = |label: &'static str, step: Step| {
            Button::new("next").primary().label(label).on_click(cx.listener(move |setup, _, _, cx| setup.go(step, cx)))
        };
        let bar = h_flex().justify_center().gap_3().p_4().border_t_1().border_color(cx.theme().border);
        let back = STEPS.iter().rev().find(|(step, _)| *step < self.step).map(|(step, _)| *step);
        let bar = bar.children(back.map(|step| {
            Button::new("before").ghost().label("Back").on_click(cx.listener(move |setup, _, _, cx| setup.go(step, cx)))
        }));
        let steam = self.steam.as_ref().ok().map(|steam| steam.read(cx));
        match self.step {
            Step::Welcome => bar.child(next("Set Up", Step::Login)),
            Step::Login => bar.child(next("Next", Step::History).disabled(!steam.is_some_and(|steam| steam.logged_in(cx)))),
            Step::History => {
                let asking = steam.is_some_and(Steam::checking);
                let check = Button::new("next")
                    .primary()
                    .label(if asking { "Asking Steam…" } else { "Check and Continue" })
                    .loading(asking)
                    .disabled(!steam.is_some_and(|steam| steam.ready_to_check(cx)))
                    .on_click(cx.listener(|setup, _, _, cx| setup.check_history(cx)));
                bar.child(check)
            }
            Step::Sync => {
                let sync = self.state.read(cx).sync.state();
                let later = Button::new("later").outline().label("Do It Later").on_click(cx.listener(|setup, _, _, cx| setup.go(Step::Ai, cx)));
                let start = Button::new("next").primary().label(sync.button()).on_click(cx.listener(|setup, _, _, cx| {
                    if setup.state.read(cx).sync.state().goes_on() {
                        setup.go(Step::Ai, cx);
                    } else {
                        setup.state.update(cx, |state, cx| state.sync(cx));
                    }
                }));
                bar.when(!sync.goes_on(), |bar| bar.child(later)).child(start)
            }
            Step::Ai => bar.child(next("Next", Step::Tour)),
            Step::Tour => bar.child(Button::new("next").primary().label("Done").on_click(cx.listener(|setup, _, _, cx| setup.finish(cx)))),
        }
    }
}

impl Render for Setup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let at = STEPS.iter().position(|(step, _)| *step == self.step).expect("one of them");
        let count = (at > 0).then(|| ui::caption(format!("Step {at} of {}", STEPS.len() - 1), cx));
        let head = v_flex().items_center().children(count).child(ui::title(STEPS[at].1));
        let content = v_flex().gap_6().child(head).child(self.content(cx));
        // Each step has its own scroll position.
        const PAGES: [&str; 6] = ["setup-0", "setup-1", "setup-2", "setup-3", "setup-4", "setup-5"];
        v_flex()
            .size_full()
            .child(div().flex_1().min_h_0().child(ui::page(PAGES[at], COACHING_WIDTH, content)))
            .child(self.buttons(cx))
    }
}
