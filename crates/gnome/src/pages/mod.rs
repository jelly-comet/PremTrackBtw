//! The main window's tabs, plus the match page pushed on top of them.

mod ai_review;
pub mod compare;
pub mod match_detail;
pub mod maps;
pub mod matches;
pub mod overview;
mod replay;
pub mod skills;
pub mod trends;

use std::rc::Rc;

use adw::prelude::*;

use crate::App;
use crate::data::MatchRow;
use crate::ui::{self, date, fmt, map_name};

/// The page of a player without matches to show. Says so when they have
/// saved matches of other modes: the app leaves those out, and importing
/// them again would change nothing.
pub fn no_matches(icon: &str, other_modes: usize) -> gtk::Widget {
    if other_modes == 0 {
        return ui::status(
            icon,
            "No matches yet",
            "Run <tt>cs2a fetch</tt> or <tt>cs2a import</tt> to add your matches, then reload.",
        );
    }
    ui::status(
        icon,
        "No Premier matches yet",
        &format!(
            "{} from other modes (Competitive, Wingman or unranked). Only Premier matches are shown here.",
            match other_modes {
                1 => "Your 1 saved match is".to_string(),
                n => format!("Your {n} saved matches are"),
            }
        ),
    )
}

/// One match as a list row that opens the match page.
pub fn match_row(app: &Rc<App>, row: &MatchRow) -> adw::ActionRow {
    let m = &row.m;
    let r = &m.report;
    let metric = |key| crate::data::metric(key).expect("known metric");
    // The subtitle is read as markup: the rating is coloured.
    let subtitle = format!(
        "{} · {}-{}-{} · Rating {} · ADR {} · HS {} · Xhair {}",
        date(m.played_at),
        r.stats.kills,
        r.stats.deaths,
        r.stats.assists,
        ui::metric_markup(metric("rating"), row.values.key("rating")),
        fmt(metric("adr").unit, row.values.key("adr")),
        fmt(metric("head_hits").unit, row.values.key("head_hits")),
        fmt(metric("crosshair").unit, row.values.key("crosshair")),
    );
    let action = adw::ActionRow::builder()
        // The title is read as markup, and a map can be called anything.
        .title(gtk::glib::markup_escape_text(&map_name(&m.map)).as_str())
        .subtitle(subtitle)
        .activatable(true)
        .build();
    let score = ui::styled(&format!("{}–{}", r.rounds_won, r.rounds_lost), &["numeric", ui::result_class(r.result)]);
    score.set_width_chars(5);
    score.set_xalign(0.5);
    action.add_prefix(&score);
    if let Some(rank) = r.rank
        && let Some(mine) = rank.premier()
    {
        let b = ui::hbox(6);
        b.set_tooltip_text(Some("Your Premier rating after this match, and what you won or lost in it"));
        b.append(&ui::premier_badge(mine));
        // Wider than "−1234" whether or not there is a change, so rows line up.
        let change = rank.change().map_or_else(|| ui::styled("", &[]), ui::premier_change);
        change.set_width_chars(5);
        change.set_xalign(0.0);
        b.append(&change);
        action.add_suffix(&b);
    }
    if let Some(average) = row.premier_average {
        let b = ui::labelled_premier("avg", &["caption", "dim-label"], average);
        b.set_tooltip_text(Some("Average Premier rating in this match, going into it"));
        action.add_suffix(&b);
    }
    // As wide as "Loss" whatever the result, so the badges line up.
    let result = ui::styled(ui::result_word(r.result), &[ui::result_class(r.result)]);
    result.set_width_chars(4);
    result.set_xalign(1.0);
    action.add_suffix(&result);
    action.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
    let (app, id) = (Rc::downgrade(app), m.match_id);
    action.connect_activated(move |_| {
        if let Some(app) = app.upgrade() {
            app.open_match(id);
        }
    });
    action
}

pub fn match_list(app: &Rc<App>, rows: &[MatchRow]) -> gtk::ListBox {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    for row in rows {
        list.append(&match_row(app, row));
    }
    list
}
