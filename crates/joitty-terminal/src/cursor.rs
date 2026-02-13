use crate::cell::{Cell, CellFlags};
use crate::color::Color;

/// Cursor shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

/// Terminal cursor state.
#[derive(Debug, Clone)]
pub struct Cursor {
    /// Column position (0-indexed).
    pub col: u16,
    /// Row position (0-indexed).
    pub row: u16,
    /// Current cell template (attributes applied to newly printed characters).
    pub template: Cell,
    /// Cursor shape.
    pub shape: CursorShape,
    /// Whether the cursor is visible.
    pub visible: bool,
    /// Whether the cursor is at the pending wrap position.
    /// When true, the next printable character will wrap to the next line.
    pub pending_wrap: bool,
}

impl Default for Cursor {
    fn default() -> Self {
        Self {
            col: 0,
            row: 0,
            template: Cell::default(),
            shape: CursorShape::default(),
            visible: true,
            pending_wrap: false,
        }
    }
}

/// Saved cursor state (for DECSC/DECRC).
#[derive(Debug, Clone)]
pub struct SavedCursor {
    pub col: u16,
    pub row: u16,
    pub fg: Color,
    pub bg: Color,
    pub flags: CellFlags,
}

impl Default for SavedCursor {
    fn default() -> Self {
        Self {
            col: 0,
            row: 0,
            fg: Color::Default,
            bg: Color::Default,
            flags: CellFlags::empty(),
        }
    }
}
