//! Compare: your recent matches next to the players in your lobbies, or
//! one player.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::trends::METRICS;
use cs2_cli::compare::Mode;

use crate::chart;
use crate::ui::{self, AREAS};
use crate::{App, LocalFuture, background, data};

const MODES: [(&str, &str); 2] = [("lobbies", "Players in your matches"), ("player", "One player")];
const LAST: [usize; 4] = [5, 10, 20, 50];

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        let (mode_id, vs, last) = {
            let st = app.settings.borrow();
            (st.compare_mode.clone(), st.compare_vs, st.compare_last)
        };
        let mode_index = MODES.iter().position(|m| m.0 == mode_id).unwrap_or(0);

        let content = ui::vbox(6);
        content.append(&ui::styled("Compare", &["title-1"]));
        let controls = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).margin_top(12).build();
        controls.add_css_class("boxed-list");
        let weak = Rc::downgrade(&app);
        let names: Vec<String> = MODES.iter().map(|m| m.1.to_string()).collect();
        controls.append(&ui::combo_row("Compare with", &names, mode_index, move |i| {
            if let Some(app) = weak.upgrade() {
                app.settings.borrow_mut().compare_mode = MODES[i].0.into();
                app.settings.borrow().save();
                app.refresh("compare");
            }
        }));
        if MODES[mode_index].0 == "player" {
            controls.append(&player_row(&app, vs));
        }
        let weak = Rc::downgrade(&app);
        let lasts: Vec<String> = LAST.iter().map(|n| format!("{n} matches")).collect();
        controls.append(&ui::combo_row("Your last", &lasts, LAST.iter().position(|&n| n == last).unwrap_or(1), move |i| {
            if let Some(app) = weak.upgrade() {
                app.settings.borrow_mut().compare_last = LAST[i];
                app.settings.borrow().save();
                app.refresh("compare");
            }
        }));

        let mode = match MODES[mode_index].0 {
            "player" => match vs {
                Some(id) => Mode::Player(id),
                None => {
                    content.append(&controls);
                    content.append(&ui::status(
                        "system-search-symbolic",
                        "Pick a player",
                        "Type the name of anyone from your saved matches.",
                    ));
                    return Ok(ui::page(&content, 1200).upcast());
                }
            },
            _ => Mode::Lobbies,
        };
        let (db, steamid) = (app.db.clone(), s.steamid);
        let c = match background(move || data::comparison(&db, steamid, mode, last)).await {
            Ok(c) => c,
            Err(e) => {
                content.append(&controls);
                content.append(&ui::error_page(&e));
                return Ok(ui::page(&content, 1200).upcast());
            }
        };
        content.insert_child_after(
            &ui::styled(&format!("{} · your last {} matches vs {}", s.name, c.you_matches, c.title), &["dim-label"]),
            content.first_child().as_ref(),
        );
        content.append(&controls);

        let g = &c.group;
        let notes = ui::vbox(2);
        notes.set_margin_top(12);
        let note = if !g.enough {
            format!("Not enough data yet (under {} player-matches): {} ({})", c.min_players, g.label, g.players)
        } else if c.single_player {
            format!("Baselines: {} in {} matches", g.label, g.matches)
        } else {
            format!("Baselines: {} {} players / {} matches", g.label, g.players, g.matches)
        };
        notes.append(&ui::styled(&note, &["dim-label", "caption"]));
        content.append(&notes);
        if !g.enough {
            content.append(&ui::status(
                "prem-track-compare-symbolic",
                "No baselines yet",
                "There aren't enough matches to compare with yet.",
            ));
            return Ok(ui::page(&content, 1200).upcast());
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
        // A player's name can be long: cut short, so it doesn't widen its column.
        let baseline = header(&g.label, 1.0);
        baseline.set_ellipsize(gtk::pango::EllipsizeMode::End);
        baseline.set_max_width_chars(10);
        baseline.set_tooltip_text(Some(&g.label));
        // The strip's legend is its header, so it goes when the strip does.
        // Which way is better needs none: each difference says so.
        let scale = header("● you  ○ them · from 0 to the largest", 0.0);
        scale.set_tooltip_text(Some("The strip runs from 0 to the row's largest value: the filled dot is you, the hollow one the baseline."));
        let table = ui::vbox(6);
        table.append(&line(
            &header("Metric", 0.0),
            [header("You", 1.0).upcast(), baseline.upcast(), scale.upcast(), header("Difference", 0.0).upcast()],
        ));
        for area in AREAS {
            table.append(&ui::styled(ui::area_name(area), &["section-label"]));
            for metric in METRICS.iter().filter(|m| m.area == area) {
                let (mine, theirs) = (c.you.get(metric), g.values.get(metric));
                let you = ui::metric_label(metric, mine, &["metric-value"]);
                you.set_xalign(1.0);
                you.set_wrap(false);
                let l = ui::metric_label(metric, theirs, &["numeric"]);
                l.set_xalign(1.0);
                l.set_wrap(false);
                let note = ui::delta(metric, mine, theirs);
                note.set_valign(gtk::Align::Center);
                let strip = chart::strip(metric, mine, vec![(g.label.clone(), theirs)]);
                table.append(&line(&ui::label(metric.label), [you.upcast(), l.upcast(), strip.upcast(), note.upcast()]));
            }
        }
        let card = ui::card();
        card.set_margin_top(12);
        card.append(&table);
        content.append(&card);
        Ok(ui::page(&content, 1200).upcast())
    })
}

/// A name box for "One player": finds the player in the database on Enter.
fn player_row(app: &Rc<App>, vs: Option<u64>) -> adw::EntryRow {
    let row = adw::EntryRow::builder().title("Player name or SteamID64").show_apply_button(true).build();
    if let Some(id) = vs {
        let name = app.players().iter().find(|p| p.steamid == id).map(|p| p.name.clone()).unwrap_or(id.to_string());
        row.set_text(&name);
    }
    let weak = Rc::downgrade(app);
    let apply = move |row: &adw::EntryRow| {
        let Some(app) = weak.upgrade() else { return };
        let query = row.text().trim().to_string();
        if query.is_empty() {
            return;
        }
        let db = app.db.clone();
        gtk::glib::spawn_future_local(async move {
            match background(move || data::find_player(&db, &query)).await {
                Ok((id, _)) => {
                    app.settings.borrow_mut().compare_vs = Some(id);
                    app.settings.borrow().save();
                    app.refresh("compare");
                }
                Err(e) => app.toast(&format!("{e:#}")),
            }
        });
    };
    row.connect_apply(apply.clone());
    row.connect_entry_activated(apply);
    row
}
