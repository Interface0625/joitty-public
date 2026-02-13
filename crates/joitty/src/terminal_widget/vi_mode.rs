use joitty_terminal::{Selection, SelectionPoint, SelectionType};

use super::TerminalState;

/// Vi visual mode type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ViVisualMode {
    /// Character-wise visual selection (v).
    Char,
    /// Line-wise visual selection (V).
    Line,
}

/// State for Vi (normal/visual) mode.
pub(crate) struct ViState {
    /// Whether Vi mode is active.
    pub active: bool,
    /// Vi cursor position: absolute row in the grid.
    pub cursor_row: usize,
    /// Vi cursor position: column.
    pub cursor_col: u16,
    /// Visual mode (None = normal mode).
    pub visual: Option<ViVisualMode>,
    /// Visual anchor position (where 'v' or 'V' was pressed).
    pub anchor_row: usize,
    pub anchor_col: u16,
    /// Pending 'g' prefix for gg motion.
    pub pending_g: bool,
    /// Vi search state.
    pub search_query: String,
    /// True = forward search (/), false = backward search (?).
    pub search_forward: bool,
    /// Whether we are currently inputting a search query.
    pub search_active: bool,
}

impl Default for ViState {
    fn default() -> Self {
        Self {
            active: false,
            cursor_row: 0,
            cursor_col: 0,
            visual: None,
            anchor_row: 0,
            anchor_col: 0,
            pending_g: false,
            search_query: String::new(),
            search_forward: true,
            search_active: false,
        }
    }
}

pub(crate) fn vi_ensure_visible(state: &mut TerminalState) {
    let scrollback = state.terminal.grid().scrollback_len();
    let rows = state.terminal.rows() as usize;
    let cursor_row = state.vi.cursor_row;

    let visible_start = if state.terminal.display_offset() == 0 {
        scrollback
    } else {
        scrollback - state.terminal.display_offset()
    };
    let visible_end = visible_start + rows;

    if cursor_row < visible_start {
        // Cursor above viewport: scroll up.
        let new_offset = scrollback.saturating_sub(cursor_row);
        state
            .terminal
            .scroll_display_up(new_offset.saturating_sub(state.terminal.display_offset()));
        state.scroll_pixel_offset = 0.0;
    } else if cursor_row >= visible_end {
        // Cursor below viewport: scroll down so cursor is at the bottom.
        let new_start = cursor_row - rows + 1;
        state.terminal.scroll_to_abs_row(new_start);
        state.scroll_pixel_offset = 0.0;
    }
}

/// Update the Selection from Vi visual mode state.
pub(crate) fn vi_update_selection(state: &mut TerminalState) {
    let visual = state.vi.visual;
    if visual.is_none() {
        return;
    }

    // Convert absolute rows to visible rows.
    let anchor_vis = state.terminal.abs_row_to_visible(state.vi.anchor_row);
    let cursor_vis = state.terminal.abs_row_to_visible(state.vi.cursor_row);

    if let (Some(anchor_row), Some(cursor_row)) = (anchor_vis, cursor_vis) {
        let sel_type = match visual.unwrap() {
            ViVisualMode::Char => SelectionType::Normal,
            ViVisualMode::Line => SelectionType::Line,
        };
        let anchor = SelectionPoint::new(anchor_row, state.vi.anchor_col);
        let end = SelectionPoint::new(cursor_row, state.vi.cursor_col);
        state.selection = Some(Selection {
            anchor,
            end,
            selection_type: sel_type,
        });
    }
}

/// Get the character at an absolute row and column.
pub(crate) fn vi_char_at(state: &TerminalState, abs_row: usize, col: u16) -> char {
    state
        .terminal
        .grid()
        .row_at(abs_row)
        .and_then(|r| r.cell(col))
        .map(|c| c.c)
        .unwrap_or(' ')
}

/// Find first non-blank column on an absolute row.
pub(crate) fn vi_first_nonblank(state: &TerminalState, abs_row: usize) -> u16 {
    let row = match state.terminal.grid().row_at(abs_row) {
        Some(r) => r,
        None => return 0,
    };
    for col in 0..row.len() {
        if let Some(cell) = row.cell(col) {
            if cell.c != ' ' && cell.c != '\t' {
                return col;
            }
        }
    }
    0
}

/// Classify a character for word motion: 0=whitespace, 1=word, 2=punctuation.
pub(crate) fn vi_char_class(c: char) -> u8 {
    if c.is_whitespace() || c == '\0' {
        0
    } else if c.is_alphanumeric() || c == '_' {
        1
    } else {
        2
    }
}

/// Move forward to the start of the next word.
pub(crate) fn vi_word_forward(state: &TerminalState, row: usize, col: u16) -> (usize, u16) {
    let total = state.terminal.grid().total_rows();
    let cols = state.terminal.cols();
    let mut r = row;
    let mut c = col;

    let start_class = vi_char_class(vi_char_at(state, r, c));

    // Skip current word (same class).
    while r < total {
        let ch = vi_char_at(state, r, c);
        if vi_char_class(ch) != start_class {
            break;
        }
        c += 1;
        if c >= cols {
            c = 0;
            r += 1;
        }
    }

    // Skip whitespace.
    while r < total {
        let ch = vi_char_at(state, r, c);
        if !ch.is_whitespace() {
            break;
        }
        c += 1;
        if c >= cols {
            c = 0;
            r += 1;
        }
    }

    if r >= total {
        r = total.saturating_sub(1);
        c = cols.saturating_sub(1);
    }
    (r, c)
}

/// Move backward to the start of the previous word.
pub(crate) fn vi_word_backward(state: &TerminalState, row: usize, col: u16) -> (usize, u16) {
    let cols = state.terminal.cols();
    let mut r = row;
    let mut c = col;

    // Move back one position.
    if c == 0 {
        if r == 0 {
            return (0, 0);
        }
        r -= 1;
        c = cols.saturating_sub(1);
    } else {
        c -= 1;
    }

    // Skip whitespace backwards.
    loop {
        let ch = vi_char_at(state, r, c);
        if !ch.is_whitespace() {
            break;
        }
        if c == 0 {
            if r == 0 {
                return (0, 0);
            }
            r -= 1;
            c = cols.saturating_sub(1);
        } else {
            c -= 1;
        }
    }

    // Now on a non-whitespace char. Find the start of this word.
    let word_class = vi_char_class(vi_char_at(state, r, c));
    loop {
        if c == 0 {
            if r == 0 {
                return (0, 0);
            }
            // Check previous row's last char.
            let prev_ch = vi_char_at(state, r - 1, cols.saturating_sub(1));
            if vi_char_class(prev_ch) != word_class {
                break;
            }
            r -= 1;
            c = cols.saturating_sub(1);
        } else {
            let prev_ch = vi_char_at(state, r, c - 1);
            if vi_char_class(prev_ch) != word_class {
                break;
            }
            c -= 1;
        }
    }

    (r, c)
}

/// Move forward to the end of the current/next word.
pub(crate) fn vi_word_end(state: &TerminalState, row: usize, col: u16) -> (usize, u16) {
    let total = state.terminal.grid().total_rows();
    let cols = state.terminal.cols();
    let mut r = row;
    let mut c = col;

    // Move forward one position.
    c += 1;
    if c >= cols {
        c = 0;
        r += 1;
    }
    if r >= total {
        return (total.saturating_sub(1), cols.saturating_sub(1));
    }

    // Skip whitespace.
    while r < total {
        let ch = vi_char_at(state, r, c);
        if !ch.is_whitespace() {
            break;
        }
        c += 1;
        if c >= cols {
            c = 0;
            r += 1;
        }
    }
    if r >= total {
        return (total.saturating_sub(1), cols.saturating_sub(1));
    }

    // Find end of this word.
    let word_class = vi_char_class(vi_char_at(state, r, c));
    loop {
        let next_c = c + 1;
        if next_c >= cols {
            // Check next row.
            if r + 1 >= total {
                break;
            }
            let next_ch = vi_char_at(state, r + 1, 0);
            if vi_char_class(next_ch) != word_class {
                break;
            }
            r += 1;
            c = 0;
        } else {
            let next_ch = vi_char_at(state, r, next_c);
            if vi_char_class(next_ch) != word_class {
                break;
            }
            c = next_c;
        }
    }

    (r, c)
}

/// Find the matching bracket for the character at the given position.
/// Supports: () [] {} <> and their closing counterparts.
pub(crate) fn vi_find_matching_bracket(
    state: &TerminalState,
    row: usize,
    col: u16,
) -> Option<(usize, u16)> {
    let ch = vi_char_at(state, row, col);

    let (target, forward) = match ch {
        '(' => (')', true),
        '[' => (']', true),
        '{' => ('}', true),
        '<' => ('>', true),
        ')' => ('(', false),
        ']' => ('[', false),
        '}' => ('{', false),
        '>' => ('<', false),
        _ => return None,
    };

    let total = state.terminal.grid().total_rows();
    let cols = state.terminal.cols();
    let mut depth = 1i32;
    let mut r = row;
    let mut c = col;

    loop {
        if forward {
            c += 1;
            if c >= cols {
                c = 0;
                r += 1;
            }
            if r >= total {
                return None;
            }
        } else if c == 0 {
            if r == 0 {
                return None;
            }
            r -= 1;
            c = cols - 1;
        } else {
            c -= 1;
        }

        let scan_ch = vi_char_at(state, r, c);
        if scan_ch == ch {
            depth += 1;
        } else if scan_ch == target {
            depth -= 1;
            if depth == 0 {
                return Some((r, c));
            }
        }
    }
}

/// Jump to the next search match from the Vi cursor position.
pub(crate) fn vi_jump_to_search(state: &mut TerminalState) {
    if state.vi.search_query.is_empty() {
        return;
    }

    let matches = state.terminal.search(&state.vi.search_query, false, false);
    if matches.is_empty() {
        return;
    }

    let cursor_row = state.vi.cursor_row;
    let cursor_col = state.vi.cursor_col;

    if state.vi.search_forward {
        // Find first match after cursor.
        if let Some(&(abs_row, col_start, _)) = matches
            .iter()
            .find(|&&(r, c, _)| r > cursor_row || (r == cursor_row && c > cursor_col))
        {
            state.vi.cursor_row = abs_row;
            state.vi.cursor_col = col_start;
        } else {
            // Wrap around to first match.
            let (abs_row, col_start, _) = matches[0];
            state.vi.cursor_row = abs_row;
            state.vi.cursor_col = col_start;
        }
    } else {
        // Find last match before cursor.
        if let Some(&(abs_row, col_start, _)) = matches
            .iter()
            .rev()
            .find(|&&(r, c, _)| r < cursor_row || (r == cursor_row && c < cursor_col))
        {
            state.vi.cursor_row = abs_row;
            state.vi.cursor_col = col_start;
        } else {
            // Wrap around to last match.
            let (abs_row, col_start, _) = matches[matches.len() - 1];
            state.vi.cursor_row = abs_row;
            state.vi.cursor_col = col_start;
        }
    }

    vi_ensure_visible(state);
    vi_update_selection(state);
}
