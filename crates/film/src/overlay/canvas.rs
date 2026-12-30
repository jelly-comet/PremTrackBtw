//! Shapes, strokes of a marker and text on a picture.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::{Arc, LazyLock, Mutex};

use ab_glyph::{Font, FontRef, Glyph, PxScale, ScaleFont, point};

use crate::plan::Picture;

pub type Rgb = [u8; 3];
pub const PAPER: Rgb = [250, 246, 236];
pub const INK: Rgb = [16, 18, 24];
/// As the player glows in the pictures.
pub const ACCENT: Rgb = [214, 255, 58];
pub const RED: Rgb = [255, 77, 61];
pub const T: Rgb = [240, 166, 74];
pub const CT: Rgb = [104, 178, 240];

static HEAVY: LazyLock<FontRef<'static>> = LazyLock::new(|| {
    FontRef::try_from_slice(include_bytes!("../../assets/fonts/BarlowCondensed-ExtraBold.ttf")).expect("a font we ship")
});
static PLAIN: LazyLock<FontRef<'static>> = LazyLock::new(|| {
    FontRef::try_from_slice(include_bytes!("../../assets/fonts/BarlowCondensed-SemiBold.ttf")).expect("a font we ship")
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Face {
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

/// Where text or a box for it was put, and how clearly it shows, from 0 to 1.
#[derive(Debug, Clone, Copy)]
pub struct Taken {
    pub area: [f32; 4],
    pub alpha: f32,
}

/// A picture to draw on, in units: pixels of the full-size film.
pub struct Canvas<'a> {
    /// Without one nothing is drawn: only where the text goes is noted.
    picture: Option<&'a mut Picture>,
    scale: f32,
    pub taken: Vec<Taken>,
}

#[derive(Clone, Copy)]
pub struct Words<'t> {
    text: &'t str,
    face: Face,
    size: f32,
    ink: Rgb,
    edge: f32,
    alpha: f32,
    /// How much larger or smaller than `size`, around the middle.
    zoom: f32,
    /// Nothing of it is drawn further right than this.
    until: f32,
}

impl<'t> Words<'t> {
    pub fn new(text: &'t str, face: Face, size: f32, ink: Rgb) -> Words<'t> {
        Words { text, face, size, ink, edge: 0.0, alpha: 1.0, zoom: 1.0, until: f32::MAX }
    }

    /// Dark around the letters, for text right on the picture.
    pub fn edged(self) -> Words<'t> {
        Words { edge: self.size * 0.075, ..self }
    }

    /// As [`Words::edged`], with an edge of a given width.
    pub fn outlined(self, edge: f32) -> Words<'t> {
        Words { edge, ..self }
    }

    pub fn alpha(self, alpha: f32) -> Words<'t> {
        Words { alpha: self.alpha * alpha.clamp(0.0, 1.0), ..self }
    }

    pub fn zoom(self, zoom: f32) -> Words<'t> {
        Words { zoom, ..self }
    }
}

impl<'a> Canvas<'a> {
    /// `width` is the picture's in units.
    pub fn new(picture: &'a mut Picture, width: f32) -> Canvas<'a> {
        let scale = picture.width as f32 / width;
        Canvas { picture: Some(picture), scale, taken: Vec::new() }
    }

    /// Draws nothing, and notes where the text would go.
    pub fn trial(scale: f32) -> Canvas<'a> {
        Canvas { picture: None, scale, taken: Vec::new() }
    }

    pub fn scale(&self) -> f32 {
        self.scale
    }

    /// The picture's size in pixels.
    fn size(&self) -> [usize; 2] {
        self.picture.as_ref().map_or([0; 2], |p| [p.width, p.height])
    }

    fn mix(&mut self, x: usize, y: usize, ink: Rgb, cover: f32) {
        let Some(picture) = self.picture.as_mut() else { return };
        let pixel = &mut picture.pixels[y * picture.width + x];
        let k = (cover * 256.0) as i32;
        for (p, i) in pixel.iter_mut().zip(ink) {
            *p = (i32::from(*p) + (((i32::from(i) - i32::from(*p)) * k) >> 8)) as u8;
        }
    }

    /// Fills where `inside` (the distance to the shape's edge in film units,
    /// negative inside) says, within a box.
    pub fn shape(&mut self, [x0, y0, x1, y1]: [f32; 4], ink: Rgb, alpha: f32, inside: impl Fn(f32, f32) -> f32) {
        let (s, [wide, high]) = (self.scale, self.size());
        let span = |a: f32, b: f32, most: usize| -> Range<usize> {
            let (a, b) = ((a * s - 1.0).max(0.0), (b * s + 1.0).clamp(0.0, most as f32));
            a as usize..b as usize
        };
        for y in span(y0, y1, high) {
            for x in span(x0, x1, wide) {
                let away = inside((x as f32 + 0.5) / s, (y as f32 + 0.5) / s) * s;
                let cover = (0.5 - away).clamp(0.0, 1.0) * alpha;
                if cover > 0.004 {
                    self.mix(x, y, ink, cover);
                }
            }
        }
    }

    /// A box with round corners.
    pub fn slab(&mut self, [x0, y0, x1, y1]: [f32; 4], round: f32, ink: Rgb, alpha: f32) {
        self.taken.push(Taken { area: [x0, y0, x1, y1], alpha });
        let (cx, cy, hx, hy) = ((x0 + x1) / 2.0, (y0 + y1) / 2.0, (x1 - x0) / 2.0 - round, (y1 - y0) / 2.0 - round);
        self.shape([x0, y0, x1, y1], ink, alpha, |x, y| {
            let (dx, dy) = ((x - cx).abs() - hx, (y - cy).abs() - hy);
            dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - round
        });
    }

    /// A stroke of the marker behind a word: a leaning box, a little uneven.
    pub fn swipe(&mut self, [x0, y0, x1, y1]: [f32; 4], drawn: f32, ink: Rgb, alpha: f32) {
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
    pub fn stroke(&mut self, a: [f32; 2], b: [f32; 2], width: f32, ink: Rgb, alpha: f32) {
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let long = (dx * dx + dy * dy).max(1e-6);
        let around = [a[0].min(b[0]) - width, a[1].min(b[1]) - width, a[0].max(b[0]) + width, a[1].max(b[1]) + width];
        self.shape(around, ink, alpha, |x, y| {
            let t = (((x - a[0]) * dx + (y - a[1]) * dy) / long).clamp(0.0, 1.0);
            (x - a[0] - t * dx).hypot(y - a[1] - t * dy) - width / 2.0
        });
    }

    /// An arrow to the right, `long` long.
    pub fn arrow(&mut self, [x, y]: [f32; 2], long: f32, width: f32, alpha: f32) {
        let head = width * 2.1;
        for (ink, width, alpha) in [(INK, width * 2.2, alpha * 0.8), (PAPER, width, alpha)] {
            let end = [x + long, y];
            self.stroke([x, y], end, width, ink, alpha);
            self.stroke([end[0] - head, y - head * 0.9], end, width, ink, alpha);
            self.stroke([end[0] - head, y + head * 0.9], end, width, ink, alpha);
        }
    }

    /// A line of the marker under a word, not quite even.
    pub fn underline(&mut self, [x, y]: [f32; 2], long: f32, ink: Rgb, alpha: f32) {
        for (ink, grow, alpha) in [(INK, 2.5, alpha * 0.7), (ink, 0.0, alpha)] {
            self.shape([x - 4.0, y - 8.0, x + long + 4.0, y + 8.0], ink, alpha, |px, py| {
                let middle = y + 1.4 * (px * 0.019).sin();
                ((py - middle).abs() - 2.6 - 0.8 * (px * 0.043).sin()).max(x - px).max(px - x - long) - grow
            });
        }
    }

    /// Darkens the picture from the left edge, less and less until `to`.
    pub fn shade(&mut self, to: f32, alpha: f32) {
        let (end, [wide, high]) = (to * self.scale, self.size());
        for y in 0..high {
            for x in 0..wide.min(end as usize) {
                let left = 1.0 - x as f32 / end;
                self.mix(x, y, INK, alpha * left * left * (3.0 - 2.0 * left));
            }
        }
    }

    /// A ring around something, drawn in one go: it starts at the top right and
    /// ends a little past its start, not quite meeting it.
    pub fn ring(&mut self, [cx, cy]: [f32; 2], [rx, ry]: [f32; 2], drawn: f32, width: f32, ink: Rgb, alpha: f32) {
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

    /// Colours a mask of `of` in, as large and as clear as `words` say.
    fn blit(&mut self, mask: &[u8], of: &Stamp, [left, top]: [f32; 2], words: Words) {
        let Words { zoom, ink, alpha, until, .. } = words;
        let [wide, high] = self.size();
        let (w, h) = (of.width as f32 * zoom, of.height as f32 * zoom);
        let get = |x: i32, y: i32| -> f32 {
            let inside = x >= 0 && y >= 0 && (x as usize) < of.width && (y as usize) < of.height;
            if inside { f32::from(mask[y as usize * of.width + x as usize]) } else { 0.0 }
        };
        let end = |a: f32, most: usize| a.ceil().clamp(0.0, most as f32) as usize;
        for y in top.max(0.0) as usize..end(top + h, high) {
            for x in left.max(0.0) as usize..end((left + w).min(until * self.scale), wide) {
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

    pub fn width(&self, words: Words) -> f32 {
        stamp(words.text, words.face, words.size * self.scale, 0.0).advance / self.scale * words.zoom
    }

    /// Draws text with its left edge at `x` and its capitals centred on `y`.
    /// Returns how wide it is.
    pub fn text(&mut self, words: Words, x: f32, y: f32) -> f32 {
        let s = self.scale;
        let made = stamp(words.text, words.face, words.size * s, words.edge * s);
        let font = words.face.font().as_scaled(PxScale::from(words.size * s));
        let middle = made.margin + font.ascent() - made.capital / 2.0;
        let corner = [x * s - made.margin * words.zoom, y * s - middle * words.zoom];
        if words.edge > 0.0 {
            // The edge sits a touch lower, as a shadow.
            let lower = [corner[0], corner[1] + words.edge * s * 0.45];
            self.blit(&made.edge, &made, lower, Words { ink: INK, alpha: words.alpha * 0.55, ..words });
            self.blit(&made.edge, &made, corner, Words { ink: INK, ..words });
        }
        self.blit(&made.text, &made, corner, words);
        let (wide, high) = (made.advance / s * words.zoom, made.capital / s * words.zoom);
        self.taken.push(Taken { area: [x, y - high / 2.0, x + wide, y + high / 2.0], alpha: words.alpha });
        wide
    }

    /// Text the marker is being drawn over: light until the marker is there, dark on it.
    pub fn marked(&mut self, words: Words, [x, y]: [f32; 2], area: [f32; 4], drawn: f32, marker: Rgb) {
        if drawn < 1.0 {
            self.text(words, x, y);
        }
        if drawn > 0.0 {
            self.swipe(area, drawn, marker, words.alpha);
            let until = if drawn < 1.0 { area[0] + (area[2] - area[0]) * drawn } else { f32::MAX };
            self.text(Words { ink: INK, edge: 0.0, until, ..words }, x, y);
        }
    }

    pub fn centred(&mut self, words: Words, x: f32, y: f32) -> f32 {
        let width = self.width(words);
        self.text(words, x - width / 2.0, y)
    }
}

/// From 0 to 1 over `over` seconds, fast first.
pub fn ease(since: f32, over: f32) -> f32 {
    let t = (since / over).clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// From 0 past 1 and back, over about a fifth of a second.
pub fn pop(since: f32) -> f32 {
    let t = (since / 0.2).clamp(0.0, 1.0) - 1.0;
    1.0 + 2.7 * t * t * t + 1.7 * t * t
}

/// Shown from `start` to `end`: comes in and goes out quickly.
pub fn shown(second: f32, start: f32, end: f32) -> f32 {
    ((second - start) / 0.12).min((end - second) / 0.18).clamp(0.0, 1.0)
}

/// A colour on the way from one to another.
pub fn between(a: Rgb, b: Rgb, share: f32) -> Rgb {
    [0, 1, 2].map(|i| (f32::from(a[i]) + (f32::from(b[i]) - f32::from(a[i])) * share) as u8)
}
