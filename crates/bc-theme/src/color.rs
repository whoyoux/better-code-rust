use std::fmt;

/// 8-bit sRGB color with straight alpha.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(u32);

impl Color {
    /// From `0xRRGGBBAA`.
    pub const fn from_rgba(rgba: u32) -> Self {
        Self(rgba)
    }

    /// As `0xRRGGBBAA`, the argument of GPUI's `rgba`.
    pub const fn rgba(self) -> u32 {
        self.0
    }

    /// Accepts `#RGB`, `#RGBA`, `#RRGGBB` and `#RRGGBBAA`.
    pub fn parse(text: &str) -> Option<Self> {
        let digits = text.strip_prefix('#')?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        let expanded: String = match digits.len() {
            3 | 4 => digits.chars().flat_map(|c| [c, c]).collect(),
            6 | 8 => digits.into(),
            _ => return None,
        };
        let value = u32::from_str_radix(&expanded, 16).ok()?;
        Some(Self(if expanded.len() == 6 {
            value << 8 | 0xff
        } else {
            value
        }))
    }

    pub(crate) const fn with_alpha(self, alpha: u8) -> Self {
        Self(self.0 & !0xff | alpha as u32)
    }

    /// Color channels at 90%, the hover step of the built-in accent.
    pub(crate) fn shade(self) -> Self {
        let [r, g, b, a] = self.0.to_be_bytes();
        let darker = |c: u8| (u16::from(c) * 9 / 10) as u8;
        Self(u32::from_be_bytes([darker(r), darker(g), darker(b), a]))
    }
}

/// `#rrggbb`, or `#rrggbbaa` when not opaque.
impl fmt::Display for Color {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0 & 0xff == 0xff {
            write!(f, "#{:06x}", self.0 >> 8)
        } else {
            write!(f, "#{:08x}", self.0)
        }
    }
}
