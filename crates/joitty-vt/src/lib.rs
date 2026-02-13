//! VT escape sequence parser for Joitty.
//!
//! Wraps the `vte` crate's state machine and translates parsed sequences
//! into structured [`Action`] values that the terminal state machine consumes.

pub mod action;
mod handler;
mod parser;

pub use action::{
    Action, CharsetIndex, ClearMode, KittyGraphicsAction, KittyGraphicsCommand,
    KittyGraphicsDelete, KittyGraphicsFormat, KittyGraphicsTransmission, LineClearMode, PromptMark,
    TabulationClearMode,
};
pub use parser::Parser;
