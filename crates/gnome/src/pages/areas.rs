//! One page per skill area (Impact, Positioning, Aim, Movement, Utility):
//! its focus areas with what to practise, a percentile per metric against a
//! group of players and a chart per metric, both over your last matches.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::Area;
use cs2_analysis::trends::{Better, METRICS};
use cs2_cli::skills::{FamilyScore, Score, verdict};

use crate::chart::{self, Point};
use crate::ui::{self, date, fmt, map_name};
use crate::{App, LocalFuture, background, data};

/// The choices of how many recent matches the stats count.
const LAST: [usize; 4] = [5, 10, 20, 30];

/// The tab of each area, as the sidebar and the settings name it.
pub fn tab(area: Area) -> &'static str {
    match area {
        Area::Impact => "impact",
        Area::Positioning => "positioning",
        Area::Aim => "aim",
        Area::Movement => "movement",
        Area::Utility => "utility",
    }
}

pub fn icon(area: Area) -> &'static str {
    match area {
        Area::Impact => "prem-track-impact-symbolic",
        Area::Positioning => "prem-track-positioning-symbolic",
        Area::Aim => "prem-track-aim-symbolic",
        Area::Movement => "prem-track-movement-symbolic",
        Area::Utility => "prem-track-utility-symbolic",
    }
}

pub fn impact(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    render(app, Area::Impact)
}
pub fn positioning(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    render(app, Area::Positioning)
}
pub fn aim(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    render(app, Area::Aim)
}
pub fn movement(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    render(app, Area::Movement)
}
pub fn utility(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    render(app, Area::Utility)
}

/// The area a focus area belongs to: that of its metrics.
pub fn family_area(f: &FamilyScore) -> Option<Area> {
    Some(data::metric(f.family.metrics.first()?)?.area)
}

/// "Your last N matches", the one choice the Overview and every area page
/// share: picking it here changes it there too.
pub fn last_row(app: &Rc<App>) -> gtk::ListBox {
    let last = app.settings.borrow().last;
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).margin_top(12).build();
    list.add_css_class("boxed-list");
    let weak = Rc::downgrade(app);
    let lasts: Vec<String> = LAST.iter().map(|n| format!("{n} matches")).collect();
    let row = ui::combo_row("Your last", &lasts, LAST.iter().position(|&n| n == last).unwrap_or(1), move |i| {
        if let Some(app) = weak.upgrade() {
            app.settings.borrow_mut().last = LAST[i];
            app.settings.borrow().save();
            app.refresh("overview");
            for area in ui::AREAS {
                app.refresh(tab(area));
            }
        }
    });
    row.set_subtitle("What the stats and focus areas count");
    list.append(&row);
    list
}

fn render(app: Rc<App>, area: Area) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        if s.matches.is_empty() {
            return Ok(super::no_matches(icon(area), s.other_modes));
        }
        let last = app.settings.borrow().last;
        let (db, steamid) = (app.db.clone(), s.steamid);
        let (r, reference) = background(move || -> Result<_> {
            Ok((data::skills(&db, steamid, last)?, data::reference(&db, steamid)?))
        })
        .await?;

        let content = ui::vbox(6);
        content.append(&ui::styled(ui::area_name(area), &["title-1"]));
        let mut about = format!(
            "Your last {} matches against {}: {} player-matches from {} matches. “Better than” counts the group's single matches you beat",
            r.recent, cs2_cli::skills::GROUP, r.group_players, r.group_matches
        );
        if r.previous > 0 {
            about.push_str(&format!("; “before” is your {} matches before that", r.previous));
        }
        about.push('.');
        content.append(&ui::styled(&about, &["dim-label"]));
        content.append(&last_row(&app));

        let scores: Vec<&Score> = r.scores.iter().filter(|s| s.metric.area == area && s.you.is_some()).collect();
        if scores.iter().any(|s| s.percentile.is_some()) {
            // Weakest first, as on the Overview.
            let focus: Vec<gtk::Widget> =
                r.families.iter().filter(|f| family_area(f) == Some(area)).map(|f| focus_card(f).upcast()).collect();
            if !focus.is_empty() {
                content.append(&ui::section_title("Focus areas"));
                content.append(&ui::styled("Weakest first, with what to practise.", &["dim-label"]));
                content.append(&crate::masonry::new(&focus, 3, 300));
            }
            content.append(&ui::section_title("Skills"));
            let cards = ui::flow();
            for s in scores {
                ui::flow_add(&cards, &skill_card(s), 250);
            }
            content.append(&cards);
        } else {
            content.append(&ui::status(icon(area), "Not enough matches yet", "Play or import more matches to rank your skills."));
        }

        content.append(&ui::section_title("Trends"));
        // As many matches as the stats count, newest first.
        let shown = &s.matches[..s.matches.len().min(last)];
        if shown.len() < 2 {
            content.append(&ui::styled(
                &format!("Trends need at least 2 matches; you have {}.", shown.len()),
                &["dim-label"],
            ));
            return Ok(ui::page(&content, 1300).upcast());
        }
        // A point's average also counts the matches just before it, older
        // ones included: the line starts at the first match shown.
        let mut about = format!(
            "Your last {} matches, oldest to newest. Lines are the average of {} matches up to each one; dots are single matches.",
            shown.len(),
            data::ROLLING
        );
        if reference.is_some() {
            about.push_str(" The dashed line is the average of the other players in your matches.");
        }
        content.append(&ui::styled(&about, &["dim-label"]));
        let charts = ui::flow();
        for metric in METRICS.iter().filter(|m| m.area == area) {
            ui::flow_add(&charts, &trend_card(&s, shown, metric, reference.as_ref()), 300);
        }
        content.append(&charts);
        Ok(ui::page(&content, 1300).upcast())
    })
}

/// One metric's chart over `shown`, newest first; the headline is your
/// latest value or the average of your last [`data::ROLLING`] matches.
fn trend_card(
    s: &data::Summary,
    shown: &[data::MatchRow],
    metric: &'static cs2_analysis::trends::Metric,
    reference: Option<&data::Group>,
) -> gtk::Box {
    let card = ui::card();
    let head = ui::hbox(8);
    let t = ui::styled(metric.label, &["heading"]);
    t.set_hexpand(true);
    head.append(&t);
    let headline = if metric.is_standing() {
        s.matches.iter().find_map(|m| m.values.get(metric))
    } else {
        s.window(0, data::ROLLING).get(metric)
    };
    head.append(&ui::metric_label(metric, headline, &["metric-value"]));
    card.append(&head);
    card.append(&ui::styled(
        if metric.better == Better::Higher { "Higher is better" } else { "Lower is better" },
        &["caption", "dim-label"],
    ));
    // Oldest first.
    let points: Vec<Point> = shown
        .iter()
        .rev()
        .map(|m| Point {
            value: m.values.get(metric),
            average: if metric.is_standing() { m.values.get(metric) } else { m.rolling.get(metric) },
            result: m.m.report.result,
            label: format!("{} · {}", date(m.m.played_at), map_name(&m.m.map)),
        })
        .collect();
    if points.iter().filter(|p| p.average.is_some()).count() < 2 {
        let empty = ui::styled("Not enough data", &["dim-label"]);
        empty.set_halign(gtk::Align::Center);
        empty.set_valign(gtk::Align::Center);
        empty.set_vexpand(true);
        empty.set_size_request(-1, 140);
        card.append(&empty);
    } else {
        let line = reference.and_then(|g| Some((g.label.clone(), g.values.get(metric)?)));
        card.append(&chart::trend(metric, points, line));
    }
    card
}

fn title_row(title: &str, verdict_word: Option<&str>) -> gtk::Box {
    let row = ui::hbox(8);
    let t = ui::styled(title, &["heading"]);
    t.set_hexpand(true);
    row.append(&t);
    if let Some(v) = verdict_word {
        row.append(&ui::verdict(v));
    }
    row
}

fn skill_card(s: &Score) -> gtk::Box {
    let card = ui::card();
    card.append(&title_row(s.metric.label, s.percentile.map(verdict)));
    let values = ui::hbox(8);
    let v = ui::styled(&fmt(s.metric.unit, s.you), &["title-2", "numeric"]);
    v.set_hexpand(true);
    values.append(&v);
    let g = ui::styled(&format!("group {}", fmt(s.metric.unit, s.group_avg)), &["caption", "dim-label"]);
    g.set_valign(gtk::Align::Center);
    values.append(&g);
    card.append(&values);
    card.append(&ui::percentile_bar(s.percentile));
    let notes = ui::hbox(8);
    let better = ui::styled(
        &s.percentile.map_or("not enough group data".into(), |p| format!("Better than {p:.0}%")),
        &["caption", "dim-label"],
    );
    better.set_hexpand(true);
    notes.append(&better);
    if let (Some(now), Some(before)) = (s.percentile, s.previous_percentile) {
        let text = if (now - before).abs() < 5.0 {
            "≈ same as before".to_string()
        } else {
            format!("{} from {before:.0}%", if now > before { "▲ up" } else { "▼ down" })
        };
        notes.append(&ui::styled(&text, &["caption", "dim-label"]));
    }
    card.append(&notes);
    card
}

pub fn focus_card(f: &FamilyScore) -> gtk::Box {
    let card = ui::card();
    card.append(&title_row(f.family.title, Some(verdict(f.percentile))));
    let mut what = format!("{} Better than {:.0}%", f.family.what, f.percentile);
    if let Some(before) = f.previous_percentile {
        what.push_str(&format!(" (before: {before:.0}%)"));
    }
    what.push('.');
    card.append(&ui::styled(&what, &["dim-label"]));
    card.append(&ui::percentile_bar(Some(f.percentile)));
    for advice in f.family.advice {
        let row = ui::hbox(8);
        row.add_css_class("focus-advice");
        let dot = ui::styled("•", &["dim-label"]);
        dot.set_valign(gtk::Align::Start);
        dot.set_hexpand(false);
        row.append(&dot);
        let a = ui::label(advice);
        a.set_hexpand(true);
        row.append(&a);
        card.append(&row);
    }
    card
}
