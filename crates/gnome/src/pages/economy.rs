//! Economy: how your rounds go by what you bought, against what the enemy
//! bought, and the buys that cost your team (see [`cs2_analysis::economy`]).

use std::rc::Rc;

use adw::prelude::*;
use anyhow::Result;
use cs2_analysis::economy::{Buy, BuyStats, Mistake, MistakeKind, RoundBuy, money};
use cs2_analysis::replay::Side;
use cs2_analysis::trends::Unit;
use cs2_cli::skills::Baseline;

use cs2_view::data::{self, EconomyMatch};
use crate::ui::{self, date, fmt, map_name, plural};
use crate::{App, LocalFuture, background};

pub const ICON: &str = "prem-track-economy-symbolic";
/// Mistakes listed under "Latest".
const LATEST: usize = 12;

pub fn render(app: Rc<App>) -> LocalFuture<Result<gtk::Widget>> {
    Box::pin(async move {
        let s = app.summary().await?;
        if s.matches.is_empty() {
            return Ok(super::no_matches(ICON, s.other_modes));
        }
        let last = app.settings.borrow().last;
        let (db, steamid) = (app.db.clone(), s.steamid);
        let e = background(move || data::economy(&db, steamid, last)).await?;

        let content = ui::vbox(6);
        content.append(&ui::styled("Economy", &["title-1"]));
        let mut about = "How your rounds go by what you bought, and the buys that cost your team.".to_string();
        if e.recent > 0 {
            about = format!(
                "How your rounds go by what you bought over your last {}, and the buys that cost your team.",
                plural(e.recent, "match", "matches")
            );
        }
        if let Some(b) = e.baseline {
            about.push_str(&format!(" “{}” is {}.", column_caption(b), b.describe()));
        }
        content.append(&ui::styled(&about, &["dim-label"]));
        content.append(&super::areas::last_row(&app));
        super::append_missing(&content, &app, e.missing, "buys");
        if e.recent == 0 {
            let none = ui::styled("No buys recorded in your matches yet.", &["dim-label"]);
            none.set_margin_top(18);
            content.append(&none);
            return Ok(ui::page(&content, super::SKILL_WIDTH).upcast());
        }

        let now = rounds(e.recent());
        let then = e.compared().map(rounds);
        let toggles = adw::ToggleGroup::builder().halign(gtk::Align::Start).margin_top(18).build();
        let stack = gtk::Stack::builder().vhomogeneous(false).build();
        for (name, label, side) in [("all", "Overall", None), ("t", "T side", Some(Side::T)), ("ct", "CT side", Some(Side::Ct))] {
            toggles.add(adw::Toggle::builder().name(name).label(label).build());
            let compared = then.as_deref().map(|then| on_side(then, side));
            let shown = by_buy(&on_side(&now, side), compared.as_deref().zip(e.baseline));
            stack.add_named(&shown, Some(name));
        }
        let shown = stack.clone();
        toggles.connect_active_name_notify(move |t| {
            if let Some(name) = t.active_name() {
                shown.set_visible_child_name(&name);
            }
        });
        content.append(&toggles);
        content.append(&stack);
        content.append(&mistakes(e.recent()));
        Ok(ui::page(&content, super::SKILL_WIDTH).upcast())
    })
}

fn rounds(matches: &[EconomyMatch]) -> Vec<&RoundBuy> {
    matches.iter().flat_map(|m| &m.rounds).collect()
}

/// The rounds played on `side`, or all of them.
fn on_side<'a>(rounds: &[&'a RoundBuy], side: Option<Side>) -> Vec<&'a RoundBuy> {
    rounds.iter().copied().filter(|r| side.is_none_or(|s| r.side == s)).collect()
}

fn stats<'a>(rounds: impl IntoIterator<Item = &'a RoundBuy>) -> BuyStats {
    let mut s = BuyStats::default();
    for r in rounds {
        s.add(r);
    }
    s
}

/// "Before" or "Your average": the column of the matches compared with.
fn column_caption(b: Baseline) -> String {
    let noun = b.noun();
    noun[..1].to_uppercase() + &noun[1..]
}

fn won_word(r: &RoundBuy) -> &'static str {
    if r.won { "won" } else { "lost" }
}

fn list() -> gtk::ListBox {
    let l = gtk::ListBox::builder().selection_mode(gtk::SelectionMode::None).build();
    l.add_css_class("boxed-list");
    l
}

fn caption(text: &str) -> gtk::Label {
    let l = ui::styled(text, &["caption", "dim-label"]);
    l.set_max_width_chars(-1);
    l.set_margin_top(6);
    l
}

/// The rounds of each of your buys, and of your team's buy against the
/// enemy's. `compared` is the same for the matches compared with, if any.
fn by_buy(now: &[&RoundBuy], compared: Option<(&[&RoundBuy], Baseline)>) -> gtk::Box {
    let b = ui::vbox(0);
    b.append(&ui::section_title("By your buy"));
    let l = list();
    l.set_margin_top(6);
    let then = |keep: &dyn Fn(&RoundBuy) -> bool| compared.map(|(c, b)| (stats(c.iter().copied().filter(|r| keep(r))), b));
    for buy in Buy::ALL {
        let s = stats(now.iter().copied().filter(|r| r.buy == buy));
        l.append(&stats_row(&ui::row_title(buy.name(), &buy.what()), s, then(&|r| r.buy == buy), true));
    }
    b.append(&l);
    b.append(&caption(
        "Your buy is the value of everything you carried when the round went live, a gun kept from the round before included.",
    ));

    b.append(&ui::section_title("Against the enemy's buy"));
    type Matchup = (&'static str, &'static str, fn(&RoundBuy) -> bool);
    let matchups: [Matchup; 5] = [
        ("Full buy against a full buy", "Even rounds", |r| r.team == Buy::Full && r.enemy == Buy::Full),
        ("Full buy against an eco", "Anti-eco rounds: these should be won", |r| r.team == Buy::Full && matches!(r.enemy, Buy::Eco | Buy::SemiEco)),
        ("Full buy against a force buy", "Their SMGs and cheap rifles, often up close", |r| r.team == Buy::Full && r.enemy == Buy::Force),
        ("Force buy against a full buy", "Your team forcing into their rifles", |r| r.team == Buy::Force && r.enemy == Buy::Full),
        ("Saving against a full buy", "Your team's ecos: any kill takes a rifle off them", |r| matches!(r.team, Buy::Eco | Buy::SemiEco) && r.enemy == Buy::Full),
    ];
    let l = list();
    l.set_margin_top(6);
    for (title, subtitle, matches) in matchups {
        let s = stats(now.iter().copied().filter(|r| matches(r)));
        l.append(&stats_row(&ui::row_title(title, subtitle), s, then(&matches), false));
    }
    b.append(&l);
    b.append(&caption("A team's buy is the average of its players' equipment."));
    b
}

/// Rounds, wins and the win rate of the matches compared with, then
/// (`yours`) your own numbers. A narrow list drops survival and the win rate
/// compared with first, then ADR.
fn stats_row(title: &gtk::Box, s: BuyStats, compared: Option<(BuyStats, Baseline)>, yours: bool) -> gtk::ListBoxRow {
    let column = |v: String, caption: &str| ui::number_column(&ui::number(&v, &["metric-value"]), caption, 64);
    let pct = |v: Option<f64>| fmt(Unit::Percent, v);
    let mut columns = vec![column(s.rounds.to_string(), "Rounds"), column(pct(s.win_rate()), "Won")];
    if let Some((c, b)) = compared {
        columns.push(column(pct(c.win_rate()), &column_caption(b)));
    }
    if yours {
        columns.push(column(fmt(Unit::Number, s.kills_per_round()), "Kills/round"));
        columns.push(column(fmt(Unit::Number, s.adr()), "ADR"));
        columns.push(column(pct(s.survival()), "Survived"));
    }
    let drop: &'static [&'static [usize]] = match (compared.is_some(), yours) {
        (true, true) => &[&[2, 5], &[4]],
        (false, true) => &[&[4], &[3]],
        (true, false) => &[&[2]],
        (false, false) => &[],
    };
    let row = ui::number_row(title, &columns, drop, 160);
    if s.rounds == 0 {
        row.add_css_class("dim-label");
    }
    row
}

/// Buy mistakes in `matches`: how many, which, and the latest.
fn mistakes(matches: &[EconomyMatch]) -> gtk::Box {
    let b = ui::vbox(0);
    b.append(&ui::section_title("Buy mistakes"));
    b.append(&caption(
        "Judged from what you and your teammates had each round. Pistol rounds aren't judged, and drops you bought for a teammate count as spent.",
    ));
    let all: Vec<(&EconomyMatch, &RoundBuy, &Mistake)> = matches
        .iter()
        .flat_map(|m| m.rounds.iter().rev().flat_map(move |r| r.mistakes.iter().map(move |x| (m, r, x))))
        .collect();
    let minor = all.iter().filter(|(_, _, x)| x.kind.minor()).count();
    let major = all.len() - minor;
    let judged = || matches.iter().flat_map(|m| &m.rounds).filter(|r| r.buy != Buy::Pistol);
    let with = stats(judged().filter(|r| r.costly()));
    let without = stats(judged().filter(|r| !r.costly()));

    let tiles = ui::flow();
    tiles.set_margin_top(12);
    let per_match = major as f64 / matches.len() as f64;
    let note = |text: &str| ui::styled(text, &["caption", "dim-label"]).upcast::<gtk::Widget>();
    ui::flow_add(&tiles, &ui::tile("Mistakes", &major.to_string(), &note(&format!("{per_match:.1} a match"))), 180);
    ui::flow_add(&tiles, &ui::tile("Small ones", &minor.to_string(), &note("No grenades or no kit on a full buy")), 180);
    let won = format!(
        "of {}; {} of the others",
        plural(with.rounds as usize, "round", "rounds"),
        fmt(Unit::Percent, without.win_rate())
    );
    ui::flow_add(&tiles, &ui::tile("Won after a mistake", &fmt(Unit::Percent, with.win_rate()), &note(&won)), 180);
    b.append(&tiles);

    let l = list();
    l.set_margin_top(12);
    let mut kinds: Vec<(MistakeKind, usize)> =
        MistakeKind::ALL.iter().map(|&k| (k, all.iter().filter(|(_, _, x)| x.kind == k).count())).filter(|(_, n)| *n > 0).collect();
    kinds.sort_by_key(|(k, n)| (k.minor(), std::cmp::Reverse(*n)));
    if kinds.is_empty() {
        l.append(&adw::ActionRow::builder().title("No buy mistakes in these matches.").css_classes(["dim-label"]).build());
    }
    for (kind, n) in kinds {
        let row = adw::ActionRow::builder().title(kind.title()).subtitle(ui::escape(kind.advice()).as_str()).build();
        row.add_prefix(&mistake_icon(kind));
        let count = ui::number(&format!("{n}×"), &["metric-value"]);
        count.set_valign(gtk::Align::Center);
        row.add_suffix(&count);
        l.append(&row);
    }
    b.append(&l);

    if !all.is_empty() {
        b.append(&ui::section_title("Latest"));
        let l = list();
        l.set_margin_top(6);
        for (m, r, x) in all.iter().take(LATEST) {
            let subtitle = format!("Round {} · {} · {} · {}", r.number, map_name(&m.map), date(m.played_at), won_word(r));
            let row = adw::ActionRow::builder()
                .title(ui::escape(&x.detail).as_str())
                .subtitle(subtitle)
                .activatable(true)
                .tooltip_text("Open the match")
                .build();
            row.add_prefix(&mistake_icon(x.kind));
            row.add_suffix(&gtk::Image::from_icon_name("go-next-symbolic"));
            row.set_action_name(Some("win.open-match"));
            row.set_action_target_value(Some(&m.match_id.to_variant()));
            l.append(&row);
        }
        b.append(&l);
    }
    b
}

/// A warning for a mistake that costs rounds, a note for a small one.
fn mistake_icon(kind: MistakeKind) -> gtk::Image {
    let (icon, class) = if kind.minor() { ("dialog-information-symbolic", "dim-label") } else { ("dialog-warning-symbolic", "warning") };
    let img = gtk::Image::from_icon_name(icon);
    img.add_css_class(class);
    img
}

/// A match's rounds as a strip of buys, won ones green and lost ones red,
/// rounds with a mistake marked; then its mistakes.
pub fn match_section(rounds: &[RoundBuy]) -> adw::PreferencesGroup {
    let g = ui::group(
        "Economy",
        Some("Each round's buy: P pistol, E eco, S semi-eco, F force buy, B full buy. A dot marks a buy mistake."),
    );
    let strip = adw::WrapBox::builder().child_spacing(4).line_spacing(4).margin_bottom(12).build();
    for r in rounds {
        let chip = ui::vbox(0);
        chip.add_css_class("buy-chip");
        chip.add_css_class(if r.won { "buy-won" } else { "buy-lost" });
        let number = ui::styled(&r.number.to_string(), &["caption", "numeric"]);
        let letter = ui::styled(r.buy.short(), &["heading"]);
        let mark = ui::styled(if r.costly() { "•" } else { " " }, &["caption", "warning"]);
        for l in [&number, &letter, &mark] {
            l.set_wrap(false);
            l.set_xalign(0.5);
            chip.append(l);
        }
        let mut tip = format!(
            "Round {} · {} · {}\n{} ({}) against their {}",
            r.number,
            r.side.short(),
            won_word(r),
            r.buy.name(),
            money(r.equipment),
            r.enemy.name().to_lowercase(),
        );
        if let Some(spent) = r.spent {
            tip.push_str(&format!("\nSpent {}, kept {}", money(spent), money(r.money_left)));
        }
        for x in &r.mistakes {
            tip.push_str(&format!("\n• {}", x.detail));
        }
        chip.set_tooltip_text(Some(&tip));
        strip.append(&chip);
    }
    g.add(&strip);

    // Your record by buy, the buys you made.
    let record: Vec<String> = Buy::ALL
        .iter()
        .filter_map(|&buy| {
            let s = stats(rounds.iter().filter(|r| r.buy == buy));
            (s.rounds > 0).then(|| format!("{} {}–{}", buy.name(), s.won, s.rounds - s.won))
        })
        .collect();
    let line = ui::styled(&record.join(" · "), &["dim-label"]);
    line.set_xalign(0.0);
    line.set_margin_bottom(12);
    g.add(&line);

    let l = list();
    let found: Vec<(&RoundBuy, &Mistake)> = rounds.iter().flat_map(|r| r.mistakes.iter().map(move |x| (r, x))).collect();
    if found.is_empty() {
        l.append(&adw::ActionRow::builder().title("No buy mistakes.").css_classes(["dim-label"]).build());
    }
    for (r, x) in found {
        let subtitle = format!("Round {} · {} · {}", r.number, x.kind.title(), won_word(r));
        let row = adw::ActionRow::builder().title(ui::escape(&x.detail).as_str()).subtitle(ui::escape(&subtitle).as_str()).build();
        row.set_tooltip_text(Some(x.kind.advice()));
        row.add_prefix(&mistake_icon(x.kind));
        l.append(&row);
    }
    g.add(&l);
    g
}
