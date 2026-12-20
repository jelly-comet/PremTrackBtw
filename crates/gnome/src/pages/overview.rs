//! Overview: headline numbers for your last 10 matches, focus areas,
//! ratings, what your latest match flagged, and your recent matches.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::Verdict;
use gtk::glib;

use crate::data::{self, metric};
use crate::ui::{self, date, map_name};
use crate::{App, LocalFuture, background};

const TILES: [&str; 11] = [
    "rating",
    "win_rate",
    "kd",
    "adr",
    "impact",
    "head_hits",
    "crosshair",
    "ttd",
    "moving_first_shots",
    "trade_kills",
    "utility_damage",
];

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        let Some(latest) = s.matches.first() else {
            return Ok(super::no_matches("applications-games-symbolic", s.other_modes));
        };
        let content = ui::vbox(6);
        content.append(&ui::styled(&s.name, &["title-1"]));
        let mut saved = format!(
            "{} matches saved · last played {} on {}",
            s.matches.len(),
            date(latest.m.played_at),
            map_name(&latest.m.map)
        );
        if s.other_modes > 0 {
            saved.push_str(&format!(" · {} from other modes not shown", s.other_modes));
        }
        content.append(&ui::styled(&saved, &["dim-label"]));

        let recent = s.matches.len().min(10);
        let before = s.matches.len().saturating_sub(10).min(10);
        content.append(&ui::section_title(&format!("Your last {recent} matches")));
        let tiles = ui::flow();
        if let Some(tile) = premier_tile(&s) {
            ui::flow_add(&tiles, &tile, 170);
        }
        for key in TILES {
            let m = metric(key).expect("known metric");
            if s.all.get(m).is_none() {
                continue;
            }
            let note: gtk::Widget = if before == 0 {
                ui::styled("no earlier matches to compare", &["caption", "dim-label"]).upcast()
            } else {
                let b = ui::hbox(4);
                b.append(&ui::delta(m, s.last10.get(m), s.previous10.get(m)));
                b.append(&ui::styled(&format!("vs previous {before}"), &["caption", "dim-label"]));
                b.upcast()
            };
            let value = ui::metric_label(m, s.last10.get(m), &["value", "numeric"]);
            ui::flow_add(&tiles, &ui::tile_with(m.label, &value, &note), 170);
        }
        content.append(&tiles);

        let focus = adw::Bin::new();
        content.append(&focus);
        load_focus(&app, &focus, s.steamid);

        let insights = &latest.m.report.insights;
        let pick = |v| insights.iter().filter(|i| i.verdict == v).collect::<Vec<_>>();
        let columns: Vec<gtk::Widget> = [
            ("To work on", Verdict::Improve, "Nothing flagged in your latest match."),
            ("Strengths", Verdict::Strength, "No standout strengths flagged."),
        ]
        .into_iter()
        .map(|(title, verdict, empty)| {
            let g = ui::group(title, Some("Your latest match"));
            g.add(&ui::insights_list(&pick(verdict), empty));
            g.upcast()
        })
        .collect();
        let columns = crate::masonry::new(&columns, 2, 340);
        columns.set_margin_top(12);
        content.append(&columns);

        let weak = Rc::downgrade(&app);
        content.append(&ui::section_header("Recent matches", "All matches", move || {
            if let Some(app) = weak.upgrade() {
                app.show_tab("matches");
            }
        }));
        let g = ui::group("", None);
        g.add(&super::match_list(&app, &s.matches[..recent]));
        content.append(&g);
        Ok(ui::page(&content, 1100).upcast())
    })
}

/// The Premier rating after the latest Premier match, and how it moved over
/// the last 10 of them.
fn premier_tile(s: &data::Summary) -> Option<gtk::Box> {
    let ratings: Vec<i32> =
        s.matches.iter().filter_map(|m| m.m.report.rank.as_ref()?.premier()).take(11).collect();
    let now = *ratings.first()?;
    let note = match ratings.last().filter(|_| ratings.len() > 1) {
        Some(&then) => {
            let (diff, played) = (now - then, ratings.len() - 1);
            let (arrow, class) = match diff {
                0 => ("≈", "dim-label"),
                d if d > 0 => ("▲", "success"),
                _ => ("▼", "error"),
            };
            let b = ui::hbox(4);
            b.append(&ui::styled(&format!("{arrow} {}", diff.abs()), &[class, "caption"]));
            b.append(&ui::styled(&format!("over {}", ui::plural(played, "match", "matches")), &["caption", "dim-label"]));
            b.upcast::<gtk::Widget>()
        }
        None => ui::styled("after your latest Premier match", &["caption", "dim-label"]).upcast(),
    };
    let badge = ui::premier_badge(now);
    badge.set_halign(gtk::Align::Start);
    Some(ui::tile_with("Premier rating", &badge, &note))
}

/// The three weakest skill areas.
fn load_focus(app: &Rc<App>, bin: &adw::Bin, steamid: u64) {
    let db = app.db.clone();
    let (bin, weak) = (bin.clone(), Rc::downgrade(app));
    glib::spawn_future_local(async move {
        let Ok(report) = background(move || data::skills(&db, steamid, 10)).await else { return };
        if report.families.is_empty() {
            return;
        }
        let b = ui::vbox(6);
        b.append(&ui::section_header("Focus areas", "All skills", move || {
            if let Some(app) = weak.upgrade() {
                app.show_tab("skills");
            }
        }));
        b.append(&ui::styled(
            &format!("Your last {} matches vs {}", report.recent, cs2_cli::skills::GROUP),
            &["dim-label"],
        ));
        let cards: Vec<gtk::Widget> = report.families.iter().take(3).map(|f| super::skills::focus_card(f).upcast()).collect();
        b.append(&crate::masonry::new(&cards, 3, 300));
        bin.set_child(Some(&b));
    });
}
