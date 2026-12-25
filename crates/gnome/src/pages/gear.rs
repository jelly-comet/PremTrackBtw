//! Gear: the mice and keyboards you play with, as you configure them here,
//! and how you did with each. Matches count for the one in use when they
//! were played, unless you pick another on the match's page.

use std::path::Path;
use std::rc::Rc;

use adw::prelude::*;
use anyhow::{Context, Result};
use gtk::glib;

use cs2_view::data::{self, Gear, GearChoice, GearKind, GearSettings, GearUse, GearUses};
use crate::ui::{self, plural};
use crate::{App, LocalFuture, background, layout};

/// The numbers of a keyboard, beside its win rate: how well you stop before
/// you shoot in place of a mouse's aim.
const KEYBOARD_TILES: [&str; 5] = ["rating", "kd", "adr", "moving_first_shots", "moving_shots"];

fn noun(kind: GearKind) -> &'static str {
    match kind {
        GearKind::Mouse => "mouse",
        GearKind::Keyboard => "keyboard",
    }
}

fn title(kind: GearKind) -> &'static str {
    match kind {
        GearKind::Mouse => "Mouse",
        GearKind::Keyboard => "Keyboard",
    }
}

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let (db, steamid) = (app.db.clone(), app.require_player()?);
        let gear = background(move || data::gear(&db, steamid)).await?;
        let content = ui::vbox(6);
        content.append(&ui::styled("Gear", &["title-1"]));
        let intro = ui::styled(
            "The mouse and keyboard settings you play with, and how you did with each. \
             Your next matches count for the ones in use; a match's page lets you pick others for it.",
            &["dim-label"],
        );
        content.append(&intro);
        for uses in gear {
            section(&content, &app, uses);
        }
        Ok(ui::page(&content, 1100).upcast())
    })
}

/// Everything configured of one kind: the picked one's numbers and settings,
/// then all of them to pick from.
fn section(content: &gtk::Box, app: &Rc<App>, GearUses { kind, uses, without }: GearUses) {
    let current = uses.iter().find(|u| u.current).map(|u| u.gear.settings);
    let weak = Rc::downgrade(app);
    content.append(&ui::section_header(title(kind), &format!("Add {}", noun(kind)), move || {
        if let Some(app) = weak.upgrade() {
            edit(&app, kind, None, current);
        }
    }));
    if uses.is_empty() {
        let text = format!("No {} yet. Add the one you play with to see how you do with it.", noun(kind));
        content.append(&ui::styled(&text, &["dim-label"]));
        return;
    }
    let cards: Vec<gtk::Button> = uses.iter().map(card).collect();
    let several = cards.len() > 1;
    let weak = Rc::downgrade(app);
    let (picked, cards) = super::choices(&cards, move |i| Some(detail(&weak.upgrade()?, &uses[i], without)));
    content.append(&picked);
    if several {
        let all = ui::styled(&format!("Every {}", noun(kind)), &["heading"]);
        all.set_margin_top(12);
        content.append(&all);
        content.append(&cards);
    }
}

/// The settings as titles and values.
fn facts(settings: &GearSettings) -> Vec<(&'static str, String)> {
    match *settings {
        GearSettings::Mouse { dpi, sensitivity } => vec![
            ("DPI", dpi.to_string()),
            ("Sensitivity", sensitivity.to_string()),
            ("eDPI (DPI × sensitivity)", format!("{:.0}", f64::from(dpi) * sensitivity)),
        ],
        GearSettings::Keyboard { actuation, rapid_trigger } => {
            vec![("Actuation point", format!("{actuation} mm")), ("Rapid trigger", rapid(rapid_trigger))]
        }
    }
}

fn rapid(mm: f64) -> String {
    if mm > 0.0 { format!("{mm} mm") } else { "Off".into() }
}

/// The settings on one line.
fn summary(settings: &GearSettings) -> String {
    match *settings {
        GearSettings::Mouse { dpi, sensitivity } => format!("{dpi} DPI · {sensitivity}"),
        GearSettings::Keyboard { actuation, rapid_trigger } if rapid_trigger > 0.0 => {
            format!("{actuation} mm · rapid trigger {rapid_trigger} mm")
        }
        GearSettings::Keyboard { actuation, .. } => format!("{actuation} mm · no rapid trigger"),
    }
}

/// The picked configuration: its numbers, next to its settings and what can
/// be done with it. `without` matches count for nothing of its kind.
fn detail(app: &Rc<App>, u: &GearUse, without: usize) -> gtk::Widget {
    let kind = u.gear.settings.kind();
    let side = ui::card();
    let top = ui::hbox(6);
    let name = ui::styled(&u.gear.name, &["heading"]);
    name.set_hexpand(true);
    top.append(&name);
    let edit_button = ui::icon_button("document-edit-symbolic", "Edit");
    let (weak, gear) = (Rc::downgrade(app), u.gear.clone());
    edit_button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            edit(&app, kind, Some(gear.clone()), None);
        }
    });
    top.append(&edit_button);
    let delete_button = ui::icon_button("user-trash-symbolic", "Delete");
    let (weak, gear, matches, current) = (Rc::downgrade(app), u.gear.clone(), u.played.matches, u.current);
    delete_button.connect_clicked(move |_| {
        if let Some(app) = weak.upgrade() {
            delete(&app, &gear, matches, current);
        }
    });
    top.append(&delete_button);
    side.append(&top);
    for (title, value) in facts(&u.gear.settings) {
        side.append(&super::fact_line(title, ui::styled(&value, &["numeric"])));
    }
    if u.played.matches > 0 {
        side.append(&super::fact_line("Played with", ui::styled(&super::when(&u.played), &["numeric"])));
    }
    if u.current {
        let note = ui::styled("In use: your next matches count for it.", &["caption", "accent"]);
        note.set_margin_top(6);
        side.append(&note);
    } else {
        let button = gtk::Button::builder().label("Use From Now On").margin_top(6).build();
        let (weak, id) = (Rc::downgrade(app), u.gear.id);
        button.connect_clicked(move |button| {
            if let Some(app) = weak.upgrade() {
                button.set_sensitive(false);
                change(&app, move |db, steamid| data::use_gear(db, steamid, id));
            }
        });
        side.append(&button);
    }
    if without > 0 {
        let button = gtk::Button::builder().label("Apply to Past Matches…").margin_top(6).build();
        button.set_tooltip_text(Some(&format!("{} without a {}", plural(without, "match", "matches"), noun(kind))));
        let (weak, gear) = (Rc::downgrade(app), u.gear.clone());
        button.connect_clicked(move |_| {
            if let Some(app) = weak.upgrade() {
                fill(&app, &gear, without);
            }
        });
        side.append(&button);
    }

    let main: gtk::Widget = if u.played.matches == 0 {
        let none = if u.current {
            "No matches with it yet: the next one you play counts for it."
        } else {
            "No matches with it yet. Use it from now on, or apply it to matches you already played with it."
        };
        ui::styled(none, &["dim-label"]).upcast()
    } else {
        let tiles: &[&str] = match kind {
            GearKind::Mouse => &super::AIM_TILES,
            GearKind::Keyboard => &KEYBOARD_TILES,
        };
        super::performance(&u.played, tiles).upcast()
    };
    main.set_valign(gtk::Align::Start);
    side.set_valign(gtk::Align::Start);
    layout::beside(&main, &side, 360, 420, 12).upcast()
}

/// A configuration in the list: its settings, and how you did.
fn card(u: &GearUse) -> gtk::Button {
    let b = ui::vbox(6);
    let top = ui::hbox(6);
    let name = ui::styled(&u.gear.name, &["heading"]);
    name.set_hexpand(true);
    top.append(&name);
    if u.current {
        let badge = ui::styled("In use", &["caption", "accent"]);
        badge.set_wrap(false);
        badge.set_valign(gtk::Align::Start);
        top.append(&badge);
    }
    b.append(&top);
    b.append(&ui::styled(&summary(&u.gear.settings), &["caption", "dim-label"]));
    let aim = match u.gear.settings.kind() {
        GearKind::Mouse => "hs_kills",
        GearKind::Keyboard => "moving_first_shots",
    };
    b.append(&super::performance_lines(&u.played, &["rating", aim]));
    let about = format!("{}, {}, {}", u.gear.name, summary(&u.gear.settings), plural(u.played.matches, "match", "matches"));
    super::choice_card(&b, &about)
}

/// Change the gear in the database, then show the page again.
fn change(app: &Rc<App>, change: impl FnOnce(&Path, u64) -> Result<()> + Send + 'static) {
    let steamid = match app.require_player() {
        Ok(steamid) => steamid,
        Err(e) => return app.toast(&format!("{e:#}")),
    };
    app.write(steamid, move |db, steamid| change(db, steamid).context("Couldn't save your gear"), |app| app.refresh("gear"));
}

/// What deleting a configuration does: to the `matches` played with it, and
/// to those to come when it is the one in use.
fn deleting(kind: GearKind, matches: usize, current: bool) -> String {
    let kind = noun(kind);
    let mut body = match matches {
        0 => "No match was played with it.".to_string(),
        n => format!(
            "{} played with it will count for no {kind}. The matches themselves stay.",
            plural(n, "match", "matches")
        ),
    };
    if current {
        // The one in use before it does not come back into use.
        body.push_str(&format!(" It is the one in use: your next matches will count for no {kind} until you use another."));
    }
    body
}

fn delete(app: &Rc<App>, gear: &Gear, matches: usize, current: bool) {
    let body = deleting(gear.settings.kind(), matches, current);
    let ask = ui::confirm_dialog(&format!("Delete “{}”?", gear.name), &body, "delete", "_Delete");
    let (weak, id) = (Rc::downgrade(app), gear.id);
    ask.connect_response(Some("delete"), move |_, _| {
        if let Some(app) = weak.upgrade() {
            change(&app, move |db, steamid| data::delete_gear(db, steamid, id));
        }
    });
    ask.present(Some(&app.window));
}

/// The number typed, with a decimal point as the game writes it or a comma.
fn parse_number(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse().ok().filter(|v: &f64| v.is_finite())
}

/// Ask whether every match without gear of its kind, `without` of them,
/// should count for `gear`.
fn fill(app: &Rc<App>, gear: &Gear, without: usize) {
    let (kind, id) = (gear.settings.kind(), gear.id);
    let heading = format!("Apply “{}” to {}?", gear.name, plural(without, "match", "matches"));
    let body = format!(
        "All your matches without a {} will count for it. Matches that already have one keep it. \
         You can still change a single match on its page.",
        noun(kind)
    );
    let ask = ui::ask_dialog(&heading, &body, "_Apply");
    let weak = Rc::downgrade(app);
    ask.connect_response(Some("ok"), move |_, _| {
        if let Some(app) = weak.upgrade() {
            change(&app, move |db, steamid| data::fill_match_gear(db, steamid, kind, id));
        }
    });
    ask.present(Some(&app.window));
}

/// A number to type or step, between `min` and `max`.
fn spin_row(title: &str, subtitle: &str, value: f64, (min, max, step): (f64, f64, f64), digits: u32) -> adw::SpinRow {
    let row = adw::SpinRow::with_range(min, max, step);
    row.set_title(title);
    row.set_subtitle(subtitle);
    row.set_digits(digits);
    // By itself it takes, reads and shows numbers as the system's language
    // writes them: in German it drops the point of "0.85" as it is typed.
    row.set_numeric(false);
    // Text that is no number leaves the number as it was: told of an error,
    // GTK goes on to set a number it was never given.
    row.connect_input(|row| Some(Ok(parse_number(&row.text()).unwrap_or_else(|| row.value()))));
    row.connect_output(|row| {
        let text = rounded(row).to_string();
        if row.text() != text {
            row.set_text(&text);
        }
        true
    });
    row.set_value(value);
    row.update();
    // By itself it cuts off numbers of more than three digits.
    row.set_width_chars(6);
    row
}

/// The number in `row`, with what was typed last.
fn number_in(row: &adw::SpinRow) -> f64 {
    row.update();
    rounded(row)
}

/// `row`'s value with no more decimals than it has digits.
fn rounded(row: &adw::SpinRow) -> f64 {
    let scale = 10f64.powi(row.digits() as i32);
    (row.value() * scale).round() / scale
}

/// Ask for a configuration's name and settings: of a new one, starting from
/// those `like` the current one, or of `gear`.
fn edit(app: &Rc<App>, kind: GearKind, gear: Option<Gear>, like: Option<GearSettings>) {
    let name = adw::EntryRow::builder().title("Name").activates_default(true).build();
    if let Some(gear) = &gear {
        name.set_text(&gear.name);
    }
    let start = gear.as_ref().map(|g| g.settings).or(like).unwrap_or(match kind {
        GearKind::Mouse => GearSettings::Mouse { dpi: 800, sensitivity: 1.0 },
        GearKind::Keyboard => GearSettings::Keyboard { actuation: 2.0, rapid_trigger: 0.0 },
    });
    let (first, second) = match start {
        GearSettings::Mouse { dpi, sensitivity } => (
            spin_row("DPI", "", f64::from(dpi), (50.0, 50_000.0, 50.0), 0),
            spin_row("Sensitivity", "As set in the game", sensitivity, (0.001, 20.0, 0.01), 3),
        ),
        GearSettings::Keyboard { actuation, rapid_trigger } => (
            spin_row("Actuation point", "In mm", actuation, (0.01, 5.0, 0.1), 2),
            spin_row("Rapid trigger", "In mm, 0 for off", rapid_trigger, (0.0, 5.0, 0.05), 2),
        ),
    };
    let list = ui::boxed_list();
    list.append(&name);
    list.append(&first);
    list.append(&second);
    // Without one in use, the first is most likely what you play with.
    let in_use = gear.is_none().then(|| {
        let row = adw::SwitchRow::builder().title("Use from now on").subtitle("Your next matches count for it").active(like.is_none()).build();
        list.append(&row);
        row
    });

    let (heading, body, ok) = match gear {
        Some(_) => (
            format!("Edit {}", noun(kind)),
            "This also changes it for the matches already played with it. To compare new settings with these, add them instead.",
            "_Save",
        ),
        None => (format!("Add {}", noun(kind)), "", "_Add"),
    };
    let ask = ui::ask_dialog(&heading, body, ok);
    ask.set_extra_child(Some(&list));
    ask.set_response_enabled("ok", gear.is_some());
    name.connect_changed(glib::clone!(
        #[weak]
        ask,
        move |name| ask.set_response_enabled("ok", !name.text().trim().is_empty())
    ));
    let (weak, id, entry) = (Rc::downgrade(app), gear.map(|g| g.id), name.clone());
    ask.connect_response(Some("ok"), move |_, _| {
        let Some(app) = weak.upgrade() else { return };
        let name = entry.text().trim().to_string();
        let (a, b) = (number_in(&first), number_in(&second));
        let settings = match kind {
            GearKind::Mouse => GearSettings::Mouse { dpi: a as i32, sensitivity: b },
            GearKind::Keyboard => GearSettings::Keyboard { actuation: a, rapid_trigger: b },
        };
        let in_use = in_use.as_ref().is_some_and(|row| row.is_active());
        change(&app, move |db, steamid| data::save_gear(db, steamid, id, &name, &settings, in_use));
    });
    ask.present(Some(&app.window));
    name.grab_focus();
}

/// What one of your matches can count for, as a picker names it, and which
/// of these it counts for.
fn options(choice: &GearChoice) -> (Vec<(String, Option<i64>)>, usize) {
    let label = |g: &Gear| format!("{} · {}", g.name, summary(&g.settings));
    let (in_use, others): (Vec<&Gear>, Vec<&Gear>) = choice.gear.iter().partition(|g| Some(g.id) == choice.with.in_use);
    let mut options: Vec<_> = in_use.iter().map(|g| (format!("{} (in use then)", label(g)), Some(g.id))).collect();
    options.extend(others.iter().map(|g| (label(g), Some(g.id))));
    options.push(("None".into(), None));
    let selected = options.iter().position(|(_, gear)| *gear == choice.with.gear);
    let last = options.len() - 1;
    (options, selected.unwrap_or(last))
}

/// Shows a combo row's choices in full where there is room: by itself it
/// cuts them off after 20 characters, within the settings.
fn whole_labels() -> gtk::SignalListItemFactory {
    let factory = gtk::SignalListItemFactory::new();
    factory.connect_setup(|_, item| {
        let label = gtk::Label::builder().xalign(0.0).ellipsize(gtk::pango::EllipsizeMode::End).build();
        if let Some(item) = item.downcast_ref::<gtk::ListItem>() {
            item.set_child(Some(&label));
        }
    });
    factory.connect_bind(|_, item| {
        let Some(item) = item.downcast_ref::<gtk::ListItem>() else { return };
        let text = item.item().and_downcast::<gtk::StringObject>().map(|s| s.string());
        if let Some(label) = item.child().and_downcast::<gtk::Label>() {
            label.set_label(&text.unwrap_or_default());
        }
    });
    factory
}

/// The mouse and keyboard one of your matches was played with, to change.
/// Nothing while none are configured.
pub fn match_section(app: &Rc<App>, match_id: i64, steamid: u64) -> gtk::Widget {
    let bin = adw::Bin::builder().visible(false).build();
    let (db, weak, slot) = (app.db.clone(), Rc::downgrade(app), bin.downgrade());
    glib::spawn_future_local(async move {
        let choices = background(move || data::match_gear(&db, steamid, match_id)).await;
        let (Some(app), Some(bin)) = (weak.upgrade(), slot.upgrade()) else { return };
        let choices = match choices {
            Ok(choices) if choices.is_empty() => return,
            Ok(choices) => choices,
            Err(e) => return app.toast(&format!("Couldn't read your gear: {e:#}")),
        };
        let g = ui::group("Your gear", Some("What you played this match with. It counts there on the Gear page."));
        for choice in choices {
            let (options, selected) = options(&choice);
            let (labels, picks): (Vec<String>, Vec<Option<i64>>) = options.into_iter().unzip();
            let (kind, weak) = (choice.kind, Rc::downgrade(&app));
            let row = ui::combo_row(title(kind), &labels, selected, move |i| {
                if let (Some(app), Some(&pick)) = (weak.upgrade(), picks.get(i)) {
                    change(&app, move |db, steamid| data::pick_match_gear(db, steamid, match_id, kind, pick));
                }
            });
            row.set_factory(Some(&whole_labels()));
            g.add(&row);
        }
        bin.set_child(Some(&g));
        bin.set_visible(true);
    });
    bin.upcast()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cs2_view::data::MatchGear;

    #[test]
    fn numbers_are_read_with_a_point_or_a_comma() {
        assert_eq!(["0.85", " 0,85 ", "1600", ".5"].map(parse_number), [Some(0.85), Some(0.85), Some(1600.0), Some(0.5)]);
        assert_eq!(["", "1.2.3", "fast", "inf"].map(parse_number), [None; 4]);
    }

    #[test]
    fn deleting_the_gear_in_use_says_that_none_is_in_use_then() {
        assert_eq!(deleting(GearKind::Mouse, 0, false), "No match was played with it.");
        assert_eq!(
            deleting(GearKind::Keyboard, 3, false),
            "3 matches played with it will count for no keyboard. The matches themselves stay."
        );
        assert_eq!(
            deleting(GearKind::Mouse, 0, true),
            "No match was played with it. It is the one in use: your next matches will count for no mouse until you use another."
        );
        assert!(deleting(GearKind::Mouse, 1, true).ends_with("until you use another."));
    }

    #[test]
    fn a_match_offers_the_gear_in_use_then_first_and_none_last() {
        let gear = |id, name: &str| Gear { id, name: name.into(), settings: GearSettings::Mouse { dpi: 800, sensitivity: 0.85 } };
        let choice = |in_use, gear_of_match| GearChoice {
            kind: GearKind::Mouse,
            gear: vec![gear(2, "B"), gear(1, "A")],
            with: MatchGear { in_use, gear: gear_of_match },
        };
        let (all, selected) = options(&choice(Some(1), Some(1)));
        let all: Vec<_> = all.iter().map(|(label, gear)| (label.as_str(), *gear)).collect();
        assert_eq!(all, [("A · 800 DPI · 0.85 (in use then)", Some(1)), ("B · 800 DPI · 0.85", Some(2)), ("None", None)]);
        assert_eq!(selected, 0);
        assert_eq!(options(&choice(Some(1), Some(2))).1, 1);
        assert_eq!(options(&choice(Some(1), None)).1, 2);

        let (all, selected) = options(&choice(None, None));
        assert_eq!((all.len(), selected), (3, 2));
        assert_eq!(options(&choice(None, Some(1))).1, 1);
    }
}
