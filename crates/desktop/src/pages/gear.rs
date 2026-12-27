//! Gear: the mice and keyboards you play with, as you configure them here,
//! and how you did with each. Matches count for the one in use when they
//! were played, unless you pick another on the match's page.

use std::path::Path;
use std::sync::Arc;

use anyhow::{Context as _, Result};
use cs2_view::data::{self, Gear, GearChoice, GearKind, GearSettings, GearUse, GearUses};
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::dialog::{DialogButtonProps, DialogFooter};
use gpui_kit::component::input::{Input, InputEvent, InputState, MaskPattern, NumberInput};
use gpui_kit::component::select::{SearchableVec, Select, SelectEvent, SelectState};
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{Disableable as _, IconName, IndexPath, WindowExt as _};

use crate::prelude::*;
use crate::state::{Load, State, follow, load};
use crate::ui::{self, Choice, Choices};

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

pub struct GearPage {
    state: Entity<State>,
    data: Load<Arc<Vec<GearUses>>>,
    /// The configuration whose numbers show, of each kind; else the first.
    picked: [Option<i64>; 2],
    _load: Task<()>,
    _reload: Subscription,
}

impl GearPage {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow(&state, cx, Self::load);
        let mut page = GearPage { state, data: Load::Loading, picked: [None; 2], _load: Task::ready(()), _reload: reload };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let gear = self.state.update(cx, |state, cx| state.mine(cx, data::gear));
        self._load = load(cx, gear, |page, read, _| page.data = read);
    }

    /// Everything configured of one kind: the picked one's numbers and
    /// settings, then all of them to pick from.
    fn section(&self, GearUses { kind, uses, without }: &GearUses, width: Pixels, cx: &mut Context<Self>) -> Div {
        let (kind, slot) = (*kind, *kind as usize);
        let current = uses.iter().find(|u| u.current).map(|u| u.gear.settings);
        let state = self.state.clone();
        let add = Button::new(("add", slot))
            .outline()
            .small()
            .icon(IconName::Plus)
            .label(format!("Add {}", noun(kind)))
            .on_click(move |_, window, cx| edit(&state, kind, None, current, window, cx));
        let content = v_flex().gap_3().child(h_flex().items_end().justify_between().child(ui::section_title(title(kind))).child(add));
        if uses.is_empty() {
            return content.child(ui::dim(format!("No {} yet. Add the one you play with to see how you do with it.", noun(kind)), cx));
        }
        let picked = uses.iter().position(|u| Some(u.gear.id) == self.picked[slot]).unwrap_or(0);
        let content = content.child(self.detail(&uses[picked], *without, width, cx));
        if uses.len() == 1 {
            return content;
        }
        let cards = uses.iter().enumerate().map(|(i, u)| {
            let id = u.gear.id;
            let card = card(u, i == picked, cx)
                .id(("gear", id as u64))
                .role(Role::Button)
                .aria_label(u.gear.name.clone())
                .on_click(cx.listener(move |page, _, _, cx| {
                    page.picked[slot] = Some(id);
                    cx.notify();
                }));
            ui::keyboard(card, cx)
        });
        let cards = ui::grid(ui::fitting(width, px(220.), 4), cards.collect::<Vec<_>>());
        content.child(div().pt_2().font_semibold().child(format!("Every {}", noun(kind)))).child(cards)
    }

    /// The picked configuration: its numbers, next to its settings and what
    /// can be done with it. `without` matches count for nothing of its kind.
    fn detail(&self, u: &GearUse, without: usize, width: Pixels, cx: &App) -> Div {
        let kind = u.gear.settings.kind();
        let key = |name: &'static str| (name, u.gear.id as u64);
        let (state, gear) = (self.state.clone(), u.gear.clone());
        let edit_button = Button::new(key("edit"))
            .ghost()
            .xsmall()
            .icon(crate::assets::Lucide::Pencil)
            .tooltip("Edit")
            .on_click(move |_, window, cx| edit(&state, kind, Some(gear.clone()), None, window, cx));
        let (state, gear, matches, current) = (self.state.clone(), u.gear.clone(), u.played.matches, u.current);
        let delete_button = Button::new(key("delete"))
            .ghost()
            .xsmall()
            .icon(crate::assets::Lucide::Trash)
            .tooltip("Delete")
            .on_click(move |_, window, cx| delete(&state, &gear, matches, current, window, cx));
        let number = |text: String| div().font_features(ui::tnum()).child(text);
        let mut facts: Vec<Div> = facts(&u.gear.settings).into_iter().map(|(title, value)| super::fact(title, number(value), cx)).collect();
        if matches > 0 {
            facts.push(super::fact("Played with", number(super::when(u.played.first, u.played.last)), cx));
        }
        let use_now = if current {
            div().text_xs().text_color(cx.theme().blue).child("In use: your next matches count for it.").into_any_element()
        } else {
            let (state, id) = (self.state.clone(), u.gear.id);
            Button::new(key("use"))
                .outline()
                .small()
                .label("Use From Now On")
                .on_click(move |_, _, cx| change(&state, cx, move |db, me| data::use_gear(db, me, id)))
                .into_any_element()
        };
        let side = ui::card(cx)
            .child(
                h_flex()
                    .gap_1()
                    .child(div().flex_1().min_w_0().truncate().font_semibold().child(u.gear.name.clone()))
                    .child(edit_button)
                    .child(delete_button),
            )
            .children(facts)
            .child(div().pt_1().child(use_now))
            .when(without > 0, |side| {
                let (state, gear) = (self.state.clone(), u.gear.clone());
                side.child(
                    Button::new(key("fill"))
                        .outline()
                        .small()
                        .label("Apply to Past Matches…")
                        .tooltip(format!("{} without a {}", super::matches(without), noun(kind)))
                        .on_click(move |_, window, cx| fill(&state, &gear, without, window, cx)),
                )
            });
        let main = |width| {
            if matches == 0 {
                let none = if current {
                    "No matches with it yet: the next one you play counts for it."
                } else {
                    "No matches with it yet. Use it from now on, or apply it to matches you already played with it."
                };
                return ui::dim(none, cx);
            }
            let tiles: &[&str] = match kind {
                GearKind::Mouse => &super::AIM_TILES,
                GearKind::Keyboard => &KEYBOARD_TILES,
            };
            super::performance(&u.played, tiles, width, cx)
        };
        super::beside(width, main, side)
    }
}

impl Render for GearPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let gear = match self.data.ready(cx) {
            Ok(gear) => gear.clone(),
            Err(page) => return page,
        };
        let width = ui::content_width(window, super::WIDTH);
        let about = "The mouse and keyboard settings you play with, and how you did with each. \
                     Your next matches count for the ones in use; a match's page lets you pick others for it.";
        let sections: Vec<Div> = gear.iter().map(|uses| self.section(uses, width, cx)).collect();
        ui::page("gear", super::WIDTH, v_flex().gap_4().child(super::heading("Gear", about, div(), cx)).children(sections))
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

/// A configuration in the list: its settings, and how you did.
fn card(u: &GearUse, picked: bool, cx: &App) -> Div {
    let aim = match u.gear.settings.kind() {
        GearKind::Mouse => "hs_kills",
        GearKind::Keyboard => "moving_first_shots",
    };
    let top = h_flex()
        .gap_2()
        .child(div().flex_1().min_w_0().truncate().text_sm().font_semibold().child(u.gear.name.clone()))
        .when(u.current, |d| d.child(div().flex_none().text_xs().text_color(cx.theme().blue).child("In use")));
    super::choice(picked, cx)
        .child(top)
        .child(ui::caption(summary(&u.gear.settings), cx))
        .child(super::performance_lines(&u.played, &["rating", aim], cx))
}

/// Change the gear in the database, then have everything read again.
fn change(state: &Entity<State>, cx: &mut App, change: impl FnOnce(&Path, u64) -> Result<()> + Send + 'static) {
    state.update(cx, |state, cx| state.write(cx, move |db, me| change(db, me).context("Couldn't save your gear")));
}

/// What deleting a configuration does: to the `matches` played with it, and
/// to those to come when it is the one in use.
fn deleting(kind: GearKind, matches: usize, current: bool) -> String {
    let kind = noun(kind);
    let mut body = match matches {
        0 => "No match was played with it.".to_string(),
        n => format!("{} played with it will count for no {kind}. The matches themselves stay.", super::matches(n)),
    };
    if current {
        // The one in use before it does not come back into use.
        body.push_str(&format!(" It is the one in use: your next matches will count for no {kind} until you use another."));
    }
    body
}

fn delete(state: &Entity<State>, gear: &Gear, matches: usize, current: bool, window: &mut Window, cx: &mut App) {
    let (state, id, name) = (state.clone(), gear.id, gear.name.clone());
    let body = deleting(gear.settings.kind(), matches, current);
    ui::confirm(format!("Delete “{name}”?"), body, "Delete", true, window, cx, move |_, cx| {
        change(&state, cx, move |db, me| data::delete_gear(db, me, id));
    });
}

/// Ask whether every match without gear of its kind, `without` of them,
/// should count for `gear`.
fn fill(state: &Entity<State>, gear: &Gear, without: usize, window: &mut Window, cx: &mut App) {
    let (state, kind, id) = (state.clone(), gear.settings.kind(), gear.id);
    let heading = format!("Apply “{}” to {}?", gear.name, super::matches(without));
    let body = format!(
        "All your matches without a {} will count for it. Matches that already have one keep it. \
         You can still change a single match on its page.",
        noun(kind)
    );
    ui::confirm(heading, body, "Apply", false, window, cx, move |_, cx| {
        change(&state, cx, move |db, me| data::fill_match_gear(db, me, kind, id));
    });
}

/// The number typed, with a decimal point as the game writes it or a comma.
fn parse_number(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").parse().ok().filter(|v: &f64| v.is_finite())
}

/// An input for a number, typed with a point or a comma. Left to itself, the
/// kit drops a comma, which makes 085 of 0,85.
fn number_input(field: &Field, value: f64, window: &mut Window, cx: &mut Context<InputState>) -> InputState {
    InputState::new(window, cx)
        .min(field.min)
        .max(field.max)
        .step(field.step)
        .mask_pattern(MaskPattern::None)
        .validate(|typed, _| MaskPattern::number(None).is_valid(&typed.replace(',', ".")))
        .default_value(value.to_string())
}

/// Turn a decimal comma into a point as it is typed: stepping the number up
/// and down reads only that.
fn point_for_comma(input: &mut InputState, window: &mut Window, cx: &mut Context<InputState>) {
    let typed = input.value();
    if typed.contains(',') {
        let at = input.cursor_position();
        input.set_value(typed.replace(',', "."), window, cx);
        input.set_cursor_position(at, window, cx);
    }
}

/// A number to type or step, between `min` and `max`, with at most `digits` decimals.
#[derive(Clone, Copy)]
struct Field {
    title: &'static str,
    about: &'static str,
    min: f64,
    max: f64,
    step: f64,
    digits: i32,
}

impl Field {
    /// The number typed, within what is allowed.
    fn read(&self, text: &str) -> Option<f64> {
        let scale = 10f64.powi(self.digits);
        parse_number(text).map(|v| (v.clamp(self.min, self.max) * scale).round() / scale)
    }
}

const fn field(title: &'static str, about: &'static str, (min, max, step): (f64, f64, f64), digits: i32) -> Field {
    Field { title, about, min, max, step, digits }
}

fn fields(kind: GearKind) -> [Field; 2] {
    match kind {
        GearKind::Mouse => [field("DPI", "", (50.0, 50_000.0, 50.0), 0), field("Sensitivity", "As set in the game", (0.001, 20.0, 0.01), 3)],
        GearKind::Keyboard => {
            [field("Actuation point", "In mm", (0.01, 5.0, 0.1), 2), field("Rapid trigger", "In mm, 0 for off", (0.0, 5.0, 0.05), 2)]
        }
    }
}

/// A configuration's name and settings, to type.
struct Form {
    kind: GearKind,
    name: Entity<InputState>,
    numbers: [Entity<InputState>; 2],
    /// Whether a new one is in use from now on; not asked of an existing one.
    in_use: Option<bool>,
    _changes: Vec<Subscription>,
}

impl Form {
    fn new(kind: GearKind, name: &str, start: GearSettings, in_use: Option<bool>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let values = match start {
            GearSettings::Mouse { dpi, sensitivity } => [f64::from(dpi), sensitivity],
            GearSettings::Keyboard { actuation, rapid_trigger } => [actuation, rapid_trigger],
        };
        let name = cx.new(|cx| InputState::new(window, cx).default_value(name.to_string()));
        let mut fields = fields(kind).into_iter().zip(values);
        let numbers = std::array::from_fn(|_| {
            let (field, value) = fields.next().expect("two of them");
            cx.new(|cx| number_input(&field, value, window, cx))
        });
        let mut changes = Vec::new();
        changes.push(cx.subscribe(&name, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        }));
        for input in &numbers {
            changes.push(cx.subscribe_in(input, window, |_, input, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    input.update(cx, |input, cx| point_for_comma(input, window, cx));
                    cx.notify();
                }
            }));
        }
        Form { kind, name, numbers, in_use, _changes: changes }
    }

    /// What was typed; nothing while the name is missing or a number is none.
    fn read(&self, cx: &App) -> Option<(String, GearSettings)> {
        let name = self.name.read(cx).value().trim().to_string();
        let [a, b] = fields(self.kind);
        let a = a.read(&self.numbers[0].read(cx).value())?;
        let b = b.read(&self.numbers[1].read(cx).value())?;
        let settings = match self.kind {
            GearKind::Mouse => GearSettings::Mouse { dpi: a as i32, sensitivity: b },
            GearKind::Keyboard => GearSettings::Keyboard { actuation: a, rapid_trigger: b },
        };
        (!name.is_empty()).then_some((name, settings))
    }
}

impl Render for Form {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let numbers = fields(self.kind).into_iter().zip(&self.numbers).map(|(field, input)| {
            let about = (!field.about.is_empty()).then(|| field.about.into());
            ui::row(field.title, about, div().w(px(150.)).child(NumberInput::new(input).small().accessibility_label(field.title)), cx)
        });
        let name = ui::row("Name", None, div().w(px(220.)).child(Input::new(&self.name).small()), cx);
        let in_use = self.in_use.map(|on| {
            let switch = Switch::new("in-use").checked(on).accessibility_label("Use from now on").on_click(cx.listener(|form, on: &bool, _, cx| {
                form.in_use = Some(*on);
                cx.notify();
            }));
            ui::row("Use from now on", Some("Your next matches count for it".into()), switch, cx)
        });
        ui::boxed(std::iter::once(name).chain(numbers).chain(in_use).collect::<Vec<_>>(), cx)
    }
}

/// Ask for a configuration's name and settings: of a new one, starting from
/// those `like` the current one, or of `gear`.
fn edit(state: &Entity<State>, kind: GearKind, gear: Option<Gear>, like: Option<GearSettings>, window: &mut Window, cx: &mut App) {
    let start = gear.as_ref().map(|g| g.settings).or(like).unwrap_or(match kind {
        GearKind::Mouse => GearSettings::Mouse { dpi: 800, sensitivity: 1.0 },
        GearKind::Keyboard => GearSettings::Keyboard { actuation: 2.0, rapid_trigger: 0.0 },
    });
    let (heading, body, ok) = match gear {
        Some(_) => (
            format!("Edit {}", noun(kind)),
            Some("This also changes it for the matches already played with it. To compare new settings with these, add them instead."),
            "Save",
        ),
        None => (format!("Add {}", noun(kind)), None, "Add"),
    };
    // Without one in use, the first is most likely what you play with.
    let in_use = gear.is_none().then_some(like.is_none());
    let name = gear.as_ref().map_or("", |g| g.name.as_str());
    let form = cx.new(|cx| Form::new(kind, name, start, in_use, window, cx));
    let (state, id) = (state.clone(), gear.map(|g| g.id));
    let save = {
        let form = form.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            let Some((name, settings)) = form.read(cx).read(cx) else { return false };
            let in_use = form.read(cx).in_use.unwrap_or(false);
            change(&state, cx, move |db, me| data::save_gear(db, me, id, &name, &settings, in_use));
            true
        }
    };
    let save = std::rc::Rc::new(save);
    let first = std::cell::Cell::new(true);
    window.open_dialog(cx, move |dialog, window, cx| {
        if first.replace(false) {
            form.read(cx).name.focus_handle(cx).focus(window, cx);
        }
        let (enter, click) = (save.clone(), save.clone());
        let footer = DialogFooter::new()
            .child(Button::new("cancel").outline().label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
            .child(Button::new("save").primary().label(ok).disabled(form.read(cx).read(cx).is_none()).on_click(move |event, window, cx| {
                if click(event, window, cx) {
                    window.close_dialog(cx);
                }
            }));
        dialog
            .title(heading.clone())
            .w(px(480.))
            .button_props(DialogButtonProps::default().on_ok(move |event, window, cx| enter(event, window, cx)))
            .child(v_flex().gap_3().children(body.map(|body| ui::dim(body, cx))).child(form.clone()))
            .footer(footer)
    });
}

/// What one of your matches can count for, as a picker names it, and which
/// of these it counts for.
fn options(choice: &GearChoice) -> (Choices<Option<i64>>, usize) {
    let label = |g: &Gear| format!("{} · {}", g.name, summary(&g.settings));
    let (in_use, others): (Vec<&Gear>, Vec<&Gear>) = choice.gear.iter().partition(|g| Some(g.id) == choice.with.in_use);
    let mut options: Choices<_> = in_use.iter().map(|g| Choice::new(format!("{} (in use then)", label(g)), Some(g.id))).collect();
    options.extend(others.iter().map(|g| Choice::new(label(g), Some(g.id))));
    options.push(Choice::new("None", None));
    let selected = options.iter().position(|option| option.value == choice.with.gear);
    let last = options.len() - 1;
    (options, selected.unwrap_or(last))
}

type GearOptions = SearchableVec<Choice<Option<i64>>>;

/// The mouse and keyboard one of your matches was played with, to change.
/// Nothing while none are configured.
pub struct MatchGear {
    state: Entity<State>,
    match_id: i64,
    rows: Vec<(GearKind, Entity<SelectState<GearOptions>>)>,
    _load: Task<()>,
    _reload: Subscription,
    _picks: Vec<Subscription>,
}

impl MatchGear {
    pub fn new(state: Entity<State>, match_id: i64, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let reload = cx.subscribe_in(&state, window, |section, _, event, window, cx| {
            if *event == crate::state::Event::Reloaded {
                section.load(window, cx);
            }
        });
        let mut section = MatchGear { state, match_id, rows: Vec::new(), _load: Task::ready(()), _reload: reload, _picks: Vec::new() };
        section.load(window, cx);
        section
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.match_id;
        let choices = self.state.update(cx, |state, cx| state.mine(cx, move |db, me| data::match_gear(db, me, id)));
        self._load = cx.spawn_in(window, async move |section, cx| {
            // The match page says why nothing can be read.
            let Ok(choices) = choices.await else { return };
            let _ = section.update_in(cx, |section, window, cx| section.show(&choices, window, cx));
        });
    }

    fn show(&mut self, choices: &[GearChoice], window: &mut Window, cx: &mut Context<Self>) {
        (self.rows, self._picks) = choices
            .iter()
            .map(|choice| {
                let (options, selected) = options(choice);
                let select = cx.new(|cx| SelectState::new(SearchableVec::new(options), Some(IndexPath::default().row(selected)), window, cx));
                let kind = choice.kind;
                let pick = cx.subscribe(&select, move |section, _, event: &SelectEvent<GearOptions>, cx| {
                    let SelectEvent::Confirm(Some(pick)) = event else { return };
                    let (id, pick) = (section.match_id, *pick);
                    change(&section.state, cx, move |db, me| data::pick_match_gear(db, me, id, kind, pick));
                });
                ((kind, select), pick)
            })
            .unzip();
        cx.notify();
    }
}

impl Render for MatchGear {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.rows.is_empty() {
            return div();
        }
        let rows = self.rows.iter().map(|(kind, select)| ui::row(title(*kind), None, div().w(px(360.)).child(Select::new(select).small()), cx));
        let about = "What you played this match with. It counts there on the Gear page.";
        ui::group("Your gear", Some(about.into()), ui::boxed(rows.collect::<Vec<_>>(), cx), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;
    use cs2_view::data::MatchGear as With;

    #[test]
    fn numbers_are_read_with_a_point_or_a_comma() {
        assert_eq!(["0.85", " 0,85 ", "1600", ".5"].map(parse_number), [Some(0.85), Some(0.85), Some(1600.0), Some(0.5)]);
        assert_eq!(["", "1.2.3", "fast", "inf"].map(parse_number), [None; 4]);
    }

    #[test]
    fn what_is_typed_stays_within_what_is_allowed() {
        let [dpi, sensitivity] = fields(GearKind::Mouse);
        assert_eq!(dpi.read("800.4"), Some(800.0));
        assert_eq!(dpi.read("1"), Some(50.0));
        assert_eq!(sensitivity.read("0,8512"), Some(0.851));
        assert_eq!(sensitivity.read("fast"), None);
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
            with: With { in_use, gear: gear_of_match },
        };
        let (all, selected) = options(&choice(Some(1), Some(1)));
        let all: Vec<_> = all.iter().map(|option| (option.title.as_ref(), option.value)).collect();
        assert_eq!(all, [("A · 800 DPI · 0.85 (in use then)", Some(1)), ("B · 800 DPI · 0.85", Some(2)), ("None", None)]);
        assert_eq!(selected, 0);
        assert_eq!(options(&choice(Some(1), Some(2))).1, 1);
        assert_eq!(options(&choice(Some(1), None)).1, 2);

        let (all, selected) = options(&choice(None, None));
        assert_eq!((all.len(), selected), (3, 2));
        assert_eq!(options(&choice(None, Some(1))).1, 1);
    }
}
