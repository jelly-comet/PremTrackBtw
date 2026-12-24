//! Economy: how your rounds go by what you bought, against what the enemy
//! bought, and the buys that cost your team (see [`cs2_analysis::economy`]).

use std::sync::Arc;

use cs2_analysis::economy::{Buy, BuyStats, Mistake, MistakeKind, RoundBuy, money};
use cs2_analysis::replay::Side;
use cs2_analysis::trends::Unit;
use cs2_cli::skills::Baseline;
use cs2_view::data::{self, EconomyMatch, Summary};
use cs2_view::format::{date, fmt, map_name, plural};
use gpui_kit::component::tab::TabBar;
use gpui_kit::component::{Icon, IconName};

use crate::prelude::*;
use crate::state::{Event, Load, State, follow, load};
use crate::ui::{self, Number};

/// Mistakes listed under "Latest".
const LATEST: usize = 12;
const SIDES: [(&str, Option<Side>); 3] = [("Overall", None), ("T side", Some(Side::T)), ("CT side", Some(Side::Ct))];

pub struct Economy {
    state: Entity<State>,
    data: Load<(Arc<Summary>, Arc<data::Economy>)>,
    /// The one of [`SIDES`] shown.
    side: usize,
    _load: Task<()>,
    _reload: Subscription,
}

impl Economy {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow(&state, cx, Self::load);
        let mut page = Economy { state, data: Load::Loading, side: 0, _load: Task::ready(()), _reload: reload };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (summary, economy) = self.state.update(cx, |state, cx| {
            let last = state.settings.last;
            (state.summary(cx), state.mine(cx, move |db, me| data::economy(db, me, last)))
        });
        self._load = load(cx, async move { Ok((summary.await?, economy.await?)) }, |page, read, _| page.data = read);
    }
}

impl Render for Economy {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let e = match &self.data {
            Load::Loading => return ui::spinner_page(),
            Load::Failed(why) => return ui::error_page(why, cx),
            Load::Ready((s, _)) if s.matches.is_empty() => return super::no_matches(s.other_modes, cx),
            Load::Ready((_, e)) => e.clone(),
        };
        let mut about = match e.recent {
            0 => "How your rounds go by what you bought, and the buys that cost your team.".to_string(),
            n => format!("How your rounds go by what you bought over your last {}, and the buys that cost your team.", super::matches(n)),
        };
        if let Some(b) = e.baseline {
            about.push_str(&format!(" “{}” is {}.", column_caption(b), b.describe()));
        }
        let width = ui::content_width(window, super::SKILL_WIDTH);
        let content = v_flex()
            .gap_4()
            .child(super::heading("Economy", about, super::last_picker(&self.state, cx), cx))
            .children(super::missing(e.missing, "buys", cx));
        if e.recent == 0 {
            return ui::page("economy", super::SKILL_WIDTH, content.child(ui::dim("No buys recorded in your matches yet.", cx)));
        }
        let side = SIDES[self.side].1;
        let now = on_side(&rounds(e.recent()), side);
        let then = e.compared().map(|c| on_side(&rounds(c), side));
        let sides = TabBar::new("side").segmented().small().selected_index(self.side).children(SIDES.map(|(name, _)| name)).on_click(
            cx.listener(|page, i: &usize, _, cx| {
                page.side = *i;
                cx.notify();
            }),
        );
        let content = content
            .child(h_flex().child(sides))
            .children(by_buy(&now, then.as_deref().zip(e.baseline), width, cx))
            .children(mistakes(e.recent(), &self.state, width, cx));
        ui::page("economy", super::SKILL_WIDTH, content)
    }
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

/// The rounds of each of your buys, and of your team's buy against the
/// enemy's. `compared` is the same for the matches compared with, if any.
fn by_buy(now: &[&RoundBuy], compared: Option<(&[&RoundBuy], Baseline)>, width: Pixels, cx: &App) -> [Div; 2] {
    let then = |keep: &dyn Fn(&RoundBuy) -> bool| compared.map(|(c, b)| (stats(c.iter().copied().filter(|r| keep(r))), b));
    let yours = Buy::ALL.iter().map(|&buy| {
        let s = stats(now.iter().copied().filter(|r| r.buy == buy));
        stats_row(buy.name(), buy.what(), s, then(&|r| r.buy == buy), true, width, cx)
    });
    type Matchup = (&'static str, &'static str, fn(&RoundBuy) -> bool);
    let matchups: [Matchup; 5] = [
        ("Full buy against a full buy", "Even rounds", |r| r.team == Buy::Full && r.enemy == Buy::Full),
        ("Full buy against an eco", "Anti-eco rounds: these should be won", |r| r.team == Buy::Full && matches!(r.enemy, Buy::Eco | Buy::SemiEco)),
        ("Full buy against a force buy", "Their SMGs and cheap rifles, often up close", |r| r.team == Buy::Full && r.enemy == Buy::Force),
        ("Force buy against a full buy", "Your team forcing into their rifles", |r| r.team == Buy::Force && r.enemy == Buy::Full),
        ("Saving against a full buy", "Your team's ecos: any kill takes a rifle off them", |r| matches!(r.team, Buy::Eco | Buy::SemiEco) && r.enemy == Buy::Full),
    ];
    let against = matchups.into_iter().map(|(title, subtitle, matches)| {
        let s = stats(now.iter().copied().filter(|r| matches(r)));
        stats_row(title, subtitle, s, then(&matches), false, width, cx)
    });
    let section = |title: &'static str, rows: Div, note: &'static str| {
        v_flex().gap_2().child(ui::section_title(title)).child(rows).child(ui::caption(note, cx))
    };
    [
        section(
            "By your buy",
            ui::boxed(yours, cx),
            "Your buy is the value of everything you carried when the round went live, a gun kept from the round before included.",
        ),
        section("Against the enemy's buy", ui::boxed(against, cx), "A team's buy is the average of its players' equipment."),
    ]
}

/// Rounds, wins and the win rate of the matches compared with, then
/// (`yours`) your own numbers. A narrow list drops survival and the win rate
/// compared with first, then ADR.
fn stats_row(
    title: &'static str,
    subtitle: impl Into<SharedString>,
    s: BuyStats,
    compared: Option<(BuyStats, Baseline)>,
    yours: bool,
    width: Pixels,
    cx: &App,
) -> AnyElement {
    let pct = |v: Option<f64>| fmt(Unit::Percent, v);
    let mut numbers = vec![Number::new("Rounds", s.rounds.to_string(), 0), Number::new("Won", pct(s.win_rate()), 0)];
    if let Some((c, b)) = compared {
        numbers.push(Number::new(column_caption(b), pct(c.win_rate()), 1));
    }
    if yours {
        numbers.push(Number::new("Kills/round", fmt(Unit::Number, s.kills_per_round()), 0));
        numbers.push(Number::new("ADR", fmt(Unit::Number, s.adr()), 2));
        numbers.push(Number::new("Survived", pct(s.survival()), 1));
    }
    let row = ui::number_row(title, subtitle, numbers, width, cx);
    div().when(s.rounds == 0, |d| d.opacity(0.5)).child(row).into_any_element()
}

/// Buy mistakes in `matches`: how many, which, and the latest.
fn mistakes(matches: &[EconomyMatch], state: &Entity<State>, width: Pixels, cx: &App) -> Vec<AnyElement> {
    let all: Vec<(&EconomyMatch, &RoundBuy, &Mistake)> = matches
        .iter()
        .flat_map(|m| m.rounds.iter().rev().flat_map(move |r| r.mistakes.iter().map(move |x| (m, r, x))))
        .collect();
    let minor = all.iter().filter(|(_, _, x)| x.kind.minor()).count();
    let major = all.len() - minor;
    let judged = || matches.iter().flat_map(|m| &m.rounds).filter(|r| r.buy != Buy::Pistol);
    let with = stats(judged().filter(|r| r.costly()));
    let without = stats(judged().filter(|r| !r.costly()));

    let per_match = major as f64 / matches.len() as f64;
    let won = format!("of {}; {} of the others", plural(with.rounds as usize, "round", "rounds"), fmt(Unit::Percent, without.win_rate()));
    let tiles = [
        ui::tile("Mistakes", major.to_string(), ui::caption(format!("{per_match:.1} a match"), cx), cx),
        ui::tile("Small ones", minor.to_string(), ui::caption("No grenades or no kit on a full buy", cx), cx),
        ui::tile("Won after a mistake", fmt(Unit::Percent, with.win_rate()), ui::caption(won, cx), cx),
    ];
    let mut kinds: Vec<(MistakeKind, usize)> =
        MistakeKind::ALL.iter().map(|&k| (k, all.iter().filter(|(_, _, x)| x.kind == k).count())).filter(|(_, n)| *n > 0).collect();
    kinds.sort_by_key(|(k, n)| (k.minor(), std::cmp::Reverse(*n)));
    let mut rows: Vec<AnyElement> = kinds
        .into_iter()
        .map(|(kind, n)| {
            let count = div().text_sm().font_semibold().font_features(ui::tnum()).child(format!("{n}×"));
            with_icon(kind, ui::row(kind.title(), Some(kind.advice().into()), count, cx), cx)
        })
        .collect();
    if rows.is_empty() {
        rows.push(div().px_4().py_3().child(ui::dim("No buy mistakes in these matches.", cx)).into_any_element());
    }
    let about = "Judged from what you and your teammates had each round. Pistol rounds aren't judged, and drops you bought for a teammate count as spent.";
    let mut sections = vec![
        v_flex().child(ui::section_title("Buy mistakes")).child(ui::caption(about, cx)).into_any_element(),
        ui::grid(ui::fitting(width, px(180.), 3), tiles).into_any_element(),
        ui::boxed(rows, cx).into_any_element(),
    ];
    if !all.is_empty() {
        let latest = all.iter().take(LATEST).enumerate().map(|(i, (m, r, x))| {
            let about = format!("Round {} · {} · {} · {}", r.number, map_name(&m.map), date(m.played_at), won_word(r));
            let (state, id) = (state.clone(), m.match_id);
            let row = ui::row(x.detail.clone(), Some(about.into()), Icon::new(IconName::ChevronRight).small().text_color(cx.theme().muted_foreground), cx);
            div()
                .id(("mistake", i))
                .cursor_pointer()
                .hover(|d| d.bg(cx.theme().list_hover))
                .role(Role::Button)
                .tooltip(ui::tooltip("Open the match"))
                .on_click(move |_, _, cx| state.update(cx, |_, cx| cx.emit(Event::OpenMatch(id))))
                .child(with_icon(x.kind, row, cx))
                .into_any_element()
        });
        sections.push(ui::section_title("Latest").into_any_element());
        sections.push(ui::boxed(latest.collect::<Vec<_>>(), cx).into_any_element());
    }
    sections
}

/// `row` after a warning for a mistake that costs rounds, or a note for a small one.
fn with_icon(kind: MistakeKind, row: AnyElement, cx: &App) -> AnyElement {
    let (icon, color) =
        if kind.minor() { (IconName::Info, cx.theme().muted_foreground) } else { (IconName::TriangleAlert, cx.theme().yellow) };
    h_flex().pl_4().child(Icon::new(icon).small().flex_none().text_color(color)).child(div().flex_1().min_w_0().child(row)).into_any_element()
}

/// A match's rounds as a strip of buys, won ones green and lost ones red,
/// rounds with a mistake marked; then its mistakes.
pub fn match_section(rounds: &[RoundBuy], cx: &App) -> AnyElement {
    let chips = rounds.iter().map(|r| {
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
        let color = if r.won { cx.theme().green } else { cx.theme().red };
        v_flex()
            .id(("round", r.number as u64))
            .w(px(30.))
            .py_1()
            .items_center()
            .rounded(cx.theme().radius)
            .bg(color.opacity(0.18))
            .text_xs()
            .line_height(px(15.))
            .font_features(ui::tnum())
            .tooltip(ui::tooltip(tip))
            .child(div().text_color(cx.theme().muted_foreground).child(r.number.to_string()))
            .child(div().text_sm().font_bold().text_color(color).child(r.buy.short()))
            .child(div().h(px(8.)).line_height(px(8.)).text_color(cx.theme().yellow).when(r.costly(), |d| d.child("•")))
    });
    // Your record by buy, the buys you made.
    let record: Vec<String> = Buy::ALL
        .iter()
        .filter_map(|&buy| {
            let s = stats(rounds.iter().filter(|r| r.buy == buy));
            (s.rounds > 0).then(|| format!("{} {}–{}", buy.name(), s.won, s.rounds - s.won))
        })
        .collect();
    let found: Vec<(&RoundBuy, &Mistake)> = rounds.iter().flat_map(|r| r.mistakes.iter().map(move |x| (r, x))).collect();
    let mut rows: Vec<AnyElement> = found
        .into_iter()
        .map(|(r, x)| {
            let about = format!("Round {} · {} · {}", r.number, x.kind.title(), won_word(r));
            with_icon(x.kind, ui::row(x.detail.clone(), Some(about.into()), div(), cx), cx)
        })
        .collect();
    if rows.is_empty() {
        rows.push(div().px_4().py_3().child(ui::dim("No buy mistakes.", cx)).into_any_element());
    }
    let content = v_flex()
        .gap_2()
        .child(h_flex().flex_wrap().gap_1().children(chips))
        .child(ui::dim(record.join(" · "), cx))
        .child(ui::boxed(rows, cx));
    let about = "Each round's buy: P pistol, E eco, S semi-eco, F force buy, B full buy. A dot marks a buy mistake.";
    ui::group("Economy", Some(about.into()), content, cx).into_any_element()
}
