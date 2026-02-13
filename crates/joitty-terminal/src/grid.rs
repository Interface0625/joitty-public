use std::collections::VecDeque;

use crate::cell::Cell;

/// Returns the display width of a character (1 or 2 for wide CJK chars).
fn unicode_width(c: char) -> u16 {
    unicode_width::UnicodeWidthChar::width(c).unwrap_or(0) as u16
}

/// A row in the terminal grid.
#[derive(Debug, Clone)]
pub struct Row {
    cells: Vec<Cell>,
    /// True if this row wraps to the next (no explicit newline).
    pub wrapped: bool,
    /// True if this row has been modified since the last frame.
    pub dirty: bool,
}

impl Row {
    pub fn new(cols: u16) -> Self {
        Self {
            cells: vec![Cell::default(); cols as usize],
            wrapped: false,
            dirty: true,
        }
    }

    /// Create a new row filled with a template cell (for BCE).
    pub fn new_with_template(cols: u16, template: &Cell) -> Self {
        Self {
            cells: vec![template.clone(); cols as usize],
            wrapped: false,
            dirty: true,
        }
    }

    /// Get an immutable slice of all cells in this row.
    pub fn cells(&self) -> &[Cell] {
        &self.cells
    }

    pub fn len(&self) -> u16 {
        self.cells.len() as u16
    }

    pub fn reset(&mut self, cols: u16) {
        self.cells.clear();
        self.cells.resize(cols as usize, Cell::default());
        self.wrapped = false;
        self.dirty = true;
    }

    /// Reset all cells using a template (for BCE — Background Color Erase).
    pub fn reset_with_template(&mut self, cols: u16, template: &Cell) {
        self.cells.clear();
        self.cells.resize(cols as usize, template.clone());
        self.wrapped = false;
        self.dirty = true;
    }

    pub fn resize(&mut self, cols: u16) {
        self.cells.resize(cols as usize, Cell::default());
        self.dirty = true;
    }

    /// Get an immutable reference to a cell.
    pub fn cell(&self, col: u16) -> Option<&Cell> {
        self.cells.get(col as usize)
    }

    /// Get a mutable reference to a cell.
    pub fn cell_mut(&mut self, col: u16) -> Option<&mut Cell> {
        self.dirty = true;
        self.cells.get_mut(col as usize)
    }

    /// Clear cells from `start` to `end` (exclusive).
    pub fn clear_range(&mut self, start: u16, end: u16) {
        self.dirty = true;
        for col in start..end.min(self.len()) {
            if let Some(cell) = self.cells.get_mut(col as usize) {
                cell.reset();
            }
        }
    }

    /// Clear cells using a template (for BCE).
    pub fn clear_range_with_template(&mut self, start: u16, end: u16, template: &Cell) {
        self.dirty = true;
        for col in start..end.min(self.len()) {
            if let Some(cell) = self.cells.get_mut(col as usize) {
                *cell = template.clone();
            }
        }
    }

    /// Insert `n` blank cells at `col`, shifting existing cells right.
    /// Cells that go past the end of the row are lost.
    pub fn insert_blank(&mut self, col: u16, n: u16) {
        self.dirty = true;
        let col = col as usize;
        let n = n as usize;
        let len = self.cells.len();
        if col >= len {
            return;
        }
        // Remove cells from the end to make room.
        let remove_end = len;
        let remove_start = len.saturating_sub(n);
        self.cells.drain(remove_start..remove_end);
        // Insert blanks at col.
        let blanks: Vec<Cell> = vec![Cell::default(); n.min(len - col)];
        let insert_at = col.min(self.cells.len());
        self.cells.splice(insert_at..insert_at, blanks);
        // Ensure length is correct.
        self.cells.resize(len, Cell::default());
    }

    /// Delete `n` cells at `col`, shifting remaining cells left.
    /// Blank cells fill in from the right.
    pub fn delete_chars(&mut self, col: u16, n: u16) {
        self.dirty = true;
        let col = col as usize;
        let n = n as usize;
        let len = self.cells.len();
        if col >= len {
            return;
        }
        let end = (col + n).min(len);
        self.cells.drain(col..end);
        self.cells.resize(len, Cell::default());
    }
}

impl Row {
    /// Estimate the heap memory used by this row in bytes.
    pub fn estimated_bytes(&self) -> usize {
        use std::mem::size_of;
        // Vec<Cell> backing storage.
        let cell_bytes = self.cells.capacity() * size_of::<Cell>();
        // Heap allocations inside cells (combining chars, hyperlinks).
        let extra: usize = self
            .cells
            .iter()
            .map(|c| {
                let comb = c
                    .combining
                    .as_ref()
                    .map_or(0, |b| b.len() * size_of::<char>());
                let link = c.hyperlink.as_ref().map_or(0, |s| s.len());
                comb + link
            })
            .sum();
        cell_bytes + extra
    }
}

/// The terminal grid with visible area and scrollback.
///
/// Uses `VecDeque` for O(1) push_back / pop_front during scrolling.
#[derive(Debug)]
pub struct Grid {
    /// All rows: scrollback (front) + visible (back).
    rows: VecDeque<Row>,
    /// Number of visible columns.
    cols: u16,
    /// Number of visible rows.
    visible_rows: u16,
    /// Maximum scrollback lines.
    max_scrollback: usize,
    /// Maximum scrollback memory in bytes (0 = no byte limit).
    max_scrollback_bytes: usize,
    /// Scroll region top (0-indexed, inclusive).
    scroll_top: u16,
    /// Scroll region bottom (0-indexed, inclusive).
    scroll_bottom: u16,
}

impl Grid {
    pub fn new(cols: u16, rows: u16, max_scrollback: usize) -> Self {
        let mut deque = VecDeque::with_capacity(rows as usize + max_scrollback.min(1024));
        for _ in 0..rows {
            deque.push_back(Row::new(cols));
        }
        Self {
            rows: deque,
            cols,
            visible_rows: rows,
            max_scrollback,
            max_scrollback_bytes: 0,
            scroll_top: 0,
            scroll_bottom: rows.saturating_sub(1),
        }
    }

    /// Set the maximum scrollback memory limit in bytes (0 = no byte limit).
    pub fn set_max_scrollback_bytes(&mut self, bytes: usize) {
        self.max_scrollback_bytes = bytes;
    }

    pub fn cols(&self) -> u16 {
        self.cols
    }

    /// Access all rows (scrollback + visible) as a contiguous slice.
    ///
    /// This may rearrange the internal ring buffer on first call, but
    /// subsequent calls are O(1) as long as rows are only added at the
    /// back and removed from the front (which is the normal scroll pattern).
    pub fn rows(&mut self) -> &[Row] {
        self.rows.make_contiguous()
    }

    /// Access all rows as a contiguous slice (immutable version).
    ///
    /// Returns the two slices of the ring buffer. Callers that need a
    /// single contiguous slice should use the `&mut self` version.
    pub fn rows_slices(&self) -> (&[Row], &[Row]) {
        self.rows.as_slices()
    }

    pub fn visible_rows(&self) -> u16 {
        self.visible_rows
    }

    pub fn scroll_top(&self) -> u16 {
        self.scroll_top
    }

    pub fn scroll_bottom(&self) -> u16 {
        self.scroll_bottom
    }

    /// Total number of rows including scrollback.
    pub fn total_rows(&self) -> usize {
        self.rows.len()
    }

    /// Number of scrollback lines.
    pub fn scrollback_len(&self) -> usize {
        self.rows.len().saturating_sub(self.visible_rows as usize)
    }

    /// Set the scroll region. Both values are 0-indexed and inclusive.
    pub fn set_scroll_region(&mut self, top: u16, bottom: u16) {
        let bottom = if bottom == 0 || bottom >= self.visible_rows {
            self.visible_rows - 1
        } else {
            bottom
        };
        let top = top.min(bottom.saturating_sub(1));
        self.scroll_top = top;
        self.scroll_bottom = bottom;
    }

    /// Reset scroll region to the full visible area.
    pub fn reset_scroll_region(&mut self) {
        self.scroll_top = 0;
        self.scroll_bottom = self.visible_rows.saturating_sub(1);
    }

    /// Get a reference to any row by absolute index.
    pub fn row_at(&self, idx: usize) -> Option<&Row> {
        self.rows.get(idx)
    }

    /// Get a reference to a visible row (0 = top of visible area).
    pub fn visible_row(&self, row: u16) -> Option<&Row> {
        let idx = self.scrollback_len() + row as usize;
        self.rows.get(idx)
    }

    /// Get a mutable reference to a visible row.
    pub fn visible_row_mut(&mut self, row: u16) -> Option<&mut Row> {
        let idx = self.scrollback_len() + row as usize;
        self.rows.get_mut(idx)
    }

    /// Scroll the scroll region up by `n` lines.
    /// Lines scrolled off the top go to scrollback (if at full screen region).
    /// New blank lines use the given BCE template.
    pub fn scroll_up_with_template(&mut self, n: u16, template: &Cell) {
        for _ in 0..n {
            self.scroll_up_one(template);
        }
    }

    /// Scroll up without BCE (uses default blank cells).
    pub fn scroll_up(&mut self, n: u16) {
        let blank = Cell::default();
        self.scroll_up_with_template(n, &blank);
    }

    fn scroll_up_one(&mut self, template: &Cell) {
        let sb = self.scrollback_len();
        let top_abs = sb + self.scroll_top as usize;
        let bottom_abs = sb + self.scroll_bottom as usize;

        if top_abs > self.rows.len() || bottom_abs >= self.rows.len() {
            return;
        }

        // If scroll region is the entire visible area, the top line goes to scrollback.
        if self.scroll_top == 0 && self.scroll_bottom == self.visible_rows - 1 {
            // O(1): push new blank line at the back.
            self.rows
                .push_back(Row::new_with_template(self.cols, template));
            // Trim scrollback if over limit.
            self.trim_scrollback();
        } else {
            // Scroll region: rotate the region slice so the top line moves to the bottom,
            // then overwrite the bottom line with a blank row.
            // This avoids O(n) remove+insert on the entire deque.
            let region_start = top_abs;
            let region_end = bottom_abs + 1;
            // make_contiguous so we can use slice rotate
            self.rows.make_contiguous();
            let slice = self.rows.as_mut_slices().0;
            slice[region_start..region_end].rotate_left(1);
            // Overwrite the last row in the region (was the old top) with a blank.
            slice[region_end - 1] = Row::new_with_template(self.cols, template);
        }
    }

    /// Scroll the scroll region down by `n` lines.
    /// New blank lines use the given BCE template.
    pub fn scroll_down_with_template(&mut self, n: u16, template: &Cell) {
        for _ in 0..n {
            self.scroll_down_one(template);
        }
    }

    /// Scroll down without BCE (uses default blank cells).
    pub fn scroll_down(&mut self, n: u16) {
        let blank = Cell::default();
        self.scroll_down_with_template(n, &blank);
    }

    fn scroll_down_one(&mut self, template: &Cell) {
        let sb = self.scrollback_len();
        let top_abs = sb + self.scroll_top as usize;
        let bottom_abs = sb + self.scroll_bottom as usize;

        if bottom_abs >= self.rows.len() {
            return;
        }

        // Rotate the region right: the bottom line is discarded (overwritten),
        // and a blank line appears at the top.
        let region_start = top_abs;
        let region_end = bottom_abs + 1;
        self.rows.make_contiguous();
        let slice = self.rows.as_mut_slices().0;
        slice[region_start..region_end].rotate_right(1);
        // Overwrite the first row in the region (was the old bottom) with a blank.
        slice[region_start] = Row::new_with_template(self.cols, template);
    }

    /// Insert `n` blank lines at the given row, pushing lines down.
    /// Lines pushed past the scroll bottom are lost.
    /// New blank lines use the given BCE template.
    pub fn insert_lines(&mut self, row: u16, n: u16, template: &Cell) {
        let sb = self.scrollback_len();
        let row_abs = sb + row as usize;
        let region_end = sb + self.scroll_bottom as usize + 1;

        if row_abs >= region_end {
            return;
        }

        let n = (n as usize).min(region_end - row_abs);
        self.rows.make_contiguous();
        let slice = self.rows.as_mut_slices().0;

        // Rotate the sub-region [row_abs..region_end] right by n,
        // then overwrite the first n rows with blanks.
        slice[row_abs..region_end].rotate_right(n);
        for i in 0..n {
            slice[row_abs + i] = Row::new_with_template(self.cols, template);
        }
    }

    /// Delete `n` lines at the given row, pulling lines up.
    /// Blank lines fill in at the scroll bottom.
    /// New blank lines use the given BCE template.
    pub fn delete_lines(&mut self, row: u16, n: u16, template: &Cell) {
        let sb = self.scrollback_len();
        let row_abs = sb + row as usize;
        let region_end = sb + self.scroll_bottom as usize + 1;

        if row_abs >= region_end {
            return;
        }

        let n = (n as usize).min(region_end - row_abs);
        self.rows.make_contiguous();
        let slice = self.rows.as_mut_slices().0;

        // Rotate left by n, then overwrite the last n rows with blanks.
        slice[row_abs..region_end].rotate_left(n);
        for i in 0..n {
            slice[region_end - 1 - i] = Row::new_with_template(self.cols, template);
        }
    }

    /// Resize the grid to new dimensions with text reflow.
    ///
    /// When columns change, wrapped lines are merged into logical lines and
    /// re-wrapped at the new width. Returns the new absolute row for a
    /// tracked cursor position (pass old `scrollback_len + cursor_row` and
    /// `cursor_col`; get back new absolute row and column).
    pub fn resize(&mut self, cols: u16, rows: u16) -> (usize, u16) {
        self.resize_tracking(cols, rows, 0, 0)
    }

    /// Resize with cursor position tracking.
    /// `track_abs_row` and `track_col` identify the cursor to follow through reflow.
    /// Returns `(new_abs_row, new_col)`.
    pub fn resize_tracking(
        &mut self,
        cols: u16,
        rows: u16,
        track_abs_row: usize,
        track_col: u16,
    ) -> (usize, u16) {
        let old_cols = self.cols;

        if old_cols == cols {
            // Column count unchanged — just adjust row count.
            let current_visible = self.visible_rows as usize;
            if (rows as usize) > current_visible {
                let to_add = rows as usize - current_visible;
                for _ in 0..to_add {
                    self.rows.push_back(Row::new(cols));
                }
            } else if (rows as usize) < current_visible {
                let to_remove = current_visible - rows as usize;
                for _ in 0..to_remove {
                    if self.rows.len() > rows as usize {
                        self.rows.pop_back();
                    }
                }
            }
            self.visible_rows = rows;
            self.reset_scroll_region();
            self.trim_scrollback();
            return (
                track_abs_row.min(self.rows.len().saturating_sub(1)),
                track_col.min(cols.saturating_sub(1)),
            );
        }

        // --- Text reflow: merge wrapped logical lines, re-wrap at new width ---

        use crate::cell::CellFlags;

        // Step 1: Extract logical lines. Each logical line is a Vec<Cell> built
        // by concatenating consecutive rows where the predecessor has wrapped=true.
        // We strip trailing empty cells from the last physical row of each logical line.
        let total = self.rows.len();
        let mut logical_lines: Vec<(Vec<Cell>, bool)> = Vec::new(); // (cells, was_in_scrollback)
                                                                    // Track cursor: convert to linear offset within its logical line.
        let mut tracked_logical_line = 0usize;
        let mut tracked_linear_offset = 0usize;
        let mut found_cursor = false;

        let old_scrollback = self.scrollback_len();

        let mut i = 0;
        while i < total {
            let mut line_cells: Vec<Cell> = Vec::new();
            let logical_line_idx = logical_lines.len();
            let first_row_of_line = i;

            loop {
                let row = &self.rows[i];
                let row_start = line_cells.len();

                // Track cursor position.
                if i == track_abs_row && !found_cursor {
                    tracked_logical_line = logical_line_idx;
                    tracked_linear_offset = row_start + track_col as usize;
                    found_cursor = true;
                }

                line_cells.extend_from_slice(row.cells());
                let was_wrapped = row.wrapped;
                i += 1;
                if !was_wrapped || i >= total {
                    break;
                }
            }

            // Strip trailing empty cells from the logical line (they're just padding).
            while line_cells.last().is_some_and(|c| c.is_empty()) {
                line_cells.pop();
            }

            // Clamp cursor if it was on trailing whitespace we just stripped.
            if found_cursor
                && tracked_logical_line == logical_line_idx
                && tracked_linear_offset > line_cells.len()
            {
                tracked_linear_offset = line_cells.len();
            }

            let in_scrollback = first_row_of_line < old_scrollback;
            logical_lines.push((line_cells, in_scrollback));
        }

        // Step 2: Re-wrap each logical line at the new column width.
        let mut new_rows: VecDeque<Row> = VecDeque::new();
        let mut new_tracked_abs = 0usize;
        let mut new_tracked_col = 0u16;

        for (line_idx, (cells, _in_scrollback)) in logical_lines.iter().enumerate() {
            if cells.is_empty() {
                // Empty logical line → single blank row.
                if line_idx == tracked_logical_line {
                    new_tracked_abs = new_rows.len();
                    new_tracked_col = 0;
                }
                new_rows.push_back(Row::new(cols));
                continue;
            }

            let mut col = 0u16;
            let mut row_cells: Vec<Cell> = Vec::with_capacity(cols as usize);

            for (cell_idx, cell) in cells.iter().enumerate() {
                // Skip wide-char spacers (they'll be re-added).
                if cell.flags.contains(CellFlags::WIDE_CHAR_SPACER) {
                    // Track cursor on spacer cell.
                    if line_idx == tracked_logical_line && cell_idx == tracked_linear_offset {
                        new_tracked_abs = new_rows.len();
                        new_tracked_col = col.min(cols.saturating_sub(1));
                    }
                    continue;
                }

                let char_width = if unicode_width(cell.c) > 1 {
                    2u16
                } else {
                    1u16
                };

                // Check if this character fits on the current row.
                if col + char_width > cols {
                    // Finish current row (mark as wrapped) and start new one.
                    row_cells.resize(cols as usize, Cell::default());
                    new_rows.push_back(Row {
                        cells: std::mem::replace(&mut row_cells, Vec::with_capacity(cols as usize)),
                        wrapped: true,
                        dirty: true,
                    });
                    col = 0;
                }

                // Track cursor position.
                if line_idx == tracked_logical_line && cell_idx == tracked_linear_offset {
                    new_tracked_abs = new_rows.len();
                    new_tracked_col = col;
                }

                row_cells.push(cell.clone());
                col += 1;

                // Add wide-char spacer.
                if char_width == 2 {
                    let mut spacer = Cell::default();
                    spacer.flags |= CellFlags::WIDE_CHAR_SPACER;
                    row_cells.push(spacer);
                    col += 1;
                }
            }

            // Finish the last row of this logical line (not wrapped).
            row_cells.resize(cols as usize, Cell::default());
            let row = Row {
                cells: row_cells,
                wrapped: false,
                dirty: true,
            };
            new_rows.push_back(row);

            // If cursor was past the end of content, place it at end of last row.
            if line_idx == tracked_logical_line && !found_cursor {
                new_tracked_abs = new_rows.len() - 1;
                new_tracked_col = 0;
            }
        }

        // Step 3: Ensure we have at least `rows` visible rows.
        while new_rows.len() < rows as usize {
            new_rows.push_back(Row::new(cols));
        }

        self.rows = new_rows;
        self.cols = cols;
        self.visible_rows = rows;
        self.reset_scroll_region();
        self.trim_scrollback();

        // Clamp tracked position to valid range.
        let max_abs = self.rows.len().saturating_sub(1);
        new_tracked_abs = new_tracked_abs.min(max_abs);
        new_tracked_col = new_tracked_col.min(cols.saturating_sub(1));

        (new_tracked_abs, new_tracked_col)
    }

    /// Erase all visible cells using BCE template.
    pub fn clear_all_with_template(&mut self, template: &Cell) {
        let sb = self.scrollback_len();
        let cols = self.cols;
        for i in sb..self.rows.len() {
            self.rows[i].reset_with_template(cols, template);
        }
    }

    /// Erase all visible cells.
    pub fn clear_all(&mut self) {
        self.clear_all_with_template(&Cell::default());
    }

    /// Erase from cursor to end of display using BCE template.
    pub fn clear_below_with_template(&mut self, from_row: u16, from_col: u16, template: &Cell) {
        let cols = self.cols;
        // Clear rest of current line.
        if let Some(row) = self.visible_row_mut(from_row) {
            row.clear_range_with_template(from_col, cols, template);
        }
        // Clear all lines below.
        for r in (from_row + 1)..self.visible_rows {
            if let Some(row) = self.visible_row_mut(r) {
                row.reset_with_template(cols, template);
            }
        }
    }

    /// Erase from cursor to end of display.
    pub fn clear_below(&mut self, from_row: u16, from_col: u16) {
        self.clear_below_with_template(from_row, from_col, &Cell::default());
    }

    /// Erase from start of display to cursor using BCE template.
    pub fn clear_above_with_template(&mut self, to_row: u16, to_col: u16, template: &Cell) {
        let cols = self.cols;
        // Clear all lines above.
        for r in 0..to_row {
            if let Some(row) = self.visible_row_mut(r) {
                row.reset_with_template(cols, template);
            }
        }
        // Clear current line up to and including cursor.
        if let Some(row) = self.visible_row_mut(to_row) {
            row.clear_range_with_template(0, to_col + 1, template);
        }
    }

    /// Erase from start of display to cursor.
    pub fn clear_above(&mut self, to_row: u16, to_col: u16) {
        self.clear_above_with_template(to_row, to_col, &Cell::default());
    }

    /// Clear scrollback history.
    pub fn clear_scrollback(&mut self) {
        let sb = self.scrollback_len();
        if sb > 0 {
            // O(sb): drop scrollback rows from the front.
            drop(self.rows.drain(0..sb));
        }
    }

    fn trim_scrollback(&mut self) {
        let sb = self.scrollback_len();
        if sb > self.max_scrollback {
            let excess = sb - self.max_scrollback;
            // O(1) per element: pop from front.
            for _ in 0..excess {
                self.rows.pop_front();
            }
        }

        // Enforce byte limit if configured.
        if self.max_scrollback_bytes > 0 && self.scrollback_len() > 0 {
            let mut total: usize = 0;
            let sb = self.scrollback_len();
            for i in 0..sb {
                total += self.rows[i].estimated_bytes();
            }
            while total > self.max_scrollback_bytes && self.scrollback_len() > 0 {
                total -= self.rows[0].estimated_bytes();
                // O(1): pop from front.
                self.rows.pop_front();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_grid_creation() {
        let grid = Grid::new(80, 24, 1000);
        assert_eq!(grid.cols(), 80);
        assert_eq!(grid.visible_rows(), 24);
        assert_eq!(grid.total_rows(), 24);
        assert_eq!(grid.scrollback_len(), 0);
    }

    #[test]
    fn test_scroll_up_creates_scrollback() {
        let mut grid = Grid::new(80, 24, 1000);
        grid.scroll_up(3);
        assert_eq!(grid.scrollback_len(), 3);
        assert_eq!(grid.total_rows(), 27);
    }

    #[test]
    fn test_scroll_up_trims_scrollback() {
        let mut grid = Grid::new(80, 24, 5);
        grid.scroll_up(10);
        assert_eq!(grid.scrollback_len(), 5);
    }

    #[test]
    fn test_cell_access() {
        let mut grid = Grid::new(80, 24, 1000);
        {
            let row = grid.visible_row_mut(0).unwrap();
            let cell = row.cell_mut(5).unwrap();
            cell.c = 'A';
        }
        let row = grid.visible_row(0).unwrap();
        assert_eq!(row.cell(5).unwrap().c, 'A');
    }

    #[test]
    fn test_resize() {
        let mut grid = Grid::new(80, 24, 1000);
        grid.resize(120, 40);
        assert_eq!(grid.cols(), 120);
        assert_eq!(grid.visible_rows(), 40);
    }

    #[test]
    fn test_scroll_region() {
        let mut grid = Grid::new(80, 24, 1000);
        grid.set_scroll_region(5, 15);
        assert_eq!(grid.scroll_top(), 5);
        assert_eq!(grid.scroll_bottom(), 15);

        // Scroll within region should not create scrollback.
        grid.scroll_up(1);
        assert_eq!(grid.scrollback_len(), 0);
    }

    #[test]
    fn test_insert_delete_lines() {
        let mut grid = Grid::new(80, 24, 1000);
        // Mark row 5.
        grid.visible_row_mut(5).unwrap().cell_mut(0).unwrap().c = 'X';

        // Insert 2 lines at row 5, pushing it down.
        grid.insert_lines(5, 2, &Cell::default());
        assert_eq!(grid.visible_row(5).unwrap().cell(0).unwrap().c, ' ');
        assert_eq!(grid.visible_row(7).unwrap().cell(0).unwrap().c, 'X');
    }
}
