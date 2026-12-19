//! Skills: a percentile per metric against a group of players, and the three
//! weakest skill areas with what to practise.

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_cli::skills::{FamilyScore, Score, verdict};

use crate::ui::{self, AREAS, fmt};
use crate::{App, LocalFuture, background, data};

const LAST: [usize; 4] = [5, 10, 20, 30];

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let steamid = app.require_player()?;
        let (group, last) = {
            let s = app.settings.borrow();
            (s.skills_group.clone(), s.skills_last)
        };
        let db = app.db.clone();
        let k = background(move || data::skills(&db, steamid, &group, last)).await?;
        let r = &k.report;

        let content = ui::vbox(6);
        content.append(&ui::styled("Skills", &["title-1"]));
        let mut about = format!(
            "Your last {} matches against {}: {} player-matches from {} matches. “Better than” counts the group's single matches you beat",
            r.recent, r.group.label, r.group_players, r.group_matches
        );
        if r.previous > 0 {
            about.push_str(&format!("; “before” is your {} matches before that", r.previous));
        }
        about.push('.');
        content.append(&ui::styled(&about, &["dim-label"]));

        let mut groups = k.groups.clone();
        if !groups.iter().any(|g| g.0 == r.group.id) {
            groups.insert(0, (r.group.id.clone(), r.group.label.clone(), r.group_players));
        }
        let names: Vec<String> = groups.iter().map(|g| format!("{} ({})", capital(&g.1), g.2)).collect();
        let selected = groups.iter().position(|g| g.0 == r.group.id).unwrap_or(0);
        let controls = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).margin_top(12).build();
        controls.add_css_class("boxed-list");
        let weak = Rc::downgrade(&app);
        controls.append(&ui::combo_row("Compare to", &names, selected, move |i| {
            if let Some(app) = weak.upgrade() {
                app.settings.borrow_mut().skills_group = groups[i].0.clone();
                app.settings.borrow().save();
                app.refresh("skills");
                app.refresh("overview");
            }
        }));
        let weak = Rc::downgrade(&app);
        let lasts: Vec<String> = LAST.iter().map(|n| format!("{n} matches")).collect();
        controls.append(&ui::combo_row("Your last", &lasts, LAST.iter().position(|&n| n == last).unwrap_or(1), move |i| {
            if let Some(app) = weak.upgrade() {
                app.settings.borrow_mut().skills_last = LAST[i];
                app.settings.borrow().save();
                app.refresh("skills");
            }
        }));
        content.append(&controls);

        if !r.scores.iter().any(|s| s.percentile.is_some()) {
            content.append(&ui::status("cs2a-skills-symbolic", "Not enough data in this group yet", "Pick another group, or import more matches."));
            return Ok(ui::page(&content, 1100).upcast());
        }

        content.append(&ui::section_title("Focus areas"));
        let focus = ui::flow();
        for f in r.families.iter().take(3) {
            ui::flow_add(&focus, &focus_card(f), 300);
        }
        content.append(&focus);
        let strengths: Vec<String> = r
            .families
            .iter()
            .rev()
            .filter(|f| f.percentile >= 50.0)
            .take(3)
            .map(|f| format!("<b>{}</b> (better than {:.0}%)", gtk::glib::markup_escape_text(f.family.title), f.percentile))
            .collect();
        if !strengths.is_empty() {
            let l = ui::styled("", &["dim-label"]);
            l.set_markup(&format!("Strengths: {}", strengths.join(" · ")));
            l.set_margin_top(6);
            content.append(&l);
        }

        for area in AREAS {
            let scores: Vec<&Score> = r.scores.iter().filter(|s| s.metric.area == area && s.you.is_some()).collect();
            if scores.is_empty() {
                continue;
            }
            content.append(&ui::section_title(ui::area_name(area)));
            let cards = ui::flow();
            for s in scores {
                ui::flow_add(&cards, &skill_card(s), 250);
            }
            content.append(&cards);
        }
        Ok(ui::page(&content, 1100).upcast())
    })
}

fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next().map(|f| f.to_uppercase().chain(c).collect()).unwrap_or_default()
}

fn title_row(title: &str, verdict_word: Option<&str>) -> gtk::Box {
    let row = ui::hbox(8);
    let t = ui::styled(title, &["heading"]);
    t.set_hexpand(true);
    row.append(&t);
    if let Some(v) = verdict_word {
        row.append(&ui::verdict(v));
    }
    row
}

fn skill_card(s: &Score) -> gtk::Box {
    let card = ui::card();
    card.append(&title_row(s.metric.label, s.percentile.map(verdict)));
    let values = ui::hbox(8);
    let v = ui::styled(&fmt(s.metric.unit, s.you), &["title-2", "numeric"]);
    v.set_hexpand(true);
    values.append(&v);
    let g = ui::styled(&format!("group {}", fmt(s.metric.unit, s.group_avg)), &["caption", "dim-label"]);
    g.set_valign(gtk::Align::Center);
    values.append(&g);
    card.append(&values);
    card.append(&ui::percentile_bar(s.percentile));
    let notes = ui::hbox(8);
    let better = ui::styled(
        &s.percentile.map_or("not enough group data".into(), |p| format!("Better than {p:.0}%")),
        &["caption", "dim-label"],
    );
    better.set_hexpand(true);
    notes.append(&better);
    if let (Some(now), Some(before)) = (s.percentile, s.previous_percentile) {
        let text = if (now - before).abs() < 5.0 {
            "≈ same as before".to_string()
        } else {
            format!("{} from {before:.0}%", if now > before { "▲ up" } else { "▼ down" })
        };
        notes.append(&ui::styled(&text, &["caption", "dim-label"]));
    }
    card.append(&notes);
    card
}

pub fn focus_card(f: &FamilyScore) -> gtk::Box {
    let card = ui::card();
    card.append(&title_row(f.family.title, Some(verdict(f.percentile))));
    let mut what = format!("{} Better than {:.0}%", f.family.what, f.percentile);
    if let Some(before) = f.previous_percentile {
        what.push_str(&format!(" (before: {before:.0}%)"));
    }
    what.push('.');
    card.append(&ui::styled(&what, &["dim-label"]));
    card.append(&ui::percentile_bar(Some(f.percentile)));
    for advice in f.family.advice {
        let row = ui::hbox(8);
        row.add_css_class("focus-advice");
        let dot = ui::styled("•", &["dim-label"]);
        dot.set_valign(gtk::Align::Start);
        dot.set_hexpand(false);
        row.append(&dot);
        let a = ui::label(advice);
        a.set_hexpand(true);
        row.append(&a);
        card.append(&row);
    }
    card
}
