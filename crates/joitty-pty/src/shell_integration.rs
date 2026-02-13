//! Shell integration injection for automatic sourcing of Joitty shell scripts.
//!
//! Writes embedded shell integration scripts to a runtime directory and
//! returns environment variables that cause the shell to source them.

use std::fs;
use std::path::{Path, PathBuf};

/// Embedded shell integration scripts.
const BASH_SCRIPT: &str = include_str!("../../../resources/shell-integration/joitty.bash");
const ZSH_SCRIPT: &str = include_str!("../../../resources/shell-integration/joitty.zsh");
const FISH_SCRIPT: &str = include_str!("../../../resources/shell-integration/joitty.fish");

/// The kind of shell being spawned.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ShellKind {
    Bash,
    Zsh,
    Fish,
    Unknown,
}

/// Resolve the shell path from a config value (mirrors child.rs resolve_shell logic).
pub fn resolve_shell_path(requested: Option<&str>) -> String {
    if let Some(shell) = requested {
        return shell.to_owned();
    }
    if let Ok(shell) = std::env::var("SHELL") {
        if !shell.is_empty() {
            return shell;
        }
    }
    "/bin/sh".to_owned()
}

/// Detect the shell kind from the shell path.
fn detect_shell(shell_path: &str) -> ShellKind {
    let name = Path::new(shell_path)
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("");
    match name {
        "bash" => ShellKind::Bash,
        "zsh" => ShellKind::Zsh,
        "fish" => ShellKind::Fish,
        _ => ShellKind::Unknown,
    }
}

/// Get the runtime directory for shell integration scripts.
fn integration_dir() -> Option<PathBuf> {
    // Prefer XDG_RUNTIME_DIR, fall back to /tmp/joitty-<uid>.
    let base = if let Ok(dir) = std::env::var("XDG_RUNTIME_DIR") {
        PathBuf::from(dir)
    } else {
        PathBuf::from(format!("/tmp/joitty-{}", unsafe { libc::getuid() }))
    };
    Some(base.join("joitty").join("shell-integration"))
}

/// Write the shell integration scripts to the runtime directory and return
/// environment variables to inject into the child process.
///
/// Returns `None` if the shell is not recognized or scripts cannot be written.
pub fn prepare_env(shell_path: &str) -> Option<Vec<(String, String)>> {
    let kind = detect_shell(shell_path);
    if kind == ShellKind::Unknown {
        return None;
    }

    let dir = integration_dir()?;

    // Ensure the directory exists.
    if let Err(e) = fs::create_dir_all(&dir) {
        tracing::warn!("failed to create shell integration dir {:?}: {}", dir, e);
        return None;
    }

    let mut env_vars = Vec::new();

    match kind {
        ShellKind::Bash => {
            let script_path = dir.join("joitty.bash");
            if let Err(e) = fs::write(&script_path, BASH_SCRIPT) {
                tracing::warn!("failed to write bash integration: {}", e);
                return None;
            }

            // Create a tiny ENV script that sources our integration.
            // BASH_ENV is sourced for non-interactive shells, but for
            // interactive login shells we need --rcfile or to inject via ENV.
            // The most reliable approach: set ENV (used by bash --posix and
            // some shells) and also set JOITTY_BASH_INJECT.
            //
            // We create a wrapper .bashrc that sources the user's original
            // .bashrc and then our integration.
            let wrapper_path = dir.join("bash_wrapper.bash");
            let wrapper_content = format!(
                "# Joitty shell integration wrapper\n\
                 if [ -f \"$JOITTY_ORIGINAL_BASHRC\" ]; then\n\
                     source \"$JOITTY_ORIGINAL_BASHRC\"\n\
                 elif [ -f \"$HOME/.bashrc\" ]; then\n\
                     source \"$HOME/.bashrc\"\n\
                 fi\n\
                 source \"{}\"\n",
                script_path.display()
            );
            if let Err(e) = fs::write(&wrapper_path, wrapper_content) {
                tracing::warn!("failed to write bash wrapper: {}", e);
                return None;
            }

            // For interactive bash, --rcfile is used instead of ~/.bashrc.
            // But since we're spawning a login shell (argv[0] = -bash),
            // bash reads ~/.bash_profile, not ~/.bashrc.
            // Set ENV which is read by bash in POSIX mode, and also
            // set BASH_ENV for non-interactive subshells.
            env_vars.push((
                "BASH_ENV".into(),
                script_path.to_string_lossy().into_owned(),
            ));
            // Also inject via the profile: create a wrapper profile.
            let profile_wrapper = dir.join("bash_profile_wrapper.bash");
            let profile_content = format!(
                "# Joitty shell integration profile wrapper\n\
                 if [ -f \"$HOME/.bash_profile\" ]; then\n\
                     source \"$HOME/.bash_profile\"\n\
                 elif [ -f \"$HOME/.bash_login\" ]; then\n\
                     source \"$HOME/.bash_login\"\n\
                 elif [ -f \"$HOME/.profile\" ]; then\n\
                     source \"$HOME/.profile\"\n\
                 fi\n\
                 source \"{}\"\n",
                script_path.display()
            );
            if let Err(e) = fs::write(&profile_wrapper, &profile_content) {
                tracing::warn!("failed to write bash profile wrapper: {}", e);
                return None;
            }

            // Set HOME's bash_profile to our wrapper via a symlink trick is
            // too invasive. Instead, use the --rcfile approach but we need
            // to also handle login shells. The cleanest approach used by
            // modern terminals: set JOITTY_BASH_INTEGRATION_SCRIPT and
            // rely on BASH_ENV for non-login, or just always source it.
            //
            // Actually, the most reliable approach: use --init-file for
            // interactive shells. But since we exec as a login shell, bash
            // reads /etc/profile and ~/.bash_profile.
            //
            // Simplest reliable method: set BASH_ENV (works for non-interactive)
            // and also inject via a PROMPT_COMMAND bootstrap.
            let bootstrap = format!("source \"{}\" 2>/dev/null", script_path.display());
            // Prepend to PROMPT_COMMAND if it exists.
            if let Ok(existing) = std::env::var("PROMPT_COMMAND") {
                env_vars.push((
                    "PROMPT_COMMAND".into(),
                    format!("{};{}", bootstrap, existing),
                ));
            } else {
                env_vars.push(("PROMPT_COMMAND".into(), bootstrap));
            }
        }
        ShellKind::Zsh => {
            let script_path = dir.join("joitty.zsh");
            if let Err(e) = fs::write(&script_path, ZSH_SCRIPT) {
                tracing::warn!("failed to write zsh integration: {}", e);
                return None;
            }

            // For Zsh, we use the ZDOTDIR trick:
            // 1. Create a temp ZDOTDIR with a .zshenv that sources our script
            //    and then restores the original ZDOTDIR.
            // 2. Set ZDOTDIR to our temp directory.
            let zsh_dir = dir.join("zsh");
            if let Err(e) = fs::create_dir_all(&zsh_dir) {
                tracing::warn!("failed to create zsh integration dir: {}", e);
                return None;
            }

            let original_zdotdir = std::env::var("ZDOTDIR").unwrap_or_default();

            let zshenv_content = format!(
                "# Joitty Zsh integration bootstrap\n\
                 ZDOTDIR=\"{original_zdotdir}\"\n\
                 if [[ -z \"$ZDOTDIR\" ]]; then\n\
                     ZDOTDIR=\"$HOME\"\n\
                 fi\n\
                 # Source user's .zshenv first.\n\
                 if [[ -f \"$ZDOTDIR/.zshenv\" ]]; then\n\
                     source \"$ZDOTDIR/.zshenv\"\n\
                 fi\n\
                 # Source Joitty integration.\n\
                 source \"{script_path}\"\n",
                original_zdotdir = if original_zdotdir.is_empty() {
                    String::new()
                } else {
                    original_zdotdir.clone()
                },
                script_path = script_path.display(),
            );
            if let Err(e) = fs::write(zsh_dir.join(".zshenv"), zshenv_content) {
                tracing::warn!("failed to write zsh .zshenv wrapper: {}", e);
                return None;
            }

            env_vars.push(("ZDOTDIR".into(), zsh_dir.to_string_lossy().into_owned()));
            if !original_zdotdir.is_empty() {
                env_vars.push(("JOITTY_ORIGINAL_ZDOTDIR".into(), original_zdotdir));
            }
        }
        ShellKind::Fish => {
            // For Fish, we use XDG_DATA_DIRS to inject a vendor_conf.d script.
            let fish_dir = dir.join("fish");
            let vendor_dir = fish_dir.join("fish").join("vendor_conf.d");
            if let Err(e) = fs::create_dir_all(&vendor_dir) {
                tracing::warn!("failed to create fish vendor_conf.d: {}", e);
                return None;
            }

            if let Err(e) = fs::write(vendor_dir.join("joitty.fish"), FISH_SCRIPT) {
                tracing::warn!("failed to write fish integration: {}", e);
                return None;
            }

            // Prepend our fish data dir to XDG_DATA_DIRS.
            let existing = std::env::var("XDG_DATA_DIRS")
                .unwrap_or_else(|_| "/usr/local/share:/usr/share".into());
            env_vars.push((
                "XDG_DATA_DIRS".into(),
                format!("{}:{}", fish_dir.display(), existing),
            ));
        }
        ShellKind::Unknown => return None,
    }

    Some(env_vars)
}
