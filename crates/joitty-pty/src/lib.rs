//! PTY (pseudo-terminal) management for Joitty.
//!
//! Handles PTY creation, child process spawning, and I/O on Linux
//! via direct system calls (openpty, TIOCSWINSZ, SIGCHLD).

mod child;
mod error;
mod pty;
pub mod shell_integration;

pub use child::Child;
pub use error::PtyError;
pub use pty::{Pty, PtySize};
