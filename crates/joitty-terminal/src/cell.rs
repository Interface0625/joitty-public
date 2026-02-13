use std::sync::Arc;

use bitflags::bitflags;

use crate::color::Color;

bitflags! {
    /// Cell attribute flags.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct CellFlags: u16 {
        const BOLD          = 0b0000_0000_0001;
        const DIM           = 0b0000_0000_0010;
        const ITALIC        = 0b0000_0000_0100;
        const UNDERLINE     = 0b0000_0000_1000;
        const BLINK_SLOW    = 0b0000_0001_0000;
        const BLINK_FAST    = 0b0000_0010_0000;
        const INVERSE       = 0b0000_0100_0000;
        const HIDDEN        = 0b0000_1000_0000;
        const STRIKETHROUGH = 0b0001_0000_0000;
        /// This cell is the second half of a wide character.
        const WIDE_CHAR_SPACER = 0b0010_0000_0000;
        /// This row wraps to the next line.
        const WRAPLINE      = 0b0100_0000_0000;
    }
}

/// Underline style for a cell.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum UnderlineStyle {
    /// Single straight underline (SGR 4 / 4:1).
    #[default]
    Single,
    /// Double underline (SGR 4:2).
    Double,
    /// Curly/wavy underline (SGR 4:3).
    Curly,
    /// Dotted underline (SGR 4:4).
    Dotted,
    /// Dashed underline (SGR 4:5).
    Dashed,
}

/// A single cell in the terminal grid.
#[derive(Debug, Clone, PartialEq)]
pub struct Cell {
    /// The base character displayed in this cell.
    pub c: char,
    /// Additional combining characters (diacritics, ZWJ sequences).
    /// None in the common case — only allocated when needed.
    pub combining: Option<Box<[char]>>,
    /// Foreground color.
    pub fg: Color,
    /// Background color.
    pub bg: Color,
    /// Attribute flags.
    pub flags: CellFlags,
    /// Underline style (only meaningful when UNDERLINE flag is set).
    pub underline_style: UnderlineStyle,
    /// Underline color (SGR 58). Default means use foreground color.
    pub underline_color: Color,
    /// Hyperlink URI (OSC 8), if any. Arc to share across cells in the same link.
    pub hyperlink: Option<Arc<str>>,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            c: ' ',
            combining: None,
            fg: Color::Default,
            bg: Color::Default,
            flags: CellFlags::empty(),
            underline_style: UnderlineStyle::Single,
            underline_color: Color::Default,
            hyperlink: None,
        }
    }
}

impl Cell {
    /// Reset this cell to a blank space with default colors.
    pub fn reset(&mut self) {
        self.c = ' ';
        self.combining = None;
        self.fg = Color::Default;
        self.bg = Color::Default;
        self.flags = CellFlags::empty();
        self.underline_style = UnderlineStyle::Single;
        self.underline_color = Color::Default;
        self.hyperlink = None;
    }

    /// Check if this cell is visually empty (space with default colors, no attributes).
    pub fn is_empty(&self) -> bool {
        self.c == ' '
            && self.combining.is_none()
            && self.fg == Color::Default
            && self.bg == Color::Default
            && self.flags.is_empty()
            && self.hyperlink.is_none()
    }
}
