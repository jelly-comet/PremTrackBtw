//! The round swing tile of a match's rating, and the popover it opens:
//! the formula with this match's numbers, then every kill, death and plant
//! that moved the player's win probability, round by round.

use std::collections::HashMap;

use adw::prelude::*;
use cs2_analysis::PlayerReport;
use cs2_analysis::impact::{SwingEvent, SwingKind};
use cs2_analysis::rating::{AVERAGE_IMPACT, IMPACT_PER_POINT};

use crate::ui;

/// A rating tile that opens the breakdown when clicked.
pub fn tile(r: &PlayerReport, players: &[PlayerReport], swing: f32, weight: f32) -> gtk::Widget {
    let content = ui::vbox(2);
    let top = ui::hbox(4);
    let title = ui::styled("Round swing", &["caption", "dim-label"]);
    title.set_hexpand(true);
    top.append(&title);
    top.append(&gtk::Image::from_icon_name("pan-down-symbolic"));
    content.append(&top);
    content.append(&ui::rating_label(Some(f64::from(swing)), &format!("{swing:.2}"), &["value", "numeric"]));
    content.append(&ui::styled(&format!("{:.0}% of the rating · click for what's in it", weight * 100.0), &["caption", "dim-label"]));

    let button = gtk::MenuButton::builder()
        .child(&content)
        .css_classes(["card", "tile", "swing-tile"])
        .tooltip_text("Show the kills, deaths and plants behind it")
        .build();
    let (r, names) = (r.clone(), names(players));
    // Built when first opened: a long match has a few hundred rows.
    button.set_create_popup_func(move |button| {
        if button.popover().is_none() {
            let popover = gtk::Popover::builder().child(&breakdown(&r, &names)).build();
            popover.add_css_class("swing-popover");
            button.set_popover(Some(&popover));
        }
    });
    button.upcast()
}

fn names(players: &[PlayerReport]) -> HashMap<u64, String> {
    players.iter().map(|p| (p.steamid, p.name.clone())).collect()
}

/// Win probability as signed percentage points.
fn points(change: f32) -> String {
    format!("{:+.1}", 100.0 * change)
}

fn signed_label(change: f32, classes: &[&str]) -> gtk::Label {
    let l = ui::styled(&points(change), classes);
    l.add_css_class("numeric");
    l.set_xalign(1.0);
    l.set_wrap(false);
    // Under a tenth of a point rounds to ±0.0: leave it uncoloured.
    if 100.0 * change >= 0.05 {
        l.add_css_class("success");
    } else if 100.0 * change <= -0.05 {
        l.add_css_class("error");
    }
    l
}

/// A label on the left and a value on the right.
fn line(label: &str, value: &impl IsA<gtk::Widget>) -> gtk::Box {
    let b = ui::hbox(12);
    let l = ui::styled(label, &[]);
    l.set_hexpand(true);
    l.set_max_width_chars(50);
    b.append(&l);
    value.set_valign(gtk::Align::Start);
    b.append(value);
    b
}

fn numeric(text: &str) -> gtk::Label {
    let l = ui::styled(text, &["numeric"]);
    l.set_xalign(1.0);
    l.set_wrap(false);
    l
}

fn breakdown(r: &PlayerReport, names: &HashMap<u64, String>) -> gtk::Widget {
    let impact = &r.metrics.impact;
    let rating = r.metrics.rating;
    let (_, swing, weight) = rating.parts()[0];
    let b = ui::vbox(8);
    b.set_margin_top(6);
    b.set_margin_bottom(6);
    b.set_margin_start(6);
    b.set_margin_end(6);

    let head = ui::hbox(8);
    head.append(&ui::styled("Round swing", &["title-4"]));
    head.append(&ui::rating_label(Some(f64::from(swing)), &format!("{swing:.2}"), &["title-4", "numeric"]));
    b.append(&head);
    b.append(&ui::styled(
        "How much this player moved their team's chance of winning each round. A kill raises it: \
         the enemies who damaged the victim share the change by damage dealt. A death lowers it by \
         as much. Planting the bomb raises it too. Kills after a round is decided count for nothing.",
        &["caption", "dim-label"],
    ));

    // The totals by kind, then the formula with this match's numbers.
    b.append(&ui::styled("How it adds up", &["section-label"]));
    let total = |kind: SwingKind| impact.events.iter().filter(|e| e.kind == kind).map(|e| e.change).sum::<f32>();
    let count = |kind: SwingKind| impact.events.iter().filter(|e| e.kind == kind).count();
    if !impact.events.is_empty() {
        for (kind, label) in [
            (SwingKind::Kill, "Kills and damage on enemies who died"),
            (SwingKind::Death, "Own deaths"),
            (SwingKind::Plant, "Bomb plants"),
            (SwingKind::TeamKill, "Team kills"),
        ] {
            if count(kind) > 0 {
                b.append(&line(&format!("{label} ({})", count(kind)), &signed_label(total(kind), &[])));
            }
        }
    }
    b.append(&line(
        &format!("Win probability added, in points, over {} rounds alive at the start", impact.rounds),
        &signed_label(impact.win_prob_added, &["heading"]),
    ));
    b.append(&line(
        &format!("Impact rating: per round ({} ÷ {})", points(impact.win_prob_added), impact.rounds),
        &numeric(&format!("{:+.2}", impact.rating)),
    ));
    b.append(&line("Round swing", &numeric(&format!("1.00 + ({:+.2} − {AVERAGE_IMPACT:.2}) ÷ {IMPACT_PER_POINT:.0} = {swing:.2}", impact.rating))));
    b.append(&ui::styled(
        &format!("{AVERAGE_IMPACT:.2} is an average match's impact; every {IMPACT_PER_POINT:.0} points above or below it move the swing by 1."),
        &["caption", "dim-label"],
    ));
    b.append(&line(
        &format!("Its {:.0}% share of the rating ({:.2})", weight * 100.0, rating.rating),
        &numeric(&format!("{swing:.2} × {weight:.2} = {:.2}", swing * weight)),
    ));

    b.append(&ui::styled("Round by round", &["section-label"]));
    if impact.events.is_empty() {
        let text = if impact.rounds == 0 {
            "Nothing moved this player's win probability."
        } else {
            "This match was analyzed before the single kills, deaths and plants were kept. Sync to analyze it again and list them here."
        };
        b.append(&ui::styled(text, &["dim-label"]));
    } else {
        // Only the rounds scroll, so the sums above stay in view.
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .max_content_height(380)
            .child(&rounds(&impact.events, names))
            .build();
        b.append(&scroller);
        let listed = impact.events.iter().map(|e| e.round).collect::<std::collections::BTreeSet<_>>().len();
        let quiet = (impact.rounds as usize).saturating_sub(listed);
        if quiet > 0 {
            b.append(&ui::styled(
                &format!("{quiet} more round{} without a change aren't listed.", if quiet == 1 { "" } else { "s" }),
                &["caption", "dim-label"],
            ));
        }
    }

    b.set_width_request(520);
    b.upcast()
}

/// The events grouped by round, each round with its sum.
fn rounds(events: &[SwingEvent], names: &HashMap<u64, String>) -> gtk::Widget {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    let mut start = 0;
    while start < events.len() {
        let round = events[start].round;
        let end = start + events[start..].iter().take_while(|e| e.round == round).count();
        let these = &events[start..end];
        let b = ui::vbox(4);
        b.set_margin_top(8);
        b.set_margin_bottom(8);
        b.set_margin_start(12);
        b.set_margin_end(12);
        let sum: f32 = these.iter().map(|e| e.change).sum();
        b.append(&line(&format!("Round {round}"), &signed_label(sum, &["heading"])));
        for e in these {
            b.append(&event_row(e, names));
        }
        list.append(&gtk::ListBoxRow::builder().child(&b).activatable(false).build());
        start = end;
    }
    list.upcast()
}

fn event_row(e: &SwingEvent, names: &HashMap<u64, String>) -> gtk::Box {
    let name = |id: Option<u64>| id.and_then(|id| names.get(&id)).map_or("someone", String::as_str).to_string();
    let what = match e.kind {
        SwingKind::Kill if e.share >= 0.995 => format!("Killed {}", name(e.other)),
        SwingKind::Kill => format!("{:.0}% of the damage on {}", 100.0 * e.share, name(e.other)),
        SwingKind::Death if e.other.is_some() => format!("Died to {}", name(e.other)),
        SwingKind::Death => "Died".to_string(),
        SwingKind::TeamKill => format!("Killed teammate {}", name(e.other)),
        SwingKind::Plant => "Planted the bomb".to_string(),
    };
    let secs = e.seconds.max(0.0).round() as i32;
    let mut situation = format!("{}:{:02} · {}v{} before", secs / 60, secs % 60, e.alive.0, e.alive.1);
    if e.planted {
        situation.push_str(", bomb down");
    }
    let row = ui::hbox(12);
    let text = ui::vbox(0);
    text.set_hexpand(true);
    text.append(&ui::styled(&what, &[]));
    text.append(&ui::styled(&situation, &["caption", "dim-label"]));
    row.append(&text);
    let v = signed_label(e.change, &[]);
    v.set_valign(gtk::Align::Center);
    row.append(&v);
    row
}
