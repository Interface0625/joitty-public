use std::cell::RefCell;
use std::os::fd::AsRawFd;
use std::rc::Rc;

use gtk4::prelude::*;
use gtk4::DrawingArea;

use super::paste::{check_paste_suspicious, show_paste_confirmation, write_paste};
use super::TerminalState;

/// A command palette entry (built-in action or custom command).
pub(crate) enum PaletteEntry {
    Action {
        label: &'static str,
        action: joitty_config::BindingAction,
        shortcut: &'static str,
    },
    Command {
        label: String,
        command: String,
    },
}

impl PaletteEntry {
    pub fn label(&self) -> &str {
        match self {
            PaletteEntry::Action { label, .. } => label,
            PaletteEntry::Command { label, .. } => label,
        }
    }

    pub fn shortcut(&self) -> &str {
        match self {
            PaletteEntry::Action { shortcut, .. } => shortcut,
            PaletteEntry::Command { .. } => "",
        }
    }
}

/// State for the command palette overlay.
#[derive(Default)]
pub(crate) struct PaletteState {
    pub active: bool,
    pub query: String,
    pub selected: usize,
}

pub(crate) fn builtin_palette_entries() -> Vec<PaletteEntry> {
    use joitty_config::BindingAction;
    vec![
        PaletteEntry::Action {
            label: "Copy",
            action: BindingAction::Copy,
            shortcut: "Ctrl+Shift+C",
        },
        PaletteEntry::Action {
            label: "Paste",
            action: BindingAction::Paste,
            shortcut: "Ctrl+Shift+V",
        },
        PaletteEntry::Action {
            label: "Search",
            action: BindingAction::ToggleSearch,
            shortcut: "Ctrl+Shift+F",
        },
        PaletteEntry::Action {
            label: "Search Forward",
            action: BindingAction::SearchForward,
            shortcut: "",
        },
        PaletteEntry::Action {
            label: "Search Backward",
            action: BindingAction::SearchBackward,
            shortcut: "",
        },
        PaletteEntry::Action {
            label: "Scroll Page Up",
            action: BindingAction::ScrollPageUp,
            shortcut: "Shift+PageUp",
        },
        PaletteEntry::Action {
            label: "Scroll Page Down",
            action: BindingAction::ScrollPageDown,
            shortcut: "Shift+PageDown",
        },
        PaletteEntry::Action {
            label: "Scroll to Top",
            action: BindingAction::ScrollToTop,
            shortcut: "Shift+Home",
        },
        PaletteEntry::Action {
            label: "Scroll to Bottom",
            action: BindingAction::ScrollToBottom,
            shortcut: "Shift+End",
        },
        PaletteEntry::Action {
            label: "Previous Prompt",
            action: BindingAction::PrevPrompt,
            shortcut: "Ctrl+Shift+Up",
        },
        PaletteEntry::Action {
            label: "Next Prompt",
            action: BindingAction::NextPrompt,
            shortcut: "Ctrl+Shift+Down",
        },
        PaletteEntry::Action {
            label: "New Window",
            action: BindingAction::NewWindow,
            shortcut: "Ctrl+Shift+N",
        },
        PaletteEntry::Action {
            label: "Toggle Inspector",
            action: BindingAction::ToggleInspector,
            shortcut: "Ctrl+Shift+I",
        },
        PaletteEntry::Action {
            label: "Toggle Vi Mode",
            action: BindingAction::ToggleViMode,
            shortcut: "Ctrl+Shift+Esc",
        },
    ]
}

/// Build the full palette entries list including custom commands from config.
pub(crate) fn palette_entries(custom: &[joitty_config::PaletteCommand]) -> Vec<PaletteEntry> {
    let mut entries = builtin_palette_entries();
    for cmd in custom {
        entries.push(PaletteEntry::Command {
            label: cmd.label.clone(),
            command: cmd.command.clone(),
        });
    }
    entries
}

/// Simple fuzzy match: all query chars must appear in order in the label.
pub(crate) fn fuzzy_matches(query: &str, label: &str) -> bool {
    let mut label_chars = label.chars().flat_map(|c| c.to_lowercase());
    for qc in query.chars().flat_map(|c| c.to_lowercase()) {
        if !label_chars.any(|lc| lc == qc) {
            return false;
        }
    }
    true
}

pub(crate) fn execute_palette_action(
    state: &Rc<RefCell<TerminalState>>,
    da: &DrawingArea,
    action: joitty_config::BindingAction,
) {
    use joitty_config::BindingAction;
    match action {
        BindingAction::Copy => {
            let state = state.borrow();
            if let Some(ref sel) = state.selection {
                let text = state.terminal.selected_text(sel);
                if !text.is_empty() {
                    if let Some(display) = gtk4::gdk::Display::default() {
                        display.clipboard().set_text(&text);
                    }
                }
            }
        }
        BindingAction::Paste => {
            let state_ref = state.borrow();
            let bracketed = state_ref
                .terminal
                .mode()
                .contains(joitty_terminal::TerminalMode::BRACKETED_PASTE);
            let fd = state_ref.pty.as_raw_fd();
            let confirm = state_ref.confirm_paste;
            drop(state_ref);
            let da_paste = da.clone();
            if let Some(display) = gtk4::gdk::Display::default() {
                let clipboard = display.clipboard();
                clipboard.read_text_async(gtk4::gio::Cancellable::NONE, move |result| {
                    if let Ok(Some(text)) = result {
                        let text = text.to_string();
                        if confirm {
                            if let Some(reason) = check_paste_suspicious(&text) {
                                show_paste_confirmation(&da_paste, reason, text, move |t| {
                                    write_paste(fd, &t, bracketed);
                                });
                                return;
                            }
                        }
                        write_paste(fd, &text, bracketed);
                    }
                });
            }
        }
        BindingAction::ScrollPageUp => {
            let mut state = state.borrow_mut();
            let page = state.terminal.rows() as usize;
            state.terminal.scroll_display_up(page / 2);
            state.scroll_pixel_offset = 0.0;
        }
        BindingAction::ScrollPageDown => {
            let mut state = state.borrow_mut();
            let page = state.terminal.rows() as usize;
            state.terminal.scroll_display_down(page / 2);
            state.scroll_pixel_offset = 0.0;
        }
        BindingAction::ScrollToTop => {
            let mut state = state.borrow_mut();
            let max = state.terminal.grid().scrollback_len();
            state.terminal.scroll_display_up(max);
            state.scroll_pixel_offset = 0.0;
        }
        BindingAction::ScrollToBottom => {
            let mut state = state.borrow_mut();
            state.terminal.scroll_display_to_bottom();
            state.scroll_pixel_offset = 0.0;
        }
        BindingAction::ToggleSearch => {
            let mut state = state.borrow_mut();
            state.search.active = !state.search.active;
            if !state.search.active {
                state.search.query.clear();
                state.search.matches.clear();
                state.search.current = 0;
            }
        }
        BindingAction::SearchForward => {
            let mut state = state.borrow_mut();
            if !state.search.matches.is_empty() {
                state.search.current = (state.search.current + 1) % state.search.matches.len();
                let (abs_row, _, _) = state.search.matches[state.search.current];
                state.terminal.scroll_to_abs_row(abs_row);
                state.scroll_pixel_offset = 0.0;
            }
        }
        BindingAction::SearchBackward => {
            let mut state = state.borrow_mut();
            if !state.search.matches.is_empty() {
                if state.search.current == 0 {
                    state.search.current = state.search.matches.len() - 1;
                } else {
                    state.search.current -= 1;
                }
                let (abs_row, _, _) = state.search.matches[state.search.current];
                state.terminal.scroll_to_abs_row(abs_row);
                state.scroll_pixel_offset = 0.0;
            }
        }
        BindingAction::PrevPrompt => {
            let mut state = state.borrow_mut();
            state.terminal.scroll_to_prev_prompt();
            state.scroll_pixel_offset = 0.0;
        }
        BindingAction::NextPrompt => {
            let mut state = state.borrow_mut();
            state.terminal.scroll_to_next_prompt();
            state.scroll_pixel_offset = 0.0;
        }
        BindingAction::NewWindow => {
            let state = state.borrow();
            let exe = std::env::current_exe().unwrap_or_else(|_| "joitty".into());
            let mut cmd = std::process::Command::new(exe);
            if let Some(ref cwd) = state.cwd {
                cmd.current_dir(cwd);
            }
            let _ = cmd.spawn();
        }
        BindingAction::CommandPalette => {} // Already handled.
        BindingAction::ToggleInspector => {
            let mut state = state.borrow_mut();
            state.inspector.active = !state.inspector.active;
        }
        BindingAction::ToggleViMode => {
            let mut state = state.borrow_mut();
            if state.vi.active {
                state.vi.active = false;
                state.vi.visual = None;
                state.vi.pending_g = false;
                state.vi.search_active = false;
                state.selection = None;
            } else {
                let scrollback = state.terminal.grid().scrollback_len();
                let cursor_row = state.terminal.cursor().row;
                let abs_row = if state.terminal.display_offset() == 0 {
                    scrollback + cursor_row as usize
                } else {
                    let visible_start = scrollback - state.terminal.display_offset();
                    visible_start + cursor_row as usize
                };
                state.vi.active = true;
                state.vi.cursor_row = abs_row;
                state.vi.cursor_col = state.terminal.cursor().col;
                state.vi.visual = None;
                state.vi.pending_g = false;
                state.vi.search_active = false;
            }
        }
    }
    da.queue_draw();
}
