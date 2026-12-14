//! Soft wrap: mapping between logical lines and the visual rows
//! shown on screen.
//!
//! Logical positions are `(line, column_in_chars)`. A [`VisualRow`]
//! describes the slice of a logical line shown on one screen row,
//! with character columns in the range `[start_col, end_col)`.

/// A slice of a logical line shown on one visual row.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct VisualRow {
    /// Index of the logical line.
    pub line: usize,
    /// Character column where the slice starts (inclusive).
    pub start_col: usize,
    /// Character column where the slice ends (exclusive).
    pub end_col: usize,
}

impl VisualRow {
    /// Number of characters in the slice.
    pub fn len_chars(&self) -> usize {
        self.end_col.saturating_sub(self.start_col)
    }

    /// Whether the slice is empty (empty logical line).
    pub fn is_empty(&self) -> bool {
        self.start_col >= self.end_col
    }

    /// Whether the logical position belongs to this visual row.
    ///
    /// The end column is only a valid cursor position when the
    /// slice is the last one of the logical line; here we accept `end_col`
    /// to simplify use with the cursor at the end of the slice.
    pub fn contains(&self, pos: (usize, usize)) -> bool {
        pos.0 == self.line && pos.1 >= self.start_col && pos.1 <= self.end_col
    }
}

/// Approximate visual width of a character, without external crates.
///
/// Zero-width characters (combining marks and controls) count as 0;
/// known wide ranges (CJK, kana, hangul, common emoji) count as 2;
/// everything else counts as 1. Tabs are handled separately by callers.
pub fn char_width(c: char) -> usize {
    let cp = c as u32;
    if cp == 0 {
        return 0;
    }
    if cp < 32 || (0x7f..0xa0).contains(&cp) {
        return 0;
    }
    // Combining marks and variation selectors.
    if (0x0300..=0x036f).contains(&cp)
        || (0x1ab0..=0x1aff).contains(&cp)
        || (0x1dc0..=0x1dff).contains(&cp)
        || (0x20d0..=0x20ff).contains(&cp)
        || (0xfe00..=0xfe0f).contains(&cp)
        || (0xfe20..=0xfe2f).contains(&cp)
    {
        return 0;
    }
    if is_wide(cp) {
        2
    } else {
        1
    }
}

/// Most common double-width Unicode ranges.
fn is_wide(cp: u32) -> bool {
    matches!(cp,
        0x1100..=0x115f   // Hangul jamo
        | 0x2e80..=0x303e // CJK radicals, ideographs
        | 0x3041..=0x33ff // hiragana, katakana, compatibility
        | 0x3400..=0x4dbf // extension A
        | 0x4e00..=0x9fff // unified ideographs
        | 0xa000..=0xa4cf // yi
        | 0xac00..=0xd7a3 // Hangul syllables
        | 0xf900..=0xfaff // ideographic compatibility
        | 0xfe30..=0xfe4f // presentation forms
        | 0xff00..=0xff60 // fullwidth
        | 0xffe0..=0xffe6
        | 0x1f300..=0x1f64f // miscellaneous emoji
        | 0x1f900..=0x1f9ff // supplemental emoji
        | 0x20000..=0x2fffd
        | 0x30000..=0x3fffd
    )
}

/// Visual width of a text, expanding tabs starting from `start`.
pub fn visual_width(text: &str, tab_width: usize, start: usize) -> usize {
    let tab_width = tab_width.max(1);
    let mut col = start;
    for c in text.chars() {
        if c == '\t' {
            col += tab_width - (col % tab_width);
        } else {
            col += char_width(c);
        }
    }
    col - start
}

/// Splits a logical line into `[start, end)` character segments that
/// fit within `width` visual columns.
///
/// Wrapping prefers the last space within the limit (the space stays at
/// the end of the previous segment, so it does not appear at the start of the next);
/// words longer than the width are cut at the limit. An empty line
/// yields a single `(0, 0)` segment. The effective minimum `width` is 1.
pub fn wrap_offsets(
    line: &str,
    width: usize,
    tab_width: usize,
) -> Vec<(usize, usize)> {
    let width = width.max(1);
    let tab_width = tab_width.max(1);
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return vec![(0, 0)];
    }
    let mut segments = Vec::new();
    let mut start = 0usize;
    while start < chars.len() {
        // Advance while it fits, remembering the last opportunity to
        // break at a space.
        let mut col = 0usize;
        let mut i = start;
        let mut last_space: Option<usize> = None;
        while i < chars.len() {
            let c = chars[i];
            let w = if c == '\t' {
                tab_width - (col % tab_width)
            } else {
                char_width(c)
            };
            if col + w > width && i > start {
                break;
            }
            col += w;
            i += 1;
            if c == ' ' || c == '\t' {
                last_space = Some(i); // break right after the space
            }
            if col >= width {
                // A zero-width character might still fit, but
                // stopping here keeps the behavior predictable.
                if i < chars.len() && char_width(chars[i]) == 0 && chars[i] != '\t' {
                    continue;
                }
                break;
            }
        }
        if i >= chars.len() {
            segments.push((start, chars.len()));
            break;
        }
        // If there is a usable space that is not the start itself,
        // break there; otherwise cut at the limit (long word).
        let end = match last_space {
            Some(sp) if sp > start && sp < i => sp,
            Some(sp) if sp == i => sp,
            _ => i,
        };
        let end = if end <= start { start + 1 } else { end };
        segments.push((start, end));
        start = end;
    }
    if segments.is_empty() {
        segments.push((0, 0));
    }
    segments
}

/// Builds the visual rows for the whole document.
///
/// Without wrapping (`wrap = false`) or with zero width, each logical line
/// becomes exactly one visual row. An empty document yields zero rows;
/// the display layer may treat that as one empty line.
pub fn build_visual_rows(
    lines: &[String],
    width: usize,
    tab_width: usize,
    wrap: bool,
) -> Vec<VisualRow> {
    let mut rows = Vec::new();
    for (line_idx, line) in lines.iter().enumerate() {
        if !wrap || width == 0 {
            rows.push(VisualRow {
                line: line_idx,
                start_col: 0,
                end_col: line.chars().count(),
            });
        } else {
            for (start_col, end_col) in wrap_offsets(line, width, tab_width) {
                rows.push(VisualRow {
                    line: line_idx,
                    start_col,
                    end_col,
                });
            }
        }
    }
    rows
}

/// Converts a logical position to `(visual_row_index, column_in_row)`.
///
/// The column within the row is approximated by counting chars from
/// the start of the slice (tabs are not expanded). Positions past the end
/// are clamped to the last corresponding visual row.
pub fn pos_to_visual(rows: &[VisualRow], pos: (usize, usize)) -> (usize, usize) {
    if rows.is_empty() {
        return (0, 0);
    }
    // Last visual row whose logical line is <= pos.0 and that contains the
    // column; at a boundary between slices, prefer the next slice,
    // except at the end of the logical line.
    let mut fallback: Option<usize> = None;
    for (idx, row) in rows.iter().enumerate() {
        if row.line < pos.0 {
            fallback = Some(idx);
            continue;
        }
        if row.line > pos.0 {
            break;
        }
        fallback = Some(idx);
        let is_last_of_line = rows
            .get(idx + 1)
            .map(|next| next.line != row.line)
            .unwrap_or(true);
        if pos.1 < row.end_col || (pos.1 == row.end_col && is_last_of_line) {
            return (idx, pos.1.saturating_sub(row.start_col));
        }
        if pos.1 == row.end_col && !is_last_of_line {
            // Boundary: the cursor belongs to the next slice, unless
            // the next slice starts later (does not happen here).
            continue;
        }
    }
    match fallback {
        Some(idx) => {
            let row = &rows[idx];
            let col = if row.line == pos.0 {
                pos.1
                    .saturating_sub(row.start_col)
                    .min(row.len_chars())
            } else {
                row.len_chars()
            };
            (idx, col)
        }
        None => (0, 0),
    }
}

/// Converts `(visual_row, column_in_row)` back to a logical
/// position, clamping the column to the real line length.
pub fn visual_to_pos(
    rows: &[VisualRow],
    row: usize,
    col_in_row: usize,
    lines: &[String],
) -> (usize, usize) {
    if rows.is_empty() {
        return (0, 0);
    }
    let row = row.min(rows.len() - 1);
    let visual = &rows[row];
    let line_len = lines
        .get(visual.line)
        .map(|l| l.chars().count())
        .unwrap_or(visual.end_col);
    let col = (visual.start_col + col_in_row)
        .min(visual.end_col.max(visual.start_col))
        .min(line_len);
    (visual.line, col)
}

/// Moves the cursor `delta_rows` visual rows (positive goes down, negative
/// goes up), keeping the column within the visual row as much as possible.
///
/// This is the up/down arrow movement with soft wrap on:
/// inside a long logical line, moving down goes to the next slice
/// of the same line before moving to the following line.
pub fn move_visual(
    rows: &[VisualRow],
    pos: (usize, usize),
    delta_rows: i32,
    lines: &[String],
) -> (usize, usize) {
    if rows.is_empty() || delta_rows == 0 {
        return pos;
    }
    let (row_idx, col_in_row) = pos_to_visual(rows, pos);
    let target = (row_idx as i64 + delta_rows as i64)
        .clamp(0, rows.len() as i64 - 1) as usize;
    visual_to_pos(rows, target, col_in_row, lines)
}

/// Index of the first visual row of a logical line, if any.
pub fn first_row_of_line(rows: &[VisualRow], line: usize) -> Option<usize> {
    rows.iter().position(|r| r.line == line)
}

/// Number of visual rows taken up by a logical line.
pub fn rows_for_line(rows: &[VisualRow], line: usize) -> usize {
    rows.iter().filter(|r| r.line == line).count()
}

/// Text shown on a visual row.
pub fn row_text<'a>(lines: &'a [String], row: &VisualRow) -> String {
    match lines.get(row.line) {
        Some(line) => line
            .chars()
            .skip(row.start_col)
            .take(row.len_chars())
            .collect(),
        None => String::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn character_widths() {
        assert_eq!(char_width('a'), 1);
        assert_eq!(char_width('\u{00e1}'), 1);
        assert_eq!(char_width('\u{3042}'), 2);
        assert_eq!(char_width('\u{4e2d}'), 2);
        assert_eq!(char_width('\u{0301}'), 0); // combining accent
        assert_eq!(visual_width("abc", 4, 0), 3);
        assert_eq!(visual_width("\tx", 4, 0), 5);
        assert_eq!(visual_width("a\tb", 4, 0), 5);
        assert_eq!(visual_width("\u{65e5}\u{672c}\u{8a9e}", 4, 0), 6);
    }

    #[test]
    fn wraps_at_spaces() {
        // "we have this" at width 7: "we have" (7) + " this"? The
        // space after "have" does not fit, so it breaks after "we ".
        let segs = wrap_offsets("we have this", 7, 4);
        assert_eq!(segs, vec![(0, 3), (3, 8), (8, 12)]);
        let text = "we have this";
        let parts: Vec<String> = segs
            .iter()
            .map(|(s, e)| text.chars().skip(*s).take(e - s).collect())
            .collect();
        assert_eq!(parts, vec!["we ", "have ", "this"]);
    }

    #[test]
    fn wraps_long_word() {
        assert_eq!(
            wrap_offsets("abcdefghij", 4, 4),
            vec![(0, 4), (4, 8), (8, 10)]
        );
        assert_eq!(wrap_offsets("", 10, 4), vec![(0, 0)]);
        assert_eq!(wrap_offsets("short", 10, 4), vec![(0, 5)]);
        assert_eq!(wrap_offsets("abc", 0, 4), vec![(0, 1), (1, 2), (2, 3)]);
    }

    #[test]
    fn wraps_with_wide_chars_and_tabs() {
        // Each ideograph counts as 2: width 4 holds two per slice.
        assert_eq!(
            wrap_offsets("\u{65e5}\u{672c}\u{8a9e}abc", 4, 4),
            vec![(0, 2), (2, 5), (5, 6)]
        );
        // A tab of width 4 takes up the whole first slice.
        let segs = wrap_offsets("\tabcdef", 4, 4);
        assert_eq!(segs[0], (0, 1));
    }

    #[test]
    fn segments_cover_the_line() {
        let text = "a sentence much longer than the allowed width here";
        let segs = wrap_offsets(text, 10, 4);
        let mut expected = 0;
        for (s, e) in &segs {
            assert_eq!(*s, expected);
            assert!(e > s);
            expected = *e;
        }
        assert_eq!(expected, text.chars().count());
    }

    #[test]
    fn visual_rows_without_wrap() {
        let ls = make_lines(&["abc", "", "de"]);
        let rows = build_visual_rows(&ls, 2, 4, false);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0], VisualRow { line: 0, start_col: 0, end_col: 3 });
        assert_eq!(rows[1], VisualRow { line: 1, start_col: 0, end_col: 0 });
        assert_eq!(build_visual_rows(&[], 10, 4, true).len(), 0);
    }

    #[test]
    fn visual_rows_with_wrap() {
        let ls = make_lines(&["abcdefghij", "xy"]);
        let rows = build_visual_rows(&ls, 4, 4, true);
        assert_eq!(rows.len(), 4);
        assert_eq!(rows_for_line(&rows, 0), 3);
        assert_eq!(rows_for_line(&rows, 1), 1);
        assert_eq!(first_row_of_line(&rows, 1), Some(3));
        assert_eq!(row_text(&ls, &rows[1]), "efgh");
        assert_eq!(row_text(&ls, &rows[3]), "xy");
    }

    #[test]
    fn position_round_trip() {
        let ls = make_lines(&["abcdefghij", "xy"]);
        let rows = build_visual_rows(&ls, 4, 4, true);
        assert_eq!(pos_to_visual(&rows, (0, 0)), (0, 0));
        assert_eq!(pos_to_visual(&rows, (0, 5)), (1, 1));
        assert_eq!(pos_to_visual(&rows, (0, 10)), (2, 2));
        assert_eq!(pos_to_visual(&rows, (1, 2)), (3, 2));
        // A boundary between slices belongs to the next slice.
        assert_eq!(pos_to_visual(&rows, (0, 4)), (1, 0));
        for pos in [(0, 0), (0, 3), (0, 5), (0, 9), (0, 10), (1, 1)] {
            let (r, c) = pos_to_visual(&rows, pos);
            assert_eq!(visual_to_pos(&rows, r, c, &ls), pos);
        }
    }

    #[test]
    fn visual_to_position_clamps() {
        let ls = make_lines(&["abc", "de"]);
        let rows = build_visual_rows(&ls, 80, 4, true);
        assert_eq!(visual_to_pos(&rows, 0, 99, &ls), (0, 3));
        assert_eq!(visual_to_pos(&rows, 99, 1, &ls), (1, 1));
        assert_eq!(visual_to_pos(&[], 0, 0, &ls), (0, 0));
        assert_eq!(pos_to_visual(&[], (0, 0)), (0, 0));
    }

    #[test]
    fn visual_movement() {
        let ls = make_lines(&["abcdefghij", "xy", "z"]);
        let rows = build_visual_rows(&ls, 4, 4, true);
        // Moving down within the same long logical line.
        assert_eq!(move_visual(&rows, (0, 1), 1, &ls), (0, 5));
        assert_eq!(move_visual(&rows, (0, 5), 1, &ls), (0, 9));
        // From the last slice to the next line, column clamped.
        assert_eq!(move_visual(&rows, (0, 9), 1, &ls), (1, 1));
        // Moving back up.
        assert_eq!(move_visual(&rows, (1, 1), -1, &ls), (0, 9));
        // Document limits.
        assert_eq!(move_visual(&rows, (0, 0), -5, &ls), (0, 0));
        assert_eq!(move_visual(&rows, (2, 0), 5, &ls), (2, 0));
        assert_eq!(move_visual(&rows, (0, 2), 0, &ls), (0, 2));
    }
}
