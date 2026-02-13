//! Lua-based configuration system for Joitty.
//!
//! Provides sandboxed Lua config evaluation, XDG config path resolution,
//! and conversion from Lua tables to typed Rust config structs.

mod config;
mod error;
mod loader;

pub use config::{
    AutoTheme, BellConfig, BindingAction, Config, Keybinding, LinkPattern, PaletteCommand,
    RendererBackend,
};
pub use error::ConfigError;
pub use loader::load_config;

/// Return the default config file path (~/.config/joitty/config.lua).
pub fn default_config_path() -> Option<std::path::PathBuf> {
    dirs::config_dir().map(|d| d.join("joitty").join("config.lua"))
}
