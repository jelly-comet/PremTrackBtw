//! The breakdown behind a match's round swing and impact rating: the formula
//! with this match's numbers, then every kill, death and plant that moved the
//! player's win probability, round by round.

use std::collections::HashMap;
use std::rc::Rc;

use cs2_analysis::PlayerReport;
use cs2_analysis::impact::{ImpactStats, SwingEvent, SwingKind};
use cs2_analysis::rating::{AVERAGE_IMPACT, IMPACT_PER_POINT, RatingStats};
use cs2_analysis::replay::Timers;
use cs2_analysis::timeline::Timeline;
use cs2_analysis::trends::Unit;
use cs2_store::StoredMatch;
use cs2_view::format::{fmt, plural};
use gpui_kit::component::WindowExt as _;
use gpui_kit::component::scroll::ScrollableElement as _;

use crate::prelude::*;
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
    /// How long the match's round clock and bomb timer run.
    timers: Timers,
    /// When the bomb was planted, in seconds into the round, by round.
    plants: HashMap<i32, f32>,
}

/// Show the breakdown of the round swing of `r`, one of `m`'s players, or of
/// their impact rating without the swing's `weight` in the rating.
pub fn open(r: &PlayerReport, weight: Option<f32>, m: &StoredMatch, timeline: Option<&Timeline>, window: &mut Window, cx: &mut App) {
    if r.metrics.impact.rounds == 0 {
        // Nothing to break down: its formula would divide by zero.
        return;
    }
    let events: Option<Vec<SwingEvent>> =
        m.swing.as_ref().map(|all| all.iter().filter(|e| e.player == r.steamid).copied().collect());
    let named: Vec<u64> = events.iter().flatten().filter_map(|e| e.other).collect();
    let names = m.players.iter().filter(|p| named.contains(&p.steamid)).map(|p| (p.steamid, p.name.clone())).collect();
    let plants = timeline.iter().flat_map(|t| &t.rounds).filter_map(|r| Some((r.number, r.bomb_planted?))).collect();
    let (impact, rating) = (r.metrics.impact, r.metrics.rating);
    let timers = timeline.and_then(|t| t.timers).unwrap_or_default();
    let data = Breakdown { impact, rating, weight, events, can_reanalyze: m.can_reanalyze, names, timers, plants };
    let data = Rc::new(data);
    let title = if weight.is_some() { "Round swing" } else { "Impact rating" };
    window.open_dialog(cx, move |dialog, _, cx| {
        dialog.title(format!("{title} · {}", headline(&data))).w(px(620.)).child(breakdown(&data, cx))
    });
}

/// The number broken down, as the match page shows it.
fn headline(d: &Breakdown) -> String {
    match d.weight {
        Some(_) => format!("{:.2}", d.rating.swing),
        None => fmt(Unit::Number, Some(100.0 * f64::from(d.impact.win_prob_added) / f64::from(d.impact.rounds))),
    }
}

/// Win probability as signed percentage points, coloured by its sign.
fn points(change: f32, cx: &App) -> Div {
    let points = 100.0 * change;
    let text = div().text_sm().font_features(ui::tnum()).child(format!("{points:+.1}"));
    // Under a twentieth of a point it shows as ±0.0: leave it uncoloured.
    if points.abs() < 0.05 { text } else { text.text_color(ui::good(points > 0.0, cx)) }
}

/// A label on the left and a value on the right.
fn line(label: String, value: Div) -> Div {
    h_flex().items_start().gap_3().text_sm().child(div().flex_1().min_w_0().child(label)).child(value.flex_none())
}

fn breakdown(d: &Breakdown, cx: &App) -> Div {
    let (impact, rating) = (d.impact, d.rating);
    let swing = rating.swing;
    let number = |text: String| div().font_features(ui::tnum()).child(text);
    let events = d.events.as_deref().unwrap_or_default();
    let kinds = [
        (SwingKind::Kill, "Kills and damage on enemies who died"),
        (SwingKind::Death, "Own deaths"),
        (SwingKind::Plant, "Bomb plants"),
        (SwingKind::TeamKill, "Team kills"),
    ];
    // The totals by kind, then the formula with this match's numbers.
    let totals = kinds.into_iter().filter_map(|(kind, label)| {
        let (count, total) = events.iter().filter(|e| e.kind == kind).fold((0, 0.0), |(n, sum), e| (n + 1, sum + e.change));
        (count > 0).then(|| line(format!("{label} ({count})"), points(total, cx)))
    });
    let sums = v_flex()
        .gap_1()
        .child(div().font_semibold().child("How it adds up"))
        .children(totals.collect::<Vec<_>>())
        .child(line(
            format!("Win probability added, in points, over {} rounds alive at the start", impact.rounds),
            points(impact.win_prob_added, cx).font_semibold(),
        ))
        .child(line(
            format!("Impact rating: per round ({:+.1} ÷ {})", 100.0 * impact.win_prob_added, impact.rounds),
            number(format!("{:+.2}", impact.rating)),
        ));
    let sums = match d.weight {
        Some(weight) => sums
            .child(line(
                "Round swing".into(),
                number(format!("1.00 + ({:+.2} − {AVERAGE_IMPACT:.2}) ÷ {IMPACT_PER_POINT:.0} = {swing:.2}", impact.rating)),
            ))
            .child(ui::caption(
                format!("{AVERAGE_IMPACT:.2} is an average match's impact; every {IMPACT_PER_POINT:.0} points above or below it move the swing by 1."),
                cx,
            ))
            .child(line(
                format!("Its {:.0}% share of the rating ({:.2})", weight * 100.0, rating.rating),
                number(format!("{swing:.2} × {weight:.2} = {:.2}", swing * weight)),
            )),
        None => sums.child(ui::caption(
            format!("{AVERAGE_IMPACT:+.2} is an average match's. The round swing in the rating comes from this number."),
            cx,
        )),
    };
    let rounds = match &d.events {
        None => {
            let then = if d.can_reanalyze {
                "Sync to analyze it again and list them here."
            } else {
                "Its demo is gone or can't be read again, so they can't be listed."
            };
            ui::dim(format!("This match was analyzed before the single kills, deaths and plants were kept. {then}"), cx)
        }
        Some(events) if events.is_empty() => ui::dim("Nothing moved this player's win probability.", cx),
        Some(events) => {
            let listed = events.chunk_by(|a, e| a.round == e.round).count();
            let quiet = (impact.rounds as usize).saturating_sub(listed);
            let more = (quiet > 0).then(|| {
                let verb = if quiet == 1 { "isn't" } else { "aren't" };
                ui::caption(format!("{} without a change {verb} listed.", plural(quiet, "more round", "more rounds")), cx)
            });
            // Only the rounds scroll, so the sums above stay in view.
            let list = div().h(px(320.)).child(div().size_full().overflow_y_scrollbar().child(by_round(events, d, cx)));
            v_flex().gap_2().child(list).children(more)
        }
    };
    let about = "How much this player moved their team's chance of winning each round. A kill raises it: \
                 the enemies who damaged the victim share the change by damage dealt. A death lowers it by \
                 as much. Planting the bomb raises it too. Kills after a round is decided count for nothing.";
    v_flex().gap_4().child(ui::caption(about, cx)).child(sums).child(v_flex().gap_2().child(div().font_semibold().child("Round by round")).child(rounds))
}

/// The events grouped by round, each round with its sum.
fn by_round(events: &[SwingEvent], d: &Breakdown, cx: &App) -> Div {
    let rounds = events.chunk_by(|a, e| a.round == e.round).map(|these| {
        let sum: f32 = these.iter().map(|e| e.change).sum();
        v_flex()
            .px_4()
            .py_2()
            .gap_1()
            .child(line(format!("Round {}", these[0].round), points(sum, cx)).font_semibold())
            .children(these.iter().map(|e| event_row(e, d, cx)))
            .into_any_element()
    });
    ui::boxed(rounds.collect::<Vec<_>>(), cx)
}

fn event_row(e: &SwingEvent, d: &Breakdown, cx: &App) -> Div {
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
    // The plant itself is still on the round's clock, not the bomb's.
    let time = d.timers.clock(seconds, d.plants.get(&e.round).copied().filter(|_| e.planted));
    let mut situation = format!("{time} · {}v{} before", e.alive.0, e.alive.1);
    if e.planted {
        situation.push_str(", bomb down");
    }
    h_flex()
        .gap_3()
        .child(v_flex().flex_1().min_w_0().text_sm().child(what).child(ui::caption(situation, cx)))
        .child(points(e.change, cx))
}
