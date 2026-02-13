/// Errors from the configuration system.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config file not found: {path}")]
    NotFound { path: String },

    #[error("lua error: {0}")]
    Lua(#[from] mlua::Error),

    #[error("config must return a table")]
    NotATable,

    #[error("invalid config value for '{key}': {reason}")]
    InvalidValue { key: String, reason: String },

    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}
