//! Weapons: your numbers with every gun, and how you control the recoil of
//! the automatic ones: your average spray drawn over the gun's pattern.

use std::cell::RefCell;
use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::guns::{Trace, WeaponStats};
use cs2_analysis::weapons::{display_name, magazine};
use gtk::{cairo, gdk};

use crate::chart::{accent, set};
use crate::data::{self, Weapons};
use crate::ui::{self, plural};
use crate::{App, LocalFuture, background};

/// Guns fired fewer times than this are left out of the table.
const MIN_SHOTS: u32 = 20;
/// A bullet of your spray is drawn once this many of your sprays reached it.
const MIN_SPRAYS: u32 = 3;
/// A bullet of a gun's pattern is drawn once this many hits measured it.
/// Recoil varies only a little from spray to spray, so one will do: the
/// late bullets of a spray seldom hit.
const MIN_HITS: u32 = 1;
/// A gun's spray is offered once this many of your sprays with it are in.
const MIN_GUN_SPRAYS: u32 = 5;
/// The sprays shown when none were picked yet, those there are of.
const DEFAULT_SPRAYS: [&str; 3] = ["ak47", "m4a1", "m4a1_silencer"];
/// The gun's pattern keeps this colour; your spray has the accent colour.
/// The pattern's line; yours is in the accent colour.
fn pattern_color() -> gdk::RGBA {
    gdk::RGBA::new(0.902, 0.380, 0.0, 1.0)
}

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        if s.matches.is_empty() {
            return Ok(super::no_matches("prem-track-weapons-symbolic", s.other_modes));
        }
        let (db, steamid) = (app.db.clone(), s.steamid);
        let w = background(move || data::weapons(&db, steamid)).await?;
        let content = ui::vbox(6);
        content.append(&ui::styled("Weapons", &["title-1"]));
        content.append(&ui::styled(
            &format!(
                "Your numbers with every gun over {}, and how you control the recoil of the automatic ones.",
                plural(w.matches, "match", "matches")
            ),
            &["dim-label"],
        ));
        super::append_missing(&content, &app, w.missing, "weapon numbers");

        let guns: Vec<&WeaponStats> = w.weapons.iter().filter(|g| g.shots >= MIN_SHOTS || g.kills > 0).collect();
        if guns.is_empty() {
            let none = ui::styled("No weapon numbers recorded in your matches yet.", &["dim-label"]);
            none.set_margin_top(18);
            content.append(&none);
            return Ok(ui::page(&content, 1100).upcast());
        }
        content.append(&ui::section_title("Every gun"));
        let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).margin_top(6).build();
        list.add_css_class("boxed-list");
        for g in guns {
            list.append(&gun_row(g));
        }
        content.append(&list);
        let hits = ui::styled(
            "Headshot kills is the share of kills that were headshots; head, chest, stomach, arms and legs are shares of the bullets that hit.",
            &["caption", "dim-label"],
        );
        hits.set_max_width_chars(-1);
        hits.set_margin_top(6);
        content.append(&hits);

        content.append(&recoil(&app, Rc::new(w)));
        Ok(ui::page(&content, 1100).upcast())
    })
}

fn pct(part: u32, whole: u32) -> String {
    if whole == 0 { "–".into() } else { format!("{:.0}%", 100.0 * part as f64 / whole as f64) }
}

/// One gun: its kills and shots, then how they landed. A narrow list drops
/// where the bullets hit first, then damage.
fn gun_row(g: &WeaponStats) -> gtk::ListBoxRow {
    let title = ui::vbox(2);
    title.set_valign(gtk::Align::Center);
    title.append(&ui::label(&display_name(&g.weapon)));
    title.append(&ui::styled(&format!("{} shots · {} hits", g.shots, g.hits), &["caption", "dim-label"]));
    let body = g.body.total();
    let mut columns = Vec::new();
    for (label, number) in [
        ("Kills", g.kills.to_string()),
        ("HS kills", pct(g.headshot_kills, g.kills)),
        ("Accuracy", pct(g.hits, g.shots)),
        ("Damage", g.damage.to_string()),
        ("Head", pct(g.body.head, body)),
        ("Chest", pct(g.body.chest, body)),
        ("Stomach", pct(g.body.stomach, body)),
        ("Arms", pct(g.body.arms, body)),
        ("Legs", pct(g.body.legs, body)),
    ] {
        let column = ui::vbox(0);
        column.set_valign(gtk::Align::Center);
        column.set_size_request(58, -1);
        for l in [ui::number(&number, &["metric-value"]), ui::styled(label, &["caption", "dim-label"])] {
            l.set_xalign(1.0);
            l.set_wrap(false);
            column.append(&l);
        }
        columns.push(column);
    }
    ui::number_row(&title, &columns, &[&[5, 6, 7, 8], &[4], &[3]], 120)
}

/// Your sprays over the guns' patterns, for the guns picked.
fn recoil(app: &Rc<App>, w: Rc<Weapons>) -> gtk::Widget {
    let content = ui::vbox(6);
    content.append(&ui::section_title("Recoil control"));
    let about = ui::styled(
        "Both lines are mouse movement from the first bullet, at the top. The pattern is the movement that cancels the gun's recoil, \
         measured from every hit in your saved matches; your spray is how you moved your mouse through your sprays, on average. \
         Where the two lines cover each other, each bullet went where the first one did.",
        &["dim-label"],
    );
    about.set_max_width_chars(-1);
    content.append(&about);

    let offered: Vec<&Trace> = w
        .sprays
        .iter()
        .filter(|t| t.sprays() >= MIN_GUN_SPRAYS && w.patterns.iter().any(|p| p.weapon == t.weapon))
        .collect();
    if offered.is_empty() {
        content.append(&ui::styled("Not enough sprays with automatic guns recorded yet.", &["dim-label"]));
        return content.upcast();
    }
    let saved = app.settings.borrow().weapons_sprays.clone();
    let wanted: Vec<String> = if saved.is_empty() { DEFAULT_SPRAYS.iter().map(|s| s.to_string()).collect() } else { saved };
    let mut picked: Vec<String> = offered.iter().filter(|t| wanted.contains(&t.weapon)).map(|t| t.weapon.clone()).collect();
    if picked.is_empty() {
        picked = offered.iter().take(DEFAULT_SPRAYS.len()).map(|t| t.weapon.clone()).collect();
    }
    let picked = Rc::new(RefCell::new(picked));

    let toggles = gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .column_spacing(6)
        .row_spacing(6)
        .max_children_per_line(12)
        .margin_top(6)
        .build();
    let charts = ui::flow();
    charts.set_max_children_per_line(3);
    charts.set_margin_top(6);
    let fill = {
        let (charts, w, picked) = (charts.clone(), w.clone(), picked.clone());
        move || {
            charts.remove_all();
            for t in w.sprays.iter().filter(|t| picked.borrow().contains(&t.weapon)) {
                let Some(pattern) = w.patterns.iter().find(|p| p.weapon == t.weapon) else { continue };
                ui::flow_add(&charts, &spray_card(t, pattern), 280);
            }
        }
    };
    let fill = Rc::new(fill);
    for t in &offered {
        let toggle = gtk::ToggleButton::builder()
            .label(display_name(&t.weapon))
            .active(picked.borrow().contains(&t.weapon))
            .tooltip_text(plural(t.sprays() as usize, "spray", "sprays"))
            .build();
        let (weapon, picked, fill, weak) = (t.weapon.clone(), picked.clone(), fill.clone(), Rc::downgrade(app));
        toggle.connect_toggled(move |b| {
            {
                let mut p = picked.borrow_mut();
                p.retain(|w| *w != weapon);
                if b.is_active() {
                    p.push(weapon.clone());
                }
            }
            fill();
            if let Some(app) = weak.upgrade() {
                app.settings.borrow_mut().weapons_sprays = picked.borrow().clone();
                app.settings.borrow().save();
            }
        });
        toggles.append(&toggle);
    }
    content.append(&toggles);
    content.append(&charts);
    fill();
    content.upcast()
}

/// One bullet's point on the chart: how far the mouse moved from the
/// first bullet, in degrees, right and down positive.
type Spot = (f64, f64);

/// A trace's mean per bullet, up to the end of the gun's magazine.
fn spots(trace: &Trace, min: u32, spot: impl Fn(f32, f32) -> Spot) -> Vec<Option<Spot>> {
    (0..magazine(&trace.weapon)).map(|i| trace.mean(i, min).map(|(p, y)| spot(p, y))).collect()
}

/// The mouse movement that cancels the gun's recoil: the bullets fly off
/// along the view plus the punch, so the aim has to move by minus the punch
/// (the game's pitch grows downwards and its yaw leftwards). A bullet
/// without a hit leaves a gap, which the line bridges.
fn pattern_spots(pattern: &Trace) -> Vec<Option<Spot>> {
    spots(pattern, MIN_HITS, |p, y| (y as f64, -p as f64))
}

/// How your mouse moved through your sprays, on average, up to the first
/// bullet too few of them reached (fewer still reach every later one): a
/// few late bullets on their own say little.
fn your_spots(yours: &Trace) -> Vec<Option<Spot>> {
    spots(yours, MIN_SPRAYS, |p, y| (-y as f64, p as f64))
}

/// How far your aim was from the pattern, on average over the
/// bullets after the first that both have, and over how many bullets.
fn average_miss(you: &[Option<Spot>], pattern: &[Option<Spot>]) -> Option<(f64, usize)> {
    let misses: Vec<f64> = you
        .iter()
        .zip(pattern)
        .skip(1)
        .filter_map(|(a, b)| Some((a.as_ref()?, b.as_ref()?)))
        .map(|(a, b)| (a.0 - b.0).hypot(a.1 - b.1))
        .collect();
    (!misses.is_empty()).then(|| (misses.iter().sum::<f64>() / misses.len() as f64, misses.len()))
}

fn spray_card(yours: &Trace, pattern: &Trace) -> gtk::Box {
    let card = ui::card();
    let top = ui::hbox(12);
    let weapon = display_name(&yours.weapon);
    let name = ui::styled(&weapon, &["heading"]);
    name.set_hexpand(true);
    top.append(&name);
    top.append(&legend());
    card.append(&top);

    let (you, pat) = (your_spots(yours), pattern_spots(pattern));
    let note = match average_miss(&you, &pat) {
        Some((miss, bullets)) => format!(
            "{} · {miss:.1}° off the pattern on average over {}",
            plural(yours.sprays() as usize, "spray", "sprays"),
            plural(bullets, "bullet", "bullets")
        ),
        None => plural(yours.sprays() as usize, "spray", "sprays"),
    };
    card.append(&crate::layout::square(&chart(&weapon, you, pat), 220, 360));
    let note = ui::styled(&note, &["caption", "dim-label"]);
    note.set_max_width_chars(-1);
    card.append(&note);
    card
}

fn legend() -> gtk::Box {
    let b = ui::hbox(10);
    for (label, color) in [("You", accent as fn() -> gdk::RGBA), ("Pattern", pattern_color)] {
        let swatch = gtk::DrawingArea::builder().content_width(14).content_height(4).valign(gtk::Align::Center).build();
        swatch.set_draw_func(move |_, cr, w, h| {
            set(cr, &color(), 1.0);
            cr.rectangle(0.0, 0.0, w as f64, h as f64);
            let _ = cr.fill();
        });
        let item = ui::hbox(4);
        item.append(&swatch);
        item.append(&ui::styled(label, &["caption"]));
        b.append(&item);
    }
    b
}

/// The two sprays at one scale, the first bullet at the top middle, as
/// the mouse moves.
fn chart(weapon: &str, you: Vec<Option<Spot>>, pattern: Vec<Option<Spot>>) -> gtk::DrawingArea {
    let area = gtk::DrawingArea::builder().hexpand(true).vexpand(true).has_tooltip(true).build();
    area.update_property(&[gtk::accessible::Property::Label(&format!("{weapon}: your average spray over the gun's recoil pattern"))]);
    let data = Rc::new((you, pattern));
    let d = data.clone();
    area.set_draw_func(move |area, cr, w, h| {
        let (you, pattern) = (&d.0, &d.1);
        let (w, h) = (w as f64, h as f64);
        let to_screen = frame(you, pattern, w, h);
        let fg = area.color();
        // The first bullet's point, where every bullet of a perfect spray goes.
        let (ox, _) = to_screen((0.0, 0.0));
        set(cr, &fg, 0.15);
        cr.set_line_width(1.0);
        cr.move_to(ox.round() + 0.5, 0.0);
        cr.line_to(ox.round() + 0.5, h);
        let _ = cr.stroke();
        cr.set_line_width(2.0);
        cr.set_line_join(cairo::LineJoin::Round);
        for (spots, color) in [(pattern, pattern_color()), (you, accent())] {
            set(cr, &color, 0.9);
            // A gap is bridged: with no current point, line_to starts the line.
            for s in spots.iter().flatten() {
                let (x, y) = to_screen(*s);
                cr.line_to(x, y);
            }
            let _ = cr.stroke();
            for s in spots.iter().flatten() {
                let (x, y) = to_screen(*s);
                // Each dot on its own: an arc joins the path's last point with a line.
                cr.new_sub_path();
                cr.arc(x, y, 2.5, 0.0, std::f64::consts::TAU);
                let _ = cr.fill();
            }
        }
    });
    area.connect_query_tooltip(move |area, px, py, _, tooltip| {
        let (w, h) = (area.width() as f64, area.height() as f64);
        let (you, pattern) = (&data.0, &data.1);
        let to_screen = frame(you, pattern, w, h);
        let near = |spots: &[Option<Spot>]| {
            spots
                .iter()
                .enumerate()
                .filter_map(|(i, s)| {
                    let (x, y) = to_screen((*s)?);
                    Some((i, (x - px as f64).hypot(y - py as f64)))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
        };
        let best = [near(you), near(pattern)].into_iter().flatten().min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, _)) = best.filter(|b| b.1 <= 12.0) else { return false };
        let mut text = format!("Bullet {}", i + 1);
        if let (Some(a), Some(b)) = (you[i], pattern[i]) {
            text.push_str(&format!("\nYou: {:.1}° off the pattern", (a.0 - b.0).hypot(a.1 - b.1)));
        }
        tooltip.set_text(Some(&text));
        true
    });
    area
}

/// Degrees to pixels, one scale for both axes so the shapes stay true:
/// the first bullet sits at the top middle, with room for every point.
fn frame(you: &[Option<Spot>], pattern: &[Option<Spot>], w: f64, h: f64) -> impl Fn(Spot) -> (f64, f64) {
    const PAD: f64 = 16.0;
    let spots: Vec<&Spot> = you.iter().chain(pattern).flatten().collect();
    let side = spots.iter().map(|s| s.0.abs()).fold(1.0, f64::max);
    let down = spots.iter().map(|s| s.1).fold(2.0, f64::max);
    let up = spots.iter().map(|s| -s.1).fold(0.5, f64::max);
    let scale = ((w - 2.0 * PAD) / (2.0 * side)).min((h - 2.0 * PAD) / (up + down));
    let (ox, oy) = (w / 2.0, PAD + up * scale);
    move |(x, y)| (ox + x * scale, oy + y * scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_analysis::guns::TracePoint;

    #[test]
    fn a_perfect_spray_covers_the_pattern() {
        let point = |pitch: f32, yaw: f32| TracePoint { n: 5, pitch: pitch * 5.0, yaw: yaw * 5.0 };
        // The gun kicks up and to the left (pitch down is positive, yaw left is positive)…
        let pattern = Trace { weapon: "ak47".into(), bullets: vec![point(0.0, 0.0), point(-2.0, 1.0), point(-4.0, 1.5)] };
        // …so a perfect spray pulls the mouse down and to the right.
        let perfect = Trace { weapon: "ak47".into(), bullets: vec![point(0.0, 0.0), point(2.0, -1.0), point(4.0, -1.5)] };
        let (p, y) = (pattern_spots(&pattern), your_spots(&perfect));
        assert_eq!(p[1], Some((1.0, 2.0)), "down and right");
        assert_eq!(p[..3], y[..3]);
        assert_eq!(average_miss(&y, &p), Some((0.0, 2)));
        assert_eq!(p.len(), 30, "an AK's magazine");
        assert_eq!(p[3], None, "no bullet 4 recorded");

        let late = Trace { weapon: "ak47".into(), bullets: vec![point(0.0, 0.0), point(1.0, -1.0), point(4.0, -1.5)] };
        assert_eq!(average_miss(&your_spots(&late), &p), Some((0.5, 2)));
    }

    #[test]
    fn your_spray_stops_where_too_few_sprays_went_on() {
        let point = |n: u32| TracePoint { n, pitch: n as f32, yaw: 0.0 };
        // Followed from the first bullet, fewer sprays reach each later one.
        let yours = Trace { weapon: "m4a1_silencer".into(), bullets: vec![point(9), point(9), point(2), point(1)] };
        let y = your_spots(&yours);
        assert_eq!(y.len(), 20, "an M4A1-S's magazine");
        assert_eq!(y.iter().flatten().count(), 2);
        // The pattern keeps a bullet after a gap: the line bridges it.
        let pattern = Trace { bullets: vec![point(9), TracePoint::default(), point(1)], ..yours };
        assert_eq!(pattern_spots(&pattern)[..3], [Some((0.0, -1.0)), None, Some((0.0, -1.0))]);
    }
}
