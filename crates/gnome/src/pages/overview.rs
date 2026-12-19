//! Overview: headline numbers for your last 10 matches, focus areas, Leetify
//! ratings, what your latest match flagged, and your recent matches.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::Verdict;
use gtk::glib;

use crate::data::{self, metric};
use crate::ui::{self, date, fmt, map_name};
use crate::{App, LocalFuture, background};

const TILES: [&str; 10] = [
    "win_rate",
    "kd",
    "adr",
    "leetify_rating",
    "head_hits",
    "crosshair",
    "ttd",
    "leetify_counter_strafing",
    "moving_first_shots",
    "utility_damage",
];

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        let Some(latest) = s.matches.first() else {
            return Ok(ui::status(
                "applications-games-symbolic",
                "No matches yet",
                "Run <tt>cs2a fetch</tt> or <tt>cs2a import</tt> to add your matches, then reload.",
            ));
        };
        let content = ui::vbox(6);
        content.append(&ui::styled(&s.name, &["title-1"]));
        content.append(&ui::styled(
            &format!(
                "{} matches saved · last played {} on {}",
                s.matches.len(),
                date(latest.m.played_at),
                map_name(&latest.m.map)
            ),
            &["dim-label"],
        ));

        let recent = s.matches.len().min(10);
        let before = s.matches.len().saturating_sub(10).min(10);
        content.append(&ui::section_title(&format!("Your last {recent} matches")));
        let tiles = ui::flow();
        for key in TILES {
            let m = metric(key).expect("known metric");
            if s.all.get(m).is_none() {
                continue;
            }
            let note: gtk::Widget = if before == 0 {
                ui::styled("no earlier matches to compare", &["caption", "dim-label"]).upcast()
            } else {
                let b = ui::hbox(4);
                b.append(&ui::delta(m, s.last10.get(m), s.previous10.get(m)));
                b.append(&ui::styled(&format!("vs previous {before}"), &["caption", "dim-label"]));
                b.upcast()
            };
            ui::flow_add(&tiles, &ui::tile(m.label, &fmt(m.unit, s.last10.get(m)), &note), 170);
        }
        content.append(&tiles);

        let focus = adw::Bin::new();
        content.append(&focus);
        load_focus(&app, &focus, s.steamid);
        let leetify = adw::Bin::new();
        content.append(&leetify);
        load_leetify(&app, &leetify, s.steamid);

        let insights = &latest.m.report.insights;
        let pick = |v| insights.iter().filter(|i| i.verdict == v).collect::<Vec<_>>();
        let columns = ui::flow();
        columns.set_max_children_per_line(2);
        columns.set_margin_top(12);
        for (title, verdict, empty) in [
            ("To work on", Verdict::Improve, "Nothing flagged in your latest match."),
            ("Strengths", Verdict::Strength, "No standout strengths flagged."),
        ] {
            let g = ui::group(title, Some("Your latest match"));
            g.add(&ui::insights_list(&pick(verdict), empty));
            ui::flow_add(&columns, &g, 340);
        }
        content.append(&columns);

        let weak = Rc::downgrade(&app);
        content.append(&ui::section_header("Recent matches", "All matches", move || {
            if let Some(app) = weak.upgrade() {
                app.show_tab("matches");
            }
        }));
        let g = ui::group("", None);
        g.add(&super::match_list(&app, &s.matches[..recent]));
        content.append(&g);
        Ok(ui::page(&content, 1100).upcast())
    })
}

/// The three weakest skill areas, against the group picked on Skills.
fn load_focus(app: &Rc<App>, bin: &adw::Bin, steamid: u64) {
    let (db, group) = (app.db.clone(), app.settings.borrow().skills_group.clone());
    let (bin, weak) = (bin.clone(), Rc::downgrade(app));
    glib::spawn_future_local(async move {
        let Ok(k) = background(move || data::skills(&db, steamid, &group, 10)).await else { return };
        if k.report.families.is_empty() {
            return;
        }
        let b = ui::vbox(6);
        b.append(&ui::section_header("Focus areas", "All skills", move || {
            if let Some(app) = weak.upgrade() {
                app.show_tab("skills");
            }
        }));
        b.append(&ui::styled(
            &format!("Your last {} matches vs {}", k.report.recent, k.report.group.label),
            &["dim-label"],
        ));
        let cards = ui::flow();
        for f in k.report.families.iter().take(3) {
            ui::flow_add(&cards, &super::skills::focus_card(f), 300);
        }
        b.append(&cards);
        bin.set_child(Some(&b));
    });
}

/// Leetify's overall ratings, when there's an API key.
fn load_leetify(app: &Rc<App>, bin: &adw::Bin, steamid: u64) {
    let (bin, app) = (bin.clone(), app.clone());
    glib::spawn_future_local(async move {
        let profile = match app.leetify(steamid).await {
            Ok(p) => p,
            Err(e) => {
                let l = ui::styled(&format!("Leetify: {e:#}"), &["dim-label", "caption"]);
                l.set_margin_top(12);
                bin.set_child(Some(&l));
                return;
            }
        };
        let Some(p) = profile.as_ref() else { return };
        let b = ui::vbox(6);
        let weak = Rc::downgrade(&app);
        b.append(&ui::section_header("Leetify", "Profile", move || {
            if let Some(app) = weak.upgrade() {
                app.open_uri(&format!("https://leetify.com/app/profile/{steamid}"));
            }
        }));
        let rating = |k: &str| p.rating.get(k).copied().flatten();
        let rank = |k: &str| p.ranks.get(k).and_then(|v| v.as_f64());
        let score = |v: Option<f64>| v.map_or("–".into(), |v| format!("{v:.0}"));
        let pct = |v: Option<f64>| ui::signed(v.map(|v| v * 100.0));
        let note = |t: &str| ui::styled(t, &["caption", "dim-label"]).upcast::<gtk::Widget>();
        let tiles = ui::flow();
        let mut items = vec![
            ("Leetify rating", ui::signed(rank("leetify")), "average per match"),
            ("Aim", score(rating("aim")), "rating, 0–100"),
            ("Positioning", score(rating("positioning")), "rating, 0–100"),
            ("Utility", score(rating("utility")), "rating, 0–100"),
            ("Clutching", pct(rating("clutch")), "rating"),
            ("Opening duels", pct(rating("opening")), "rating"),
        ];
        if let Some(premier) = rank("premier").filter(|&p| p > 0.0) {
            items.push(("Premier", format!("{premier:.0}"), "current rating"));
        }
        for (title, value, hint) in items {
            ui::flow_add(&tiles, &ui::tile(title, &value, &note(hint)), 170);
        }
        b.append(&tiles);
        b.append(&ui::styled("Data provided by Leetify.", &["caption", "dim-label"]));
        bin.set_child(Some(&b));
    });
}
