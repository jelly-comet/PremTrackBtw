//! Formatting and small widget helpers shared by the pages.

use adw::prelude::*;
use cs2_analysis::rank::{Rank, Standing};
use cs2_analysis::trends::{Better, Metric, Unit};
use cs2_analysis::{Insight, MatchResult, Verdict};
pub use cs2_view::format::*;

/// A Premier rating as the game shows it: the number without a thousands
/// separator, on a badge in the colour of its tier.
pub fn premier_badge(rating: i32) -> gtk::Label {
    let l = premier_blank();
    l.set_label(&rating.to_string());
    l.add_css_class(&format!("premier-{}", premier_tier(rating)));
    l
}

/// Where a player stands in Premier: their rating's badge, or in its place
/// how far the placements are, or that the rating has expired.
pub fn standing_badge(standing: Standing) -> gtk::Label {
    let text = match standing {
        Standing::Rated(rating) => return premier_badge(rating),
        Standing::Placement(wins) => format!("{wins}/{}", Rank::PLACEMENT_WINS),
        Standing::Placed => format!("{0}/{0}", Rank::PLACEMENT_WINS),
        Standing::Expired => "Expired".into(),
        Standing::Back => "Back".into(),
    };
    let l = premier_blank();
    l.set_label(&text);
    l.add_css_class("premier-none");
    // Smaller text: this makes it as wide as a rating's.
    l.set_width_chars(6);
    l
}

/// Nothing, as wide as a Premier badge: keeps a row without a rating in line
/// with the others. Every badge is five digits wide for the same reason.
pub fn premier_blank() -> gtk::Label {
    let l = gtk::Label::new(None);
    l.add_css_class("premier");
    l.set_width_chars(5);
    l.set_valign(gtk::Align::Center);
    l
}

/// `text` in the colour of `rating`'s step: gold, green, light green, then
/// light red, red, dark red; plain without a rating. As Pango markup, so it
/// also colours row subtitles and group titles.
pub fn rating_markup(rating: Option<f64>, text: &str) -> String {
    const COLOURS: [&str; 6] = ["#f6d32d", "#33d17a", "#8ff0a4", "#ff9f9f", "#f66151", "#c01c28"];
    match rating.and_then(rating_step) {
        Some(step) => step_markup(text, step, &COLOURS, " weight=\"bold\""),
        None => gtk::glib::markup_escape_text(text).to_string(),
    }
}

/// `text` as markup in the colour of `step`, from `palette`, with any
/// other `attributes` of the span.
fn step_markup(text: &str, step: usize, palette: &[&str; 6], attributes: &str) -> String {
    let text = gtk::glib::markup_escape_text(text);
    format!("<span foreground=\"{}\"{attributes}>{text}</span>", palette[step])
}

/// A label showing `text` in the colour of `rating`.
pub fn rating_label(rating: Option<f64>, text: &str, classes: &[&str]) -> gtk::Label {
    let l = styled("", classes);
    l.set_markup(&rating_markup(rating, text));
    l
}

/// A label showing a scoreboard value in the colour of how good it is for the
/// metric `m`: dark green, green, light green, plain near average, then light red,
/// red, dark red. In the usual weight, unlike a rating.
pub fn graded_label(m: &Metric, v: Option<f64>, classes: &[&str]) -> gtk::Label {
    // Next to the bold ratings' shades, the dark red is a little brighter:
    // thin text needs it to be readable.
    const COLOURS: [&str; 6] = ["#26a269", "#33d17a", "#8ff0a4", "#ff9f9f", "#f66151", "#e5383f"];
    let text = grades(m.key).map_or_else(|| fmt(m.unit, v), |(decimals, _)| fmt_to(m.unit, v, decimals));
    let Some(step) = v.and_then(|v| grade_step(m, v)) else { return styled(&text, classes) };
    let l = styled("", classes);
    l.set_markup(&step_markup(&text, step, &COLOURS, ""));
    l
}

/// A metric's value as markup: coloured when the metric is the rating.
pub fn metric_markup(m: &Metric, v: Option<f64>) -> String {
    rating_markup(v.filter(|_| m.key == "rating"), &fmt(m.unit, v))
}

/// A label showing a metric's value, coloured when it is the rating.
pub fn metric_label(m: &Metric, v: Option<f64>, classes: &[&str]) -> gtk::Label {
    let l = styled("", classes);
    l.set_markup(&metric_markup(m, v));
    l
}

/// A dim caption, then a Premier rating's badge.
pub fn labelled_premier(caption: &str, caption_classes: &[&str], rating: i32) -> gtk::Box {
    let b = hbox(6);
    let caption = styled(caption, caption_classes);
    // As long as it is: next to the badge it would wrap at a label's usual width.
    caption.set_max_width_chars(-1);
    b.append(&caption);
    b.append(&premier_badge(rating));
    b
}

/// Premier rating won (green) or lost (red) in a match.
pub fn premier_change(change: i32) -> gtk::Label {
    match change {
        c if c > 0 => styled(&format!("+{c}"), &["success", "numeric"]),
        c if c < 0 => styled(&format!("−{}", c.abs()), &["error", "numeric"]),
        _ => styled("±0", &["dim-label", "numeric"]),
    }
}

pub fn result_class(r: MatchResult) -> &'static str {
    match r {
        MatchResult::Win => "result-win",
        MatchResult::Loss => "result-loss",
        MatchResult::Tie => "result-tie",
    }
}

pub fn label(text: &str) -> gtk::Label {
    gtk::Label::builder().label(text).xalign(0.0).wrap(true).max_width_chars(30).build()
}

pub fn styled(text: &str, classes: &[&str]) -> gtk::Label {
    let l = label(text);
    for c in classes {
        l.add_css_class(c);
    }
    l
}

pub fn vbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Vertical, spacing)
}

pub fn hbox(spacing: i32) -> gtk::Box {
    gtk::Box::new(gtk::Orientation::Horizontal, spacing)
}

/// A rounded, raised box, like the ones in GNOME Settings.
pub fn card() -> gtk::Box {
    let b = vbox(6);
    b.add_css_class("card");
    b.add_css_class("pad");
    b
}

/// A grid of equal-width cards that wraps with the window.
pub fn flow() -> gtk::FlowBox {
    gtk::FlowBox::builder()
        .selection_mode(gtk::SelectionMode::None)
        .homogeneous(true)
        .column_spacing(12)
        .row_spacing(12)
        .min_children_per_line(1)
        .max_children_per_line(6)
        .build()
}

pub fn flow_add(flow: &gtk::FlowBox, child: &impl IsA<gtk::Widget>, min_width: i32) {
    child.set_size_request(min_width, -1);
    child.set_valign(gtk::Align::Start);
    let c = gtk::FlowBoxChild::builder().child(child).focusable(false).build();
    flow.append(&c);
}

/// A list row of `title`, then number columns that a narrow list drops,
/// group by group (see [`crate::layout::columns`]); padded like a
/// libadwaita row.
pub fn number_row(
    title: &impl IsA<gtk::Widget>,
    columns: &[impl IsA<gtk::Widget>],
    drop: &'static [&'static [usize]],
    title_min: i32,
) -> gtk::ListBoxRow {
    let content = crate::layout::columns(title, columns, drop, title_min, 6);
    content.add_css_class("number-row");
    gtk::ListBoxRow::builder().child(&content).build()
}

/// A list row's title over a dim caption.
pub fn row_title(title: &str, subtitle: &str) -> gtk::Box {
    let t = vbox(2);
    t.set_valign(gtk::Align::Center);
    t.append(&label(title));
    t.append(&styled(subtitle, &["caption", "dim-label"]));
    t
}

/// A column of [`number_row`]: `value` over its caption, right-aligned and
/// at least `width` wide.
pub fn number_column(value: &gtk::Label, caption: &str, width: i32) -> gtk::Box {
    let column = vbox(0);
    column.set_valign(gtk::Align::Center);
    column.set_size_request(width, -1);
    for l in [value, &styled(caption, &["caption", "dim-label"])] {
        l.set_xalign(1.0);
        l.set_wrap(false);
        column.append(l);
    }
    column
}

pub fn section_title(text: &str) -> gtk::Label {
    let l = styled(text, &["title-4"]);
    l.set_margin_top(18);
    l
}

/// A section title with a flat button at the far end, e.g. "All skills".
pub fn section_header(text: &str, button: &str, clicked: impl Fn() + 'static) -> gtk::Box {
    let b = hbox(12);
    b.set_margin_top(18);
    let t = styled(text, &["title-4"]);
    t.set_hexpand(true);
    b.append(&t);
    let button = gtk::Button::builder().label(button).css_classes(["flat"]).valign(gtk::Align::Center).build();
    button.connect_clicked(move |_| clicked());
    b.append(&button);
    b
}

/// Page content: scrollable, centered, at most `width` wide.
pub fn page(content: &impl IsA<gtk::Widget>, width: i32) -> gtk::ScrolledWindow {
    let clamp = adw::Clamp::builder()
        .maximum_size(width)
        .tightening_threshold(width - 200)
        .child(content)
        .margin_top(24)
        .margin_bottom(48)
        .margin_start(18)
        .margin_end(18)
        .build();
    gtk::ScrolledWindow::builder().hscrollbar_policy(gtk::PolicyType::Never).child(&clamp).vexpand(true).build()
}

pub fn spinner_page() -> gtk::Widget {
    let s = adw::Spinner::builder().width_request(32).height_request(32).halign(gtk::Align::Center).valign(gtk::Align::Center).build();
    s.upcast()
}

pub fn status(icon: &str, title: &str, description: &str) -> gtk::Widget {
    status_page(icon, title, description).upcast()
}

/// [`status`], to put something below the text.
pub fn status_page(icon: &str, title: &str, description: &str) -> adw::StatusPage {
    adw::StatusPage::builder().icon_name(icon).title(title).description(description).vexpand(true).build()
}

/// The large button for what to do next.
pub fn main_button(label: &str) -> gtk::Button {
    gtk::Button::builder().label(label).css_classes(["pill", "suggested-action"]).build()
}

pub fn error_page(e: &anyhow::Error) -> gtk::Widget {
    status("dialog-warning-symbolic", "Couldn't load this", &gtk::glib::markup_escape_text(&format!("{e:#}")))
}

/// "▲ 1.2% better" comparing `mine` with `theirs`, coloured by which way is better.
pub fn delta(metric: &Metric, mine: Option<f64>, theirs: Option<f64>) -> gtk::Label {
    delta_in(metric.unit, metric.better, mine, theirs)
}

/// [`delta`] for a number that isn't one of the tracked metrics.
pub fn delta_in(unit: Unit, better: Better, mine: Option<f64>, theirs: Option<f64>) -> gtk::Label {
    let (text, class) = match (mine, theirs) {
        (Some(mine), Some(theirs)) => {
            let diff = mine - theirs;
            if diff.abs() < 0.005 * theirs.abs().max(1.0) {
                ("≈ same".to_string(), "dim-label")
            } else {
                let better = match better {
                    Better::Higher => diff > 0.0,
                    Better::Lower => diff < 0.0,
                };
                (
                    format!(
                        "{} {} {}",
                        if diff > 0.0 { "▲" } else { "▼" },
                        fmt(unit, Some(diff.abs())),
                        if better { "better" } else { "worse" }
                    ),
                    if better { "success" } else { "error" },
                )
            }
        }
        _ => ("–".to_string(), "dim-label"),
    };
    let l = styled(&text, &[class, "caption"]);
    l.set_wrap(false);
    l
}

/// "▲ Good", coloured by how good, always with its word.
pub fn verdict(word: &str) -> gtk::Label {
    let (icon, class) = match word {
        "Poor" | "Subpar" => ("▼", "error"),
        "Average" => ("●", "dim-label"),
        _ => ("▲", "success"),
    };
    let l = styled(&format!("{icon} {word}"), &[class, "caption-heading"]);
    l.set_wrap(false);
    l.set_halign(gtk::Align::End);
    l.set_valign(gtk::Align::Start);
    l
}

/// A 0–100 bar: yellow when weak, accent when fine, green when strong.
pub fn percentile_bar(p: Option<f64>) -> gtk::LevelBar {
    let bar = gtk::LevelBar::builder().min_value(0.0).max_value(100.0).value(p.unwrap_or(0.0)).build();
    for name in ["low", "high", "full"] {
        bar.remove_offset_value(Some(name));
    }
    bar.add_offset_value("low", 40.0);
    bar.add_offset_value("high", 80.0);
    bar.add_offset_value("full", 100.0);
    if let Some(p) = p {
        bar.update_property(&[gtk::accessible::Property::ValueText(&format!("Better than {p:.0}%"))]);
    }
    bar
}

/// A stat tile: small label, big value, and a note under it.
pub fn tile(title: &str, value: &str, note: &gtk::Widget) -> gtk::Box {
    tile_with(title, &styled(value, &["value", "numeric"]), note)
}

/// A stat tile whose value is a widget of its own.
pub fn tile_with(title: &str, value: &impl IsA<gtk::Widget>, note: &gtk::Widget) -> gtk::Box {
    let b = tile_content(&styled(title, &["caption", "dim-label"]), value, note);
    b.add_css_class("card");
    b.add_css_class("tile");
    b
}

/// A stat tile that opens a popover when clicked, a chevron by its title.
pub fn tile_button(title: &str, value: &impl IsA<gtk::Widget>, note: &gtk::Widget) -> gtk::MenuButton {
    let top = hbox(4);
    let t = styled(title, &["caption", "dim-label"]);
    t.set_hexpand(true);
    top.append(&t);
    top.append(&gtk::Image::from_icon_name("pan-down-symbolic"));
    let button = gtk::MenuButton::builder().child(&tile_content(&top, value, note)).build();
    // On the button inside, where libadwaita styles a card that can be
    // clicked (hover, pressed, open); the menu button itself is only a frame.
    if let Some(inner) = button.first_child() {
        inner.add_css_class("card");
        inner.add_css_class("tile");
    }
    button
}

fn tile_content(title: &impl IsA<gtk::Widget>, value: &impl IsA<gtk::Widget>, note: &gtk::Widget) -> gtk::Box {
    let b = vbox(2);
    b.append(title);
    b.append(value);
    b.append(note);
    b
}

/// A number for a column: right-aligned, in tabular figures, on one line.
pub fn number(text: &str, classes: &[&str]) -> gtk::Label {
    let l = styled(text, classes);
    l.add_css_class("numeric");
    l.set_xalign(1.0);
    l.set_wrap(false);
    l
}

/// Insights as a boxed list, or a placeholder row when there are none.
pub fn insights_list(list: &[&Insight], empty: &str) -> gtk::ListBox {
    let lb = boxed_list();
    if list.is_empty() {
        lb.append(&adw::ActionRow::builder().title(empty).css_classes(["dim-label"]).build());
    }
    for i in list {
        let (icon, class) = match i.verdict {
            Verdict::Improve => ("dialog-warning-symbolic", "warning"),
            Verdict::Strength => ("object-select-symbolic", "success"),
        };
        let row = adw::ActionRow::builder()
            .title(gtk::glib::markup_escape_text(&i.message).as_str())
            .subtitle(area_name(i.area))
            .build();
        let img = gtk::Image::from_icon_name(icon);
        img.add_css_class(class);
        row.add_prefix(&img);
        lb.append(&row);
    }
    lb
}

pub fn escape(text: &str) -> gtk::glib::GString {
    gtk::glib::markup_escape_text(text)
}

/// An empty list drawn as a card, whose rows aren't selected.
pub fn boxed_list() -> gtk::ListBox {
    let list = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    list.add_css_class("boxed-list");
    list
}

/// A boxed list holding one row.
pub fn single(row: &impl IsA<gtk::Widget>) -> gtk::ListBox {
    let list = boxed_list();
    list.append(row);
    list
}

/// Open `uri` with the desktop's handler for it, over `widget`'s window.
pub fn launch_uri(widget: &impl IsA<gtk::Widget>, uri: &str) {
    let window = widget.root().and_downcast::<gtk::Window>();
    gtk::UriLauncher::new(uri).launch(window.as_ref(), gtk::gio::Cancellable::NONE, |_| {});
}

/// Open `dir` in the file manager, over `widget`'s window, creating it if need be.
pub fn open_folder(widget: &impl IsA<gtk::Widget>, dir: &std::path::Path) -> anyhow::Result<()> {
    use anyhow::Context;
    std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
    open_path(widget, dir);
    Ok(())
}

/// Open a file or folder with the desktop's app for it, over `widget`'s window.
pub fn open_path(widget: &impl IsA<gtk::Widget>, path: &std::path::Path) {
    let window = widget.root().and_downcast::<gtk::Window>();
    let file = gtk::gio::File::for_path(path);
    gtk::FileLauncher::new(Some(&file)).launch(window.as_ref(), gtk::gio::Cancellable::NONE, |_| {});
}

/// A dialog asking to confirm something that can't be undone, answered with
/// `response` (a destructive button labelled `label`) or cancelled. The
/// caller connects its response and presents it.
pub fn confirm_dialog(heading: &str, body: &str, response: &str, label: &str) -> adw::AlertDialog {
    let ask = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .default_response("cancel")
        .close_response("cancel")
        .build();
    ask.add_responses(&[("cancel", "_Cancel"), (response, label)]);
    ask.set_response_appearance(response, adw::ResponseAppearance::Destructive);
    ask
}

/// A dialog asking for something, answered with "ok" (a suggested button
/// labelled `label`) or cancelled. The caller connects its response and
/// presents it.
pub fn ask_dialog(heading: &str, body: &str, label: &str) -> adw::AlertDialog {
    let ask = adw::AlertDialog::builder()
        .heading(heading)
        .body(body)
        .default_response("ok")
        .close_response("cancel")
        .build();
    ask.add_responses(&[("cancel", "_Cancel"), ("ok", label)]);
    ask.set_response_appearance("ok", adw::ResponseAppearance::Suggested);
    ask
}

/// Keep the keyboard focus in `dialog` while it is the one on top in
/// `window`. When a button is disabled or removed while it has the focus,
/// GTK moves it on, even to what is behind the dialog: Escape wouldn't close
/// the dialog then, and keys would reach the window.
pub fn keep_focus(window: &adw::ApplicationWindow, dialog: &impl IsA<adw::Dialog>) {
    let dialog = dialog.upcast_ref::<adw::Dialog>();
    let weak = dialog.downgrade();
    let handler = window.connect_focus_widget_notify(move |window| {
        let (window, weak) = (window.downgrade(), weak.clone());
        // Once whatever moves the focus now is done.
        gtk::glib::idle_add_local_once(move || {
            let (Some(window), Some(dialog)) = (window.upgrade(), weak.upgrade()) else { return };
            let inside = GtkWindowExt::focus(&window).is_some_and(|w| w.is_ancestor(&dialog));
            if !inside && window.visible_dialog().as_ref() == Some(&dialog) {
                dialog.grab_focus();
            }
        });
    });
    let (window, handler) = (window.downgrade(), std::cell::Cell::new(Some(handler)));
    dialog.connect_closed(move |_| {
        if let (Some(window), Some(handler)) = (window.upgrade(), handler.take()) {
            window.disconnect(handler);
        }
    });
}

/// A row saying what went wrong, with a warning icon.
pub fn error_row(title: &str, e: &anyhow::Error) -> adw::ActionRow {
    let row = adw::ActionRow::builder().title(title).subtitle(escape(&format!("{e:#}")).as_str()).build();
    row.add_prefix(&gtk::Image::from_icon_name("dialog-warning-symbolic"));
    row
}

/// A flat button showing only an icon, for the end of a row.
pub fn icon_button(icon: &str, tooltip: &str) -> gtk::Button {
    let button = gtk::Button::builder().icon_name(icon).tooltip_text(tooltip).valign(gtk::Align::Center).build();
    button.add_css_class("flat");
    button
}

/// A boxed list in a titled group.
pub fn group(title: &str, description: Option<&str>) -> adw::PreferencesGroup {
    let g = adw::PreferencesGroup::builder().title(gtk::glib::markup_escape_text(title).as_str()).build();
    if let Some(d) = description {
        g.set_description(Some(&gtk::glib::markup_escape_text(d)));
    }
    g
}

/// A combo row over fixed choices, calling `changed` with the picked index.
pub fn combo_row(title: &str, items: &[String], selected: usize, changed: impl Fn(usize) + 'static) -> adw::ComboRow {
    let model = gtk::StringList::new(&items.iter().map(String::as_str).collect::<Vec<_>>());
    let row = adw::ComboRow::builder().title(title).model(&model).selected(selected as u32).build();
    row.connect_selected_notify(move |r| changed(r.selected() as usize));
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ratings_are_coloured_by_their_step() {
        assert!(rating_markup(Some(0.5), "0.50").contains("#c01c28"));
        assert_eq!(rating_markup(Some(1.0), "1.00"), "1.00");
        assert_eq!(rating_markup(None, "<none>"), "&lt;none&gt;");
    }
}
