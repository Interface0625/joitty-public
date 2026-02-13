/// Named ANSI colors (0-15).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum NamedColor {
    Black = 0,
    Red = 1,
    Green = 2,
    Yellow = 3,
    Blue = 4,
    Magenta = 5,
    Cyan = 6,
    White = 7,
    BrightBlack = 8,
    BrightRed = 9,
    BrightGreen = 10,
    BrightYellow = 11,
    BrightBlue = 12,
    BrightMagenta = 13,
    BrightCyan = 14,
    BrightWhite = 15,
}

/// A terminal color.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Color {
    /// Use the default foreground or background.
    #[default]
    Default,
    /// Named ANSI color.
    Named(NamedColor),
    /// 256-color palette index (0-255).
    Indexed(u8),
    /// 24-bit RGB color.
    Rgb(u8, u8, u8),
}

impl Color {
    /// Parse an X11 color string as used in OSC 10/11 responses.
    ///
    /// Supports:
    /// - `rgb:R/G/B` where R, G, B are 1-4 hex digits (scaled to 8-bit)
    /// - `#RGB`, `#RRGGBB`, `#RRRGGGBBB`, `#RRRRGGGGBBBB`
    pub fn parse_x11_color(s: &str) -> Option<Color> {
        if let Some(rest) = s.strip_prefix("rgb:") {
            let parts: Vec<&str> = rest.split('/').collect();
            if parts.len() != 3 {
                return None;
            }
            let r = scale_hex_component(parts[0])?;
            let g = scale_hex_component(parts[1])?;
            let b = scale_hex_component(parts[2])?;
            Some(Color::Rgb(r, g, b))
        } else if let Some(rest) = s.strip_prefix('#') {
            match rest.len() {
                3 => {
                    let r = u8::from_str_radix(&rest[0..1], 16).ok()?;
                    let g = u8::from_str_radix(&rest[1..2], 16).ok()?;
                    let b = u8::from_str_radix(&rest[2..3], 16).ok()?;
                    Some(Color::Rgb(r << 4 | r, g << 4 | g, b << 4 | b))
                }
                6 => {
                    let r = u8::from_str_radix(&rest[0..2], 16).ok()?;
                    let g = u8::from_str_radix(&rest[2..4], 16).ok()?;
                    let b = u8::from_str_radix(&rest[4..6], 16).ok()?;
                    Some(Color::Rgb(r, g, b))
                }
                9 => {
                    let r = u16::from_str_radix(&rest[0..3], 16).ok()?;
                    let g = u16::from_str_radix(&rest[3..6], 16).ok()?;
                    let b = u16::from_str_radix(&rest[6..9], 16).ok()?;
                    Some(Color::Rgb((r >> 4) as u8, (g >> 4) as u8, (b >> 4) as u8))
                }
                12 => {
                    let r = u16::from_str_radix(&rest[0..4], 16).ok()?;
                    let g = u16::from_str_radix(&rest[4..8], 16).ok()?;
                    let b = u16::from_str_radix(&rest[8..12], 16).ok()?;
                    Some(Color::Rgb((r >> 8) as u8, (g >> 8) as u8, (b >> 8) as u8))
                }
                _ => None,
            }
        } else {
            None
        }
    }

    /// Convert a VT parser color to a terminal color.
    pub fn from_vt(vt_color: &joitty_vt::action::Color) -> Self {
        match vt_color {
            joitty_vt::action::Color::Named(n) => Color::Named(named_from_index(*n)),
            joitty_vt::action::Color::BrightNamed(n) => Color::Named(named_from_index(n + 8)),
            joitty_vt::action::Color::Indexed(idx) => Color::Indexed(*idx),
            joitty_vt::action::Color::Rgb(r, g, b) => Color::Rgb(*r, *g, *b),
        }
    }

    /// Resolve this color to an RGB value using the default 256-color palette.
    pub fn to_rgb(&self) -> (u8, u8, u8) {
        match self {
            Color::Default => (255, 255, 255),
            Color::Named(named) => default_named_rgb(*named),
            Color::Indexed(idx) => default_indexed_rgb(*idx),
            Color::Rgb(r, g, b) => (*r, *g, *b),
        }
    }
}

/// Scale a 1-4 hex digit component to 8-bit.
fn scale_hex_component(s: &str) -> Option<u8> {
    let val = u16::from_str_radix(s, 16).ok()?;
    let scaled = match s.len() {
        1 => (val << 4 | val) as u8, // 0xR -> 0xRR
        2 => val as u8,              // 0xRR -> 0xRR
        3 => (val >> 4) as u8,       // 0xRRR -> top 8 bits
        4 => (val >> 8) as u8,       // 0xRRRR -> top 8 bits
        _ => return None,
    };
    Some(scaled)
}

fn named_from_index(idx: u8) -> NamedColor {
    match idx {
        0 => NamedColor::Black,
        1 => NamedColor::Red,
        2 => NamedColor::Green,
        3 => NamedColor::Yellow,
        4 => NamedColor::Blue,
        5 => NamedColor::Magenta,
        6 => NamedColor::Cyan,
        7 => NamedColor::White,
        8 => NamedColor::BrightBlack,
        9 => NamedColor::BrightRed,
        10 => NamedColor::BrightGreen,
        11 => NamedColor::BrightYellow,
        12 => NamedColor::BrightBlue,
        13 => NamedColor::BrightMagenta,
        14 => NamedColor::BrightCyan,
        _ => NamedColor::BrightWhite,
    }
}

fn default_named_rgb(color: NamedColor) -> (u8, u8, u8) {
    match color {
        NamedColor::Black => (0, 0, 0),
        NamedColor::Red => (205, 49, 49),
        NamedColor::Green => (13, 188, 121),
        NamedColor::Yellow => (229, 229, 16),
        NamedColor::Blue => (36, 114, 200),
        NamedColor::Magenta => (188, 63, 188),
        NamedColor::Cyan => (17, 168, 205),
        NamedColor::White => (229, 229, 229),
        NamedColor::BrightBlack => (102, 102, 102),
        NamedColor::BrightRed => (241, 76, 76),
        NamedColor::BrightGreen => (35, 209, 139),
        NamedColor::BrightYellow => (245, 245, 67),
        NamedColor::BrightBlue => (59, 142, 234),
        NamedColor::BrightMagenta => (214, 112, 214),
        NamedColor::BrightCyan => (41, 184, 219),
        NamedColor::BrightWhite => (255, 255, 255),
    }
}

fn default_indexed_rgb(idx: u8) -> (u8, u8, u8) {
    match idx {
        // Standard colors (0-15) - delegate to named.
        0..=15 => default_named_rgb(named_from_index(idx)),
        // 6x6x6 color cube (16-231).
        16..=231 => {
            let idx = idx - 16;
            let r_idx = idx / 36;
            let g_idx = (idx % 36) / 6;
            let b_idx = idx % 6;
            let to_val = |i: u8| if i == 0 { 0 } else { 55 + 40 * i };
            (to_val(r_idx), to_val(g_idx), to_val(b_idx))
        }
        // Grayscale (232-255).
        232..=255 => {
            let val = 8 + 10 * (idx - 232);
            (val, val, val)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_x11_rgb_colon() {
        // Standard rgb:RR/GG/BB format (2 hex digits each).
        assert_eq!(
            Color::parse_x11_color("rgb:1e/1e/2e"),
            Some(Color::Rgb(0x1e, 0x1e, 0x2e))
        );
        assert_eq!(
            Color::parse_x11_color("rgb:ff/00/ff"),
            Some(Color::Rgb(255, 0, 255))
        );
    }

    #[test]
    fn test_parse_x11_rgb_4digit() {
        // rgb:RRRR/GGGG/BBBB format (4 hex digits, scale to 8-bit).
        assert_eq!(
            Color::parse_x11_color("rgb:1e1e/1e1e/2e2e"),
            Some(Color::Rgb(0x1e, 0x1e, 0x2e))
        );
    }

    #[test]
    fn test_parse_x11_hash_6() {
        assert_eq!(
            Color::parse_x11_color("#1e1e2e"),
            Some(Color::Rgb(0x1e, 0x1e, 0x2e))
        );
    }

    #[test]
    fn test_parse_x11_hash_3() {
        assert_eq!(
            Color::parse_x11_color("#f0f"),
            Some(Color::Rgb(0xff, 0x00, 0xff))
        );
    }

    #[test]
    fn test_parse_x11_invalid() {
        assert_eq!(Color::parse_x11_color(""), None);
        assert_eq!(Color::parse_x11_color("not-a-color"), None);
        assert_eq!(Color::parse_x11_color("rgb:"), None);
        assert_eq!(Color::parse_x11_color("#12345"), None);
    }
}
