use std::os::fd::{AsFd, AsRawFd, BorrowedFd, OwnedFd, RawFd};

use rustix::io::Errno;
use rustix::pty::{openpt, ptsname, unlockpt, OpenptFlags};
use rustix::termios::{tcsetwinsize, Winsize};

use crate::PtyError;

/// Terminal dimensions in cells and pixels.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PtySize {
    pub cols: u16,
    pub rows: u16,
    pub pixel_width: u16,
    pub pixel_height: u16,
}

impl Default for PtySize {
    fn default() -> Self {
        Self {
            cols: 80,
            rows: 24,
            pixel_width: 0,
            pixel_height: 0,
        }
    }
}

impl PtySize {
    fn to_winsize(self) -> Winsize {
        Winsize {
            ws_col: self.cols,
            ws_row: self.rows,
            ws_xpixel: self.pixel_width,
            ws_ypixel: self.pixel_height,
        }
    }
}

/// A pseudo-terminal pair (controller + user file descriptors).
///
/// The controller fd is the side read/written by the terminal emulator.
/// The user fd (pts path) is opened by the child process as its stdin/stdout/stderr.
pub struct Pty {
    controller: OwnedFd,
    pts_path: String,
}

impl Pty {
    /// Open a new PTY pair with the given initial size.
    pub fn open(size: PtySize) -> Result<Self, PtyError> {
        // Open the controller (master) side.
        let controller =
            openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).map_err(PtyError::OpenPty)?;

        // Unlock the user (slave) side so it can be opened.
        unlockpt(&controller).map_err(PtyError::OpenPty)?;

        // Get the path to the user side (e.g., /dev/pts/3).
        let pts_path = ptsname(&controller, Vec::new()).map_err(PtyError::OpenPty)?;
        let pts_path = pts_path.to_string_lossy().into_owned();

        // Set initial terminal size.
        tcsetwinsize(&controller, size.to_winsize()).map_err(PtyError::Resize)?;

        // Set controller fd to non-blocking mode.
        set_nonblocking(&controller)?;

        tracing::debug!(pts = %pts_path, "opened PTY pair");

        Ok(Self {
            controller,
            pts_path,
        })
    }

    /// Path to the user (slave) side, e.g. `/dev/pts/3`.
    pub fn pts_path(&self) -> &str {
        &self.pts_path
    }

    /// Resize the terminal.
    pub fn resize(&self, size: PtySize) -> Result<(), PtyError> {
        tcsetwinsize(&self.controller, size.to_winsize()).map_err(PtyError::Resize)?;
        tracing::debug!(cols = size.cols, rows = size.rows, "resized PTY");
        Ok(())
    }
}

impl AsFd for Pty {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.controller.as_fd()
    }
}

impl AsRawFd for Pty {
    fn as_raw_fd(&self) -> RawFd {
        self.controller.as_raw_fd()
    }
}

fn set_nonblocking(fd: &OwnedFd) -> Result<(), PtyError> {
    let flags = rustix::fs::fcntl_getfl(fd).map_err(PtyError::SetNonBlocking)?;
    let new_flags = flags | rustix::fs::OFlags::NONBLOCK;
    rustix::fs::fcntl_setfl(fd, new_flags).map_err(PtyError::SetNonBlocking)?;
    Ok(())
}

/// Open the user (slave) side of a PTY given its path.
///
/// This is called in the child process after fork.
pub(crate) fn open_pts(path: &str) -> Result<OwnedFd, Errno> {
    use rustix::fs::{open, Mode, OFlags};
    use std::ffi::CString;

    let c_path = CString::new(path).map_err(|_| Errno::INVAL)?;
    open(
        c_path.as_c_str(),
        OFlags::RDWR | OFlags::NOCTTY,
        Mode::empty(),
    )
}
