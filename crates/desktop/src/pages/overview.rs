//! Overview: headline numbers and focus areas for your last matches (as many
//! as the skill pages count), ratings, what your latest match flagged, and
//! your recent matches.

use std::sync::Arc;

use cs2_analysis::duels::{CLUTCH_SIZES, Clutches, Duels};
use cs2_analysis::rank::{Rank, Standing};
use cs2_analysis::trends::{Better, Unit};
use cs2_analysis::Verdict;
use cs2_cli::skills::{Baseline, Report};
use cs2_view::advice::drill_for;
use cs2_view::data::{Summary};
use cs2_view::format::{date, fmt, map_name, plural};
use gpui_kit::component::tab::TabBar;

use super::skills::{Page, focus_card, train_button};
use crate::prelude::*;
use crate::state::{Event, Load, State, follow_last, load};
use crate::ui::{self, Badge};

/// Matches in the list at the bottom.
const RECENT: usize = 10;

const TILES: [&str; 11] = [
    "rating",
    "win_rate",
    "kd",
    "adr",
    "impact",
    "hs_kills",
    "crosshair",
    "ttd",
    "moving_first_shots",
    "trade_kills",
    "utility_damage",
];

pub struct Overview {
    state: Entity<State>,
    summary: Load<Arc<Summary>>,
    /// The focus areas and the duels take longer to read: the rest shows
    /// before them.
    report: Load<Arc<Report>>,
    duels: Load<Arc<Vec<Duels>>>,
    /// The clutches shown: 0 for all of them, else against that many.
    clutches: usize,
    _loads: [Task<()>; 3],
    _reload: Subscription,
}

impl Overview {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow_last(&state, cx, Self::load);
        let mut page = Overview {
            state,
            summary: Load::Loading,
            report: Load::Loading,
            duels: Load::Loading,
            clutches: 0,
            _loads: [Task::ready(()), Task::ready(()), Task::ready(())],
            _reload: reload,
        };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (summary, report, duels) =
            self.state.update(cx, |state, cx| (state.summary(cx), state.skills(state.settings.last, cx), state.duels(cx)));
        self._loads = [
            load(cx, summary, |page, read, _| page.summary = read),
            load(cx, report, |page, read, _| page.report = read),
            load(cx, duels, |page, read, _| page.duels = read),
        ];
    }

    fn tiles(&self, s: &Summary, last: usize, width: Pixels, cx: &App) -> impl IntoElement {
        let baseline = Baseline::of(s.matches.len(), last);
        let then = baseline.map(|b| (s.window(b.range().start, b.range().end), b.label()));
        let now = s.window(0, last);
        let stats = TILES.into_iter().map(|key| super::known(key)).filter(|m| s.all.get(m).is_some()).map(|m| {
            let note = match &then {
                None => ui::caption("no earlier matches to compare", cx),
                Some((then, against)) => {
                    h_flex().gap_1().overflow_hidden().child(ui::delta(m, now.get(m), then.get(m), cx)).child(ui::caption(against.clone(), cx).truncate())
                }
            };
            ui::tile(m.label, ui::metric_value(m, now.get(m)), note, cx)
        });
        ui::grid(ui::fitting(width, px(190.), 4), premier_tile(s, last, cx).into_iter().chain(stats))
    }

    /// The three weakest focus areas, each with a way to its skill page, and
    /// the strongest.
    fn focus(&self, width: Pixels, cx: &App) -> Option<impl IntoElement> {
        let Load::Ready(report) = &self.report else { return None };
        if report.families.is_empty() {
            return None;
        }
        let cards = report.families.iter().take(3).map(|f| {
            let page = Page::of(f.family.area);
            let state = self.state.clone();
            let open = ui::more(f.family.key, format!("More on {}", page.title()))
                .on_click(move |_, _, cx| state.update(cx, |_, cx| cx.emit(Event::ShowTab(page.tab()))));
            let train = drill_for(f).map(|drill| train_button(f.family.key, drill, &self.state));
            let ways = h_flex().flex_wrap().gap_2().justify_between().child(div().children(train)).child(open);
            focus_card(f, report.baseline, cx).child(ways).into_any_element()
        });
        let strengths: Vec<String> = report
            .families
            .iter()
            .rev()
            .filter(|f| f.percentile >= 50.0)
            .take(3)
            .map(|f| format!("{} (better than {:.0}%)", f.family.title, f.percentile))
            .collect();
        let about = format!("Your last {} vs {}", super::matches(report.recent), cs2_cli::skills::GROUP);
        Some(
            v_flex()
                .gap_3()
                .child(v_flex().child(ui::section_title("Focus areas")).child(ui::dim(about, cx)))
                .child(ui::masonry(ui::fitting(width, px(300.), 3), cards))
                .when(!strengths.is_empty(), |d| d.child(ui::dim(format!("Strengths: {}", strengths.join(" · ")), cx))),
        )
    }

    /// Multikills, opening duels and clutches over your last matches, next to
    /// the matches the tiles compare them with.
    fn duels(&self, s: &Summary, last: usize, width: Pixels, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        // Multikills come from the reports: they show without the timelines.
        let (per_match, failed): (&[Duels], _) = match &self.duels {
            Load::Loading => return None,
            Load::Ready(duels) => (duels, None),
            Load::Failed(why) => (&[], Some(why)),
        };
        let recent = s.matches.len().min(last);
        let baseline = Baseline::of(s.matches.len(), last);
        let now = Run::of(s, per_match, 0..recent);
        let then = baseline.map(|b| Run::of(s, per_match, b.range()));
        let mut about = format!("Your last {}", super::matches(recent));
        if let Some(baseline) = baseline {
            about.push_str(&format!(", {}", baseline.label()));
        }
        let mut groups = vec![multikills(&now, then.as_ref(), cx)];
        if now.duels.rounds > 0 {
            let then = then.as_ref().map(|r| &r.duels);
            groups.push(openings(&now.duels, then, cx));
            groups.push(self.clutches(&now.duels, then, cx));
        }
        Some(
            v_flex()
                .gap_3()
                .child(v_flex().child(ui::section_title("Duels and clutches")).child(ui::dim(about, cx)))
                .children(failed.map(|why| {
                    ui::dim(format!("Couldn't read your opening duels and clutches: {why}"), cx).text_color(cx.theme().red)
                }))
                .child(ui::masonry(ui::fitting(width, px(300.), 3), groups)),
        )
    }

    fn clutches(&self, now: &Duels, then: Option<&Duels>, cx: &mut Context<Self>) -> AnyElement {
        let pick = |d: &Duels| match self.clutches {
            0 => d.all_clutches(),
            size => d.clutches[size - 1],
        };
        let sizes = (0..=CLUTCH_SIZES).map(|size| match size {
            0 => "All".to_string(),
            CLUTCH_SIZES => format!("1v{size}+"),
            _ => format!("1v{size}"),
        });
        let bar = TabBar::new("clutches").segmented().xsmall().selected_index(self.clutches).children(sizes).on_click(cx.listener(
            |page, i: &usize, _, cx| {
                page.clutches = *i;
                cx.notify();
            },
        ));
        let (now, then) = (pick(now), then.map(pick));
        let (now, then): (&Clutches, _) = (&now, then.as_ref());
        let won = format!("{} of {}", now.won, plural(now.played as usize, "clutch", "clutches"));
        let saved = format!("Lived through {} of {} lost", now.saved, now.lost());
        let kills = plural(now.kills as usize, "kill", "kills");
        let rows = [
            stat("Won", won, Unit::Percent, now, then, |c| share(c.won, c.played), cx),
            stat("Saved", saved, Unit::Percent, now, then, |c| share(c.saved, c.lost()), cx),
            stat("Kills per clutch", kills, Unit::Number, now, then, |c| (c.played > 0).then(|| f64::from(c.kills) / f64::from(c.played)), cx),
        ];
        let about = "Rounds you were the last one alive";
        ui::group("Clutches", Some(about.into()), v_flex().gap_2().child(h_flex().child(bar)).child(ui::boxed(rows, cx)), cx).into_any_element()
    }
}

impl Render for Overview {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let s = match self.summary.ready(cx) {
            Ok(s) => s.clone(),
            Err(page) => return page,
        };
        let Some(latest) = s.matches.first() else { return super::no_matches(s.other_modes, cx) };
        let width = ui::content_width(window, super::WIDTH);
        let last = self.state.read(cx).settings.last;
        let mut saved =
            format!("{} saved · last played {} on {}", super::matches(s.matches.len()), date(latest.m.played_at), map_name(&latest.m.map));
        if s.other_modes > 0 {
            saved.push_str(&format!(" · {} from other modes not shown", s.other_modes));
        }

        let insights = &latest.m.report.insights;
        let flagged = [
            ("To work on", Verdict::Improve, "Nothing flagged in your latest match."),
            ("Strengths", Verdict::Strength, "No standout strengths flagged."),
        ]
        .map(|(title, verdict, empty)| {
            let list = ui::insights(insights.iter().filter(|i| i.verdict == verdict), empty, cx);
            ui::group(title, Some("Your latest match".into()), list, cx).into_any_element()
        });
        let state = self.state.clone();
        let all = ui::more("all-matches", "All matches").on_click(move |_, _, cx| state.update(cx, |_, cx| cx.emit(Event::ShowTab("matches"))));
        let recent = s.matches.iter().take(RECENT).map(|row| ui::keyboard(super::match_row(row, &self.state, width, cx), cx)).collect::<Vec<_>>();
        let duels = self.duels(&s, last, width, cx);

        let content = v_flex()
            .gap_4()
            .child(super::heading("Overview", saved, super::last_picker(&self.state, cx), cx))
            .child(self.tiles(&s, last, width, cx))
            .children(self.focus(width, cx))
            .child(ui::masonry(ui::fitting(width, px(340.), 2), flagged).pt_4())
            .children(duels)
            .child(h_flex().justify_between().items_end().child(ui::section_title("Recent matches")).child(all))
            .child(ui::boxed(recent, cx));
        ui::page("overview", super::WIDTH, content)
    }
}

/// Where the latest Premier match left you: your rating and how it moved
/// over the rated ones among your last `last` matches, or what it takes to
/// get one.
fn premier_tile(s: &Summary, last: usize, cx: &App) -> Option<AnyElement> {
    let standing = s.matches.iter().find_map(|m| m.standing)?;
    let ranks: Vec<Option<Rank>> = s.matches.iter().map(|m| m.m.report.rank).collect();
    let note = match standing {
        Standing::Rated(now) => match premier_move(&ranks, last) {
            Some((then, played)) => {
                let diff = now - then;
                let (arrow, color) = match diff {
                    0 => ("≈", cx.theme().muted_foreground),
                    d => (if d > 0 { "▲" } else { "▼" }, ui::good(d > 0, cx)),
                };
                h_flex()
                    .gap_1()
                    .child(div().text_color(color).child(format!("{arrow} {}", diff.abs())))
                    .child(ui::caption(format!("over {}", super::matches(played)), cx))
            }
            None => ui::caption("after your latest Premier match", cx),
        },
        Standing::Placed | Standing::Back => ui::caption("Your rating shows with your next match", cx),
        Standing::Placement(wins) => {
            ui::caption(format!("{} to go for a rating", plural((Rank::PLACEMENT_WINS - wins) as usize, "win", "wins")), cx)
        }
        Standing::Expired => match ranks.iter().flatten().find_map(Rank::premier_this_season) {
            Some(was) => ui::caption(format!("was {was} · 1 win brings it back"), cx),
            None => ui::caption("1 win brings it back", cx),
        },
    };
    let badge = ui::standing_badge(standing, Badge::Tile, cx)
        .id("standing")
        .when_some(ui::standing_note(standing), |d, note| d.tooltip(ui::tooltip(note)));
    Some(ui::tile("Premier rating", badge, note, cx))
}

/// The Premier rating your last `last` matches (newest first) started from,
/// and how many of them moved it. Only rated matches of this season count.
/// The start is the rating going into the oldest or, when that had none, the
/// one after it; the newest counts only when its result is in the rating.
fn premier_move(ranks: &[Option<Rank>], last: usize) -> Option<(i32, usize)> {
    let rated: Vec<Rank> = ranks.iter().take(last).flatten().filter(|r| r.premier_this_season().is_some()).copied().collect();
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

/// A run of matches: their multikills, from the reports, and their opening
/// duels and clutches, from the timelines.
struct Run {
    rounds: u32,
    /// Rounds with 2, 3, 4 and 5 kills.
    multikills: [u32; 4],
    duels: Duels,
}

impl Run {
    /// The matches `range` of the summary's, with `per_match` lined up with
    /// them (or empty, when it couldn't be read).
    fn of(s: &Summary, per_match: &[Duels], range: std::ops::Range<usize>) -> Self {
        let (mut rounds, mut multikills) = (0, [0; 4]);
        for st in s.matches[range.clone()].iter().map(|r| &r.m.report.stats) {
            rounds += st.rounds_played as u32;
            for (n, k) in multikills.iter_mut().zip([st.multikill_2k, st.multikill_3k, st.multikill_4k, st.multikill_5k]) {
                *n += k as u32;
            }
        }
        Run { rounds, multikills, duels: per_match.get(range).unwrap_or_default().iter().sum() }
    }
}

/// `part` as a share of `of`, 0–100.
fn share(part: u32, of: u32) -> Option<f64> {
    (of > 0).then(|| 100.0 * f64::from(part) / f64::from(of))
}

/// A row with `value` of `now` at the end and, under it, how it moved from `then`.
fn stat<T>(
    title: &'static str,
    subtitle: String,
    unit: Unit,
    now: &T,
    then: Option<&T>,
    value: impl Fn(&T) -> Option<f64>,
    cx: &App,
) -> AnyElement {
    let end = v_flex()
        .items_end()
        .child(div().text_sm().font_semibold().font_features(ui::tnum()).child(fmt(unit, value(now))))
        .children(then.map(|then| ui::delta_in(unit, Better::Higher, value(now), value(then), cx)));
    ui::row(title, Some(subtitle.into()), end, cx)
}

fn multikills(now: &Run, then: Option<&Run>, cx: &App) -> AnyElement {
    let rounds = |n: u32| plural(n as usize, "round", "rounds");
    let any = |r: &Run| r.multikills.iter().sum::<u32>();
    let mut rows: Vec<AnyElement> = ["2 kills", "3 kills", "4 kills", "Aces"]
        .into_iter()
        .enumerate()
        .map(|(i, name)| stat(name, rounds(now.multikills[i]), Unit::Percent, now, then, |r| share(r.multikills[i], r.rounds), cx))
        .collect();
    let of = format!("{} of {}", rounds(any(now)), now.rounds);
    rows.push(stat("2 or more", of, Unit::Percent, now, then, |r| share(any(r), r.rounds), cx));
    ui::group("Multikills", Some("Share of your rounds with that many kills".into()), ui::boxed(rows, cx), cx).into_any_element()
}

fn openings(now: &Duels, then: Option<&Duels>, cx: &App) -> AnyElement {
    type Part = fn(&Duels) -> (u32, u32);
    let rows: [(&str, &str, Part); 5] = [
        ("In the opening duel", "rounds", |d| (d.opening_kills + d.opening_deaths, d.rounds)),
        ("Won", "opening duels", |d| (d.opening_kills, d.opening_kills + d.opening_deaths)),
        ("Traded when you die first", "opening deaths", |d| (d.opening_deaths_traded, d.opening_deaths)),
        ("Round won after your opening kill", "opening kills", |d| (d.won_after_opening_kill, d.opening_kills)),
        ("Round won after you die first", "opening deaths", |d| (d.won_after_opening_death, d.opening_deaths)),
    ];
    let rows = rows.map(|(title, of, part)| {
        let (n, d) = part(now);
        stat(title, format!("{n} of {d} {of}"), Unit::Percent, now, then, |x| share(part(x).0, part(x).1), cx)
    });
    ui::group("Opening duels", Some("The first kill of each round".into()), ui::boxed(rows, cx), cx).into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;

    fn rated(before: i32, after: Option<i32>) -> Option<Rank> {
        Some(Rank { kind: Rank::PREMIER, before, after, ..Default::default() })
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
        // Last season's ratings are no start to count from.
        let past = rated(20000, Some(20300)).map(|r| Rank { earlier_season: true, ..r });
        assert_eq!(premier_move(&[rated(12000, Some(12300)), None, past], 10), Some((12000, 1)));
        assert_eq!(premier_move(&[None, past, past], 10), None);
        // The latest rated match is older than your last `last`.
        assert_eq!(premier_move(&[None, None, rated(15000, Some(15100))], 2), None);
    }
}
