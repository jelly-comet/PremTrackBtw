//! One match: both teams' scoreboards, and a breakdown of the player picked.

use std::rc::Rc;

use adw::prelude::*;
use cs2_analysis::duels::{CLUTCH_SIZES, Duels};
use cs2_analysis::metrics::USEFUL_BLIND_SECONDS;
use cs2_analysis::rating::Part;
use cs2_analysis::trends::METRICS;
use cs2_analysis::PlayerReport;
use cs2_analysis::timeline::Timeline;
use cs2_store::StoredMatch;
use gtk::glib;

use cs2_view::data::{self, Summary, Teams, Values, metric};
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

/// How much further from the one before a column that starts a group stands.
const GROUP_GAP: i32 = 14;
/// The width a scoreboard keeps for the name and the Steam button.
const NAME_MIN: i32 = 100;

/// A column of the scoreboards.
struct Column {
    name: String,
    /// What it means, where its name doesn't say.
    about: Option<String>,
    /// When a narrow scoreboard drops it: 1 goes first, 0 always stays.
    drop: usize,
    starts_group: bool,
    cell: Box<dyn Fn(&Line) -> gtk::Widget>,
}

impl Column {
    fn new(name: &str, about: &str, drop: usize, cell: impl Fn(&Line) -> gtk::Widget + 'static) -> Self {
        let about = (!about.is_empty()).then(|| about.to_owned());
        Column { name: name.to_owned(), about, drop, starts_group: false, cell: Box::new(cell) }
    }

    fn starting_group(self) -> Self {
        Column { starts_group: true, ..self }
    }
}

/// What the cells of a player's line are made from.
struct Line<'a> {
    r: &'a PlayerReport,
    values: Values,
    duels: DuelCounts,
}

/// A player's opening duels and clutches.
#[derive(Debug, PartialEq)]
struct DuelCounts {
    /// Opening duels won, minus those lost.
    first_kills: i32,
    /// Clutches won, 1v1 first.
    clutches: [i32; CLUTCH_SIZES],
}

/// The scoreboards' columns, with the Premier ratings if `premier`.
fn columns(premier: bool) -> Vec<Column> {
    let mut columns = Vec::new();
    if premier {
        columns.push(Column::new("Premier", "Premier rating going into the match", 0, |l| premier_cell(l.r)));
    }
    let flashed = format!("Enemies flashed, for at least {USEFUL_BLIND_SECONDS} seconds");
    let opened = "First kill difference: opening duels won, minus opening duels lost";
    let xhair = "Crosshair placement: how far from the head it is when an enemy comes into view";
    columns.extend([
        Column::new("K", "Kills", 0, |l| number(&l.r.stats.kills.to_string())),
        Column::new("D", "Deaths", 0, |l| number(&l.r.stats.deaths.to_string())),
        Column::new("A", "Assists", 4, |l| number(&l.r.stats.assists.to_string())),
        Column::new("K/D", "Kills per death", 4, |l| graded_value("kd", kills_per_death(l.r))),
        Column::new("ADR", "Average damage per round", 6, |l| graded(l, "adr")),
        Column::new("HS%", "Headshot kills: the share of kills that were headshots", 5, |l| graded(l, "hs_kills")),
        Column::new("S. Acc", "Spotted accuracy: shots that hit, of those fired with an enemy in view", 5, |l| {
            graded(l, "spotted_accuracy")
        }),
        Column::new("KAST", "Rounds with a kill, an assist, survived or traded", 4, |l| graded(l, "kast")),
        Column::new("Xhair", xhair, 5, |l| graded(l, "crosshair")),
        Column::new("TTD", "Time to damage", 5, |l| graded(l, "ttd")),
        Column::new("Rating", "", 0, |l| {
            right(ui::metric_label(metric("rating").expect("metric"), l.values.key("rating"), &["numeric"]))
        }),
        Column::new("EF", &flashed, 3, |l| count(l.r.metrics.utility.enemies_flashed_long as i32)).starting_group(),
        Column::new("FKD", opened, 3, |l| match l.duels.first_kills {
            0 => count(0),
            fkd => number(&format!("{fkd:+}").replace('-', "−")),
        }),
    ]);
    for size in (1..=CLUTCH_SIZES).rev() {
        let about = format!("Clutches won against {size}");
        let column = Column::new(&format!("1v{size}"), &about, 1, move |l| count(l.duels.clutches[size - 1]));
        columns.push(if size == CLUTCH_SIZES { column.starting_group() } else { column });
    }
    columns.extend([
        Column::new("5K", "Rounds with 5 kills", 2, |l| count(l.r.stats.multikill_5k)).starting_group(),
        Column::new("4K", "Rounds with 4 kills", 2, |l| count(l.r.stats.multikill_4k)),
        Column::new("3K", "Rounds with 3 kills", 2, |l| count(l.r.stats.multikill_3k)),
    ]);
    columns
}

/// The columns that go together in a narrow window, by index, the first to go first.
fn drop_groups(columns: &[Column]) -> Vec<Vec<usize>> {
    let last = columns.iter().map(|c| c.drop).max().unwrap_or(0);
    let group = |drop| columns.iter().enumerate().filter(|(_, c)| c.drop == drop).map(|(i, _)| i).collect();
    (1..=last).map(group).collect()
}

/// `label` as a column's cell: right-aligned, on one line.
fn right(label: gtk::Label) -> gtk::Widget {
    label.set_xalign(1.0);
    label.set_wrap(false);
    label.upcast()
}

fn number(text: &str) -> gtk::Widget {
    ui::number(text, &[]).upcast()
}

/// A count that is mostly 0: only the others stand out.
fn count(n: i32) -> gtk::Widget {
    ui::number(&n.to_string(), if n == 0 { &["dim-label"] } else { &[] }).upcast()
}

/// The player's `key` metric, in the colour of how good it is.
fn graded(l: &Line, key: &str) -> gtk::Widget {
    graded_value(key, l.values.key(key))
}

/// `value` as the `key` metric, in the colour of how good it is.
fn graded_value(key: &str, value: Option<f64>) -> gtk::Widget {
    right(ui::graded_label(metric(key).expect("metric"), value, &["numeric"]))
}

/// `r`'s K/D. Without a death it is their kills, as if they had died once:
/// the metric has no value then, which would read as if nothing was known.
fn kills_per_death(r: &PlayerReport) -> Option<f64> {
    let (kills, deaths) = (r.stats.kills, r.stats.deaths);
    (kills > 0 || deaths > 0).then(|| f64::from(kills) / f64::from(deaths.max(1)))
}

/// The rating the player went into the match with. In a box the column's
/// width, so the badge keeps its own width at the column's right edge, like
/// the numbers.
fn premier_cell(r: &PlayerReport) -> gtk::Widget {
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
    column.upcast()
}

/// `r`'s opening duels and clutches: as the Overview and the breakdown count
/// them, or as the demo's own statistics had them for a match without a
/// timeline. Those take a teamkill or a fall for an opening duel too.
fn duel_counts(r: &PlayerReport, timeline: Option<&Timeline>) -> DuelCounts {
    match timeline {
        Some(t) => {
            let d = Duels::of(t, r.steamid);
            DuelCounts {
                first_kills: d.opening_kills as i32 - d.opening_deaths as i32,
                clutches: d.clutches.map(|c| c.won as i32),
            }
        }
        None => {
            let s = &r.stats;
            DuelCounts {
                first_kills: s.opening_kills - s.opening_deaths,
                clutches: [s.clutch_1v1, s.clutch_1v2, s.clutch_1v3, s.clutch_1v4, s.clutch_1v5],
            }
        }
    }
}

/// A player's name, with a button to their Steam profile.
fn player_name(r: &PlayerReport) -> gtk::Box {
    let b = ui::hbox(4);
    b.append(&gtk::Label::builder().label(&r.name).xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build());
    let steam = ui::icon_button("prem-track-steam-symbolic", &format!("Open {}'s Steam profile", r.name));
    steam.add_css_class("profile-link");
    let uri = format!("https://steamcommunity.com/profiles/{}", r.steamid);
    steam.connect_clicked(move |button| ui::launch_uri(button, &uri));
    b.append(&steam);
    b
}

/// The average Premier rating going into the match, of the players that had one.
fn average_rating<'a>(players: impl IntoIterator<Item = &'a PlayerReport>) -> Option<i32> {
    let ratings: Vec<i32> = players.into_iter().filter_map(|p| p.rank?.premier_before()).collect();
    (!ratings.is_empty()).then(|| (ratings.iter().map(|r| f64::from(*r)).sum::<f64>() / ratings.len() as f64).round() as i32)
}

fn content(m: StoredMatch, sides: &Teams, timeline: Option<Timeline>, s: Option<Rc<Summary>>, app: &Rc<App>) -> gtk::Widget {
    let me = s.as_ref().map(|s| s.steamid);
    let match_average = average_rating(&m.players);
    let columns = columns(match_average.is_some());
    let sizes: Vec<gtk::SizeGroup> = columns.iter().map(|_| gtk::SizeGroup::new(gtk::SizeGroupMode::Horizontal)).collect();
    let drop = drop_groups(&columns);
    // The header and every line drop the same columns: they are as wide,
    // and the size groups make their columns as wide too.
    let line = |title: &gtk::Widget, cells: &[gtk::Widget], top: i32, bottom: i32| {
        for ((cell, size), column) in cells.iter().zip(&sizes).zip(&columns) {
            size.add_widget(cell);
            if column.starts_group {
                cell.set_margin_start(GROUP_GAP);
            }
        }
        let line = crate::layout::columns(title, cells, &drop, NAME_MIN, 10);
        line.set_margin_start(12);
        line.set_margin_end(12);
        line.set_margin_top(top);
        line.set_margin_bottom(bottom);
        line
    };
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
    let boards = ui::vbox(18);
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
        let headers: Vec<gtk::Widget> = columns
            .iter()
            .map(|c| {
                let l = ui::styled(&c.name, &["col-header"]);
                l.set_tooltip_text(c.about.as_deref());
                right(l)
            })
            .collect();
        let header = line(ui::styled("Player", &["col-header"]).upcast_ref(), &headers, 8, 4);
        // In a row of a list of its own, so the theme pads it like the
        // players' rows and it is exactly as wide.
        let header_list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
        header_list.add_css_class("board-header");
        header_list.append(&gtk::ListBoxRow::builder().child(&header).activatable(false).selectable(false).focusable(false).build());
        b.append(&header_list);
        for &r in &players {
            let l = Line { r, values: Values::of([r]), duels: duel_counts(r, timeline.as_deref()) };
            let cells: Vec<gtk::Widget> = columns.iter().map(|c| (c.cell)(&l)).collect();
            let line = line(player_name(r).upcast_ref(), &cells, 9, 9);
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
        boards.append(&b);
    }
    root.append(&boards);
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
        let total = ui::rating_markup(Some(f64::from(rating.rating)), &format!("{:.2}", rating.rating));
        g.set_title(&format!("Rating {total}"));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_narrow_scoreboard_drops_the_same_columns_with_and_without_premier() {
        for premier in [false, true] {
            let columns = columns(premier);
            let names: Vec<Vec<&str>> =
                drop_groups(&columns).iter().map(|group| group.iter().map(|&i| columns[i].name.as_str()).collect()).collect();
            assert_eq!(
                names,
                [
                    vec!["1v5", "1v4", "1v3", "1v2", "1v1"],
                    vec!["5K", "4K", "3K"],
                    vec!["EF", "FKD"],
                    vec!["A", "K/D", "KAST"],
                    vec!["HS%", "S. Acc", "Xhair", "TTD"],
                    vec!["ADR"],
                ]
            );
        }
    }

    fn report(steamid: u64, stats: cs2_analysis::stats::PlayerStats) -> PlayerReport {
        PlayerReport {
            steamid,
            name: String::new(),
            rounds_won: 3,
            rounds_lost: 0,
            result: cs2_analysis::MatchResult::Win,
            stats,
            metrics: Default::default(),
            insights: Vec::new(),
            rank: None,
            crosshair: None,
        }
    }

    #[test]
    fn a_player_without_a_death_has_a_kd() {
        let kd = |kills, deaths| kills_per_death(&report(1, cs2_analysis::stats::PlayerStats { kills, deaths, ..Default::default() }));
        assert_eq!(kd(6, 0), Some(6.0));
        assert_eq!(kd(0, 0), None);
        // Otherwise it is the metric.
        assert_eq!(kd(6, 3), Some(2.0));
        assert_eq!(kd(0, 3), Some(0.0));
    }

    #[test]
    fn a_teamkill_or_a_fall_is_no_opening_duel() {
        use cs2_analysis::timeline::{Death, RoundInfo, RoundPlayer};

        let (me, mate, enemy) = (1, 2, 3);
        let player = |steamid, side: &str| RoundPlayer { steamid, side: side.into(), ..Default::default() };
        let round = |number| RoundInfo {
            number,
            winner: "T".into(),
            players: vec![player(me, "T"), player(mate, "T"), player(enemy, "CT")],
            ..Default::default()
        };
        let death = |round, victim, side: &str, killer| Death {
            round,
            victim,
            victim_side: side.into(),
            killer,
            opening: true,
            teamkill: killer == Some(me) && victim == mate,
            ..Default::default()
        };
        let t = Timeline {
            rounds: vec![round(1), round(2), round(3)],
            deaths: vec![death(1, mate, "T", Some(me)), death(2, me, "T", None), death(3, enemy, "CT", Some(me))],
            ..Default::default()
        };
        let report = |steamid, opening_kills, opening_deaths| {
            report(steamid, cs2_analysis::stats::PlayerStats { opening_kills, opening_deaths, ..Default::default() })
        };
        // The demo's own statistics count the teamkill and the fall.
        let (mine, mates) = (report(me, 2, 2), report(mate, 0, 1));
        assert_eq!(duel_counts(&mine, Some(&t)).first_kills, 1);
        assert_eq!(duel_counts(&mates, Some(&t)).first_kills, 0);
        // Without a timeline they are all there is.
        assert_eq!(duel_counts(&mine, None).first_kills, 0);
        assert_eq!(duel_counts(&mates, None).first_kills, -1);
    }
}
