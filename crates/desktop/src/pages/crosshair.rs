//! Crosshair: the crosshair you played each match with, read from the
//! demos, and how you did with each. The newest is your current one.

use std::sync::Arc;

use cs2_analysis::crosshair::{Crosshair as Code, Drawing, Outline, Rect, Shape};
use cs2_view::data::{self, CrosshairUse, Crosshairs, Summary};
use cs2_view::format::{date, plural};
use gpui_kit::component::IconName;
use gpui_kit::component::button::{Button, ButtonVariants as _};

use crate::prelude::*;
use crate::state::{Load, State, follow, load, toast};
use crate::ui;

/// How much larger than on a 1080p screen the crosshairs are drawn.
const ZOOM_LARGE: f64 = 3.0;
const ZOOM_SMALL: f64 = 2.0;

pub struct Crosshair {
    state: Entity<State>,
    data: Load<(Arc<Summary>, Arc<Crosshairs>)>,
    /// The code of the one whose numbers show; else your current one.
    picked: Option<String>,
    _load: Task<()>,
    _reload: Subscription,
}

impl Crosshair {
    pub fn new(state: Entity<State>, cx: &mut Context<Self>) -> Self {
        let reload = follow(&state, cx, Self::load);
        let mut page = Crosshair { state, data: Load::Loading, picked: None, _load: Task::ready(()), _reload: reload };
        page.load(cx);
        page
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        let (summary, crosshairs) = self.state.update(cx, |state, cx| (state.summary(cx), state.mine(cx, data::crosshairs)));
        self._load = load(cx, async move { Ok((summary.await?, crosshairs.await?)) }, |page, read, _| page.data = read);
    }

    /// The crosshair picked: drawn large with its code, its numbers, and its settings.
    fn detail(&self, u: &CrosshairUse, current: bool, width: Pixels, cx: &App) -> Div {
        let title = if current { "Your current crosshair".to_string() } else { format!("Used {}", super::when(u.played.first, u.played.last)) };
        let (state, code) = (self.state.clone(), u.code.clone());
        let copy = Button::new("copy")
            .ghost()
            .xsmall()
            .icon(IconName::Copy)
            .tooltip("Copy the crosshair code, to paste it into the game")
            .on_click(move |_, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string(code.clone()));
                toast(&state, "Crosshair code copied", cx);
            });
        let shown = ui::card(cx).child(preview(u.crosshair.clone(), px(220.), ZOOM_LARGE, cx)).child(
            h_flex()
                .gap_2()
                .child(div().flex_1().min_w_0().truncate().text_xs().font_family(cx.theme().mono_font_family.clone()).child(u.code.clone()))
                .child(copy),
        );
        let settings = match &u.crosshair {
            Some(c) => v_flex().gap_3().child(ui::section_title("Settings")).child(settings(c, width, cx)),
            None => ui::dim("This app can't read this crosshair code, so it can't draw it or show its settings.", cx),
        };
        v_flex()
            .gap_3()
            .child(ui::section_title(title))
            .child(super::beside(width, |width| super::performance(&u.played, &super::AIM_TILES, width, cx), shown))
            .child(settings)
    }
}

impl Render for Crosshair {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let x = match self.data.ready(cx) {
            Ok((s, _)) if s.matches.is_empty() => return super::no_matches(s.other_modes, cx),
            Ok((_, x)) => x.clone(),
            Err(page) => return page,
        };
        let width = ui::content_width(window, super::WIDTH);
        let about = match x.uses.len() {
            0 => "The crosshair you play each match with, read from its demo, and how you do with it.".to_string(),
            n => format!(
                "{} you played with, read from the demos, and how you did with each. Pick one to see its numbers.",
                plural(n, "crosshair", "crosshairs")
            ),
        };
        let content =
            v_flex().gap_4().child(super::heading("Crosshair", about, div(), cx)).children(super::missing(x.missing, "a crosshair", cx));
        if x.uses.is_empty() {
            return ui::page("crosshair", super::WIDTH, content.child(ui::dim("No crosshair recorded in your matches yet.", cx)));
        }
        let picked = x.uses.iter().position(|u| Some(&u.code) == self.picked.as_ref()).unwrap_or(0);
        let cards = x.uses.iter().enumerate().map(|(i, u)| {
            let code = u.code.clone();
            let label = format!("Crosshair last used {}", date(u.played.last));
            let card = card(u, i == 0, i == picked, cx);
            super::pick_card(("crosshair", i), label, card, cx, move |page: &mut Self| page.picked = Some(code.clone()))
        });
        let cards = ui::grid(ui::fitting(width, px(220.), 4), cards.collect::<Vec<_>>());
        let content = content
            .child(self.detail(&x.uses[picked], picked == 0, width, cx))
            .child(ui::section_title("Every crosshair"))
            .child(cards);
        ui::page("crosshair", super::WIDTH, content)
    }
}

/// The crosshair's settings as small tiles, as the game names them.
fn settings(c: &Code, width: Pixels, cx: &App) -> Div {
    let yes_no = |b: bool| if b { "On" } else { "Off" }.to_string();
    let outline = match c.outline {
        Outline::None => "Off".to_string(),
        Outline::Full => "On".to_string(),
        Outline::Half => "Half".to_string(),
    };
    let [r, g, b, a] = c.color;
    let rows = [
        ("Style", c.style_name().to_string(), String::new()),
        ("Colour", c.hex(), format!("{r}, {g}, {b}")),
        ("Alpha", format!("{a}"), "of 255".into()),
        ("Length", format!("{}", c.length), String::new()),
        ("Thickness", format!("{}", c.thickness), String::new()),
        ("Gap", format!("{}", c.gap), String::new()),
        ("Outline", outline, String::new()),
        ("Centre dot", yes_no(c.center_dot), String::new()),
        ("T style", yes_no(c.t_style), String::new()),
        ("Follow recoil", yes_no(c.follow_recoil), String::new()),
        ("Screen height", format!("{}", c.screen_height), "pixels it was made on".into()),
    ];
    let tiles = rows.map(|(title, value, note)| {
        ui::card(cx)
            .p_3()
            .gap_0()
            .child(ui::caption(title, cx))
            .child(h_flex().gap_2().items_baseline().child(div().font_semibold().font_features(ui::tnum()).child(value)).child(ui::caption(note, cx)))
            .into_any_element()
    });
    ui::grid(ui::fitting(width, px(170.), 6), tiles)
}

/// A crosshair in the list: drawn small, when it was used last, and how you did.
fn card(u: &CrosshairUse, current: bool, picked: bool, cx: &App) -> Div {
    let top = h_flex()
        .items_start()
        .child(v_flex().flex_1().child(ui::caption("Last used", cx)).child(div().text_sm().font_semibold().child(date(u.played.last))))
        .when(current, |d| d.child(super::in_use("Current", cx)));
    super::choice(picked, cx)
        .child(top)
        .child(preview(u.crosshair.clone(), px(110.), ZOOM_SMALL, cx))
        .child(super::performance_lines(&u.played, &["rating", "hs_kills"], cx))
}

/// The crosshair over a plain scene, `zoom` times its size on a 1080p screen.
pub(super) fn preview(c: Option<Code>, height: Pixels, zoom: f64, cx: &App) -> impl IntoElement {
    let about = match &c {
        Some(c) => format!("Crosshair preview: {}, {}", c.style_name(), c.hex()),
        None => "No preview: unreadable crosshair code".to_string(),
    };
    let area = canvas(
        |_, _, _| (),
        move |area, _, window, _| {
            // A wall and a floor, in the muted colours of a map.
            let bands = [(0.0, 0.58, 0x6b7380, 0x8f8778), (0.58, 0.62, 0x8f8778, 0x706657), (0.62, 1.0, 0x706657, 0x544d42)];
            for (from, to, above, below) in bands {
                let band = Bounds::from_corners(
                    point(area.left(), area.top() + area.size.height * from),
                    point(area.right(), area.top() + area.size.height * to),
                );
                let colors = linear_gradient(180., linear_color_stop(rgb(above), 0.), linear_color_stop(rgb(below), 1.));
                window.paint_quad(fill(band, colors));
            }
            if let Some(c) = &c {
                let (w, h) = (f64::from(area.size.width.as_f32()), f64::from(area.size.height.as_f32()));
                paint(&Drawing::of(c, (w / 2.0).floor(), (h / 2.0).floor(), zoom), c, area.origin, window);
            }
        },
    )
    .size_full();
    div().id("preview").h(height).rounded(cx.theme().radius).overflow_hidden().role(Role::Image).aria_label(about).child(area)
}

fn paint(d: &Drawing, c: &Code, origin: gpui_kit::Point<Pixels>, window: &mut Window) {
    let color = |[r, g, b, a]: [u8; 4]| Hsla::from(rgba(u32::from_be_bytes([r, g, b, a])));
    let bounds = |(x, y, w, h): Rect| Bounds::new(origin + point(px(x as f32), px(y as f32)), size(px(w as f32), px(h as f32)));
    let (inner, edge) = (color(c.color), color(c.outline_color));
    if let Some(((x, y), radius, shape)) = d.ring {
        let mut ring = |extra: f64, color: Hsla| {
            let r = radius + d.thick / 2.0 + extra;
            let quad = outline(bounds((x - r, y - r, 2.0 * r, 2.0 * r)), color, BorderStyle::Solid).border_widths(px((d.thick + 2.0 * extra) as f32));
            window.paint_quad(if matches!(shape, Shape::Circle) { quad.corner_radii(px(r as f32)) } else { quad });
        };
        if d.outline > 0.0 {
            ring(d.outline, edge);
        }
        ring(0.0, inner);
    }
    if d.outline > 0.0 {
        let o = d.outline;
        for &(x, y, w, h) in &d.rects {
            window.paint_quad(fill(bounds((x - o, y - o, w + 2.0 * o, h + 2.0 * o)), edge));
        }
    }
    for &rect in &d.rects {
        window.paint_quad(fill(bounds(rect), inner));
    }
}
