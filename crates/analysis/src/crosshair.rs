//! Crosshair share codes, as the game writes them into the demo for every
//! player (`m_szCrosshairCodes`), decoded into the crosshair's settings.
//!
//! Since CS2 1.41.8.8 (30 September 2026) a code is `CS` and 44 characters
//! of base 57, the least significant first: 32 bytes holding a checksum, a
//! version (1) and the settings. The layout follows akiver/csgo-sharecode's
//! `doc/code_layout.md`, checked against setposgg/cs2-crosshair.

use serde::{Deserialize, Serialize};

const ALPHABET: &[u8] = b"ABCDEFGHJKLMNOPQRSTUVWXYZabcdefhijkmnopqrstuvwxyz23456789";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outline {
    None,
    Full,
    Half,
}

/// The settings a crosshair code holds that this app shows (the code also
/// holds the split and scope-dot settings of dynamic styles). Sizes are in pixels on a screen
/// `screen_height` pixels high, the one it was made on.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Crosshair {
    pub screen_height: u16,
    /// `cl_crosshairstyle`, 0–9: see [`Crosshair::style_name`].
    pub style: u8,
    pub follow_recoil: bool,
    pub center_dot: bool,
    pub t_style: bool,
    /// Red, green, blue and alpha.
    pub color: [u8; 4],
    pub outline_color: [u8; 4],
    pub outline: Outline,
    pub thickness: u8,
    pub gap: i16,
    pub length: u8,
}

/// The shape the game draws for a style.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shape {
    Cross,
    Circle,
    Dot,
    Square,
    Quad,
}

impl Crosshair {
    /// Decode a share code; `None` for anything that isn't a valid one.
    pub fn decode(code: &str) -> Option<Crosshair> {
        let digits = code.strip_prefix("CS")?.as_bytes();
        if digits.len() != 44 {
            return None;
        }
        // Big-endian bytes of the number the digits spell, least significant digit first.
        let mut b = [0u8; 32];
        for c in digits.iter().rev() {
            let mut carry = ALPHABET.iter().position(|a| a == c)? as u32;
            for byte in b.iter_mut().rev() {
                let v = *byte as u32 * 57 + carry;
                *byte = v as u8;
                carry = v >> 8;
            }
            if carry != 0 {
                return None;
            }
        }
        let sum = b[1..].iter().fold(0u8, |s, x| s.wrapping_add(*x));
        if b[0] != sum || b[1] != 1 {
            return None;
        }
        Some(Crosshair {
            screen_height: u16::from_le_bytes([b[2], b[3]]).max(240),
            style: (b[4] & 0x1f).min(9),
            follow_recoil: b[4] & 0x20 != 0,
            center_dot: b[4] & 0x40 != 0,
            t_style: b[4] & 0x80 != 0,
            color: [b[5], b[6], b[7], b[8]],
            outline_color: [b[9], b[10], b[11], b[12]],
            thickness: (b[13] & 0x3f).min(32),
            outline: match b[13] >> 6 {
                1 => Outline::Full,
                2 => Outline::Half,
                _ => Outline::None,
            },
            gap: i16::from_le_bytes([b[14], b[15]]).clamp(-3840, 3840),
            length: b[16],
        })
    }

    pub fn style_name(&self) -> &'static str {
        match self.style {
            0 => "Dynamic Cross",
            1 => "Dynamic Circle",
            2 => "Dynamic Cross (Legacy)",
            3 => "Static Circle",
            4 => "Static Cross",
            5 => "Static Cross (Shot Feedback)",
            6 => "Dot Only",
            7 => "Dynamic Quad",
            8 => "Static Square",
            _ => "Static Quad",
        }
    }

    pub fn shape(&self) -> Shape {
        match self.style {
            1 | 3 => Shape::Circle,
            6 => Shape::Dot,
            8 => Shape::Square,
            7 | 9 => Shape::Quad,
            _ => Shape::Cross,
        }
    }

    /// The colour as `#rrggbb`.
    pub fn hex(&self) -> String {
        let [r, g, b, _] = self.color;
        format!("#{r:02x}{g:02x}{b:02x}")
    }
}

/// A rectangle: left, top, width and height.
pub type Rect = (f64, f64, f64, f64);

/// What a crosshair is made of, in pixels.
#[derive(Debug, Clone, PartialEq)]
pub struct Drawing {
    pub rects: Vec<Rect>,
    /// A circle or a square around the centre: its middle, its radius to the
    /// middle of its line, and which.
    pub ring: Option<((f64, f64), f64, Shape)>,
    /// How thick its lines are, and the outline around them.
    pub thick: f64,
    pub outline: f64,
}

impl Drawing {
    /// `c` centred on (cx, cy), `zoom` times its size on a 1080p screen. The
    /// game draws at rest what this draws: a dynamic crosshair opens up while
    /// moving and shooting.
    pub fn of(c: &Crosshair, cx: f64, cy: f64, zoom: f64) -> Self {
        // One of the crosshair's pixels, on this screen.
        let px = zoom * 1080.0 / c.screen_height as f64;
        let thick = (c.thickness as f64 * px).max(1.0).round();
        // As the game draws it: each arm starts `gap` pixels from the centre
        // pixel, so the hole between them is `2 × gap − 1` wide and a gap of 0
        // closes the cross. Of an even thickness the centre is the line
        // between two pixels, and the hole `2 × gap` wide. A negative gap only
        // shortens the arms.
        let pixel = if c.thickness.is_multiple_of(2) { 0.0 } else { 0.5 };
        let reach = ((c.gap as f64 - pixel + c.length as f64) * px).max(0.0);
        let gap = ((c.gap as f64 - pixel) * px).clamp(0.0, reach);
        let length = reach - gap;
        let outline = match c.outline {
            Outline::None => 0.0,
            Outline::Full => px.max(1.0).round(),
            Outline::Half => (px / 2.0).max(1.0).round(),
        };
        let half = (thick / 2.0).floor();
        // The middle of the arms' bands, on a pixel's centre when they are odd.
        let (mx, my) = (cx - half + thick / 2.0, cy - half + thick / 2.0);
        // The arm after `mid` and the one before it, in whole pixels: where it
        // starts and how long it is. They mirror each other, or the crosshair
        // would lean to one side. Closed, both start on the centre pixel.
        let after = |mid: f64| {
            let from = if gap > 0.0 { (mid + gap).round() } else { mid.floor() };
            (from, (mid + reach).round() - from)
        };
        let before = |mid: f64| {
            let (from, length) = after(mid);
            (2.0 * mid - from - length, length)
        };
        let mut rects: Vec<(f64, f64, f64, f64)> = Vec::new();
        let mut ring = None;
        match c.shape() {
            Shape::Cross if length > 0.0 => {
                for (x, w) in [after(mx), before(mx)] {
                    rects.push((x, cy - half, w, thick));
                }
                let (y, h) = after(my);
                rects.push((cx - half, y, thick, h));
                if !c.t_style {
                    let (y, h) = before(my);
                    rects.push((cx - half, y, thick, h));
                }
            }
            Shape::Circle | Shape::Square => ring = Some(((mx, my), gap + length / 2.0, c.shape())),
            Shape::Quad if length > 0.0 => {
                // An L at each corner of a square around the centre.
                let r = gap + length;
                let arm = (length / 2.0).max(thick);
                for (sx, sy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    let (x, y) = ((mx + sx * r).round(), (my + sy * r).round());
                    let left = if sx < 0.0 { x } else { x - arm };
                    let top = if sy < 0.0 { y } else { y - thick };
                    rects.push((left, top, arm, thick));
                    let left = if sx < 0.0 { x } else { x - thick };
                    let top = if sy < 0.0 { y } else { y - arm };
                    rects.push((left, top, thick, arm));
                }
            }
            _ => {}
        }
        if c.center_dot || c.shape() == Shape::Dot {
            rects.push((cx - half, cy - half, thick, thick));
        }
        Drawing { rects, ring, thick, outline }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_codes_from_demos() {
        let c = Crosshair::decode("CSWJXMhDkQRUEnQ8JjbtaTfoOWaKxQKeqxRSTSVxFah6qi").expect("valid");
        assert_eq!((c.screen_height, c.style, c.color), (1080, 4, [0, 255, 0, 255]));
        assert_eq!((c.thickness, c.gap, c.length, c.outline), (2, 4, 8, Outline::Full));
        assert_eq!(c.outline_color, [0, 0, 0, 255]);
        assert!(!c.follow_recoil && !c.center_dot && !c.t_style);
        assert_eq!(c.shape(), Shape::Cross);
        assert_eq!(c.hex(), "#00ff00");

        let c = Crosshair::decode("CSBXXLrOT6ajO883NXmyx7N4cMjuLDeooyao8RqiEzLk4U").expect("valid");
        assert_eq!((c.screen_height, c.style, c.length, c.shape()), (1440, 3, 11, Shape::Circle));
        assert_eq!(Crosshair::decode("CSE97AYyFHkA6TtdNmiHMfi6QLxbfxx2DVkbZM5JPJfvDR").map(|c| c.color), Some([0, 212, 255, 255]));
    }

    #[test]
    fn rejects_what_is_not_a_code() {
        assert_eq!(Crosshair::decode(""), None);
        assert_eq!(Crosshair::decode("CSGO-abcde-abcde-abcde-abcde-abcde"), None);
        // One character changed: the checksum no longer adds up.
        assert_eq!(Crosshair::decode("CSWJXMhDkQRUEnQ8JjbtaTfoOWaKxQKeqxRSTSVxFah6qj"), None);
        assert_eq!(Crosshair::decode("CSWJXMhDkQRUEnQ8JjbtaTfoOWaKxQKeqxRSTSVxFah6q0"), None, "0 isn't in the alphabet");
    }

    /// `code` drawn at the size the game draws it, as rows of `#` (crosshair)
    /// and `.` (background).
    fn pixels(c: &Crosshair, size: i32) -> Vec<String> {
        let middle = f64::from(size / 2);
        let drawing = Drawing::of(c, middle, middle, f64::from(c.screen_height) / 1080.0);
        let covered = |x: f64, y: f64| drawing.rects.iter().any(|&(l, t, w, h)| (l..l + w).contains(&x) && (t..t + h).contains(&y));
        let row = |y| (0..size).map(|x| if covered(f64::from(x) + 0.5, f64::from(y) + 0.5) { '#' } else { '.' }).collect();
        (0..size).map(row).collect()
    }

    #[test]
    fn draws_the_gap_as_the_game_does() {
        // Static cross, thickness 3, length 3, gap 2, as the game's own
        // preview draws it: a hole as wide as an arm is thick.
        let mut c = Crosshair::decode("CSheQOJAj3EcmR3M4E85wODx6QVOXP3E8Dat2KjUE3UFTY").expect("valid code");
        let current = pixels(&c, 15);
        let expected = [
            "...............",
            "...............",
            "...............",
            "......###......",
            "......###......",
            "......###......",
            "...###...###...",
            "...###...###...",
            "...###...###...",
            "......###......",
            "......###......",
            "......###......",
            "...............",
            "...............",
            "...............",
        ];
        assert_eq!(current, expected);

        // A gap of 0 closes the cross: each arm starts on the centre pixel.
        c.gap = 0;
        let closed = pixels(&c, 15);
        assert_eq!(closed[7], ".....#####.....");
        assert_eq!(closed[4], "...............");
        assert_eq!(closed[5], "......###......");
    }

    #[test]
    fn a_cross_leans_to_no_side() {
        let mut c = Crosshair::decode("CSheQOJAj3EcmR3M4E85wODx6QVOXP3E8Dat2KjUE3UFTY").expect("valid code");
        // An even thickness: the middle is the line between two pixels.
        (c.thickness, c.gap, c.length) = (2, 0, 5);
        assert_eq!(pixels(&c, 14)[7], "..##########..");
        (c.gap, c.length) = (2, 3);
        assert_eq!(pixels(&c, 14)[7], "..###....###..");
        // At any size and on any screen, both ways.
        for (thickness, gap, length) in (1..5).flat_map(|t| (-1..5).flat_map(move |g| (1..7).map(move |l| (t, g, l)))) {
            (c.thickness, c.gap, c.length) = (thickness, gap, length);
            for zoom in [0.7, 1.0, 1.333, 1.481, 2.0] {
                let d = Drawing::of(&c, 100.0, 100.0, zoom);
                let edge = |far: fn(f64, f64) -> f64, side: fn(&Rect) -> f64| d.rects.iter().map(side).reduce(far);
                let across = (edge(f64::min, |r| r.0), edge(f64::max, |r| r.0 + r.2));
                let down = (edge(f64::min, |r| r.1), edge(f64::max, |r| r.1 + r.3));
                let middle = 2.0 * (100.0 - (d.thick / 2.0).floor()) + d.thick;
                for (from, to) in [across, down] {
                    let sum = from.zip(to).map(|(from, to)| from + to);
                    assert!(sum.is_none_or(|sum| sum == middle), "{thickness} {gap} {length} at {zoom}: {:?}", d.rects);
                }
            }
        }
    }
}
