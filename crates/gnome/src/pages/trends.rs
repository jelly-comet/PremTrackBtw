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
        let reference = background(move || data::reference(&db, steamid)).await?;
        let reference = reference.as_ref();

        let content = ui::vbox(6);
        content.append(&ui::styled("Trends", &["title-1"]));
        let mut about = format!(
            "{} matches, oldest to newest. Lines are the average of 5 matches; dots are single matches.",
            s.matches.len()
        );
        if reference.is_some() {
            about.push_str(" The dashed line is the average of the other players in your matches.");
        }
        content.append(&ui::styled(&about, &["dim-label"]));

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
                let headline = if metric.is_standing() {
                    s.matches.iter().find_map(|m| m.values.get(metric))
                } else {
                    s.last5.get(metric)
                };
                head.append(&ui::styled(&fmt(metric.unit, headline), &["metric-value"]));
                card.append(&head);
                card.append(&ui::styled(
                    if metric.better == cs2_analysis::trends::Better::Higher { "Higher is better" } else { "Lower is better" },
                    &["caption", "dim-label"],
                ));
                let points: Vec<Point> = series
                    .iter()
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
                ui::flow_add(&charts, &card, 300);
            }
            content.append(&charts);
        }
        Ok(ui::page(&content, 1300).upcast())
    })
}
