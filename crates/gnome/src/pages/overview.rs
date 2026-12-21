//! Overview: headline numbers and focus areas for your last matches (as many
//! as the skill area pages count), ratings, what your latest match flagged,
//! and your recent matches.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::Verdict;
use cs2_analysis::rank::Rank;
use cs2_cli::skills::Baseline;
use gtk::glib;

use super::areas;
use crate::data::{self, metric};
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
    "head_hits",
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
        content.append(&ui::styled(&s.name, &["title-1"]));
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
        let previous;
        let baseline = match Baseline::of(total, last) {
            None => None,
            Some(b @ Baseline::Previous(n)) => {
                previous = s.window(n, 2 * n);
                Some((&previous, b.label()))
            }
            Some(b @ Baseline::All(_)) => Some((&s.all, b.label())),
        };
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
            let note: gtk::Widget = match &baseline {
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

/// The Premier rating after the latest Premier match, and how it moved over
/// the rated ones among your last `last` matches.
fn premier_tile(s: &data::Summary, last: usize) -> Option<gtk::Box> {
    let ranks: Vec<Option<Rank>> = s.matches.iter().map(|m| m.m.report.rank).collect();
    let now = ranks.iter().flatten().find_map(Rank::premier)?;
    let note = match premier_move(&ranks, last) {
        Some((then, played)) => {
            let diff = now - then;
            let (arrow, class) = match diff {
                0 => ("≈", "dim-label"),
                d if d > 0 => ("▲", "success"),
                _ => ("▼", "error"),
            };
            let b = ui::hbox(4);
            b.append(&ui::styled(&format!("{arrow} {}", diff.abs()), &[class, "caption"]));
            b.append(&ui::styled(&format!("over {}", ui::plural(played, "match", "matches")), &["caption", "dim-label"]));
            b.upcast::<gtk::Widget>()
        }
        None => ui::styled("after your latest Premier match", &["caption", "dim-label"]).upcast(),
    };
    let badge = ui::premier_badge(now);
    badge.set_halign(gtk::Align::Start);
    Some(ui::tile_with("Premier rating", &badge, &note))
}

/// The Premier rating your last `last` matches (newest first) started from,
/// and how many of them moved it. Only rated matches count. The start is the
/// rating going into the oldest or, when that was a placement match, the one
/// after it; the newest counts only when its result is in the rating.
fn premier_move(ranks: &[Option<Rank>], last: usize) -> Option<(i32, usize)> {
    let rated: Vec<Rank> =
        ranks.iter().take(last).flatten().filter(|r| r.premier().is_some()).copied().collect();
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

#[cfg(test)]
mod tests {
    use super::*;

    fn rated(before: i32, after: Option<i32>) -> Option<Rank> {
        Some(Rank { kind: Rank::PREMIER, before, after, wins: 0 })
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
        // The latest rated match is older than your last `last`.
        assert_eq!(premier_move(&[None, None, rated(15000, Some(15100))], 2), None);
    }
}
