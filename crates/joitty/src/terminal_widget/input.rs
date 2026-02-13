use joitty_terminal::Terminal;

use super::TerminalState;

/// Check if a keybinding matches the given keyval and modifier.
pub(crate) fn keybinding_matches(
    kb: &joitty_config::Keybinding,
    keyval: gtk4::gdk::Key,
    modifier: gtk4::gdk::ModifierType,
) -> bool {
    use gtk4::gdk::Key as K;

    // Parse modifier string.
    let mods_lower = kb.mods.to_lowercase();
    let need_ctrl = mods_lower.contains("ctrl");
    let need_shift = mods_lower.contains("shift");
    let need_alt = mods_lower.contains("alt");

    let has_ctrl = modifier.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
    let has_shift = modifier.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
    let has_alt = modifier.contains(gtk4::gdk::ModifierType::ALT_MASK);

    if need_ctrl != has_ctrl || need_shift != has_shift || need_alt != has_alt {
        return false;
    }

    // Match key name to GDK keyval.
    let expected_key = match kb.key.to_lowercase().as_str() {
        "a" => K::a,
        "b" => K::b,
        "c" => K::c,
        "d" => K::d,
        "e" => K::e,
        "f" => K::f,
        "g" => K::g,
        "h" => K::h,
        "i" => K::i,
        "j" => K::j,
        "k" => K::k,
        "l" => K::l,
        "m" => K::m,
        "n" => K::n,
        "o" => K::o,
        "p" => K::p,
        "q" => K::q,
        "r" => K::r,
        "s" => K::s,
        "t" => K::t,
        "u" => K::u,
        "v" => K::v,
        "w" => K::w,
        "x" => K::x,
        "y" => K::y,
        "z" => K::z,
        "0" => K::_0,
        "1" => K::_1,
        "2" => K::_2,
        "3" => K::_3,
        "4" => K::_4,
        "5" => K::_5,
        "6" => K::_6,
        "7" => K::_7,
        "8" => K::_8,
        "9" => K::_9,
        "return" | "enter" => K::Return,
        "escape" | "esc" => K::Escape,
        "tab" => K::Tab,
        "backspace" => K::BackSpace,
        "space" => K::space,
        "up" => K::Up,
        "down" => K::Down,
        "left" => K::Left,
        "right" => K::Right,
        "home" => K::Home,
        "end" => K::End,
        "page_up" | "pageup" => K::Page_Up,
        "page_down" | "pagedown" => K::Page_Down,
        "insert" => K::Insert,
        "delete" => K::Delete,
        "f1" => K::F1,
        "f2" => K::F2,
        "f3" => K::F3,
        "f4" => K::F4,
        "f5" => K::F5,
        "f6" => K::F6,
        "f7" => K::F7,
        "f8" => K::F8,
        "f9" => K::F9,
        "f10" => K::F10,
        "f11" => K::F11,
        "f12" => K::F12,
        _ => return false,
    };

    // GDK uses uppercase keyvals when shift is pressed for letters.
    if need_shift {
        keyval == expected_key || keyval.to_lower() == expected_key
    } else {
        keyval == expected_key
    }
}

/// Convert a GDK keyval + modifiers to bytes to write to the PTY.
pub(crate) fn key_to_bytes(
    keyval: gtk4::gdk::Key,
    modifier: gtk4::gdk::ModifierType,
    terminal: &Terminal,
) -> Option<Vec<u8>> {
    use gtk4::gdk::Key as K;
    use joitty_terminal::TerminalMode;

    let kitty_flags = terminal.kitty_keyboard_flags();
    if kitty_flags > 0 {
        return kitty_key_to_bytes(keyval, modifier, kitty_flags);
    }

    let ctrl = modifier.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
    let shift = modifier.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
    let alt = modifier.contains(gtk4::gdk::ModifierType::ALT_MASK);
    let app_cursor = terminal.mode().contains(TerminalMode::APP_CURSOR);

    // Compute xterm modifier parameter: 1 + (shift?1:0) + (alt?2:0) + (ctrl?4:0)
    let mods_param =
        1 + if shift { 1 } else { 0 } + if alt { 2 } else { 0 } + if ctrl { 4 } else { 0 };
    let has_mods = mods_param > 1;

    match keyval {
        K::Return | K::KP_Enter => {
            if alt {
                Some(b"\x1b\r".to_vec())
            } else {
                Some(b"\r".to_vec())
            }
        }
        K::BackSpace => Some(b"\x7f".to_vec()),
        K::Tab => {
            if shift {
                Some(b"\x1b[Z".to_vec())
            } else {
                Some(b"\t".to_vec())
            }
        }
        K::Escape => Some(b"\x1b".to_vec()),
        // Arrow keys: with modifiers send CSI 1;mod X, without use app cursor or normal
        K::Up => Some(if has_mods {
            format!("\x1b[1;{}A", mods_param).into_bytes()
        } else if app_cursor {
            b"\x1bOA".to_vec()
        } else {
            b"\x1b[A".to_vec()
        }),
        K::Down => Some(if has_mods {
            format!("\x1b[1;{}B", mods_param).into_bytes()
        } else if app_cursor {
            b"\x1bOB".to_vec()
        } else {
            b"\x1b[B".to_vec()
        }),
        K::Right => Some(if has_mods {
            format!("\x1b[1;{}C", mods_param).into_bytes()
        } else if app_cursor {
            b"\x1bOC".to_vec()
        } else {
            b"\x1b[C".to_vec()
        }),
        K::Left => Some(if has_mods {
            format!("\x1b[1;{}D", mods_param).into_bytes()
        } else if app_cursor {
            b"\x1bOD".to_vec()
        } else {
            b"\x1b[D".to_vec()
        }),
        K::Home => Some(if has_mods {
            format!("\x1b[1;{}H", mods_param).into_bytes()
        } else if app_cursor {
            b"\x1bOH".to_vec()
        } else {
            b"\x1b[H".to_vec()
        }),
        K::End => Some(if has_mods {
            format!("\x1b[1;{}F", mods_param).into_bytes()
        } else if app_cursor {
            b"\x1bOF".to_vec()
        } else {
            b"\x1b[F".to_vec()
        }),
        // Keys using tilde encoding: CSI number;mod ~
        K::Insert => Some(if has_mods {
            format!("\x1b[2;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[2~".to_vec()
        }),
        K::Delete => Some(if has_mods {
            format!("\x1b[3;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[3~".to_vec()
        }),
        K::Page_Up => Some(if has_mods {
            format!("\x1b[5;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[5~".to_vec()
        }),
        K::Page_Down => Some(if has_mods {
            format!("\x1b[6;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[6~".to_vec()
        }),
        // F1-F4: with modifiers CSI 1;mod P/Q/R/S, without ESC O P/Q/R/S
        K::F1 => Some(if has_mods {
            format!("\x1b[1;{}P", mods_param).into_bytes()
        } else {
            b"\x1bOP".to_vec()
        }),
        K::F2 => Some(if has_mods {
            format!("\x1b[1;{}Q", mods_param).into_bytes()
        } else {
            b"\x1bOQ".to_vec()
        }),
        K::F3 => Some(if has_mods {
            format!("\x1b[1;{}R", mods_param).into_bytes()
        } else {
            b"\x1bOR".to_vec()
        }),
        K::F4 => Some(if has_mods {
            format!("\x1b[1;{}S", mods_param).into_bytes()
        } else {
            b"\x1bOS".to_vec()
        }),
        // F5-F12: tilde encoding with modifiers
        K::F5 => Some(if has_mods {
            format!("\x1b[15;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[15~".to_vec()
        }),
        K::F6 => Some(if has_mods {
            format!("\x1b[17;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[17~".to_vec()
        }),
        K::F7 => Some(if has_mods {
            format!("\x1b[18;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[18~".to_vec()
        }),
        K::F8 => Some(if has_mods {
            format!("\x1b[19;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[19~".to_vec()
        }),
        K::F9 => Some(if has_mods {
            format!("\x1b[20;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[20~".to_vec()
        }),
        K::F10 => Some(if has_mods {
            format!("\x1b[21;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[21~".to_vec()
        }),
        K::F11 => Some(if has_mods {
            format!("\x1b[23;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[23~".to_vec()
        }),
        K::F12 => Some(if has_mods {
            format!("\x1b[24;{}~", mods_param).into_bytes()
        } else {
            b"\x1b[24~".to_vec()
        }),
        _ => {
            // Try to get a unicode character.
            if let Some(c) = keyval.to_unicode() {
                if ctrl && c.is_ascii_alphabetic() {
                    // Ctrl+A..Z -> 0x01..0x1A
                    let byte = (c.to_ascii_lowercase() as u8) - b'a' + 1;
                    if alt {
                        Some(vec![0x1b, byte])
                    } else {
                        Some(vec![byte])
                    }
                } else if alt {
                    // Alt+char: send ESC prefix before the character.
                    let mut buf = [0u8; 4];
                    let s = c.encode_utf8(&mut buf);
                    let mut result = vec![0x1b];
                    result.extend_from_slice(s.as_bytes());
                    Some(result)
                } else {
                    let mut buf = [0u8; 4];
                    let s = c.encode_utf8(&mut buf);
                    Some(s.as_bytes().to_vec())
                }
            } else {
                None
            }
        }
    }
}

/// Encode a key using the Kitty keyboard protocol.
fn kitty_key_to_bytes(
    keyval: gtk4::gdk::Key,
    modifier: gtk4::gdk::ModifierType,
    _flags: u16,
) -> Option<Vec<u8>> {
    use gtk4::gdk::Key as K;

    let shift = modifier.contains(gtk4::gdk::ModifierType::SHIFT_MASK);
    let alt = modifier.contains(gtk4::gdk::ModifierType::ALT_MASK);
    let ctrl = modifier.contains(gtk4::gdk::ModifierType::CONTROL_MASK);
    let super_ = modifier.contains(gtk4::gdk::ModifierType::SUPER_MASK);

    let mods = 1
        + if shift { 1 } else { 0 }
        + if alt { 2 } else { 0 }
        + if ctrl { 4 } else { 0 }
        + if super_ { 8 } else { 0 };

    let functional = match keyval {
        K::Escape => Some((27u32, 'u')),
        K::Return | K::KP_Enter => Some((13, 'u')),
        K::Tab => Some((9, 'u')),
        K::BackSpace => Some((127, 'u')),
        K::Insert => Some((2, '~')),
        K::Delete => Some((3, '~')),
        K::Page_Up => Some((5, '~')),
        K::Page_Down => Some((6, '~')),
        K::Up => Some((1, 'A')),
        K::Down => Some((1, 'B')),
        K::Right => Some((1, 'C')),
        K::Left => Some((1, 'D')),
        K::Home => Some((1, 'H')),
        K::End => Some((1, 'F')),
        K::F1 => Some((1, 'P')),
        K::F2 => Some((1, 'Q')),
        K::F3 => Some((13, '~')),
        K::F4 => Some((1, 'S')),
        K::F5 => Some((15, '~')),
        K::F6 => Some((17, '~')),
        K::F7 => Some((18, '~')),
        K::F8 => Some((19, '~')),
        K::F9 => Some((20, '~')),
        K::F10 => Some((21, '~')),
        K::F11 => Some((23, '~')),
        K::F12 => Some((24, '~')),
        _ => None,
    };

    if let Some((number, suffix)) = functional {
        if mods > 1 {
            Some(format!("\x1b[{};{}{}", number, mods, suffix).into_bytes())
        } else {
            match suffix {
                'u' => Some(format!("\x1b[{}u", number).into_bytes()),
                '~' => Some(format!("\x1b[{}~", number).into_bytes()),
                _ => Some(format!("\x1b[1{}", suffix).into_bytes()),
            }
        }
    } else if let Some(c) = keyval.to_unicode() {
        let codepoint = c as u32;
        if mods > 1 {
            Some(format!("\x1b[{};{}u", codepoint, mods).into_bytes())
        } else {
            let mut buf = [0u8; 4];
            let s = c.encode_utf8(&mut buf);
            Some(s.as_bytes().to_vec())
        }
    } else {
        None
    }
}

/// Encode a mouse button press event for the PTY.
pub(crate) fn encode_mouse_event(
    state: &TerminalState,
    button: u32,
    _release: bool,
    col: u16,
    row: u16,
) -> Option<Vec<u8>> {
    let mode = state.terminal.mode();
    if !mode.contains(joitty_terminal::TerminalMode::MOUSE_REPORT_CLICK)
        && !mode.contains(joitty_terminal::TerminalMode::MOUSE_DRAG)
        && !mode.contains(joitty_terminal::TerminalMode::MOUSE_MOTION)
    {
        return None;
    }

    let button_code: u8 = match button {
        1 => 0,
        2 => 1,
        3 => 2,
        _ => return None,
    };

    if mode.contains(joitty_terminal::TerminalMode::SGR_MOUSE) {
        Some(format!("\x1b[<{};{};{}M", button_code, col + 1, row + 1).into_bytes())
    } else {
        Some(vec![
            b'\x1b',
            b'[',
            b'M',
            button_code + 32,
            (col as u8).saturating_add(1).saturating_add(32),
            (row as u8).saturating_add(1).saturating_add(32),
        ])
    }
}

/// Encode a mouse button release event for the PTY.
pub(crate) fn encode_mouse_release(
    state: &TerminalState,
    button: u32,
    col: u16,
    row: u16,
) -> Option<Vec<u8>> {
    let mode = state.terminal.mode();
    if !mode.contains(joitty_terminal::TerminalMode::MOUSE_REPORT_CLICK)
        && !mode.contains(joitty_terminal::TerminalMode::MOUSE_DRAG)
        && !mode.contains(joitty_terminal::TerminalMode::MOUSE_MOTION)
    {
        return None;
    }

    let button_code: u8 = match button {
        1 => 0,
        2 => 1,
        3 => 2,
        _ => return None,
    };

    if mode.contains(joitty_terminal::TerminalMode::SGR_MOUSE) {
        Some(format!("\x1b[<{};{};{}m", button_code, col + 1, row + 1).into_bytes())
    } else {
        Some(vec![
            b'\x1b',
            b'[',
            b'M',
            3 + 32,
            (col as u8).saturating_add(1).saturating_add(32),
            (row as u8).saturating_add(1).saturating_add(32),
        ])
    }
}

/// Encode a mouse motion event for the PTY.
pub(crate) fn encode_mouse_motion(state: &TerminalState, col: u16, row: u16) -> Option<Vec<u8>> {
    let mode = state.terminal.mode();
    if !mode.contains(joitty_terminal::TerminalMode::MOUSE_MOTION)
        && !mode.contains(joitty_terminal::TerminalMode::MOUSE_DRAG)
    {
        return None;
    }

    if mode.contains(joitty_terminal::TerminalMode::SGR_MOUSE) {
        Some(format!("\x1b[<35;{};{}M", col + 1, row + 1).into_bytes())
    } else {
        Some(vec![
            b'\x1b',
            b'[',
            b'M',
            32 + 32,
            (col as u8).saturating_add(1).saturating_add(32),
            (row as u8).saturating_add(1).saturating_add(32),
        ])
    }
}

/// Encode a mouse drag (button held + motion) event for the PTY.
pub(crate) fn encode_mouse_drag(
    state: &TerminalState,
    button: u32,
    col: u16,
    row: u16,
) -> Option<Vec<u8>> {
    let mode = state.terminal.mode();
    if !mode.contains(joitty_terminal::TerminalMode::MOUSE_DRAG)
        && !mode.contains(joitty_terminal::TerminalMode::MOUSE_MOTION)
    {
        return None;
    }

    let button_code: u8 = match button {
        1 => 0,
        2 => 1,
        3 => 2,
        _ => return None,
    };
    let code = button_code + 32; // motion flag

    if mode.contains(joitty_terminal::TerminalMode::SGR_MOUSE) {
        Some(format!("\x1b[<{};{};{}M", code, col + 1, row + 1).into_bytes())
    } else {
        Some(vec![
            b'\x1b',
            b'[',
            b'M',
            code + 32,
            (col as u8).saturating_add(1).saturating_add(32),
            (row as u8).saturating_add(1).saturating_add(32),
        ])
    }
}
