//! The skill areas' pages (Impact with Positioning, Aim with Movement,
//! Utility): the focus areas with what to practise, a percentile per metric
//! against a group of players and a chart per metric, both over your last
//! matches.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::Area;
use cs2_analysis::trends::{Better, METRICS};
use cs2_cli::skills::{Baseline, FamilyScore, Score, verdict};

use crate::chart::{self, Point};
use crate::ui::{self, date, fmt, map_name};
use crate::{App, LocalFuture, data};

/// The choices of how many recent matches the stats count.
const LAST: [usize; 4] = [5, 10, 20, 30];

/// A skill page. Positioning is part of Impact's and Movement of Aim's.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SkillPage {
    Impact,
    Aim,
    Utility,
}

impl SkillPage {
    /// The page that shows `area`.
    pub const fn of(area: Area) -> Self {
        match area {
            Area::Impact | Area::Positioning => Self::Impact,
            Area::Aim | Area::Movement => Self::Aim,
            Area::Utility => Self::Utility,
        }
    }

    pub const fn title(self) -> &'static str {
        match self {
            Self::Impact => "Impact",
            Self::Aim => "Aim",
            Self::Utility => "Utility",
        }
    }

    /// The page's tab, as the sidebar and the settings name it.
    pub const fn tab(self) -> &'static str {
        match self {
            Self::Impact => "impact",
            Self::Aim => "aim",
            Self::Utility => "utility",
        }
    }

    pub const fn icon(self) -> &'static str {
        match self {
            Self::Impact => "prem-track-impact-symbolic",
            Self::Aim => "prem-track-aim-symbolic",
            Self::Utility => "prem-track-utility-symbolic",
        }
    }
}

/// "Your last N matches", the one choice the Overview and every area page
/// share: picking it here changes it there too.
pub fn last_row(app: &Rc<App>) -> gtk::ListBox {
    let last = app.settings.borrow().last;
    let weak = Rc::downgrade(app);
    let lasts: Vec<String> = LAST.iter().map(|n| format!("{n} matches")).collect();
    let row = ui::combo_row("Your last", &lasts, LAST.iter().position(|&n| n == last).unwrap_or(1), move |i| {
        if let Some(app) = weak.upgrade() {
            app.settings.borrow_mut().last = LAST[i];
            app.settings.borrow().save();
            app.invalidate();
        }
    });
    row.set_subtitle("What the stats and focus areas count");
    let list = ui::single(&row);
    list.set_margin_top(12);
    list
}

pub fn render(app: Rc<App>, page: SkillPage) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        if s.matches.is_empty() {
            return Ok(super::no_matches(page.icon(), s.other_modes));
        }
        let last = app.settings.borrow().last;
        let r = app.skills(last).await?;
        let reference = app.reference().await?;

        let content = ui::vbox(6);
        content.append(&ui::styled(page.title(), &["title-1"]));
        let mut about = format!(
            "Your last {} against {}: {} player-matches from {}. “Better than” counts the group's single matches you beat",
            ui::plural(r.recent, "match", "matches"),
            cs2_cli::skills::GROUP,
            r.group_players,
            ui::plural(r.group_matches as usize, "match", "matches"),
        );
        if let Some(b) = r.baseline {
            about.push_str(&format!("; “{}” is {}", b.noun(), b.describe()));
        }
        about.push('.');
        content.append(&ui::styled(&about, &["dim-label"]));
        content.append(&last_row(&app));

        let scores: Vec<&Score> = r.scores.iter().filter(|s| SkillPage::of(s.metric.area) == page && s.you.is_some()).collect();
        if scores.iter().any(|s| s.percentile.is_some()) {
            // Weakest first, as on the Overview.
            let focus: Vec<gtk::Widget> =
                r.families.iter().filter(|f| SkillPage::of(f.family.area) == page).map(|f| focus_card(f, r.baseline).upcast()).collect();
            if !focus.is_empty() {
                content.append(&ui::section_title("Focus areas"));
                content.append(&ui::styled("Weakest first, with what to practise.", &["dim-label"]));
                content.append(&crate::masonry::new(&focus, 3, 300));
            }
            content.append(&ui::section_title("Skills"));
            let cards = ui::flow();
            for s in scores {
                ui::flow_add(&cards, &skill_card(s, r.baseline), 250);
            }
            content.append(&cards);
        } else {
            // A line, not a status page: the trends follow it.
            content.append(&ui::section_title("Skills"));
            content.append(&ui::styled(
                "Not enough matches yet: play or import more to rank your skills.",
                &["dim-label"],
            ));
        }

        content.append(&ui::section_title("Trends"));
        // As many matches as the stats count, newest first.
        let shown = &s.matches[..s.matches.len().min(last)];
        if shown.len() < 2 {
            content.append(&ui::styled(
                &format!("Trends need at least 2 matches; you have {}.", shown.len()),
                &["dim-label"],
            ));
        } else {
            content.append(&trends(shown, page, Some(&*reference).filter(|g| g.enough)));
        }
        Ok(ui::page(&content, super::SKILL_WIDTH).upcast())
    })
}

/// A chart per metric of `page` over `shown`, newest first.
fn trends(shown: &[data::MatchRow], page: SkillPage, reference: Option<&data::Group>) -> gtk::Box {
    let b = ui::vbox(6);
    // A point's average also counts the matches just before it, older ones
    // included: the line starts at the first match shown.
    let mut about = format!(
        "Your last {}, oldest to newest. Lines are the average of {} matches up to each one; dots are single matches.",
        ui::plural(shown.len(), "match", "matches"),
        data::ROLLING
    );
    if reference.is_some() {
        about.push_str(" The dashed line is the average of the other players in your matches.");
    }
    b.append(&ui::styled(&about, &["dim-label"]));
    let charts = ui::flow();
    for metric in METRICS.iter().filter(|m| SkillPage::of(m.area) == page) {
        ui::flow_add(&charts, &trend_card(shown, metric, reference), 300);
    }
    b.append(&charts);
    b
}

/// One metric's chart over `shown`, newest first; the headline is your
/// latest value or the average of your last [`data::ROLLING`] matches.
fn trend_card(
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
        shown.iter().find_map(|m| m.values.get(metric))
    } else {
        shown.first().and_then(|m| m.rolling.get(metric))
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
    let known = points.iter().filter(|p| p.average.is_some()).count();
    if known < 2 {
        let why = if known == 0 && metric.is_standing() { "No rating yet this season" } else { "Not enough data" };
        let empty = ui::styled(why, &["dim-label"]);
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

fn skill_card(s: &Score, baseline: Option<Baseline>) -> gtk::Box {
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
        // "Up from" only against older matches: all your matches include
        // the last ones.
        let earlier = baseline.is_none_or(|b| b.is_earlier());
        let text = if (now - before).abs() < 5.0 {
            format!("≈ same as {}", baseline.map_or("before", |b| b.noun()))
        } else if earlier {
            format!("{} from {before:.0}%", if now > before { "▲ up" } else { "▼ down" })
        } else {
            format!("{} your average {before:.0}%", if now > before { "▲ above" } else { "▼ below" })
        };
        notes.append(&ui::styled(&text, &["caption", "dim-label"]));
    }
    card.append(&notes);
    card
}

/// `baseline` is what the report's "before" percentiles count.
pub fn focus_card(f: &FamilyScore, baseline: Option<Baseline>) -> gtk::Box {
    let card = ui::card();
    card.append(&title_row(f.family.title, Some(verdict(f.percentile))));
    let mut what = format!("{} Better than {:.0}%", f.family.what, f.percentile);
    if let Some(before) = f.previous_percentile {
        what.push_str(&format!(" ({}: {before:.0}%)", baseline.map_or("before", |b| b.noun())));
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
