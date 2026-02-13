//! Terminal emulation state machine for Joitty.
//!
//! Manages the terminal grid, cursor, modes, scrollback buffer, color palette,
//! and processes VT escape sequences into state changes.

mod cell;
mod color;
mod cursor;
mod grid;
mod kitty_graphics;
mod mode;
pub mod placeholder;
mod selection;
mod term;

pub use cell::{Cell, CellFlags, UnderlineStyle};
pub use color::{Color, NamedColor};
pub use cursor::{Cursor, CursorShape};
pub use grid::Grid;
pub use kitty_graphics::{ImagePlacement, StoredImage};
pub use mode::TerminalMode;
pub use placeholder::{decode_placeholder, PlaceholderInfo, PLACEHOLDER_CHAR};
pub use selection::{Selection, SelectionPoint, SelectionType};
pub use term::{Terminal, TerminalEvent};
