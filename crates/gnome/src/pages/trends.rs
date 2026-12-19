//! Trends: one chart per metric over every saved match, oldest to newest,
//! with an optional reference line from a group of players.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::trends::METRICS;

use crate::chart::{self, Point};
use crate::ui::{self, AREAS, date, fmt, map_name};
use crate::{App, LocalFuture, background, data};

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        if s.matches.len() < 2 {
            return Ok(ui::status(
                "cs2a-trends-symbolic",
                "Not enough matches",
                &format!("Trends need at least 2 matches; you have {}.", s.matches.len()),
            ));
        }
        let (db, steamid) = (app.db.clone(), s.steamid);
        let refs = background(move || data::references(&db, steamid)).await?;
        let chosen = app.settings.borrow().trend_reference.clone();
        let reference = refs.iter().find(|g| Some(&g.label) == chosen.as_ref());

        let content = ui::vbox(6);
        content.append(&ui::styled("Trends", &["title-1"]));
        content.append(&ui::styled(
            &format!("{} matches, oldest to newest. Lines are the average of 5 matches; dots are single matches.", s.matches.len()),
            &["dim-label"],
        ));
        let controls = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).margin_top(12).build();
        controls.add_css_class("boxed-list");
        let mut names = vec!["None".to_string()];
        names.extend(refs.iter().map(|g| g.label.clone()));
        let selected = reference.and_then(|r| refs.iter().position(|g| g.label == r.label)).map_or(0, |i| i + 1);
        let weak = Rc::downgrade(&app);
        let labels = names.clone();
        let row = ui::combo_row("Reference line", &names, selected, move |i| {
            if let Some(app) = weak.upgrade() {
                app.settings.borrow_mut().trend_reference = (i > 0).then(|| labels[i].clone());
                app.settings.borrow().save();
                app.refresh("trends");
            }
        });
        if refs.is_empty() {
            row.set_subtitle("Import FACEIT demos to add level baselines");
            row.set_sensitive(false);
        }
        controls.append(&row);
        content.append(&controls);

        // Oldest first.
        let series: Vec<&data::MatchRow> = s.matches.iter().rev().collect();
        for area in AREAS {
            content.append(&ui::section_title(ui::area_name(area)));
            let charts = ui::flow();
            for metric in METRICS.iter().filter(|m| m.area == area) {
                let card = ui::card();
                let head = ui::hbox(8);
                let t = ui::styled(metric.label, &["heading"]);
                t.set_hexpand(true);
                head.append(&t);
                head.append(&ui::styled(&fmt(metric.unit, s.last5.get(metric)), &["metric-value"]));
                card.append(&head);
                card.append(&ui::styled(
                    if metric.better == cs2_analysis::trends::Better::Higher { "Higher is better" } else { "Lower is better" },
                    &["caption", "dim-label"],
                ));
                let points: Vec<Point> = series
                    .iter()
                    .map(|m| Point {
                        value: m.values.get(metric),
                        average: m.rolling.get(metric),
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
                ui::flow_add(&charts, &card, 300);
            }
            content.append(&charts);
        }
        Ok(ui::page(&content, 1300).upcast())
    })
}
