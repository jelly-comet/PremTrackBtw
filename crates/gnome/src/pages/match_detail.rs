//! One match: both teams' scoreboards, and a breakdown of the player picked.

use std::rc::Rc;

use adw::prelude::*;
use cs2_analysis::rating::Part;
use cs2_analysis::trends::METRICS;
use cs2_analysis::PlayerReport;
use cs2_analysis::timeline::Timeline;
use cs2_store::StoredMatch;
use gtk::glib;

use crate::data::{self, Summary, Teams, Values, metric};
use crate::pages::replay;
use crate::ui::{self, AREAS, date, map_name};
use crate::{App, background};

pub fn page(app: Rc<App>, id: i64) -> adw::NavigationPage {
    let title = adw::WindowTitle::new("Match", "");
    let header = adw::HeaderBar::builder().title_widget(&title).build();
    let watch = gtk::Button::builder()
        .child(&adw::ButtonContent::builder().icon_name("media-playback-start-symbolic").label("Watch").build())
        .tooltip_text("Watch the match round by round on the map")
        .sensitive(false)
        .build();
    header.pack_end(&watch);
    let bin = adw::Bin::builder().child(&ui::spinner_page()).build();
    let toolbar = adw::ToolbarView::builder().content(&bin).build();
    toolbar.add_top_bar(&header);
    toolbar.add_top_bar(&app.sync_banner());
    let page = adw::NavigationPage::builder().title("Match").child(&toolbar).build();

    let db = app.db.clone();
    let p = page.clone();
    glib::spawn_future_local(async move {
        let loaded = async {
            let s = app.summary().await.ok();
            let read = move || Ok((data::stored_match(&db, id)?, data::has_demo(&db, id)));
            let (m, has_demo) = background(read).await?;
            Ok::<_, anyhow::Error>((s, m, has_demo))
        };
        match loaded.await {
            Ok((s, (m, timeline), has_demo)) => {
                let sides = timeline.as_ref().map(Timeline::teams).unwrap_or_default();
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
                let (me, rounds, a) = (s.as_ref().map_or(0, |s| s.steamid), m.rounds, Rc::downgrade(&app));
                watch.connect_clicked(move |button| {
                    let Some(a) = a.upgrade() else { return };
                    replay::open_match(&a, button, replay::Match { match_id: id, steamid: me, rounds, title: name.clone() });
                });
                if has_demo {
                    watch.set_sensitive(true);
                } else {
                    watch.set_tooltip_text(Some("This match's demo is no longer saved, so it can't be watched"));
                }
                bin.set_child(Some(&content(m, &sides, timeline, s, &app)));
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
/// The columns a narrow scoreboard drops, by index in [`COLUMNS`]: A and
/// KAST, then Xhair and TTD, then ADR.
const DROP: &[&[usize]] = &[&[2, 4], &[5, 6], &[3]];
/// The same with the Premier column first.
const DROP_WITH_PREMIER: &[&[usize]] = &[&[3, 5], &[6, 7], &[4]];

/// The average Premier rating going into the match, of the players that had one.
fn average_rating<'a>(players: impl IntoIterator<Item = &'a PlayerReport>) -> Option<i32> {
    let ratings: Vec<i32> = players.into_iter().filter_map(|p| p.rank?.premier_before()).collect();
    (!ratings.is_empty()).then(|| (ratings.iter().map(|r| f64::from(*r)).sum::<f64>() / ratings.len() as f64).round() as i32)
}

fn content(m: StoredMatch, sides: &Teams, timeline: Option<Timeline>, s: Option<Rc<Summary>>, app: &Rc<App>) -> gtk::Widget {
    let me = s.as_ref().map(|s| s.steamid);
    let match_average = average_rating(&m.players);
    let mut columns = COLUMNS.to_vec();
    if match_average.is_some() {
        columns.insert(0, "Premier");
    }
    let sizes: Vec<gtk::SizeGroup> = columns.iter().map(|_| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal)).collect();
    let drop = if match_average.is_some() { DROP_WITH_PREMIER } else { DROP };
    let root = ui::vbox(12);
    let panel = adw::Bin::new();
    let m = Rc::new(m);
    let timeline = timeline.map(Rc::new);

    if let Some(average) = match_average {
        root.append(&ui::labelled_premier(
            "Average Premier rating in this match, going into it:",
            &["dim-label"],
            average,
        ));
    }
    let mut boards = Vec::new();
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
        // The header and every line drop the same columns: they are as wide,
        // and the size groups make their columns as wide too.
        let headers: Vec<gtk::Label> = columns
            .iter()
            .zip(&sizes)
            .map(|(c, size)| {
                let l = ui::styled(c, &["col-header"]);
                l.set_xalign(1.0);
                l.set_wrap(false);
                size.add_widget(&l);
                l
            })
            .collect();
        let header = crate::layout::columns(&ui::styled("Player", &["col-header"]), &headers, drop, 80, 8);
        header.set_margin_start(12);
        header.set_margin_end(12);
        header.set_margin_top(8);
        header.set_margin_bottom(4);
        // In a row of a list of its own, so the theme pads it like the
        // players' rows and it is exactly as wide.
        let header_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        header_list.add_css_class("board-header");
        header_list.append(&gtk::ListBoxRow::builder().child(&header).activatable(false).selectable(false).focusable(false).build());
        b.append(&header_list);
        for &r in &players {
            let values = Values::of([r]);
            let name = gtk::Label::builder().label(&r.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
            let right = |l: gtk::Label| {
                l.set_xalign(1.0);
                l.set_wrap(false);
                l.upcast::<gtk::Widget>()
            };
            let number = |text: String| right(ui::styled(&text, &["numeric"]));
            let graded = |key, text: String| {
                right(ui::graded_label(metric(key).expect("metric"), values.key(key), &text, &["numeric"]))
            };
            let value = |key| graded(key, ui::fmt(metric(key).expect("metric").unit, values.key(key)));
            let mut cells = vec![
                number(r.stats.kills.to_string()),
                number(r.stats.deaths.to_string()),
                number(r.stats.assists.to_string()),
                graded("adr", format!("{:.0}", r.stats.adr)),
                graded("kast", format!("{:.0}%", r.stats.kast)),
                value("crosshair"),
                value("ttd"),
                right(ui::metric_label(metric("rating").expect("metric"), values.key("rating"), &["numeric"])),
            ];
            if match_average.is_some() {
                // In a box the column's width, so the badge keeps its own
                // width at the column's right edge, like the numbers.
                let column = ui::hbox(0);
                let badge = match r.rank.and_then(|rank| rank.standing_before()) {
                    Some(standing) => {
                        let badge = ui::standing_badge(standing);
                        badge.set_tooltip_text(ui::standing_note(standing).as_deref());
                        badge
                    }
                    None => ui::styled("–", &["dim-label"]),
                };
                badge.set_hexpand(true);
                badge.set_halign(gtk::Align::End);
                column.append(&badge);
                cells.insert(0, column.upcast());
            }
            for (cell, size) in cells.iter().zip(&sizes) {
                size.add_widget(cell);
            }
            let line = crate::layout::columns(&name, &cells, drop, 80, 8);
            line.set_margin_start(12);
            line.set_margin_end(12);
            line.set_margin_top(9);
            line.set_margin_bottom(9);
            let row = gtk::ListBoxRow::builder().child(&line).activatable(true).build();
            if Some(r.steamid) == me {
                row.add_css_class("me-row");
            }
            list.append(&row);
        }
        // Weak: the list lives in the window, which the app owns.
        let (panel, m, timeline, s, weak) = (panel.clone(), m.clone(), timeline.clone(), s.clone(), Rc::downgrade(app));
        let ids: Vec<u64> = players.iter().map(|p| p.steamid).collect();
        list.connect_row_activated(move |_, row| {
            if let Some(p) = ids.get(row.index() as usize).and_then(|id| m.players.iter().find(|p| p.steamid == *id))
                && let Some(app) = weak.upgrade()
            {
                panel.set_child(Some(&player_panel(p, &m, timeline.as_deref(), s.as_deref(), &app)));
            }
        });
        b.append(&list);
        boards.push(b.upcast());
    }
    // Side by side only when both have room for all their columns.
    root.append(&crate::masonry::new(&boards, 2, 540));
    root.append(&ui::styled("Pick a player to see their breakdown.", &["dim-label", "caption"]));
    let focus = m.players.iter().find(|p| Some(p.steamid) == me).or(m.players.first());
    if let Some(p) = focus {
        panel.set_child(Some(&player_panel(p, &m, timeline.as_deref(), s.as_deref(), app)));
    }
    root.append(&panel);
    ui::page(&root, 1200).upcast()
}

/// `r` is one of `m`'s players.
fn player_panel(r: &PlayerReport, m: &StoredMatch, timeline: Option<&Timeline>, s: Option<&Summary>, app: &Rc<App>) -> gtk::Widget {
    let mine = s.filter(|s| s.steamid == r.steamid && s.matches.len() > 1);
    let values = Values::of([r]);
    let b = ui::vbox(12);
    // The ratings go under the name when they don't fit next to it.
    let head = adw::WrapBox::builder().child_spacing(8).line_spacing(4).margin_top(12).build();
    head.append(&ui::styled(&r.name, &["title-2"]));
    if let Some((rank, standing)) = r.rank.and_then(|rank| Some((rank, rank.standing_before()?))) {
        let premier = ui::hbox(6);
        premier.set_valign(gtk::Align::Center);
        let about = ui::standing_note(standing);
        premier.set_tooltip_text(Some(
            about.as_deref().unwrap_or("Rating going into the match, and what the game predicted for its result"),
        ));
        premier.append(&ui::standing_badge(standing));
        if let (Some(after), Some(change)) = (rank.after, rank.change()) {
            premier.append(&ui::styled("→", &["dim-label"]));
            premier.append(&ui::premier_badge(after));
            premier.append(&ui::premier_change(change));
        }
        head.append(&premier);
    }
    b.append(&head);
    b.append(&super::ai_review::section(app, m.id, r.steamid));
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
        for (part, value, weight) in rating.parts() {
            let tile: gtk::Widget = if part == Part::Swing {
                super::swing::tile(r, weight, m, timeline)
            } else {
                let note = ui::styled(&format!("{:.0}% of the rating", weight * 100.0), &["caption", "dim-label"]);
                let value = ui::rating_label(Some(f64::from(value)), &format!("{value:.2}"), &["value", "numeric"]);
                ui::tile_with(part.name(), &value, &note.upcast()).upcast()
            };
            ui::flow_add(&parts, &tile, 150);
        }
        g.add(&parts);
        b.append(&g);
    }
    if s.is_some_and(|s| s.steamid == r.steamid) {
        b.append(&super::gear::match_section(app, m.id, r.steamid));
    }
    let g = ui::group("Insights", None);
    g.add(&ui::insights_list(&r.insights.iter().collect::<Vec<_>>(), "No insights."));
    b.append(&g);
    match timeline.and_then(|t| cs2_analysis::economy::rounds(t, r.steamid)) {
        Some(rounds) => b.append(&super::economy::match_section(&rounds)),
        None if m.can_reanalyze => b.append(&super::resync_row(
            app,
            "Buys weren't recorded for this match",
            "It was saved before they were. A sync reads its demo again.",
        )),
        None => {}
    }

    let mut groups = Vec::new();
    for area in AREAS {
        let g = ui::group(ui::area_name(area), None);
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        list.add_css_class("boxed-list");
        // One match has no win rate, and its Premier rating is in the header.
        let per_match = |m: &&cs2_analysis::trends::Metric| m.key != "win_rate" && !m.is_standing();
        for metric in METRICS.iter().filter(|m| m.area == area).filter(per_match) {
            let row = adw::ActionRow::builder().title(metric.label).build();
            if metric.key == "impact"
                && let Some(button) = super::swing::impact_button(r, m, timeline)
            {
                // Before the numbers, which stay in line with the other rows'.
                row.add_suffix(&button);
                row.set_activatable_widget(Some(&button));
            }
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
    if let Some(t) = timeline {
        groups.push(clutches(&cs2_analysis::duels::clutches(t, r.steamid)).upcast());
    }
    let areas = crate::masonry::new(&groups, 3, 340);
    b.append(&areas);
    b.upcast()
}

/// The rounds the player was left alone in: how many they won, then each.
fn clutches(clutches: &[cs2_analysis::duels::Clutch]) -> adw::PreferencesGroup {
    use cs2_analysis::MatchResult;
    let g = ui::group("Clutches", None);
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    let won = clutches.iter().filter(|c| c.won).count();
    let row = adw::ActionRow::builder().title("Clutches won").subtitle("Rounds you were the last one alive").build();
    row.add_suffix(&ui::number(&format!("{won} of {}", clutches.len()), &["metric-value"]));
    list.append(&row);
    for c in clutches {
        let row = adw::ActionRow::builder().title(format!("Round {} · 1v{}", c.round, c.opponents)).build();
        let (word, result) = match (c.won, c.saved) {
            (true, _) => ("Won", MatchResult::Win),
            (false, true) => ("Saved", MatchResult::Tie),
            (false, false) => ("Lost", MatchResult::Loss),
        };
        row.add_suffix(&ui::number(&ui::plural(c.kills as usize, "kill", "kills"), &["caption", "dim-label"]));
        row.add_suffix(&ui::number(word, &[ui::result_class(result)]));
        list.append(&row);
    }
    g.add(&list);
    g
}
