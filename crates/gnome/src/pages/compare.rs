//! Compare: your recent matches next to players in your lobbies, FACEIT
//! levels, level-10 Elo bands, or one player.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::trends::METRICS;
use cs2_cli::compare::Mode;

use crate::chart;
use crate::ui::{self, AREAS, fmt};
use crate::{App, LocalFuture, background, data};

const MODES: [(&str, &str); 4] = [
    ("lobbies", "Players in your matches"),
    ("levels", "FACEIT levels"),
    ("elo", "Level-10 Elo bands"),
    ("player", "One player"),
];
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
            "levels" => Mode::Levels(None),
            "elo" => Mode::Elo,
            "player" => match vs {
                Some(id) => Mode::Player(id),
                None => {
                    content.append(&controls);
                    content.append(&ui::status(
                        "system-search-symbolic",
                        "Pick a player",
                        "Type a name, e.g. a pro whose FACEIT demos you imported.",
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

        let shown: Vec<&data::Group> = c.groups.iter().filter(|g| g.enough).collect();
        let hidden: Vec<&data::Group> = c.groups.iter().filter(|g| !g.enough).collect();
        let notes = ui::vbox(2);
        notes.set_margin_top(12);
        if !shown.is_empty() {
            let parts: Vec<String> = shown
                .iter()
                .map(|g| {
                    if c.single_player {
                        format!("{} in {} matches", g.label, g.matches)
                    } else {
                        format!("{} {} players / {} matches", g.label, g.players, g.matches)
                    }
                })
                .collect();
            notes.append(&ui::styled(&format!("Baselines: {}", parts.join(" · ")), &["dim-label", "caption"]));
        }
        if !hidden.is_empty() {
            let parts: Vec<String> = hidden.iter().map(|g| format!("{} ({})", g.label, g.players)).collect();
            notes.append(&ui::styled(
                &format!("Not enough data yet (under {} player-matches): {}", c.min_players, parts.join(", ")),
                &["dim-label", "caption"],
            ));
        }
        content.append(&notes);
        if shown.is_empty() {
            content.append(&ui::status(
                "cs2a-compare-symbolic",
                "No baselines yet",
                "Import FACEIT demos with <tt>cs2a faceit import</tt> to build them.",
            ));
            return Ok(ui::page(&content, 1200).upcast());
        }

        let single = shown.len() == 1;
        let grid = gtk::Grid::builder().column_spacing(18).row_spacing(6).build();
        let header = |text: &str, col: i32, xalign: f32| {
            let l = ui::styled(text, &["col-header"]);
            l.set_xalign(xalign);
            l.set_wrap(false);
            grid.attach(&l, col, 0, 1, 1);
        };
        header("Metric", 0, 0.0);
        header("You", 1, 1.0);
        for (i, g) in shown.iter().enumerate() {
            header(&g.label, 2 + i as i32, 1.0);
        }
        let strip_col = 2 + shown.len() as i32;
        header(if single { "Difference" } else { "Closest" }, strip_col + 1, 0.0);
        let mut row = 1;
        for area in AREAS {
            let l = ui::styled(ui::area_name(area), &["section-label"]);
            grid.attach(&l, 0, row, strip_col + 2, 1);
            row += 1;
            for metric in METRICS.iter().filter(|m| m.area == area) {
                let mine = c.you.get(metric);
                let theirs: Vec<Option<f64>> = shown.iter().map(|g| g.values.get(metric)).collect();
                let name = ui::label(metric.label);
                name.set_wrap(false);
                grid.attach(&name, 0, row, 1, 1);
                let you = ui::styled(&fmt(metric.unit, mine), &["metric-value"]);
                you.set_xalign(1.0);
                grid.attach(&you, 1, row, 1, 1);
                for (i, v) in theirs.iter().enumerate() {
                    let l = ui::styled(&fmt(metric.unit, *v), &["numeric"]);
                    l.set_xalign(1.0);
                    l.set_wrap(false);
                    grid.attach(&l, 2 + i as i32, row, 1, 1);
                }
                let groups = shown.iter().zip(&theirs).map(|(g, v)| (g.label.clone(), *v)).collect();
                grid.attach(&chart::strip(metric, mine, groups), strip_col, row, 1, 1);
                let note: gtk::Widget = if single {
                    ui::delta(metric, mine, theirs[0]).upcast()
                } else {
                    let closest = mine.and_then(|m| {
                        shown
                            .iter()
                            .zip(&theirs)
                            .filter_map(|(g, v)| Some((g, (v.as_ref()? - m).abs())))
                            .min_by(|a, b| a.1.total_cmp(&b.1))
                            .map(|(g, _)| g.label.clone())
                    });
                    ui::styled(&closest.map_or(String::new(), |l| format!("≈ {l}")), &["dim-label", "caption"]).upcast()
                };
                note.set_valign(gtk::Align::Center);
                grid.attach(&note, strip_col + 1, row, 1, 1);
                row += 1;
            }
        }
        let card = ui::card();
        card.set_margin_top(12);
        let legend = ui::styled(
            if single {
                "The strip runs from 0 to the row's largest value: the filled dot is you. The last column says which way is better."
            } else {
                "The strip runs from 0 to the row's largest value: the filled dot is you, hollow dots are baselines (hover for names)."
            },
            &["caption", "dim-label"],
        );
        legend.set_margin_bottom(6);
        card.append(&legend);
        let scroller = gtk::ScrolledWindow::builder()
            .vscrollbar_policy(gtk::PolicyType::Never)
            .propagate_natural_height(true)
            .child(&grid)
            .build();
        card.append(&scroller);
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
