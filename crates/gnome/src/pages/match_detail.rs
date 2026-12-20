//! One match: both teams' scoreboards, and a breakdown of the player picked.

use std::rc::Rc;

use adw::prelude::*;
use cs2_analysis::trends::METRICS;
use cs2_analysis::PlayerReport;
use cs2_store::StoredMatch;
use gtk::glib;

use crate::data::{self, Summary, Teams, Values, metric};
use crate::ui::{self, AREAS, date, map_name};
use crate::{App, background};

pub fn page(app: Rc<App>, id: i64) -> adw::NavigationPage {
    let title = adw::WindowTitle::new("Match", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let bin = adw::Bin::builder().child(&ui::spinner_page()).build();
    let toolbar = adw::ToolbarView::builder().content(&bin).build();
    toolbar.add_top_bar(&header);
    let page = adw::NavigationPage::builder().title("Match").child(&toolbar).build();

    let db = app.db.clone();
    let p = page.clone();
    glib::spawn_future_local(async move {
        let loaded = async {
            let s = app.summary().await.ok();
            let m = background(move || data::stored_match(&db, id)).await?;
            Ok::<_, anyhow::Error>((s, m))
        };
        match loaded.await {
            Ok((s, (m, sides))) => {
                let score = teams(&m, &sides).iter().map(|t| t.0.to_string()).collect::<Vec<_>>().join(" : ");
                let name = format!("{} · {score}", map_name(&m.map));
                title.set_title(&name);
                p.set_title(&name);
                title.set_subtitle(&format!(
                    "{} · {} rounds · {} min",
                    date(m.played_at),
                    m.rounds,
                    (m.duration_s / 60.0).round()
                ));
                bin.set_child(Some(&content(m, &sides, s, &app)));
            }
            Err(e) => bin.set_child(Some(&ui::error_page(&e))),
        }
    });
    page
}

/// Players by team with the team's rounds won and lost, the winners first.
/// `sides` says who played together; a player it doesn't know (a match
/// analyzed before rounds were recorded) is grouped by their score, which
/// can't tell the teams of a tie apart.
fn teams<'a>(m: &'a StoredMatch, sides: &Teams) -> Vec<(i32, i32, Vec<&'a PlayerReport>)> {
    let mut teams: Vec<(Option<u8>, i32, i32, Vec<&PlayerReport>)> = Vec::new();
    for p in &m.players {
        let (w, l) = (p.rounds_won, p.rounds_lost);
        let side = sides.get(&p.steamid).copied();
        match teams.iter_mut().find(|t| if side.is_some() { t.0 == side } else { t.0.is_none() && t.1 == w && t.2 == l }) {
            Some(t) => {
                // The score of whoever was there longest: late joiners saw fewer rounds.
                if w + l > t.1 + t.2 {
                    (t.1, t.2) = (w, l);
                }
                t.3.push(p);
            }
            None => teams.push((side, w, l, vec![p])),
        }
    }
    teams.sort_by_key(|t| std::cmp::Reverse(t.1));
    teams.into_iter().map(|(_, w, l, players)| (w, l, players)).collect()
}

const COLUMNS: [&str; 8] = ["K", "D", "A", "ADR", "KAST", "Xhair", "TTD", "Rating"];

/// A player's Premier rating going into the match, when they had one.
fn rating(p: &PlayerReport) -> Option<i32> {
    p.rank.and_then(|r| r.premier_before())
}

/// The average rating of the players that have one.
fn average_rating<'a>(players: impl IntoIterator<Item = &'a PlayerReport>) -> Option<i32> {
    let ratings: Vec<i32> = players.into_iter().filter_map(rating).collect();
    (!ratings.is_empty()).then(|| (ratings.iter().map(|r| f64::from(*r)).sum::<f64>() / ratings.len() as f64).round() as i32)
}

fn content(m: StoredMatch, sides: &Teams, s: Option<Rc<Summary>>, app: &Rc<App>) -> gtk::Widget {
    let me = s.as_ref().map(|s| s.steamid);
    let match_average = average_rating(&m.players);
    let mut columns = COLUMNS.to_vec();
    if match_average.is_some() {
        columns.insert(0, "Premier");
    }
    let sizes: Vec<gtk::SizeGroup> = columns.iter().map(|_| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal)).collect();
    let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let root = ui::vbox(12);
    let panel = adw::Bin::new();
    let m = Rc::new(m);

    if let Some(average) = match_average {
        root.append(&ui::labelled_premier(
            "Average Premier rating in this match, going into it:",
            &["dim-label"],
            average,
        ));
    }
    let boards = ui::flow();
    boards.set_max_children_per_line(2);
    for (won, lost, players) in teams(&m, sides) {
        let (word, class) = match won.cmp(&lost) {
            std::cmp::Ordering::Greater => ("Won", "result-win"),
            std::cmp::Ordering::Less => ("Lost", "result-loss"),
            std::cmp::Ordering::Equal => ("Tied", "result-tie"),
        };
        let b = ui::vbox(6);
        let top = ui::hbox(8);
        let result = ui::styled(&format!("{word} {won}–{lost}"), &["heading", class]);
        result.set_hexpand(true);
        top.append(&result);
        if let Some(average) = average_rating(players.iter().copied()) {
            let l = ui::labelled_premier("Team average", &["dim-label"], average);
            l.set_tooltip_text(Some("Average Premier rating of this team, going into the match"));
            top.append(&l);
        }
        b.append(&top);
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::Single).build();
        list.add_css_class("boxed-list");
        let header = ui::hbox(8);
        header.set_margin_start(12);
        header.set_margin_end(12);
        header.set_margin_top(8);
        header.set_margin_bottom(4);
        let h = ui::styled("Player", &["col-header"]);
        h.set_hexpand(true);
        names.add_widget(&h);
        header.append(&h);
        for (c, size) in columns.iter().zip(&sizes) {
            let l = ui::styled(c, &["col-header"]);
            l.set_xalign(1.0);
            size.add_widget(&l);
            header.append(&l);
        }
        b.append(&header);
        for &r in &players {
            let values = Values::of([r]);
            let line = ui::hbox(8);
            line.set_margin_start(12);
            line.set_margin_end(12);
            line.set_margin_top(9);
            line.set_margin_bottom(9);
            let name = ui::hbox(6);
            name.set_hexpand(true);
            let n = gtk::Label::builder().label(&r.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
            name.append(&n);
            names.add_widget(&name);
            line.append(&name);
            let right = |l: gtk::Label| {
                l.set_xalign(1.0);
                l.set_wrap(false);
                l.upcast::<gtk::Widget>()
            };
            let number = |text: String| right(ui::styled(&text, &["numeric"]));
            let value = |key| right(ui::metric_label(metric(key).expect("metric"), values.key(key), &["numeric"]));
            let mut cells = vec![
                number(r.stats.kills.to_string()),
                number(r.stats.deaths.to_string()),
                number(r.stats.assists.to_string()),
                number(format!("{:.0}", r.stats.adr)),
                number(format!("{:.0}%", r.stats.kast)),
                value("crosshair"),
                value("ttd"),
                value("rating"),
            ];
            if match_average.is_some() {
                // In a box the column's width, so the badge keeps its own
                // width at the column's right edge, like the numbers.
                let column = ui::hbox(0);
                let badge: gtk::Widget = match rating(r) {
                    Some(rating) => ui::premier_badge(rating).upcast(),
                    None => ui::styled("–", &["dim-label"]).upcast(),
                };
                badge.set_hexpand(true);
                badge.set_halign(gtk::Align::End);
                column.append(&badge);
                cells.insert(0, column.upcast());
            }
            for (cell, size) in cells.iter().zip(&sizes) {
                size.add_widget(cell);
                line.append(cell);
            }
            let row = gtk::ListBoxRow::builder().child(&line).activatable(true).build();
            if Some(r.steamid) == me {
                row.add_css_class("me-row");
            }
            list.append(&row);
        }
        // Weak: the list lives in the window, which the app owns.
        let (panel, m, s, weak) = (panel.clone(), m.clone(), s.clone(), Rc::downgrade(app));
        let ids: Vec<u64> = players.iter().map(|p| p.steamid).collect();
        list.connect_row_activated(move |_, row| {
            if let Some(p) = ids.get(row.index() as usize).and_then(|id| m.players.iter().find(|p| p.steamid == *id))
                && let Some(app) = weak.upgrade()
            {
                panel.set_child(Some(&player_panel(p, &m.players, s.as_deref(), &app, m.id)));
            }
        });
        b.append(&list);
        ui::flow_add(&boards, &b, 440);
    }
    root.append(&boards);
    root.append(&ui::styled("Pick a player to see their breakdown.", &["dim-label", "caption"]));
    let focus = m.players.iter().find(|p| Some(p.steamid) == me).or(m.players.first());
    if let Some(p) = focus {
        panel.set_child(Some(&player_panel(p, &m.players, s.as_deref(), app, m.id)));
    }
    root.append(&panel);
    ui::page(&root, 1200).upcast()
}

/// `players` are everyone in the match, for the names in the breakdowns.
fn player_panel(r: &PlayerReport, players: &[PlayerReport], s: Option<&Summary>, app: &Rc<App>, match_id: i64) -> gtk::Widget {
    let mine = s.filter(|s| s.steamid == r.steamid && s.matches.len() > 1);
    let values = Values::of([r]);
    let b = ui::vbox(12);
    let head = ui::hbox(8);
    head.set_margin_top(12);
    head.append(&ui::styled(&r.name, &["title-2"]));
    if let Some(rank) = r.rank.filter(|rank| rank.premier_before().is_some()) {
        let premier = ui::hbox(6);
        premier.set_valign(gtk::Align::Center);
        premier.set_tooltip_text(Some("Rating going into the match, and what the game predicted for its result"));
        premier.append(&ui::premier_badge(rank.before));
        if let (Some(after), Some(change)) = (rank.after, rank.change()) {
            premier.append(&ui::styled("→", &["dim-label"]));
            premier.append(&ui::premier_badge(after));
            premier.append(&ui::premier_change(change));
        }
        head.append(&premier);
    }
    b.append(&head);
    b.append(&super::ai_review::section(app, match_id, r.steamid));
    let rating = r.metrics.rating;
    if rating.rounds > 0 {
        let g = adw::PreferencesGroup::builder()
            .description("1.00 is an average match. Six parts, each rated the same way, weighted by the share shown.")
            .build();
        // The title is read as markup: the rating in its colour.
        ui::on_style(&g, move |g| {
            let total = ui::rating_markup(Some(f64::from(rating.rating)), &format!("{:.2}", rating.rating));
            g.set_title(&format!("Rating {total}"));
        });
        let parts = ui::flow();
        for (name, part, weight) in rating.parts() {
            if name == "Round swing" {
                ui::flow_add(&parts, &super::swing::tile(r, players, part, weight), 150);
                continue;
            }
            let note = ui::styled(&format!("{:.0}% of the rating", weight * 100.0), &["caption", "dim-label"]);
            let value = ui::rating_label(Some(f64::from(part)), &format!("{part:.2}"), &["value", "numeric"]);
            ui::flow_add(&parts, &ui::tile_with(name, &value, &note.upcast()), 150);
        }
        g.add(&parts);
        b.append(&g);
    }
    let g = ui::group("Insights", None);
    g.add(&ui::insights_list(&r.insights.iter().collect::<Vec<_>>(), "No insights."));
    b.append(&g);

    let mut groups = Vec::new();
    for area in AREAS {
        let g = ui::group(ui::area_name(area), None);
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        // One match has no win rate, and its Premier rating is in the header.
        let per_match = |m: &&cs2_analysis::trends::Metric| m.key != "win_rate" && !m.is_standing();
        for metric in METRICS.iter().filter(|m| m.area == area).filter(per_match) {
            let row = adw::ActionRow::builder().title(metric.label).build();
            if let Some(s) = mine {
                let d = ui::delta(metric, values.get(metric), s.all.get(metric));
                d.set_tooltip_text(Some("vs your average"));
                row.add_suffix(&d);
            }
            let v = ui::metric_label(metric, values.get(metric), &["metric-value"]);
            v.set_wrap(false);
            row.add_suffix(&v);
            list.append(&row);
        }
        g.add(&list);
        groups.push(g.upcast());
    }
    let areas = crate::masonry::new(&groups, 3, 340);
    b.append(&areas);
    b.upcast()
}
