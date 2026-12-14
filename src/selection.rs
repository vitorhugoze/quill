//! Text selection: a range with an anchor and a head, and block selection.
//!
//! A [`Selection`] holds two positions:
//! - `anchor`: where the selection started (the fixed point);
//! - `head`: where the cursor is now (the moving end).
//!
//! The head can be before the anchor -- that is what happens when selecting
//! backwards with Shift+Arrow -- so almost everything here works with the
//! normalized pair `(start, end)`, where `start <= end`. An empty selection
//! (`anchor == head`) is simply the cursor with nothing selected.
//!
//! The range is half-open, `[start, end)`: the character at `end` is not
//! part of the selection. This convention makes `delete_range(start, end)`
//! remove exactly the selected text, no more and no less.
//!
//! [`BlockSelection`] is the rectangular selection (aligned columns across
//! several lines), used for editing tables and aligned code.

use crate::cursor::{
    clamp_pos, distance, doc_end, line_end, line_len, slice_chars, word_bounds, Pos,
};

/// How the selection behaves as it is extended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Default)]
pub enum SelectionMode {
    /// Character by character, the usual mode.
    #[default]
    Char,
    /// Whole lines: extending rounds to line boundaries.
    Line,
    /// Column rectangle: see [`BlockSelection`].
    Block,
}

impl SelectionMode {
    /// Short name of the mode, for the status bar.
    pub fn name(self) -> &'static str {
        match self {
            SelectionMode::Char => "character",
            SelectionMode::Line => "line",
            SelectionMode::Block => "block",
        }
    }

    /// The next mode in the character -> line -> block -> character cycle,
    /// for a key that toggles the selection mode.
    pub fn next(self) -> SelectionMode {
        match self {
            SelectionMode::Char => SelectionMode::Line,
            SelectionMode::Line => SelectionMode::Block,
            SelectionMode::Block => SelectionMode::Char,
        }
    }
}

/// A selected range, with a fixed anchor and a moving head.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Default for Selection {
    fn default() -> Self {
        Selection::new(Pos::zero())
    }
}

impl Selection {
    /// An empty selection at `pos`: the cursor, with nothing selected.
    pub fn new(pos: Pos) -> Self {
        Selection {
            anchor: pos,
            head: pos,
        }
    }

    /// A selection between two positions, with the anchor at `anchor` and
    /// the head at `head` (the order matters for extending later).
    pub fn from_anchor_head(anchor: Pos, head: Pos) -> Self {
        Selection { anchor, head }
    }

    /// True if nothing is selected (anchor and head coincide).
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// True if the head is before the anchor (a "backwards" selection).
    pub fn is_reversed(&self) -> bool {
        self.head < self.anchor
    }

    /// The start of the range, whether it is the anchor or the head.
    pub fn start(&self) -> Pos {
        self.anchor.min(self.head)
    }

    /// The end of the range (exclusive), whether anchor or head.
    pub fn end(&self) -> Pos {
        self.anchor.max(self.head)
    }

    /// The ordered `(start, end)` pair, ready for the document's
    /// `text_range` and `delete_range`.
    pub fn normalized(&self) -> (Pos, Pos) {
        (self.start(), self.end())
    }

    /// Moves the head to `pos`, keeping the anchor: this is the gesture of
    /// extending the selection with Shift+Arrow or dragging the mouse.
    pub fn extend_to(&mut self, pos: Pos) {
        self.head = pos;
    }

    /// Moves anchor and head together to `pos`, emptying the selection:
    /// the gesture of simply moving the cursor.
    pub fn move_to(&mut self, pos: Pos) {
        self.anchor = pos;
        self.head = pos;
    }

    /// Collapses the selection to its start, returning that position.
    /// This is where the left arrow goes when a selection is active.
    pub fn collapse_to_start(&mut self) -> Pos {
        let start = self.start();
        self.move_to(start);
        start
    }

    /// Collapses the selection to its end, returning that position.
    /// This is where the right arrow goes when a selection is active.
    pub fn collapse_to_end(&mut self) -> Pos {
        let end = self.end();
        self.move_to(end);
        end
    }

    /// Swaps anchor and head, keeping the same range.
    /// Useful for switching to extending the selection from the other end.
    pub fn swap_anchor_head(&mut self) {
        std::mem::swap(&mut self.anchor, &mut self.head);
    }

    /// True if `pos` is inside the half-open range `[start, end)`.
    /// An empty selection contains no position at all.
    pub fn contains(&self, pos: Pos) -> bool {
        self.start() <= pos && pos < self.end()
    }

    /// True if the range `[start, end)` overlaps this selection.
    /// Ranges that only touch at the edges do not overlap.
    pub fn overlaps(&self, start: Pos, end: Pos) -> bool {
        let (other_start, other_end) = Pos::ordered(start, end);
        self.start() < other_end && other_start < self.end()
    }

    /// The lines touched by the selection, `(first, last)`, inclusive.
    ///
    /// If the selection ends exactly at the start of a line (column 0) and
    /// began earlier, that final line does not count as touched: selecting
    /// "abc\n" from the start of the line touches only the first line,
    /// which is what per-line operations (indent, comment) expect.
    pub fn line_range(&self) -> (usize, usize) {
        let (start, end) = self.normalized();
        if end.col == 0 && end.line > start.line {
            (start.line, end.line - 1)
        } else {
            (start.line, end.line)
        }
    }

    /// How many lines the selection touches, per [`Selection::line_range`].
    pub fn line_count(&self) -> usize {
        let (first, last) = self.line_range();
        last - first + 1
    }

    /// True if the whole selection is on a single line.
    pub fn is_single_line(&self) -> bool {
        self.start().line == self.end().line
    }

    /// Number of selected characters, counting line breaks.
    pub fn len_chars(&self, lines: &[String]) -> usize {
        let (start, end) = self.normalized();
        distance(start, end, lines)
    }

    /// The selected text, with `\n` between lines.
    pub fn text(&self, lines: &[String]) -> String {
        let (start, end) = self.normalized();
        let start = clamp_pos(start, lines);
        let end = clamp_pos(end, lines);
        if start.line == end.line {
            return slice_chars(
                lines.get(start.line).map(|s| s.as_str()).unwrap_or(""),
                start.col,
                end.col,
            );
        }
        let mut result = String::new();
        for line in start.line..=end.line {
            if line > start.line {
                result.push('\n');
            }
            let text = lines.get(line).map(|s| s.as_str()).unwrap_or("");
            let from = if line == start.line { start.col } else { 0 };
            let to = if line == end.line {
                end.col
            } else {
                crate::cursor::char_len(text)
            };
            result.push_str(&slice_chars(text, from, to));
        }
        result
    }

    /// Clamps anchor and head to the document, for example after an edit
    /// that shrank the text.
    pub fn clamp(&mut self, lines: &[String]) {
        self.anchor = clamp_pos(self.anchor, lines);
        self.head = clamp_pos(self.head, lines);
    }

    /// A copy of this selection already clamped to the document.
    pub fn clamped(&self, lines: &[String]) -> Selection {
        let mut copy = *self;
        copy.clamp(lines);
        copy
    }

    /// Selects the word under `pos` (double-click).
    pub fn select_word(pos: Pos, lines: &[String]) -> Selection {
        let (start, end) = word_bounds(pos, lines);
        Selection::from_anchor_head(start, end)
    }

    /// Selects the whole line, including the line break when there is a
    /// next line -- so deleting the selection removes the entire line
    /// without leaving an empty line behind. On the last line, it selects
    /// only that line's contents.
    pub fn select_line(line: usize, lines: &[String]) -> Selection {
        if lines.is_empty() {
            return Selection::new(Pos::zero());
        }
        let line = line.min(lines.len() - 1);
        let start = Pos::new(line, 0);
        let end = if line + 1 < lines.len() {
            Pos::new(line + 1, 0)
        } else {
            line_end(start, lines)
        };
        Selection::from_anchor_head(start, end)
    }

    /// Selects several whole lines, from the first to the last, with the
    /// same line-break rule as [`Selection::select_line`].
    pub fn select_lines(first: usize, last: usize, lines: &[String]) -> Selection {
        if lines.is_empty() {
            return Selection::new(Pos::zero());
        }
        let (first, last) = if first <= last {
            (first, last)
        } else {
            (last, first)
        };
        let first = first.min(lines.len() - 1);
        let last = last.min(lines.len() - 1);
        let start = Pos::new(first, 0);
        let end = if last + 1 < lines.len() {
            Pos::new(last + 1, 0)
        } else {
            line_end(Pos::new(last, 0), lines)
        };
        Selection::from_anchor_head(start, end)
    }

    /// Selects the entire document.
    pub fn select_all(lines: &[String]) -> Selection {
        Selection::from_anchor_head(Pos::zero(), doc_end(lines))
    }

    /// Rounds this selection out to whole lines, keeping its direction:
    /// the anchor goes to the start of its line and the head to the end of
    /// its own (or the start of the next line, including the break).
    pub fn expanded_to_lines(&self, lines: &[String]) -> Selection {
        if lines.is_empty() {
            return Selection::new(Pos::zero());
        }
        let (first, last) = self.line_range();
        let expanded = Selection::select_lines(first, last, lines);
        if self.is_reversed() {
            Selection::from_anchor_head(expanded.end(), expanded.start())
        } else {
            expanded
        }
    }

    /// Extends the head one word to the left.
    pub fn extend_word_left(&mut self, lines: &[String]) {
        self.head = crate::cursor::word_left(self.head, lines);
    }

    /// Extends the head one word to the right.
    pub fn extend_word_right(&mut self, lines: &[String]) {
        self.head = crate::cursor::word_right(self.head, lines);
    }

    /// Extends the head to the start of its line.
    pub fn extend_to_line_start(&mut self, lines: &[String]) {
        self.head = crate::cursor::line_start(self.head, lines);
    }

    /// Extends the head to the end of its line.
    pub fn extend_to_line_end(&mut self, lines: &[String]) {
        self.head = crate::cursor::line_end(self.head, lines);
    }
}

/// A rectangular selection: the same column range across several lines.
///
/// Anchor and head are opposite corners of the rectangle, in any order;
/// [`BlockSelection::normalized`] returns the top-left and bottom-right
/// corners. The columns may run past the end of short lines: when
/// extracting, those lines contribute what they have (no padding).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BlockSelection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Default for BlockSelection {
    fn default() -> Self {
        BlockSelection::new(Pos::zero(), Pos::zero())
    }
}

impl BlockSelection {
    /// A block between two opposite corners, in any order.
    pub fn new(anchor: Pos, head: Pos) -> Self {
        BlockSelection { anchor, head }
    }

    /// An empty block (zero width) at `pos`.
    pub fn empty_at(pos: Pos) -> Self {
        BlockSelection::new(pos, pos)
    }

    /// The `(top-left, bottom-right)` corners of the rectangle.
    /// Note that line and column are normalized independently: that is
    /// what distinguishes a block from an ordinary range.
    pub fn normalized(&self) -> (Pos, Pos) {
        let top = self.anchor.line.min(self.head.line);
        let bottom = self.anchor.line.max(self.head.line);
        let left = self.anchor.col.min(self.head.col);
        let right = self.anchor.col.max(self.head.col);
        (Pos::new(top, left), Pos::new(bottom, right))
    }

    /// The first and last lines of the block, inclusive.
    pub fn line_range(&self) -> (usize, usize) {
        let (top_left, bottom_right) = self.normalized();
        (top_left.line, bottom_right.line)
    }

    /// The left and right (exclusive) columns of the block.
    pub fn col_range(&self) -> (usize, usize) {
        let (top_left, bottom_right) = self.normalized();
        (top_left.col, bottom_right.col)
    }

    /// Width of the block in characters.
    pub fn width(&self) -> usize {
        let (left, right) = self.col_range();
        right - left
    }

    /// Height of the block in lines; a one-line block has height 1.
    pub fn height(&self) -> usize {
        let (top, bottom) = self.line_range();
        bottom - top + 1
    }

    /// True if the block has zero width (nothing selected).
    pub fn is_empty(&self) -> bool {
        self.width() == 0
    }

    /// Moves the head (the moving corner) to `pos`, keeping the anchor.
    pub fn extend_to(&mut self, pos: Pos) {
        self.head = pos;
    }

    /// True if `pos` is inside the rectangle: line between the first and
    /// the last, column in `[left, right)`.
    pub fn contains(&self, pos: Pos) -> bool {
        let (top, bottom) = self.line_range();
        let (left, right) = self.col_range();
        (top..=bottom).contains(&pos.line) && pos.col >= left && pos.col < right
    }

    /// The text of each line of the block, one item per line.
    ///
    /// Lines shorter than the left column contribute `""`; lines that end
    /// inside the block contribute up to their end, with no padding
    /// spaces. Lines beyond the document also yield `""`, keeping one
    /// item per line of the rectangle.
    pub fn extract(&self, lines: &[String]) -> Vec<String> {
        let (top, bottom) = self.line_range();
        let (left, right) = self.col_range();
        (top..=bottom)
            .map(|line| match lines.get(line) {
                Some(text) => slice_chars(text, left, right),
                None => String::new(),
            })
            .collect()
    }

    /// The block's text as a single string, with `\n` between lines.
    pub fn text(&self, lines: &[String]) -> String {
        self.extract(lines).join("\n")
    }

    /// Total characters inside the block, summing what each line actually
    /// contributes (short lines count for less).
    pub fn len_chars(&self, lines: &[String]) -> usize {
        let (top, bottom) = self.line_range();
        let (left, right) = self.col_range();
        (top..=bottom)
            .map(|line| {
                let len = line_len(lines, line);
                right.min(len).saturating_sub(left.min(len))
            })
            .sum()
    }

    /// Converts the block into an ordinary [`Selection`] spanning from
    /// the first to the last line between the corners -- it loses the
    /// rectangular shape, but serves operations that only understand ranges.
    pub fn to_selection(&self) -> Selection {
        let (top_left, bottom_right) = self.normalized();
        Selection::from_anchor_head(top_left, bottom_right)
    }

    /// Clamps the corners to the document. The right column may
    /// deliberately stay past the end of short lines, so only the line is
    /// clamped here, and the column to its own corner line's length.
    pub fn clamp(&mut self, lines: &[String]) {
        self.anchor = clamp_pos(self.anchor, lines);
        self.head = clamp_pos(self.head, lines);
    }
}

/// A selection together with the mode in which it is being extended.
///
/// It holds the ordinary selection and, in block mode, the corresponding
/// rectangle, so the interface does not have to coordinate the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ModalSelection {
    pub selection: Selection,
    pub block: BlockSelection,
    pub mode: SelectionMode,
}

impl Default for ModalSelection {
    fn default() -> Self {
        ModalSelection::new(Pos::zero())
    }
}

impl ModalSelection {
    /// Empty selection at `pos`, in character mode.
    pub fn new(pos: Pos) -> Self {
        ModalSelection {
            selection: Selection::new(pos),
            block: BlockSelection::empty_at(pos),
            mode: SelectionMode::Char,
        }
    }

    /// True if nothing is selected in the current mode.
    pub fn is_empty(&self) -> bool {
        match self.mode {
            SelectionMode::Block => self.block.is_empty(),
            _ => self.selection.is_empty(),
        }
    }

    /// The cursor position: the head of the active selection.
    pub fn head(&self) -> Pos {
        match self.mode {
            SelectionMode::Block => self.block.head,
            _ => self.selection.head,
        }
    }

    /// Starts a new selection at `pos`, in the given mode.
    pub fn begin(&mut self, pos: Pos, mode: SelectionMode) {
        self.mode = mode;
        self.selection = Selection::new(pos);
        self.block = BlockSelection::empty_at(pos);
    }

    /// Extends the active selection to `pos`, respecting the mode: in
    /// line mode, the head rounds to the line boundary; in block mode, it
    /// moves the rectangle's corner.
    pub fn extend_to(&mut self, pos: Pos, lines: &[String]) {
        match self.mode {
            SelectionMode::Char => self.selection.extend_to(pos),
            SelectionMode::Line => {
                // Downwards, include the whole line and its break; upwards,
                // stop at the start of the head's line.
                let head = if pos.line >= self.selection.anchor.line {
                    if pos.line + 1 < lines.len() {
                        Pos::new(pos.line + 1, 0)
                    } else {
                        line_end(pos, lines)
                    }
                } else {
                    Pos::new(pos.line, 0)
                };
                self.selection.extend_to(head);
            }
            SelectionMode::Block => {
                self.block.extend_to(pos);
                self.selection = self.block.to_selection();
            }
        }
    }

    /// Empties the selection and returns to character mode, cursor at `pos`.
    pub fn collapse(&mut self, pos: Pos) {
        self.mode = SelectionMode::Char;
        self.selection = Selection::new(pos);
        self.block = BlockSelection::empty_at(pos);
    }

    /// The selected text in the current mode.
    pub fn text(&self, lines: &[String]) -> String {
        match self.mode {
            SelectionMode::Block => self.block.text(lines),
            _ => self.selection.text(lines),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn new_selection_is_empty() {
        let sel = Selection::new(Pos::new(2, 3));
        assert!(sel.is_empty());
        assert_eq!(sel.anchor, Pos::new(2, 3));
        assert_eq!(sel.head, Pos::new(2, 3));
        assert_eq!(sel.start(), Pos::new(2, 3));
        assert_eq!(sel.end(), Pos::new(2, 3));
        assert!(!sel.is_reversed());
        assert_eq!(Selection::default(), Selection::new(Pos::zero()));
    }

    #[test]
    fn start_end_normalize_direction() {
        let forward = Selection::from_anchor_head(Pos::new(0, 1), Pos::new(2, 3));
        assert_eq!(forward.start(), Pos::new(0, 1));
        assert_eq!(forward.end(), Pos::new(2, 3));
        assert!(!forward.is_reversed());

        let backward = Selection::from_anchor_head(Pos::new(2, 3), Pos::new(0, 1));
        assert_eq!(backward.start(), Pos::new(0, 1));
        assert_eq!(backward.end(), Pos::new(2, 3));
        assert!(backward.is_reversed());
        assert_eq!(
            backward.normalized(),
            (Pos::new(0, 1), Pos::new(2, 3))
        );
    }

    #[test]
    fn extend_move_and_collapse() {
        let mut sel = Selection::new(Pos::new(0, 2));
        sel.extend_to(Pos::new(0, 5));
        assert_eq!(sel.anchor, Pos::new(0, 2));
        assert_eq!(sel.head, Pos::new(0, 5));
        assert!(!sel.is_empty());
        assert_eq!(sel.collapse_to_start(), Pos::new(0, 2));
        assert!(sel.is_empty());

        sel.extend_to(Pos::new(1, 0));
        assert_eq!(sel.collapse_to_end(), Pos::new(1, 0));
        assert!(sel.is_empty());

        sel.move_to(Pos::new(3, 3));
        assert_eq!(sel.anchor, Pos::new(3, 3));
        assert_eq!(sel.head, Pos::new(3, 3));
    }

    #[test]
    fn collapse_of_backward_selection() {
        let mut sel = Selection::from_anchor_head(Pos::new(2, 0), Pos::new(0, 4));
        assert_eq!(sel.collapse_to_start(), Pos::new(0, 4));
        let mut sel = Selection::from_anchor_head(Pos::new(2, 0), Pos::new(0, 4));
        assert_eq!(sel.collapse_to_end(), Pos::new(2, 0));
    }

    #[test]
    fn swap_anchor_head_keeps_range() {
        let mut sel = Selection::from_anchor_head(Pos::new(0, 1), Pos::new(1, 2));
        sel.swap_anchor_head();
        assert_eq!(sel.anchor, Pos::new(1, 2));
        assert_eq!(sel.head, Pos::new(0, 1));
        assert_eq!(sel.normalized(), (Pos::new(0, 1), Pos::new(1, 2)));
        assert!(sel.is_reversed());
    }

    #[test]
    fn contains_is_half_open() {
        let sel = Selection::from_anchor_head(Pos::new(0, 2), Pos::new(1, 3));
        assert!(!sel.contains(Pos::new(0, 1)));
        assert!(sel.contains(Pos::new(0, 2)));
        assert!(sel.contains(Pos::new(0, 99)));
        assert!(sel.contains(Pos::new(1, 2)));
        assert!(!sel.contains(Pos::new(1, 3)));
        assert!(!sel.contains(Pos::new(2, 0)));
        // An empty selection does not even contain its own position.
        assert!(!Selection::new(Pos::new(0, 2)).contains(Pos::new(0, 2)));
    }

    #[test]
    fn overlaps() {
        let sel = Selection::from_anchor_head(Pos::new(0, 2), Pos::new(0, 5));
        assert!(sel.overlaps(Pos::new(0, 4), Pos::new(0, 9)));
        assert!(sel.overlaps(Pos::new(0, 0), Pos::new(0, 3)));
        assert!(sel.overlaps(Pos::new(0, 3), Pos::new(0, 4)));
        assert!(!sel.overlaps(Pos::new(0, 5), Pos::new(0, 9)));
        assert!(!sel.overlaps(Pos::new(0, 0), Pos::new(0, 2)));
    }

    #[test]
    fn line_range_excludes_final_line_at_column_zero() {
        let sel = Selection::from_anchor_head(Pos::new(0, 0), Pos::new(1, 0));
        assert_eq!(sel.line_range(), (0, 0));
        assert_eq!(sel.line_count(), 1);

        let sel = Selection::from_anchor_head(Pos::new(0, 0), Pos::new(2, 0));
        assert_eq!(sel.line_range(), (0, 1));
        assert_eq!(sel.line_count(), 2);

        let sel = Selection::from_anchor_head(Pos::new(0, 3), Pos::new(2, 1));
        assert_eq!(sel.line_range(), (0, 2));
        assert_eq!(sel.line_count(), 3);

        let empty = Selection::new(Pos::new(4, 0));
        assert_eq!(empty.line_range(), (4, 4));
    }

    #[test]
    fn select_word() {
        let doc = lines(&["foo bar.baz"]);
        let sel = Selection::select_word(Pos::new(0, 5), &doc);
        assert_eq!(sel.normalized(), (Pos::new(0, 4), Pos::new(0, 7)));
        assert_eq!(sel.text(&doc), "bar");
        let sel = Selection::select_word(Pos::new(0, 9), &doc);
        assert_eq!(sel.text(&doc), "baz");
    }

    #[test]
    fn select_line_includes_break_except_on_last() {
        let doc = lines(&["abc", "de", "f"]);
        let sel = Selection::select_line(0, &doc);
        assert_eq!(sel.normalized(), (Pos::new(0, 0), Pos::new(1, 0)));
        assert_eq!(sel.text(&doc), "abc\n");
        let sel = Selection::select_line(2, &doc);
        assert_eq!(sel.normalized(), (Pos::new(2, 0), Pos::new(2, 1)));
        assert_eq!(sel.text(&doc), "f");
        // An index past the end is clamped to the last line.
        let sel = Selection::select_line(99, &doc);
        assert_eq!(sel.start(), Pos::new(2, 0));
    }

    #[test]
    fn select_lines_and_select_all() {
        let doc = lines(&["abc", "de", "f"]);
        let sel = Selection::select_lines(0, 1, &doc);
        assert_eq!(sel.text(&doc), "abc\nde\n");
        let sel = Selection::select_lines(2, 1, &doc);
        assert_eq!(sel.text(&doc), "de\nf");
        let all = Selection::select_all(&doc);
        assert_eq!(all.normalized(), (Pos::zero(), Pos::new(2, 1)));
        assert_eq!(all.text(&doc), "abc\nde\nf");
        let empty: Vec<String> = Vec::new();
        assert!(Selection::select_all(&empty).is_empty());
    }

    #[test]
    fn text_and_len_chars_with_unicode() {
        let doc = lines(&["a\u{e9}bc", "\u{1f980}x"]);
        let sel = Selection::from_anchor_head(Pos::new(0, 1), Pos::new(1, 1));
        assert_eq!(sel.text(&doc), "\u{e9}bc\n\u{1f980}");
        // 3 characters + break + 1 character.
        assert_eq!(sel.len_chars(&doc), 5);
        assert!(!sel.is_single_line());
        let single = Selection::from_anchor_head(Pos::new(0, 0), Pos::new(0, 4));
        assert!(single.is_single_line());
        assert_eq!(single.len_chars(&doc), 4);
    }

    #[test]
    fn clamp_limits_to_document() {
        let doc = lines(&["abc", "d"]);
        let mut sel = Selection::from_anchor_head(Pos::new(0, 99), Pos::new(9, 9));
        sel.clamp(&doc);
        assert_eq!(sel.anchor, Pos::new(0, 3));
        assert_eq!(sel.head, Pos::new(1, 1));
        let copy = Selection::new(Pos::new(9, 9)).clamped(&doc);
        assert_eq!(copy.head, Pos::new(1, 1));
    }

    #[test]
    fn expanded_to_lines_keeps_direction() {
        let doc = lines(&["abc", "def", "ghi"]);
        let sel = Selection::from_anchor_head(Pos::new(0, 1), Pos::new(1, 2));
        let expanded = sel.expanded_to_lines(&doc);
        assert_eq!(expanded.text(&doc), "abc\ndef\n");
        assert!(!expanded.is_reversed());

        let backward = Selection::from_anchor_head(Pos::new(1, 2), Pos::new(0, 1));
        let expanded = backward.expanded_to_lines(&doc);
        assert_eq!(expanded.normalized(), (Pos::new(0, 0), Pos::new(2, 0)));
        assert!(expanded.is_reversed());
    }

    #[test]
    fn extend_by_word_and_line() {
        let doc = lines(&["foo bar baz"]);
        let mut sel = Selection::new(Pos::zero());
        sel.extend_word_right(&doc);
        assert_eq!(sel.head, Pos::new(0, 4));
        sel.extend_word_right(&doc);
        assert_eq!(sel.head, Pos::new(0, 8));
        sel.extend_word_left(&doc);
        assert_eq!(sel.head, Pos::new(0, 4));
        sel.extend_to_line_end(&doc);
        assert_eq!(sel.head, Pos::new(0, 11));
        sel.extend_to_line_start(&doc);
        assert_eq!(sel.head, Pos::zero());
    }

    #[test]
    fn mode_cycle_and_names() {
        assert_eq!(SelectionMode::default(), SelectionMode::Char);
        assert_eq!(SelectionMode::Char.next(), SelectionMode::Line);
        assert_eq!(SelectionMode::Line.next(), SelectionMode::Block);
        assert_eq!(SelectionMode::Block.next(), SelectionMode::Char);
        assert_eq!(SelectionMode::Block.name(), "block");
    }

    #[test]
    fn block_normalized_independently_per_axis() {
        // Anchor at bottom right, head at top left.
        let block = BlockSelection::new(Pos::new(3, 8), Pos::new(1, 2));
        assert_eq!(block.normalized(), (Pos::new(1, 2), Pos::new(3, 8)));
        assert_eq!(block.line_range(), (1, 3));
        assert_eq!(block.col_range(), (2, 8));
        assert_eq!(block.width(), 6);
        assert_eq!(block.height(), 3);
        assert!(!block.is_empty());
        // Crossed corners: anchor at top right.
        let crossed = BlockSelection::new(Pos::new(1, 8), Pos::new(3, 2));
        assert_eq!(crossed.normalized(), (Pos::new(1, 2), Pos::new(3, 8)));
    }

    #[test]
    fn empty_and_single_line_block() {
        let empty = BlockSelection::empty_at(Pos::new(2, 2));
        assert!(empty.is_empty());
        assert_eq!(empty.width(), 0);
        assert_eq!(empty.height(), 1);
        let single = BlockSelection::new(Pos::new(0, 1), Pos::new(0, 4));
        assert_eq!(single.height(), 1);
        assert_eq!(single.width(), 3);
    }

    #[test]
    fn block_extract() {
        let doc = lines(&["abcdef", "ghijkl", "mnopqr"]);
        let block = BlockSelection::new(Pos::new(0, 1), Pos::new(2, 4));
        assert_eq!(block.extract(&doc), vec!["bcd", "hij", "nop"]);
        assert_eq!(block.text(&doc), "bcd\nhij\nnop");
        assert_eq!(block.len_chars(&doc), 9);
    }

    #[test]
    fn block_extract_short_lines_without_padding() {
        let doc = lines(&["abcdef", "gh", "", "mnopqr"]);
        let block = BlockSelection::new(Pos::new(0, 2), Pos::new(3, 5));
        assert_eq!(block.extract(&doc), vec!["cde", "", "", "opq"]);
        assert_eq!(block.len_chars(&doc), 6);
        // A line ending inside the block contributes up to its end.
        let doc = lines(&["abcdef", "ghij"]);
        let block = BlockSelection::new(Pos::new(0, 2), Pos::new(1, 5));
        assert_eq!(block.extract(&doc), vec!["cde", "ij"]);
    }

    #[test]
    fn block_extract_unicode_and_outside_document() {
        let doc = lines(&["a\u{e9}bc!", "xy\u{1f980}z"]);
        let block = BlockSelection::new(Pos::new(0, 1), Pos::new(2, 3));
        assert_eq!(block.extract(&doc), vec!["\u{e9}b", "y\u{1f980}", ""]);
    }

    #[test]
    fn block_contains_and_extend() {
        let mut block = BlockSelection::new(Pos::new(1, 2), Pos::new(1, 2));
        block.extend_to(Pos::new(3, 5));
        assert!(block.contains(Pos::new(1, 2)));
        assert!(block.contains(Pos::new(3, 4)));
        assert!(!block.contains(Pos::new(3, 5)));
        assert!(!block.contains(Pos::new(0, 3)));
        assert!(!block.contains(Pos::new(2, 1)));
        let sel = block.to_selection();
        assert_eq!(sel.normalized(), (Pos::new(1, 2), Pos::new(3, 5)));
    }

    #[test]
    fn modal_selection_by_character() {
        let doc = lines(&["abc", "def"]);
        let mut modal = ModalSelection::new(Pos::new(0, 1));
        assert!(modal.is_empty());
        modal.begin(Pos::new(0, 1), SelectionMode::Char);
        modal.extend_to(Pos::new(1, 2), &doc);
        assert_eq!(modal.text(&doc), "bc\nde");
        assert_eq!(modal.head(), Pos::new(1, 2));
        modal.collapse(Pos::new(1, 2));
        assert!(modal.is_empty());
        assert_eq!(modal.mode, SelectionMode::Char);
    }

    #[test]
    fn modal_selection_by_line() {
        let doc = lines(&["abc", "def", "ghi"]);
        let mut modal = ModalSelection::new(Pos::zero());
        modal.begin(Pos::new(0, 1), SelectionMode::Line);
        modal.extend_to(Pos::new(1, 1), &doc);
        // Downwards, it rounds to include the last line's break.
        assert_eq!(modal.selection.normalized(), (Pos::new(0, 1), Pos::new(2, 0)));
        // Upwards from line 2, it stops at the start of the head's line.
        let mut modal = ModalSelection::new(Pos::zero());
        modal.begin(Pos::new(2, 1), SelectionMode::Line);
        modal.extend_to(Pos::new(0, 2), &doc);
        assert_eq!(modal.selection.head, Pos::new(0, 0));
        assert!(modal.selection.is_reversed());
    }

    #[test]
    fn modal_block_selection() {
        let doc = lines(&["abcdef", "ghijkl"]);
        let mut modal = ModalSelection::new(Pos::zero());
        modal.begin(Pos::new(0, 1), SelectionMode::Block);
        modal.extend_to(Pos::new(1, 4), &doc);
        assert_eq!(modal.text(&doc), "bcd\nhij");
        assert_eq!(modal.head(), Pos::new(1, 4));
        assert!(!modal.is_empty());
    }
}
