//! Font discovery, shaping, and rasterization for Joitty.
//!
//! Uses fontconfig for discovery on Linux. Text shaping via rustybuzz
//! and rasterization via swash are planned for the wgpu renderer.

mod config;
mod discovery;
mod error;
mod nerd_font;

pub use config::{CodepointMapEntry, FontConfig};
pub use discovery::{FontDiscovery, FontSet, ResolvedFont};
pub use error::FontError;
pub use nerd_font::is_nerd_font_symbol;
