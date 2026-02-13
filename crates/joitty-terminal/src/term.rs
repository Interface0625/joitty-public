use std::collections::HashMap;
use std::sync::Arc;

use joitty_vt::action::{CharsetIndex, PromptMark};
use joitty_vt::{Action, KittyGraphicsCommand};

use crate::cell::{Cell, CellFlags};
use crate::color::Color;
use crate::cursor::{Cursor, SavedCursor};
use crate::grid::Grid;
use crate::kitty_graphics::{ImagePlacement, StoredImage};
use crate::mode::TerminalMode;

/// Events produced by the terminal that the host application should handle.
#[derive(Debug, Clone, PartialEq)]
pub enum TerminalEvent {
    /// Terminal title changed.
    SetTitle(String),
    /// Clipboard operation requested.
    Clipboard(String),
    /// Working directory changed.
    SetWorkingDirectory(String),
    /// Terminal wants to report cursor position (write response to PTY).
    CursorPositionReport { row: u16, col: u16 },
    /// Terminal wants to report primary device attributes (write response to PTY).
    DeviceAttributesReport,
    /// Terminal wants to report secondary device attributes (DA2).
    SecondaryDeviceAttributesReport,
    /// Terminal wants to report its version (XTVERSION).
    TerminalVersionReport,
    /// Terminal wants to report a mode value (DECRPM response).
    ModeReport {
        mode: u16,
        private: bool,
        value: u16,
    },
    /// Bell.
    Bell,
    /// Kitty keyboard protocol query response (write flags to PTY).
    KittyKeyboardReport(u16),
    /// Kitty graphics protocol response (write to PTY).
    KittyGraphicsResponse(String),
    /// DECRQSS response (DCS Ps $ r <data> ST).
    /// `valid` indicates if the setting is recognized (Ps=1) or not (Ps=0).
    DecrqssResponse { valid: bool, response: String },
    /// XTGETTCAP response (DCS 1 + r <hex_name>=<hex_value> ST or DCS 0 + r ST).
    XtgettcapResponse {
        hex_name: String,
        hex_value: Option<String>,
    },
}

/// The terminal state machine.
pub struct Terminal {
    pub(crate) grid: Grid,
    alt_grid: Grid,
    pub(crate) cursor: Cursor,
    saved_cursor: SavedCursor,
    mode: TerminalMode,
    /// Tab stops (column indices).
    tab_stops: Vec<bool>,
    /// Events to deliver to the host.
    pub(crate) events: Vec<TerminalEvent>,
    /// Terminal dimensions.
    cols: u16,
    rows: u16,
    /// Last printed character (for REP sequence).
    last_printed: char,
    /// Display offset for scrollback viewing (0 = showing live terminal).
    display_offset: usize,
    /// Dynamic default foreground color (set via OSC 10).
    default_foreground: Option<Color>,
    /// Dynamic default background color (set via OSC 11).
    default_background: Option<Color>,
    /// Dynamic cursor color (set via OSC 12).
    cursor_color: Option<Color>,
    /// Dynamic indexed color overrides (set via OSC 4).
    indexed_colors: HashMap<u8, Color>,
    /// Character set designations (G0-G3). 'B' = ASCII, '0' = DEC Special Graphics.
    charsets: [char; 4],
    /// Active character set index (G0 or G1, switched by SI/SO).
    active_charset: CharsetIndex,
    /// Current hyperlink URI (OSC 8). Applied to new cells while active.
    current_hyperlink: Option<Arc<str>>,
    /// Kitty keyboard protocol flags stack.
    kitty_keyboard_stack: Vec<u16>,
    /// Prompt positions: absolute row indices where OSC 133;A was received.
    prompt_marks: Vec<usize>,
    /// Command output start positions: absolute row indices where OSC 133;C was received.
    command_marks: Vec<usize>,
    /// Whether the shell is currently at a prompt (between OSC 133;A/B and OSC 133;C).
    at_prompt: bool,
    /// Kitty graphics: stored images keyed by image ID.
    pub(crate) images: HashMap<u32, StoredImage>,
    /// Kitty graphics: image placements on the grid.
    pub(crate) placements: Vec<ImagePlacement>,
    /// Next auto-assigned image ID.
    pub(crate) next_image_id: u32,
    /// Buffer for multi-chunk image transmissions (keyed by image ID).
    /// Stores (first_chunk_metadata, accumulated_payload).
    pub(crate) image_chunks: HashMap<u32, (KittyGraphicsCommand, Vec<u8>)>,
    /// The auto-assigned image ID for the current multi-chunk stream (when client
    /// sends chunks with `i=0, m=1`). Reset to 0 when a stream finishes.
    pub(crate) current_stream_id: u32,
    /// Cell pixel dimensions (for computing image placement cell spans).
    cell_pixel_width: f64,
    pub(crate) cell_pixel_height: f64,
    /// Content generation counter, incremented on any state change.
    content_generation: u64,
    /// Total bytes used by stored images (RGBA pixel data).
    pub(crate) image_storage_bytes: usize,
    /// Maximum bytes for image storage (0 = unlimited).
    pub(crate) image_storage_limit: usize,
    /// Order of image IDs by insertion time (for LRU eviction).
    pub(crate) image_insertion_order: std::collections::VecDeque<u32>,
}

impl Terminal {
    pub fn new(cols: u16, rows: u16, scrollback: usize) -> Self {
        let mut tab_stops = vec![false; cols as usize];
        // Default tab stops every 8 columns.
        for i in (0..cols as usize).step_by(8) {
            tab_stops[i] = true;
        }

        Self {
            grid: Grid::new(cols, rows, scrollback),
            alt_grid: Grid::new(cols, rows, 0),
            cursor: Cursor::default(),
            saved_cursor: SavedCursor::default(),
            mode: TerminalMode::default(),
            tab_stops,
            events: Vec::new(),
            cols,
            rows,
            last_printed: ' ',
            display_offset: 0,
            default_foreground: None,
            default_background: None,
            cursor_color: None,
            indexed_colors: HashMap::new(),
            charsets: ['B'; 4],
            active_charset: CharsetIndex::G0,
            current_hyperlink: None,
            kitty_keyboard_stack: Vec::new(),
            prompt_marks: Vec::new(),
            command_marks: Vec::new(),
            at_prompt: false,
            images: HashMap::new(),
            placements: Vec::new(),
            next_image_id: 1,
            image_chunks: HashMap::new(),
            current_stream_id: 0,
            cell_pixel_width: 8.0,
            cell_pixel_height: 16.0,
            content_generation: 0,
            image_storage_bytes: 0,
            image_storage_limit: 320 * 1024 * 1024, // 320 MB default
            image_insertion_order: std::collections::VecDeque::new(),
        }
    }

    // -- Accessors --

    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    pub fn cursor(&self) -> &Cursor {
        &self.cursor
    }

    pub fn mode(&self) -> TerminalMode {
        self.mode
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    pub fn rows(&self) -> u16 {
        self.rows
    }

    /// Dynamic default foreground color (set via OSC 10), if any.
    pub fn default_foreground(&self) -> Option<Color> {
        self.default_foreground
    }

    /// Dynamic default background color (set via OSC 11), if any.
    pub fn default_background(&self) -> Option<Color> {
        self.default_background
    }

    /// Dynamic cursor color (set via OSC 12), if any.
    pub fn cursor_color(&self) -> Option<Color> {
        self.cursor_color
    }

    /// Dynamic indexed color overrides (set via OSC 4).
    pub fn indexed_colors(&self) -> &HashMap<u8, Color> {
        &self.indexed_colors
    }

    /// Set dynamic default foreground color (for config reload).
    pub fn set_default_foreground(&mut self, color: Color) {
        self.default_foreground = Some(color);
    }

    /// Set dynamic default background color (for config reload).
    pub fn set_default_background(&mut self, color: Color) {
        self.default_background = Some(color);
    }

    /// Set dynamic cursor color (for config reload / OSC 12).
    pub fn set_cursor_color(&mut self, color: Color) {
        self.cursor_color = Some(color);
    }

    /// Set a dynamic indexed color override (OSC 4).
    fn set_indexed_color(&mut self, index: u8, color: Color) {
        self.indexed_colors.insert(index, color);
    }

    /// Set cell pixel dimensions (used for Kitty graphics placement).
    pub fn set_cell_pixel_size(&mut self, width: f64, height: f64) {
        self.cell_pixel_width = width;
        self.cell_pixel_height = height;
    }

    /// Set the maximum memory for Kitty graphics image storage (0 = unlimited).
    pub fn set_image_storage_limit(&mut self, limit: usize) {
        self.image_storage_limit = limit;
    }

    /// Set the scrollback memory limit in bytes (0 = no byte limit).
    pub fn set_scrollback_limit_bytes(&mut self, bytes: usize) {
        self.grid.set_max_scrollback_bytes(bytes);
    }

    /// Content generation counter. Incremented on every state change.
    /// The renderer can compare this to skip frames when content hasn't changed.
    pub fn content_generation(&self) -> u64 {
        self.content_generation
    }

    /// Check which visible rows are dirty (modified since last clear).
    /// Returns a bitmask-style Vec<bool> indexed by visible row.
    pub fn dirty_rows(&self) -> Vec<bool> {
        let mut result = Vec::with_capacity(self.rows as usize);
        for row_idx in 0..self.rows {
            let dirty = self.display_row(row_idx).map(|r| r.dirty).unwrap_or(false);
            result.push(dirty);
        }
        result
    }

    /// Clear dirty flags on all visible rows (called after rendering).
    pub fn clear_dirty(&mut self) {
        if self.display_offset == 0 {
            for row_idx in 0..self.rows {
                if let Some(row) = self.grid.visible_row_mut(row_idx) {
                    row.dirty = false;
                }
            }
        }
        // When viewing scrollback, we don't clear dirty flags since
        // scrollback rows are shared and we don't want to lose tracking.
    }

    /// Prompt mark positions (absolute row indices).
    pub fn prompt_marks(&self) -> &[usize] {
        &self.prompt_marks
    }

    /// Whether the shell is at a prompt (between OSC 133 A/B and C).
    pub fn at_prompt(&self) -> bool {
        self.at_prompt
    }

    /// Access stored images (for rendering).
    pub fn images(&self) -> &HashMap<u32, StoredImage> {
        &self.images
    }

    /// Access image placements (for rendering).
    pub fn placements(&self) -> &[ImagePlacement] {
        &self.placements
    }

    /// Navigate to the previous prompt (scroll up to find it).
    /// Returns true if a prompt was found and scrolled to.
    pub fn scroll_to_prev_prompt(&mut self) -> bool {
        if self.prompt_marks.is_empty() {
            return false;
        }
        // Current visible top as absolute row.
        let scrollback = self.grid.scrollback_len();
        let visible_start = if self.display_offset == 0 {
            scrollback
        } else {
            scrollback - self.display_offset
        };

        // Find the last prompt mark before the current visible top.
        for &mark in self.prompt_marks.iter().rev() {
            if mark < visible_start {
                self.scroll_to_abs_row(mark);
                return true;
            }
        }
        false
    }

    /// Navigate to the next prompt (scroll down to find it).
    /// Returns true if a prompt was found and scrolled to.
    pub fn scroll_to_next_prompt(&mut self) -> bool {
        if self.prompt_marks.is_empty() {
            return false;
        }
        let scrollback = self.grid.scrollback_len();
        let visible_start = if self.display_offset == 0 {
            scrollback
        } else {
            scrollback - self.display_offset
        };

        // Find the first prompt mark after the current visible top.
        for &mark in &self.prompt_marks {
            if mark > visible_start {
                self.scroll_to_abs_row(mark);
                return true;
            }
        }
        // If no next prompt, scroll to bottom.
        self.scroll_display_to_bottom();
        true
    }

    /// Find the command output range that contains the given absolute row.
    ///
    /// Returns `Some((start_abs_row, end_abs_row))` where start is the row after
    /// the command mark (C) and end is the row before the next prompt mark (A).
    /// Returns `None` if the row is not within a command output region.
    pub fn command_output_range(&self, abs_row: usize) -> Option<(usize, usize)> {
        // Find the last command mark at or before abs_row.
        let cmd_start = self.command_marks.iter().rev().find(|&&m| m <= abs_row)?;
        // The output starts on the row after the command mark.
        let output_start = *cmd_start + 1;

        // Find the first prompt mark after the command mark.
        let output_end = self
            .prompt_marks
            .iter()
            .find(|&&m| m > *cmd_start)
            .map(|m| m.saturating_sub(1))
            .unwrap_or_else(|| {
                // No next prompt: output extends to the current bottom.
                self.grid.scrollback_len() + self.rows as usize - 1
            });

        // Check that abs_row is within the output range.
        if abs_row >= output_start && abs_row <= output_end {
            Some((output_start, output_end))
        } else {
            None
        }
    }

    /// Current Kitty keyboard protocol flags (top of stack, or 0 if stack is empty).
    pub fn kitty_keyboard_flags(&self) -> u16 {
        self.kitty_keyboard_stack.last().copied().unwrap_or(0)
    }

    /// Current display offset for scrollback viewing.
    pub fn display_offset(&self) -> usize {
        self.display_offset
    }

    /// Scroll the display back into scrollback history by `lines`.
    pub fn scroll_display_up(&mut self, lines: usize) {
        let max_offset = self.grid.scrollback_len();
        let new = (self.display_offset + lines).min(max_offset);
        if new != self.display_offset {
            self.display_offset = new;
            self.content_generation += 1;
        }
    }

    /// Scroll the display forward (toward live terminal) by `lines`.
    pub fn scroll_display_down(&mut self, lines: usize) {
        let new = self.display_offset.saturating_sub(lines);
        if new != self.display_offset {
            self.display_offset = new;
            self.content_generation += 1;
        }
    }

    /// Scroll the display to the bottom (live terminal).
    pub fn scroll_display_to_bottom(&mut self) {
        if self.display_offset != 0 {
            self.display_offset = 0;
            self.content_generation += 1;
        }
    }

    /// Get a visible row accounting for display offset.
    /// When display_offset > 0, we're viewing scrollback.
    pub fn display_row(&self, row: u16) -> Option<&crate::grid::Row> {
        if self.display_offset == 0 {
            self.grid.visible_row(row)
        } else {
            // Compute the absolute index.
            let scrollback_len = self.grid.scrollback_len();
            let visible_start = scrollback_len - self.display_offset;
            let idx = visible_start + row as usize;
            if idx < self.grid.total_rows() {
                self.grid.row_at(idx)
            } else {
                None
            }
        }
    }

    /// Extract selected text from the grid.
    pub fn selected_text(&self, selection: &crate::selection::Selection) -> String {
        use crate::cell::CellFlags;
        use crate::selection::SelectionType;

        let (start, end) = selection.ordered();
        let mut result = String::new();

        for row_idx in start.row..=end.row.min(self.rows.saturating_sub(1)) {
            let Some(row) = self.grid.visible_row(row_idx) else {
                continue;
            };

            let col_start = if row_idx == start.row {
                match selection.selection_type {
                    SelectionType::Line => 0,
                    _ => start.col,
                }
            } else {
                0
            };

            let col_end = if row_idx == end.row {
                match selection.selection_type {
                    SelectionType::Line => self.cols,
                    _ => (end.col + 1).min(self.cols),
                }
            } else {
                self.cols
            };

            for col in col_start..col_end {
                let Some(cell) = row.cell(col) else {
                    continue;
                };
                if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                    continue;
                }
                result.push(cell.c);
                if let Some(ref comb) = cell.combining {
                    for &ch in comb.iter() {
                        result.push(ch);
                    }
                }
            }

            // Add newline between rows, but not for wrapped lines or the last row.
            if row_idx < end.row && !row.wrapped {
                result.push('\n');
            }
        }

        // Trim trailing whitespace from each line.
        result
            .lines()
            .map(|line| line.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Extract text from an absolute row range (inclusive).
    pub fn text_in_abs_range(&self, start: usize, end: usize) -> String {
        use crate::cell::CellFlags;

        let total = self.grid.total_rows();
        let mut result = String::new();

        for abs_row in start..=end.min(total.saturating_sub(1)) {
            let row = match self.grid.row_at(abs_row) {
                Some(r) => r,
                None => continue,
            };
            for col in 0..row.len() {
                if let Some(cell) = row.cell(col) {
                    if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                        continue;
                    }
                    result.push(cell.c);
                    if let Some(ref comb) = cell.combining {
                        for &ch in comb.iter() {
                            result.push(ch);
                        }
                    }
                }
            }
            // Add newline between rows, but not for wrapped lines or the last row.
            if abs_row < end && !row.wrapped {
                result.push('\n');
            }
        }

        // Trim trailing whitespace from each line.
        result
            .lines()
            .map(|line| line.trim_end())
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Drain pending events.
    pub fn drain_events(&mut self) -> Vec<TerminalEvent> {
        std::mem::take(&mut self.events)
    }

    // -- Processing --

    /// Process a list of VT actions.
    pub fn process(&mut self, actions: &[Action]) {
        if !actions.is_empty() {
            // Auto-scroll to bottom on new output.
            self.display_offset = 0;
            self.content_generation += 1;
        }
        for action in actions {
            self.process_action(action);
        }
    }

    fn process_action(&mut self, action: &Action) {
        match action {
            Action::Print(c) => self.print(*c),
            Action::CarriageReturn => self.carriage_return(),
            Action::Linefeed => self.linefeed(),
            Action::Backspace => self.backspace(),
            Action::HorizontalTab => self.horizontal_tab(),
            Action::Bell => self.events.push(TerminalEvent::Bell),
            Action::ShiftOut => self.active_charset = CharsetIndex::G1,
            Action::ShiftIn => self.active_charset = CharsetIndex::G0,
            Action::CursorUp(n) => self.move_cursor_up(*n),
            Action::CursorDown(n) => self.move_cursor_down(*n),
            Action::CursorForward(n) => self.move_cursor_forward(*n),
            Action::CursorBackward(n) => self.move_cursor_backward(*n),
            Action::CursorPosition { row, col } => self.set_cursor_position(*row, *col),
            Action::CursorCharAbsolute(col) => self.set_cursor_col(*col),
            Action::CursorLineAbsolute(row) => self.set_cursor_row(*row),
            Action::SaveCursorPosition => self.save_cursor(),
            Action::RestoreCursorPosition => self.restore_cursor(),
            Action::EraseInDisplay(mode) => self.erase_in_display(*mode),
            Action::EraseInLine(mode) => self.erase_in_line(*mode),
            Action::InsertBlank(n) => self.insert_blank(*n),
            Action::DeleteChars(n) => self.delete_chars(*n),
            Action::InsertBlankLines(n) => self.insert_blank_lines(*n),
            Action::DeleteLines(n) => self.delete_lines(*n),
            Action::EraseChars(n) => self.erase_chars(*n),
            Action::ScrollUp(n) => {
                let t = self.bce_template();
                self.grid.scroll_up_with_template(*n, &t);
            }
            Action::ScrollDown(n) => {
                let t = self.bce_template();
                self.grid.scroll_down_with_template(*n, &t);
            }
            Action::SetScrollingRegion { top, bottom } => {
                self.grid.set_scroll_region(*top, *bottom);
                self.set_cursor_position(0, 0);
            }
            Action::SetAttribute(attr) => self.set_attribute(attr),
            Action::TabSet => self.set_tab_stop(),
            Action::TabClear(mode) => self.clear_tab_stop(*mode),
            Action::ReverseIndex => self.reverse_index(),
            Action::Index => self.index(),
            Action::Newline => {
                self.carriage_return();
                self.linefeed();
            }
            Action::SetMode(mode) => self.set_ansi_mode(*mode, true),
            Action::ResetMode(mode) => self.set_ansi_mode(*mode, false),
            Action::SetPrivateMode(mode) => self.set_private_mode(*mode, true),
            Action::ResetPrivateMode(mode) => self.set_private_mode(*mode, false),
            Action::SetTitle(title) => {
                self.events.push(TerminalEvent::SetTitle(title.clone()));
            }
            Action::SetWorkingDirectory(uri) => {
                self.events
                    .push(TerminalEvent::SetWorkingDirectory(uri.clone()));
            }
            Action::Clipboard(data) => {
                self.events.push(TerminalEvent::Clipboard(data.clone()));
            }
            Action::SetHyperlink(uri) => {
                self.current_hyperlink = uri.as_deref().map(Arc::from);
            }
            Action::SetForegroundColor(s) => {
                if let Some(color) = Color::parse_x11_color(s) {
                    self.default_foreground = Some(color);
                }
            }
            Action::SetBackgroundColor(s) => {
                if let Some(color) = Color::parse_x11_color(s) {
                    self.default_background = Some(color);
                }
            }
            Action::ReportCursorPosition => {
                let row = if self.mode.contains(TerminalMode::ORIGIN) {
                    self.cursor.row - self.grid.scroll_top() + 1
                } else {
                    self.cursor.row + 1
                };
                self.events.push(TerminalEvent::CursorPositionReport {
                    row,
                    col: self.cursor.col + 1,
                });
            }
            Action::DeviceAttributes => {
                self.events.push(TerminalEvent::DeviceAttributesReport);
            }
            Action::CursorNextLine(n) => {
                self.move_cursor_down(*n);
                self.carriage_return();
            }
            Action::CursorPreviousLine(n) => {
                self.move_cursor_up(*n);
                self.carriage_return();
            }
            Action::RepeatLastChar(n) => self.repeat_last_char(*n),
            Action::CursorBackwardTab(n) => self.cursor_backward_tab(*n),
            Action::SecondaryDeviceAttributes => {
                self.events
                    .push(TerminalEvent::SecondaryDeviceAttributesReport);
            }
            Action::ReportTerminalVersion => {
                self.events.push(TerminalEvent::TerminalVersionReport);
            }
            Action::RequestMode(mode) => {
                self.events.push(TerminalEvent::ModeReport {
                    mode: *mode,
                    private: false,
                    value: self.get_ansi_mode_value(*mode),
                });
            }
            Action::RequestPrivateMode(mode) => {
                self.events.push(TerminalEvent::ModeReport {
                    mode: *mode,
                    private: true,
                    value: self.get_private_mode_value(*mode),
                });
            }
            Action::DesignateCharset(index, charset) => {
                let slot = match index {
                    CharsetIndex::G0 => 0,
                    CharsetIndex::G1 => 1,
                    CharsetIndex::G2 => 2,
                    CharsetIndex::G3 => 3,
                };
                self.charsets[slot] = *charset;
            }
            Action::Reset => self.full_reset(),
            Action::PromptMark(mark) => {
                match mark {
                    PromptMark::PromptStart => {
                        // Record the absolute row index of this prompt.
                        let abs_row = self.grid.scrollback_len() + self.cursor.row as usize;
                        self.prompt_marks.push(abs_row);
                        self.at_prompt = true;
                    }
                    PromptMark::PromptEnd => {
                        self.at_prompt = true;
                    }
                    PromptMark::CommandStart => {
                        let abs_row = self.grid.scrollback_len() + self.cursor.row as usize;
                        self.command_marks.push(abs_row);
                        self.at_prompt = false;
                    }
                    PromptMark::CommandEnd(_) => {
                        // Command finished; prompt will follow.
                    }
                }
            }
            Action::PushKittyKeyboard(flags) => {
                self.kitty_keyboard_stack.push(*flags);
                // Set the mode flag so the rest of the terminal knows.
                if *flags > 0 {
                    self.mode.insert(TerminalMode::KITTY_KEYBOARD);
                }
            }
            Action::PopKittyKeyboard(n) => {
                for _ in 0..*n {
                    if self.kitty_keyboard_stack.pop().is_none() {
                        break;
                    }
                }
                // Update mode flag based on current top of stack.
                if self.kitty_keyboard_flags() > 0 {
                    self.mode.insert(TerminalMode::KITTY_KEYBOARD);
                } else {
                    self.mode.remove(TerminalMode::KITTY_KEYBOARD);
                }
            }
            Action::QueryKittyKeyboard => {
                let flags = self.kitty_keyboard_flags();
                self.events.push(TerminalEvent::KittyKeyboardReport(flags));
            }
            Action::KittyGraphics(cmd) => {
                self.handle_kitty_graphics(cmd);
            }
            Action::SetCursorStyle(style) => {
                use crate::cursor::CursorShape;
                self.cursor.shape = match style {
                    0 | 1 => CursorShape::Block,     // 0 = default, 1 = blinking block
                    2 => CursorShape::Block,         // steady block
                    3 | 4 => CursorShape::Underline, // 3 = blinking, 4 = steady
                    5 | 6 => CursorShape::Bar,       // 5 = blinking, 6 = steady
                    _ => CursorShape::Block,
                };
            }
            Action::ApplicationKeypadMode => {
                self.mode.insert(TerminalMode::APP_KEYPAD);
            }
            Action::NormalKeypadMode => {
                self.mode.remove(TerminalMode::APP_KEYPAD);
            }
            Action::SetColorIndex { index, color } => {
                if let Some(c) = Color::parse_x11_color(color) {
                    self.set_indexed_color(*index, c);
                }
            }
            Action::SetCursorColor(color) => {
                if let Some(c) = Color::parse_x11_color(color) {
                    self.cursor_color = Some(c);
                }
            }
            Action::ResetColorIndex(index) => match index {
                Some(i) => {
                    self.indexed_colors.remove(i);
                }
                None => {
                    self.indexed_colors.clear();
                }
            },
            Action::ResetForegroundColor => {
                self.default_foreground = None;
            }
            Action::ResetBackgroundColor => {
                self.default_background = None;
            }
            Action::ResetCursorColor => {
                self.cursor_color = None;
            }
            Action::DecrqssQuery(selector) => {
                self.handle_decrqss(selector);
            }
            Action::XtgettcapQuery(hex_name) => {
                self.handle_xtgettcap(hex_name);
            }
        }
    }

    /// Create a BCE (Background Color Erase) template cell from the current cursor.
    /// This is a blank space with the cursor's background color, used for erase operations.
    fn bce_template(&self) -> Cell {
        Cell {
            c: ' ',
            combining: None,
            fg: Color::Default,
            bg: self.cursor.template.bg,
            flags: CellFlags::empty(),
            underline_style: crate::cell::UnderlineStyle::Single,
            underline_color: Color::Default,
            hyperlink: None,
        }
    }

    // -- Character output --

    fn print(&mut self, c: char) {
        // Translate character through the active character set.
        let c = self.charset_translate(c);
        self.last_printed = c;
        if self.cursor.pending_wrap && self.mode.contains(TerminalMode::LINE_WRAP) {
            // Mark current row as wrapped.
            if let Some(row) = self.grid.visible_row_mut(self.cursor.row) {
                row.wrapped = true;
            }
            self.carriage_return();
            self.linefeed();
        }

        let width = unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) as u16;
        if width == 0 {
            // Zero-width character (combining mark, ZWJ, etc.): append to previous cell.
            let col = if self.cursor.col > 0 {
                self.cursor.col - 1
            } else {
                return;
            };
            if let Some(row) = self.grid.visible_row_mut(self.cursor.row) {
                // If previous cell is a wide char spacer, go one more back.
                let target = if row
                    .cell(col)
                    .is_some_and(|cell| cell.flags.contains(CellFlags::WIDE_CHAR_SPACER))
                {
                    col.saturating_sub(1)
                } else {
                    col
                };
                if let Some(cell) = row.cell_mut(target) {
                    let mut v: Vec<char> = cell.combining.as_deref().unwrap_or_default().to_vec();
                    v.push(c);
                    cell.combining = Some(v.into_boxed_slice());
                }
            }
            return;
        }

        // Insert mode: shift existing chars right.
        if self.mode.contains(TerminalMode::INSERT) {
            if let Some(row) = self.grid.visible_row_mut(self.cursor.row) {
                row.insert_blank(self.cursor.col, width);
            }
        }

        // Write the character.
        if let Some(row) = self.grid.visible_row_mut(self.cursor.row) {
            if let Some(cell) = row.cell_mut(self.cursor.col) {
                cell.c = c;
                cell.combining = None;
                cell.fg = self.cursor.template.fg;
                cell.bg = self.cursor.template.bg;
                cell.flags = self.cursor.template.flags;
                cell.underline_style = self.cursor.template.underline_style;
                cell.underline_color = self.cursor.template.underline_color;
                cell.hyperlink = self.current_hyperlink.clone();
            }

            // For wide chars, mark the next cell as a spacer.
            if width == 2 {
                let next_col = self.cursor.col + 1;
                if let Some(spacer) = row.cell_mut(next_col) {
                    spacer.c = ' ';
                    spacer.fg = self.cursor.template.fg;
                    spacer.bg = self.cursor.template.bg;
                    spacer.flags = self.cursor.template.flags | CellFlags::WIDE_CHAR_SPACER;
                    spacer.underline_style = self.cursor.template.underline_style;
                    spacer.underline_color = self.cursor.template.underline_color;
                }
            }
        }

        // Advance cursor.
        let new_col = self.cursor.col + width;
        if new_col >= self.cols {
            self.cursor.pending_wrap = true;
        } else {
            self.cursor.col = new_col;
            self.cursor.pending_wrap = false;
        }
    }

    // -- Cursor movement --

    fn carriage_return(&mut self) {
        self.cursor.col = 0;
        self.cursor.pending_wrap = false;
    }

    pub(crate) fn linefeed(&mut self) {
        if self.cursor.row == self.grid.scroll_bottom() {
            let t = self.bce_template();
            self.grid.scroll_up_with_template(1, &t);
        } else if self.cursor.row < self.rows - 1 {
            self.cursor.row += 1;
        }
        self.cursor.pending_wrap = false;
    }

    fn backspace(&mut self) {
        if self.cursor.col > 0 {
            self.cursor.col -= 1;
            self.cursor.pending_wrap = false;
        }
    }

    fn horizontal_tab(&mut self) {
        let start = self.cursor.col as usize + 1;
        for col in start..self.cols as usize {
            if self.tab_stops.get(col).copied().unwrap_or(false) {
                self.cursor.col = col as u16;
                self.cursor.pending_wrap = false;
                return;
            }
        }
        // No tab stop found, move to last column.
        self.cursor.col = self.cols - 1;
        self.cursor.pending_wrap = false;
    }

    fn move_cursor_up(&mut self, n: u16) {
        let min_row = if self.mode.contains(TerminalMode::ORIGIN) {
            self.grid.scroll_top()
        } else {
            0
        };
        self.cursor.row = self.cursor.row.saturating_sub(n).max(min_row);
        self.cursor.pending_wrap = false;
    }

    fn move_cursor_down(&mut self, n: u16) {
        let max_row = if self.mode.contains(TerminalMode::ORIGIN) {
            self.grid.scroll_bottom()
        } else {
            self.rows - 1
        };
        self.cursor.row = (self.cursor.row + n).min(max_row);
        self.cursor.pending_wrap = false;
    }

    fn move_cursor_forward(&mut self, n: u16) {
        self.cursor.col = (self.cursor.col + n).min(self.cols - 1);
        self.cursor.pending_wrap = false;
    }

    fn move_cursor_backward(&mut self, n: u16) {
        self.cursor.col = self.cursor.col.saturating_sub(n);
        self.cursor.pending_wrap = false;
    }

    fn set_cursor_position(&mut self, row: u16, col: u16) {
        if self.mode.contains(TerminalMode::ORIGIN) {
            let top = self.grid.scroll_top();
            let bottom = self.grid.scroll_bottom();
            self.cursor.row = (row + top).min(bottom);
        } else {
            self.cursor.row = row.min(self.rows - 1);
        }
        self.cursor.col = col.min(self.cols - 1);
        self.cursor.pending_wrap = false;
    }

    fn set_cursor_col(&mut self, col: u16) {
        self.cursor.col = col.min(self.cols - 1);
        self.cursor.pending_wrap = false;
    }

    fn set_cursor_row(&mut self, row: u16) {
        if self.mode.contains(TerminalMode::ORIGIN) {
            let top = self.grid.scroll_top();
            let bottom = self.grid.scroll_bottom();
            self.cursor.row = (row + top).min(bottom);
        } else {
            self.cursor.row = row.min(self.rows - 1);
        }
        self.cursor.pending_wrap = false;
    }

    fn save_cursor(&mut self) {
        self.saved_cursor = SavedCursor {
            col: self.cursor.col,
            row: self.cursor.row,
            fg: self.cursor.template.fg,
            bg: self.cursor.template.bg,
            flags: self.cursor.template.flags,
        };
    }

    fn restore_cursor(&mut self) {
        self.cursor.col = self.saved_cursor.col.min(self.cols - 1);
        self.cursor.row = self.saved_cursor.row.min(self.rows - 1);
        self.cursor.template.fg = self.saved_cursor.fg;
        self.cursor.template.bg = self.saved_cursor.bg;
        self.cursor.template.flags = self.saved_cursor.flags;
        self.cursor.pending_wrap = false;
    }

    fn reverse_index(&mut self) {
        if self.cursor.row == self.grid.scroll_top() {
            let t = self.bce_template();
            self.grid.scroll_down_with_template(1, &t);
        } else if self.cursor.row > 0 {
            self.cursor.row -= 1;
        }
        self.cursor.pending_wrap = false;
    }

    fn index(&mut self) {
        self.linefeed();
    }

    // -- Erase operations --

    fn erase_in_display(&mut self, mode: joitty_vt::ClearMode) {
        let t = self.bce_template();
        match mode {
            joitty_vt::ClearMode::Below => {
                self.grid
                    .clear_below_with_template(self.cursor.row, self.cursor.col, &t);
            }
            joitty_vt::ClearMode::Above => {
                self.grid
                    .clear_above_with_template(self.cursor.row, self.cursor.col, &t);
            }
            joitty_vt::ClearMode::All => {
                self.grid.clear_all_with_template(&t);
                self.placements.clear();
            }
            joitty_vt::ClearMode::Saved => {
                self.grid.clear_scrollback();
            }
        }
    }

    fn erase_in_line(&mut self, mode: joitty_vt::LineClearMode) {
        let t = self.bce_template();
        if let Some(row) = self.grid.visible_row_mut(self.cursor.row) {
            match mode {
                joitty_vt::LineClearMode::Right => {
                    row.clear_range_with_template(self.cursor.col, self.cols, &t);
                }
                joitty_vt::LineClearMode::Left => {
                    row.clear_range_with_template(0, self.cursor.col + 1, &t);
                }
                joitty_vt::LineClearMode::All => {
                    row.reset_with_template(self.cols, &t);
                }
            }
        }
    }

    fn insert_blank(&mut self, n: u16) {
        if let Some(row) = self.grid.visible_row_mut(self.cursor.row) {
            row.insert_blank(self.cursor.col, n);
        }
    }

    fn delete_chars(&mut self, n: u16) {
        if let Some(row) = self.grid.visible_row_mut(self.cursor.row) {
            row.delete_chars(self.cursor.col, n);
        }
    }

    fn insert_blank_lines(&mut self, n: u16) {
        if self.cursor.row >= self.grid.scroll_top() && self.cursor.row <= self.grid.scroll_bottom()
        {
            let t = self.bce_template();
            self.grid.insert_lines(self.cursor.row, n, &t);
        }
    }

    fn delete_lines(&mut self, n: u16) {
        if self.cursor.row >= self.grid.scroll_top() && self.cursor.row <= self.grid.scroll_bottom()
        {
            let t = self.bce_template();
            self.grid.delete_lines(self.cursor.row, n, &t);
        }
    }

    fn erase_chars(&mut self, n: u16) {
        let t = self.bce_template();
        if let Some(row) = self.grid.visible_row_mut(self.cursor.row) {
            let end = (self.cursor.col + n).min(self.cols);
            row.clear_range_with_template(self.cursor.col, end, &t);
        }
    }

    // -- Tab stops --

    fn set_tab_stop(&mut self) {
        let col = self.cursor.col as usize;
        if col < self.tab_stops.len() {
            self.tab_stops[col] = true;
        }
    }

    fn clear_tab_stop(&mut self, mode: joitty_vt::TabulationClearMode) {
        match mode {
            joitty_vt::TabulationClearMode::Current => {
                let col = self.cursor.col as usize;
                if col < self.tab_stops.len() {
                    self.tab_stops[col] = false;
                }
            }
            joitty_vt::TabulationClearMode::All => {
                self.tab_stops.fill(false);
            }
        }
    }

    // -- Attributes --

    fn set_attribute(&mut self, attr: &joitty_vt::action::Attribute) {
        use joitty_vt::action::Attribute;

        match attr {
            Attribute::Reset => {
                self.cursor.template.fg = Color::Default;
                self.cursor.template.bg = Color::Default;
                self.cursor.template.flags = CellFlags::empty();
                self.cursor.template.underline_style = crate::cell::UnderlineStyle::Single;
                self.cursor.template.underline_color = Color::Default;
            }
            Attribute::Bold => self.cursor.template.flags.insert(CellFlags::BOLD),
            Attribute::Dim => self.cursor.template.flags.insert(CellFlags::DIM),
            Attribute::Italic => self.cursor.template.flags.insert(CellFlags::ITALIC),
            Attribute::Underline(style) => {
                use joitty_vt::action::UnderlineStyle as VtStyle;
                self.cursor.template.flags.insert(CellFlags::UNDERLINE);
                self.cursor.template.underline_style = match style {
                    VtStyle::Single => crate::cell::UnderlineStyle::Single,
                    VtStyle::Double => crate::cell::UnderlineStyle::Double,
                    VtStyle::Curly => crate::cell::UnderlineStyle::Curly,
                    VtStyle::Dotted => crate::cell::UnderlineStyle::Dotted,
                    VtStyle::Dashed => crate::cell::UnderlineStyle::Dashed,
                };
            }
            Attribute::BlinkSlow => self.cursor.template.flags.insert(CellFlags::BLINK_SLOW),
            Attribute::BlinkFast => self.cursor.template.flags.insert(CellFlags::BLINK_FAST),
            Attribute::Inverse => self.cursor.template.flags.insert(CellFlags::INVERSE),
            Attribute::Hidden => self.cursor.template.flags.insert(CellFlags::HIDDEN),
            Attribute::Strikethrough => self.cursor.template.flags.insert(CellFlags::STRIKETHROUGH),
            Attribute::NoBold => self.cursor.template.flags.remove(CellFlags::BOLD),
            Attribute::NormalIntensity => {
                self.cursor
                    .template
                    .flags
                    .remove(CellFlags::BOLD | CellFlags::DIM);
            }
            Attribute::NoItalic => self.cursor.template.flags.remove(CellFlags::ITALIC),
            Attribute::NoUnderline => {
                self.cursor.template.flags.remove(CellFlags::UNDERLINE);
                self.cursor.template.underline_style = crate::cell::UnderlineStyle::Single;
            }
            Attribute::NoBlink => {
                self.cursor
                    .template
                    .flags
                    .remove(CellFlags::BLINK_SLOW | CellFlags::BLINK_FAST);
            }
            Attribute::NoInverse => self.cursor.template.flags.remove(CellFlags::INVERSE),
            Attribute::NoHidden => self.cursor.template.flags.remove(CellFlags::HIDDEN),
            Attribute::NoStrikethrough => {
                self.cursor.template.flags.remove(CellFlags::STRIKETHROUGH)
            }
            Attribute::Foreground(c) => {
                self.cursor.template.fg = Color::from_vt(c);
            }
            Attribute::Background(c) => {
                self.cursor.template.bg = Color::from_vt(c);
            }
            Attribute::UnderlineColor(c) => {
                self.cursor.template.underline_color = Color::from_vt(c);
            }
            Attribute::DefaultForeground => {
                self.cursor.template.fg = Color::Default;
            }
            Attribute::DefaultBackground => {
                self.cursor.template.bg = Color::Default;
            }
            Attribute::DefaultUnderlineColor => {
                self.cursor.template.underline_color = Color::Default;
            }
        }
    }

    // -- Modes --

    /// Set or reset an ANSI public mode (SM/RM).
    fn set_ansi_mode(&mut self, mode: u16, enable: bool) {
        match mode {
            // IRM - Insert/Replace Mode.
            4 => {
                if enable {
                    self.mode.insert(TerminalMode::INSERT);
                } else {
                    self.mode.remove(TerminalMode::INSERT);
                }
            }
            _ => {
                tracing::trace!(mode, enable, "unhandled ANSI mode");
            }
        }
    }

    fn set_private_mode(&mut self, mode: u16, enable: bool) {
        // Alt screen handling.
        match mode {
            1049 => {
                // 1049: save cursor, switch to alt screen, clear alt screen.
                if enable {
                    self.enter_alt_screen();
                } else {
                    self.leave_alt_screen();
                }
            }
            47 | 1047 => {
                // 47/1047: switch alt screen without cursor save/restore.
                if enable {
                    std::mem::swap(&mut self.grid, &mut self.alt_grid);
                    if mode == 1047 {
                        self.grid.clear_all();
                    }
                } else {
                    std::mem::swap(&mut self.grid, &mut self.alt_grid);
                    self.content_generation += 1;
                }
            }
            1048 => {
                // 1048: save/restore cursor only (no screen switch).
                if enable {
                    self.save_cursor();
                } else {
                    self.restore_cursor();
                }
            }
            _ => {}
        }

        // DECTCEM: sync cursor visibility.
        if mode == 25 {
            self.cursor.visible = enable;
        }

        self.mode.set_private_mode(mode, enable);

        // DECOM: home cursor when origin mode is toggled.
        if mode == 6 {
            self.set_cursor_position(0, 0);
        }
    }

    fn enter_alt_screen(&mut self) {
        self.save_cursor();
        std::mem::swap(&mut self.grid, &mut self.alt_grid);
        self.grid.clear_all();
    }

    fn leave_alt_screen(&mut self) {
        std::mem::swap(&mut self.grid, &mut self.alt_grid);
        self.restore_cursor();
        // Bump generation so the renderer doesn't return a cached alt-screen frame.
        self.content_generation += 1;
    }

    fn repeat_last_char(&mut self, n: u16) {
        let c = self.last_printed;
        for _ in 0..n {
            self.print(c);
        }
    }

    fn cursor_backward_tab(&mut self, n: u16) {
        for _ in 0..n {
            // Move backwards from current position to find a tab stop.
            let start = self.cursor.col as usize;
            if start == 0 {
                break;
            }
            let mut found = false;
            for col in (0..start).rev() {
                if self.tab_stops.get(col).copied().unwrap_or(false) {
                    self.cursor.col = col as u16;
                    found = true;
                    break;
                }
            }
            if !found {
                self.cursor.col = 0;
                break;
            }
        }
        self.cursor.pending_wrap = false;
    }

    /// Get ANSI mode value for DECRPM response.
    /// Returns: 1=set, 2=reset, 0=not recognized.
    fn get_ansi_mode_value(&self, mode: u16) -> u16 {
        match mode {
            4 => {
                if self.mode.contains(TerminalMode::INSERT) {
                    1
                } else {
                    2
                }
            }
            _ => 0,
        }
    }

    /// Get private mode value for DECRPM response.
    /// Returns: 1=set, 2=reset, 0=not recognized.
    fn get_private_mode_value(&self, mode: u16) -> u16 {
        let flag = match mode {
            1 => Some(TerminalMode::APP_CURSOR),
            6 => Some(TerminalMode::ORIGIN),
            7 => Some(TerminalMode::LINE_WRAP),
            25 => Some(TerminalMode::SHOW_CURSOR),
            1000 => Some(TerminalMode::MOUSE_REPORT_CLICK),
            1002 => Some(TerminalMode::MOUSE_DRAG),
            1003 => Some(TerminalMode::MOUSE_MOTION),
            1005 => Some(TerminalMode::UTF8_MOUSE),
            1006 => Some(TerminalMode::SGR_MOUSE),
            47 | 1047 | 1049 => Some(TerminalMode::ALT_SCREEN),
            2004 => Some(TerminalMode::BRACKETED_PASTE),
            1004 => Some(TerminalMode::FOCUS_IN_OUT),
            2026 => Some(TerminalMode::SYNC_OUTPUT),
            _ => None,
        };

        match flag {
            Some(f) => {
                if self.mode.contains(f) {
                    1
                } else {
                    2
                }
            }
            None => 0,
        }
    }

    /// Handle DECRQSS (Request Status String).
    ///
    /// Responds with `DCS 1 $ r <data> ST` for recognized settings,
    /// or `DCS 0 $ r ST` for unrecognized ones.
    fn handle_decrqss(&mut self, selector: &str) {
        let response = match selector {
            // SGR — current graphic rendition.
            "m" => {
                let mut params = Vec::new();
                let flags = self.cursor.template.flags;
                if flags.contains(CellFlags::BOLD) {
                    params.push("1".to_string());
                }
                if flags.contains(CellFlags::DIM) {
                    params.push("2".to_string());
                }
                if flags.contains(CellFlags::ITALIC) {
                    params.push("3".to_string());
                }
                if flags.contains(CellFlags::UNDERLINE) {
                    params.push("4".to_string());
                }
                if flags.contains(CellFlags::INVERSE) {
                    params.push("7".to_string());
                }
                if flags.contains(CellFlags::HIDDEN) {
                    params.push("8".to_string());
                }
                if flags.contains(CellFlags::STRIKETHROUGH) {
                    params.push("9".to_string());
                }
                if params.is_empty() {
                    params.push("0".to_string());
                }
                Some(format!("{}m", params.join(";")))
            }
            // DECSTBM — scroll region.
            "r" => {
                let top = self.grid.scroll_top() + 1;
                let bottom = self.grid.scroll_bottom() + 1;
                Some(format!("{};{}r", top, bottom))
            }
            // DECSCUSR — cursor style.
            " q" => {
                use crate::cursor::CursorShape;
                let ps = match self.cursor.shape {
                    CursorShape::Block => 2,
                    CursorShape::Underline => 4,
                    CursorShape::Bar => 6,
                };
                Some(format!("{} q", ps))
            }
            _ => None,
        };

        match response {
            Some(data) => {
                self.events.push(TerminalEvent::DecrqssResponse {
                    valid: true,
                    response: data,
                });
            }
            None => {
                self.events.push(TerminalEvent::DecrqssResponse {
                    valid: false,
                    response: String::new(),
                });
            }
        }
    }

    /// Handle XTGETTCAP query (DCS + q <hex_name> ST).
    ///
    /// The capability name arrives hex-encoded. We decode it, look it up in our
    /// capability table, and emit an `XtgettcapResponse` event with the
    /// hex-encoded value (or `None` for unknown capabilities).
    fn handle_xtgettcap(&mut self, hex_name: &str) {
        /// Hex-encode a byte string.
        fn hex_encode(s: &[u8]) -> String {
            let mut out = String::with_capacity(s.len() * 2);
            for &b in s {
                use std::fmt::Write;
                let _ = write!(out, "{:02X}", b);
            }
            out
        }

        /// Hex-decode a string to bytes, returning None on invalid input.
        fn hex_decode(s: &str) -> Option<Vec<u8>> {
            let s = s.trim();
            if s.len() % 2 != 0 {
                return None;
            }
            let mut out = Vec::with_capacity(s.len() / 2);
            for chunk in s.as_bytes().chunks(2) {
                let hi = char_to_hex(chunk[0])?;
                let lo = char_to_hex(chunk[1])?;
                out.push((hi << 4) | lo);
            }
            Some(out)
        }

        fn char_to_hex(c: u8) -> Option<u8> {
            match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                b'A'..=b'F' => Some(c - b'A' + 10),
                _ => None,
            }
        }

        // Decode the hex-encoded capability name.
        let name_bytes = match hex_decode(hex_name) {
            Some(b) => b,
            None => {
                self.events.push(TerminalEvent::XtgettcapResponse {
                    hex_name: hex_name.to_owned(),
                    hex_value: None,
                });
                return;
            }
        };
        let name = String::from_utf8_lossy(&name_bytes);

        // Look up the capability value. These match what xterm / modern terminals report.
        let value: Option<&[u8]> = match name.as_ref() {
            // TN — terminal name.
            "TN" => Some(b"xterm-256color"),
            // Co / colors — number of colors.
            "Co" | "colors" => Some(b"256"),
            // RGB — direct-color support (number of color components, or empty).
            "RGB" => Some(b"8/8/8"),
            // Tc — true-color (24-bit) support.
            "Tc" => Some(b""),
            // Ms — modify clipboard (OSC 52).
            "Ms" => Some(b"\\E]52;%p1%s;%p2%s\\007"),
            // Se — reset cursor style to default.
            "Se" => Some(b"\\E[2 q"),
            // Ss — set cursor style.
            "Ss" => Some(b"\\E[%p1%d q"),
            // Smulx — extended underline styles (CSI 4:Pm m).
            "Smulx" => Some(b"\\E[4:%p1%dm"),
            // Setulc — set underline color.
            "Setulc" => Some(b"\\E[58:2::%p1%{65536}%/%d:%p1%{256}%/%{255}%&%d:%p1%{255}%&%dm"),
            // smxx — strikethrough on.
            "smxx" => Some(b"\\E[9m"),
            // rmxx — strikethrough off.
            "rmxx" => Some(b"\\E[29m"),
            // Unknown capability.
            _ => None,
        };

        let hex_value = value.map(hex_encode);
        self.events.push(TerminalEvent::XtgettcapResponse {
            hex_name: hex_name.to_owned(),
            hex_value,
        });
    }

    /// Translate a character through the active character set.
    fn charset_translate(&self, c: char) -> char {
        let slot = match self.active_charset {
            CharsetIndex::G0 => 0,
            CharsetIndex::G1 => 1,
            CharsetIndex::G2 => 2,
            CharsetIndex::G3 => 3,
        };
        let charset = self.charsets[slot];
        if charset == '0' {
            // DEC Special Graphics character set.
            dec_special_graphics(c)
        } else {
            // 'B' (ASCII) or unknown — pass through.
            c
        }
    }

    fn full_reset(&mut self) {
        self.grid = Grid::new(self.cols, self.rows, self.grid.total_rows());
        self.alt_grid = Grid::new(self.cols, self.rows, 0);
        self.cursor = Cursor::default();
        self.saved_cursor = SavedCursor::default();
        self.mode = TerminalMode::default();
        self.tab_stops = vec![false; self.cols as usize];
        for i in (0..self.cols as usize).step_by(8) {
            self.tab_stops[i] = true;
        }
        self.events.clear();
        self.last_printed = ' ';
        self.charsets = ['B'; 4];
        self.active_charset = CharsetIndex::G0;
        self.current_hyperlink = None;
        self.kitty_keyboard_stack.clear();
        self.prompt_marks.clear();
        self.command_marks.clear();
        self.cursor_color = None;
        self.indexed_colors.clear();
    }

    /// Search all rows (scrollback + visible) for a pattern.
    /// Returns a list of (absolute_row, col_start, col_end) matches.
    /// Absolute row 0 is the first scrollback line.
    pub fn search(
        &self,
        query: &str,
        case_sensitive: bool,
        use_regex: bool,
    ) -> Vec<(usize, u16, u16)> {
        if query.is_empty() {
            return Vec::new();
        }

        // Build the regex or prepare the plain query.
        let re = if use_regex {
            let pattern = if case_sensitive {
                query.to_string()
            } else {
                format!("(?i){}", query)
            };
            match regex::Regex::new(&pattern) {
                Ok(r) => Some(r),
                Err(_) => return Vec::new(), // Invalid regex, no results.
            }
        } else {
            None
        };

        let query_lower;
        let plain_query = if !use_regex {
            if case_sensitive {
                query
            } else {
                query_lower = query.to_lowercase();
                &query_lower
            }
        } else {
            "" // Not used in regex mode.
        };

        let mut results = Vec::new();
        let total = self.grid.total_rows();

        for abs_row in 0..total {
            let row = match self.grid.row_at(abs_row) {
                Some(r) => r,
                None => continue,
            };
            // Build the text content for this row.
            let mut text = String::with_capacity(self.cols as usize);
            let mut col_offsets: Vec<u16> = Vec::with_capacity(self.cols as usize);

            for col in 0..row.len() {
                if let Some(cell) = row.cell(col) {
                    if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                        continue;
                    }
                    let start_byte = text.len();
                    let c = cell.c;
                    let ch = if !use_regex && !case_sensitive {
                        c.to_lowercase().next().unwrap_or(c)
                    } else {
                        c
                    };
                    text.push(ch);
                    // Map each byte offset back to the column.
                    let added = text.len() - start_byte;
                    for _ in 0..added {
                        col_offsets.push(col);
                    }
                }
            }

            if let Some(ref re) = re {
                // Regex search.
                for m in re.find_iter(&text) {
                    let abs_byte = m.start();
                    let end_byte = m.end();
                    if abs_byte == end_byte {
                        continue; // Skip zero-length matches.
                    }
                    let col_start = col_offsets.get(abs_byte).copied().unwrap_or(0);
                    let col_end = col_offsets
                        .get(end_byte.saturating_sub(1))
                        .copied()
                        .unwrap_or(col_start)
                        + 1;
                    results.push((abs_row, col_start, col_end));
                }
            } else {
                // Plain text search.
                let mut search_from = 0;
                while let Some(byte_pos) = text[search_from..].find(plain_query) {
                    let abs_byte = search_from + byte_pos;
                    let end_byte = abs_byte + plain_query.len();

                    let col_start = col_offsets.get(abs_byte).copied().unwrap_or(0);
                    let col_end = col_offsets
                        .get(end_byte.saturating_sub(1))
                        .copied()
                        .unwrap_or(col_start)
                        + 1;

                    results.push((abs_row, col_start, col_end));
                    search_from = abs_byte + 1;
                }
            }
        }

        results
    }

    /// Convert an absolute row index to a visible row index, accounting for display offset.
    /// Returns None if the row is not currently visible.
    pub fn abs_row_to_visible(&self, abs_row: usize) -> Option<u16> {
        let scrollback = self.grid.scrollback_len();
        let visible_start = if self.display_offset == 0 {
            scrollback
        } else {
            scrollback - self.display_offset
        };
        let visible_end = visible_start + self.rows as usize;

        if abs_row >= visible_start && abs_row < visible_end {
            Some((abs_row - visible_start) as u16)
        } else {
            None
        }
    }

    /// Detect a URL at the given visible row and column.
    /// Returns the URL string and the column range (start, end) if found.
    pub fn detect_url_at(&self, vis_row: u16, col: u16) -> Option<(String, u16, u16)> {
        let row = self.display_row(vis_row)?;

        // Build the text content for this row and track column offsets.
        let mut text = String::with_capacity(self.cols as usize);
        let mut byte_to_col: Vec<u16> = Vec::with_capacity(self.cols as usize);

        for c in 0..row.len() {
            if let Some(cell) = row.cell(c) {
                if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                    continue;
                }
                let start_byte = text.len();
                text.push(cell.c);
                let added = text.len() - start_byte;
                for _ in 0..added {
                    byte_to_col.push(c);
                }
            }
        }

        // Find all URL-like patterns in the row text.
        let prefixes = ["https://", "http://"];
        for prefix in &prefixes {
            let mut search_from = 0;
            while let Some(start) = text[search_from..].find(prefix) {
                let abs_start = search_from + start;
                // Find the end of the URL (first whitespace or common delimiter).
                let end = text[abs_start..]
                    .find(|c: char| {
                        c.is_whitespace() || matches!(c, '>' | '<' | '"' | '\'' | '|' | ')' | ']')
                    })
                    .map(|e| abs_start + e)
                    .unwrap_or(text.len());

                // Strip trailing punctuation that's likely not part of the URL.
                let mut trimmed_end = end;
                while trimmed_end > abs_start {
                    let last = text.as_bytes()[trimmed_end - 1];
                    if matches!(last, b'.' | b',' | b';' | b':' | b'!' | b'?') {
                        trimmed_end -= 1;
                    } else {
                        break;
                    }
                }

                let col_start = byte_to_col.get(abs_start).copied().unwrap_or(0);
                let col_end = byte_to_col
                    .get(trimmed_end.saturating_sub(1))
                    .copied()
                    .unwrap_or(col_start)
                    + 1;

                // Check if the requested column falls within this URL.
                if col >= col_start && col < col_end {
                    let url = text[abs_start..trimmed_end].to_string();
                    return Some((url, col_start, col_end));
                }

                search_from = abs_start + 1;
            }
        }

        None
    }

    /// Scroll the display so that the given absolute row is visible.
    pub fn scroll_to_abs_row(&mut self, abs_row: usize) {
        let total = self.grid.total_rows();

        // The visible area starts at (total - visible_rows - display_offset).
        // We want abs_row to be visible, ideally centered.
        let half_screen = self.rows as usize / 2;
        let visible_start = abs_row.saturating_sub(half_screen);
        let max_start = total.saturating_sub(self.rows as usize);
        let clamped_start = visible_start.min(max_start);

        self.display_offset = total
            .saturating_sub(self.rows as usize)
            .saturating_sub(clamped_start);
    }

    /// Resize the terminal.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        // Track cursor through reflow on the main grid.
        let old_sb = self.grid.scrollback_len();
        let track_abs = old_sb + self.cursor.row as usize;
        let (new_abs, new_col) = self
            .grid
            .resize_tracking(cols, rows, track_abs, self.cursor.col);

        // Alt grid doesn't need cursor tracking (apps redraw on resize).
        self.alt_grid.resize(cols, rows);

        self.cols = cols;
        self.rows = rows;
        self.content_generation += 1;

        // Update cursor from reflow result.
        let new_sb = self.grid.scrollback_len();
        let new_row = new_abs.saturating_sub(new_sb);
        self.cursor.row = (new_row as u16).min(rows.saturating_sub(1));
        self.cursor.col = new_col.min(cols.saturating_sub(1));

        // Rebuild tab stops.
        self.tab_stops = vec![false; cols as usize];
        for i in (0..cols as usize).step_by(8) {
            self.tab_stops[i] = true;
        }
    }
}

/// DEC Special Graphics character set (charset '0').
/// Maps ASCII 0x60–0x7E to box-drawing and symbol Unicode characters.
fn dec_special_graphics(c: char) -> char {
    match c {
        '`' => '\u{25C6}', // ◆
        'a' => '\u{2592}', // ▒
        'b' => '\u{2409}', // ␉ (HT)
        'c' => '\u{240C}', // ␌ (FF)
        'd' => '\u{240D}', // ␍ (CR)
        'e' => '\u{240A}', // ␊ (LF)
        'f' => '\u{00B0}', // °
        'g' => '\u{00B1}', // ±
        'h' => '\u{2424}', // ␤ (NL)
        'i' => '\u{240B}', // ␋ (VT)
        'j' => '\u{2518}', // ┘
        'k' => '\u{2510}', // ┐
        'l' => '\u{250C}', // ┌
        'm' => '\u{2514}', // └
        'n' => '\u{253C}', // ┼
        'o' => '\u{23BA}', // ⎺ (scan 1)
        'p' => '\u{23BB}', // ⎻ (scan 3)
        'q' => '\u{2500}', // ─
        'r' => '\u{23BC}', // ⎼ (scan 7)
        's' => '\u{23BD}', // ⎽ (scan 9)
        't' => '\u{251C}', // ├
        'u' => '\u{2524}', // ┤
        'v' => '\u{2534}', // ┴
        'w' => '\u{252C}', // ┬
        'x' => '\u{2502}', // │
        'y' => '\u{2264}', // ≤
        'z' => '\u{2265}', // ≥
        '{' => '\u{03C0}', // π
        '|' => '\u{2260}', // ≠
        '}' => '\u{00A3}', // £
        '~' => '\u{00B7}', // ·
        _ => c,            // Pass through unchanged
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use joitty_vt::Parser;

    fn parse_and_process(term: &mut Terminal, input: &[u8]) {
        let mut parser = Parser::new();
        let actions = parser.advance(input);
        term.process(&actions);
    }

    #[test]
    fn test_basic_print() {
        let mut term = Terminal::new(80, 24, 1000);
        parse_and_process(&mut term, b"ABC");

        assert_eq!(term.cursor().col, 3);
        assert_eq!(term.cursor().row, 0);

        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(0).unwrap().c, 'A');
        assert_eq!(row.cell(1).unwrap().c, 'B');
        assert_eq!(row.cell(2).unwrap().c, 'C');
    }

    #[test]
    fn test_newline() {
        let mut term = Terminal::new(80, 24, 1000);
        parse_and_process(&mut term, b"line1\r\nline2");

        assert_eq!(term.cursor().row, 1);
        assert_eq!(term.cursor().col, 5);

        let row0 = term.grid().visible_row(0).unwrap();
        assert_eq!(row0.cell(0).unwrap().c, 'l');

        let row1 = term.grid().visible_row(1).unwrap();
        assert_eq!(row1.cell(0).unwrap().c, 'l');
    }

    #[test]
    fn test_cursor_movement() {
        let mut term = Terminal::new(80, 24, 1000);

        // Move to position (5, 10).
        parse_and_process(&mut term, b"\x1b[6;11H");
        assert_eq!(term.cursor().row, 5);
        assert_eq!(term.cursor().col, 10);

        // Move up 2.
        parse_and_process(&mut term, b"\x1b[2A");
        assert_eq!(term.cursor().row, 3);

        // Move forward 5.
        parse_and_process(&mut term, b"\x1b[5C");
        assert_eq!(term.cursor().col, 15);
    }

    #[test]
    fn test_erase_in_display() {
        let mut term = Terminal::new(10, 5, 0);
        parse_and_process(&mut term, b"ABCDE\r\nFGHIJ\r\nKLMNO");

        // Erase entire display.
        parse_and_process(&mut term, b"\x1b[2J");

        for r in 0..5 {
            let row = term.grid().visible_row(r).unwrap();
            for c in 0..10 {
                assert_eq!(row.cell(c).unwrap().c, ' ');
            }
        }
    }

    #[test]
    fn test_sgr_attributes() {
        let mut term = Terminal::new(80, 24, 1000);

        // Set bold, red foreground.
        parse_and_process(&mut term, b"\x1b[1;31mX");

        let row = term.grid().visible_row(0).unwrap();
        let cell = row.cell(0).unwrap();
        assert_eq!(cell.c, 'X');
        assert!(cell.flags.contains(CellFlags::BOLD));
        assert_eq!(cell.fg, Color::Named(crate::color::NamedColor::Red));
    }

    #[test]
    fn test_scroll_creates_scrollback() {
        let mut term = Terminal::new(80, 3, 100);

        // Fill the screen and overflow.
        parse_and_process(&mut term, b"line1\r\nline2\r\nline3\r\nline4");

        assert!(term.grid().scrollback_len() > 0);
        assert_eq!(term.cursor().row, 2);
    }

    #[test]
    fn test_title_event() {
        let mut term = Terminal::new(80, 24, 0);
        parse_and_process(&mut term, b"\x1b]0;Hello World\x1b\\");

        let events = term.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0], TerminalEvent::SetTitle("Hello World".to_owned()));
    }

    #[test]
    fn test_alt_screen() {
        let mut term = Terminal::new(80, 24, 1000);
        parse_and_process(&mut term, b"main screen");

        // Enter alt screen.
        parse_and_process(&mut term, b"\x1b[?1049h");
        assert!(term.mode().contains(TerminalMode::ALT_SCREEN));

        // Alt screen should be blank.
        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(0).unwrap().c, ' ');

        // Write on alt screen.
        parse_and_process(&mut term, b"alt screen");

        // Leave alt screen.
        parse_and_process(&mut term, b"\x1b[?1049l");
        assert!(!term.mode().contains(TerminalMode::ALT_SCREEN));

        // Main screen content should be restored.
        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(0).unwrap().c, 'm');
    }

    #[test]
    fn test_line_wrap() {
        let mut term = Terminal::new(5, 3, 0);
        // Write 7 chars on a 5-col terminal -> should wrap.
        parse_and_process(&mut term, b"ABCDEFG");

        let row0 = term.grid().visible_row(0).unwrap();
        assert!(row0.wrapped);
        assert_eq!(row0.cell(4).unwrap().c, 'E');

        let row1 = term.grid().visible_row(1).unwrap();
        assert_eq!(row1.cell(0).unwrap().c, 'F');
        assert_eq!(row1.cell(1).unwrap().c, 'G');
    }

    #[test]
    fn test_resize() {
        let mut term = Terminal::new(80, 24, 1000);
        term.resize(120, 40);
        assert_eq!(term.cols(), 120);
        assert_eq!(term.rows(), 40);
    }

    #[test]
    fn test_kitty_keyboard_push_pop() {
        let mut term = Terminal::new(80, 24, 0);
        assert_eq!(term.kitty_keyboard_flags(), 0);
        assert!(!term.mode().contains(TerminalMode::KITTY_KEYBOARD));

        // Push flags=1 (disambiguate).
        parse_and_process(&mut term, b"\x1b[>1u");
        assert_eq!(term.kitty_keyboard_flags(), 1);
        assert!(term.mode().contains(TerminalMode::KITTY_KEYBOARD));

        // Push flags=3 (disambiguate + report event types).
        parse_and_process(&mut term, b"\x1b[>3u");
        assert_eq!(term.kitty_keyboard_flags(), 3);

        // Pop one entry.
        parse_and_process(&mut term, b"\x1b[<1u");
        assert_eq!(term.kitty_keyboard_flags(), 1);
        assert!(term.mode().contains(TerminalMode::KITTY_KEYBOARD));

        // Pop remaining entry.
        parse_and_process(&mut term, b"\x1b[<1u");
        assert_eq!(term.kitty_keyboard_flags(), 0);
        assert!(!term.mode().contains(TerminalMode::KITTY_KEYBOARD));
    }

    #[test]
    fn test_search_basic() {
        let mut term = Terminal::new(20, 5, 0);
        parse_and_process(&mut term, b"hello world\r\nfoo hello bar");

        let matches = term.search("hello", false, false);
        assert_eq!(matches.len(), 2);
        // First match: row 0, cols 0..5
        assert_eq!(matches[0], (0, 0, 5));
        // Second match: row 1, cols 4..9
        assert_eq!(matches[1], (1, 4, 9));
    }

    #[test]
    fn test_search_case_insensitive() {
        let mut term = Terminal::new(20, 5, 0);
        parse_and_process(&mut term, b"Hello HELLO hello");

        let matches = term.search("hello", false, false);
        assert_eq!(matches.len(), 3);
    }

    #[test]
    fn test_detect_url() {
        let mut term = Terminal::new(80, 5, 0);
        parse_and_process(&mut term, b"visit https://example.com/path for info");

        // Click on the URL part.
        let result = term.detect_url_at(0, 10);
        assert!(result.is_some());
        let (url, col_start, col_end) = result.unwrap();
        assert_eq!(url, "https://example.com/path");
        assert_eq!(col_start, 6);
        assert_eq!(col_end, 30);

        // Click outside the URL.
        assert!(term.detect_url_at(0, 0).is_none());
        assert!(term.detect_url_at(0, 35).is_none());
    }

    #[test]
    fn test_detect_url_trailing_punctuation() {
        let mut term = Terminal::new(80, 5, 0);
        parse_and_process(&mut term, b"see https://example.com.");

        let result = term.detect_url_at(0, 10);
        assert!(result.is_some());
        let (url, _, _) = result.unwrap();
        assert_eq!(url, "https://example.com");
    }

    #[test]
    fn test_search_empty_query() {
        let term = Terminal::new(20, 5, 0);
        let matches = term.search("", false, false);
        assert!(matches.is_empty());
    }

    #[test]
    fn test_search_regex() {
        let mut term = Terminal::new(40, 5, 0);
        parse_and_process(
            &mut term,
            b"error: file not found\r\nwarning: deprecated\r\nerror: timeout",
        );

        // Regex matching lines starting with "error".
        let matches = term.search("^error", false, true);
        assert_eq!(matches.len(), 2);
        assert_eq!(matches[0].0, 0); // row 0
        assert_eq!(matches[1].0, 2); // row 2

        // Regex with alternation.
        let matches = term.search("found|timeout", false, true);
        assert_eq!(matches.len(), 2);

        // Invalid regex returns no results.
        let matches = term.search("[invalid", false, true);
        assert!(matches.is_empty());

        // Case-insensitive regex.
        let mut term = Terminal::new(40, 5, 0);
        parse_and_process(&mut term, b"ERROR: fail\r\nerror: fail");
        let matches = term.search("error", false, true);
        assert_eq!(matches.len(), 2);
    }

    #[test]
    fn test_kitty_keyboard_query() {
        let mut term = Terminal::new(80, 24, 0);

        // Query with empty stack (flags=0).
        parse_and_process(&mut term, b"\x1b[?u");
        let events = term.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0], TerminalEvent::KittyKeyboardReport(0));

        // Push flags=5, then query.
        parse_and_process(&mut term, b"\x1b[>5u");
        parse_and_process(&mut term, b"\x1b[?u");
        let events = term.drain_events();
        assert_eq!(events.len(), 1);
        assert_eq!(events[0], TerminalEvent::KittyKeyboardReport(5));
    }

    #[test]
    fn test_tab_stops() {
        let mut term = Terminal::new(40, 5, 0);
        // Default tab stops are at every 8 columns.
        parse_and_process(&mut term, b"A\tB");
        assert_eq!(term.cursor().col, 9); // tab to 8, then 'B' at 9
        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(0).unwrap().c, 'A');
        assert_eq!(row.cell(8).unwrap().c, 'B');
    }

    #[test]
    fn test_scroll_region() {
        let mut term = Terminal::new(10, 5, 0);
        // Set scroll region to rows 2-4 (1-indexed).
        parse_and_process(&mut term, b"\x1b[2;4r");
        // Move to bottom of scroll region and overflow.
        parse_and_process(&mut term, b"\x1b[4;1H"); // row 4, col 1
        parse_and_process(&mut term, b"line4\r\nline5");
        // Row 1 (outside scroll region) should be untouched.
        let row0 = term.grid().visible_row(0).unwrap();
        assert_eq!(row0.cell(0).unwrap().c, ' ');
    }

    #[test]
    fn test_insert_delete_chars() {
        let mut term = Terminal::new(10, 3, 0);
        parse_and_process(&mut term, b"ABCDE");
        // Move to col 2, insert 2 chars.
        parse_and_process(&mut term, b"\x1b[1;3H"); // col 3 (0-indexed: 2)
        parse_and_process(&mut term, b"\x1b[2@"); // ICH: insert 2 blanks
        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(0).unwrap().c, 'A');
        assert_eq!(row.cell(1).unwrap().c, 'B');
        assert_eq!(row.cell(2).unwrap().c, ' ');
        assert_eq!(row.cell(3).unwrap().c, ' ');
        assert_eq!(row.cell(4).unwrap().c, 'C');
    }

    #[test]
    fn test_delete_chars() {
        let mut term = Terminal::new(10, 3, 0);
        parse_and_process(&mut term, b"ABCDE");
        // Move to col 1, delete 2 chars.
        parse_and_process(&mut term, b"\x1b[1;2H"); // col 2 (0-indexed: 1)
        parse_and_process(&mut term, b"\x1b[2P"); // DCH: delete 2 chars
        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(0).unwrap().c, 'A');
        assert_eq!(row.cell(1).unwrap().c, 'D');
        assert_eq!(row.cell(2).unwrap().c, 'E');
        assert_eq!(row.cell(3).unwrap().c, ' ');
    }

    #[test]
    fn test_save_restore_cursor() {
        let mut term = Terminal::new(80, 24, 0);
        parse_and_process(&mut term, b"\x1b[5;10H"); // row 5, col 10 (0-indexed: 4, 9)
        parse_and_process(&mut term, b"\x1b7"); // save
        parse_and_process(&mut term, b"\x1b[1;1H"); // move to origin
        assert_eq!(term.cursor().row, 0);
        assert_eq!(term.cursor().col, 0);
        parse_and_process(&mut term, b"\x1b8"); // restore
        assert_eq!(term.cursor().row, 4);
        assert_eq!(term.cursor().col, 9);
    }

    #[test]
    fn test_erase_in_line() {
        let mut term = Terminal::new(10, 3, 0);
        parse_and_process(&mut term, b"ABCDEFGHIJ");
        parse_and_process(&mut term, b"\x1b[1;6H"); // col 6 (0-indexed: 5)
                                                    // Erase to end of line (EL 0).
        parse_and_process(&mut term, b"\x1b[K");
        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(4).unwrap().c, 'E');
        assert_eq!(row.cell(5).unwrap().c, ' ');
        assert_eq!(row.cell(9).unwrap().c, ' ');
    }

    #[test]
    fn test_cursor_position_report() {
        let mut term = Terminal::new(80, 24, 0);
        parse_and_process(&mut term, b"\x1b[5;10H"); // move to (4, 9) 0-indexed
                                                     // DSR: request cursor position.
        parse_and_process(&mut term, b"\x1b[6n");
        let events = term.drain_events();
        assert!(events
            .iter()
            .any(|e| matches!(e, TerminalEvent::CursorPositionReport { row: 5, col: 10 })));
    }

    #[test]
    fn test_device_attributes() {
        let mut term = Terminal::new(80, 24, 0);
        // DA1.
        parse_and_process(&mut term, b"\x1b[c");
        let events = term.drain_events();
        assert!(events
            .iter()
            .any(|e| matches!(e, TerminalEvent::DeviceAttributesReport)));
    }

    #[test]
    fn test_bracketed_paste_mode() {
        let mut term = Terminal::new(80, 24, 0);
        assert!(!term.mode().contains(TerminalMode::BRACKETED_PASTE));

        // Enable bracketed paste.
        parse_and_process(&mut term, b"\x1b[?2004h");
        assert!(term.mode().contains(TerminalMode::BRACKETED_PASTE));

        // Disable bracketed paste.
        parse_and_process(&mut term, b"\x1b[?2004l");
        assert!(!term.mode().contains(TerminalMode::BRACKETED_PASTE));
    }

    #[test]
    fn test_origin_mode() {
        let mut term = Terminal::new(20, 10, 0);
        // Set scroll region rows 3-7 (1-indexed).
        parse_and_process(&mut term, b"\x1b[3;7r");
        // Enable origin mode.
        parse_and_process(&mut term, b"\x1b[?6h");
        // Cursor should be at top-left of scroll region.
        assert_eq!(term.cursor().row, 2); // 0-indexed row 2 = scroll top
        assert_eq!(term.cursor().col, 0);
    }

    #[test]
    fn test_dec_special_graphics() {
        let mut term = Terminal::new(20, 5, 0);
        // Switch to DEC special graphics charset.
        parse_and_process(&mut term, b"\x1b(0");
        // 'q' in DEC graphics = horizontal line (U+2500).
        parse_and_process(&mut term, b"q");
        assert_eq!(
            term.grid().visible_row(0).unwrap().cell(0).unwrap().c,
            '\u{2500}'
        );
        // Switch back to ASCII.
        parse_and_process(&mut term, b"\x1b(B");
        parse_and_process(&mut term, b"q");
        assert_eq!(term.grid().visible_row(0).unwrap().cell(1).unwrap().c, 'q');
    }

    #[test]
    fn test_wide_char_printing() {
        let mut term = Terminal::new(10, 3, 0);
        // Print a CJK character (takes 2 cells).
        parse_and_process(&mut term, b"\xe4\xb8\xad"); // 中 (U+4E2D)
        assert_eq!(term.cursor().col, 2);
        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(0).unwrap().c, '中');
        assert!(row
            .cell(1)
            .unwrap()
            .flags
            .contains(CellFlags::WIDE_CHAR_SPACER));
    }

    #[test]
    fn test_xtgettcap_response() {
        let mut term = Terminal::new(80, 24, 0);
        // Query RGB capability: hex("RGB") = "524742".
        parse_and_process(&mut term, b"\x1bP+q524742\x1b\\");
        let events = term.drain_events();
        assert_eq!(events.len(), 1);
        match &events[0] {
            TerminalEvent::XtgettcapResponse {
                hex_name,
                hex_value,
            } => {
                assert_eq!(hex_name, "524742");
                assert!(hex_value.is_some());
            }
            _ => panic!("Expected XtgettcapResponse"),
        }
    }

    #[test]
    fn test_xtgettcap_unknown() {
        let mut term = Terminal::new(80, 24, 0);
        // Query unknown capability: hex("ZZ") = "5A5A".
        parse_and_process(&mut term, b"\x1bP+q5A5A\x1b\\");
        let events = term.drain_events();
        assert_eq!(events.len(), 1);
        match &events[0] {
            TerminalEvent::XtgettcapResponse {
                hex_name,
                hex_value,
            } => {
                assert_eq!(hex_name, "5A5A");
                assert!(hex_value.is_none());
            }
            _ => panic!("Expected XtgettcapResponse"),
        }
    }

    #[test]
    fn test_decrqss_sgr() {
        let mut term = Terminal::new(80, 24, 0);
        // Set bold.
        parse_and_process(&mut term, b"\x1b[1m");
        // Query SGR via DECRQSS.
        parse_and_process(&mut term, b"\x1bP$qm\x1b\\");
        let events = term.drain_events();
        assert!(events.iter().any(|e| matches!(e,
            TerminalEvent::DecrqssResponse { valid: true, response } if response.contains('1')
        )));
    }

    #[test]
    fn test_reverse_index_at_top() {
        let mut term = Terminal::new(10, 5, 0);
        parse_and_process(&mut term, b"line1\r\nline2\r\nline3");
        // Move to top row.
        parse_and_process(&mut term, b"\x1b[1;1H");
        // Reverse index should scroll content down.
        parse_and_process(&mut term, b"\x1bM");
        assert_eq!(term.cursor().row, 0);
        // First visible row should now be blank.
        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(0).unwrap().c, ' ');
        // "line1" should now be on row 1.
        let row1 = term.grid().visible_row(1).unwrap();
        assert_eq!(row1.cell(0).unwrap().c, 'l');
    }

    #[test]
    fn test_full_reset() {
        let mut term = Terminal::new(20, 5, 0);
        parse_and_process(&mut term, b"some text\x1b[1m\x1b[?2004h");
        assert!(term.mode().contains(TerminalMode::BRACKETED_PASTE));

        // Full reset (RIS).
        parse_and_process(&mut term, b"\x1bc");
        assert_eq!(term.cursor().row, 0);
        assert_eq!(term.cursor().col, 0);
        assert!(!term.mode().contains(TerminalMode::BRACKETED_PASTE));
    }

    #[test]
    fn test_osc_working_directory() {
        let mut term = Terminal::new(80, 24, 0);
        parse_and_process(&mut term, b"\x1b]7;file:///home/user/test\x1b\\");
        let events = term.drain_events();
        assert!(events.iter().any(|e| matches!(e,
            TerminalEvent::SetWorkingDirectory(path) if path.contains("/home/user/test")
        )));
    }

    #[test]
    fn test_selection_text_extraction() {
        use crate::selection::{Selection, SelectionPoint, SelectionType};
        let mut term = Terminal::new(20, 5, 0);
        parse_and_process(&mut term, b"hello world");
        let sel = Selection {
            anchor: SelectionPoint::new(0, 0),
            end: SelectionPoint::new(0, 4),
            selection_type: SelectionType::Normal,
        };
        let text = term.selected_text(&sel);
        assert_eq!(text, "hello");
    }

    #[test]
    fn test_large_scrollback_stress() {
        let mut term = Terminal::new(80, 24, 5000);
        // Write many lines to exercise scrollback.
        for i in 0..1000 {
            let line = format!("line {}\r\n", i);
            parse_and_process(&mut term, line.as_bytes());
        }
        assert!(term.grid().scrollback_len() > 0);
        assert!(term.grid().scrollback_len() <= 5000);
        // Terminal should still be functional.
        parse_and_process(&mut term, b"final line");
        let row = term.grid().visible_row(term.cursor().row as u16).unwrap();
        assert_eq!(row.cell(0).unwrap().c, 'f');
    }

    #[test]
    fn test_resize_preserves_content() {
        let mut term = Terminal::new(20, 5, 100);
        parse_and_process(&mut term, b"ABCDEF");
        term.resize(40, 10);
        // Content should still be present.
        let row = term.grid().visible_row(0).unwrap();
        assert_eq!(row.cell(0).unwrap().c, 'A');
        assert_eq!(row.cell(5).unwrap().c, 'F');
    }

    #[test]
    fn test_display_offset_scrolling() {
        let mut term = Terminal::new(10, 3, 100);
        // Generate scrollback.
        for i in 0..20 {
            let line = format!("line{:02}\r\n", i);
            parse_and_process(&mut term, line.as_bytes());
        }
        let sb = term.grid().scrollback_len();
        assert!(sb > 0);
        // Scroll up into history.
        term.scroll_display_up(5);
        assert_eq!(term.display_offset(), 5);
        // Scroll back down.
        term.scroll_display_down(5);
        assert_eq!(term.display_offset(), 0);
    }
}
