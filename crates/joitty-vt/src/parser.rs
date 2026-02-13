use crate::action::{
    Action, KittyGraphicsAction, KittyGraphicsCommand, KittyGraphicsDelete, KittyGraphicsFormat,
    KittyGraphicsTransmission,
};
use crate::handler::ActionHandler;

/// APC interceptor state.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ApcState {
    /// Normal mode: pass bytes through to vte.
    Ground,
    /// Seen ESC byte (0x1B), waiting for next byte.
    Escape,
    /// Inside APC string (after ESC _), buffering content.
    ApcString,
    /// Inside APC string, seen ESC, waiting for \ to terminate.
    ApcEscape,
}

/// Maximum size of the APC buffer (50 MB). APC sequences larger than this
/// are discarded to prevent memory exhaustion from malicious input.
const APC_MAX_LEN: usize = 50 * 1024 * 1024;

/// VT escape sequence parser.
///
/// Wraps the `vte` crate's state machine. Feed bytes in via [`Parser::advance`],
/// then drain the resulting actions.
///
/// Intercepts APC sequences (used by Kitty graphics protocol) before they
/// reach the vte parser, since vte 0.15 silently discards APC content.
pub struct Parser {
    state: vte::Parser,
    /// APC interceptor state.
    apc_state: ApcState,
    /// Buffer for APC content bytes.
    apc_buf: Vec<u8>,
    /// Whether we have a pending ESC byte from the previous buffer that
    /// needs to be re-injected into vte (when ESC was at the end of a
    /// read and turned out not to start an APC sequence).
    pending_esc: bool,
}

impl Parser {
    pub fn new() -> Self {
        Self {
            state: vte::Parser::new(),
            apc_state: ApcState::Ground,
            apc_buf: Vec::new(),
            pending_esc: false,
        }
    }

    /// Feed a slice of bytes into the parser and collect resulting actions.
    ///
    /// APC sequences (ESC _ ... ESC \) are intercepted and parsed as Kitty
    /// graphics commands. All other bytes are passed through to the vte parser.
    pub fn advance(&mut self, bytes: &[u8]) -> Vec<Action> {
        let mut handler = ActionHandler::new();
        let mut pass_start = 0;

        // If we have a pending ESC from the previous buffer, resolve it now.
        if self.pending_esc {
            self.pending_esc = false;
            if bytes.first() == Some(&b'_') {
                // ESC _ : start of APC string.
                self.apc_state = ApcState::ApcString;
                self.apc_buf.clear();
                pass_start = 1; // Skip the '_' byte.
            } else {
                // Not APC. Feed the ESC to vte, then continue with this buffer.
                self.apc_state = ApcState::Ground;
                self.state.advance(&mut handler, &[0x1B]);
            }
        }

        for i in 0..bytes.len() {
            // Skip bytes already consumed by pending ESC resolution.
            if i < pass_start {
                continue;
            }

            let byte = bytes[i];

            match self.apc_state {
                ApcState::Ground => {
                    if byte == 0x1B {
                        // Flush accumulated bytes to vte.
                        if pass_start < i {
                            self.state.advance(&mut handler, &bytes[pass_start..i]);
                        }
                        self.apc_state = ApcState::Escape;
                        pass_start = i; // Will re-pass ESC if not APC.
                    }
                }
                ApcState::Escape => {
                    if byte == b'_' {
                        // ESC _ : start of APC string.
                        self.apc_state = ApcState::ApcString;
                        self.apc_buf.clear();
                        pass_start = i + 1; // Skip past ESC _ in vte stream.
                    } else {
                        // Not APC. Pass the ESC and this byte through to vte.
                        self.apc_state = ApcState::Ground;
                        // pass_start already points to the ESC byte, so vte
                        // will see it on the next flush. No adjustment needed.
                    }
                }
                ApcState::ApcString => {
                    if byte == 0x1B {
                        self.apc_state = ApcState::ApcEscape;
                    } else if self.apc_buf.len() < APC_MAX_LEN {
                        self.apc_buf.push(byte);
                    }
                    // Bytes beyond APC_MAX_LEN are silently dropped; the
                    // sequence will still be terminated normally by ESC \.
                }
                ApcState::ApcEscape => {
                    if byte == b'\\' {
                        // ESC \ : ST terminates APC string.
                        // Parse the APC content.
                        if self.apc_buf.starts_with(b"G") {
                            if let Some(cmd) = parse_kitty_graphics(&self.apc_buf[1..]) {
                                handler.actions.push(Action::KittyGraphics(cmd));
                            }
                        }
                        self.apc_buf.clear();
                        self.apc_state = ApcState::Ground;
                        pass_start = i + 1;
                    } else {
                        // ESC followed by something other than \ inside APC.
                        // Push ESC and this byte into buffer and stay in APC.
                        self.apc_buf.push(0x1B);
                        self.apc_buf.push(byte);
                        self.apc_state = ApcState::ApcString;
                    }
                }
            }
        }

        // Flush remaining bytes to vte (if not in APC mode).
        if self.apc_state == ApcState::Ground && pass_start < bytes.len() {
            self.state.advance(&mut handler, &bytes[pass_start..]);
        } else if self.apc_state == ApcState::Escape {
            // ESC was the last byte in this buffer. We can't tell yet if
            // it starts an APC sequence. Save it for the next advance() call.
            self.pending_esc = true;
            self.apc_state = ApcState::Ground;
        }

        handler.actions
    }
}

impl Default for Parser {
    fn default() -> Self {
        Self::new()
    }
}

/// Parse a Kitty graphics command payload (everything after 'G' in the APC).
///
/// Format: `key=value,key=value,...;base64payload`
fn parse_kitty_graphics(data: &[u8]) -> Option<KittyGraphicsCommand> {
    let data = std::str::from_utf8(data).ok()?;

    // Split into control part and payload at the first ';'.
    let (control, payload) = if let Some(idx) = data.find(';') {
        (&data[..idx], &data[idx + 1..])
    } else {
        (data, "")
    };

    let mut cmd = KittyGraphicsCommand {
        action: KittyGraphicsAction::Transmit,
        id: 0,
        image_number: 0,
        placement_id: 0,
        transmission: KittyGraphicsTransmission::Direct,
        format: KittyGraphicsFormat::Rgba,
        src_width: 0,
        src_height: 0,
        columns: 0,
        rows: 0,
        x_offset: 0,
        y_offset: 0,
        z_index: 0,
        more_chunks: false,
        quiet: 0,
        delete: None,
        payload: payload.as_bytes().to_vec(),
        frame_gap: 0,
        background_frame: 0,
        edit_frame: 0,
        anim_state: 0,
        loop_count: 0,
        composition_mode: 0,
        background_color: 0,
    };

    // First pass: find the action type so we can resolve overloaded keys.
    let mut has_explicit_action = false;
    for kv in control.split(',') {
        if let Some((key, val)) = kv.split_once('=') {
            if key == "a" {
                has_explicit_action = true;
                cmd.action = match val {
                    "t" => KittyGraphicsAction::Transmit,
                    "T" => KittyGraphicsAction::TransmitAndDisplay,
                    "p" => KittyGraphicsAction::Display,
                    "d" => KittyGraphicsAction::Delete,
                    "q" => KittyGraphicsAction::Query,
                    "f" => KittyGraphicsAction::TransmitFrame,
                    "a" => KittyGraphicsAction::AnimateControl,
                    "c" => KittyGraphicsAction::ComposeFrame,
                    _ => KittyGraphicsAction::Transmit,
                };
                break;
            }
        }
    }

    let is_animation = matches!(
        cmd.action,
        KittyGraphicsAction::TransmitFrame
            | KittyGraphicsAction::AnimateControl
            | KittyGraphicsAction::ComposeFrame
    );

    // Second pass: parse all key=value pairs, resolving overloaded keys
    // based on whether this is an animation command.
    for kv in control.split(',') {
        if let Some((key, val)) = kv.split_once('=') {
            match key {
                "a" => {} // Already handled.
                "i" => cmd.id = val.parse().unwrap_or(0),
                "I" => cmd.image_number = val.parse().unwrap_or(0),
                "p" => cmd.placement_id = val.parse().unwrap_or(0),
                "t" => {
                    cmd.transmission = match val {
                        "d" => KittyGraphicsTransmission::Direct,
                        "f" => KittyGraphicsTransmission::File,
                        "t" => KittyGraphicsTransmission::TempFile,
                        "s" => KittyGraphicsTransmission::SharedMemory,
                        _ => KittyGraphicsTransmission::Direct,
                    };
                }
                "f" => {
                    cmd.format = match val {
                        "32" => KittyGraphicsFormat::Rgba,
                        "24" => KittyGraphicsFormat::Rgb,
                        "100" => KittyGraphicsFormat::Png,
                        _ => KittyGraphicsFormat::Rgba,
                    };
                }
                "s" => {
                    if is_animation && cmd.action == KittyGraphicsAction::AnimateControl {
                        cmd.anim_state = val.parse().unwrap_or(0);
                    } else {
                        cmd.src_width = val.parse().unwrap_or(0);
                    }
                }
                "v" => {
                    if is_animation && cmd.action == KittyGraphicsAction::AnimateControl {
                        cmd.loop_count = val.parse().unwrap_or(0);
                    } else {
                        cmd.src_height = val.parse().unwrap_or(0);
                    }
                }
                "c" => {
                    if is_animation {
                        cmd.background_frame = val.parse().unwrap_or(0);
                    } else {
                        cmd.columns = val.parse().unwrap_or(0);
                    }
                }
                "r" => {
                    if is_animation {
                        cmd.edit_frame = val.parse().unwrap_or(0);
                    } else {
                        cmd.rows = val.parse().unwrap_or(0);
                    }
                }
                "X" => {
                    if is_animation {
                        cmd.composition_mode = val.parse().unwrap_or(0);
                    } else {
                        cmd.x_offset = val.parse().unwrap_or(0);
                    }
                }
                "Y" => {
                    if is_animation {
                        cmd.background_color = val.parse().unwrap_or(0);
                    } else {
                        cmd.y_offset = val.parse().unwrap_or(0);
                    }
                }
                "z" => {
                    if is_animation {
                        cmd.frame_gap = val.parse().unwrap_or(0);
                    } else {
                        cmd.z_index = val.parse().unwrap_or(0);
                    }
                }
                "m" => cmd.more_chunks = val == "1",
                "q" => cmd.quiet = val.parse().unwrap_or(0),
                "d" => {
                    // Lowercase = delete placements only (keep image data).
                    // Uppercase = delete image data as well.
                    let first = val.as_bytes().first().copied().unwrap_or(b'a');
                    let free_data = first.is_ascii_uppercase();
                    cmd.delete = Some(match first.to_ascii_lowercase() {
                        b'a' => KittyGraphicsDelete::All { free_data },
                        b'c' => KittyGraphicsDelete::AtCursor { free_data },
                        b'n' => KittyGraphicsDelete::Column { free_data },
                        b'e' => KittyGraphicsDelete::Row { free_data },
                        b'i' => KittyGraphicsDelete::ById {
                            id: cmd.id,
                            free_data,
                        },
                        b'z' => KittyGraphicsDelete::ByZIndex {
                            z: cmd.z_index,
                            free_data,
                        },
                        _ => KittyGraphicsDelete::All { free_data },
                    });
                }
                "x" => cmd.x_offset = val.parse().unwrap_or(0),
                "y" => cmd.y_offset = val.parse().unwrap_or(0),
                _ => {} // Ignore unknown keys.
            }
        }
    }

    // Determine action: if no explicit 'a=' was given and there's payload data,
    // it's transmit+display when placement keys (c, r) are present.
    if !has_explicit_action
        && !payload.is_empty()
        && (cmd.columns > 0 || cmd.rows > 0 || cmd.id == 0)
    {
        cmd.action = KittyGraphicsAction::TransmitAndDisplay;
    }

    Some(cmd)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::action::*;

    #[test]
    fn test_print_ascii() {
        let mut parser = Parser::new();
        let actions = parser.advance(b"hello");
        assert_eq!(
            actions,
            vec![
                Action::Print('h'),
                Action::Print('e'),
                Action::Print('l'),
                Action::Print('l'),
                Action::Print('o'),
            ]
        );
    }

    #[test]
    fn test_cursor_movement() {
        let mut parser = Parser::new();

        // CUU: ESC[5A - cursor up 5
        let actions = parser.advance(b"\x1b[5A");
        assert_eq!(actions, vec![Action::CursorUp(5)]);

        // CUD: ESC[3B - cursor down 3
        let actions = parser.advance(b"\x1b[3B");
        assert_eq!(actions, vec![Action::CursorDown(3)]);

        // CUP: ESC[10;20H - cursor to row 10, col 20 (0-indexed: 9, 19)
        let actions = parser.advance(b"\x1b[10;20H");
        assert_eq!(actions, vec![Action::CursorPosition { row: 9, col: 19 }]);
    }

    #[test]
    fn test_cursor_default_params() {
        let mut parser = Parser::new();

        // CUU with no param defaults to 1.
        let actions = parser.advance(b"\x1b[A");
        assert_eq!(actions, vec![Action::CursorUp(1)]);

        // CUP with no params defaults to (1,1) -> (0,0).
        let actions = parser.advance(b"\x1b[H");
        assert_eq!(actions, vec![Action::CursorPosition { row: 0, col: 0 }]);
    }

    #[test]
    fn test_erase() {
        let mut parser = Parser::new();

        // ED 2 - erase entire display.
        let actions = parser.advance(b"\x1b[2J");
        assert_eq!(actions, vec![Action::EraseInDisplay(ClearMode::All)]);

        // EL 0 - erase to end of line.
        let actions = parser.advance(b"\x1b[K");
        assert_eq!(actions, vec![Action::EraseInLine(LineClearMode::Right)]);
    }

    #[test]
    fn test_sgr_basic() {
        let mut parser = Parser::new();

        // Bold.
        let actions = parser.advance(b"\x1b[1m");
        assert_eq!(actions, vec![Action::SetAttribute(Attribute::Bold)]);

        // Reset.
        let actions = parser.advance(b"\x1b[0m");
        assert_eq!(actions, vec![Action::SetAttribute(Attribute::Reset)]);
    }

    #[test]
    fn test_sgr_colors() {
        let mut parser = Parser::new();

        // Red foreground.
        let actions = parser.advance(b"\x1b[31m");
        assert_eq!(
            actions,
            vec![Action::SetAttribute(Attribute::Foreground(Color::Named(1)))]
        );

        // 256-color background.
        let actions = parser.advance(b"\x1b[48;5;200m");
        assert_eq!(
            actions,
            vec![Action::SetAttribute(Attribute::Background(Color::Indexed(
                200
            )))]
        );

        // 24-bit RGB foreground.
        let actions = parser.advance(b"\x1b[38;2;255;128;0m");
        assert_eq!(
            actions,
            vec![Action::SetAttribute(Attribute::Foreground(Color::Rgb(
                255, 128, 0
            )))]
        );
    }

    #[test]
    fn test_c0_controls() {
        let mut parser = Parser::new();

        let actions = parser.advance(b"\r\n\x08\x07\x09");
        assert_eq!(
            actions,
            vec![
                Action::CarriageReturn,
                Action::Linefeed,
                Action::Backspace,
                Action::Bell,
                Action::HorizontalTab,
            ]
        );
    }

    #[test]
    fn test_esc_sequences() {
        let mut parser = Parser::new();

        // Save cursor.
        let actions = parser.advance(b"\x1b7");
        assert_eq!(actions, vec![Action::SaveCursorPosition]);

        // Restore cursor.
        let actions = parser.advance(b"\x1b8");
        assert_eq!(actions, vec![Action::RestoreCursorPosition]);

        // Reverse index.
        let actions = parser.advance(b"\x1bM");
        assert_eq!(actions, vec![Action::ReverseIndex]);

        // Full reset.
        let actions = parser.advance(b"\x1bc");
        assert_eq!(actions, vec![Action::Reset]);
    }

    #[test]
    fn test_osc_title() {
        let mut parser = Parser::new();

        // OSC 0 (set title) with ST terminator.
        let actions = parser.advance(b"\x1b]0;My Terminal\x1b\\");
        assert_eq!(actions, vec![Action::SetTitle("My Terminal".to_owned())]);
    }

    #[test]
    fn test_private_modes() {
        let mut parser = Parser::new();

        // DECSET 1049 - enable alt screen.
        let actions = parser.advance(b"\x1b[?1049h");
        assert_eq!(actions, vec![Action::SetPrivateMode(1049)]);

        // DECRST 1049 - disable alt screen.
        let actions = parser.advance(b"\x1b[?1049l");
        assert_eq!(actions, vec![Action::ResetPrivateMode(1049)]);
    }

    #[test]
    fn test_scroll_region() {
        let mut parser = Parser::new();

        // DECSTBM: set scroll region rows 5-20 (0-indexed: 4-19).
        let actions = parser.advance(b"\x1b[5;20r");
        assert_eq!(
            actions,
            vec![Action::SetScrollingRegion { top: 4, bottom: 19 }]
        );
    }

    #[test]
    fn test_mixed_content() {
        let mut parser = Parser::new();

        // Typical shell output: colored text with newlines.
        let actions = parser.advance(b"\x1b[32mhello\x1b[0m\r\n");
        assert_eq!(
            actions,
            vec![
                Action::SetAttribute(Attribute::Foreground(Color::Named(2))),
                Action::Print('h'),
                Action::Print('e'),
                Action::Print('l'),
                Action::Print('l'),
                Action::Print('o'),
                Action::SetAttribute(Attribute::Reset),
                Action::CarriageReturn,
                Action::Linefeed,
            ]
        );
    }

    #[test]
    fn test_kitty_keyboard_push() {
        let mut parser = Parser::new();
        // CSI > 1 u — push flags=1
        let actions = parser.advance(b"\x1b[>1u");
        assert_eq!(actions, vec![Action::PushKittyKeyboard(1)]);
    }

    #[test]
    fn test_kitty_keyboard_pop() {
        let mut parser = Parser::new();
        // CSI < 2 u — pop 2 entries
        let actions = parser.advance(b"\x1b[<2u");
        assert_eq!(actions, vec![Action::PopKittyKeyboard(2)]);
    }

    #[test]
    fn test_kitty_keyboard_query() {
        let mut parser = Parser::new();
        // CSI ? u — query
        let actions = parser.advance(b"\x1b[?u");
        assert_eq!(actions, vec![Action::QueryKittyKeyboard]);
    }

    #[test]
    fn test_osc_133_prompt_marks() {
        let mut parser = Parser::new();

        // OSC 133;A — prompt start.
        let actions = parser.advance(b"\x1b]133;A\x1b\\");
        assert_eq!(actions, vec![Action::PromptMark(PromptMark::PromptStart)]);

        // OSC 133;B — prompt end.
        let actions = parser.advance(b"\x1b]133;B\x1b\\");
        assert_eq!(actions, vec![Action::PromptMark(PromptMark::PromptEnd)]);

        // OSC 133;C — command start.
        let actions = parser.advance(b"\x1b]133;C\x1b\\");
        assert_eq!(actions, vec![Action::PromptMark(PromptMark::CommandStart)]);

        // OSC 133;D — command end (no exit code).
        let actions = parser.advance(b"\x1b]133;D\x1b\\");
        assert_eq!(
            actions,
            vec![Action::PromptMark(PromptMark::CommandEnd(None))]
        );
    }

    #[test]
    fn test_esc_at_buffer_boundary_csi() {
        // ESC at end of first buffer, CSI sequence continues in second buffer.
        // This must not print the CSI parameters as text.
        let mut parser = Parser::new();

        let actions1 = parser.advance(b"\x1b");
        assert!(actions1.is_empty());

        let actions2 = parser.advance(b"[38;5;200m");
        assert_eq!(
            actions2,
            vec![Action::SetAttribute(Attribute::Foreground(Color::Indexed(
                200
            )))]
        );
    }

    #[test]
    fn test_esc_at_buffer_boundary_apc() {
        // ESC at end of first buffer, APC '_' follows in second buffer.
        let mut parser = Parser::new();

        let actions1 = parser.advance(b"\x1b");
        assert!(actions1.is_empty());

        // APC with kitty graphics payload, terminated by ESC \.
        let actions2 = parser.advance(b"_Ga=q,i=1;\x1b\\");
        assert_eq!(actions2.len(), 1);
        assert!(matches!(actions2[0], Action::KittyGraphics(_)));
    }

    #[test]
    fn test_esc_at_buffer_boundary_with_preceding_text() {
        // Text followed by ESC at end of buffer, CSI in next buffer.
        let mut parser = Parser::new();

        let actions1 = parser.advance(b"hello\x1b");
        assert_eq!(
            actions1,
            vec![
                Action::Print('h'),
                Action::Print('e'),
                Action::Print('l'),
                Action::Print('l'),
                Action::Print('o'),
            ]
        );

        let actions2 = parser.advance(b"[31m");
        assert_eq!(
            actions2,
            vec![Action::SetAttribute(Attribute::Foreground(Color::Named(1)))]
        );
    }

    /// Stress test: feed every possible byte value to the parser.
    /// This ensures no panics on arbitrary input.
    #[test]
    fn test_all_byte_values_no_panic() {
        let mut parser = Parser::new();
        // Every single byte.
        for b in 0u8..=255 {
            let _ = parser.advance(&[b]);
        }
        // All bytes in sequence.
        let all: Vec<u8> = (0u8..=255).collect();
        let _ = parser.advance(&all);
    }

    /// Stress test: malformed escape sequences should not panic.
    #[test]
    fn test_malformed_sequences_no_panic() {
        let mut parser = Parser::new();

        // Truncated CSI.
        let _ = parser.advance(b"\x1b[");
        let _ = parser.advance(b"\x1b[1");
        let _ = parser.advance(b"\x1b[1;");
        let _ = parser.advance(b"\x1b[;");
        let _ = parser.advance(b"\x1b[;;;;;;m");

        // Extremely large params.
        let _ = parser.advance(b"\x1b[99999999;99999999H");
        let _ = parser.advance(b"\x1b[9999999999999999m");

        // Many params.
        let _ = parser.advance(b"\x1b[1;2;3;4;5;6;7;8;9;10;11;12;13;14;15;16;17;18;19;20m");

        // OSC without terminator.
        let _ = parser.advance(b"\x1b]0;unterminated title");
        // Recover with BEL.
        let _ = parser.advance(b"\x07");

        // DCS without proper content.
        let _ = parser.advance(b"\x1bP\x1b\\");
        let _ = parser.advance(b"\x1bP$q\x1b\\");

        // Nested escapes.
        let _ = parser.advance(b"\x1b\x1b\x1b\x1b[m");

        // APC/PM/SOS strings.
        let _ = parser.advance(b"\x1b_ignored\x1b\\");
        let _ = parser.advance(b"\x1b^ignored\x1b\\");
        let _ = parser.advance(b"\x1bXignored\x1b\\");

        // Null bytes in various positions.
        let _ = parser.advance(b"\x1b[\x00m");
        let _ = parser.advance(b"\x1b]0;\x00title\x07");
    }

    /// Stress test: rapid alternation of partial and complete sequences.
    #[test]
    fn test_interleaved_partial_sequences() {
        let mut parser = Parser::new();

        // Feed byte-by-byte to stress incremental parsing.
        let input = b"\x1b[38;2;255;128;0mHello\x1b[0m \x1b]0;title\x1b\\world\r\n";
        for &byte in input.iter() {
            let _ = parser.advance(&[byte]);
        }

        // Feed in random chunk sizes.
        let mut parser = Parser::new();
        let input = b"\x1b[1m\x1b[31mtext\x1b[0m\x1b[?1049h\x1b[?1049l";
        let _ = parser.advance(&input[..3]);
        let _ = parser.advance(&input[3..8]);
        let _ = parser.advance(&input[8..]);
    }

    /// Stress test: very long OSC payload.
    #[test]
    fn test_long_osc_payload() {
        let mut parser = Parser::new();
        let mut input = Vec::from(&b"\x1b]0;"[..]);
        // 10KB title.
        input.extend(std::iter::repeat(b'A').take(10_000));
        input.extend(b"\x1b\\");
        let actions = parser.advance(&input);
        assert!(actions.iter().any(|a| matches!(a, Action::SetTitle(_))));
    }

    /// Stress test: rapid state machine transitions.
    #[test]
    fn test_rapid_mode_switching() {
        let mut parser = Parser::new();
        // Many mode sets/resets in a row.
        for _ in 0..100 {
            let _ = parser.advance(b"\x1b[?1049h\x1b[?1049l");
            let _ = parser.advance(b"\x1b[?2004h\x1b[?2004l");
            let _ = parser.advance(b"\x1b[>1u\x1b[<1u");
        }
    }

    /// Ensure parser recovers from garbage and processes valid sequences after.
    #[test]
    fn test_recovery_after_garbage() {
        let mut parser = Parser::new();
        // Feed garbage.
        let _ = parser.advance(b"\x1b[\xff\xfe\xfd");
        // Parser should recover and handle valid input.
        let actions = parser.advance(b"\x1b[31m");
        assert_eq!(
            actions,
            vec![Action::SetAttribute(Attribute::Foreground(Color::Named(1)))]
        );
    }
}
