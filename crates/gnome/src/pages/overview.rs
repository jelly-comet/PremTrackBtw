//! Overview: headline numbers and focus areas for your last matches (as many
//! as the skill area pages count), ratings, what your latest match flagged,
//! and your recent matches.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::Verdict;
use cs2_analysis::duels::{CLUTCH_SIZES, Clutches, Duels};
use cs2_analysis::rank::{Rank, Standing};
use cs2_analysis::trends::{Better, Unit};
use cs2_cli::skills::Baseline;
use gtk::glib;

use super::areas;
use cs2_view::data::{self, metric};
use crate::ui::{self, date, map_name};
use crate::{App, LocalFuture};

/// Matches in the list at the bottom.
const RECENT: usize = 10;

const TILES: [&str; 11] = [
    "rating",
    "win_rate",
    "kd",
    "adr",
    "impact",
    "hs_kills",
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
        content.append(&ui::styled("Overview", &["title-1"]));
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

        let last = app.settings.borrow().last;
        let total = s.matches.len();
        let recent = total.min(last);
        let baseline = Baseline::of(total, last);
        let then = baseline.map(|b| (s.window(b.range().start, b.range().end), b.label()));
        let now = s.window(0, last);
        content.append(&ui::section_title(&format!("Your last {}", ui::plural(recent, "match", "matches"))));
        content.append(&areas::last_row(&app));
        let tiles = ui::flow();
        tiles.set_margin_top(6);
        if let Some(tile) = premier_tile(&s, last) {
            ui::flow_add(&tiles, &tile, 170);
        }
        for key in TILES {
            let m = metric(key).expect("known metric");
            if s.all.get(m).is_none() {
                continue;
            }
            let note: gtk::Widget = match &then {
                None => ui::styled("no earlier matches to compare", &["caption", "dim-label"]).upcast(),
                Some((then, against)) => {
                    let b = ui::hbox(4);
                    b.append(&ui::delta(m, now.get(m), then.get(m)));
                    b.append(&ui::styled(against, &["caption", "dim-label"]));
                    b.upcast()
                }
            };
            let value = ui::metric_label(m, now.get(m), &["value", "numeric"]);
            ui::flow_add(&tiles, &ui::tile_with(m.label, &value, &note), 170);
        }
        content.append(&tiles);

        let focus = adw::Bin::new();
        content.append(&focus);
        load_focus(&app, &focus, last);

        let duels = adw::Bin::new();
        content.append(&duels);
        load_duels(&app, &duels, &s, recent, baseline);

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
        g.add(&super::match_list(&s.matches[..s.matches.len().min(RECENT)]));
        content.append(&g);
        Ok(ui::page(&content, 1100).upcast())
    })
}

/// Where the latest Premier match left you: your rating and how it moved
/// over the rated ones among your last `last` matches, or what it takes to
/// get one.
fn premier_tile(s: &data::Summary, last: usize) -> Option<gtk::Box> {
    let standing = s.matches.iter().find_map(|m| m.standing)?;
    let ranks: Vec<Option<Rank>> = s.matches.iter().map(|m| m.m.report.rank).collect();
    let caption = |text: &str| ui::styled(text, &["caption", "dim-label"]).upcast::<gtk::Widget>();
    let note = match standing {
        Standing::Rated(now) => match premier_move(&ranks, last) {
            Some((then, played)) => {
                let diff = now - then;
                let (arrow, class) = match diff {
                    0 => ("≈", "dim-label"),
                    d if d > 0 => ("▲", "success"),
                    _ => ("▼", "error"),
                };
                let b = ui::hbox(4);
                b.append(&ui::styled(&format!("{arrow} {}", diff.abs()), &[class, "caption"]));
                b.append(&caption(&format!("over {}", ui::plural(played, "match", "matches"))));
                b.upcast()
            }
            None => caption("after your latest Premier match"),
        },
        Standing::Placed | Standing::Back => caption("Your rating shows with your next match"),
        Standing::Placement(wins) => {
            caption(&format!("{} to go for a rating", ui::plural((Rank::PLACEMENT_WINS - wins) as usize, "win", "wins")))
        }
        Standing::Expired => match ranks.iter().flatten().find_map(Rank::premier_this_season) {
            Some(was) => caption(&format!("was {was} · 1 win brings it back")),
            None => caption("1 win brings it back"),
        },
    };
    let badge = ui::standing_badge(standing);
    badge.set_tooltip_text(ui::standing_note(standing).as_deref());
    badge.set_halign(gtk::Align::Start);
    Some(ui::tile_with("Premier rating", &badge, &note))
}

/// The Premier rating your last `last` matches (newest first) started from,
/// and how many of them moved it. Only rated matches of this season count.
/// The start is the rating going into the oldest or, when that had none, the
/// one after it; the newest counts only when its result is in the rating.
fn premier_move(ranks: &[Option<Rank>], last: usize) -> Option<(i32, usize)> {
    let rated: Vec<Rank> = ranks.iter().take(last).flatten().filter(|r| r.premier_this_season().is_some()).copied().collect();
    // A newer rated match beyond these is what the tile shows, not these.
    let (newest, oldest) = (rated.first()?, rated.last()?);
    let (then, mut played) = match oldest.premier_before() {
        Some(before) => (before, rated.len()),
        None => (oldest.premier()?, rated.len() - 1),
    };
    if newest.after.is_none() {
        played = played.saturating_sub(1);
    }
    (played > 0).then_some((then, played))
}

/// The three weakest focus areas, each with a way to its skill area's page,
/// and the strongest.
fn load_focus(app: &Rc<App>, bin: &adw::Bin, last: usize) {
    let (bin, weak) = (bin.clone(), Rc::downgrade(app));
    glib::spawn_future_local(async move {
        let Some(app) = weak.upgrade() else { return };
        let Ok(report) = app.skills(last).await else { return };
        drop(app);
        if report.families.is_empty() {
            return;
        }
        let b = ui::vbox(6);
        b.append(&ui::section_title("Focus areas"));
        b.append(&ui::styled(
            &format!("Your last {} vs {}", ui::plural(report.recent, "match", "matches"), cs2_cli::skills::GROUP),
            &["dim-label"],
        ));
        let cards: Vec<gtk::Widget> = report
            .families
            .iter()
            .take(3)
            .map(|f| {
                let card = areas::focus_card(f, report.baseline);
                let page = areas::SkillPage::of(f.family.area);
                let open = gtk::Button::builder()
                    .label(format!("More on {}", page.title()))
                    .css_classes(["flat"])
                    .halign(gtk::Align::End)
                    .build();
                let weak = weak.clone();
                open.connect_clicked(move |_| {
                    if let Some(app) = weak.upgrade() {
                        app.show_tab(page.tab());
                    }
                });
                card.append(&open);
                card.upcast()
            })
            .collect();
        b.append(&crate::masonry::new(&cards, 3, 300));
        let strengths: Vec<String> = report
            .families
            .iter()
            .rev()
            .filter(|f| f.percentile >= 50.0)
            .take(3)
            .map(|f| format!("<b>{}</b> (better than {:.0}%)", glib::markup_escape_text(f.family.title), f.percentile))
            .collect();
        if !strengths.is_empty() {
            let l = ui::styled("", &["dim-label"]);
            l.set_markup(&format!("Strengths: {}", strengths.join(" · ")));
            l.set_margin_top(6);
            b.append(&l);
        }
        bin.set_child(Some(&b));
    });
}

/// Multikills, opening duels and clutches over your `recent` last matches,
/// next to the matches the tiles compare them with.
fn load_duels(app: &Rc<App>, bin: &adw::Bin, s: &Rc<data::Summary>, recent: usize, baseline: Option<Baseline>) {
    let (bin, weak, s) = (bin.downgrade(), Rc::downgrade(app), s.clone());
    glib::spawn_future_local(async move {
        let Some(app) = weak.upgrade() else { return };
        let read = app.duels(&s).await;
        drop(app);
        let Some(bin) = bin.upgrade() else { return };
        // Multikills come from the reports: they show without the timelines.
        let (per_match, failed) = match read {
            Ok(d) => (d, None),
            Err(e) => (Rc::new(Vec::new()), Some(e)),
        };
        let now = Window::of(&s, &per_match, 0..recent);
        let then = baseline.map(|b| Window::of(&s, &per_match, b.range()));

        let b = ui::vbox(6);
        b.append(&ui::section_title("Duels and clutches"));
        let mut caption = format!("Your last {}", ui::plural(recent, "match", "matches"));
        if let Some(baseline) = baseline {
            caption.push_str(&format!(", {}", baseline.label()));
        }
        b.append(&ui::styled(&caption, &["dim-label"]));
        if let Some(e) = failed {
            b.append(&ui::styled(&format!("Couldn't read your opening duels and clutches: {e:#}"), &["error"]));
        }
        let mut groups = vec![multikills(&now, then.as_ref()).upcast::<gtk::Widget>()];
        if now.duels.rounds > 0 {
            let then = then.as_ref().map(|w| &w.duels);
            groups.push(openings(&now.duels, then).upcast());
            groups.push(clutches(&now.duels, then).upcast());
        }
        b.append(&crate::masonry::new(&groups, 3, 300));
        bin.set_child(Some(&b));
    });
}

/// A run of matches: their multikills, from the reports, and their opening
/// duels and clutches, from the timelines.
struct Window {
    rounds: u32,
    /// Rounds with 2, 3, 4 and 5 kills.
    multikills: [u32; 4],
    duels: Duels,
}

impl Window {
    /// The matches `range` of the summary's, with `per_match` lined up with
    /// them (or empty, when it couldn't be read).
    fn of(s: &data::Summary, per_match: &[Duels], range: std::ops::Range<usize>) -> Self {
        let (mut rounds, mut multikills) = (0, [0; 4]);
        for st in s.matches[range.clone()].iter().map(|r| &r.m.report.stats) {
            rounds += st.rounds_played as u32;
            for (n, k) in multikills.iter_mut().zip([st.multikill_2k, st.multikill_3k, st.multikill_4k, st.multikill_5k]) {
                *n += k as u32;
            }
        }
        Window { rounds, multikills, duels: per_match.get(range).unwrap_or_default().iter().sum() }
    }
}

/// `part` as a share of `of`, 0–100.
fn share(part: u32, of: u32) -> Option<f64> {
    (of > 0).then(|| 100.0 * f64::from(part) / f64::from(of))
}

/// A row with `value` of `now` at the end and, under it, how it moved from `then`.
fn stat_row<T>(
    title: &str,
    subtitle: &str,
    unit: Unit,
    now: &T,
    then: Option<&T>,
    value: impl Fn(&T) -> Option<f64>,
) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(ui::escape(title).as_str()).subtitle(ui::escape(subtitle).as_str()).build();
    let end = ui::vbox(0);
    end.set_valign(gtk::Align::Center);
    end.append(&ui::number(&ui::fmt(unit, value(now)), &["metric-value"]));
    if let Some(then) = then {
        let d = ui::delta_in(unit, Better::Higher, value(now), value(then));
        d.set_xalign(1.0);
        end.append(&d);
    }
    row.add_suffix(&end);
    row
}

fn multikills(now: &Window, then: Option<&Window>) -> adw::PreferencesGroup {
    let g = ui::group("Multikills", Some("Share of your rounds with that many kills"));
    for (i, name) in ["2 kills", "3 kills", "4 kills", "Aces"].into_iter().enumerate() {
        let subtitle = ui::plural(now.multikills[i] as usize, "round", "rounds");
        g.add(&stat_row(name, &subtitle, Unit::Percent, now, then, |w| share(w.multikills[i], w.rounds)));
    }
    let any = |w: &Window| w.multikills.iter().sum::<u32>();
    let subtitle = format!("{} of {}", ui::plural(any(now) as usize, "round", "rounds"), now.rounds);
    g.add(&stat_row("2 or more", &subtitle, Unit::Percent, now, then, |w| share(any(w), w.rounds)));
    g
}

fn openings(now: &Duels, then: Option<&Duels>) -> adw::PreferencesGroup {
    let g = ui::group("Opening duels", Some("The first kill of each round"));
    type Part = fn(&Duels) -> (u32, u32);
    let rows: [(&str, &str, Part); 5] = [
        ("In the opening duel", "rounds", |d| (d.opening_kills + d.opening_deaths, d.rounds)),
        ("Won", "opening duels", |d| (d.opening_kills, d.opening_kills + d.opening_deaths)),
        ("Traded when you die first", "opening deaths", |d| (d.opening_deaths_traded, d.opening_deaths)),
        ("Round won after your opening kill", "opening kills", |d| (d.won_after_opening_kill, d.opening_kills)),
        ("Round won after you die first", "opening deaths", |d| (d.won_after_opening_death, d.opening_deaths)),
    ];
    for (title, of, part) in rows {
        let (n, d) = part(now);
        g.add(&stat_row(title, &format!("{n} of {d} {of}"), Unit::Percent, now, then, |x| {
            let (n, d) = part(x);
            share(n, d)
        }));
    }
    g
}

fn clutches(now: &Duels, then: Option<&Duels>) -> adw::PreferencesGroup {
    let g = ui::group("Clutches", Some("Rounds you were the last one alive"));
    let toggles = adw::ToggleGroup::builder().halign(gtk::Align::Start).margin_bottom(6).build();
    let stack = gtk::Stack::builder().vhomogeneous(false).build();
    let sizes = (1..=CLUTCH_SIZES).map(|size| {
        let label = if size == CLUTCH_SIZES { format!("1v{size}+") } else { format!("1v{size}") };
        (label, now.clutches[size - 1], then.map(|t| t.clutches[size - 1]))
    });
    let all = ("All".to_string(), now.all_clutches(), then.map(Duels::all_clutches));
    for (label, now, then) in std::iter::once(all).chain(sizes) {
        let tooltip = ui::plural(now.played as usize, "clutch", "clutches");
        toggles.add(adw::Toggle::builder().name(&label).label(&label).tooltip(tooltip).build());
        stack.add_named(&clutch_list(now, then), Some(&label));
    }
    let shown = stack.clone();
    toggles.connect_active_name_notify(move |t| {
        if let Some(name) = t.active_name() {
            shown.set_visible_child_name(&name);
        }
    });
    g.add(&toggles);
    g.add(&stack);
    g
}

fn clutch_list(now: Clutches, then: Option<Clutches>) -> gtk::ListBox {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    let then = then.as_ref();
    let won = format!("{} of {}", now.won, ui::plural(now.played as usize, "clutch", "clutches"));
    list.append(&stat_row("Won", &won, Unit::Percent, &now, then, |c| share(c.won, c.played)));
    let saved = format!("Lived through {} of {} lost", now.saved, now.lost());
    list.append(&stat_row("Saved", &saved, Unit::Percent, &now, then, |c| share(c.saved, c.lost())));
    let kills = ui::plural(now.kills as usize, "kill", "kills");
    list.append(&stat_row("Kills per clutch", &kills, Unit::Number, &now, then, |c| {
        (c.played > 0).then(|| f64::from(c.kills) / f64::from(c.played))
    }));
    list
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rated(before: i32, after: Option<i32>) -> Option<Rank> {
        Some(Rank { kind: Rank::PREMIER, before, after, ..Default::default() })
    }

    #[test]
    fn premier_move_counts_rated_matches_only() {
        // Matches without a rating in between don't count.
        let ranks = [rated(15100, Some(15200)), None, None, rated(15000, Some(15100))];
        assert_eq!(premier_move(&ranks, 10), Some((15000, 2)));
        // Only your last `last`.
        assert_eq!(premier_move(&ranks, 3), Some((15100, 1)));
        // A placement match is where the rating starts.
        let placed = [rated(5100, Some(5200)), rated(0, Some(5100))];
        assert_eq!(premier_move(&placed, 10), Some((5100, 1)));
        assert_eq!(premier_move(&placed[1..], 10), None);
        // A newest match with no result in the rating moved nothing.
        assert_eq!(premier_move(&[rated(15000, None)], 10), None);
        assert_eq!(premier_move(&[rated(15100, None), rated(15000, Some(15100))], 10), Some((15000, 1)));
        // Last season's ratings are no start to count from.
        let past = rated(20000, Some(20300)).map(|r| Rank { earlier_season: true, ..r });
        assert_eq!(premier_move(&[rated(12000, Some(12300)), None, past], 10), Some((12000, 1)));
        assert_eq!(premier_move(&[None, past, past], 10), None);
        // The latest rated match is older than your last `last`.
        assert_eq!(premier_move(&[None, None, rated(15000, Some(15100))], 2), None);
    }
}
