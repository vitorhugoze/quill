//! Cursor positions and movement.
//!
//! Conventions used throughout the editor:
//! - `Pos::line` is a zero-based line index.
//! - `Pos::col` is an index of **Unicode characters** (`char`) within the
//!   line, never a byte index. So `"a\u{e9}bc"` has 4 columns, even though
//!   it takes 5 bytes in UTF-8.
//! - A valid position satisfies `line < lines.len()` (or the document is
//!   empty) and `col <= char_len(&lines[line])`. The column may point just
//!   past the last character: that is where the cursor sits at end of line.
//! - Every function here accepts positions outside the document and clamps
//!   them instead of panicking. Callers do not need to validate first,
//!   which simplifies handling of terminal events.

use std::cmp::Ordering;
use std::fmt;

/// A position in the document: line and column in Unicode characters.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub struct Pos {
    pub line: usize,
    pub col: usize,
}

impl Pos {
    /// Creates a position from a line and column (both zero-based).
    pub const fn new(line: usize, col: usize) -> Self {
        Pos { line, col }
    }

    /// The starting position of the document: first line, first column.
    pub const fn zero() -> Self {
        Pos { line: 0, col: 0 }
    }

    /// True if this is the starting position of the document.
    pub const fn is_zero(self) -> bool {
        self.line == 0 && self.col == 0
    }

    /// The smaller of the two positions in document order.
    pub fn min(self, other: Pos) -> Pos {
        if self <= other {
            self
        } else {
            other
        }
    }

    /// The larger of the two positions in document order.
    pub fn max(self, other: Pos) -> Pos {
        if self >= other {
            self
        } else {
            other
        }
    }

    /// Orders a pair of positions, returning `(start, end)`.
    ///
    /// Useful for normalizing selections and deletion ranges, which the
    /// user can produce in either direction.
    pub fn ordered(a: Pos, b: Pos) -> (Pos, Pos) {
        if a <= b {
            (a, b)
        } else {
            (b, a)
        }
    }

    /// Compares only the lines, ignoring the columns.
    pub fn cmp_line(self, other: Pos) -> Ordering {
        self.line.cmp(&other.line)
    }

    /// True if the two positions are on the same line.
    pub const fn same_line(self, other: Pos) -> bool {
        self.line == other.line
    }

    /// Shifts the column by `delta` characters, saturating at zero.
    ///
    /// It does not know the document, so it does not clamp to the end of
    /// the line; use [`clamp_pos`] afterwards if you need a valid position.
    pub fn shifted_col(self, delta: isize) -> Pos {
        let col = if delta >= 0 {
            self.col.saturating_add(delta as usize)
        } else {
            self.col.saturating_sub(delta.unsigned_abs())
        };
        Pos::new(self.line, col)
    }

    /// Shifts the line by `delta`, saturating at zero and keeping the column.
    pub fn shifted_line(self, delta: isize) -> Pos {
        let line = if delta >= 0 {
            self.line.saturating_add(delta as usize)
        } else {
            self.line.saturating_sub(delta.unsigned_abs())
        };
        Pos::new(line, self.col)
    }
}

impl fmt::Display for Pos {
    /// Formats as 1-based `line:column`, the way editors show it in the
    /// status bar (for example, `3:14`).
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}", self.line + 1, self.col + 1)
    }
}

impl From<(usize, usize)> for Pos {
    fn from((line, col): (usize, usize)) -> Self {
        Pos::new(line, col)
    }
}

impl From<Pos> for (usize, usize) {
    fn from(pos: Pos) -> Self {
        (pos.line, pos.col)
    }
}

/// Character class for word-movement purposes.
///
/// Splitting into three classes makes `Ctrl+Arrow` stop at the boundaries
/// between identifiers, whitespace and punctuation, as in typical editors:
/// in `foo(bar)`, the stops are before `foo`, `(`, `bar` and `)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CharClass {
    /// Letters, digits and `_`: the characters of an identifier.
    Word,
    /// Spaces, tabs and other whitespace.
    Space,
    /// Everything else: punctuation, symbols, operators.
    Punct,
}

/// Classifies a character for word movement.
///
/// Accented letters and letters from other alphabets count as
/// [`CharClass::Word`], since `char::is_alphanumeric` is Unicode-aware.
pub fn char_class(c: char) -> CharClass {
    if c.is_whitespace() {
        CharClass::Space
    } else if c.is_alphanumeric() || c == '_' {
        CharClass::Word
    } else {
        CharClass::Punct
    }
}

/// Number of Unicode characters in `s` (not bytes, not screen columns).
pub fn char_len(s: &str) -> usize {
    s.chars().count()
}

/// Converts a character column to the corresponding byte index.
///
/// Columns past the end return `s.len()`. The result is always a valid
/// character boundary, safe for slicing `s`.
pub fn byte_index(s: &str, char_col: usize) -> usize {
    match s.char_indices().nth(char_col) {
        Some((idx, _)) => idx,
        None => s.len(),
    }
}

/// Converts a byte index to the corresponding character column.
///
/// If `byte_idx` falls in the middle of a multi-byte character, the result
/// is that character's column (it rounds down). Indices past the end
/// return [`char_len`].
pub fn char_index(s: &str, byte_idx: usize) -> usize {
    for (col, (idx, c)) in s.char_indices().enumerate() {
        if byte_idx < idx + c.len_utf8() {
            return col;
        }
    }
    char_len(s)
}

/// The character at the given column, or `None` if the column is at the
/// end of the line or beyond it.
pub fn char_at(s: &str, char_col: usize) -> Option<char> {
    s.chars().nth(char_col)
}

/// Slices `s` between two character columns, returning a `String`.
///
/// The columns are clamped to the line length and ordered, so any pair
/// of values produces a sensible result.
pub fn slice_chars(s: &str, start_col: usize, end_col: usize) -> String {
    let (start, end) = if start_col <= end_col {
        (start_col, end_col)
    } else {
        (end_col, start_col)
    };
    let from = byte_index(s, start);
    let to = byte_index(s, end);
    s[from..to].to_string()
}

/// Clamps `pos` to a valid position within `lines`.
///
/// A document with no lines (empty `lines`) has a single valid position,
/// [`Pos::zero`], which is what this function returns in that case.
pub fn clamp_pos(pos: Pos, lines: &[String]) -> Pos {
    if lines.is_empty() {
        return Pos::zero();
    }
    let line = pos.line.min(lines.len() - 1);
    let col = pos.col.min(char_len(&lines[line]));
    Pos::new(line, col)
}

/// True if `pos` is already a valid position in `lines`, without clamping.
pub fn is_valid_pos(pos: Pos, lines: &[String]) -> bool {
    match lines.get(pos.line) {
        Some(text) => pos.col <= char_len(text),
        None => lines.is_empty() && pos == Pos::zero(),
    }
}

/// Length in characters of line `line`, or 0 if it does not exist.
pub fn line_len(lines: &[String], line: usize) -> usize {
    lines.get(line).map(|text| char_len(text)).unwrap_or(0)
}

/// Moves the cursor `amount` characters to the left.
///
/// On reaching the start of a line, it continues at the end of the
/// previous line, like an editor's left arrow; it stops at the document start.
pub fn move_left(pos: Pos, lines: &[String], amount: usize) -> Pos {
    let mut pos = clamp_pos(pos, lines);
    let mut remaining = amount;
    while remaining > 0 {
        if pos.col > 0 {
            let step = remaining.min(pos.col);
            pos.col -= step;
            remaining -= step;
        } else if pos.line > 0 {
            // Crossing the line break counts as one step.
            pos.line -= 1;
            pos.col = line_len(lines, pos.line);
            remaining -= 1;
        } else {
            break;
        }
    }
    pos
}

/// Moves the cursor `amount` characters to the right.
///
/// On reaching the end of a line, it continues at the start of the next
/// line. It stops at the end of the document.
pub fn move_right(pos: Pos, lines: &[String], amount: usize) -> Pos {
    let mut pos = clamp_pos(pos, lines);
    let mut remaining = amount;
    while remaining > 0 {
        let len = line_len(lines, pos.line);
        if pos.col < len {
            let step = remaining.min(len - pos.col);
            pos.col += step;
            remaining -= step;
        } else if pos.line + 1 < lines.len() {
            pos.line += 1;
            pos.col = 0;
            remaining -= 1;
        } else {
            break;
        }
    }
    pos
}

/// Moves the cursor `amount` lines up, aiming for column `goal_col`.
///
/// The "goal column" is what lets the cursor cross a short line and return
/// to its original column on the next line: the caller keeps `goal_col`
/// across vertical movements and only updates it on horizontal movement or
/// editing. The resulting column is clamped to the destination line's
/// length, but `goal_col` itself is not changed.
pub fn move_up(pos: Pos, lines: &[String], amount: usize, goal_col: usize) -> Pos {
    let pos = clamp_pos(pos, lines);
    let line = pos.line.saturating_sub(amount);
    Pos::new(line, goal_col.min(line_len(lines, line)))
}

/// Moves the cursor `amount` lines down, aiming for column `goal_col`.
///
/// See [`move_up`] for an explanation of the goal column.
pub fn move_down(pos: Pos, lines: &[String], amount: usize, goal_col: usize) -> Pos {
    if lines.is_empty() {
        return Pos::zero();
    }
    let pos = clamp_pos(pos, lines);
    let line = pos.line.saturating_add(amount).min(lines.len() - 1);
    Pos::new(line, goal_col.min(line_len(lines, line)))
}

/// Start of the current line (column zero).
pub fn line_start(pos: Pos, lines: &[String]) -> Pos {
    Pos::new(clamp_pos(pos, lines).line, 0)
}

/// End of the current line (just past the last character).
pub fn line_end(pos: Pos, lines: &[String]) -> Pos {
    let pos = clamp_pos(pos, lines);
    Pos::new(pos.line, line_len(lines, pos.line))
}

/// Column of the first non-whitespace character in the line, or the
/// line's length if it is all whitespace (or empty).
pub fn first_non_space_col(text: &str) -> usize {
    text.chars()
        .position(|c| !c.is_whitespace())
        .unwrap_or_else(|| char_len(text))
}

/// Position of the first non-whitespace character of the current line.
///
/// This is the usual Home-key target in editors that toggle between the
/// indentation and column zero; combine with [`line_start`] to toggle.
pub fn first_non_space(pos: Pos, lines: &[String]) -> Pos {
    let pos = clamp_pos(pos, lines);
    let col = lines
        .get(pos.line)
        .map(|text| first_non_space_col(text))
        .unwrap_or(0);
    Pos::new(pos.line, col)
}

/// "Smart" Home: if the cursor is not at the indentation, it goes to the
/// first non-whitespace character; if it is already there, to column zero.
pub fn smart_home(pos: Pos, lines: &[String]) -> Pos {
    let pos = clamp_pos(pos, lines);
    let indent = first_non_space(pos, lines);
    if pos.col == indent.col && indent.col != 0 {
        line_start(pos, lines)
    } else {
        indent
    }
}

/// Start of the document.
pub fn doc_start() -> Pos {
    Pos::zero()
}

/// End of the document: end of the last line.
pub fn doc_end(lines: &[String]) -> Pos {
    if lines.is_empty() {
        return Pos::zero();
    }
    let last = lines.len() - 1;
    Pos::new(last, line_len(lines, last))
}

/// Character immediately before `pos`, crossing lines.
///
/// Returns `Some('\n')` when `pos` is at the start of a line other than
/// the first, and `None` at the start of the document.
pub fn char_before(pos: Pos, lines: &[String]) -> Option<char> {
    let pos = clamp_pos(pos, lines);
    if pos.col > 0 {
        char_at(&lines[pos.line], pos.col - 1)
    } else if pos.line > 0 {
        Some('\n')
    } else {
        None
    }
}

/// Character immediately after `pos`, crossing lines.
///
/// Returns `Some('\n')` when `pos` is at the end of a line other than
/// the last, and `None` at the end of the document.
pub fn char_after(pos: Pos, lines: &[String]) -> Option<char> {
    let pos = clamp_pos(pos, lines);
    if lines.is_empty() {
        return None;
    }
    if pos.col < line_len(lines, pos.line) {
        char_at(&lines[pos.line], pos.col)
    } else if pos.line + 1 < lines.len() {
        Some('\n')
    } else {
        None
    }
}

/// Moves to the start of the previous word (`Ctrl+Left`).
///
/// Skips whitespace (including line breaks) and then moves back to the
/// start of the run of characters of the same class. In `foo  bar`, from
/// the end of `bar` the target is the start of `bar`; repeating it, the
/// start of `foo`.
pub fn word_left(pos: Pos, lines: &[String]) -> Pos {
    let mut pos = clamp_pos(pos, lines);
    // First skip any whitespace to the left.
    loop {
        match char_before(pos, lines) {
            Some(c) if char_class(c) == CharClass::Space => {
                pos = move_left(pos, lines, 1);
            }
            _ => break,
        }
    }
    // Then move back while the class matches the first character's.
    if let Some(first) = char_before(pos, lines) {
        let class = char_class(first);
        while let Some(c) = char_before(pos, lines) {
            if char_class(c) != class {
                break;
            }
            pos = move_left(pos, lines, 1);
        }
    }
    pos
}

/// Moves to the start of the next word (`Ctrl+Right`).
///
/// Advances to the end of the current run (if any) and skips the following
/// whitespace, stopping at the start of the next word or punctuation. At
/// the end of the document, it returns the end itself.
pub fn word_right(pos: Pos, lines: &[String]) -> Pos {
    let mut pos = clamp_pos(pos, lines);
    // Leave the current run, if the cursor is on one.
    if let Some(first) = char_after(pos, lines) {
        let class = char_class(first);
        if class != CharClass::Space {
            while let Some(c) = char_after(pos, lines) {
                if char_class(c) != class {
                    break;
                }
                pos = move_right(pos, lines, 1);
            }
        }
    }
    // Skip whitespace up to the next word/punctuation.
    while let Some(c) = char_after(pos, lines) {
        if char_class(c) != CharClass::Space {
            break;
        }
        pos = move_right(pos, lines, 1);
    }
    pos
}

/// Bounds `(start, end)` of the word under the cursor, for double-click.
///
/// If the cursor is on a word or punctuation, it returns the whole run of
/// the same class; on whitespace, the run of whitespace on that line. At
/// the end of a non-empty line, it considers the last character (where the
/// cursor usually sits after typing). An empty line gives an empty range.
pub fn word_bounds(pos: Pos, lines: &[String]) -> (Pos, Pos) {
    let pos = clamp_pos(pos, lines);
    if lines.is_empty() {
        return (Pos::zero(), Pos::zero());
    }
    let text = &lines[pos.line];
    let chars: Vec<char> = text.chars().collect();
    if chars.is_empty() {
        return (pos, pos);
    }
    // At the end of the line, look at the previous character.
    let anchor = if pos.col < chars.len() {
        pos.col
    } else {
        chars.len() - 1
    };
    let class = char_class(chars[anchor]);
    let mut start = anchor;
    while start > 0 && char_class(chars[start - 1]) == class {
        start -= 1;
    }
    let mut end = anchor + 1;
    while end < chars.len() && char_class(chars[end]) == class {
        end += 1;
    }
    (Pos::new(pos.line, start), Pos::new(pos.line, end))
}

/// Advances `pos` through the text `text`, as if it had been inserted there.
///
/// Line breaks (`\n`, and `\r\n` counted once) move to the next line;
/// other characters advance the column. It does not consult the document:
/// it is pure arithmetic, useful for computing where an edit ends before
/// applying it.
pub fn advance(pos: Pos, text: &str) -> Pos {
    let mut result = pos;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '\n' => {
                result.line += 1;
                result.col = 0;
            }
            '\r' => {
                if chars.peek() == Some(&'\n') {
                    chars.next();
                }
                result.line += 1;
                result.col = 0;
            }
            _ => result.col += 1,
        }
    }
    result
}

/// Number of characters between two positions, counting each line break
/// as one character. The positions are ordered and clamped first.
pub fn distance(a: Pos, b: Pos, lines: &[String]) -> usize {
    let (start, end) = Pos::ordered(clamp_pos(a, lines), clamp_pos(b, lines));
    if start.line == end.line {
        return end.col - start.col;
    }
    let mut total = line_len(lines, start.line) - start.col;
    total += 1; // the break at the end of the starting line
    for line in (start.line + 1)..end.line {
        total += line_len(lines, line) + 1;
    }
    total += end.col;
    total
}

/// Converts a position to a character offset from the start of the
/// document, counting line breaks as one character each.
///
/// It is the inverse of [`pos_from_offset`].
pub fn offset_of(pos: Pos, lines: &[String]) -> usize {
    distance(Pos::zero(), pos, lines)
}

/// Converts a character offset from the start of the document to a
/// position. Offsets past the end return [`doc_end`].
pub fn pos_from_offset(offset: usize, lines: &[String]) -> Pos {
    if lines.is_empty() {
        return Pos::zero();
    }
    let mut remaining = offset;
    for (line, text) in lines.iter().enumerate() {
        let len = char_len(text);
        if remaining <= len {
            return Pos::new(line, remaining);
        }
        // Consume the whole line and the break that follows it.
        remaining -= len + 1;
    }
    doc_end(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn pos_new_and_zero() {
        assert_eq!(Pos::new(2, 3), Pos { line: 2, col: 3 });
        assert_eq!(Pos::zero(), Pos::new(0, 0));
        assert!(Pos::zero().is_zero());
        assert!(!Pos::new(0, 1).is_zero());
        assert_eq!(Pos::default(), Pos::zero());
    }

    #[test]
    fn pos_ordering_and_min_max() {
        assert!(Pos::new(0, 5) < Pos::new(1, 0));
        assert!(Pos::new(1, 0) < Pos::new(1, 1));
        assert_eq!(Pos::new(1, 2).min(Pos::new(0, 9)), Pos::new(0, 9));
        assert_eq!(Pos::new(1, 2).max(Pos::new(0, 9)), Pos::new(1, 2));
        assert_eq!(
            Pos::ordered(Pos::new(3, 0), Pos::new(1, 4)),
            (Pos::new(1, 4), Pos::new(3, 0))
        );
        assert_eq!(
            Pos::ordered(Pos::new(1, 4), Pos::new(3, 0)),
            (Pos::new(1, 4), Pos::new(3, 0))
        );
    }

    #[test]
    fn pos_display_is_one_based() {
        assert_eq!(format!("{}", Pos::zero()), "1:1");
        assert_eq!(format!("{}", Pos::new(2, 13)), "3:14");
    }

    #[test]
    fn pos_conversions_and_shifts() {
        let pos: Pos = (4, 7).into();
        assert_eq!(pos, Pos::new(4, 7));
        let pair: (usize, usize) = pos.into();
        assert_eq!(pair, (4, 7));
        assert_eq!(pos.shifted_col(3), Pos::new(4, 10));
        assert_eq!(pos.shifted_col(-10), Pos::new(4, 0));
        assert_eq!(pos.shifted_line(-2), Pos::new(2, 7));
        assert_eq!(pos.shifted_line(-99), Pos::new(0, 7));
        assert!(pos.same_line(Pos::new(4, 0)));
        assert!(!pos.same_line(Pos::new(5, 7)));
    }

    #[test]
    fn char_len_counts_chars_not_bytes() {
        assert_eq!(char_len(""), 0);
        assert_eq!(char_len("abc"), 3);
        assert_eq!(char_len("a\u{e9}bc"), 4);
        assert_eq!(char_len("\u{65e5}\u{672c}\u{8a9e}"), 3);
        assert_eq!(char_len("a\u{1f980}b"), 3);
        assert_eq!(char_len("e\u{301}"), 2); // e + combining accent
    }

    #[test]
    fn byte_index_and_char_index_are_inverses() {
        let s = "a\u{e9}\u{1f980}z";
        // bytes: a=0, \u{e9}=1..3, crab=3..7, z=7
        assert_eq!(byte_index(s, 0), 0);
        assert_eq!(byte_index(s, 1), 1);
        assert_eq!(byte_index(s, 2), 3);
        assert_eq!(byte_index(s, 3), 7);
        assert_eq!(byte_index(s, 4), 8);
        assert_eq!(byte_index(s, 99), s.len());
        for col in 0..=char_len(s) {
            assert_eq!(char_index(s, byte_index(s, col)), col);
        }
        // An index in the middle of a character rounds down.
        assert_eq!(char_index(s, 2), 1);
        assert_eq!(char_index(s, 5), 2);
        assert_eq!(char_index(s, 999), 4);
    }

    #[test]
    fn char_at_and_slice_chars() {
        let s = "xy\u{e9}z\u{1f980}ab";
        assert_eq!(char_at(s, 0), Some('x'));
        assert_eq!(char_at(s, 3), Some('z'));
        assert_eq!(char_at(s, 7), None);
        assert_eq!(slice_chars(s, 0, 3), "xy\u{e9}");
        assert_eq!(slice_chars(s, 3, 7), "z\u{1f980}ab");
        assert_eq!(slice_chars(s, 5, 2), "\u{e9}z\u{1f980}");
        assert_eq!(slice_chars(s, 0, 99), s);
        assert_eq!(slice_chars(s, 4, 4), "");
    }

    #[test]
    fn char_class_basic_and_unicode() {
        assert_eq!(char_class('a'), CharClass::Word);
        assert_eq!(char_class('Z'), CharClass::Word);
        assert_eq!(char_class('9'), CharClass::Word);
        assert_eq!(char_class('_'), CharClass::Word);
        assert_eq!(char_class('\u{e9}'), CharClass::Word);
        assert_eq!(char_class('\u{65e5}'), CharClass::Word);
        assert_eq!(char_class(' '), CharClass::Space);
        assert_eq!(char_class('\t'), CharClass::Space);
        assert_eq!(char_class('\n'), CharClass::Space);
        assert_eq!(char_class('('), CharClass::Punct);
        assert_eq!(char_class('.'), CharClass::Punct);
        assert_eq!(char_class('\u{1f980}'), CharClass::Punct);
    }

    #[test]
    fn clamp_pos_limits_line_and_col() {
        let doc = lines(&["abc", "de"]);
        assert_eq!(clamp_pos(Pos::new(0, 2), &doc), Pos::new(0, 2));
        assert_eq!(clamp_pos(Pos::new(0, 99), &doc), Pos::new(0, 3));
        assert_eq!(clamp_pos(Pos::new(99, 99), &doc), Pos::new(1, 2));
        assert_eq!(clamp_pos(Pos::new(5, 0), &doc), Pos::new(1, 0));
        let empty: Vec<String> = Vec::new();
        assert_eq!(clamp_pos(Pos::new(5, 5), &empty), Pos::zero());
    }

    #[test]
    fn is_valid_pos_recognizes_boundaries() {
        let doc = lines(&["abc", ""]);
        assert!(is_valid_pos(Pos::new(0, 3), &doc));
        assert!(!is_valid_pos(Pos::new(0, 4), &doc));
        assert!(is_valid_pos(Pos::new(1, 0), &doc));
        assert!(!is_valid_pos(Pos::new(2, 0), &doc));
        let empty: Vec<String> = Vec::new();
        assert!(is_valid_pos(Pos::zero(), &empty));
        assert!(!is_valid_pos(Pos::new(0, 1), &empty));
    }

    #[test]
    fn move_left_crosses_lines() {
        let doc = lines(&["abc", "de", "f"]);
        assert_eq!(move_left(Pos::new(0, 2), &doc, 1), Pos::new(0, 1));
        assert_eq!(move_left(Pos::new(1, 0), &doc, 1), Pos::new(0, 3));
        assert_eq!(move_left(Pos::new(2, 1), &doc, 4), Pos::new(1, 0));
        assert_eq!(move_left(Pos::new(2, 1), &doc, 99), Pos::zero());
        assert_eq!(move_left(Pos::zero(), &doc, 1), Pos::zero());
        assert_eq!(move_left(Pos::new(1, 1), &doc, 0), Pos::new(1, 1));
    }

    #[test]
    fn move_right_crosses_lines() {
        let doc = lines(&["abc", "de", "f"]);
        assert_eq!(move_right(Pos::new(0, 2), &doc, 1), Pos::new(0, 3));
        assert_eq!(move_right(Pos::new(0, 3), &doc, 1), Pos::new(1, 0));
        assert_eq!(move_right(Pos::new(0, 1), &doc, 5), Pos::new(1, 2));
        assert_eq!(move_right(Pos::new(0, 1), &doc, 6), Pos::new(2, 0));
        assert_eq!(move_right(Pos::new(0, 0), &doc, 99), Pos::new(2, 1));
        assert_eq!(move_right(Pos::new(2, 1), &doc, 1), Pos::new(2, 1));
    }

    #[test]
    fn horizontal_move_with_unicode() {
        let doc = lines(&["a\u{e9}bc", "\u{1f980}\u{1f980}"]);
        assert_eq!(move_right(Pos::zero(), &doc, 4), Pos::new(0, 4));
        assert_eq!(move_right(Pos::new(0, 4), &doc, 2), Pos::new(1, 1));
        assert_eq!(move_left(Pos::new(1, 2), &doc, 3), Pos::new(0, 4));
    }

    #[test]
    fn move_up_down_preserves_goal_column() {
        let doc = lines(&["abcdefghij", "xy", "abcdefghij"]);
        // Moving down to the short line: column clamped, goal kept.
        let middle = move_down(Pos::new(0, 8), &doc, 1, 8);
        assert_eq!(middle, Pos::new(1, 2));
        // Moving down again with the same goal column returns to column 8.
        assert_eq!(move_down(middle, &doc, 1, 8), Pos::new(2, 8));
        // And the way back up works too.
        let back = move_up(Pos::new(2, 8), &doc, 1, 8);
        assert_eq!(back, Pos::new(1, 2));
        assert_eq!(move_up(back, &doc, 1, 8), Pos::new(0, 8));
    }

    #[test]
    fn move_up_down_stops_at_edges() {
        let doc = lines(&["abc", "de"]);
        assert_eq!(move_up(Pos::new(0, 2), &doc, 1, 2), Pos::new(0, 2));
        assert_eq!(move_down(Pos::new(1, 1), &doc, 5, 1), Pos::new(1, 1));
        assert_eq!(move_down(Pos::new(0, 3), &doc, 1, 3), Pos::new(1, 2));
        let empty: Vec<String> = Vec::new();
        assert_eq!(move_down(Pos::new(3, 3), &empty, 1, 3), Pos::zero());
        assert_eq!(move_up(Pos::new(3, 3), &empty, 1, 3), Pos::zero());
    }

    #[test]
    fn line_start_end_and_doc() {
        let doc = lines(&["abc", "de"]);
        assert_eq!(line_start(Pos::new(1, 2), &doc), Pos::new(1, 0));
        assert_eq!(line_end(Pos::new(0, 0), &doc), Pos::new(0, 3));
        assert_eq!(doc_start(), Pos::zero());
        assert_eq!(doc_end(&doc), Pos::new(1, 2));
        let empty: Vec<String> = Vec::new();
        assert_eq!(doc_end(&empty), Pos::zero());
    }

    #[test]
    fn first_non_space_and_smart_home() {
        let doc = lines(&["    code", "no indent", "   ", ""]);
        assert_eq!(first_non_space(Pos::new(0, 9), &doc), Pos::new(0, 4));
        assert_eq!(first_non_space(Pos::new(1, 3), &doc), Pos::new(1, 0));
        assert_eq!(first_non_space(Pos::new(2, 0), &doc), Pos::new(2, 3));
        assert_eq!(first_non_space(Pos::new(3, 0), &doc), Pos::new(3, 0));
        // Smart Home toggles between indentation and column zero.
        assert_eq!(smart_home(Pos::new(0, 9), &doc), Pos::new(0, 4));
        assert_eq!(smart_home(Pos::new(0, 4), &doc), Pos::new(0, 0));
        assert_eq!(smart_home(Pos::new(0, 0), &doc), Pos::new(0, 4));
        assert_eq!(smart_home(Pos::new(1, 5), &doc), Pos::new(1, 0));
    }

    #[test]
    fn char_before_and_after() {
        let doc = lines(&["ab", "cd"]);
        assert_eq!(char_before(Pos::zero(), &doc), None);
        assert_eq!(char_before(Pos::new(0, 1), &doc), Some('a'));
        assert_eq!(char_before(Pos::new(1, 0), &doc), Some('\n'));
        assert_eq!(char_after(Pos::new(0, 1), &doc), Some('b'));
        assert_eq!(char_after(Pos::new(0, 2), &doc), Some('\n'));
        assert_eq!(char_after(Pos::new(1, 2), &doc), None);
    }

    #[test]
    fn word_left_stops_at_boundaries() {
        let doc = lines(&["foo  bar.baz"]);
        // From the end, it steps back word by word and over punctuation.
        assert_eq!(word_left(Pos::new(0, 12), &doc), Pos::new(0, 9)); // baz
        assert_eq!(word_left(Pos::new(0, 9), &doc), Pos::new(0, 8)); // .
        assert_eq!(word_left(Pos::new(0, 8), &doc), Pos::new(0, 5)); // bar
        assert_eq!(word_left(Pos::new(0, 5), &doc), Pos::new(0, 0)); // foo
        assert_eq!(word_left(Pos::zero(), &doc), Pos::zero());
        // From the middle of a word, it goes to its start.
        assert_eq!(word_left(Pos::new(0, 7), &doc), Pos::new(0, 5));
    }

    #[test]
    fn word_right_stops_at_boundaries() {
        let doc = lines(&["foo  bar.baz"]);
        assert_eq!(word_right(Pos::zero(), &doc), Pos::new(0, 5));
        assert_eq!(word_right(Pos::new(0, 5), &doc), Pos::new(0, 8));
        assert_eq!(word_right(Pos::new(0, 8), &doc), Pos::new(0, 9));
        assert_eq!(word_right(Pos::new(0, 9), &doc), Pos::new(0, 12));
        assert_eq!(word_right(Pos::new(0, 12), &doc), Pos::new(0, 12));
        // From the middle of a word, it goes to the start of the next one.
        assert_eq!(word_right(Pos::new(0, 1), &doc), Pos::new(0, 5));
        // On whitespace, it jumps straight to the next word.
        assert_eq!(word_right(Pos::new(0, 3), &doc), Pos::new(0, 5));
    }

    #[test]
    fn word_move_crosses_lines() {
        let doc = lines(&["foo", "", "bar baz"]);
        assert_eq!(word_right(Pos::new(0, 0), &doc), Pos::new(2, 0));
        assert_eq!(word_left(Pos::new(2, 0), &doc), Pos::new(0, 0));
        assert_eq!(word_right(Pos::new(2, 4), &doc), Pos::new(2, 7));
        assert_eq!(word_left(Pos::new(2, 7), &doc), Pos::new(2, 4));
    }

    #[test]
    fn word_move_with_identifiers_and_unicode() {
        let doc = lines(&["my_function\u{e9}(x1) = heart"]);
        assert_eq!(word_right(Pos::zero(), &doc), Pos::new(0, 12)); // (
        assert_eq!(word_right(Pos::new(0, 12), &doc), Pos::new(0, 13)); // x1
        assert_eq!(word_left(Pos::new(0, 24), &doc), Pos::new(0, 19)); // heart
    }

    #[test]
    fn word_bounds_on_word() {
        let doc = lines(&["foo bar.baz"]);
        assert_eq!(
            word_bounds(Pos::new(0, 1), &doc),
            (Pos::new(0, 0), Pos::new(0, 3))
        );
        assert_eq!(
            word_bounds(Pos::new(0, 5), &doc),
            (Pos::new(0, 4), Pos::new(0, 7))
        );
        assert_eq!(
            word_bounds(Pos::new(0, 7), &doc),
            (Pos::new(0, 7), Pos::new(0, 8))
        );
    }

    #[test]
    fn word_bounds_edge_cases() {
        let doc = lines(&["foo  bar", ""]);
        // On whitespace, it returns the run of whitespace.
        assert_eq!(
            word_bounds(Pos::new(0, 3), &doc),
            (Pos::new(0, 3), Pos::new(0, 5))
        );
        // At the end of the line, it considers the last word.
        assert_eq!(
            word_bounds(Pos::new(0, 8), &doc),
            (Pos::new(0, 5), Pos::new(0, 8))
        );
        // Empty line: empty range.
        assert_eq!(
            word_bounds(Pos::new(1, 0), &doc),
            (Pos::new(1, 0), Pos::new(1, 0))
        );
        let empty: Vec<String> = Vec::new();
        assert_eq!(word_bounds(Pos::new(2, 2), &empty), (Pos::zero(), Pos::zero()));
    }

    #[test]
    fn advance_counts_lines_and_chars() {
        assert_eq!(advance(Pos::new(0, 3), "abc"), Pos::new(0, 6));
        assert_eq!(advance(Pos::new(0, 3), "ab\ncd"), Pos::new(1, 2));
        assert_eq!(advance(Pos::new(2, 5), "\n"), Pos::new(3, 0));
        assert_eq!(advance(Pos::new(0, 0), "a\r\nb"), Pos::new(1, 1));
        assert_eq!(advance(Pos::new(0, 0), "a\u{e9}bc"), Pos::new(0, 4));
        assert_eq!(advance(Pos::new(1, 1), ""), Pos::new(1, 1));
    }

    #[test]
    fn distance_and_offset() {
        let doc = lines(&["abc", "de", "f"]);
        assert_eq!(distance(Pos::new(0, 1), Pos::new(0, 3), &doc), 2);
        // "bc" + break + "de" + break + "f" = 7
        assert_eq!(distance(Pos::new(0, 1), Pos::new(2, 1), &doc), 7);
        // Reversed order gives the same result.
        assert_eq!(distance(Pos::new(2, 1), Pos::new(0, 1), &doc), 7);
        assert_eq!(offset_of(Pos::new(1, 0), &doc), 4);
        assert_eq!(offset_of(doc_end(&doc), &doc), 8);
    }

    #[test]
    fn pos_from_offset_inverts_offset_of() {
        let doc = lines(&["abc", "", "a\u{e9}bc"]);
        for line in 0..doc.len() {
            for col in 0..=char_len(&doc[line]) {
                let pos = Pos::new(line, col);
                assert_eq!(pos_from_offset(offset_of(pos, &doc), &doc), pos);
            }
        }
        assert_eq!(pos_from_offset(999, &doc), doc_end(&doc));
        assert_eq!(pos_from_offset(0, &doc), Pos::zero());
    }
}
