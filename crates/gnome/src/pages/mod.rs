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

/// One match as a list row that opens the match page.
pub fn match_row(app: &Rc<App>, row: &MatchRow) -> adw::ActionRow {
    let m = &row.m;
    let r = &m.report;
    let metric = |key| crate::data::metric(key).expect("known metric");
    let subtitle = format!(
        "{} · {}-{}-{} · Rating {} · ADR {} · HS {} · Xhair {}",
        date(m.played_at),
        r.stats.kills,
        r.stats.deaths,
        r.stats.assists,
        fmt(metric("rating").unit, row.values.key("rating")),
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
    action.add_suffix(&ui::styled(ui::result_word(r.result), &[ui::result_class(r.result)]));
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
