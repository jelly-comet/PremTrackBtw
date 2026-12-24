//! Weapons: your numbers with every gun, and how you control the recoil of
//! the automatic ones: your average spray drawn over the gun's pattern.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use cs2_analysis::guns::{Trace, WeaponStats};
use cs2_analysis::weapons::{display_name, magazine};
use cs2_view::data::{self, Summary, Weapons as Data};
use cs2_view::format::plural;
use gpui_kit::component::button::Toggle;

use crate::prelude::*;
use crate::state::{Load, State, follow, load};
use crate::ui::{self, Number};
use crate::chart;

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
/// The pattern's line; yours is in the charts' colour.
const PATTERN: u32 = 0xf97316;
/// How high a spray's chart is.
const CHART: Pixels = px(300.);

pub struct Weapons {
    state: Entity<State>,
    data: Load<(Arc<Summary>, Arc<Data>)>,
    /// The guns whose sprays show, by short name, in the page's order.
    sprays: Vec<(String, Entity<Spray>)>,
    _load: Task<()>,
    _reload: Subscription,
}

impl Weapons {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow(&state, cx, Self::load);
        let mut page = Weapons { state, data: Load::Loading, sprays: Vec::new(), _load: Task::ready(()), _reload: reload };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (summary, weapons) = self.state.update(cx, |state, cx| (state.summary(cx), state.mine(cx, data::weapons)));
        self._load = load(cx, async move { Ok((summary.await?, weapons.await?)) }, |page, read, cx| {
            page.data = read;
            let saved = page.state.read(cx).settings.weapons_sprays.clone();
            page.show(if saved.is_empty() { DEFAULT_SPRAYS.map(String::from).to_vec() } else { saved }, true, cx);
        });
    }

    /// Show the sprays of the guns `wanted`, or of a few others if there are
    /// none of those and `some` are to show.
    fn show(&mut self, wanted: Vec<String>, some: bool, cx: &mut Context<Self>) {
        let Load::Ready((_, w)) = &self.data else { return };
        let offered = offered(w);
        let mut picked: Vec<_> = offered.iter().filter(|(t, _)| wanted.contains(&t.weapon)).collect();
        if picked.is_empty() && some {
            picked = offered.iter().take(DEFAULT_SPRAYS.len()).collect();
        }
        self.sprays = picked.into_iter().map(|(t, pattern)| (t.weapon.clone(), cx.new(|_| Spray::new(t, pattern)))).collect();
    }

    /// Show a gun's spray or hide it, and remember which show.
    fn toggle(&mut self, weapon: &str, on: bool, cx: &mut Context<Self>) {
        let mut wanted: Vec<String> = self.sprays.iter().map(|(w, _)| w.clone()).filter(|w| w != weapon).collect();
        if on {
            wanted.push(weapon.to_string());
        }
        self.state.update(cx, |state, _| state.remember(|settings| settings.weapons_sprays = wanted.clone()));
        self.show(wanted, false, cx);
        cx.notify();
    }

    /// Your sprays over the guns' patterns, for the guns picked.
    fn recoil(&self, w: &Data, width: Pixels, cx: &mut Context<Self>) -> Div {
        let about = "Both lines are mouse movement from the first bullet, at the top. The pattern is the movement that cancels the gun's recoil, \
                     measured from every hit in your saved matches; your spray is how you moved your mouse through your sprays, on average. \
                     Where the two lines cover each other, each bullet went where the first one did.";
        let content = v_flex().gap_3().child(ui::section_title("Recoil control")).child(ui::dim(about, cx));
        let offered = offered(w);
        if offered.is_empty() {
            return content.child(ui::dim("Not enough sprays with automatic guns recorded yet.", cx));
        }
        let toggles = offered.iter().map(|(t, _)| {
            let weapon = t.weapon.clone();
            Toggle::new(SharedString::from(format!("spray-{weapon}")))
                .small()
                .label(display_name(&weapon))
                .checked(self.sprays.iter().any(|(w, _)| *w == weapon))
                .tooltip(plural(t.sprays() as usize, "spray", "sprays"))
                .on_click(cx.listener(move |page, on: &bool, _, cx| page.toggle(&weapon, *on, cx)))
        });
        let toggles = h_flex().flex_wrap().gap_2().children(toggles.collect::<Vec<_>>());
        let charts = self.sprays.iter().map(|(_, spray)| spray.clone().into_any_element());
        content.child(toggles).child(ui::grid(ui::fitting(width, px(280.), 3), charts))
    }
}

/// The guns a spray is offered of, each with its pattern.
fn offered(w: &Data) -> Vec<(&Trace, &Trace)> {
    w.sprays
        .iter()
        .filter(|t| t.sprays() >= MIN_GUN_SPRAYS)
        .filter_map(|t| Some((t, w.patterns.iter().find(|p| p.weapon == t.weapon)?)))
        .collect()
}

impl Render for Weapons {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let w = match &self.data {
            Load::Loading => return ui::spinner_page(),
            Load::Failed(why) => return ui::error_page(why, cx),
            Load::Ready((s, _)) if s.matches.is_empty() => return super::no_matches(s.other_modes, cx),
            Load::Ready((_, w)) => w.clone(),
        };
        let width = ui::content_width(window, super::WIDTH);
        let about = format!(
            "Your numbers with every gun over {}, and how you control the recoil of the automatic ones.",
            super::matches(w.matches)
        );
        let content =
            v_flex().gap_4().child(super::heading("Weapons", about, div(), cx)).children(super::missing(w.missing, "weapon numbers", cx));
        let mut guns = w.weapons.iter().filter(|g| g.shots >= MIN_SHOTS || g.kills > 0).peekable();
        if guns.peek().is_none() {
            return ui::page("weapons", super::WIDTH, content.child(ui::dim("No weapon numbers recorded in your matches yet.", cx)));
        }
        let list = ui::boxed(guns.map(|g| gun_row(g, width, cx)).collect::<Vec<_>>(), cx);
        let hits = "Headshot kills is the share of kills that were headshots; head, chest, stomach, arms and legs are shares of the bullets that hit.";
        let recoil = self.recoil(&w, width, cx);
        let content = content
            .child(v_flex().gap_2().child(ui::section_title("Every gun")).child(list).child(ui::caption(hits, cx)))
            .child(recoil);
        ui::page("weapons", super::WIDTH, content)
    }
}

fn pct(part: u32, whole: u32) -> String {
    if whole == 0 { "–".into() } else { format!("{:.0}%", 100.0 * part as f64 / whole as f64) }
}

/// One gun: its kills and shots, then how they landed. A narrow list drops
/// where the bullets hit first, then damage, then accuracy.
fn gun_row(g: &WeaponStats, width: Pixels, cx: &App) -> AnyElement {
    let body = g.body.total();
    let numbers = [
        ("Kills", g.kills.to_string(), 0),
        ("HS kills", pct(g.headshot_kills, g.kills), 0),
        ("Accuracy", pct(g.hits, g.shots), 3),
        ("Damage", g.damage.to_string(), 2),
        ("Head", pct(g.body.head, body), 1),
        ("Chest", pct(g.body.chest, body), 1),
        ("Stomach", pct(g.body.stomach, body), 1),
        ("Arms", pct(g.body.arms, body), 1),
        ("Legs", pct(g.body.legs, body), 1),
    ]
    .map(|(name, number, drop)| Number::new(name, number, drop));
    ui::number_row(display_name(&g.weapon), format!("{} shots · {} hits", g.shots, g.hits), numbers.into(), width, cx)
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

/// A gun's card: your average spray over its pattern.
struct Spray {
    name: String,
    note: String,
    /// Yours, then the pattern.
    lines: Rc<[Vec<Option<Spot>>; 2]>,
    /// The bullet the pointer is on.
    hover: Option<usize>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Spray {
    fn new(yours: &Trace, pattern: &Trace) -> Self {
        let lines = [your_spots(yours), pattern_spots(pattern)];
        let mut note = plural(yours.sprays() as usize, "spray", "sprays");
        if let Some((miss, bullets)) = average_miss(&lines[0], &lines[1]) {
            note.push_str(&format!(" · {miss:.1}° off the pattern on average over {}", plural(bullets, "bullet", "bullets")));
        }
        Spray { name: display_name(&yours.weapon), note, lines: Rc::new(lines), hover: None, bounds: Rc::default() }
    }

    /// The bullet drawn at most 12 pixels from the pointer.
    fn bullet_at(&self, pointer: gpui_kit::Point<Pixels>) -> Option<usize> {
        let area = self.bounds.get();
        let at = pointer - area.origin;
        let (px, py) = (f64::from(at.x.as_f32()), f64::from(at.y.as_f32()));
        let place = frame(&self.lines, area.size);
        let spots = self.lines.iter().flat_map(|line| line.iter().enumerate()).filter_map(|(i, spot)| {
            let (x, y) = place((*spot)?);
            Some((i, (x - px).hypot(y - py)))
        });
        spots.min_by(|a, b| a.1.total_cmp(&b.1)).filter(|(_, distance)| *distance <= 12.0).map(|(i, _)| i)
    }

    fn about(&self, bullet: usize) -> String {
        let mut text = format!("Bullet {}", bullet + 1);
        if let (Some(a), Some(b)) = (self.lines[0][bullet], self.lines[1][bullet]) {
            text.push_str(&format!(" · {:.1}° off the pattern", (a.0 - b.0).hypot(a.1 - b.1)));
        }
        text
    }
}

impl Render for Spray {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = [cx.theme().chart_2, rgb(PATTERN).into()];
        let legend = |name: &'static str, color: Hsla| h_flex().gap_1().child(div().w(px(14.)).h(px(4.)).bg(color)).child(ui::caption(name, cx));
        let (lines, bounds, axis) = (self.lines.clone(), self.bounds.clone(), cx.theme().border);
        let hover = self.hover;
        let area = canvas(
            move |area, _, _| bounds.set(area),
            move |area, _, window, _| {
                let place = frame(&lines, area.size);
                let at = |spot: Spot| {
                    let (x, y) = place(spot);
                    area.origin + point(px(x as f32), px(y as f32))
                };
                // Where every bullet of a perfect spray goes.
                let x = at((0.0, 0.0)).x;
                chart::line(window, &[point(x, area.top()), point(x, area.bottom())], 1.0, axis, None);
                // The pattern first, so yours is over it. A gap is bridged.
                for (spots, color) in lines.iter().zip(colors).rev() {
                    let points: Vec<_> = spots.iter().flatten().map(|s| at(*s)).collect();
                    chart::line(window, &points, 2.0, color.opacity(0.9), None);
                    for p in points {
                        chart::dot(window, p, 2.5, color, None);
                    }
                    if let Some(spot) = hover.and_then(|i| spots[i]) {
                        chart::dot(window, at(spot), 5.0, color, None);
                    }
                }
            },
        )
        .size_full();
        let area = div()
            .id("spray")
            .h(CHART)
            .role(Role::Image)
            .aria_label(format!("{}: your average spray over the gun's recoil pattern", self.name))
            .child(area)
            .on_mouse_move(cx.listener(|spray, event: &MouseMoveEvent, _, cx| {
                let hover = spray.bullet_at(event.position);
                if hover != spray.hover {
                    spray.hover = hover;
                    cx.notify();
                }
            }));
        ui::card(cx)
            .child(
                h_flex()
                    .gap_3()
                    .child(div().flex_1().min_w_0().truncate().font_semibold().child(self.name.clone()))
                    .child(legend("You", colors[0]))
                    .child(legend("Pattern", colors[1])),
            )
            .child(area)
            .child(ui::caption(self.hover.map_or_else(|| self.note.clone(), |i| self.about(i)), cx))
    }
}

/// Degrees to pixels, one scale for both axes so the shapes stay true:
/// the first bullet sits at the top middle, with room for every point.
fn frame(lines: &[Vec<Option<Spot>>; 2], area: Size<Pixels>) -> impl Fn(Spot) -> (f64, f64) + use<> {
    const PAD: f64 = 16.0;
    let (w, h) = (f64::from(area.width.as_f32()), f64::from(area.height.as_f32()));
    let spots = || lines.iter().flatten().flatten();
    let side = spots().map(|s| s.0.abs()).fold(1.0, f64::max);
    let down = spots().map(|s| s.1).fold(2.0, f64::max);
    let up = spots().map(|s| -s.1).fold(0.5, f64::max);
    let scale = ((w - 2.0 * PAD) / (2.0 * side)).min((h - 2.0 * PAD) / (up + down));
    let (ox, oy) = (w / 2.0, PAD + up * scale);
    move |(x, y)| (ox + x * scale, oy + y * scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    // GPUI has a `test` of its own.
    use core::prelude::v1::test;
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
