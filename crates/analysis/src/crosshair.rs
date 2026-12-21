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
}
