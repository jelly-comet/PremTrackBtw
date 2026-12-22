//! Compare: your recent matches next to the other players in them.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::trends::METRICS;
use cs2_cli::history::MIN_BASELINE_PLAYERS;

use crate::chart;
use crate::ui::{self, AREAS};
use crate::{App, LocalFuture};

pub const ICON: &str = "prem-track-compare-symbolic";
const LAST: [usize; 4] = [5, 10, 20, 50];

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        app.require_player()?;
        let last = app.settings.borrow().compare_last;

        let content = ui::vbox(6);
        content.append(&ui::styled("Compare", &["title-1"]));
        let weak = Rc::downgrade(&app);
        let lasts: Vec<String> = LAST.iter().map(|n| format!("{n} matches")).collect();
        let controls = ui::single(&ui::combo_row("Your last", &lasts, LAST.iter().position(|&n| n == last).unwrap_or(1), move |i| {
            if let Some(app) = weak.upgrade() {
                app.settings.borrow_mut().compare_last = LAST[i];
                app.settings.borrow().save();
                app.refresh("compare");
            }
        }));
        controls.set_margin_top(12);

        let read = async { Ok((app.summary().await?, app.reference().await?)) };
        let (s, g) = match read.await {
            Ok(read) => read,
            Err(e) => {
                content.append(&controls);
                content.append(&ui::error_page(&e));
                return Ok(ui::page(&content, super::SKILL_WIDTH).upcast());
            }
        };
        let yours = s.window(0, last);
        let matches = ui::plural(last.min(s.matches.len()), "match", "matches");
        content.append(&ui::styled(&format!("Your last {matches} vs the other players in your matches"), &["dim-label"]));
        content.append(&controls);

        let note = if !g.enough {
            format!("Not enough data yet (under {MIN_BASELINE_PLAYERS} player-matches): {} ({})", g.label, g.players)
        } else {
            format!("Baselines: {} {} players / {} matches", g.label, g.players, g.matches)
        };
        let note = ui::styled(&note, &["dim-label", "caption"]);
        note.set_margin_top(12);
        content.append(&note);
        if !g.enough {
            content.append(&ui::status(
                ICON,
                "No baselines yet",
                "There aren't enough matches to compare with yet.",
            ));
            return Ok(ui::page(&content, super::SKILL_WIDTH).upcast());
        }

        // One row per metric: you, the baseline, the strip and which way is
        // better. A narrow page drops the strip, then the difference; size
        // groups keep the columns in line.
        const DROP: &[&[usize]] = &[&[2], &[3]];
        let sizes: Vec<gtk::SizeGroup> = (0..4).map(|_| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal)).collect();
        let line = |title: &gtk::Label, cells: [gtk::Widget; 4]| {
            for (cell, size) in cells.iter().zip(&sizes) {
                size.add_widget(cell);
            }
            crate::layout::columns(title, &cells, DROP, 110, 18)
        };
        let header = |text: &str, xalign: f32| {
            let l = ui::styled(text, &["col-header"]);
            l.set_xalign(xalign);
            l.set_wrap(false);
            l
        };
        // The strip's legend is its header, so it goes when the strip does.
        // Which way is better needs none: each difference says so.
        let scale = header("● you  ○ them · from 0 to the largest", 0.0);
        scale.set_tooltip_text(Some("The strip runs from 0 to the row's largest value: the filled dot is you, the hollow one the baseline."));
        let table = ui::vbox(6);
        table.append(&line(
            &header("Metric", 0.0),
            [header("You", 1.0).upcast(), header(&g.label, 1.0).upcast(), scale.upcast(), header("Difference", 0.0).upcast()],
        ));
        for area in AREAS {
            table.append(&ui::styled(ui::area_name(area), &["section-label"]));
            for metric in METRICS.iter().filter(|m| m.area == area) {
                let (mine, theirs) = (yours.get(metric), g.values.get(metric));
                let you = ui::metric_label(metric, mine, &["metric-value"]);
                you.set_xalign(1.0);
                you.set_wrap(false);
                let l = ui::metric_label(metric, theirs, &["numeric"]);
                l.set_xalign(1.0);
                l.set_wrap(false);
                let note = ui::delta(metric, mine, theirs);
                note.set_valign(gtk::Align::Center);
                let strip = chart::strip(metric, mine, &g.label, theirs);
                table.append(&line(&ui::label(metric.label), [you.upcast(), l.upcast(), strip.upcast(), note.upcast()]));
            }
        }
        let card = ui::card();
        card.set_margin_top(12);
        card.append(&table);
        content.append(&card);
        Ok(ui::page(&content, super::SKILL_WIDTH).upcast())
    })
}
