//! One match: both teams' scoreboards, and a breakdown of the player picked.

use std::rc::Rc;

use adw::prelude::*;
use cs2_analysis::trends::METRICS;
use cs2_store::{StoredMatch, StoredPlayer};
use gtk::glib;

use crate::data::{self, Summary, Teams, Values, metric};
use crate::ui::{self, AREAS, date, fmt, map_name};
use crate::{App, background};

pub fn page(app: Rc<App>, id: i64) -> adw::NavigationPage {
    let title = adw::WindowTitle::new("Match", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let leetify = gtk::Button::builder().label("Leetify").tooltip_text("View on Leetify").visible(false).build();
    header.pack_end(&leetify);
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
                let mut sub = format!("{} · {} rounds · {} min", date(m.played_at), m.rounds, (m.duration_s / 60.0).round());
                if m.source == "faceit" {
                    sub.push_str(" · FACEIT");
                }
                title.set_subtitle(&sub);
                if let Some(lid) = m.leetify_id.clone() {
                    leetify.set_visible(true);
                    let weak = Rc::downgrade(&app);
                    leetify.connect_clicked(move |_| {
                        if let Some(app) = weak.upgrade() {
                            app.open_uri(&format!("https://leetify.com/app/match-details/{}", glib::Uri::escape_string(&lid, None, false)));
                        }
                    });
                }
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
fn teams<'a>(m: &'a StoredMatch, sides: &Teams) -> Vec<(i32, i32, Vec<&'a StoredPlayer>)> {
    let mut teams: Vec<(Option<u8>, i32, i32, Vec<&StoredPlayer>)> = Vec::new();
    for p in &m.players {
        let (w, l) = (p.report.rounds_won, p.report.rounds_lost);
        let side = sides.get(&p.report.steamid).copied();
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

const COLUMNS: [&str; 8] = ["K", "D", "A", "ADR", "KAST", "Xhair", "TTD", "LR"];

fn content(m: StoredMatch, sides: &Teams, s: Option<Rc<Summary>>, app: &Rc<App>) -> gtk::Widget {
    let me = s.as_ref().map(|s| s.steamid);
    let leetify = m.leetify_id.is_some();
    let columns = if leetify { &COLUMNS[..] } else { &COLUMNS[..7] };
    let sizes: Vec<gtk::SizeGroup> = columns.iter().map(|_| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal)).collect();
    let names = gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal);
    let root = ui::vbox(12);
    let panel = adw::Bin::new();
    let m = Rc::new(m);

    let boards = ui::flow();
    boards.set_max_children_per_line(2);
    for (won, lost, players) in teams(&m, sides) {
        let (word, class) = match won.cmp(&lost) {
            std::cmp::Ordering::Greater => ("Won", "result-win"),
            std::cmp::Ordering::Less => ("Lost", "result-loss"),
            std::cmp::Ordering::Equal => ("Tied", "result-tie"),
        };
        let b = ui::vbox(6);
        b.append(&ui::styled(&format!("{word} {won}–{lost}"), &["heading", class]));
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
        for p in &players {
            let r = &p.report;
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
            if let Some(level) = p.faceit_level {
                let badge = ui::styled(&level.to_string(), &["badge"]);
                badge.set_tooltip_text(Some(&match p.faceit_elo {
                    Some(elo) => format!("FACEIT level {level}, {elo} Elo"),
                    None => format!("FACEIT level {level}"),
                }));
                name.append(&badge);
            }
            names.add_widget(&name);
            line.append(&name);
            let cells = [
                r.stats.kills.to_string(),
                r.stats.deaths.to_string(),
                r.stats.assists.to_string(),
                format!("{:.0}", r.stats.adr),
                format!("{:.0}%", r.stats.kast),
                fmt(metric("crosshair").expect("metric").unit, values.key("crosshair")),
                fmt(metric("ttd").expect("metric").unit, values.key("ttd")),
                ui::signed(values.key("leetify_rating")),
            ];
            for (cell, size) in cells.iter().zip(&sizes) {
                let l = ui::styled(cell, &["numeric"]);
                l.set_xalign(1.0);
                l.set_wrap(false);
                size.add_widget(&l);
                line.append(&l);
            }
            let row = gtk::ListBoxRow::builder().child(&line).activatable(true).build();
            if Some(r.steamid) == me {
                row.add_css_class("me-row");
            }
            list.append(&row);
        }
        // Weak: the list lives in the window, which the app owns.
        let (panel, m, s, weak) = (panel.clone(), m.clone(), s.clone(), Rc::downgrade(app));
        let ids: Vec<u64> = players.iter().map(|p| p.report.steamid).collect();
        list.connect_row_activated(move |_, row| {
            if let Some(p) = ids.get(row.index() as usize).and_then(|id| m.players.iter().find(|p| p.report.steamid == *id))
                && let Some(app) = weak.upgrade()
            {
                panel.set_child(Some(&player_panel(p, s.as_deref(), &app, m.id)));
            }
        });
        b.append(&list);
        ui::flow_add(&boards, &b, 440);
    }
    root.append(&boards);
    root.append(&ui::styled("Pick a player to see their breakdown.", &["dim-label", "caption"]));
    let focus = m.players.iter().find(|p| Some(p.report.steamid) == me).or(m.players.first());
    if let Some(p) = focus {
        panel.set_child(Some(&player_panel(p, s.as_deref(), app, m.id)));
    }
    root.append(&panel);
    ui::page(&root, 1200).upcast()
}

fn player_panel(p: &StoredPlayer, s: Option<&Summary>, app: &Rc<App>, match_id: i64) -> gtk::Widget {
    let r = &p.report;
    let mine = s.filter(|s| s.steamid == r.steamid && s.matches.len() > 1);
    let values = Values::of([r]);
    let b = ui::vbox(12);
    let head = ui::hbox(8);
    head.set_margin_top(12);
    head.append(&ui::styled(&r.name, &["title-2"]));
    if let Some(level) = p.faceit_level {
        let text = match p.faceit_elo {
            Some(elo) => format!("L{level} · {elo}"),
            None => format!("L{level}"),
        };
        let badge = ui::styled(&text, &["badge"]);
        badge.set_valign(gtk::Align::Center);
        head.append(&badge);
    }
    b.append(&head);
    b.append(&super::ai_review::section(app, match_id, r.steamid));
    let g = ui::group("Insights", None);
    g.add(&ui::insights_list(&r.insights.iter().collect::<Vec<_>>(), "No insights."));
    b.append(&g);

    let areas = ui::flow();
    areas.set_max_children_per_line(3);
    for area in AREAS {
        let g = ui::group(ui::area_name(area), None);
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        for metric in METRICS.iter().filter(|m| m.area == area) {
            let row = adw::ActionRow::builder().title(metric.label).build();
            if let Some(s) = mine {
                let d = ui::delta(metric, values.get(metric), s.all.get(metric));
                d.set_tooltip_text(Some("vs your average"));
                row.add_suffix(&d);
            }
            let v = ui::styled(&fmt(metric.unit, values.get(metric)), &["metric-value"]);
            v.set_wrap(false);
            row.add_suffix(&v);
            list.append(&row);
        }
        g.add(&list);
        ui::flow_add(&areas, &g, 340);
    }
    b.append(&areas);
    b.upcast()
}
