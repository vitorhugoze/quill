//! The document being edited: a list of lines of text.
//!
//! Representation and invariants:
//! - The text is stored as a `Vec<String>`, one `String` per line, **without**
//!   newline characters. Line breaks exist only implicitly
//!   between consecutive lines.
//! - There is always at least one line. An empty document is `[""]`, never
//!   `[]`, so that every valid position has a line to live on.
//! - Columns are Unicode character indices (see [`crate::cursor`]),
//!   converted to bytes only when slicing a line.
//! - [`Document::from_text`] accepts `\n` and `\r\n` (and a lone `\r`) and
//!   normalizes everything to the internal representation. Text ending in a
//!   line break produces a final empty line: `"a\n"` becomes
//!   `["a", ""]`, exactly as an editor shows the cursor on the new line
//!   after pressing Enter. There is no "phantom line" beyond that one.
//! - All operations clamp out-of-range positions and indices instead
//!   of panicking.

use crate::cursor::{byte_index, char_len, clamp_pos, slice_chars, Pos};

/// A text document: lines without breaks, always at least one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Document {
    lines: Vec<String>,
}

impl Default for Document {
    fn default() -> Self {
        Document::new()
    }
}

impl From<&str> for Document {
    fn from(text: &str) -> Self {
        Document::from_text(text)
    }
}

impl From<String> for Document {
    fn from(text: String) -> Self {
        Document::from_text(&text)
    }
}

/// Splits `text` into lines, accepting `\n`, `\r\n`, and `\r`.
///
/// `"a\n"` produces `["a", ""]`; `""` produces `[""]`. It is the same rule as
/// [`Document::from_text`], exposed for callers that only need the split.
pub fn split_lines(text: &str) -> Vec<String> {
    let mut lines = Vec::new();
    let mut current = String::new();
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                lines.push(std::mem::take(&mut current));
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                lines.push(std::mem::take(&mut current));
            }
            _ => current.push(c),
        }
    }
    lines.push(current);
    lines
}

impl Document {
    /// An empty document: a single empty line.
    pub fn new() -> Self {
        Document {
            lines: vec![String::new()],
        }
    }

    /// Builds a document from text, normalizing line breaks.
    /// See the module documentation for the final-line rule.
    pub fn from_text(text: &str) -> Self {
        Document {
            lines: split_lines(text),
        }
    }

    /// Replaces all content with the given text.
    pub fn set_text(&mut self, text: &str) {
        self.lines = split_lines(text);
    }

    /// Empties the document, back to a single empty line.
    pub fn clear(&mut self) {
        self.lines.clear();
        self.lines.push(String::new());
    }

    /// All lines, without line breaks.
    pub fn lines(&self) -> &[String] {
        &self.lines
    }

    /// Number of lines; always at least 1.
    pub fn line_count(&self) -> usize {
        self.lines.len()
    }

    /// Line `index`, or `""` if the index is outside the document.
    pub fn line(&self, index: usize) -> &str {
        self.lines.get(index).map(|s| s.as_str()).unwrap_or("")
    }

    /// Length of line `index` in Unicode characters (0 if it does not exist).
    pub fn line_char_len(&self, index: usize) -> usize {
        char_len(self.line(index))
    }

    /// True if the document has no characters at all.
    pub fn is_empty(&self) -> bool {
        self.lines.len() == 1 && self.lines[0].is_empty()
    }

    /// Total Unicode characters, not counting line breaks.
    pub fn total_chars(&self) -> usize {
        self.lines.iter().map(|line| char_len(line)).sum()
    }

    /// Total characters counting each line break as one character.
    pub fn total_chars_with_newlines(&self) -> usize {
        self.total_chars() + self.lines.len() - 1
    }

    /// Total UTF-8 bytes of the content, not counting line breaks.
    pub fn total_bytes(&self) -> usize {
        self.lines.iter().map(|line| line.len()).sum()
    }

    /// True if `pos` is a valid position in this document.
    pub fn is_valid_pos(&self, pos: Pos) -> bool {
        crate::cursor::is_valid_pos(pos, &self.lines)
    }

    /// Clamps `pos` to a valid position in this document.
    pub fn clamp(&self, pos: Pos) -> Pos {
        clamp_pos(pos, &self.lines)
    }

    /// The position of the end of the document.
    pub fn end_pos(&self) -> Pos {
        crate::cursor::doc_end(&self.lines)
    }

    /// The character at `pos`, or `None` at the end of a line/document.
    /// Line breaks are not document characters and are never
    /// returned here.
    pub fn char_at(&self, pos: Pos) -> Option<char> {
        let pos = self.clamp(pos);
        self.lines[pos.line].chars().nth(pos.col)
    }

    /// Inserts `text` at `pos` and returns the position right after the
    /// inserted text — where the cursor should end up.
    ///
    /// The text may contain line breaks (`\n` or `\r\n`), which split the
    /// current line as many times as needed. Inserting empty text changes
    /// nothing and returns the clamped position.
    pub fn insert_text(&mut self, pos: Pos, text: &str) -> Pos {
        let pos = self.clamp(pos);
        if text.is_empty() {
            return pos;
        }
        let inserted = split_lines(text);
        if inserted.len() == 1 {
            // Common typing case: insert within the line itself.
            let byte = byte_index(&self.lines[pos.line], pos.col);
            self.lines[pos.line].insert_str(byte, &inserted[0]);
            return Pos::new(pos.line, pos.col + char_len(&inserted[0]));
        }
        // Several lines: the first glues onto the prefix, the last takes the
        // suffix of the original line, and the middle ones go in whole.
        let original = std::mem::take(&mut self.lines[pos.line]);
        let byte = byte_index(&original, pos.col);
        let (prefix, suffix) = original.split_at(byte);
        let mut new_lines: Vec<String> = Vec::with_capacity(inserted.len());
        let last = inserted.len() - 1;
        for (i, part) in inserted.into_iter().enumerate() {
            if i == 0 {
                new_lines.push(format!("{prefix}{part}"));
            } else if i == last {
                new_lines.push(format!("{part}{suffix}"));
            } else {
                new_lines.push(part);
            }
        }
        let end_col = char_len(&new_lines[last]) - char_len(suffix);
        let end_line = pos.line + last;
        self.lines.splice(pos.line..=pos.line, new_lines);
        Pos::new(end_line, end_col)
    }

    /// Appends text to the end of the document and returns the final position.
    pub fn append_text(&mut self, text: &str) -> Pos {
        let end = self.end_pos();
        self.insert_text(end, text)
    }

    /// The text between `start` and `end`, with `\n` between lines.
    ///
    /// Positions are clamped and ordered, so the argument order
    /// does not matter.
    pub fn text_range(&self, start: Pos, end: Pos) -> String {
        let (start, end) = Pos::ordered(self.clamp(start), self.clamp(end));
        if start.line == end.line {
            return slice_chars(&self.lines[start.line], start.col, end.col);
        }
        let mut result = String::new();
        result.push_str(&slice_chars(
            &self.lines[start.line],
            start.col,
            char_len(&self.lines[start.line]),
        ));
        for line in (start.line + 1)..end.line {
            result.push('\n');
            result.push_str(&self.lines[line]);
        }
        result.push('\n');
        result.push_str(&slice_chars(&self.lines[end.line], 0, end.col));
        result
    }

    /// Removes the text between `start` and `end` and returns what was removed,
    /// with `\n` between lines — exactly the format that
    /// [`Document::insert_text`] accepts back, which makes undoing a
    /// deletion a simple reinsertion.
    pub fn delete_range(&mut self, start: Pos, end: Pos) -> String {
        let (start, end) = Pos::ordered(self.clamp(start), self.clamp(end));
        if start == end {
            return String::new();
        }
        let removed = self.text_range(start, end);
        if start.line == end.line {
            let line = &mut self.lines[start.line];
            let from = byte_index(line, start.col);
            let to = byte_index(line, end.col);
            line.replace_range(from..to, "");
            return removed;
        }
        // Joins the prefix of the first line with the suffix of the last and
        // discards everything that was between them.
        let prefix = slice_chars(&self.lines[start.line], 0, start.col);
        let suffix = slice_chars(
            &self.lines[end.line],
            end.col,
            char_len(&self.lines[end.line]),
        );
        self.lines[start.line] = format!("{prefix}{suffix}");
        self.lines.drain((start.line + 1)..=end.line);
        removed
    }

    /// Replaces the range with `text`, returning `(removed text,
    /// final insertion position)`. It is the composite operation the
    /// edit history needs.
    pub fn replace_range(&mut self, start: Pos, end: Pos, text: &str) -> (String, Pos) {
        let (start, _) = Pos::ordered(self.clamp(start), self.clamp(end));
        let removed = self.delete_range(start, end);
        let final_pos = self.insert_text(start, text);
        (removed, final_pos)
    }

    /// The whole document as text, joining lines with `eol`
    /// (`"\n"` or `"\r\n"`, matching the original file).
    pub fn to_text(&self, eol: &str) -> String {
        self.lines.join(eol)
    }

    /// Inserts a new line at `index`, pushing the others down.
    ///
    /// Indices past the end append at the end. If `text` contains line
    /// breaks, each piece becomes a line. Returns the index of the first
    /// inserted line.
    pub fn insert_line(&mut self, index: usize, text: &str) -> usize {
        let index = index.min(self.lines.len());
        let new_lines = split_lines(text);
        self.lines.splice(index..index, new_lines);
        index
    }

    /// Removes line `index` and returns its content, or `None` if the index
    /// does not exist. Removing the only line leaves an empty document (`[""]`),
    /// keeping the at-least-one-line invariant.
    pub fn delete_line(&mut self, index: usize) -> Option<String> {
        if index >= self.lines.len() {
            return None;
        }
        let removed = self.lines.remove(index);
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        Some(removed)
    }

    /// Duplicates line `index` right below it. Returns the index of the copy,
    /// or `None` if the line does not exist.
    pub fn duplicate_line(&mut self, index: usize) -> Option<usize> {
        let copy = self.lines.get(index)?.clone();
        self.lines.insert(index + 1, copy);
        Some(index + 1)
    }

    /// Swaps line `index` with the one above. False if it is already first or
    /// the index does not exist.
    pub fn move_line_up(&mut self, index: usize) -> bool {
        if index == 0 || index >= self.lines.len() {
            return false;
        }
        self.lines.swap(index - 1, index);
        true
    }

    /// Swaps line `index` with the one below. False if it is already last or
    /// the index does not exist.
    pub fn move_line_down(&mut self, index: usize) -> bool {
        if index + 1 >= self.lines.len() {
            return false;
        }
        self.lines.swap(index, index + 1);
        true
    }

    /// Moves line `from` to position `to`, shifting the ones in between.
    /// Out-of-range indices are clamped. Returns the final index.
    pub fn move_line(&mut self, from: usize, to: usize) -> usize {
        let from = from.min(self.lines.len() - 1);
        let to = to.min(self.lines.len() - 1);
        if from != to {
            let line = self.lines.remove(from);
            self.lines.insert(to, line);
        }
        to
    }

    /// Joins line `index` with the next one, removing the break between them.
    ///
    /// Returns the join position (end of the line's original content), or
    /// `None` if there is no next line. No space is added: the caller
    /// decides whether it wants one.
    pub fn join_lines(&mut self, index: usize) -> Option<Pos> {
        if index + 1 >= self.lines.len() {
            return None;
        }
        let join_col = char_len(&self.lines[index]);
        let next = self.lines.remove(index + 1);
        self.lines[index].push_str(&next);
        Some(Pos::new(index, join_col))
    }

    /// Splits the line at `pos`, moving the suffix to a new line below.
    /// Returns the start of the new line, where the cursor lands after Enter.
    pub fn split_line(&mut self, pos: Pos) -> Pos {
        let pos = self.clamp(pos);
        let byte = byte_index(&self.lines[pos.line], pos.col);
        let suffix = self.lines[pos.line].split_off(byte);
        self.lines.insert(pos.line + 1, suffix);
        Pos::new(pos.line + 1, 0)
    }

    /// Normalizes an inclusive line range, clamped to the document.
    /// Returns `None` when there is no line in the range at all.
    fn line_span(&self, start_line: usize, end_line: usize) -> Option<(usize, usize)> {
        if self.lines.is_empty() {
            return None;
        }
        let (start, end) = if start_line <= end_line {
            (start_line, end_line)
        } else {
            (end_line, start_line)
        };
        if start >= self.lines.len() {
            return None;
        }
        Some((start, end.min(self.lines.len() - 1)))
    }

    /// Prepends `unit` (for example `"    "` or `"\t"`) to each
    /// line in the inclusive range. Empty lines are skipped, so as not to
    /// create invisible spaces for nothing. Returns how many lines changed.
    pub fn indent_range(&mut self, start_line: usize, end_line: usize, unit: &str) -> usize {
        if unit.is_empty() {
            return 0;
        }
        let Some((start, end)) = self.line_span(start_line, end_line) else {
            return 0;
        };
        let mut changed = 0;
        for line in &mut self.lines[start..=end] {
            if !line.is_empty() {
                line.insert_str(0, unit);
                changed += 1;
            }
        }
        changed
    }

    /// Removes one indentation level from each line in the inclusive range.
    ///
    /// If the line starts with `unit`, removes exactly `unit`. Otherwise, removes
    /// a leading tab or up to `char_len(unit)` leading spaces — the
    /// expected Shift+Tab behavior in an inconsistently indented file.
    /// Returns the total number of characters removed.
    pub fn outdent_range(&mut self, start_line: usize, end_line: usize, unit: &str) -> usize {
        let Some((start, end)) = self.line_span(start_line, end_line) else {
            return 0;
        };
        let unit_chars = char_len(unit).max(1);
        let mut removed_total = 0;
        for line in &mut self.lines[start..=end] {
            if !unit.is_empty() && line.starts_with(unit) {
                line.replace_range(0..unit.len(), "");
                removed_total += unit_chars;
            } else if line.starts_with('\t') {
                line.remove(0);
                removed_total += 1;
            } else {
                let spaces = line
                    .chars()
                    .take_while(|c| *c == ' ')
                    .count()
                    .min(unit_chars);
                if spaces > 0 {
                    line.replace_range(0..spaces, "");
                    removed_total += spaces;
                }
            }
        }
        removed_total
    }

    /// Sorts the lines in the inclusive range, ascending or, with
    /// `desc`, descending. The sort is stable and compares line text
    /// as strings (UTF-8 byte order, which coincides with Unicode
    /// code point order).
    pub fn sort_lines(&mut self, start_line: usize, end_line: usize, desc: bool) {
        let Some((start, end)) = self.line_span(start_line, end_line) else {
            return;
        };
        if desc {
            self.lines[start..=end].sort_by(|a, b| b.cmp(a));
        } else {
            self.lines[start..=end].sort();
        }
    }

    /// Reverses the order of the lines in the inclusive range.
    pub fn reverse_lines(&mut self, start_line: usize, end_line: usize) {
        if let Some((start, end)) = self.line_span(start_line, end_line) {
            self.lines[start..=end].reverse();
        }
    }

    /// Removes consecutive duplicate lines in the inclusive range,
    /// keeping the first of each run. Returns how many were removed.
    pub fn dedupe_lines(&mut self, start_line: usize, end_line: usize) -> usize {
        let Some((start, end)) = self.line_span(start_line, end_line) else {
            return 0;
        };
        let before = self.lines.len();
        let mut kept: Vec<String> = Vec::new();
        for line in self.lines.drain(start..=end) {
            if kept.last() != Some(&line) {
                kept.push(line);
            }
        }
        self.lines.splice(start..start, kept);
        if self.lines.is_empty() {
            self.lines.push(String::new());
        }
        before - self.lines.len()
    }

    /// Removes spaces and tabs at the end of every line.
    /// Returns how many lines were changed.
    pub fn trim_trailing_whitespace(&mut self) -> usize {
        let mut changed = 0;
        for line in &mut self.lines {
            let trimmed_len = line.trim_end_matches([' ', '\t']).len();
            if trimmed_len != line.len() {
                line.truncate(trimmed_len);
                changed += 1;
            }
        }
        changed
    }

    /// Ensures the document ends with a line break, that is,
    /// that the last line is empty. Adds an empty line if
    /// needed and returns whether anything changed. An already-empty document
    /// counts as terminated and does not change.
    pub fn ensure_final_newline(&mut self) -> bool {
        if self.lines.last().map(|l| l.is_empty()).unwrap_or(true) {
            false
        } else {
            self.lines.push(String::new());
            true
        }
    }

    /// True if the document ends with a line break (last line
    /// empty) and has some content before it.
    pub fn has_final_newline(&self) -> bool {
        self.lines.len() > 1 && self.lines.last().map(|l| l.is_empty()).unwrap_or(false)
    }

    /// Length in characters of the longest line (0 in an empty document).
    pub fn longest_line_len(&self) -> usize {
        self.lines.iter().map(|line| char_len(line)).max().unwrap_or(0)
    }

    /// Index of the first longest line, for the status bar or for
    /// scrolling to it.
    pub fn longest_line_index(&self) -> usize {
        let mut best = 0;
        let mut best_len = 0;
        for (i, line) in self.lines.iter().enumerate() {
            let len = char_len(line);
            if len > best_len {
                best_len = len;
                best = i;
            }
        }
        best
    }

    /// Average line length in characters. An empty document has
    /// one empty line, so the average is 0.0, never NaN.
    pub fn average_line_len(&self) -> f64 {
        self.total_chars() as f64 / self.lines.len() as f64
    }

    /// How many lines are empty.
    pub fn empty_line_count(&self) -> usize {
        self.lines.iter().filter(|line| line.is_empty()).count()
    }

    /// How many words the document has, splitting on any whitespace.
    /// Useful for the status-bar word count.
    pub fn word_count(&self) -> usize {
        self.lines
            .iter()
            .map(|line| line.split_whitespace().count())
            .sum()
    }

    /// Replaces all content with `lines`, restoring the at-least-one-line
    /// invariant if the list is empty. Line breaks inside the
    /// strings are split into separate lines.
    pub fn set_lines(&mut self, lines: Vec<String>) {
        let mut normalized: Vec<String> = Vec::new();
        for line in lines {
            normalized.extend(split_lines(&line));
        }
        if normalized.is_empty() {
            normalized.push(String::new());
        }
        self.lines = normalized;
    }
}

impl std::fmt::Display for Document {
    /// The document as text with `\n` breaks.
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.to_text("\n"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(text: &str) -> Document {
        Document::from_text(text)
    }

    #[test]
    fn new_document_is_one_empty_line() {
        let d = Document::new();
        assert_eq!(d.line_count(), 1);
        assert_eq!(d.lines(), &["".to_string()]);
        assert!(d.is_empty());
        assert_eq!(d.total_chars(), 0);
        assert_eq!(d.to_text("\n"), "");
        assert_eq!(Document::default(), d);
    }

    #[test]
    fn from_text_accepts_lf_and_crlf() {
        assert_eq!(doc("a\nb\nc").lines(), &["a", "b", "c"]);
        assert_eq!(doc("a\r\nb\r\nc").lines(), &["a", "b", "c"]);
        assert_eq!(doc("a\rb").lines(), &["a", "b"]);
        assert_eq!(doc("a\r\nb\nc\rd").lines(), &["a", "b", "c", "d"]);
    }

    #[test]
    fn from_text_final_empty_line() {
        // Ending with a break produces a final empty line, no phantom.
        assert_eq!(doc("a\n").lines(), &["a", ""]);
        assert_eq!(doc("a\n\n").lines(), &["a", "", ""]);
        assert_eq!(doc("").lines(), &[""]);
        assert_eq!(doc("\n").lines(), &["", ""]);
        assert_eq!(doc("a").lines(), &["a"]);
    }

    #[test]
    fn line_access_and_totals() {
        let d = doc("\u{00e9}\u{00e9}ab\n🦀🦀\n");
        assert_eq!(d.line_count(), 3);
        assert_eq!(d.line(0), "\u{00e9}\u{00e9}ab");
        assert_eq!(d.line(99), "");
        assert_eq!(d.line_char_len(0), 4);
        assert_eq!(d.line_char_len(1), 2);
        assert_eq!(d.line_char_len(99), 0);
        assert!(!d.is_empty());
        assert_eq!(d.total_chars(), 6);
        assert_eq!(d.total_chars_with_newlines(), 8);
        // The accented line = 6 bytes, each 🦀 = 4 bytes.
        assert_eq!(d.total_bytes(), 6 + 8);
        assert_eq!(d.end_pos(), Pos::new(2, 0));
    }

    #[test]
    fn insert_text_simple_returns_final_position() {
        let mut d = doc("hello world");
        let end = d.insert_text(Pos::new(0, 5), ",");
        assert_eq!(end, Pos::new(0, 6));
        assert_eq!(d.to_text("\n"), "hello, world");
        let end = d.insert_text(Pos::zero(), ">> ");
        assert_eq!(end, Pos::new(0, 3));
        assert_eq!(d.line(0), ">> hello, world");
    }

    #[test]
    fn insert_text_with_breaks() {
        let mut d = doc("abcd");
        let end = d.insert_text(Pos::new(0, 2), "X\nY\nZ");
        assert_eq!(d.lines(), &["abX", "Y", "Zcd"]);
        assert_eq!(end, Pos::new(2, 1));
        // CRLF in the inserted text also becomes a single break.
        let end = d.insert_text(Pos::new(1, 0), "p\r\nq");
        assert_eq!(d.lines(), &["abX", "p", "qY", "Zcd"]);
        assert_eq!(end, Pos::new(2, 1));
    }

    #[test]
    fn insert_text_empty_and_out_of_range() {
        let mut d = doc("abc");
        assert_eq!(d.insert_text(Pos::new(0, 1), ""), Pos::new(0, 1));
        assert_eq!(d.to_text("\n"), "abc");
        // A position past the end is clamped to the end of the document.
        let end = d.insert_text(Pos::new(50, 50), "!");
        assert_eq!(end, Pos::new(0, 4));
        assert_eq!(d.to_text("\n"), "abc!");
    }

    #[test]
    fn insert_text_unicode_does_not_split_characters() {
        let mut d = doc("r\u{00e9}sum\u{00e9}");
        d.insert_text(Pos::new(0, 3), "X");
        assert_eq!(d.line(0), "r\u{00e9}sXum\u{00e9}");
        let mut d = doc("a🦀b");
        d.insert_text(Pos::new(0, 2), "\u{00e7}");
        assert_eq!(d.line(0), "a🦀\u{00e7}b");
    }

    #[test]
    fn delete_range_same_line() {
        let mut d = doc("hello, world");
        let removed = d.delete_range(Pos::new(0, 5), Pos::new(0, 7));
        assert_eq!(removed, ", ");
        assert_eq!(d.line(0), "helloworld");
        // An empty range removes nothing.
        assert_eq!(d.delete_range(Pos::new(0, 2), Pos::new(0, 2)), "");
        assert_eq!(d.line(0), "helloworld");
    }

    #[test]
    fn delete_range_several_lines() {
        let mut d = doc("first\nsecond\nthird");
        let removed = d.delete_range(Pos::new(0, 4), Pos::new(2, 3));
        assert_eq!(removed, "t\nsecond\nthi");
        assert_eq!(d.lines(), &["firsrd"]);
    }

    #[test]
    fn delete_range_reversed_order_and_bounds() {
        let mut d = doc("abc\ndef");
        // Start after end: argument order does not matter.
        let removed = d.delete_range(Pos::new(1, 2), Pos::new(0, 1));
        assert_eq!(removed, "bc\nde");
        assert_eq!(d.lines(), &["af"]);
        // Deleting everything leaves one empty line, never zero lines.
        let removed = d.delete_range(Pos::zero(), Pos::new(99, 99));
        assert_eq!(removed, "af");
        assert_eq!(d.lines(), &[""]);
        assert!(d.is_empty());
    }

    #[test]
    fn text_range_without_modifying() {
        let d = doc("abc\ndef\nghi");
        assert_eq!(d.text_range(Pos::new(0, 1), Pos::new(0, 3)), "bc");
        assert_eq!(d.text_range(Pos::new(0, 1), Pos::new(2, 2)), "bc\ndef\ngh");
        assert_eq!(d.text_range(Pos::new(2, 2), Pos::new(0, 1)), "bc\ndef\ngh");
        assert_eq!(d.text_range(Pos::zero(), d.end_pos()), "abc\ndef\nghi");
        assert_eq!(d.text_range(Pos::new(1, 1), Pos::new(1, 1)), "");
    }

    #[test]
    fn reinserting_removed_text_restores() {
        // The property that undo depends on.
        let original = "one\n\ntwo three\nfour";
        let mut d = doc(original);
        let removed = d.delete_range(Pos::new(0, 1), Pos::new(2, 4));
        assert_ne!(d.to_text("\n"), original);
        d.insert_text(Pos::new(0, 1), &removed);
        assert_eq!(d.to_text("\n"), original);
    }

    #[test]
    fn replace_range_returns_removed_and_end() {
        let mut d = doc("the cat sleeps");
        let (removed, end) = d.replace_range(Pos::new(0, 4), Pos::new(0, 7), "dog");
        assert_eq!(removed, "cat");
        assert_eq!(end, Pos::new(0, 7));
        assert_eq!(d.line(0), "the dog sleeps");
    }

    #[test]
    fn to_text_with_chosen_eol() {
        let d = doc("a\nb\n");
        assert_eq!(d.to_text("\n"), "a\nb\n");
        assert_eq!(d.to_text("\r\n"), "a\r\nb\r\n");
        assert_eq!(format!("{d}"), "a\nb\n");
        // Round-tripping preserves the document.
        assert_eq!(doc(&d.to_text("\r\n")), d);
    }

    #[test]
    fn insert_and_delete_line() {
        let mut d = doc("a\nc");
        assert_eq!(d.insert_line(1, "b"), 1);
        assert_eq!(d.lines(), &["a", "b", "c"]);
        assert_eq!(d.insert_line(99, "z"), 3);
        assert_eq!(d.lines(), &["a", "b", "c", "z"]);
        // Text with a break inserts several lines at once.
        d.insert_line(0, "x\ny");
        assert_eq!(d.lines(), &["x", "y", "a", "b", "c", "z"]);
        assert_eq!(d.delete_line(0), Some("x".to_string()));
        assert_eq!(d.delete_line(99), None);
        assert_eq!(d.lines(), &["y", "a", "b", "c", "z"]);
    }

    #[test]
    fn delete_only_line_leaves_empty_document() {
        let mut d = doc("only this");
        assert_eq!(d.delete_line(0), Some("only this".to_string()));
        assert_eq!(d.lines(), &[""]);
        assert!(d.is_empty());
    }

    #[test]
    fn duplicate_line() {
        let mut d = doc("a\nb");
        assert_eq!(d.duplicate_line(0), Some(1));
        assert_eq!(d.lines(), &["a", "a", "b"]);
        assert_eq!(d.duplicate_line(2), Some(3));
        assert_eq!(d.lines(), &["a", "a", "b", "b"]);
        assert_eq!(d.duplicate_line(99), None);
    }

    #[test]
    fn move_line_up_down() {
        let mut d = doc("a\nb\nc");
        assert!(!d.move_line_up(0));
        assert!(d.move_line_up(2));
        assert_eq!(d.lines(), &["a", "c", "b"]);
        assert!(d.move_line_down(0));
        assert_eq!(d.lines(), &["c", "a", "b"]);
        assert!(!d.move_line_down(2));
        assert!(!d.move_line_up(99));
        assert!(!d.move_line_down(99));
    }

    #[test]
    fn move_line_to_position() {
        let mut d = doc("a\nb\nc\nd");
        assert_eq!(d.move_line(0, 2), 2);
        assert_eq!(d.lines(), &["b", "c", "a", "d"]);
        assert_eq!(d.move_line(3, 0), 0);
        assert_eq!(d.lines(), &["d", "b", "c", "a"]);
        assert_eq!(d.move_line(1, 1), 1);
        assert_eq!(d.lines(), &["d", "b", "c", "a"]);
    }

    #[test]
    fn join_and_split_line() {
        let mut d = doc("foo\nbar\nbaz");
        assert_eq!(d.join_lines(0), Some(Pos::new(0, 3)));
        assert_eq!(d.lines(), &["foobar", "baz"]);
        assert_eq!(d.join_lines(1), None);
        let end = d.split_line(Pos::new(0, 3));
        assert_eq!(end, Pos::new(1, 0));
        assert_eq!(d.lines(), &["foo", "bar", "baz"]);
        // Splitting at the start and end of the line.
        d.split_line(Pos::new(0, 0));
        assert_eq!(d.lines(), &["", "foo", "bar", "baz"]);
        d.split_line(Pos::new(3, 3));
        assert_eq!(d.lines(), &["", "foo", "bar", "baz", ""]);
    }

    #[test]
    fn indent_range_skips_empty_lines() {
        let mut d = doc("a\n\nb\nc");
        let changed = d.indent_range(0, 2, "    ");
        assert_eq!(changed, 2);
        assert_eq!(d.lines(), &["    a", "", "    b", "c"]);
        // A reversed range past the end also works.
        assert_eq!(d.indent_range(99, 3, "\t"), 1);
        assert_eq!(d.line(3), "\tc");
        assert_eq!(d.indent_range(0, 3, ""), 0);
    }

    #[test]
    fn outdent_range_removes_unit() {
        let mut d = doc("    a\n        b\nc");
        let removed = d.outdent_range(0, 2, "    ");
        assert_eq!(removed, 8);
        assert_eq!(d.lines(), &["a", "    b", "c"]);
    }

    #[test]
    fn outdent_range_inconsistent_indentation() {
        // Two spaces when the unit is four: removes both.
        // A tab when the unit is spaces: removes the tab.
        let mut d = doc("  a\n\tb\n     c");
        let removed = d.outdent_range(0, 2, "    ");
        assert_eq!(removed, 2 + 1 + 4);
        assert_eq!(d.lines(), &["a", "b", " c"]);
    }

    #[test]
    fn sort_lines_ascending_and_descending() {
        let mut d = doc("banana\napple\ncherry");
        d.sort_lines(0, 2, false);
        assert_eq!(d.lines(), &["apple", "banana", "cherry"]);
        d.sort_lines(0, 2, true);
        assert_eq!(d.lines(), &["cherry", "banana", "apple"]);
        // Only the requested range is sorted.
        let mut d = doc("z\nb\na\ny");
        d.sort_lines(1, 2, false);
        assert_eq!(d.lines(), &["z", "a", "b", "y"]);
    }

    #[test]
    fn reverse_and_dedupe_lines() {
        let mut d = doc("a\nb\nc\nd");
        d.reverse_lines(1, 3);
        assert_eq!(d.lines(), &["a", "d", "c", "b"]);
        let mut d = doc("a\na\nb\nb\nb\na");
        assert_eq!(d.dedupe_lines(0, 5), 3);
        assert_eq!(d.lines(), &["a", "b", "a"]);
    }

    #[test]
    fn trim_trailing_whitespace() {
        let mut d = doc("a   \nb\t\nc\nd e  ");
        assert_eq!(d.trim_trailing_whitespace(), 3);
        assert_eq!(d.lines(), &["a", "b", "c", "d e"]);
        assert_eq!(d.trim_trailing_whitespace(), 0);
    }

    #[test]
    fn ensure_final_newline() {
        let mut d = doc("abc");
        assert!(!d.has_final_newline());
        assert!(d.ensure_final_newline());
        assert_eq!(d.lines(), &["abc", ""]);
        assert!(d.has_final_newline());
        assert!(!d.ensure_final_newline());
        let mut empty = Document::new();
        assert!(!empty.ensure_final_newline());
        assert_eq!(empty.lines(), &[""]);
    }

    #[test]
    fn statistics() {
        let d = doc("a\nabcd\nab\n");
        assert_eq!(d.longest_line_len(), 4);
        assert_eq!(d.longest_line_index(), 1);
        assert_eq!(d.average_line_len(), 7.0 / 4.0);
        assert_eq!(d.empty_line_count(), 1);
        let d = doc("one two\nthree  four five");
        assert_eq!(d.word_count(), 5);
        let empty = Document::new();
        assert_eq!(empty.longest_line_len(), 0);
        assert_eq!(empty.average_line_len(), 0.0);
        assert_eq!(empty.word_count(), 0);
    }

    #[test]
    fn set_text_clear_and_set_lines() {
        let mut d = doc("old");
        d.set_text("new\ntext");
        assert_eq!(d.lines(), &["new", "text"]);
        d.clear();
        assert!(d.is_empty());
        d.set_lines(vec!["a\nb".to_string(), "c".to_string()]);
        assert_eq!(d.lines(), &["a", "b", "c"]);
        d.set_lines(Vec::new());
        assert_eq!(d.lines(), &[""]);
    }

    #[test]
    fn char_at_and_clamp() {
        let d = doc("caf\u{00e9}\nxy");
        assert_eq!(d.char_at(Pos::new(0, 3)), Some('\u{00e9}'));
        assert_eq!(d.char_at(Pos::new(0, 4)), None);
        assert_eq!(d.char_at(Pos::new(9, 9)), None);
        assert_eq!(d.clamp(Pos::new(9, 9)), Pos::new(1, 2));
        assert!(d.is_valid_pos(Pos::new(1, 2)));
        assert!(!d.is_valid_pos(Pos::new(1, 3)));
    }

    #[test]
    fn append_text() {
        let mut d = doc("start");
        let end = d.append_text("\nend");
        assert_eq!(end, Pos::new(1, 3));
        assert_eq!(d.to_text("\n"), "start\nend");
    }

    #[test]
    fn from_conversions() {
        let d: Document = "a\nb".into();
        assert_eq!(d.line_count(), 2);
        let d: Document = String::from("a\nb\nc").into();
        assert_eq!(d.line_count(), 3);
    }
}
