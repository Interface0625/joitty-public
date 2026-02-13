/// Errors from the font system.
#[derive(Debug, thiserror::Error)]
pub enum FontError {
    #[error("fontconfig initialization failed")]
    FontconfigInit,

    #[error("font not found: {family}")]
    NotFound { family: String },

    #[error("no monospace font available")]
    NoMonospace,

    #[error("font file not readable: {path}")]
    FileNotReadable { path: String },
}
