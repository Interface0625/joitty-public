use std::io::Write;

use gtk4::prelude::*;
use gtk4::DrawingArea;

use super::FromRawFdBorrowed;

/// Check if paste text looks suspicious and should be confirmed.
pub(crate) fn check_paste_suspicious(text: &str) -> Option<&'static str> {
    // Multiline paste (contains newlines that would execute commands).
    if text.contains('\n') || text.contains('\r') {
        return Some("Multiline paste detected — lines may be executed as commands.");
    }
    // Escape sequences that could manipulate the terminal.
    if text.contains('\x1b') {
        return Some("Paste contains escape sequences that could manipulate the terminal.");
    }
    // Null bytes.
    if text.contains('\0') {
        return Some("Paste contains null bytes.");
    }
    // Unicode bidi override and formatting characters that can disguise text.
    for c in text.chars() {
        if matches!(
            c,
            '\u{200E}' | '\u{200F}' | // LRM, RLM
            '\u{202A}' | '\u{202B}' | '\u{202C}' | '\u{202D}' | '\u{202E}' | // LRE, RLE, PDF, LRO, RLO
            '\u{2066}' | '\u{2067}' | '\u{2068}' | '\u{2069}' | // LRI, RLI, FSI, PDI
            '\u{200B}' | '\u{200C}' | '\u{200D}' | // ZWSP, ZWNJ, ZWJ
            '\u{2060}' | '\u{FEFF}' // Word Joiner, BOM/ZWNBSP
        ) {
            return Some("Paste contains invisible Unicode formatting characters that could disguise commands.");
        }
    }
    None
}

/// Show a paste confirmation dialog. Returns immediately; calls `on_confirm` if accepted.
pub(crate) fn show_paste_confirmation(
    da: &DrawingArea,
    reason: &str,
    text: String,
    on_confirm: impl FnOnce(String) + 'static,
) {
    let window = match da.root().and_then(|r| r.downcast::<gtk4::Window>().ok()) {
        Some(w) => w,
        None => {
            on_confirm(text);
            return;
        }
    };

    // Truncate preview for display.
    let preview: String = text.chars().take(200).collect();
    let preview = if text.len() > 200 {
        format!("{}...", preview)
    } else {
        preview
    };

    let dialog = gtk4::MessageDialog::builder()
        .transient_for(&window)
        .modal(true)
        .message_type(gtk4::MessageType::Warning)
        .buttons(gtk4::ButtonsType::None)
        .text("Confirm Paste")
        .secondary_text(format!("{}\n\n{}", reason, preview))
        .build();

    dialog.add_button("Cancel", gtk4::ResponseType::Cancel);
    dialog.add_button("Paste Anyway", gtk4::ResponseType::Accept);

    let on_confirm = std::cell::Cell::new(Some(on_confirm));
    let text = std::cell::Cell::new(Some(text));
    dialog.connect_response(move |dlg, response| {
        dlg.close();
        if response == gtk4::ResponseType::Accept {
            if let (Some(f), Some(t)) = (on_confirm.take(), text.take()) {
                f(t);
            }
        }
    });

    dialog.present();
}

/// Write paste data to the PTY, wrapping with bracketed paste if enabled.
pub(crate) fn write_paste(fd: i32, text: &str, bracketed: bool) {
    let mut file = unsafe { std::fs::File::from_raw_fd_borrowed(fd) };
    if bracketed {
        let _ = file.write_all(b"\x1b[200~");
        let _ = file.write_all(text.as_bytes());
        let _ = file.write_all(b"\x1b[201~");
    } else {
        let _ = file.write_all(text.as_bytes());
    }
}
