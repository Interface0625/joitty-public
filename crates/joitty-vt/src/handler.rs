use crate::action::{
    Action, Attribute, CharsetIndex, ClearMode, Color, LineClearMode, PromptMark,
    TabulationClearMode,
};

/// Collects actions produced by the vte parser.
pub(crate) struct ActionHandler {
    pub actions: Vec<Action>,
    /// DCS accumulator: (intermediates, action byte, payload bytes).
    dcs_intermediates: Vec<u8>,
    dcs_action: char,
    dcs_buf: Vec<u8>,
    dcs_active: bool,
}

impl ActionHandler {
    pub fn new() -> Self {
        Self {
            actions: Vec::with_capacity(64),
            dcs_intermediates: Vec::new(),
            dcs_action: '\0',
            dcs_buf: Vec::new(),
            dcs_active: false,
        }
    }

    fn push(&mut self, action: Action) {
        self.actions.push(action);
    }
}

impl vte::Perform for ActionHandler {
    fn print(&mut self, c: char) {
        self.push(Action::Print(c));
    }

    fn execute(&mut self, byte: u8) {
        let action = match byte {
            0x07 => Action::Bell,
            0x08 => Action::Backspace,
            0x09 => Action::HorizontalTab,
            0x0A..=0x0C => Action::Linefeed,
            0x0D => Action::CarriageReturn,
            0x0E => Action::ShiftOut,
            0x0F => Action::ShiftIn,
            _ => return,
        };
        self.push(action);
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], _ignore: bool, byte: u8) {
        match (byte, intermediates) {
            // RIS - Full reset.
            (b'c', []) => self.push(Action::Reset),
            // IND - Index (move down, scroll if needed).
            (b'D', []) => self.push(Action::Index),
            // NEL - New line.
            (b'E', []) => self.push(Action::Newline),
            // HTS - Horizontal tab set.
            (b'H', []) => self.push(Action::TabSet),
            // RI - Reverse index (move up, scroll if needed).
            (b'M', []) => self.push(Action::ReverseIndex),
            // DECSC - Save cursor.
            (b'7', []) => self.push(Action::SaveCursorPosition),
            // DECRC - Restore cursor.
            (b'8', []) => self.push(Action::RestoreCursorPosition),
            // Designate character sets.
            (charset, [b'(']) => {
                self.push(Action::DesignateCharset(CharsetIndex::G0, charset as char));
            }
            (charset, [b')']) => {
                self.push(Action::DesignateCharset(CharsetIndex::G1, charset as char));
            }
            (charset, [b'*']) => {
                self.push(Action::DesignateCharset(CharsetIndex::G2, charset as char));
            }
            (charset, [b'+']) => {
                self.push(Action::DesignateCharset(CharsetIndex::G3, charset as char));
            }
            // DECKPAM - Application keypad mode.
            (b'=', []) => self.push(Action::ApplicationKeypadMode),
            // DECKPNM - Normal keypad mode.
            (b'>', []) => self.push(Action::NormalKeypadMode),
            _ => {
                tracing::trace!(byte, ?intermediates, "unhandled ESC sequence");
            }
        }
    }

    fn csi_dispatch(
        &mut self,
        params: &vte::Params,
        intermediates: &[u8],
        _ignore: bool,
        action: char,
    ) {
        let is_private = intermediates.contains(&b'?');
        let has_dollar = intermediates.contains(&b'$');
        let has_gt = intermediates.contains(&b'>');
        let has_lt = intermediates.contains(&b'<');
        let mut p_buf = [0u16; 16];
        let mut p_len = 0usize;
        for sub in params.iter() {
            if p_len >= 16 {
                break;
            }
            p_buf[p_len] = sub.first().copied().unwrap_or(0);
            p_len += 1;
        }
        let p = &p_buf[..p_len];

        match (action, is_private) {
            // CUU - Cursor Up.
            ('A', false) => self.push(Action::CursorUp(p.first().copied().unwrap_or(1).max(1))),
            // CUD - Cursor Down.
            ('B', false) => self.push(Action::CursorDown(p.first().copied().unwrap_or(1).max(1))),
            // CUF - Cursor Forward.
            ('C', false) => self.push(Action::CursorForward(
                p.first().copied().unwrap_or(1).max(1),
            )),
            // CUB - Cursor Backward.
            ('D', false) => self.push(Action::CursorBackward(
                p.first().copied().unwrap_or(1).max(1),
            )),
            // CNL - Cursor Next Line.
            ('E', false) => self.push(Action::CursorNextLine(
                p.first().copied().unwrap_or(1).max(1),
            )),
            // CPL - Cursor Previous Line.
            ('F', false) => self.push(Action::CursorPreviousLine(
                p.first().copied().unwrap_or(1).max(1),
            )),
            // CUP / HVP - Cursor Position.
            ('H' | 'f', false) => {
                let row = p.first().copied().unwrap_or(1).saturating_sub(1);
                let col = p.get(1).copied().unwrap_or(1).saturating_sub(1);
                self.push(Action::CursorPosition { row, col });
            }
            // CHA - Cursor Character Absolute.
            ('G', false) => {
                let col = p.first().copied().unwrap_or(1).saturating_sub(1);
                self.push(Action::CursorCharAbsolute(col));
            }
            // VPA - Cursor Line Absolute.
            ('d', false) => {
                let row = p.first().copied().unwrap_or(1).saturating_sub(1);
                self.push(Action::CursorLineAbsolute(row));
            }
            // ED - Erase in Display.
            ('J', false) => {
                let mode = match p.first().copied().unwrap_or(0) {
                    0 => ClearMode::Below,
                    1 => ClearMode::Above,
                    2 => ClearMode::All,
                    3 => ClearMode::Saved,
                    _ => return,
                };
                self.push(Action::EraseInDisplay(mode));
            }
            // EL - Erase in Line.
            ('K', false) => {
                let mode = match p.first().copied().unwrap_or(0) {
                    0 => LineClearMode::Right,
                    1 => LineClearMode::Left,
                    2 => LineClearMode::All,
                    _ => return,
                };
                self.push(Action::EraseInLine(mode));
            }
            // ICH - Insert Blank Characters.
            ('@', false) => self.push(Action::InsertBlank(p.first().copied().unwrap_or(1).max(1))),
            // DCH - Delete Characters.
            ('P', false) => self.push(Action::DeleteChars(p.first().copied().unwrap_or(1).max(1))),
            // IL - Insert Lines.
            ('L', false) => self.push(Action::InsertBlankLines(
                p.first().copied().unwrap_or(1).max(1),
            )),
            // DL - Delete Lines.
            ('M', false) => self.push(Action::DeleteLines(p.first().copied().unwrap_or(1).max(1))),
            // ECH - Erase Characters.
            ('X', false) => self.push(Action::EraseChars(p.first().copied().unwrap_or(1).max(1))),
            // SU - Scroll Up.
            ('S', false) => self.push(Action::ScrollUp(p.first().copied().unwrap_or(1).max(1))),
            // SD - Scroll Down.
            ('T', false) => self.push(Action::ScrollDown(p.first().copied().unwrap_or(1).max(1))),
            // DECSTBM - Set Scrolling Region.
            ('r', false) => {
                let top = p.first().copied().unwrap_or(1).saturating_sub(1);
                let bottom = p.get(1).copied().unwrap_or(0).saturating_sub(1);
                self.push(Action::SetScrollingRegion { top, bottom });
            }
            // SGR - Select Graphic Rendition.
            ('m', false) => {
                self.parse_sgr(params);
            }
            // SM - Set Mode.
            ('h', false) => {
                for &mode in p {
                    self.push(Action::SetMode(mode));
                }
            }
            // RM - Reset Mode.
            ('l', false) => {
                for &mode in p {
                    self.push(Action::ResetMode(mode));
                }
            }
            // DECSET - Set Private Mode.
            ('h', true) => {
                for &mode in p {
                    self.push(Action::SetPrivateMode(mode));
                }
            }
            // DECRST - Reset Private Mode.
            ('l', true) => {
                for &mode in p {
                    self.push(Action::ResetPrivateMode(mode));
                }
            }
            // DSR - Device Status Report.
            ('n', false) => {
                if p.first() == Some(&6) {
                    self.push(Action::ReportCursorPosition);
                }
            }
            // DA - Device Attributes.
            ('c', false) => self.push(Action::DeviceAttributes),
            // DECSC / DECRC via CSI.
            ('s', false) => self.push(Action::SaveCursorPosition),
            // Kitty keyboard protocol: CSI > flags u (push), CSI < n u (pop), CSI ? u (query).
            ('u', _) if has_gt => {
                let flags = p.first().copied().unwrap_or(0);
                self.push(Action::PushKittyKeyboard(flags));
            }
            ('u', _) if has_lt => {
                let n = p.first().copied().unwrap_or(1).max(1);
                self.push(Action::PopKittyKeyboard(n));
            }
            ('u', true) if !has_gt && !has_lt => {
                self.push(Action::QueryKittyKeyboard);
            }
            // CSI u - Restore cursor position.
            ('u', false) => self.push(Action::RestoreCursorPosition),
            // REP - Repeat last character.
            ('b', false) => self.push(Action::RepeatLastChar(
                p.first().copied().unwrap_or(1).max(1),
            )),
            // DA2 - Secondary Device Attributes.
            ('c', true) => self.push(Action::SecondaryDeviceAttributes),
            // DECSCUSR - Set Cursor Style (CSI Ps SP q).
            ('q', false) if intermediates.contains(&b' ') => {
                let style = p.first().copied().unwrap_or(0);
                self.push(Action::SetCursorStyle(style));
            }
            // XTVERSION - Report Terminal Version (CSI > q).
            ('q', false) if has_gt => self.push(Action::ReportTerminalVersion),
            // TBC - Tabulation Clear.
            ('g', false) => {
                let mode = match p.first().copied().unwrap_or(0) {
                    0 => TabulationClearMode::Current,
                    3 => TabulationClearMode::All,
                    _ => return,
                };
                self.push(Action::TabClear(mode));
            }
            // CBT - Cursor Backward Tab.
            ('Z', false) => self.push(Action::CursorBackwardTab(
                p.first().copied().unwrap_or(1).max(1),
            )),
            // DECRQM - Request Mode.
            ('p', _) if has_dollar => {
                let mode = p.first().copied().unwrap_or(0);
                if is_private {
                    self.push(Action::RequestPrivateMode(mode));
                } else {
                    self.push(Action::RequestMode(mode));
                }
            }
            _ => {
                tracing::trace!(
                    action = %action,
                    ?params,
                    ?intermediates,
                    is_private,
                    "unhandled CSI sequence"
                );
            }
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        if params.is_empty() {
            return;
        }

        let command = params[0];
        match command {
            // Set title (OSC 0, 1, 2).
            b"0" | b"1" | b"2" => {
                if let Some(title) = params.get(1) {
                    if let Ok(title) = std::str::from_utf8(title) {
                        self.push(Action::SetTitle(title.to_owned()));
                    }
                }
            }
            // Set working directory (OSC 7).
            b"7" => {
                if let Some(uri) = params.get(1) {
                    if let Ok(uri) = std::str::from_utf8(uri) {
                        self.push(Action::SetWorkingDirectory(uri.to_owned()));
                    }
                }
            }
            // Set foreground color (OSC 10).
            b"10" => {
                if let Some(color) = params.get(1) {
                    if let Ok(color) = std::str::from_utf8(color) {
                        self.push(Action::SetForegroundColor(color.to_owned()));
                    }
                }
            }
            // Set background color (OSC 11).
            b"11" => {
                if let Some(color) = params.get(1) {
                    if let Ok(color) = std::str::from_utf8(color) {
                        self.push(Action::SetBackgroundColor(color.to_owned()));
                    }
                }
            }
            // Set indexed color (OSC 4).
            b"4" => {
                // OSC 4 ; index ; color ST
                if let (Some(idx_bytes), Some(color_bytes)) = (params.get(1), params.get(2)) {
                    if let (Ok(idx_str), Ok(color)) = (
                        std::str::from_utf8(idx_bytes),
                        std::str::from_utf8(color_bytes),
                    ) {
                        if let Ok(index) = idx_str.parse::<u8>() {
                            self.push(Action::SetColorIndex {
                                index,
                                color: color.to_owned(),
                            });
                        }
                    }
                }
            }
            // Set cursor color (OSC 12).
            b"12" => {
                if let Some(color) = params.get(1) {
                    if let Ok(color) = std::str::from_utf8(color) {
                        self.push(Action::SetCursorColor(color.to_owned()));
                    }
                }
            }
            // Clipboard (OSC 52).
            b"52" => {
                if let Some(data) = params.get(1) {
                    if let Ok(data) = std::str::from_utf8(data) {
                        self.push(Action::Clipboard(data.to_owned()));
                    }
                }
            }
            // Hyperlink (OSC 8): ESC ] 8 ; params ; uri ST
            // params[1] = params (key=value pairs, ignored for now)
            // params[2] = URI (empty = close hyperlink)
            b"8" => {
                let uri = params.get(2).and_then(|u| std::str::from_utf8(u).ok());
                match uri {
                    Some(u) if !u.is_empty() => {
                        self.push(Action::SetHyperlink(Some(u.to_owned())));
                    }
                    _ => {
                        self.push(Action::SetHyperlink(None));
                    }
                }
            }
            // Reset indexed color (OSC 104).
            b"104" => {
                // OSC 104 ; index ST — reset specific index.
                // OSC 104 ST — reset all.
                if let Some(idx_bytes) = params.get(1) {
                    if let Ok(idx_str) = std::str::from_utf8(idx_bytes) {
                        if let Ok(index) = idx_str.parse::<u8>() {
                            self.push(Action::ResetColorIndex(Some(index)));
                        }
                    }
                } else {
                    self.push(Action::ResetColorIndex(None));
                }
            }
            // Reset foreground color (OSC 110).
            b"110" => self.push(Action::ResetForegroundColor),
            // Reset background color (OSC 111).
            b"111" => self.push(Action::ResetBackgroundColor),
            // Reset cursor color (OSC 112).
            b"112" => self.push(Action::ResetCursorColor),
            // Shell integration: OSC 133 prompt/command markers.
            b"133" => {
                if let Some(mark) = params.get(1).and_then(|m| std::str::from_utf8(m).ok()) {
                    match mark {
                        "A" => self.push(Action::PromptMark(PromptMark::PromptStart)),
                        "B" => self.push(Action::PromptMark(PromptMark::PromptEnd)),
                        "C" => self.push(Action::PromptMark(PromptMark::CommandStart)),
                        d if d.starts_with("D") => {
                            // D may have an optional exit code: "D;0" or just "D"
                            let exit_code = params
                                .get(2)
                                .and_then(|c| std::str::from_utf8(c).ok())
                                .and_then(|s| s.parse::<i32>().ok());
                            self.push(Action::PromptMark(PromptMark::CommandEnd(exit_code)));
                        }
                        _ => {}
                    }
                }
            }
            _ => {
                tracing::trace!(?command, "unhandled OSC sequence");
            }
        }
    }

    fn hook(&mut self, _params: &vte::Params, intermediates: &[u8], _ignore: bool, action: char) {
        self.dcs_intermediates = intermediates.to_vec();
        self.dcs_action = action;
        self.dcs_buf.clear();
        self.dcs_active = true;
    }

    fn unhook(&mut self) {
        if !self.dcs_active {
            return;
        }
        self.dcs_active = false;

        // DECRQSS: DCS $ q <selector> ST
        // intermediates = [b'$'], action = 'q'
        if self.dcs_intermediates.contains(&b'$') && self.dcs_action == 'q' {
            if let Ok(selector) = std::str::from_utf8(&self.dcs_buf) {
                self.push(Action::DecrqssQuery(selector.to_owned()));
            }
        }

        // XTGETTCAP: DCS + q <hex-encoded-names> ST
        // intermediates = [b'+'], action = 'q'
        if self.dcs_intermediates.contains(&b'+') && self.dcs_action == 'q' {
            if let Ok(payload) = std::str::from_utf8(&self.dcs_buf) {
                // Collect names first to avoid borrowing self immutably and mutably at the same time.
                let names: Vec<String> = payload.split(';').map(|s| s.to_owned()).collect();
                for hex_name in names {
                    self.push(Action::XtgettcapQuery(hex_name));
                }
            }
        }
    }

    fn put(&mut self, byte: u8) {
        if self.dcs_active && self.dcs_buf.len() < 4096 {
            self.dcs_buf.push(byte);
        }
    }
}

impl ActionHandler {
    /// Parse SGR (Select Graphic Rendition) parameters.
    ///
    /// Works with raw `vte::Params` to support colon-separated subparameters
    /// (e.g., `4:3` for curly underline, `58:2::R:G:B` for underline color).
    fn parse_sgr(&mut self, params: &vte::Params) {
        use crate::action::UnderlineStyle;

        let raw: Vec<Vec<u16>> = params.iter().map(|sub| sub.to_vec()).collect();
        if raw.is_empty() {
            self.push(Action::SetAttribute(Attribute::Reset));
            return;
        }

        let mut i = 0;
        while i < raw.len() {
            let first = raw[i][0];
            let attr = match first {
                0 => Attribute::Reset,
                1 => Attribute::Bold,
                2 => Attribute::Dim,
                3 => Attribute::Italic,
                4 => {
                    // SGR 4 with optional subparameter: 4:0=none, 4:1=single,
                    // 4:2=double, 4:3=curly, 4:4=dotted, 4:5=dashed.
                    let sub = raw[i].get(1).copied().unwrap_or(1);
                    match sub {
                        0 => Attribute::NoUnderline,
                        1 => Attribute::Underline(UnderlineStyle::Single),
                        2 => Attribute::Underline(UnderlineStyle::Double),
                        3 => Attribute::Underline(UnderlineStyle::Curly),
                        4 => Attribute::Underline(UnderlineStyle::Dotted),
                        5 => Attribute::Underline(UnderlineStyle::Dashed),
                        _ => Attribute::Underline(UnderlineStyle::Single),
                    }
                }
                5 => Attribute::BlinkSlow,
                6 => Attribute::BlinkFast,
                7 => Attribute::Inverse,
                8 => Attribute::Hidden,
                9 => Attribute::Strikethrough,
                21 => Attribute::NoBold,
                22 => Attribute::NormalIntensity,
                23 => Attribute::NoItalic,
                24 => Attribute::NoUnderline,
                25 => Attribute::NoBlink,
                27 => Attribute::NoInverse,
                28 => Attribute::NoHidden,
                29 => Attribute::NoStrikethrough,
                // Foreground colors 30-37.
                n @ 30..=37 => Attribute::Foreground(Color::Named((n - 30) as u8)),
                // 256/RGB foreground: supports both semicolon and colon forms.
                38 => {
                    if let Some(color) = self.parse_extended_color_raw(&raw, &mut i) {
                        Attribute::Foreground(color)
                    } else {
                        i += 1;
                        continue;
                    }
                }
                39 => Attribute::DefaultForeground,
                // Background colors 40-47.
                n @ 40..=47 => Attribute::Background(Color::Named((n - 40) as u8)),
                // 256/RGB background.
                48 => {
                    if let Some(color) = self.parse_extended_color_raw(&raw, &mut i) {
                        Attribute::Background(color)
                    } else {
                        i += 1;
                        continue;
                    }
                }
                49 => Attribute::DefaultBackground,
                // Underline color (SGR 58).
                58 => {
                    if let Some(color) = self.parse_extended_color_raw(&raw, &mut i) {
                        Attribute::UnderlineColor(color)
                    } else {
                        i += 1;
                        continue;
                    }
                }
                // Reset underline color (SGR 59).
                59 => Attribute::DefaultUnderlineColor,
                // Bright foreground 90-97.
                n @ 90..=97 => Attribute::Foreground(Color::BrightNamed((n - 90) as u8)),
                // Bright background 100-107.
                n @ 100..=107 => Attribute::Background(Color::BrightNamed((n - 100) as u8)),
                _ => {
                    i += 1;
                    continue;
                }
            };
            self.push(Action::SetAttribute(attr));
            i += 1;
        }
    }

    /// Parse extended color from raw parameter lists.
    ///
    /// Handles both colon-separated (e.g., `38:2::R:G:B`) and
    /// semicolon-separated (e.g., `38;2;R;G;B`) forms.
    fn parse_extended_color_raw(&self, raw: &[Vec<u16>], i: &mut usize) -> Option<Color> {
        // Check for colon-separated subparameters first: 38:2:cs:R:G:B or 38:5:N.
        if raw[*i].len() > 1 {
            let kind = raw[*i].get(1).copied()?;
            match kind {
                5 => {
                    let idx = raw[*i].get(2).copied()? as u8;
                    return Some(Color::Indexed(idx));
                }
                2 => {
                    // Colon form: 38:2:cs:R:G:B (cs = color space, often empty/0).
                    // Some terminals send 38:2:R:G:B (no color space), others 38:2::R:G:B.
                    let sub = &raw[*i];
                    if sub.len() >= 6 {
                        // 38:2:cs:R:G:B
                        return Some(Color::Rgb(sub[3] as u8, sub[4] as u8, sub[5] as u8));
                    } else if sub.len() >= 5 {
                        // 38:2:R:G:B (no color space)
                        return Some(Color::Rgb(sub[2] as u8, sub[3] as u8, sub[4] as u8));
                    }
                    return None;
                }
                _ => return None,
            }
        }

        // Semicolon-separated form: 38;5;N or 38;2;R;G;B.
        let kind_idx = *i + 1;
        let kind = raw.get(kind_idx)?.first().copied()?;
        match kind {
            5 => {
                let idx = raw.get(*i + 2)?.first().copied()? as u8;
                *i += 2;
                Some(Color::Indexed(idx))
            }
            2 => {
                let r = raw.get(*i + 2)?.first().copied()? as u8;
                let g = raw.get(*i + 3)?.first().copied()? as u8;
                let b = raw.get(*i + 4)?.first().copied()? as u8;
                *i += 4;
                Some(Color::Rgb(r, g, b))
            }
            _ => None,
        }
    }
}
