//! The round swing tile of a match's rating and the button on its impact
//! rating, and the popover each opens: the formula with this match's numbers,
//! then every kill, death and plant that moved the player's win probability,
//! round by round.

use std::collections::HashMap;

use adw::prelude::*;
use cs2_analysis::PlayerReport;
use cs2_analysis::impact::{ImpactStats, SwingEvent, SwingKind};
use cs2_analysis::rating::{AVERAGE_IMPACT, IMPACT_PER_POINT, RatingStats};
use cs2_analysis::replay::Timers;
use cs2_analysis::timeline::Timeline;
use cs2_analysis::trends::Unit;
use cs2_cli::deaths::clock;
use cs2_store::StoredMatch;

use crate::ui;

/// What the breakdown shows, copied out of the match.
struct Breakdown {
    impact: ImpactStats,
    rating: RatingStats,
    /// The swing's share of the rating, `None` when the breakdown stops at
    /// the impact rating.
    weight: Option<f32>,
    /// The player's events, `None` when the match predates them.
    events: Option<Vec<SwingEvent>>,
    /// A sync would analyze the match again, and so list them.
    can_reanalyze: bool,
    /// Who the events name.
    names: HashMap<u64, String>,
    /// How long the match's round clock and bomb timer run, `None` when the
    /// match predates them.
    timers: Option<Timers>,
    /// When the bomb was planted, in seconds into the round, by round.
    plants: HashMap<i32, f32>,
}

/// The round swing tile of `r`, one of `m`'s players, opening the breakdown
/// when clicked.
pub fn tile(r: &PlayerReport, weight: f32, m: &StoredMatch, timeline: Option<&Timeline>) -> gtk::Widget {
    let rating = r.metrics.rating;
    let value = ui::rating_label(Some(f64::from(rating.swing)), &format!("{:.2}", rating.swing), &["value", "numeric"]);
    if r.metrics.impact.rounds == 0 {
        // No impact rating to break down: its formula would divide by zero.
        let note = ui::styled(&format!("{:.0}% of the rating", weight * 100.0), &["caption", "dim-label"]);
        return ui::tile_with("Round swing", &value, &note.upcast()).upcast();
    }
    let note = ui::styled(&format!("{:.0}% of the rating · click for what's in it", weight * 100.0), &["caption", "dim-label"]);
    let button = ui::tile_button("Round swing", &value, &note.upcast());
    open_breakdown(&button, r, Some(weight), m, timeline);
    button.upcast()
}

/// A button for the impact rating's row of `r`, one of `m`'s players, opening
/// the breakdown. `None` when they have no impact rating.
pub fn impact_button(r: &PlayerReport, m: &StoredMatch, timeline: Option<&Timeline>) -> Option<gtk::MenuButton> {
    if r.metrics.impact.rounds == 0 {
        return None;
    }
    let button = gtk::MenuButton::builder()
        .icon_name("pan-down-symbolic")
        .valign(gtk::Align::Center)
        .css_classes(["flat"])
        .build();
    // An icon alone has no name for a screen reader.
    button.update_property(&[gtk::accessible::Property::Label("Impact rating breakdown")]);
    open_breakdown(&button, r, None, m, timeline);
    Some(button)
}

/// Makes `button` open the breakdown of `r`'s round swing, or of their impact
/// rating without the swing's `weight`.
fn open_breakdown(button: &gtk::MenuButton, r: &PlayerReport, weight: Option<f32>, m: &StoredMatch, timeline: Option<&Timeline>) {
    button.set_tooltip_text(Some("Show the kills, deaths and plants behind it"));
    let events: Option<Vec<SwingEvent>> =
        m.swing.as_ref().map(|all| all.iter().filter(|e| e.player == r.steamid).copied().collect());
    let named: Vec<u64> = events.iter().flatten().filter_map(|e| e.other).collect();
    let names = m.players.iter().filter(|p| named.contains(&p.steamid)).map(|p| (p.steamid, p.name.clone())).collect();
    let plants = timeline.iter().flat_map(|t| &t.rounds).filter_map(|r| Some((r.number, r.bomb_planted?))).collect();
    let (impact, rating) = (r.metrics.impact, r.metrics.rating);
    let timers = timeline.and_then(|t| t.timers);
    let data = Breakdown { impact, rating, weight, events, can_reanalyze: m.can_reanalyze, names, timers, plants };

    // Built when first opened: a long match has a few hundred rows.
    button.set_create_popup_func(move |button| {
        if button.popover().is_none() {
            button.set_popover(Some(&gtk::Popover::builder().child(&breakdown(&data)).build()));
        }
    });
}

/// Win probability as signed percentage points, coloured by its sign.
fn points(change: f32, classes: &[&str]) -> gtk::Label {
    let l = ui::number(&format!("{:+.1}", 100.0 * change), classes);
    // Under a twentieth of a point it shows as ±0.0: leave it uncoloured.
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

fn breakdown(d: &Breakdown) -> gtk::Widget {
    let (impact, rating) = (d.impact, d.rating);
    let swing = rating.swing;
    let b = ui::vbox(8);
    b.set_margin_top(6);
    b.set_margin_bottom(6);
    b.set_margin_start(6);
    b.set_margin_end(6);
    b.set_width_request(520);

    let head = ui::hbox(8);
    let (title, value) = if d.weight.is_some() {
        ("Round swing", ui::rating_label(Some(f64::from(swing)), &format!("{swing:.2}"), &["title-4", "numeric"]))
    } else {
        // As its row shows it: the same number in the same format.
        let per_round = 100.0 * f64::from(impact.win_prob_added) / f64::from(impact.rounds);
        ("Impact rating", ui::number(&ui::fmt(Unit::Number, Some(per_round)), &["title-4"]))
    };
    head.append(&ui::styled(title, &["title-4"]));
    head.append(&value);
    b.append(&head);
    b.append(&ui::styled(
        "How much this player moved their team's chance of winning each round. A kill raises it: \
         the enemies who damaged the victim share the change by damage dealt. A death lowers it by \
         as much. Planting the bomb raises it too. Kills after a round is decided count for nothing.",
        &["caption", "dim-label"],
    ));

    // The totals by kind, then the formula with this match's numbers.
    b.append(&ui::styled("How it adds up", &["section-label"]));
    let events = d.events.as_deref().unwrap_or_default();
    for (kind, label) in [
        (SwingKind::Kill, "Kills and damage on enemies who died"),
        (SwingKind::Death, "Own deaths"),
        (SwingKind::Plant, "Bomb plants"),
        (SwingKind::TeamKill, "Team kills"),
    ] {
        let (count, total) =
            events.iter().filter(|e| e.kind == kind).fold((0, 0.0), |(n, sum), e| (n + 1, sum + e.change));
        if count > 0 {
            b.append(&line(&format!("{label} ({count})"), &points(total, &[])));
        }
    }
    b.append(&line(
        &format!("Win probability added, in points, over {} rounds alive at the start", impact.rounds),
        &points(impact.win_prob_added, &["heading"]),
    ));
    b.append(&line(
        &format!("Impact rating: per round ({:+.1} ÷ {})", 100.0 * impact.win_prob_added, impact.rounds),
        &ui::number(&format!("{:+.2}", impact.rating), &[]),
    ));
    match d.weight {
        Some(weight) => {
            b.append(&line(
                "Round swing",
                &ui::number(&format!("1.00 + ({:+.2} − {AVERAGE_IMPACT:.2}) ÷ {IMPACT_PER_POINT:.0} = {swing:.2}", impact.rating), &[]),
            ));
            b.append(&ui::styled(
                &format!("{AVERAGE_IMPACT:.2} is an average match's impact; every {IMPACT_PER_POINT:.0} points above or below it move the swing by 1."),
                &["caption", "dim-label"],
            ));
            b.append(&line(
                &format!("Its {:.0}% share of the rating ({:.2})", weight * 100.0, rating.rating),
                &ui::number(&format!("{swing:.2} × {weight:.2} = {:.2}", swing * weight), &[]),
            ));
        }
        None => b.append(&ui::styled(
            &format!("{AVERAGE_IMPACT:+.2} is an average match's. The round swing in the rating comes from this number."),
            &["caption", "dim-label"],
        )),
    }

    b.append(&ui::styled("Round by round", &["section-label"]));
    match &d.events {
        None => {
            let then = if d.can_reanalyze {
                "Sync to analyze it again and list them here."
            } else {
                "Its demo is gone or can't be read again, so they can't be listed."
            };
            b.append(&ui::styled(
                &format!("This match was analyzed before the single kills, deaths and plants were kept. {then}"),
                &["dim-label"],
            ));
        }
        Some(events) if events.is_empty() => {
            b.append(&ui::styled("Nothing moved this player's win probability.", &["dim-label"]));
        }
        Some(events) => {
            // Only the rounds scroll, so the sums above stay in view.
            let scroller = gtk::ScrolledWindow::builder()
                .hscrollbar_policy(gtk::PolicyType::Never)
                .propagate_natural_height(true)
                .max_content_height(380)
                .child(&rounds(events, d))
                .build();
            b.append(&scroller);
            let listed = events.chunk_by(|a, e| a.round == e.round).count();
            let quiet = (impact.rounds as usize).saturating_sub(listed);
            if quiet > 0 {
                let text = format!("{} without a change {} listed.", ui::plural(quiet, "more round", "more rounds"), if quiet == 1 { "isn't" } else { "aren't" });
                b.append(&ui::styled(&text, &["caption", "dim-label"]));
            }
        }
    }
    b.upcast()
}

/// The events grouped by round, each round with its sum.
fn rounds(events: &[SwingEvent], d: &Breakdown) -> gtk::Widget {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    for these in events.chunk_by(|a, e| a.round == e.round) {
        let b = ui::vbox(4);
        b.set_margin_top(8);
        b.set_margin_bottom(8);
        b.set_margin_start(12);
        b.set_margin_end(12);
        let sum: f32 = these.iter().map(|e| e.change).sum();
        b.append(&line(&format!("Round {}", these[0].round), &points(sum, &["heading"])));
        for e in these {
            b.append(&event_row(e, d));
        }
        list.append(&gtk::ListBoxRow::builder().child(&b).activatable(false).build());
    }
    list.upcast()
}

fn event_row(e: &SwingEvent, d: &Breakdown) -> gtk::Box {
    let name = || e.other.and_then(|id| d.names.get(&id)).map_or("someone", String::as_str);
    let what = match e.kind {
        SwingKind::Kill if e.killed && e.share >= 0.995 => format!("Killed {}", name()),
        SwingKind::Kill if e.killed => format!("Killed {}, {:.0}% of the damage", name(), 100.0 * e.share),
        SwingKind::Kill if e.share >= 0.995 => format!("All the damage on {}, who died", name()),
        SwingKind::Kill => format!("{:.0}% of the damage on {}, who died", 100.0 * e.share, name()),
        SwingKind::Death if e.other.is_some() => format!("Died to {}", name()),
        SwingKind::Death => "Died".to_string(),
        SwingKind::TeamKill => format!("Killed teammate {}", name()),
        SwingKind::Plant => "Planted the bomb".to_string(),
    };
    let seconds = e.seconds.max(0.0);
    let time = match d.timers {
        // The plant itself is still on the round's clock, not the bomb's.
        Some(timers) => timers.clock(seconds, d.plants.get(&e.round).copied().filter(|_| e.planted)).to_string(),
        // No game's clock without its timers: the time since the round began.
        None => clock(seconds),
    };
    let mut situation = format!("{time} · {}v{} before", e.alive.0, e.alive.1);
    if e.planted {
        situation.push_str(", bomb down");
    }
    let row = ui::hbox(12);
    let text = ui::vbox(0);
    text.set_hexpand(true);
    text.append(&ui::styled(&what, &[]));
    text.append(&ui::styled(&situation, &["caption", "dim-label"]));
    row.append(&text);
    let v = points(e.change, &[]);
    v.set_valign(gtk::Align::Center);
    row.append(&v);
    row
}
