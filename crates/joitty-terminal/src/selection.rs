/// A point in the terminal grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SelectionPoint {
    pub row: u16,
    pub col: u16,
}

impl SelectionPoint {
    pub fn new(row: u16, col: u16) -> Self {
        Self { row, col }
    }
}

impl PartialOrd for SelectionPoint {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for SelectionPoint {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.row.cmp(&other.row).then(self.col.cmp(&other.col))
    }
}

/// Type of text selection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectionType {
    /// Character-level selection (click and drag).
    Normal,
    /// Word-level selection (double-click).
    Word,
    /// Line-level selection (triple-click).
    Line,
}

/// Text selection state.
#[derive(Debug, Clone)]
pub struct Selection {
    /// Starting point of the selection (where the mouse was first pressed).
    pub anchor: SelectionPoint,
    /// Current end point of the selection (follows mouse movement).
    pub end: SelectionPoint,
    /// Type of selection.
    pub selection_type: SelectionType,
}

impl Selection {
    pub fn new(point: SelectionPoint, selection_type: SelectionType) -> Self {
        Self {
            anchor: point,
            end: point,
            selection_type,
        }
    }

    /// Get the normalized start and end points (start <= end).
    pub fn ordered(&self) -> (SelectionPoint, SelectionPoint) {
        if self.anchor <= self.end {
            (self.anchor, self.end)
        } else {
            (self.end, self.anchor)
        }
    }

    /// Check if a cell at (row, col) is within the selection.
    pub fn contains(&self, row: u16, col: u16, cols: u16) -> bool {
        let (start, end) = self.ordered();

        match self.selection_type {
            SelectionType::Normal => {
                if row < start.row || row > end.row {
                    return false;
                }
                if start.row == end.row {
                    col >= start.col && col <= end.col
                } else if row == start.row {
                    col >= start.col
                } else if row == end.row {
                    col <= end.col
                } else {
                    true
                }
            }
            SelectionType::Word => {
                // For word selection, same logic but anchor/end are word-expanded.
                if row < start.row || row > end.row {
                    return false;
                }
                if start.row == end.row {
                    col >= start.col && col <= end.col
                } else if row == start.row {
                    col >= start.col
                } else if row == end.row {
                    col <= end.col
                } else {
                    true
                }
            }
            SelectionType::Line => row >= start.row && row <= end.row && col < cols,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_selection_contains_single_row() {
        let sel = Selection {
            anchor: SelectionPoint::new(2, 5),
            end: SelectionPoint::new(2, 10),
            selection_type: SelectionType::Normal,
        };

        assert!(!sel.contains(2, 4, 80));
        assert!(sel.contains(2, 5, 80));
        assert!(sel.contains(2, 7, 80));
        assert!(sel.contains(2, 10, 80));
        assert!(!sel.contains(2, 11, 80));
        assert!(!sel.contains(1, 7, 80));
        assert!(!sel.contains(3, 7, 80));
    }

    #[test]
    fn test_selection_contains_multi_row() {
        let sel = Selection {
            anchor: SelectionPoint::new(1, 5),
            end: SelectionPoint::new(3, 10),
            selection_type: SelectionType::Normal,
        };

        // Row 1: from col 5 onwards.
        assert!(!sel.contains(1, 4, 80));
        assert!(sel.contains(1, 5, 80));
        assert!(sel.contains(1, 79, 80));

        // Row 2: entire row.
        assert!(sel.contains(2, 0, 80));
        assert!(sel.contains(2, 79, 80));

        // Row 3: up to col 10.
        assert!(sel.contains(3, 0, 80));
        assert!(sel.contains(3, 10, 80));
        assert!(!sel.contains(3, 11, 80));
    }

    #[test]
    fn test_selection_reversed_anchor() {
        // Selection where anchor is after end (dragging upward).
        let sel = Selection {
            anchor: SelectionPoint::new(5, 10),
            end: SelectionPoint::new(3, 2),
            selection_type: SelectionType::Normal,
        };

        assert!(sel.contains(3, 2, 80));
        assert!(sel.contains(4, 40, 80));
        assert!(sel.contains(5, 10, 80));
        assert!(!sel.contains(2, 0, 80));
        assert!(!sel.contains(6, 0, 80));
    }

    #[test]
    fn test_line_selection() {
        let sel = Selection {
            anchor: SelectionPoint::new(2, 0),
            end: SelectionPoint::new(4, 0),
            selection_type: SelectionType::Line,
        };

        assert!(!sel.contains(1, 0, 80));
        assert!(sel.contains(2, 0, 80));
        assert!(sel.contains(3, 40, 80));
        assert!(sel.contains(4, 79, 80));
        assert!(!sel.contains(5, 0, 80));
    }

    #[test]
    fn test_ordered() {
        let sel = Selection {
            anchor: SelectionPoint::new(5, 10),
            end: SelectionPoint::new(2, 3),
            selection_type: SelectionType::Normal,
        };
        let (start, end) = sel.ordered();
        assert_eq!(start, SelectionPoint::new(2, 3));
        assert_eq!(end, SelectionPoint::new(5, 10));
    }
}
