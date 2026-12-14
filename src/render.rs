//! Screen rendering: a cell buffer (character + style) that
//! is compared against the previous frame, emitting only the ANSI
//! sequences needed to update what changed. This avoids flicker
//! and greatly reduces output on slow terminals or over SSH.

use crate::terminal::{move_cursor, HIDE_CURSOR, RESET_STYLE, SHOW_CURSOR};
use crate::theme::{Color, Style};
use crate::unicode_width::{char_width, str_width};

/// A single screen cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cell {
    pub ch: char,
    pub style: Style,
    /// Continuation cell of a wide character (draws nothing).
    pub continuation: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Cell {
            ch: ' ',
            style: Style::default(),
            continuation: false,
        }
    }
}

/// Screen buffer with a fixed width and height.
#[derive(Clone, Debug)]
pub struct ScreenBuffer {
    pub cols: usize,
    pub rows: usize,
    cells: Vec<Cell>,
    background: Color,
}

impl ScreenBuffer {
    pub fn new(cols: usize, rows: usize, background: Color) -> Self {
        let mut buf = ScreenBuffer {
            cols,
            rows,
            cells: vec![Cell::default(); cols * rows],
            background,
        };
        buf.clear(background);
        buf
    }

    pub fn clear(&mut self, background: Color) {
        self.background = background;
        let cell = Cell {
            ch: ' ',
            style: Style {
                bg: Some(background),
                ..Style::default()
            },
            continuation: false,
        };
        for c in self.cells.iter_mut() {
            *c = cell;
        }
    }

    fn idx(&self, col: usize, row: usize) -> Option<usize> {
        if col < self.cols && row < self.rows {
            Some(row * self.cols + col)
        } else {
            None
        }
    }

    pub fn cell(&self, col: usize, row: usize) -> Option<&Cell> {
        self.idx(col, row).map(|i| &self.cells[i])
    }

    /// Writes a character; returns the width it occupies (0, 1, or 2).
    pub fn set_char(&mut self, col: usize, row: usize, ch: char, style: Style) -> usize {
        let width = char_width(ch);
        if width == 0 {
            return 0;
        }
        if let Some(i) = self.idx(col, row) {
            self.cells[i] = Cell {
                ch,
                style,
                continuation: false,
            };
            if width == 2 {
                if let Some(j) = self.idx(col + 1, row) {
                    self.cells[j] = Cell {
                        ch: ' ',
                        style,
                        continuation: true,
                    };
                }
            }
        }
        width
    }

    /// Writes text starting at (col, row), clipping at the right edge.
    /// Returns the final column. Tabs should be expanded by the caller.
    pub fn set_text(&mut self, col: usize, row: usize, text: &str, style: Style) -> usize {
        let mut x = col;
        for ch in text.chars() {
            if x >= self.cols {
                break;
            }
            if ch == '\t' {
                let spaces = 4 - (x % 4);
                for _ in 0..spaces {
                    if x >= self.cols {
                        break;
                    }
                    self.set_char(x, row, ' ', style);
                    x += 1;
                }
                continue;
            }
            if ch.is_control() {
                continue;
            }
            let w = self.set_char(x, row, ch, style);
            x += if w == 0 { 0 } else { w };
        }
        x
    }

    /// Fills a rectangle with a character/style.
    pub fn fill_rect(
        &mut self,
        col: usize,
        row: usize,
        width: usize,
        height: usize,
        ch: char,
        style: Style,
    ) {
        for r in row..(row + height).min(self.rows) {
            for c in col..(col + width).min(self.cols) {
                self.set_char(c, r, ch, style);
            }
        }
    }

    /// Applies a background to part of a row, preserving the text.
    pub fn paint_bg(&mut self, col: usize, row: usize, width: usize, bg: Color) {
        for c in col..(col + width).min(self.cols) {
            if let Some(i) = self.idx(c, row) {
                self.cells[i].style.bg = Some(bg);
            }
        }
    }

    /// Draws a box with rounded borders and an optional title.
    pub fn draw_box(
        &mut self,
        col: usize,
        row: usize,
        width: usize,
        height: usize,
        title: &str,
        style: Style,
    ) {
        if width < 2 || height < 2 {
            return;
        }
        let right = col + width - 1;
        let bottom = row + height - 1;
        self.set_char(col, row, '╭', style);
        self.set_char(right, row, '╮', style);
        self.set_char(col, bottom, '╰', style);
        self.set_char(right, bottom, '╯', style);
        for c in (col + 1)..right {
            self.set_char(c, row, '─', style);
            self.set_char(c, bottom, '─', style);
        }
        for r in (row + 1)..bottom {
            self.set_char(col, r, '│', style);
            self.set_char(right, r, '│', style);
        }
        if !title.is_empty() && width > 6 {
            let label = format!(" {title} ");
            self.set_text(col + 2, row, &label, style);
        }
    }

    /// Vertical scrollbar in the given column.
    pub fn draw_scrollbar(
        &mut self,
        col: usize,
        row: usize,
        height: usize,
        total: usize,
        visible: usize,
        offset: usize,
        style: Style,
        thumb_style: Style,
    ) {
        if height == 0 || total == 0 {
            return;
        }
        for i in 0..height {
            self.set_char(col, row + i, '│', style);
        }
        if total <= visible {
            for i in 0..height {
                self.set_char(col, row + i, '█', thumb_style);
            }
            return;
        }
        let thumb_h = ((visible * height) / total).max(1);
        let max_offset = total - visible;
        let thumb_y = if max_offset == 0 {
            0
        } else {
            (offset.min(max_offset) * (height - thumb_h)) / max_offset
        };
        for i in 0..thumb_h {
            self.set_char(col, row + thumb_y + i, '█', thumb_style);
        }
    }

    /// Generates the ANSI sequences to turn `prev` into this buffer.
    /// If `prev` has a different size, redraws everything.
    pub fn diff_ansi(&self, prev: Option<&ScreenBuffer>) -> String {
        let mut out = String::new();
        out.push_str(HIDE_CURSOR);
        let full = prev
            .map(|p| p.cols != self.cols || p.rows != self.rows)
            .unwrap_or(true);
        if full {
            out.push_str("\x1b[2J");
        }
        let mut current_style: Option<Style> = None;
        for row in 0..self.rows {
            let mut col = 0;
            while col < self.cols {
                let i = row * self.cols + col;
                let cell = &self.cells[i];
                let changed = full
                    || prev
                        .map(|p| p.cells.get(i) != Some(cell))
                        .unwrap_or(true);
                if !changed || cell.continuation {
                    col += 1;
                    continue;
                }
                // Start of a changed run: position the cursor and write
                // consecutive changed cells all at once.
                out.push_str(&move_cursor(row, col));
                while col < self.cols {
                    let i = row * self.cols + col;
                    let cell = &self.cells[i];
                    let changed = full
                        || prev
                            .map(|p| p.cells.get(i) != Some(cell))
                            .unwrap_or(true);
                    if !changed && !cell.continuation {
                        break;
                    }
                    if !cell.continuation {
                        if current_style != Some(cell.style) {
                            out.push_str(RESET_STYLE);
                            out.push_str(&cell.style.to_ansi());
                            current_style = Some(cell.style);
                        }
                        out.push(cell.ch);
                    }
                    col += 1;
                }
            }
        }
        out.push_str(RESET_STYLE);
        out
    }

    /// Positions the visible cursor and shows it.
    pub fn cursor_ansi(row: usize, col: usize) -> String {
        format!("{}{}", move_cursor(row, col), SHOW_CURSOR)
    }
}

/// Truncates text to fit in `width` visual columns, with an ellipsis
/// if it needs truncating and there is room.
pub fn fit_text(text: &str, width: usize) -> String {
    if str_width(text) <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = char_width(ch);
        if used + w > width.saturating_sub(1) {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

/// Expands tabs in a line to spaces, also returning the map from
/// char column -> visual column for each position (including the end).
pub fn expand_tabs(line: &str, tab_width: usize) -> (String, Vec<usize>) {
    let mut out = String::new();
    let mut map = Vec::with_capacity(line.chars().count() + 1);
    let mut visual = 0usize;
    for ch in line.chars() {
        map.push(visual);
        if ch == '\t' {
            let spaces = tab_width - (visual % tab_width.max(1));
            for _ in 0..spaces {
                out.push(' ');
            }
            visual += spaces;
        } else {
            out.push(ch);
            visual += char_width(ch);
        }
    }
    map.push(visual);
    (out, map)
}

/// Converts a visual column back to a char column using the map
/// produced by [`expand_tabs`].
pub fn visual_to_char_col(map: &[usize], visual: usize) -> usize {
    match map.binary_search(&visual) {
        Ok(i) => i,
        Err(i) => i.saturating_sub(1),
    }
}

/// A drawable list item (buffers, files, commands...).
#[derive(Clone, Debug)]
pub struct ListItem {
    pub text: String,
    pub detail: String,
    pub selected: bool,
    /// Character indices to highlight (fuzzy search).
    pub highlight: Vec<usize>,
}

/// Draws a vertical list, scrolling to keep the selected item visible.
/// Returns the scroll offset used.
pub fn draw_list(
    buf: &mut ScreenBuffer,
    col: usize,
    row: usize,
    width: usize,
    height: usize,
    items: &[ListItem],
    scroll: usize,
    normal: Style,
    selected_style: Style,
    detail_style: Style,
    highlight_style: Style,
) -> usize {
    if height == 0 || width == 0 {
        return 0;
    }
    let selected_idx = items.iter().position(|i| i.selected).unwrap_or(0);
    let mut scroll = scroll;
    if selected_idx < scroll {
        scroll = selected_idx;
    }
    if selected_idx >= scroll + height {
        scroll = selected_idx + 1 - height;
    }
    if scroll + height > items.len() {
        scroll = items.len().saturating_sub(height);
    }
    for i in 0..height {
        let y = row + i;
        buf.fill_rect(col, y, width, 1, ' ', normal);
        let Some(item) = items.get(scroll + i) else {
            continue;
        };
        let style = if item.selected { selected_style } else { normal };
        buf.fill_rect(col, y, width, 1, ' ', style);
        let marker = if item.selected { "▸ " } else { "  " };
        let mut x = buf.set_text(col, y, marker, style);
        // Main text with per-character highlights.
        let detail_w = if item.detail.is_empty() {
            0
        } else {
            str_width(&item.detail) + 2
        };
        let text_budget = width.saturating_sub(2 + detail_w);
        let mut used = 0usize;
        for (ci, ch) in item.text.chars().enumerate() {
            let w = char_width(ch);
            if used + w > text_budget {
                break;
            }
            let s = if item.highlight.contains(&ci) {
                highlight_style
            } else {
                style
            };
            buf.set_char(x, y, ch, s);
            x += w.max(1);
            used += w;
        }
        if !item.detail.is_empty() && width > detail_w {
            let dx = col + width - detail_w + 1;
            let ds = if item.selected { selected_style } else { detail_style };
            buf.set_text(dx, y, &item.detail, ds);
        }
    }
    scroll
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::Color;

    fn bg() -> Color {
        Color { r: 10, g: 10, b: 10 }
    }

    #[test]
    fn write_and_read_cells() {
        let mut buf = ScreenBuffer::new(10, 3, bg());
        buf.set_text(0, 0, "hi\u{e9}", Style::default());
        assert_eq!(buf.cell(0, 0).unwrap().ch, 'h');
        assert_eq!(buf.cell(2, 0).unwrap().ch, '\u{e9}');
        // A wide character occupies two cells.
        buf.set_text(0, 1, "\u{4e2d}x", Style::default());
        assert_eq!(buf.cell(0, 1).unwrap().ch, '\u{4e2d}');
        assert!(buf.cell(1, 1).unwrap().continuation);
        assert_eq!(buf.cell(2, 1).unwrap().ch, 'x');
    }

    #[test]
    fn diff_only_emits_changes() {
        let mut a = ScreenBuffer::new(5, 2, bg());
        a.set_text(0, 0, "abc", Style::default());
        let full = a.diff_ansi(None);
        assert!(full.contains("abc"));
        let mut b = a.clone();
        b.set_char(1, 0, 'X', Style::default());
        let diff = b.diff_ansi(Some(&a));
        assert!(diff.contains('X'));
        assert!(!diff.contains("abc"));
        // With no changes, almost nothing is emitted.
        let none = a.diff_ansi(Some(&a));
        assert!(!none.contains('a'));
    }

    #[test]
    fn box_and_scrollbar() {
        let mut buf = ScreenBuffer::new(12, 5, bg());
        buf.draw_box(0, 0, 12, 5, "hi", Style::default());
        assert_eq!(buf.cell(0, 0).unwrap().ch, '╭');
        assert_eq!(buf.cell(11, 4).unwrap().ch, '╯');
        buf.draw_scrollbar(11, 0, 5, 100, 10, 0, Style::default(), Style::default());
        assert_eq!(buf.cell(11, 0).unwrap().ch, '█');
    }

    #[test]
    fn fit_and_tabs() {
        assert_eq!(fit_text("abcdef", 4), "abc\u{2026}");
        assert_eq!(fit_text("abc", 4), "abc");
        let (expanded, map) = expand_tabs("a\tb", 4);
        assert_eq!(expanded, "a   b");
        assert_eq!(map, vec![0, 1, 4, 5]);
        assert_eq!(visual_to_char_col(&map, 4), 2);
        assert_eq!(visual_to_char_col(&map, 2), 1);
    }

    #[test]
    fn list_with_scrolling() {
        let mut buf = ScreenBuffer::new(30, 3, bg());
        let items: Vec<ListItem> = (0..10)
            .map(|i| ListItem {
                text: format!("item {i}"),
                detail: String::new(),
                selected: i == 8,
                highlight: vec![],
            })
            .collect();
        let scroll = draw_list(
            &mut buf,
            0,
            0,
            30,
            3,
            &items,
            0,
            Style::default(),
            Style::default(),
            Style::default(),
            Style::default(),
        );
        assert_eq!(scroll, 6); // keeps item 8 visible
    }
}
