//! The text and marks on the pictures, as a coach would put them there with a
//! marker: white words, one bright green-yellow for the player and what matters, one red for
//! danger, and rings and lines drawn by hand.
//!
//! Everything keeps out of what TikTok covers: the top 200 pixels, the bottom
//! 400 and the right 130 of a picture 1920 high.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex};

use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont, point};
use cs2_analysis::replay::{BombAction, Clock, Side};
use cs2_analysis::weapons::display_name;
use cs2_analysis::win::{Curve, engine};

use crate::claim::Claim;
use crate::plan::{Camera, Line, Part, Picture, Plan, Scene};
use crate::take::{Pose, Take};
use crate::world::{V3, World, add, cross, dot, length, scale, sub, unit};

type Rgb = [u8; 3];
const PAPER: Rgb = [250, 246, 236];
const INK: Rgb = [16, 18, 24];
/// Words that are still to be said.
const LATER: Rgb = [146, 146, 148];
/// As the player glows in the pictures.
const ACCENT: Rgb = [214, 255, 58];
const RED: Rgb = [255, 77, 61];
const T: Rgb = [240, 166, 74];
const CT: Rgb = [104, 178, 240];

/// The picture all sizes below are for.
const WIDE: f32 = 1080.0;
/// The free part of it.
const LEFT: f32 = 60.0;
const RIGHT: f32 = 950.0;
const CAPTION_Y: f32 = 1370.0;

static HEAVY: LazyLock<FontRef<'static>> = LazyLock::new(|| {
    FontRef::try_from_slice(include_bytes!("../assets/fonts/BarlowCondensed-ExtraBold.ttf")).expect("a font we ship")
});
static PLAIN: LazyLock<FontRef<'static>> = LazyLock::new(|| {
    FontRef::try_from_slice(include_bytes!("../assets/fonts/BarlowCondensed-SemiBold.ttf")).expect("a font we ship")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum Face {
    Heavy,
    Plain,
}

impl Face {
    fn font(self) -> &'static FontRef<'static> {
        match self {
            Face::Heavy => &HEAVY,
            Face::Plain => &PLAIN,
        }
    }
}

/// Text as a mask, with a wider one around it for the dark edge.
struct Stamp {
    width: usize,
    height: usize,
    /// Around the text, for the edge.
    margin: f32,
    /// How far the text moves the pen, and its letters' height.
    advance: f32,
    capital: f32,
    text: Vec<u8>,
    edge: Vec<u8>,
}

impl Stamp {
    /// `size` is the font's height, `edge` the width of the dark edge, in pixels.
    fn new(text: &str, face: Face, size: f32, edge: f32) -> Stamp {
        let font = face.font();
        let scaled = font.as_scaled(PxScale::from(size));
        let margin = edge.ceil() + 2.0;
        let baseline = margin + scaled.ascent();
        let mut pen = margin;
        let mut glyphs: Vec<Glyph> = Vec::new();
        for c in text.chars() {
            let id = font.glyph_id(c);
            if let Some(last) = glyphs.last() {
                pen += scaled.kern(last.id, id);
            }
            glyphs.push(id.with_scale_and_position(size, point(pen, baseline)));
            pen += scaled.h_advance(id);
        }
        let (width, height) = ((pen + margin).ceil() as usize, (baseline - scaled.descent() + margin).ceil() as usize);
        let mut mask = vec![0u8; width * height];
        for outline in glyphs.into_iter().filter_map(|g| font.outline_glyph(g)) {
            let corner = outline.px_bounds().min;
            outline.draw(|x, y, cover| {
                let (x, y) = (x as i32 + corner.x as i32, y as i32 + corner.y as i32);
                if x >= 0 && y >= 0 && (x as usize) < width && (y as usize) < height {
                    let at = &mut mask[y as usize * width + x as usize];
                    *at = (*at).max((cover * 255.0) as u8);
                }
            });
        }
        let capital = font.outline_glyph(font.glyph_id('H').with_scale(size)).map_or(size * 0.7, |h| h.px_bounds().height());
        let edge = if edge > 0.0 { grown(&mask, width, edge) } else { Vec::new() };
        Stamp { width, height, margin, advance: pen - margin, capital, text: mask, edge }
    }
}

/// The largest value within `by` pixels of each pixel.
fn grown(mask: &[u8], width: usize, by: f32) -> Vec<u8> {
    let mut out = mask.to_vec();
    for (ring, steps) in [(by, 28), (by * 0.5, 12)] {
        for i in 0..steps {
            let angle = i as f32 / steps as f32 * std::f32::consts::TAU;
            let (dx, dy) = ((angle.cos() * ring).round() as i32, (angle.sin() * ring).round() as i32);
            let shift = dy as isize * width as isize + dx as isize;
            for i in (-shift).max(0)..(mask.len() as isize - shift.max(0)) {
                let from = mask[(i + shift) as usize];
                if from > out[i as usize] {
                    out[i as usize] = from;
                }
            }
        }
    }
    out
}

fn stamp(text: &str, face: Face, size: f32, edge: f32) -> Arc<Stamp> {
    type Key = (String, Face, u32, u32);
    static MADE: LazyLock<Mutex<HashMap<Key, Arc<Stamp>>>> = LazyLock::new(Default::default);
    let key = (text.to_owned(), face, (size * 4.0) as u32, (edge * 4.0) as u32);
    if let Some(made) = MADE.lock().expect("no one panics here").get(&key) {
        return made.clone();
    }
    let made = Arc::new(Stamp::new(text, face, size, edge));
    let mut all = MADE.lock().expect("no one panics here");
    // Films say a few hundred words; clocks and percentages add some.
    if all.len() > 3000 {
        all.clear();
    }
    all.insert(key, made.clone());
    made
}

/// A picture to draw on, in units of the 1080 wide film.
struct Canvas<'a> {
    picture: &'a mut Picture,
    scale: f32,
}

#[derive(Clone, Copy)]
struct Words<'t> {
    text: &'t str,
    face: Face,
    size: f32,
    ink: Rgb,
    edge: f32,
    alpha: f32,
    /// How much larger or smaller than `size`, around the middle.
    zoom: f32,
}

impl<'t> Words<'t> {
    fn new(text: &'t str, face: Face, size: f32, ink: Rgb) -> Words<'t> {
        Words { text, face, size, ink, edge: 0.0, alpha: 1.0, zoom: 1.0 }
    }

    /// Dark around the letters, for text right on the picture.
    fn edged(self) -> Words<'t> {
        Words { edge: self.size * 0.075, ..self }
    }

    fn alpha(self, alpha: f32) -> Words<'t> {
        Words { alpha: self.alpha * alpha.clamp(0.0, 1.0), ..self }
    }

    fn zoom(self, zoom: f32) -> Words<'t> {
        Words { zoom, ..self }
    }
}

impl Canvas<'_> {
    fn mix(&mut self, x: usize, y: usize, ink: Rgb, cover: f32) {
        let width = self.picture.width;
        let pixel = &mut self.picture.pixels[y * width + x];
        let k = (cover * 256.0) as i32;
        for (p, i) in pixel.iter_mut().zip(ink) {
            *p = (i32::from(*p) + (((i32::from(i) - i32::from(*p)) * k) >> 8)) as u8;
        }
    }

    /// Fills where `inside` (the distance to the shape's edge in film units,
    /// negative inside) says, within a box.
    fn shape(&mut self, [x0, y0, x1, y1]: [f32; 4], ink: Rgb, alpha: f32, inside: impl Fn(f32, f32) -> f32) {
        let s = self.scale;
        let span = |a: f32, b: f32, most: usize| -> Range<usize> {
            let (a, b) = ((a * s - 1.0).max(0.0), (b * s + 1.0).clamp(0.0, most as f32));
            a as usize..b as usize
        };
        for y in span(y0, y1, self.picture.height) {
            for x in span(x0, x1, self.picture.width) {
                let away = inside((x as f32 + 0.5) / s, (y as f32 + 0.5) / s) * s;
                let cover = (0.5 - away).clamp(0.0, 1.0) * alpha;
                if cover > 0.004 {
                    self.mix(x, y, ink, cover);
                }
            }
        }
    }

    /// A box with round corners.
    fn slab(&mut self, [x0, y0, x1, y1]: [f32; 4], round: f32, ink: Rgb, alpha: f32) {
        let (cx, cy, hx, hy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 - x0) / 2.0 - round, (y1 - y0) / 2.0 - round);
        self.shape([x0, y0, x1, y1], ink, alpha, |x, y| {
            let (dx, dy) = ((x - cx).abs() - hx, (y - cy).abs() - hy);
            dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round
        });
    }

    /// A stroke of the marker behind a word: a leaning box, a little uneven.
    fn swipe(&mut self, [x0, y0, x1, y1]: [f32; 4], drawn: f32, ink: Rgb, alpha: f32) {
        let lean = (y1 - y0) * 0.12;
        let end = x0 + (x1 - x0) * drawn;
        self.shape([x0 - lean, y0 - 4.0, end + lean, y1 + 4.0], ink, alpha, |x, y| {
            let up = (y1 - y) / (y1 - y0);
            let wave = 2.2 * (x * 0.021).sin() + 1.2 * (x * 0.057 + 1.0).sin();
            let side = (x0 - lean + lean * 2.0 * up - x).max(x - (end - lean + lean * 2.0 * up));
            side.max(y0 + wave - y).max(y - y1 - wave * 0.6)
        });
    }

    /// A line from `a` to `b`, thicker in the middle as drawn by hand.
    fn stroke(&mut self, a: [f32; 2], b: [f32; 2], width: f32, ink: Rgb, alpha: f32) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let long = (dx * dx + dy * dy).max(1e-6);
        let around = [a[0].min(b[0]) - width, a[1].min(b[1]) - width, a[0].max(b[0]) + width, a[1].max(b[1]) + width];
        self.shape(around, ink, alpha, |x, y| {
            let t = (((x - a[0]) * dx + (y - a[1]) * dy) / long).clamp(0.0, 1.0);
            (x - a[0] - t * dx).hypot(y - a[1] - t * dy) - width / 2.0
        });
    }

    /// A ring around something, drawn in one go: it starts at the top right and
    /// ends a little past its start, not quite meeting it.
    fn ring(&mut self, [cx, cy]: [f32; 2], [rx, ry]: [f32; 2], drawn: f32, width: f32, ink: Rgb, alpha: f32) {
        let (ex, ey) = (rx * 1.1 + width, ry * 1.1 + width);
        self.shape([cx - ex, cy - ey, cx + ex, cy + ey], ink, alpha, |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let first = (dx / rx).atan2(dy / ry) / std::f32::consts::TAU + 0.65;
            let first = first - first.floor();
            let mut best = f32::MAX;
            for turn in [first, first + 1.0] {
                if turn > drawn * 1.1 {
                    continue;
                }
                let grow = 0.95 + 0.09 * turn;
                let (a, b) = (rx * grow, ry * grow);
                let k = (dx / a).hypot(dy / b).max(1e-4);
                let slope = (dx / (a * a)).hypot(dy / (b * b)) / k;
                let thick = width * (0.36 + 0.2 * (turn * 9.0).sin().abs());
                best = best.min((k - 1.0).abs() / slope.max(1e-6) - thick);
            }
            best
        });
    }

    fn blit(&mut self, mask: &[u8], of: &Stamp, [left, top]: [f32; 2], zoom: f32, ink: Rgb, alpha: f32) {
        let (w, h) = (of.width as f32 * zoom, of.height as f32 * zoom);
        let get = |x: i32, y: i32| -> f32 {
            let inside = x >= 0 && y >= 0 && (x as usize) < of.width && (y as usize) < of.height;
            if inside { f32::from(mask[y as usize * of.width + x as usize]) } else { 0.0 }
        };
        let end = |a: f32, most: usize| a.ceil().clamp(0.0, most as f32) as usize;
        for y in top.max(0.0) as usize..end(top + h, self.picture.height) {
            for x in left.max(0.0) as usize..end(left + w, self.picture.width) {
                let (u, v) = ((x as f32 + 0.5 - left) / zoom - 0.5, (y as f32 + 0.5 - top) / zoom - 0.5);
                let (i, j) = (u.floor(), v.floor());
                let (fu, fv) = (u - i, v - j);
                let (i, j) = (i as i32, j as i32);
                let upper = get(i, j) * (1.0 - fu) + get(i + 1, j) * fu;
                let lower = get(i, j + 1) * (1.0 - fu) + get(i + 1, j + 1) * fu;
                let cover = (upper * (1.0 - fv) + lower * fv) / 255.0 * alpha;
                if cover > 0.004 {
                    self.mix(x, y, ink, cover);
                }
            }
        }
    }

    fn width(&self, words: Words) -> f32 {
        stamp(words.text, words.face, words.size * self.scale, 0.0).advance / self.scale * words.zoom
    }

    /// Draws text with its left edge at `x` and its capitals centred on `y`.
    /// Returns how wide it is.
    fn text(&mut self, words: Words, x: f32, y: f32) -> f32 {
        let s = self.scale;
        let made = stamp(words.text, words.face, words.size * s, words.edge * s);
        let font = words.face.font().as_scaled(PxScale::from(words.size * s));
        let middle = made.margin + font.ascent() - made.capital / 2.0;
        let corner = [x * s - made.margin * words.zoom, y * s - middle * words.zoom];
        if words.edge > 0.0 {
            // The edge sits a touch lower, as a shadow.
            let lower = [corner[0], corner[1] + words.edge * s * 0.45];
            self.blit(&made.edge, &made, lower, words.zoom, INK, words.alpha * 0.55);
            self.blit(&made.edge, &made, corner, words.zoom, INK, words.alpha);
        }
        self.blit(&made.text, &made, corner, words.zoom, words.ink, words.alpha);
        made.advance / s * words.zoom
    }

    fn centred(&mut self, words: Words, x: f32, y: f32) -> f32 {
        let width = self.width(words);
        self.text(words, x - width / 2.0, y)
    }
}

/// From 0 to 1 over `over` seconds, fast first.
fn ease(since: f32, over: f32) -> f32 {
    let t = (since / over).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// From 0 past 1 and back, over about a fifth of a second.
fn pop(since: f32) -> f32 {
    let t = (since / 0.2).clamp(0.0, 1.0) - 1.0;
    1.0 + 2.7 * t * t * t + 1.7 * t * t
}

/// Shown from `start` to `end`: comes in and goes out quickly.
fn shown(second: f32, start: f32, end: f32) -> f32 {
    ((second - start) / 0.12).min((end - second) / 0.18).clamp(0.0, 1.0)
}

/// Where a point of the map is in the picture, and how far it is in front.
struct View {
    camera: Camera,
    right: V3,
    up: V3,
    ahead: V3,
    /// Film units per unit of width at distance 1.
    zoom: f32,
    middle: [f32; 2],
}

impl View {
    fn new(camera: &Camera, height: f32) -> View {
        let ahead = unit(sub(camera.target, camera.eye));
        let flat = cross(ahead, [0.0, 0.0, 1.0]);
        let flat = if length(flat) < 1e-4 { [0.0, -1.0, 0.0] } else { unit(flat) };
        let high = cross(flat, ahead);
        let (sin, cos) = camera.roll.to_radians().sin_cos();
        let right = sub(scale(flat, cos), scale(high, sin));
        let up = add(scale(high, cos), scale(flat, sin));
        let zoom = height / 2.0 / (camera.fov.to_radians() / 2.0).tan();
        View { camera: *camera, right, up, ahead, zoom, middle: [WIDE / 2.0, height / 2.0] }
    }

    /// `(x, y, distance)`; `None` behind the camera.
    fn point(&self, at: V3) -> Option<[f32; 3]> {
        let away = sub(at, self.camera.eye);
        let far = dot(away, self.ahead);
        (far > 8.0).then(|| {
            let k = self.zoom / far;
            [self.middle[0] + dot(away, self.right) * k, self.middle[1] - dot(away, self.up) * k, far]
        })
    }

    /// Both ends of a line, cut where it goes behind the camera.
    fn line(&self, a: V3, b: V3) -> Option<[[f32; 2]; 2]> {
        let far = |p: V3| dot(sub(p, self.camera.eye), self.ahead) - 9.0;
        let (fa, fb) = (far(a), far(b));
        if fa <= 0.0 && fb <= 0.0 {
            return None;
        }
        let cut = add(a, scale(sub(b, a), fa / (fa - fb)));
        let (a, b) = (if fa < 0.0 { cut } else { a }, if fb < 0.0 { cut } else { b });
        let flat = |p: V3| self.point(p).map(|p| [p[0], p[1]]);
        Some([flat(a)?, flat(b)?])
    }
}

fn eyes(pose: &Pose) -> V3 {
    add(pose.at, [0.0, 0.0, 64.0 - 18.0 * pose.crouch])
}

/// Some words shown at once, from `start` to `end`.
struct Caption {
    start: f32,
    end: f32,
    /// In one or two rows.
    rows: Vec<Vec<CaptionWord>>,
}

struct CaptionWord {
    start: f32,
    text: String,
    key: bool,
}

/// Words worth the marker. Numbers always are.
const KEY_WORDS: &[&str] = &[
    "ace", "alone", "bomb", "clutch", "dead", "deadly", "defuse", "defused", "exposed", "flash", "gone", "headshot", "lost", "mistake",
    "never", "nobody", "opening", "planted", "smoke", "stop", "trade", "traded", "wait", "win", "won",
];

const NUMBERS: &[&str] = &[
    "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven", "twelve", "thirteen", "fourteen", "fifteen",
    "sixteen", "seventeen", "eighteen", "nineteen", "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety", "hundred",
];

fn is_key(word: &str) -> bool {
    let bare: String = word.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect();
    let number = |part: &str| NUMBERS.contains(&part);
    bare.chars().any(|c| c.is_ascii_digit()) || word.to_lowercase().split(|c: char| !c.is_alphabetic()).any(number) || KEY_WORDS.contains(&bare.as_str())
}

fn captions(lines: &[Line]) -> Vec<Caption> {
    const MOST_WORDS: usize = 4;
    const MOST_LETTERS: usize = 21;
    const ROW: usize = 13;
    let mut all: Vec<Caption> = Vec::new();
    for line in lines {
        let words: Vec<&(f32, f32, String)> = line.words.iter().filter(|w| !w.2.trim().is_empty()).collect();
        let letters = |words: &[&(f32, f32, String)]| words.iter().map(|w| w.2.chars().count() + 1).sum::<usize>();
        let mut groups: Vec<&[&(f32, f32, String)]> = vec![];
        for phrase in words.split_inclusive(|w| w.2.ends_with(['.', ',', '!', '?', ':', ';'])) {
            // How well a group reads: near two thirds full, and no word alone.
            let cost = |group: &[&(f32, f32, String)]| {
                let long = letters(group);
                let over = long.saturating_sub(MOST_LETTERS + 1) * 100;
                over + long.abs_diff(MOST_LETTERS * 2 / 3).pow(2) + if group.len() == 1 { 150 } else { 0 }
            };
            // The best way to split the first `n` words: its cost, and where
            // its last group starts.
            let mut best: Vec<(usize, usize)> = vec![(0, 0)];
            for n in 1..=phrase.len() {
                let last = (n.saturating_sub(MOST_WORDS)..n).map(|from| (best[from].0 + cost(&phrase[from..n]), from));
                best.push(last.min().expect("a word is there"));
            }
            let (mut end, first) = (phrase.len(), groups.len());
            while end > 0 {
                groups.insert(first, &phrase[best[end].1..end]);
                end = best[end].1;
            }
        }
        for group in groups.into_iter().filter(|g| !g.is_empty()) {
            let key = group.iter().rposition(|w: &&(f32, f32, String)| w.2.chars().any(|c| c.is_ascii_digit())).or(group.iter().rposition(|w| is_key(&w.2)));
            let letters: usize = group.iter().map(|w| w.2.chars().count() + 1).sum();
            let mut rows: Vec<Vec<CaptionWord>> = vec![vec![]];
            let mut row = 0;
            for (i, word) in group.iter().enumerate() {
                if letters > ROW + 1 && rows.len() == 1 && row > 0 && row + word.2.chars().count() > ROW.min(letters / 2 + 2) {
                    rows.push(vec![]);
                }
                row += word.2.chars().count() + 1;
                let text = word.2.trim_end_matches([',', '.', ';', ':']).to_uppercase();
                rows.last_mut().expect("has one").push(CaptionWord { start: word.0, text, key: key == Some(i) });
            }
            all.push(Caption { start: group[0].0, end: group[group.len() - 1].1 + 0.45, rows });
        }
    }
    for i in 1..all.len() {
        all[i - 1].end = all[i - 1].end.min(all[i].start);
    }
    all
}

/// The win chance moving by a lot, shown as it happens.
struct Swing {
    start: f32,
    /// When the second number starts to run.
    turn: f32,
    before: f64,
    after: f64,
}

struct Notice {
    second: f32,
    killer: Option<u8>,
    victim: u8,
    weapon: String,
    headshot: bool,
}

/// An enemy with the hero in view, from the first to the last tick.
struct Seen {
    by: u8,
    from: i32,
    to: i32,
}

pub struct Overlay<'a> {
    /// The second round shown is a good one too: there was no mistake to show.
    encore: bool,
    plan: &'a Plan,
    takes: &'a [Take],
    captions: Vec<Caption>,
    curves: Vec<Curve>,
    swings: Vec<Swing>,
    /// Per scene, and per take.
    notices: Vec<Vec<Notice>>,
    seen: Vec<Vec<Seen>>,
}

/// The film second a scene shows a tick at, if it does.
fn second_of(scene: &Scene, tick: f64) -> Option<f32> {
    let i = scene.time.windows(2).position(|w| w[0].1 <= tick && tick <= w[1].1 && w[1].1 > w[0].1)?;
    let (a, b) = (scene.time[i], scene.time[i + 1]);
    Some(a.0 + (b.0 - a.0) * ((tick - a.1) / (b.1 - a.1)) as f32)
}

impl<'a> Overlay<'a> {
    /// `world` is the round's map, to know who sees the hero. `encore`: the
    /// second round is no mistake.
    pub fn new(plan: &'a Plan, takes: &'a [Take], world: Option<&World>, encore: bool) -> Overlay<'a> {
        let curves: Vec<Curve> = takes.iter().map(|t| Curve::of(&t.replay, engine())).collect();
        let mut overlay = Overlay { encore, plan, takes, captions: captions(&plan.lines), curves, swings: vec![], notices: vec![], seen: vec![] };
        overlay.notices = plan.scenes.iter().map(|scene| overlay.kills(scene)).collect();
        overlay.swings = overlay.swings();
        overlay.seen = takes.iter().map(|take| overlay.watchers(take, world)).collect();
        overlay
    }

    fn hero(&self, take: &Take) -> Option<u8> {
        take.replay.players.iter().position(|p| p.steamid == self.plan.hero).map(|i| i as u8)
    }

    fn hero_side(&self, take: &Take) -> Side {
        self.hero(take).map_or(Side::T, |h| take.replay.players[usize::from(h)].side)
    }

    /// The hero's side's chance to win the round.
    fn chance(&self, take: usize, tick: f64) -> f64 {
        let t = self.curves[take].at(tick);
        if self.hero_side(&self.takes[take]) == Side::T { t } else { 1.0 - t }
    }

    fn kills(&self, scene: &Scene) -> Vec<Notice> {
        let kills = self.takes[scene.take].replay.kills.iter().filter_map(|k| {
            let second = second_of(scene, k.tick.into())?;
            Some(Notice { second, killer: k.killer, victim: k.victim, weapon: display_name(&k.weapon), headshot: k.headshot })
        });
        kills.collect()
    }

    /// One change of the win chance for each part: as it is said, or else as it
    /// happens.
    fn swings(&self) -> Vec<Swing> {
        let mut all = Vec::new();
        for part in [Part::Best, Part::Mistake] {
            let said = self.plan.lines.iter().filter(|l| l.part_of == Some(part)).filter_map(|line| {
                let mut chances = line.claims.iter().filter_map(|c| match c {
                    Claim::WinChance { tick, chance, .. } => Some((*tick, *chance)),
                    _ => None,
                });
                let (before, after) = (chances.next()?, chances.next()?);
                let moved = after.0 > before.0 && (after.1 - before.1).abs() > 0.1;
                moved.then(|| Swing { start: line.start, turn: (line.start + line.end) / 2.0, before: before.1, after: after.1 })
            });
            let happens = || {
                let scenes = self.plan.scenes.iter().filter(|s| s.part == part).filter_map(|s| self.swing(s));
                scenes.max_by(|a, b| (a.after - a.before).abs().total_cmp(&(b.after - b.before).abs()))
            };
            all.extend(said.last().or_else(happens));
        }
        all
    }

    /// The biggest rise in the best round, the biggest fall in the mistake.
    fn swing(&self, scene: &Scene) -> Option<Swing> {
        let way = match scene.part {
            Part::Mistake if !self.encore => -1.0,
            Part::Best | Part::Mistake => 1.0,
            Part::Hook | Part::Outro => return None,
        };
        let (first, last) = (scene.time.first()?.1, scene.time.last()?.1);
        let rate = f64::from(self.takes[scene.take].replay.tickrate);
        let step = rate / 4.0;
        let chances: Vec<f64> = (0..((last - first) / step) as usize).map(|i| self.chance(scene.take, first + i as f64 * step)).collect();
        let pairs = (0..chances.len()).flat_map(|i| (i + 1..(i + 9).min(chances.len())).map(move |j| (i, j)));
        let (i, j) = pairs.max_by(|a, b| {
            let gain = |p: &(usize, usize)| (chances[p.1] - chances[p.0]) * way - 0.002 * (p.1 - p.0) as f64;
            gain(a).total_cmp(&gain(b))
        })?;
        let steepest = (i + 1..=j).max_by(|&a, &b| ((chances[a] - chances[a - 1]) * way).total_cmp(&((chances[b] - chances[b - 1]) * way)))?;
        let start = second_of(scene, first + steepest as f64 * step)?;
        ((chances[j] - chances[i]) * way > 0.15).then(|| Swing { start, turn: start + 0.15, before: chances[i], after: chances[j] })
    }

    /// When which enemy could see the hero: in front of them, and no wall between.
    fn watchers(&self, take: &Take, world: Option<&World>) -> Vec<Seen> {
        let (Some(world), Some(hero)) = (world, self.hero(take)) else { return vec![] };
        let side = self.hero_side(take);
        let every = 4;
        let gap = (take.replay.tickrate * 0.3) as i32;
        let mut all: Vec<Seen> = Vec::new();
        for now in take.instants.iter().step_by(every) {
            let Some(me) = now.poses.iter().find(|p| p.player == hero) else { continue };
            for enemy in now.poses.iter().filter(|p| take.replay.players[usize::from(p.player)].side != side && !p.blinded) {
                let away = sub(eyes(me), eyes(enemy));
                let (sin, cos) = enemy.yaw.to_radians().sin_cos();
                let in_front = (away[0] * cos + away[1] * sin) / length(away).max(1.0) > 0.64;
                if !in_front || !world.sees(eyes(enemy), eyes(me)) {
                    continue;
                }
                match all.iter_mut().rev().find(|s| s.by == enemy.player).filter(|s| now.tick - s.to <= gap) {
                    Some(seen) => seen.to = now.tick,
                    None => all.push(Seen { by: enemy.player, from: now.tick, to: now.tick }),
                }
            }
        }
        all
    }

    /// "YOU", "ENEMY 3": the others' names stay out of the film.
    fn label(&self, take: &Take, player: u8) -> (String, Rgb) {
        let side = |p: u8| take.replay.players[usize::from(p)].side;
        let hero = self.hero(take);
        let ink = if side(player) == Side::T { T } else { CT };
        if hero == Some(player) {
            return ("YOU".into(), ACCENT);
        }
        let number = (0..=player).filter(|&p| side(p) == side(player) && hero != Some(p)).count();
        let what = if side(player) == self.hero_side(take) { "TEAMMATE" } else { "ENEMY" };
        (format!("{what} {number}"), ink)
    }

    /// Draws all that belongs on the picture at a film second.
    pub fn draw(&self, picture: &mut Picture, second: f32, camera: &Camera) {
        let Some((scene, tick)) = self.plan.at(second) else { return };
        let index = self.plan.scenes.iter().position(|s| std::ptr::eq(s, scene)).unwrap_or(0);
        let scale = picture.width as f32 / WIDE;
        let view = View::new(camera, picture.height as f32 / scale);
        let mut canvas = Canvas { picture, scale };
        self.marks(&mut canvas, scene, second, tick, &view);
        let ending = scene.part == Part::Outro;
        if !ending {
            self.board(&mut canvas, scene, second, tick);
            self.notices(&mut canvas, scene, &self.notices[index], second);
        }
        self.swings.iter().for_each(|swing| draw_swing(&mut canvas, swing, second));
        self.title(&mut canvas, index, second);
        if let Some(caption) = self.captions.iter().find(|c| second >= c.start && second < c.end) {
            draw_caption(&mut canvas, caption, second);
        }
        self.end_card(&mut canvas, second);
    }

    /// The hero's chevron, a ring around every enemy who sees them, and in the
    /// mistake the line they see along.
    fn marks(&self, canvas: &mut Canvas, scene: &Scene, second: f32, tick: f64, view: &View) {
        let take = &self.takes[scene.take];
        let i = take.instants.partition_point(|now| f64::from(now.tick) <= tick).saturating_sub(1);
        let Some(now) = take.instants.get(i) else { return };
        let next = take.instants.get(i + 1);
        let between = next.map_or(0.0, |n| ((tick - f64::from(now.tick)) / f64::from((n.tick - now.tick).max(1))).clamp(0.0, 1.0) as f32);
        let smooth = |pose: &Pose| {
            let mut pose = pose.clone();
            if let Some(then) = next.and_then(|n| n.poses.iter().find(|p| p.player == pose.player)) {
                pose.at = add(pose.at, crate::world::scale(sub(then.at, pose.at), between));
                pose.crouch += (then.crouch - pose.crouch) * between;
            }
            pose
        };
        let Some(hero) = self.hero(take) else { return };
        let me = now.poses.iter().find(|p| p.player == hero).map(smooth);
        let rate = f64::from(take.replay.tickrate);
        for seen in &self.seen[scene.take] {
            let since = (tick - f64::from(seen.from)) / rate;
            let alpha = (since / 0.1).min((f64::from(seen.to) + 0.35 * rate - tick) / rate / 0.2).clamp(0.0, 1.0) as f32;
            let Some(enemy) = now.poses.iter().find(|p| p.player == seen.by).map(smooth).filter(|_| alpha > 0.0) else { continue };
            if scene.part == Part::Mistake
                && let Some(me) = &me
                && let Some([a, b]) = view.line(eyes(&enemy), add(eyes(me), [0.0, 0.0, -10.0]))
            {
                dashes(canvas, a, b, ease(since as f32, 0.35), second, alpha * 0.9);
            }
            let (Some(head), Some(feet)) = (view.point(add(eyes(&enemy), [0.0, 0.0, 12.0])), view.point(enemy.at)) else { continue };
            let middle = [(head[0] + feet[0]) / 2.0, (head[1] + feet[1]) / 2.0];
            let tall = ((head[0] - feet[0]).hypot(head[1] - feet[1]) / 2.0).clamp(10.0, 700.0);
            let width = (tall * 0.09).clamp(5.0, 13.0);
            // Someone who fills the picture needs no pointing at.
            let alpha = alpha * ((420.0 - tall) / 60.0).clamp(0.0, 1.0);
            canvas.ring(middle, [tall * 0.78 + 14.0, tall * 1.15 + 14.0], ease(since as f32, 0.4), width + 5.0, INK, alpha * 0.45);
            canvas.ring(middle, [tall * 0.78 + 14.0, tall * 1.15 + 14.0], ease(since as f32, 0.4), width, RED, alpha);
        }
        // In the player's own eyes there is nothing to point at.
        if let Some(me) = me
            && let Some([x, y, far]) = view.point(add(eyes(&me), [0.0, 0.0, 22.0]))
            && far > 90.0
        {
            let size = (view.zoom * 16.0 / far).clamp(20.0, 46.0);
            let y = y - size * 0.5 - 4.0 * (second * 4.0).sin();
            // Not over the board.
            let alpha = ((y - 390.0) / 30.0).clamp(0.0, 1.0);
            chevron(canvas, [x, y], size + 7.0, INK, 0.8 * alpha);
            chevron(canvas, [x, y], size, ACCENT, alpha);
            if y > 470.0 {
                canvas.centred(Words::new("YOU", Face::Heavy, 42.0, ACCENT).edged(), x, y - size - 26.0);
            }
        }
    }

    /// Who is alive, the clock, and the win chance as a bar.
    fn board(&self, canvas: &mut Canvas, scene: &Scene, second: f32, tick: f64) {
        let take = &self.takes[scene.take];
        let replay = &take.replay;
        let (mine, theirs) = (self.hero_side(take), self.hero_side(take).other());
        let alpha = if scene.part == Part::Hook { ease(second - scene.start - 0.2, 0.4) } else { 1.0 };
        let (top, bottom) = (214.0, 296.0);
        canvas.slab([LEFT, top, RIGHT, bottom], 16.0, INK, 0.78 * alpha);
        let middle = (LEFT + RIGHT) / 2.0;
        let y = (top + bottom) / 2.0;
        let alive = |side: Side| {
            let now = take.instants.partition_point(|i| f64::from(i.tick) <= tick).saturating_sub(1);
            let there = take.instants.get(now).map(|i| i.poses.iter().filter(|p| replay.players[usize::from(p.player)].side == side).count());
            (there.unwrap_or(0), replay.players.iter().filter(|p| p.side == side).count().min(5))
        };
        for (side, way) in [(mine, -1.0), (theirs, 1.0)] {
            let ink = if side == Side::T { T } else { CT };
            let (there, all) = alive(side);
            for i in 0..all {
                let x = middle + way * (118.0 + 30.0 * i as f32);
                let (tall, alpha_) = if i < there { (21.0, 1.0) } else { (7.0, 0.45) };
                canvas.slab([x - 9.0, y - tall, x + 9.0, y + tall], 6.0, ink, alpha_ * alpha);
            }
            let name = Words::new(if side == mine { "YOUR TEAM" } else { "ENEMIES" }, Face::Plain, 34.0, PAPER).alpha(0.85 * alpha);
            let x = if side == mine { LEFT + 24.0 } else { RIGHT - 24.0 - canvas.width(name) };
            canvas.text(name, x, y);
        }
        let seconds = (tick - f64::from(replay.live_tick)) as f32 / replay.tickrate;
        let planted = replay.bomb.iter().find(|b| b.action == BombAction::Planted);
        let planted = planted.map(|b| (b.tick - replay.live_tick) as f32 / replay.tickrate);
        let (left, ink) = match replay.timers.clock(seconds, planted) {
            Clock::Round(left) => (left, PAPER),
            Clock::Bomb(left) => (left, RED),
        };
        let left = left.ceil() as i32;
        canvas.centred(Words::new(&format!("{}:{:02}", left / 60, left % 60), Face::Heavy, 66.0, ink).alpha(alpha), middle, y);
        self.chance_bar(canvas, scene, tick, alpha);
    }

    fn chance_bar(&self, canvas: &mut Canvas, scene: &Scene, tick: f64, alpha: f32) {
        let chance = self.chance(scene.take, tick) as f32;
        let (top, bottom) = (306.0, 324.0);
        let edge = LEFT + (RIGHT - LEFT) * chance.clamp(0.02, 0.98);
        canvas.slab([LEFT, top, RIGHT, bottom], 8.0, INK, 0.78 * alpha);
        canvas.slab([LEFT, top, edge, bottom], 8.0, if chance < 0.35 { RED } else { ACCENT }, alpha);
        let text = format!("{:.0}% TO WIN", chance * 100.0);
        let words = Words::new(&text, Face::Heavy, 36.0, PAPER).edged().alpha(alpha);
        let width = canvas.width(words);
        canvas.text(words, (edge - width / 2.0).clamp(LEFT, RIGHT - width), 350.0);
    }

    fn notices(&self, canvas: &mut Canvas, scene: &Scene, notices: &[Notice], second: f32) {
        const STAY: f32 = 3.2;
        let take = &self.takes[scene.take];
        let now: Vec<&Notice> = notices.iter().filter(|n| second >= n.second && second < n.second + STAY).collect();
        for (i, notice) in now.iter().rev().take(4).rev().enumerate() {
            let y = 412.0 + 62.0 * i as f32;
            let since = second - notice.second;
            let alpha = shown(second, notice.second, notice.second + STAY);
            let (victim, victim_ink) = self.label(take, notice.victim);
            let killer = notice.killer.filter(|k| *k != notice.victim).map(|k| self.label(take, k));
            let (killer, killer_ink) = killer.unwrap_or_default();
            let text = |text, ink| Words::new(text, Face::Heavy, 40.0, ink).alpha(alpha);
            let weapon = Words::new(&notice.weapon, Face::Plain, 34.0, PAPER).alpha(alpha * 0.85);
            let head = if notice.headshot { 40.0 } else { 0.0 };
            let parts = [canvas.width(text(&killer, killer_ink)), canvas.width(weapon), canvas.width(text(&victim, victim_ink))];
            let width = parts.iter().sum::<f32>() + head + 76.0;
            let mut x = LEFT - 26.0 * (1.0 - ease(since, 0.2));
            canvas.slab([x, y - 26.0, x + width, y + 26.0], 10.0, INK, 0.78 * alpha);
            if notice.killer.is_some() && notice.killer == self.hero(take) || Some(notice.victim) == self.hero(take) {
                let ink = if Some(notice.victim) == self.hero(take) { RED } else { ACCENT };
                canvas.slab([x, y - 26.0, x + 8.0, y + 26.0], 4.0, ink, alpha);
            }
            x += 22.0;
            x += canvas.text(text(&killer, killer_ink), x, y) + 16.0;
            x += canvas.text(weapon, x, y);
            if notice.headshot {
                canvas.shape([x + 8.0, y - 14.0, x + 36.0, y + 14.0], PAPER, alpha, |px, py| {
                    let from = (px - x - 22.0).hypot(py - y);
                    ((from - 10.0).abs() - 1.8).min(from - 3.6)
                });
            }
            x += head + 16.0;
            canvas.text(text(&victim, victim_ink), x, y);
        }
    }

    /// The words that open each part.
    fn title(&self, canvas: &mut Canvas, index: usize, second: f32) {
        let scene = &self.plan.scenes[index];
        // A part can have several scenes: only its first has a title.
        if index > 0 && self.plan.scenes[index - 1].part == scene.part {
            return;
        }
        let map = self.plan.map.trim_start_matches("de_").trim_start_matches("cs_").to_uppercase();
        let round = format!("{map}  ·  ROUND {}", self.takes[scene.take].replay.round);
        let (small, rows, stay) = match scene.part {
            Part::Hook if self.encore || !self.plan.scenes.iter().any(|s| s.part == Part::Mistake) => (map, ["YOUR", "BEST ROUND"], 2.6),
            Part::Hook => (map, ["YOUR BEST ROUND", "YOUR WORST MISTAKE"], 2.6),
            Part::Best => (round, ["YOUR BEST", "ROUND"], 2.0),
            Part::Mistake if self.encore => (round, ["ANOTHER", "GOOD ONE"], 2.0),
            Part::Mistake => (round, ["THE MISTAKE THAT", "COST YOU"], 2.2),
            Part::Outro => return,
        };
        let since = second - scene.start;
        let alpha = shown(second, scene.start - 0.12, scene.start + stay);
        if alpha <= 0.0 {
            return;
        }
        let y = 560.0;
        canvas.text(Words::new(&small, Face::Plain, 46.0, PAPER).edged().alpha(alpha), LEFT + 6.0, y);
        for (i, row) in rows.iter().enumerate() {
            let since = since - 0.1 * i as f32;
            let danger = !self.encore && (rows[1].contains("MISTAKE") || scene.part == Part::Mistake);
            let size = if scene.part == Part::Hook { 118.0 } else { 140.0 };
            let y = y + 100.0 + size * 0.96 * i as f32;
            let words = Words::new(row, Face::Heavy, size, PAPER).edged().alpha(alpha * ease(since, 0.12));
            let x = LEFT + 6.0 - 40.0 * (1.0 - ease(since, 0.25));
            if i == 1 {
                let width = canvas.width(words);
                let high = size * 0.44;
                let ink = if danger { RED } else { ACCENT };
                canvas.swipe([x - 10.0, y - high, x + width + 14.0, y + high], ease(since, 0.3), ink, alpha);
                canvas.text(Words { ink: INK, edge: 0.0, ..words }, x, y);
            } else {
                canvas.text(words, x, y);
            }
        }
    }

    /// Small, at the very end, where the board was.
    fn end_card(&self, canvas: &mut Canvas, second: f32) {
        let alpha = ease(second - (self.plan.seconds - 2.4), 0.4);
        if second < self.plan.seconds - 2.4 {
            return;
        }
        let (made, name) = (Words::new("Made with", Face::Plain, 40.0, PAPER).edged(), Words::new("PremTrackBtw", Face::Heavy, 44.0, PAPER).edged());
        let width = canvas.width(made) + 12.0 + canvas.width(name);
        let x = WIDE / 2.0 - width / 2.0;
        let after = x + canvas.text(made.alpha(alpha * 0.9), x, 262.0) + 12.0;
        canvas.text(name.alpha(alpha), after, 262.0);
    }
}

fn chevron(canvas: &mut Canvas, [x, y]: [f32; 2], size: f32, ink: Rgb, alpha: f32) {
    canvas.shape([x - size, y - size, x + size, y + size], ink, alpha, |px, py| {
        // A triangle that points down, with a notch in its top.
        let (dx, dy) = ((px - x).abs(), py - y);
        let side = (dx * 0.9 + (dy - size * 0.75) * 0.75) / 1.17;
        let notch = (-dy - size * 0.55 + (size * 0.5 - dx) * 0.55) / 1.14;
        side.max(notch)
    });
}

/// A dashed line that is drawn from `a` to `b` and runs along itself.
fn dashes(canvas: &mut Canvas, a: [f32; 2], b: [f32; 2], drawn: f32, second: f32, alpha: f32) {
    // Only what is near the picture is worth drawing.
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let long = dx.hypot(dy);
    if long < 2.0 {
        return;
    }
    let (dash, gap) = (30.0, 18.0);
    let along = |t: f32| [a[0] + dx * t / long, a[1] + dy * t / long];
    let mut t = (second * 90.0) % (dash + gap) - dash - gap;
    while t < long * drawn {
        let (from, to) = (along(t.max(0.0)), along((t + dash).min(long * drawn)));
        let near = |p: [f32; 2]| (-60.0..1140.0).contains(&p[0]) && (-60.0..1980.0).contains(&p[1]);
        if t + dash > 0.0 && (near(from) || near(to)) {
            canvas.stroke(from, to, 11.0, INK, alpha * 0.5);
            canvas.stroke(from, to, 6.5, RED, alpha);
        }
        t += dash + gap;
        if t > 20_000.0 {
            break;
        }
    }
}

fn draw_caption(canvas: &mut Canvas, caption: &Caption, second: f32) {
    let zoom = 0.86 + 0.14 * pop(second - caption.start);
    let row_high = 128.0;
    let first = CAPTION_Y - row_high * (caption.rows.len() - 1) as f32 / 2.0;
    for (r, row) in caption.rows.iter().enumerate() {
        let size = 134.0;
        let space = 26.0;
        let wide = |canvas: &Canvas, size: f32| {
            row.iter().map(|w| canvas.width(Words::new(&w.text, Face::Heavy, size, PAPER)) + space).sum::<f32>() - space
        };
        // Long words shrink to stay clear of TikTok's buttons.
        let size = size * (800.0 / wide(canvas, size)).min(1.0);
        let whole = wide(canvas, size) * zoom;
        let y = first + row_high * r as f32;
        let mut x = (WIDE / 2.0 - whole / 2.0).min(RIGHT - whole);
        let current = caption.rows.iter().flatten().filter(|w| w.start <= second).map(|w| w.start).fold(0.0, f32::max);
        for word in row {
            let since = second - word.start;
            let now = word.start == current && since >= 0.0;
            let grow = if since >= 0.0 { zoom * (0.94 + 0.06 * pop(since)) } else { zoom * 0.94 };
            let words = Words::new(&word.text, Face::Heavy, size, PAPER).edged().zoom(grow);
            let full = canvas.width(words.zoom(zoom));
            let left = x + (full - canvas.width(words)) / 2.0;
            if word.key && since >= 0.0 {
                let high = size * 0.45 * zoom;
                canvas.swipe([x - 11.0, y - high, x + full + 13.0, y + high], ease(since, 0.1), ACCENT, 1.0);
                canvas.text(Words { ink: INK, edge: 0.0, ..words }, left, y);
            } else if since >= 0.0 {
                canvas.text(Words { ink: if now { ACCENT } else { PAPER }, ..words }, left, y);
            } else {
                canvas.text(Words { ink: LATER, ..words }, left, y);
            }
            x += full + space * zoom;
        }
    }
}

/// "81% → 24%", the second number running to its end.
fn draw_swing(canvas: &mut Canvas, swing: &Swing, second: f32) {
    const STAY: f32 = 2.8;
    let since = second - swing.start;
    let alpha = shown(second, swing.start, swing.turn + STAY);
    if alpha <= 0.0 {
        return;
    }
    let run = f64::from(ease(second - swing.turn, 0.7));
    let now = swing.before + (swing.after - swing.before) * run;
    let fell = swing.after < swing.before;
    let (before, after) = (format!("{:.0}%", swing.before * 100.0), format!("{:.0}%", now * 100.0));
    let zoom = 0.8 + 0.2 * pop(since);
    let left = Words::new(&before, Face::Heavy, 92.0, PAPER).edged().alpha(alpha).zoom(zoom);
    let right = Words::new(&after, Face::Heavy, 150.0, INK).alpha(alpha).zoom(zoom);
    let y = 720.0;
    canvas.text(Words::new("CHANCE TO WIN THE ROUND", Face::Plain, 38.0, PAPER).edged().alpha(alpha), LEFT + 6.0, y - 104.0);
    let mut x = LEFT + 6.0 + canvas.text(left, LEFT + 6.0, y) + 22.0;
    for (ink, width, a) in [(INK, 20.0, 0.8), (PAPER, 9.0, 1.0)] {
        let end = [x + 62.0 * ease(since, 0.3), y];
        canvas.stroke([x, y], end, width, ink, alpha * a);
        canvas.stroke([end[0] - 20.0, y - 18.0], end, width, ink, alpha * a);
        canvas.stroke([end[0] - 20.0, y + 18.0], end, width, ink, alpha * a);
    }
    if second < swing.turn {
        return;
    }
    x += 100.0;
    let width = canvas.width(right);
    canvas.swipe([x - 14.0, y - 68.0, x + width + 16.0, y + 68.0], ease(second - swing.turn, 0.25), if fell { RED } else { ACCENT }, alpha);
    canvas.text(right, x, y);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn line(text: &str) -> Line {
        let words = text.split(' ').enumerate().map(|(i, w)| (i as f32 * 0.3, i as f32 * 0.3 + 0.28, w.to_owned()));
        Line { words: words.collect(), ..Default::default() }
    }

    #[test]
    fn captions_show_a_few_words_at_a_time_and_never_two_at_once() {
        let all = captions(&[line("You peek alone, with nobody close enough to trade you. That costs 57 percent.")]);
        assert!(all.iter().all(|c| c.rows.iter().map(Vec::len).sum::<usize>() <= 4 && c.rows.len() <= 2));
        assert!(all.windows(2).all(|w| w[0].end <= w[1].start));
        assert_eq!(all[0].rows.concat_text(), "YOU PEEK ALONE");
        assert!(all.iter().any(|c| c.rows.iter().flatten().any(|w| w.key && w.text == "57")));
    }

    trait ConcatText {
        fn concat_text(&self) -> String;
    }
    impl ConcatText for Vec<Vec<CaptionWord>> {
        fn concat_text(&self) -> String {
            self.iter().flatten().map(|w| w.text.as_str()).collect::<Vec<_>>().join(" ")
        }
    }

    #[test]
    fn what_the_camera_looks_at_is_in_the_middle_and_up_is_up() {
        let camera = Camera { eye: [0.0, 0.0, 100.0], target: [500.0, 0.0, 100.0], roll: 0.0, fov: 60.0 };
        let view = View::new(&camera, 1920.0);
        let [x, y, far] = view.point(camera.target).unwrap();
        assert!((x - 540.0).abs() < 0.01 && (y - 960.0).abs() < 0.01 && (far - 500.0).abs() < 0.01);
        let [_, y, _] = view.point([500.0, 0.0, 200.0]).unwrap();
        assert!(y < 960.0);
        // Looking along +x, +y is on the left.
        let [x, _, _] = view.point([500.0, 100.0, 100.0]).unwrap();
        assert!(x < 540.0);
        assert!(view.point([-10.0, 0.0, 100.0]).is_none());
    }

    #[test]
    fn no_word_of_a_phrase_is_left_over_alone() {
        for text in ["And your nearest teammate is twenty-three metres off.", "The clock is on your side."] {
            let all = captions(&[line(text)]);
            assert!(all.iter().all(|c| c.rows.concat_text().contains(' ')), "{text}");
        }
    }

    #[test]
    fn a_second_is_found_for_a_tick_that_is_shown() {
        let scene = Scene { part: Part::Best, take: 0, start: 2.0, end: 5.0, time: vec![(2.0, 100.0), (3.0, 164.0), (4.0, 164.0), (5.0, 196.0)] };
        assert_eq!(second_of(&scene, 132.0), Some(2.5));
        assert_eq!(second_of(&scene, 180.0), Some(4.5));
        assert_eq!(second_of(&scene, 300.0), None);
    }
}
