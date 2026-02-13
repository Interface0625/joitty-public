use bitflags::bitflags;

bitflags! {
    /// Terminal mode flags.
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub struct TerminalMode: u32 {
        /// Cursor keys send application sequences (DECCKM).
        const APP_CURSOR           = 1 << 0;
        /// Line wrapping enabled (DECAWM).
        const LINE_WRAP            = 1 << 1;
        /// Origin mode: cursor addressing relative to scroll region (DECOM).
        const ORIGIN               = 1 << 2;
        /// Insert mode (IRM).
        const INSERT               = 1 << 3;
        /// Show cursor (DECTCEM).
        const SHOW_CURSOR          = 1 << 4;
        /// Application keypad mode (DECNKM / DECKPAM).
        const APP_KEYPAD           = 1 << 5;
        /// Mouse click reporting.
        const MOUSE_REPORT_CLICK   = 1 << 6;
        /// Mouse motion reporting (button held).
        const MOUSE_DRAG           = 1 << 7;
        /// Mouse motion reporting (any movement).
        const MOUSE_MOTION         = 1 << 8;
        /// UTF-8 extended mouse coordinates.
        const UTF8_MOUSE           = 1 << 9;
        /// SGR extended mouse coordinates.
        const SGR_MOUSE            = 1 << 10;
        /// SGR-Pixels mouse coordinates.
        const SGR_PIXELS_MOUSE     = 1 << 11;
        /// Alternate screen buffer active.
        const ALT_SCREEN           = 1 << 12;
        /// Bracketed paste mode.
        const BRACKETED_PASTE      = 1 << 13;
        /// Focus events reporting.
        const FOCUS_IN_OUT         = 1 << 14;
        /// Kitty keyboard protocol.
        const KITTY_KEYBOARD       = 1 << 15;
        /// Synchronized output (mode 2026).
        const SYNC_OUTPUT          = 1 << 16;
    }
}

impl Default for TerminalMode {
    fn default() -> Self {
        Self::LINE_WRAP | Self::SHOW_CURSOR
    }
}

impl TerminalMode {
    /// Set or reset a private (DEC) mode by its numeric code.
    pub fn set_private_mode(&mut self, mode: u16, enable: bool) {
        let flag = match mode {
            1 => Self::APP_CURSOR,
            7 => Self::LINE_WRAP,
            6 => Self::ORIGIN,
            25 => Self::SHOW_CURSOR,
            1000 => Self::MOUSE_REPORT_CLICK,
            1002 => Self::MOUSE_DRAG,
            1003 => Self::MOUSE_MOTION,
            1005 => Self::UTF8_MOUSE,
            1006 => Self::SGR_MOUSE,
            1016 => Self::SGR_PIXELS_MOUSE,
            1049 => Self::ALT_SCREEN,
            2004 => Self::BRACKETED_PASTE,
            1004 => Self::FOCUS_IN_OUT,
            2026 => Self::SYNC_OUTPUT,
            // Alt screen variants: 47 and 1047 toggle ALT_SCREEN (without
            // cursor save/restore — that is handled by term.rs).
            47 | 1047 => Self::ALT_SCREEN,
            // 1048 is DECSC/DECRC (save/restore cursor) — no mode flag;
            // handled entirely in term.rs.
            1048 => return,
            _ => {
                tracing::trace!(mode, enable, "unhandled private mode");
                return;
            }
        };

        if enable {
            self.insert(flag);
        } else {
            self.remove(flag);
        }
    }
}
