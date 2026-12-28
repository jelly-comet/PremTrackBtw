//! On your match's page: the smokes that missed, and the ones that would have
//! hidden you from who shot you (see [`cs2_cli::smokes`]).

use std::sync::Arc;

use cs2_cli::smokes::Smokes;
use cs2_coach::Rewatch;
use cs2_view::data;
use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use crate::assets::Lucide;
use crate::prelude::*;
use crate::state::{Event, Load, State, Watch, background, load, toast};
use crate::ui;

pub struct MatchSmokes {
    state: Entity<State>,
    match_id: i64,
    steamid: u64,
    /// The demo is still there to watch.
    has_demo: bool,
    data: Load<Arc<Smokes>>,
    _load: Task<()>,
}

/// One tip, whatever it is about.
struct Tip {
    text: String,
    about: String,
    round: i32,
    /// Seconds into the round.
    seconds: f32,
    practice: Option<String>,
}

impl MatchSmokes {
    pub fn new(state: Entity<State>, match_id: i64, steamid: u64, has_demo: bool, cx: &mut Context<Self>) -> Self {
        let db = state.read(cx).db.clone();
        let read = background(cx, move || data::smokes(&db, steamid, match_id));
        let _load = load(cx, read, |page: &mut Self, read, _| page.data = read);
        Self { state, match_id, steamid, has_demo, data: Load::Loading, _load }
    }

    fn tip(&self, i: usize, tip: Tip, cx: &App) -> AnyElement {
        let copy = tip.practice.map(|command| {
            let state = self.state.clone();
            Button::new(("practice", i))
                .ghost()
                .xsmall()
                .icon(IconName::Copy)
                .tooltip("Copy the commands that put you there with this aim, for CS2's console in a practice match with cheats on")
                .on_click(move |_, _, cx| {
                    cx.stop_propagation();
                    cx.write_to_clipboard(ClipboardItem::new_string(command.clone()));
                    toast(&state, "Copied: paste it into CS2's console (~) in a practice match with cheats on", cx);
                })
        });
        let end = h_flex().gap_2().children(copy).when(self.has_demo, |d| d.child(ui::chevron(cx)));
        let why = format!("{}.", tip.text.trim_end_matches('.'));
        let row = ui::with_icon(Lucide::Cloud, cx.theme().blue, ui::row(tip.text, Some(tip.about.into()), end, cx));
        if !self.has_demo {
            return row;
        }
        let moment = Rewatch { round: tip.round, time: super::hand::replay_time(tip.seconds), why };
        let (state, watch) = (self.state.clone(), Watch { match_id: self.match_id, steamid: self.steamid, moment: Some(moment) });
        let row = ui::clickable(("smoke", i), row, cx)
            .tooltip(ui::tooltip("Watch the round on the map"))
            .on_click(move |_, _, cx| state.update(cx, |_, cx| cx.emit(Event::Watch(watch.clone()))));
        ui::keyboard(row, cx)
    }
}

impl Render for MatchSmokes {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let rows = match &self.data {
            Load::Loading => vec![ui::working("Trying out throws on the map", None, cx)],
            Load::Failed(e) => vec![ui::warning("Smoke tips can't be worked out", e.to_string(), cx)],
            Load::Ready(s) => {
                if let Some(why) = s.why_not {
                    return ui::caption(why, cx);
                }
                let missed = s.missed.iter().map(|m| Tip {
                    text: m.text(),
                    about: m.about(),
                    round: m.round,
                    seconds: m.seconds,
                    practice: m.practice.clone(),
                });
                let covers = s.covers.iter().map(|c| Tip {
                    text: c.text(),
                    about: c.about(),
                    round: c.round,
                    seconds: c.seconds,
                    practice: Some(c.practice.clone()),
                });
                let rows: Vec<_> = missed.chain(covers).enumerate().map(|(i, tip)| self.tip(i, tip, cx)).collect();
                if rows.is_empty() { vec![ui::nothing("No smoke tips for this match.", cx)] } else { rows }
            }
        };
        let about = "Tried out on the walls of your own CS2's maps. The usual spots are those smokes landed at in two or more rounds of your matches.";
        ui::group("Smokes", Some(about.into()), ui::boxed(rows, cx), cx)
    }
}
