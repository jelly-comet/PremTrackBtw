//! Formatting and small widget helpers shared by the pages.

use adw::prelude::*;
use cs2_analysis::rank::{Rank, Standing};
use cs2_analysis::trends::{Better, Metric, Unit};
use cs2_analysis::{Area, Insight, MatchResult, Verdict};

pub const AREAS: [Area; 5] = [Area::Impact, Area::Positioning, Area::Aim, Area::Movement, Area::Utility];

pub const fn area_name(a: Area) -> &'static str {
    match a {
        Area::Impact => "Impact",
        Area::Positioning => "Positioning",
        Area::Aim => "Aim",
        Area::Movement => "Movement",
        Area::Utility => "Utility",
    }
}

pub fn fmt(unit: Unit, v: Option<f64>) -> String {
    let decimals = match unit {
        Unit::Percent | Unit::Degrees => 1,
        Unit::Number if v.is_some_and(|v| v.abs() < 20.0) => 2,
        Unit::Number | Unit::Money | Unit::Millis => 0,
    };
    fmt_to(unit, v, decimals)
}

/// [`fmt`] with this many decimals; money never has any.
fn fmt_to(unit: Unit, v: Option<f64>, decimals: usize) -> String {
    let Some(v) = v.filter(|v| v.is_finite()) else { return "–".into() };
    match unit {
        Unit::Percent => format!("{v:.decimals$}%"),
        Unit::Money => cs2_analysis::economy::money(v.round() as i32),
        Unit::Degrees => format!("{v:.decimals$}°"),
        Unit::Millis => format!("{v:.decimals$} ms"),
        Unit::Number => format!("{v:.decimals$}"),
    }
}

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

/// What a [`standing_badge`] without a rating means.
pub fn standing_note(standing: Standing) -> Option<String> {
    Some(match standing {
        Standing::Rated(_) => return None,
        Standing::Placed => "Placements done: the rating shows with the next match".into(),
        Standing::Placement(wins) => format!("Placement: {wins} of the {} wins it takes to get a rating this season", Rank::PLACEMENT_WINS),
        Standing::Expired => "The rating expired after too long without a match: one win brings it back".into(),
        Standing::Back => "This win brought the expired rating back: it shows with the next match".into(),
    })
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

/// How good a rating is (1.00 is an average match): 0 for 2.00 and up, then
/// down through the good and bad steps to 5; `None` near average, and for
/// what isn't a number. Goes by the rating as it is shown, in hundredths:
/// two that read "0.90" are the same step.
fn rating_step(rating: f64) -> Option<usize> {
    if !rating.is_finite() {
        return None;
    }
    Some(match (rating * 100.0).round() as i64 {
        r if r >= 200 => 0,
        r if r >= 140 => 1,
        r if r >= 110 => 2,
        r if r >= 90 => return None,
        r if r >= 75 => 3,
        r if r >= 60 => 4,
        _ => 5,
    })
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

/// How many decimals a scoreboard value shows, and its steps: where it stops
/// being very good, good and fairly good, then where it starts being fairly poor, poor and very poor, each still inside
/// its step. Set so that about 7, 16 and 34% of the players in real matches
/// are beyond them at either end, which is where the rating's red steps are.
fn grades(key: &str) -> Option<(usize, [f64; 6])> {
    Some(match key {
        "adr" => (0, [107.0, 97.0, 86.0, 70.0, 59.0, 49.0]),
        "kast" => (0, [87.0, 82.0, 76.0, 66.0, 58.0, 50.0]),
        "crosshair" => (1, [2.9, 3.4, 4.1, 5.7, 7.2, 8.9]),
        "ttd" => (0, [422.0, 445.0, 500.0, 587.0, 656.0, 719.0]),
        "kd" => (2, [1.75, 1.45, 1.11, 0.83, 0.60, 0.47]),
        "hs_kills" => (0, [69.0, 58.0, 50.0, 35.0, 27.0, 20.0]),
        "spotted_accuracy" => (0, [37.0, 34.0, 30.0, 25.0, 22.0, 19.0]),
        _ => return None,
    })
}

/// How good a scoreboard value is for one match: 0 for very good, down to 5
/// for very poor; `None` near average, and for what has no grades. Goes by
/// the value as the scoreboard shows it, like [`rating_step`].
fn grade_step(m: &Metric, v: f64) -> Option<usize> {
    let (decimals, cuts) = grades(m.key)?;
    if !v.is_finite() {
        return None;
    }
    // Rounded by printing it, so that it can't differ from what is shown.
    let v: f64 = format!("{v:.decimals$}").parse().ok()?;
    // Turned around where lower is better, so that more is always better.
    let sign = if m.better == Better::Lower { -1.0 } else { 1.0 };
    let (v, cuts) = (sign * v, cuts.map(|cut| sign * cut));
    (0..3).find(|&i| v >= cuts[i]).or_else(|| (3..6).rev().find(|&i| v <= cuts[i]))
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

/// The game's colour tiers: one per 5000 rating, the last from 30000 up.
fn premier_tier(rating: i32) -> i32 {
    (rating / 5_000).clamp(0, 6)
}

/// "12 W · 9 L", with the ties when there are any.
pub fn record(wins: usize, losses: usize, ties: usize) -> String {
    let mut parts = vec![format!("{wins} W"), format!("{losses} L")];
    if ties > 0 {
        parts.push(format!("{ties} T"));
    }
    parts.join(" · ")
}

/// A size for people: "12 kB", "450 MB", "3.4 GB".
pub fn size(bytes: u64) -> String {
    match bytes as f64 {
        // From where the step below would read "1000".
        b if b >= 999.5e6 => format!("{:.1} GB", b / 1e9),
        b if b >= 999.5e3 => format!("{:.0} MB", b / 1e6),
        // Something is there, however little.
        b if b > 0.0 => format!("{:.0} kB", (b / 1e3).max(1.0)),
        _ => "0 kB".into(),
    }
}

pub fn plural(n: usize, one: &str, many: &str) -> String {
    format!("{n} {}", if n == 1 { one } else { many })
}

/// Axis labels: like [`fmt`], with fewer decimals.
pub fn tick(unit: Unit, v: f64) -> String {
    match unit {
        Unit::Percent => format!("{v:.0}%"),
        Unit::Number if v.abs() >= 10.0 => format!("{v:.0}"),
        Unit::Number => format!("{v:.1}"),
        _ => fmt(unit, Some(v)),
    }
}

pub fn date(unix: i64) -> String {
    gtk::glib::DateTime::from_unix_local(unix)
        .and_then(|d| d.format("%-d %b %Y"))
        .map(|s| s.to_string())
        .unwrap_or_default()
}

pub use cs2_cli::review::map_name;

pub fn result_word(r: MatchResult) -> &'static str {
    match r {
        MatchResult::Win => "Win",
        MatchResult::Loss => "Loss",
        MatchResult::Tie => "Tie",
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
    fn ratings_step_from_gold_to_dark_red() {
        assert_eq!(rating_step(2.31), Some(0));
        assert_eq!(rating_step(2.0), Some(0));
        assert_eq!(rating_step(1.5), Some(1));
        assert_eq!(rating_step(1.15), Some(2));
        assert_eq!(rating_step(1.0), None);
        assert_eq!(rating_step(0.9), None);
        assert_eq!(rating_step(0.8), Some(3));
        assert_eq!(rating_step(0.65), Some(4));
        assert_eq!(rating_step(0.3), Some(5));
    }

    #[test]
    fn ratings_that_read_the_same_are_the_same_step() {
        // Both show as "0.90": near average, like 0.9 itself.
        assert_eq!(rating_step(0.896), None);
        assert_eq!(rating_step(f64::from(0.9_f32)), None);
        assert_eq!(rating_step(0.894), Some(3));
        // "1.40" from a part rating, which is an f32.
        assert_eq!(rating_step(f64::from(1.4_f32)), Some(1));
        assert_eq!(rating_step(1.996), Some(0));
        // "–" has no colour.
        assert_eq!(rating_step(f64::NAN), None);
        assert_eq!(rating_step(f64::INFINITY), None);
    }

    fn grade_step(key: &str, v: f64) -> Option<usize> {
        super::grade_step(crate::data::metric(key).unwrap(), v)
    }

    #[test]
    fn scoreboard_values_step_from_dark_green_to_dark_red() {
        let steps = |key, values: [f64; 7]| values.map(|v| grade_step(key, v));
        let all = [Some(0), Some(1), Some(2), None, Some(3), Some(4), Some(5)];
        assert_eq!(steps("adr", [120.0, 99.0, 87.0, 79.0, 65.0, 55.0, 30.0]), all);
        assert_eq!(steps("kast", [95.0, 83.0, 78.0, 71.0, 62.0, 52.0, 30.0]), all);
        assert_eq!(steps("kd", [2.5, 1.5, 1.2, 1.0, 0.75, 0.5, 0.2]), all);
        assert_eq!(steps("hs_kills", [80.0, 60.0, 52.0, 43.0, 30.0, 23.0, 8.0]), all);
        assert_eq!(steps("spotted_accuracy", [47.0, 35.0, 31.0, 27.0, 24.0, 20.0, 12.0]), all);
        // Lower is better.
        assert_eq!(steps("crosshair", [2.0, 3.2, 4.0, 4.9, 6.6, 8.0, 13.3]), all);
        assert_eq!(steps("ttd", [390.0, 438.0, 453.0, 516.0, 600.0, 672.0, 900.0]), all);
    }

    #[test]
    fn scoreboard_values_that_read_the_same_are_the_same_step() {
        // "86", "4.1°", "422 ms" and "1.11", each the last of its step.
        assert_eq!(grade_step("adr", 85.6), grade_step("adr", 86.0));
        assert_eq!(grade_step("crosshair", 4.14), grade_step("crosshair", 4.1));
        assert_eq!(grade_step("ttd", 422.4), grade_step("ttd", 422.0));
        assert_eq!(grade_step("kd", 10.0 / 9.0), Some(2));
        assert_eq!(grade_step("kd", 1.104), None);
        // Shown as "36%": printing rounds halves to even.
        assert_eq!(grade_step("spotted_accuracy", 36.5), grade_step("spotted_accuracy", 36.0));
        assert_eq!(grade_step("ttd", f64::NAN), None);
        // Not graded here.
        assert_eq!(grade_step("rating", 2.0), None);
    }

    #[test]
    fn ratings_are_coloured_by_their_step() {
        assert!(rating_markup(Some(0.5), "0.50").contains("#c01c28"));
        assert_eq!(rating_markup(Some(1.0), "1.00"), "1.00");
        assert_eq!(rating_markup(None, "<none>"), "&lt;none&gt;");
    }

    #[test]
    fn sizes_are_for_people() {
        let sizes = [0, 300, 12_400, 450_000_000, 999_600_000, 3_400_000_000].map(size);
        assert_eq!(sizes, ["0 kB", "1 kB", "12 kB", "450 MB", "1.0 GB", "3.4 GB"]);
    }

    #[test]
    fn premier_tiers_follow_the_game() {
        assert_eq!(premier_tier(0), 0);
        assert_eq!(premier_tier(4_999), 0);
        assert_eq!(premier_tier(5_000), 1);
        assert_eq!(premier_tier(14_999), 2);
        assert_eq!(premier_tier(15_000), 3);
        assert_eq!(premier_tier(24_999), 4);
        assert_eq!(premier_tier(29_999), 5);
        assert_eq!(premier_tier(30_000), 6);
        assert_eq!(premier_tier(41_000), 6);
    }
}
