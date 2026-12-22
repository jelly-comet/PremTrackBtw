//! The main window's tabs, plus the match page pushed on top of them.

mod ai_panel;
mod ai_review;
pub mod areas;
pub mod coach;
pub mod compare;
pub mod crosshair;
pub mod economy;
pub mod gear;
pub mod match_detail;
pub mod maps;
pub mod matches;
pub mod overview;
pub mod profile;
mod replay;
mod swing;
pub mod weapons;

use std::rc::Rc;

use adw::prelude::*;

use crate::App;
use crate::data::{MatchRow, Missing, Played, metric};
use crate::ui::{self, date, fmt, map_name, plural};

/// How wide the pages under the sidebar's Skills heading get.
const SKILL_WIDTH: i32 = 1300;
/// The same for those under Coaching, which are mostly text.
const COACHING_WIDTH: i32 = 760;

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

/// The numbers of what you aim with, a crosshair or a mouse, beside its win rate.
const AIM_TILES: [&str; 6] = ["rating", "hs_kills", "kd", "adr", "spray_accuracy", "crosshair"];

/// A metric's value over the matches played: the rating in its colour.
fn value(p: &Played, key: &str, classes: &[&str]) -> gtk::Label {
    ui::metric_label(metric(key).expect("known metric"), p.values.key(key), classes)
}

/// How you did over the matches played with something: its win rate, then
/// the metrics `keys` that have a value.
pub fn performance(p: &Played, keys: &[&str]) -> gtk::FlowBox {
    let tiles = ui::flow();
    tiles.set_max_children_per_line(3);
    let note = |text: &str| ui::styled(text, &["caption", "dim-label"]).upcast::<gtk::Widget>();
    let classes = &["value", "numeric"];
    ui::flow_add(&tiles, &ui::tile_with("Win rate", &value(p, "win_rate", classes), &note(&record(p))), 130);
    let played = plural(p.matches, "match", "matches");
    for key in keys.iter().filter(|key| p.values.key(key).is_some()) {
        let label = metric(key).expect("known metric").label;
        ui::flow_add(&tiles, &ui::tile_with(label, &value(p, key, classes), &note(&played)), 130);
    }
    tiles
}

/// The same in short, for a card: matches, win rate and the metrics `keys`.
pub fn performance_lines(p: &Played, keys: &[&str]) -> gtk::Box {
    let lines = ui::vbox(6);
    lines.append(&fact_line("Matches", ui::styled(&p.matches.to_string(), &["numeric"])));
    let win_rate = fmt(metric("win_rate").expect("known metric").unit, p.values.key("win_rate"));
    let win_rate = if p.matches > 0 { format!("{win_rate} ({})", record(p)) } else { win_rate };
    lines.append(&fact_line("Win rate", ui::styled(&win_rate, &["numeric"])));
    for key in keys {
        let label = metric(key).expect("known metric").label;
        lines.append(&fact_line(label, value(p, key, &["numeric"])));
    }
    lines
}

/// A small line of a card: a dim title, its value at the far end.
pub fn fact_line(title: &str, value: gtk::Label) -> gtk::Box {
    let row = ui::hbox(6);
    let t = ui::styled(title, &["caption", "dim-label"]);
    t.set_hexpand(true);
    row.append(&t);
    value.set_wrap(false);
    value.add_css_class("caption");
    row.append(&value);
    row
}

/// The dates of the first and last match.
pub fn when(p: &Played) -> String {
    if date(p.first) == date(p.last) { date(p.last) } else { format!("{} – {}", date(p.first), date(p.last)) }
}

fn record(p: &Played) -> String {
    ui::record(p.wins, p.losses, p.ties)
}

/// A card to pick one of several things with, showing `content`.
pub fn choice_card(content: &gtk::Box, about: &str) -> gtk::Button {
    let button = gtk::Button::builder().child(content).build();
    button.add_css_class("card");
    button.add_css_class("choice-card");
    button.update_property(&[gtk::accessible::Property::Label(about)]);
    button
}

/// `cards` to pick from, and above them the place where `detail` of the
/// picked one shows: the first, to begin with.
pub fn choices(cards: &[gtk::Button], detail: impl Fn(usize) -> Option<gtk::Widget> + 'static) -> (adw::Bin, gtk::FlowBox) {
    let bin = adw::Bin::new();
    let flow = ui::flow();
    flow.set_margin_top(6);
    let show = {
        // Weak: each card holds this.
        let cards: Vec<_> = cards.iter().map(|c| c.downgrade()).collect();
        let bin = bin.downgrade();
        move |i: usize| {
            let (Some(bin), Some(widget)) = (bin.upgrade(), detail(i)) else { return };
            bin.set_child(Some(&widget));
            for (j, card) in cards.iter().enumerate() {
                let Some(card) = card.upgrade() else { continue };
                if j == i {
                    card.add_css_class("chosen");
                } else {
                    card.remove_css_class("chosen");
                }
            }
        }
    };
    let show = Rc::new(show);
    for (i, card) in cards.iter().enumerate() {
        let show = show.clone();
        card.connect_clicked(move |_| show(i));
        ui::flow_add(&flow, card, 200);
    }
    show(0);
    (bin, flow)
}

/// The page of a player without matches to show. Says so when they have
/// saved matches of other modes: the app leaves those out, and importing
/// them again would change nothing.
pub fn no_matches(icon: &str, other_modes: usize) -> gtk::Widget {
    if other_modes == 0 {
        let set_up = ui::main_button("Set Up…");
        set_up.set_action_name(Some("win.setup"));
        set_up.set_halign(gtk::Align::Center);
        let page = ui::status_page(
            icon,
            "No matches yet",
            "Once Steam is set up, Sync fetches your matches. To add demos you already have, \
             run <tt>prem-track-btw import</tt>.",
        );
        page.set_child(Some(&set_up));
        return page.upcast();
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
