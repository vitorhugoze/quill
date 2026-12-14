//! Named marks and line bookmarks.
//!
//! A mark stores a `(line, column_in_chars)` position in a buffer
//! identified by name. Bookmarks are simply flagged lines in a
//! buffer, for navigating between points of interest.

/// A saved position with a name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    /// Letter identifying the mark.
    pub name: char,
    /// Name of the buffer where the mark is.
    pub buffer: String,
    /// Line (zero-based).
    pub line: usize,
    /// Column in chars (zero-based).
    pub col: usize,
}

impl Mark {
    /// The mark's position as a `(line, column)` tuple.
    pub fn pos(&self) -> (usize, usize) {
        (self.line, self.col)
    }
}

/// The editor's set of marks and bookmarks.
#[derive(Debug, Clone, Default)]
pub struct Marks {
    marks: Vec<Mark>,
    bookmarks: Vec<(String, usize)>,
}

impl Marks {
    /// Creates an empty set.
    pub fn new() -> Self {
        Marks::default()
    }

    /// Creates or moves a mark. Each name has at most one mark.
    pub fn set_mark(&mut self, name: char, buffer: &str, line: usize, col: usize) {
        if let Some(existing) = self.marks.iter_mut().find(|m| m.name == name) {
            existing.buffer = buffer.to_string();
            existing.line = line;
            existing.col = col;
        } else {
            self.marks.push(Mark {
                name,
                buffer: buffer.to_string(),
                line,
                col,
            });
        }
    }

    /// The mark with that name, if it exists.
    pub fn get_mark(&self, name: char) -> Option<&Mark> {
        self.marks.iter().find(|m| m.name == name)
    }

    /// Deletes a mark; says whether it existed.
    pub fn delete_mark(&mut self, name: char) -> bool {
        let before = self.marks.len();
        self.marks.retain(|m| m.name != name);
        self.marks.len() != before
    }

    /// All marks, sorted by name.
    pub fn list_marks(&self) -> Vec<&Mark> {
        let mut list: Vec<&Mark> = self.marks.iter().collect();
        list.sort_by_key(|m| m.name);
        list
    }

    /// Marks in a specific buffer, sorted by position.
    pub fn marks_in(&self, buffer: &str) -> Vec<&Mark> {
        let mut list: Vec<&Mark> = self
            .marks
            .iter()
            .filter(|m| m.buffer == buffer)
            .collect();
        list.sort_by_key(|m| (m.line, m.col, m.name));
        list
    }

    /// Mutable access to the internal list, for bulk adjustments.
    pub fn marks_mut(&mut self) -> &mut Vec<Mark> {
        &mut self.marks
    }

    /// Toggles a bookmark on the line. Returns `true` if the
    /// bookmark ended up on, `false` if it was turned off.
    pub fn toggle_bookmark(&mut self, buffer: &str, line: usize) -> bool {
        if let Some(idx) = self
            .bookmarks
            .iter()
            .position(|(b, l)| b == buffer && *l == line)
        {
            self.bookmarks.remove(idx);
            false
        } else {
            self.bookmarks.push((buffer.to_string(), line));
            true
        }
    }

    /// Whether there is a bookmark on the line.
    pub fn has_bookmark(&self, buffer: &str, line: usize) -> bool {
        self.bookmarks
            .iter()
            .any(|(b, l)| b == buffer && *l == line)
    }

    /// Bookmarked lines in a buffer, in ascending order.
    pub fn bookmarks_in(&self, buffer: &str) -> Vec<usize> {
        let mut lines: Vec<usize> = self
            .bookmarks
            .iter()
            .filter(|(b, _)| b == buffer)
            .map(|(_, l)| *l)
            .collect();
        lines.sort_unstable();
        lines.dedup();
        lines
    }

    /// Next bookmark after `line`, wrapping back to the first if there
    /// is none below (circular navigation).
    pub fn next_bookmark(&self, buffer: &str, line: usize) -> Option<usize> {
        let lines = self.bookmarks_in(buffer);
        lines
            .iter()
            .copied()
            .find(|l| *l > line)
            .or_else(|| lines.first().copied())
    }

    /// Previous bookmark before `line`, wrapping back to the last if there
    /// is none above (circular navigation).
    pub fn prev_bookmark(&self, buffer: &str, line: usize) -> Option<usize> {
        let lines = self.bookmarks_in(buffer);
        lines
            .iter()
            .copied()
            .rev()
            .find(|l| *l < line)
            .or_else(|| lines.last().copied())
    }

    /// Removes all bookmarks from a buffer; returns how many were removed.
    pub fn clear_bookmarks(&mut self, buffer: &str) -> usize {
        let before = self.bookmarks.len();
        self.bookmarks.retain(|(b, _)| b != buffer);
        before - self.bookmarks.len()
    }

    /// Adjusts a buffer's marks and bookmarks after an edit that
    /// inserted or removed lines starting at `edit_line`.
    pub fn adjust_for_edit(&mut self, buffer: &str, edit_line: usize, lines_delta: i32) {
        adjust_marks_for_edit(&mut self.marks, buffer, edit_line, lines_delta);
        for (b, line) in self.bookmarks.iter_mut() {
            if b == buffer {
                *line = shifted_line(*line, edit_line, lines_delta);
            }
        }
        // Removals can merge bookmarks onto the same line.
        self.bookmarks.sort();
        self.bookmarks.dedup();
    }
}

/// Line resulting from shifting `line` for an edit at `edit_line`.
///
/// Lines before the edit do not change; lines at or after the edit
/// shift by `lines_delta`, without going negative.
fn shifted_line(line: usize, edit_line: usize, lines_delta: i32) -> usize {
    if line < edit_line {
        line
    } else {
        (line as i64 + lines_delta as i64).max(0) as usize
    }
}

/// Shifts the marks in `buffer` that are at or after `edit_line`
/// by `lines_delta` lines (positive inserts, negative removes).
///
/// Marks in other buffers and marks before the edit do not change. A
/// mark whose line was removed stays on the first line after the removal
/// (clamped to zero), instead of disappearing.
pub fn adjust_marks_for_edit(
    marks: &mut Vec<Mark>,
    buffer: &str,
    edit_line: usize,
    lines_delta: i32,
) {
    if lines_delta == 0 {
        return;
    }
    for mark in marks.iter_mut() {
        if mark.buffer == buffer {
            mark.line = shifted_line(mark.line, edit_line, lines_delta);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_basics() {
        let mut marks = Marks::new();
        assert_eq!(marks.get_mark('a'), None);
        marks.set_mark('b', "main.rs", 10, 4);
        marks.set_mark('a', "main.rs", 0, 0);
        let names: Vec<char> = marks.list_marks().iter().map(|m| m.name).collect();
        assert_eq!(names, vec!['a', 'b']);
        assert_eq!(marks.get_mark('b').unwrap().pos(), (10, 4));
        // Moving an existing mark does not duplicate it.
        marks.set_mark('b', "lib.rs", 3, 1);
        assert_eq!(marks.list_marks().len(), 2);
        assert_eq!(marks.get_mark('b').unwrap().buffer, "lib.rs");
        assert!(marks.delete_mark('a'));
        assert!(!marks.delete_mark('a'));
    }

    #[test]
    fn marks_per_buffer() {
        let mut marks = Marks::new();
        marks.set_mark('x', "a.txt", 5, 0);
        marks.set_mark('y', "b.txt", 1, 0);
        marks.set_mark('z', "a.txt", 2, 3);
        let in_a: Vec<char> = marks.marks_in("a.txt").iter().map(|m| m.name).collect();
        assert_eq!(in_a, vec!['z', 'x']); // sorted by position
        assert!(marks.marks_in("nothing.txt").is_empty());
    }

    #[test]
    fn bookmarks_toggle_on_off() {
        let mut marks = Marks::new();
        assert!(marks.toggle_bookmark("a.txt", 3));
        assert!(marks.toggle_bookmark("a.txt", 10));
        assert!(marks.toggle_bookmark("b.txt", 3));
        assert!(marks.has_bookmark("a.txt", 3));
        assert_eq!(marks.bookmarks_in("a.txt"), vec![3, 10]);
        assert!(!marks.toggle_bookmark("a.txt", 3));
        assert!(!marks.has_bookmark("a.txt", 3));
        assert_eq!(marks.bookmarks_in("a.txt"), vec![10]);
        assert_eq!(marks.clear_bookmarks("a.txt"), 1);
        assert_eq!(marks.bookmarks_in("b.txt"), vec![3]);
    }

    #[test]
    fn navigate_bookmarks() {
        let mut marks = Marks::new();
        for line in [2, 5, 9] {
            marks.toggle_bookmark("a.txt", line);
        }
        assert_eq!(marks.next_bookmark("a.txt", 0), Some(2));
        assert_eq!(marks.next_bookmark("a.txt", 2), Some(5));
        assert_eq!(marks.next_bookmark("a.txt", 9), Some(2)); // circular
        assert_eq!(marks.prev_bookmark("a.txt", 9), Some(5));
        assert_eq!(marks.prev_bookmark("a.txt", 2), Some(9)); // circular
        assert_eq!(marks.next_bookmark("empty.txt", 0), None);
        assert_eq!(marks.prev_bookmark("empty.txt", 0), None);
    }

    #[test]
    fn adjust_marks_after_edit() {
        let mut marks = vec![
            Mark { name: 'a', buffer: "f".into(), line: 1, col: 0 },
            Mark { name: 'b', buffer: "f".into(), line: 5, col: 2 },
            Mark { name: 'c', buffer: "g".into(), line: 5, col: 0 },
        ];
        adjust_marks_for_edit(&mut marks, "f", 3, 2);
        assert_eq!(marks[0].line, 1); // before the edit
        assert_eq!(marks[1].line, 7); // shifted
        assert_eq!(marks[2].line, 5); // other buffer
        adjust_marks_for_edit(&mut marks, "f", 0, -10);
        assert_eq!(marks[0].line, 0); // clamped to zero
        assert_eq!(marks[1].line, 0);
        adjust_marks_for_edit(&mut marks, "f", 0, 0);
        assert_eq!(marks[1].line, 0);
    }

    #[test]
    fn adjust_whole_set() {
        let mut marks = Marks::new();
        marks.set_mark('a', "f", 10, 0);
        marks.toggle_bookmark("f", 4);
        marks.toggle_bookmark("f", 12);
        marks.adjust_for_edit("f", 5, 3);
        assert_eq!(marks.get_mark('a').unwrap().line, 13);
        assert_eq!(marks.bookmarks_in("f"), vec![4, 15]);
        marks.adjust_for_edit("f", 0, -20);
        assert_eq!(marks.get_mark('a').unwrap().line, 0);
        assert_eq!(marks.bookmarks_in("f"), vec![0]); // merged
    }
}
