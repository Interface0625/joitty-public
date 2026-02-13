use std::ffi::CString;
use std::os::fd::AsRawFd;

use crate::pty::open_pts;
use crate::{Pty, PtyError};

/// A child process running inside a PTY.
pub struct Child {
    pid: libc::pid_t,
}

impl Child {
    /// Spawn a child process in the given PTY.
    ///
    /// The child will run the specified shell (or auto-detect one) with its
    /// stdin/stdout/stderr connected to the PTY user side.
    pub fn spawn(pty: &Pty, shell: Option<&str>) -> Result<Self, PtyError> {
        Self::spawn_with_env(pty, shell, &[], None)
    }

    /// Spawn a child process with additional environment variables.
    pub fn spawn_with_env(
        pty: &Pty,
        shell: Option<&str>,
        extra_env: &[(String, String)],
        working_directory: Option<&str>,
    ) -> Result<Self, PtyError> {
        let shell = resolve_shell(shell)?;
        let shell_cstr = CString::new(shell.as_str())
            .map_err(|_| PtyError::ShellNotFound(format!("invalid shell path: {shell}")))?;
        let shell_name = shell_login_name(&shell);
        let shell_name_cstr = CString::new(shell_name)
            .map_err(|_| PtyError::ShellNotFound(format!("invalid shell name: {shell}")))?;

        // Pre-build CStrings for extra env vars (must happen before fork).
        let extra_env_cstrs: Vec<CString> = extra_env
            .iter()
            .filter_map(|(k, v)| CString::new(format!("{k}={v}")).ok())
            .collect();

        // Pre-build CString for working directory (must happen before fork).
        let cwd_cstr = working_directory
            .map(|d| CString::new(d))
            .transpose()
            .map_err(|_| PtyError::ShellNotFound("invalid working directory path".to_owned()))?;

        let pts_path = pty.pts_path().to_owned();

        // Safety: fork() is unsafe. We carefully handle both parent and child sides.
        // In the child, we only call async-signal-safe functions before exec.
        let pid = unsafe { libc::fork() };

        match pid {
            -1 => Err(PtyError::Fork(std::io::Error::last_os_error())),
            0 => {
                // === Child process ===
                // This does not return on success.
                unsafe {
                    child_setup(
                        &pts_path,
                        &shell_cstr,
                        &shell_name_cstr,
                        &extra_env_cstrs,
                        cwd_cstr.as_deref(),
                    )
                }
            }
            pid => {
                tracing::info!(pid, shell = %shell, "spawned child process");
                Ok(Child { pid })
            }
        }
    }

    /// Spawn a child process that executes a command (not a login shell).
    ///
    /// Unlike `spawn`, this uses the program name as `argv[0]` (no `-` prefix)
    /// and passes additional arguments properly.
    pub fn spawn_command(
        pty: &Pty,
        args: &[String],
        working_directory: Option<&str>,
    ) -> Result<Self, PtyError> {
        if args.is_empty() {
            return Err(PtyError::ShellNotFound("empty command".to_owned()));
        }

        let program = &args[0];
        let program_cstr = CString::new(program.as_str())
            .map_err(|_| PtyError::ShellNotFound(format!("invalid command: {program}")))?;

        let argv_cstrings: Vec<CString> = args
            .iter()
            .map(|a| {
                CString::new(a.as_str())
                    .map_err(|_| PtyError::ShellNotFound(format!("invalid argument: {a}")))
            })
            .collect::<Result<Vec<_>, _>>()?;

        // Pre-build CString for working directory (must happen before fork).
        let cwd_cstr = working_directory
            .map(|d| CString::new(d))
            .transpose()
            .map_err(|_| PtyError::ShellNotFound("invalid working directory path".to_owned()))?;

        let pts_path = pty.pts_path().to_owned();

        let pid = unsafe { libc::fork() };

        match pid {
            -1 => Err(PtyError::Fork(std::io::Error::last_os_error())),
            0 => {
                // === Child process ===
                unsafe {
                    command_setup(
                        &pts_path,
                        &program_cstr,
                        &argv_cstrings,
                        cwd_cstr.as_deref(),
                    )
                }
            }
            pid => {
                tracing::info!(pid, command = %program, "spawned command process");
                Ok(Child { pid })
            }
        }
    }

    /// Return the child's PID.
    pub fn pid(&self) -> libc::pid_t {
        self.pid
    }

    /// Check if the child has exited. Returns `Some(exit_code)` if exited.
    pub fn try_wait(&self) -> Option<i32> {
        let mut status: libc::c_int = 0;
        // Safety: valid pid, valid pointer to status.
        let result = unsafe { libc::waitpid(self.pid, &mut status, libc::WNOHANG) };

        if result == self.pid {
            if libc::WIFEXITED(status) {
                Some(libc::WEXITSTATUS(status))
            } else if libc::WIFSIGNALED(status) {
                Some(128 + libc::WTERMSIG(status))
            } else {
                None
            }
        } else {
            None
        }
    }

    /// Wait for the child to exit, blocking. Returns exit code.
    pub fn wait(&self) -> i32 {
        let mut status: libc::c_int = 0;
        // Safety: valid pid, valid pointer to status.
        unsafe {
            libc::waitpid(self.pid, &mut status, 0);
        }

        if libc::WIFEXITED(status) {
            libc::WEXITSTATUS(status)
        } else if libc::WIFSIGNALED(status) {
            128 + libc::WTERMSIG(status)
        } else {
            1
        }
    }

    /// Send a signal to the child process.
    pub fn signal(&self, sig: libc::c_int) {
        // Safety: valid pid and signal number.
        unsafe {
            libc::kill(self.pid, sig);
        }
    }
}

/// Run in the child process after fork. Does not return on success.
///
/// # Safety
/// Must only be called in the child process immediately after fork.
/// Only async-signal-safe functions are used before exec.
unsafe fn child_setup(
    pts_path: &str,
    shell: &CString,
    shell_name: &CString,
    extra_env: &[CString],
    working_directory: Option<&std::ffi::CStr>,
) -> ! {
    // Create a new session (detach from parent's controlling terminal).
    if libc::setsid() == -1 {
        libc::_exit(1);
    }

    // Open the user side of the PTY.
    let pts_fd = match open_pts(pts_path) {
        Ok(fd) => fd,
        Err(_) => libc::_exit(1),
    };

    // Set as controlling terminal.
    if libc::ioctl(pts_fd.as_raw_fd(), libc::TIOCSCTTY, 0) == -1 {
        libc::_exit(1);
    }

    // Duplicate PTY fd to stdin/stdout/stderr.
    let raw_fd = pts_fd.as_raw_fd();
    if libc::dup2(raw_fd, libc::STDIN_FILENO) == -1 {
        libc::_exit(1);
    }
    if libc::dup2(raw_fd, libc::STDOUT_FILENO) == -1 {
        libc::_exit(1);
    }
    if libc::dup2(raw_fd, libc::STDERR_FILENO) == -1 {
        libc::_exit(1);
    }

    // Close the original fd if it's not one of 0/1/2.
    if raw_fd > 2 {
        drop(pts_fd);
    } else {
        // Prevent OwnedFd from closing a fd we just dup2'd to.
        std::mem::forget(pts_fd);
    }

    // Reset signal handlers to defaults using sigaction (async-signal-safe).
    reset_signal_default(libc::SIGCHLD);
    reset_signal_default(libc::SIGHUP);
    reset_signal_default(libc::SIGINT);
    reset_signal_default(libc::SIGQUIT);
    reset_signal_default(libc::SIGTERM);
    reset_signal_default(libc::SIGALRM);

    // Set terminal environment variables.
    // putenv requires the string to remain valid, so we forget the CStrings
    // (they won't leak since execvp replaces the process immediately after).
    let term = CString::new("TERM=xterm-256color").unwrap();
    libc::putenv(term.as_ptr() as *mut _);
    std::mem::forget(term);

    let colorterm = CString::new("COLORTERM=truecolor").unwrap();
    libc::putenv(colorterm.as_ptr() as *mut _);
    std::mem::forget(colorterm);

    let term_program = CString::new("TERM_PROGRAM=joitty").unwrap();
    libc::putenv(term_program.as_ptr() as *mut _);
    std::mem::forget(term_program);

    let term_program_version = CString::new(format!(
        "TERM_PROGRAM_VERSION={}",
        env!("CARGO_PKG_VERSION")
    ))
    .unwrap();
    libc::putenv(term_program_version.as_ptr() as *mut _);
    std::mem::forget(term_program_version);

    // Set extra environment variables (e.g., for shell integration).
    for env_cstr in extra_env {
        libc::putenv(env_cstr.as_ptr() as *mut _);
        // Note: we don't forget these because they were allocated before fork
        // and the CString references remain valid through the exec call.
        // The exec will replace the process image anyway.
    }

    // Change to working directory if specified.
    if let Some(dir) = working_directory {
        libc::chdir(dir.as_ptr());
    }

    // Exec the shell as a login shell (argv[0] = "-shell_name").
    let argv = [shell_name.as_ptr(), std::ptr::null()];
    libc::execvp(shell.as_ptr(), argv.as_ptr());

    // If exec fails, exit.
    libc::_exit(127);
}

/// Run in the child process after fork for command execution. Does not return on success.
///
/// # Safety
/// Must only be called in the child process immediately after fork.
/// Only async-signal-safe functions are used before exec.
unsafe fn command_setup(
    pts_path: &str,
    program: &CString,
    argv: &[CString],
    working_directory: Option<&std::ffi::CStr>,
) -> ! {
    // Create a new session (detach from parent's controlling terminal).
    if libc::setsid() == -1 {
        libc::_exit(1);
    }

    // Open the user side of the PTY.
    let pts_fd = match open_pts(pts_path) {
        Ok(fd) => fd,
        Err(_) => libc::_exit(1),
    };

    // Set as controlling terminal.
    if libc::ioctl(pts_fd.as_raw_fd(), libc::TIOCSCTTY, 0) == -1 {
        libc::_exit(1);
    }

    // Duplicate PTY fd to stdin/stdout/stderr.
    let raw_fd = pts_fd.as_raw_fd();
    if libc::dup2(raw_fd, libc::STDIN_FILENO) == -1 {
        libc::_exit(1);
    }
    if libc::dup2(raw_fd, libc::STDOUT_FILENO) == -1 {
        libc::_exit(1);
    }
    if libc::dup2(raw_fd, libc::STDERR_FILENO) == -1 {
        libc::_exit(1);
    }

    if raw_fd > 2 {
        drop(pts_fd);
    } else {
        std::mem::forget(pts_fd);
    }

    // Reset signal handlers to defaults using sigaction (async-signal-safe).
    reset_signal_default(libc::SIGCHLD);
    reset_signal_default(libc::SIGHUP);
    reset_signal_default(libc::SIGINT);
    reset_signal_default(libc::SIGQUIT);
    reset_signal_default(libc::SIGTERM);
    reset_signal_default(libc::SIGALRM);

    // Set terminal environment variables.
    let term = CString::new("TERM=xterm-256color").unwrap();
    libc::putenv(term.as_ptr() as *mut _);
    std::mem::forget(term);

    let colorterm = CString::new("COLORTERM=truecolor").unwrap();
    libc::putenv(colorterm.as_ptr() as *mut _);
    std::mem::forget(colorterm);

    let term_program = CString::new("TERM_PROGRAM=joitty").unwrap();
    libc::putenv(term_program.as_ptr() as *mut _);
    std::mem::forget(term_program);

    let term_program_version = CString::new(format!(
        "TERM_PROGRAM_VERSION={}",
        env!("CARGO_PKG_VERSION")
    ))
    .unwrap();
    libc::putenv(term_program_version.as_ptr() as *mut _);
    std::mem::forget(term_program_version);

    // Change to working directory if specified.
    if let Some(dir) = working_directory {
        libc::chdir(dir.as_ptr());
    }

    // Build argv pointer array: [arg0, arg1, ..., NULL].
    let mut argv_ptrs: Vec<*const libc::c_char> = argv.iter().map(|a| a.as_ptr()).collect();
    argv_ptrs.push(std::ptr::null());

    libc::execvp(program.as_ptr(), argv_ptrs.as_ptr());

    // If exec fails, exit.
    libc::_exit(127);
}

/// Reset a signal handler to SIG_DFL using sigaction (async-signal-safe).
///
/// # Safety
/// Must only be called with a valid signal number.
unsafe fn reset_signal_default(sig: libc::c_int) {
    let mut sa: libc::sigaction = std::mem::zeroed();
    sa.sa_sigaction = libc::SIG_DFL;
    libc::sigemptyset(&mut sa.sa_mask);
    sa.sa_flags = 0;
    libc::sigaction(sig, &sa, std::ptr::null_mut());
}

/// Determine which shell to use.
fn resolve_shell(requested: Option<&str>) -> Result<String, PtyError> {
    if let Some(shell) = requested {
        return Ok(shell.to_owned());
    }

    // Try $SHELL.
    if let Ok(shell) = std::env::var("SHELL") {
        if !shell.is_empty() {
            return Ok(shell);
        }
    }

    // Fallback to /bin/sh.
    if std::path::Path::new("/bin/sh").exists() {
        return Ok("/bin/sh".to_owned());
    }

    Err(PtyError::ShellNotFound("no shell found".to_owned()))
}

/// Derive a login shell name: `/bin/zsh` -> `-zsh`.
fn shell_login_name(path: &str) -> String {
    let name = std::path::Path::new(path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("sh");
    format!("-{name}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_shell_login_name() {
        assert_eq!(shell_login_name("/bin/zsh"), "-zsh");
        assert_eq!(shell_login_name("/usr/bin/bash"), "-bash");
        assert_eq!(shell_login_name("/bin/sh"), "-sh");
        assert_eq!(shell_login_name("fish"), "-fish");
    }
}
