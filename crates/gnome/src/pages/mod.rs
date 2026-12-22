//! The main window's tabs, plus the match page pushed on top of them.

mod ai_panel;
mod ai_review;
pub mod areas;
mod coach;
pub mod coaching;
pub mod compare;
pub mod crosshair;
pub mod economy;
pub mod match_detail;
pub mod maps;
pub mod matches;
pub mod overview;
mod replay;
mod swing;
pub mod weapons;

use std::rc::Rc;

use adw::prelude::*;

use crate::data::MatchRow;
use crate::App;
use crate::data::Missing;
use crate::ui::{self, date, fmt, map_name, plural};

/// A row saying that some matches lack what a page shows because they were
/// saved by an older analysis, with a button to sync, which reads their
/// demos again.
pub fn resync_row(app: &Rc<App>, title: &str, subtitle: &str) -> gtk::ListBox {
    let row = adw::ActionRow::builder().title(title).subtitle(subtitle).build();
    row.add_prefix(&gtk::Image::from_icon_name("dialog-information-symbolic"));
    let button = gtk::Button::builder().label("Sync").valign(gtk::Align::Center).build();
    let weak = Rc::downgrade(app);
    button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            app.sync();
        }
    });
    row.add_suffix(&button);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).margin_top(12).build();
    list.add_css_class("boxed-list");
    list.append(&row);
    list
}

/// What a page says about matches saved before weapons and crosshairs were
/// recorded: a sync row for those it can read again, a note for the rest.
pub fn append_missing(content: &gtk::Box, app: &Rc<App>, missing: Missing, what: &str) {
    if missing.readable > 0 {
        content.append(&resync_row(
            app,
            &format!("{} without {what}", plural(missing.readable, "match", "matches")),
            "They were saved before it was recorded. A sync reads their demos again.",
        ));
    }
    if missing.lost > 0 {
        let lost = ui::styled(
            &format!(
                "{} without {what}: saved before it was recorded, and the demo is gone or can't be read again.",
                plural(missing.lost, "match is", "matches are")
            ),
            &["caption", "dim-label"],
        );
        lost.set_max_width_chars(-1);
        lost.set_margin_top(6);
        content.append(&lost);
    }
}

/// The page of a player without matches to show. Says so when they have
/// saved matches of other modes: the app leaves those out, and importing
/// them again would change nothing.
pub fn no_matches(icon: &str, other_modes: usize) -> gtk::Widget {
    if other_modes == 0 {
        return ui::status(
            icon,
            "No matches yet",
            "Run <tt>prem-track-btw fetch</tt> or <tt>prem-track-btw import</tt> to add your matches: they show up here as they are saved.",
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

/// One match as a list row that opens the match page. A narrow list drops
/// the match's average rating first, then yours.
pub fn match_row(row: &MatchRow) -> gtk::ListBoxRow {
    let m = &row.m;
    let r = &m.report;
    let metric = |key| crate::data::metric(key).expect("known metric");
    let before = format!("{} · {}-{}-{}", date(m.played_at), r.stats.kills, r.stats.deaths, r.stats.assists);
    let after = format!(
        "ADR {} · HS {} · Xhair {}",
        fmt(metric("adr").unit, row.values.key("adr")),
        fmt(metric("head_hits").unit, row.values.key("head_hits")),
        fmt(metric("crosshair").unit, row.values.key("crosshair")),
    );
    let title = ui::hbox(12);
    let score = ui::styled(&format!("{}–{}", r.rounds_won, r.rounds_lost), &["numeric", ui::result_class(r.result)]);
    score.set_width_chars(5);
    score.set_xalign(0.5);
    title.append(&score);
    let names = ui::vbox(2);
    names.set_valign(gtk::Align::Center);
    names.append(&ui::label(&map_name(&m.map)));
    // Markup: the rating is coloured, in the shade of the style of the moment.
    let subtitle = ui::styled("", &["caption", "dim-label"]);
    let rating = row.values.key("rating");
    ui::on_style(&subtitle, move |subtitle| {
        let rating = ui::metric_markup(metric("rating"), rating);
        subtitle.set_markup(&format!("{before} · Rating {rating} · {after}"));
    });
    names.append(&subtitle);
    title.append(&names);

    // Every row has both boxes, as wide empty as filled, so rows line up:
    // matches saved before ranks were read have neither.
    let yours = ui::hbox(6);
    // Wider than "−1234" whether or not there is a change.
    let change = match row.standing {
        Some(standing) => {
            let mut about = ui::standing_note(standing)
                .unwrap_or_else(|| "Your Premier rating after this match, and what you won or lost in it".into());
            if r.rank.is_some_and(|rank| rank.earlier_season) {
                about.push_str(" (an earlier season)");
            }
            yours.set_tooltip_text(Some(&about));
            yours.append(&ui::standing_badge(standing));
            r.rank.and_then(|rank| rank.change()).map_or_else(|| ui::styled("", &[]), ui::premier_change)
        }
        None => {
            yours.append(&ui::premier_blank());
            ui::styled("", &[])
        }
    };
    change.set_width_chars(5);
    change.set_xalign(0.0);
    yours.append(&change);
    let average = ui::hbox(6);
    let caption = ui::styled("avg", &["caption", "dim-label"]);
    average.append(&caption);
    match row.premier_average {
        Some(rating) => {
            average.set_tooltip_text(Some("Average Premier rating in this match, going into it"));
            average.append(&ui::premier_badge(rating));
        }
        None => {
            // There, to take its room, but neither seen nor read out.
            caption.set_opacity(0.0);
            caption.update_state(&[gtk::accessible::State::Hidden(true)]);
            average.append(&ui::premier_blank());
        }
    }
    // As wide as "Loss" whatever the result, so the badges line up.
    let result = ui::styled(ui::result_word(r.result), &[ui::result_class(r.result)]);
    result.set_width_chars(4);
    result.set_xalign(1.0);
    result.set_wrap(false);
    let columns: [gtk::Widget; 4] =
        [yours.upcast(), average.upcast(), result.upcast(), gtk::Image::from_icon_name("go-next-symbolic").upcast()];
    for c in &columns {
        c.set_valign(gtk::Align::Center);
    }
    let action = ui::number_row(&title, &columns, &[&[1], &[0]], 180);
    action.set_action_name(Some("win.open-match"));
    action.set_action_target_value(Some(&m.match_id.to_variant()));
    action
}

pub fn match_list(rows: &[MatchRow]) -> gtk::ListBox {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    for row in rows {
        list.append(&match_row(row));
    }
    list
}
