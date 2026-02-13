#[derive(Debug, thiserror::Error)]
pub enum PtyError {
    #[error("failed to open PTY pair: {0}")]
    OpenPty(rustix::io::Errno),

    #[error("failed to set non-blocking mode: {0}")]
    SetNonBlocking(rustix::io::Errno),

    #[error("failed to resize PTY: {0}")]
    Resize(rustix::io::Errno),

    #[error("fork failed: {0}")]
    Fork(std::io::Error),

    #[error("failed to create new session: {0}")]
    Setsid(rustix::io::Errno),

    #[error("failed to set controlling terminal: {0}")]
    SetControllingTerminal(rustix::io::Errno),

    #[error("exec failed: {0}")]
    Exec(std::io::Error),

    #[error("shell not found: {0}")]
    ShellNotFound(String),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
}
