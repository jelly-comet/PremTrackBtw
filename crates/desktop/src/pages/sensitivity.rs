//! Sensitivity: the in-game sensitivity you played each match with, worked
//! out from the demos, and how you did with each. The newest is your current one.

use std::sync::Arc;

use cs2_view::data::{self, Sensitivities, SensitivityUse, Summary};
use cs2_view::format::{self, date, plural};

use crate::prelude::*;
use crate::state::{Load, State, follow, load};
use crate::ui;

/// The numbers of what you aim with, and how your flicks and sprays went.
const TILES: [&str; 8] = ["rating", "hs_kills", "kd", "adr", "spray_accuracy", "crosshair", "hand_miss", "hand_uneven"];

pub struct Sensitivity {
    state: Entity<State>,
    data: Load<(Arc<Summary>, Arc<Sensitivities>)>,
    /// The one whose numbers show; else your current one.
    picked: Option<f64>,
    _load: Task<()>,
    _reload: Subscription,
}

impl Sensitivity {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow(&state, cx, Self::load);
        let mut page = Sensitivity { state, data: Load::Loading, picked: None, _load: Task::ready(()), _reload: reload };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (summary, uses) = self.state.update(cx, |state, cx| (state.summary(cx), state.mine(cx, data::sensitivities)));
        self._load = load(cx, async move { Ok((summary.await?, uses.await?)) }, |page, read, _| page.data = read);
    }
}

impl Render for Sensitivity {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = match self.data.ready(cx) {
            Ok((summary, _)) if summary.matches.is_empty() => return super::no_matches(summary.other_modes, cx),
            Ok((_, s)) => s.clone(),
            Err(page) => return page,
        };
        let width = ui::content_width(window, super::WIDTH);
        let about = match s.uses.len() {
            0 => "The in-game sensitivity you play each match with, worked out from its demo, and how you do with it.".to_string(),
            n => format!(
                "{} you played with, worked out from how far each mouse count turned your view, and how you did with each. Pick one to see its numbers.",
                plural(n, "sensitivity", "sensitivities")
            ),
        };
        let content = v_flex()
            .gap_4()
            .child(super::heading("Sensitivity", about, div(), cx))
            .children(super::missing(s.missing, "a sensitivity", cx))
            .children((s.unknown > 0).then(|| {
                let count = super::matches(s.unknown);
                ui::caption(format!("{count} not counted here: the demo has no input data, or your turns in it don't show a sensitivity."), cx)
            }));
        if s.uses.is_empty() {
            return ui::page("sensitivity", super::WIDTH, content.child(ui::dim("No sensitivity found in your matches yet.", cx)));
        }
        let picked = s.uses.iter().position(|u| self.picked.is_some_and(|picked| data::same_sensitivity(picked, u.sensitivity))).unwrap_or(0);
        let cards = s.uses.iter().enumerate().map(|(i, u)| {
            let sensitivity = u.sensitivity;
            let label = format!("Sensitivity {}, last used {}", format::sensitivity(sensitivity), date(u.played.last));
            let card = card(u, i == 0, i == picked, cx);
            super::pick_card(("sensitivity", i), label, card, cx, move |page: &mut Self| page.picked = Some(sensitivity))
        });
        let cards = ui::grid(ui::fitting(width, px(220.), 4), cards.collect::<Vec<_>>());
        let content = content.child(detail(&s.uses[picked], picked == 0, s.has_mouse, width, cx)).child(ui::section_title("Every sensitivity")).child(cards);
        ui::page("sensitivity", super::WIDTH, content)
    }
}

/// How to see the eDPI of matches that no mouse is saved for.
fn no_mouse(has_mouse: bool) -> &'static str {
    if has_mouse {
        "A demo doesn't show your DPI, and no mouse is set for these matches. Pick one on a match's page, or apply one to past matches on the Gear page, to see your eDPI."
    } else {
        "A demo doesn't show your DPI. Add your mouse on the Gear page and apply it to past matches to see your eDPI."
    }
}

/// The sensitivity picked: its numbers, next to itself and the mice it was
/// played with. `has_mouse` says whether any mouse is saved.
fn detail(u: &SensitivityUse, current: bool, has_mouse: bool, width: Pixels, cx: &App) -> Div {
    let title = if current { "Your current sensitivity".to_string() } else { format!("Used {}", super::when(u.played.first, u.played.last)) };
    let mice = u.mice.iter().map(|(name, dpi)| {
        let edpi = ui::digits(format!("{:.0} eDPI", f64::from(*dpi) * u.sensitivity));
        super::fact(format!("{name} · {dpi} DPI"), edpi, cx)
    });
    let side = ui::card(cx)
        .child(ui::caption("In-game sensitivity", cx))
        .child(ui::digits(format::sensitivity(u.sensitivity)).text_3xl().font_bold())
        .child(super::fact("Played with", ui::digits(super::when(u.played.first, u.played.last)), cx))
        .children(mice)
        .when(u.mice.is_empty(), |side| side.child(ui::caption(no_mouse(has_mouse), cx)));
    v_flex()
        .gap_3()
        .child(ui::section_title(title))
        .child(super::beside(width, |width| super::performance(&u.played, &TILES, width, cx), side))
}

/// A sensitivity in the list: when it was used last, and how you did.
fn card(u: &SensitivityUse, current: bool, picked: bool, cx: &App) -> Div {
    let top = h_flex()
        .items_start()
        .child(ui::digits(format::sensitivity(u.sensitivity)).flex_1().text_xl().font_bold())
        .when(current, |d| d.child(super::in_use("Current", cx)));
    super::choice(picked, cx)
        .child(top)
        .child(ui::caption(format!("Last used {}", date(u.played.last)), cx))
        .child(super::performance_lines(&u.played, &["rating", "hs_kills"], cx))
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    #[test]
    fn only_someone_without_a_mouse_is_told_to_add_one() {
        assert!(no_mouse(false).contains("Add your mouse"));
        assert!(!no_mouse(true).contains("Add your mouse") && no_mouse(true).contains("match's page"));
    }
}
