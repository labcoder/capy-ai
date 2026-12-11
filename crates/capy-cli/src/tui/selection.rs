//! In-app mouse-drag text selection and plain-text extraction for the transcript viewport.

use ratatui::buffer::{Buffer, CellDiffOption};
use ratatui::layout::Rect;
use ratatui::style::Style;

/// Active or completed mouse-drag text selection in screen coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextSelection {
    pub anchor: (u16, u16),
    pub cursor: (u16, u16),
    pub dragging: bool,
}

impl TextSelection {
    /// Starts a new drag selection anchored at screen cell `(col, row)`.
    pub const fn start(col: u16, row: u16) -> Self {
        Self {
            anchor: (col, row),
            cursor: (col, row),
            dragging: true,
        }
    }

    /// Returns `(start, end)` ordered by `(row, col)` regardless of drag direction.
    pub const fn normalized(self) -> ((u16, u16), (u16, u16)) {
        if self.anchor.1 < self.cursor.1
            || (self.anchor.1 == self.cursor.1 && self.anchor.0 <= self.cursor.0)
        {
            (self.anchor, self.cursor)
        } else {
            (self.cursor, self.anchor)
        }
    }

    /// Returns `true` when the drag spans at least two distinct cells (not a 0-distance click).
    pub const fn is_non_empty(self) -> bool {
        self.anchor.0 != self.cursor.0 || self.anchor.1 != self.cursor.1
    }

    /// Returns `true` when screen cell `(col, row)` falls inside this selection range.
    pub const fn contains_cell(self, col: u16, row: u16) -> bool {
        if !self.is_non_empty() {
            return false;
        }
        let ((sc, sr), (ec, er)) = self.normalized();
        if sr == er {
            row == sr && col >= sc && col <= ec
        } else if row == sr {
            col >= sc
        } else if row == er {
            col <= ec
        } else {
            row > sr && row < er
        }
    }
}

/// Snapshot of rendered transcript cells for exact plain-text copy extraction.
#[derive(Debug, Clone, Default)]
pub struct RenderedViewport {
    pub area: Rect,
    pub rows: Vec<Vec<String>>,
}

impl RenderedViewport {
    /// Captures the rendered cell symbols inside `area` from `buf`.
    pub fn capture(buf: &Buffer, area: Rect) -> Self {
        let clipped = area.intersection(buf.area);
        let mut rows = Vec::with_capacity(usize::from(clipped.height));
        for y in clipped.y..clipped.bottom() {
            let mut row = Vec::with_capacity(usize::from(clipped.width));
            for x in clipped.x..clipped.right() {
                if let Some(cell) = buf.cell((x, y))
                    && cell.diff_option != CellDiffOption::Skip
                {
                    row.push(cell.symbol().to_owned());
                } else {
                    row.push(String::new());
                }
            }
            rows.push(row);
        }
        Self {
            area: clipped,
            rows,
        }
    }

    /// Clamps screen coordinates `(col, row)` to this viewport, or `None` if empty.
    pub const fn clamp_point(&self, col: u16, row: u16) -> Option<(u16, u16)> {
        if self.area.width == 0 || self.area.height == 0 {
            return None;
        }
        let max_x = self.area.x.saturating_add(self.area.width - 1);
        let max_y = self.area.y.saturating_add(self.area.height - 1);
        let cx = if col < self.area.x {
            self.area.x
        } else if col > max_x {
            max_x
        } else {
            col
        };
        let cy = if row < self.area.y {
            self.area.y
        } else if row > max_y {
            max_y
        } else {
            row
        };
        Some((cx, cy))
    }

    /// Extracts clean plain text for `sel`, trimming right-hand cell padding on each line.
    pub fn extract_text(&self, sel: TextSelection) -> String {
        if !sel.is_non_empty() || self.area.width == 0 || self.area.height == 0 {
            return String::new();
        }
        let ((sc, sr), (ec, er)) = sel.normalized();
        let max_x = self.area.x.saturating_add(self.area.width - 1);
        let max_y = self.area.y.saturating_add(self.area.height - 1);
        if er < self.area.y || sr > max_y {
            return String::new();
        }

        let start_row = sr.max(self.area.y);
        let end_row = er.min(max_y);
        let mut lines = Vec::with_capacity(usize::from(end_row - start_row) + 1);

        for row in start_row..=end_row {
            let row_idx = usize::from(row - self.area.y);
            let Some(cells) = self.rows.get(row_idx) else {
                continue;
            };
            let col_start = if row == sr {
                sc.clamp(self.area.x, max_x)
            } else {
                self.area.x
            };
            let col_end = if row == er {
                ec.clamp(self.area.x, max_x)
            } else {
                max_x
            };
            if col_start > col_end {
                lines.push(String::new());
                continue;
            }
            let x0 = usize::from(col_start - self.area.x);
            let x1 = usize::from(col_end - self.area.x).min(cells.len().saturating_sub(1));
            let mut line = String::new();
            for sym in &cells[x0..=x1] {
                line.push_str(sym);
            }
            lines.push(line.trim_end().to_owned());
        }

        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines.join("\n")
    }
}

/// Applies `style` to every selected cell inside `area`, strictly skipping `excluded_rects`.
pub fn apply_selection_highlight(
    buf: &mut Buffer,
    area: Rect,
    sel: TextSelection,
    excluded_rects: &[Rect],
    style: Style,
) {
    if !sel.is_non_empty() {
        return;
    }
    let clipped = area.intersection(buf.area);
    for y in clipped.y..clipped.bottom() {
        for x in clipped.x..clipped.right() {
            if !sel.contains_cell(x, y) {
                continue;
            }
            if excluded_rects.iter().any(|r| {
                r.width > 0
                    && r.height > 0
                    && x >= r.x
                    && x < r.x.saturating_add(r.width)
                    && y >= r.y
                    && y < r.y.saturating_add(r.height)
            }) {
                continue;
            }
            if let Some(cell) = buf.cell_mut((x, y)) {
                cell.set_style(style);
            }
        }
    }
}

/// Formats a calm status toast summarizing copied text length.
pub fn format_copy_toast(text: &str) -> String {
    let line_count = text.lines().count();
    if text.contains('\n') && line_count > 1 {
        format!("Copied {line_count} lines")
    } else {
        let char_count = text.chars().count();
        if char_count == 1 {
            "Copied 1 char".to_owned()
        } else {
            format!("Copied {char_count} chars")
        }
    }
}
