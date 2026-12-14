//! Minibuffer: an editable command line with history.
//!
//! The cursor is measured in characters. The prompt keeps the command
//! history and lets you browse it without losing the text being typed.

use std::path::{Path, PathBuf};

/// Limit on entries kept in the history.
pub const HISTORY_LIMIT: usize = 200;

/// Editable command line.
#[derive(Debug, Clone)]
pub struct Prompt {
    /// Label shown before the text (for example `"Search: "`).
    pub label: String,
    text: String,
    cursor: usize,
    history: Vec<String>,
    history_index: Option<usize>,
    saved_current: String,
}

impl Prompt {
    /// Creates an empty prompt with the given label.
    pub fn new(label: &str) -> Self {
        Prompt {
            label: label.to_string(),
            text: String::new(),
            cursor: 0,
            history: Vec::new(),
            history_index: None,
            saved_current: String::new(),
        }
    }

    /// Creates a prompt with history already loaded (oldest first).
    pub fn with_history(label: &str, history: Vec<String>) -> Self {
        let mut prompt = Prompt::new(label);
        prompt.history = history;
        if prompt.history.len() > HISTORY_LIMIT {
            let excess = prompt.history.len() - HISTORY_LIMIT;
            prompt.history.drain(0..excess);
        }
        prompt
    }

    /// Current text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Cursor position, in chars from the start.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Number of characters in the text.
    pub fn len_chars(&self) -> usize {
        self.text.chars().count()
    }

    /// Says whether the text is empty.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }

    /// Byte index corresponding to the cursor.
    fn cursor_byte(&self) -> usize {
        self.text
            .char_indices()
            .nth(self.cursor)
            .map(|(i, _)| i)
            .unwrap_or(self.text.len())
    }

    /// Replaces the text and moves the cursor to the end.
    pub fn set_text(&mut self, text: &str) {
        self.text = text.to_string();
        self.cursor = self.len_chars();
        self.history_index = None;
    }

    /// Clears the text and cursor (the history stays).
    pub fn clear(&mut self) {
        self.text.clear();
        self.cursor = 0;
        self.history_index = None;
        self.saved_current.clear();
    }

    /// Inserts a character at the cursor position.
    pub fn insert_char(&mut self, c: char) {
        if c == '\n' || c == '\r' {
            return; // the prompt is a single line
        }
        let at = self.cursor_byte();
        self.text.insert(at, c);
        self.cursor += 1;
    }

    /// Inserts text at the cursor position (line breaks are ignored).
    pub fn insert_str(&mut self, text: &str) {
        for c in text.chars() {
            self.insert_char(c);
        }
    }

    /// Deletes the character before the cursor; says if it deleted anything.
    pub fn backspace(&mut self) -> bool {
        if self.cursor == 0 {
            return false;
        }
        self.cursor -= 1;
        let at = self.cursor_byte();
        self.text.remove(at);
        true
    }

    /// Deletes the character under the cursor; says if it deleted anything.
    pub fn delete(&mut self) -> bool {
        if self.cursor >= self.len_chars() {
            return false;
        }
        let at = self.cursor_byte();
        self.text.remove(at);
        true
    }

    /// Moves the cursor one character left.
    pub fn move_left(&mut self) {
        self.cursor = self.cursor.saturating_sub(1);
    }

    /// Moves the cursor one character right.
    pub fn move_right(&mut self) {
        if self.cursor < self.len_chars() {
            self.cursor += 1;
        }
    }

    /// Moves the cursor to the start.
    pub fn move_home(&mut self) {
        self.cursor = 0;
    }

    /// Moves the cursor to the end.
    pub fn move_end(&mut self) {
        self.cursor = self.len_chars();
    }

    /// Moves the cursor to the start of the previous word.
    pub fn move_word_left(&mut self) {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor.min(chars.len());
        while i > 0 && chars[i - 1].is_whitespace() {
            i -= 1;
        }
        while i > 0 && !chars[i - 1].is_whitespace() {
            i -= 1;
        }
        self.cursor = i;
    }

    /// Moves the cursor to the end of the next word.
    pub fn move_word_right(&mut self) {
        let chars: Vec<char> = self.text.chars().collect();
        let mut i = self.cursor.min(chars.len());
        while i < chars.len() && chars[i].is_whitespace() {
            i += 1;
        }
        while i < chars.len() && !chars[i].is_whitespace() {
            i += 1;
        }
        self.cursor = i;
    }

    /// Deletes the word before the cursor (with the spaces preceding
    /// it on the cursor side) and returns the deleted text.
    pub fn delete_word_left(&mut self) -> String {
        let end = self.cursor;
        self.move_word_left();
        let start = self.cursor;
        self.delete_range(start, end)
    }

    /// Deletes from the cursor to the end and returns the deleted text.
    pub fn kill_to_end(&mut self) -> String {
        let end = self.len_chars();
        self.delete_range(self.cursor, end)
    }

    /// Deletes from the start to the cursor and returns the deleted text.
    pub fn kill_to_start(&mut self) -> String {
        let end = self.cursor;
        let removed = self.delete_range(0, end);
        self.cursor = 0;
        removed
    }

    /// Deletes the char range `[start, end)` and returns what was deleted.
    fn delete_range(&mut self, start: usize, end: usize) -> String {
        if start >= end {
            return String::new();
        }
        let chars: Vec<char> = self.text.chars().collect();
        let removed: String = chars[start..end].iter().collect();
        self.text = chars[..start]
            .iter()
            .chain(chars[end..].iter())
            .collect();
        self.cursor = start.min(self.len_chars());
        removed
    }

    /// Adds an entry to the history.
    ///
    /// Empty entries and consecutive repeats are ignored; the history
    /// is capped at [`HISTORY_LIMIT`] entries.
    pub fn push_history_entry(&mut self, entry: &str) {
        let entry = entry.trim();
        if entry.is_empty() {
            return;
        }
        if self.history.last().map(|s| s.as_str()) == Some(entry) {
            return;
        }
        self.history.push(entry.to_string());
        if self.history.len() > HISTORY_LIMIT {
            let excess = self.history.len() - HISTORY_LIMIT;
            self.history.drain(0..excess);
        }
    }

    /// Accepts the current text: stores it in the history and returns
    /// it, leaving the prompt empty for the next use.
    pub fn accept(&mut self) -> String {
        let text = std::mem::take(&mut self.text);
        self.push_history_entry(&text);
        self.cursor = 0;
        self.history_index = None;
        self.saved_current.clear();
        text
    }

    /// Goes back one entry in the history.
    ///
    /// On the first call, saves the text being edited so
    /// [`Prompt::history_next`] can return to it. Returns `false` if
    /// there is no history or it is already at the oldest entry.
    pub fn history_prev(&mut self) -> bool {
        if self.history.is_empty() {
            return false;
        }
        let index = match self.history_index {
            None => {
                self.saved_current = self.text.clone();
                self.history.len() - 1
            }
            Some(0) => return false,
            Some(i) => i - 1,
        };
        self.history_index = Some(index);
        self.text = self.history[index].clone();
        self.cursor = self.len_chars();
        true
    }

    /// Goes forward one entry in the history; past the newest entry,
    /// restores the text that was being edited.
    pub fn history_next(&mut self) -> bool {
        match self.history_index {
            None => false,
            Some(i) if i + 1 < self.history.len() => {
                self.history_index = Some(i + 1);
                self.text = self.history[i + 1].clone();
                self.cursor = self.len_chars();
                true
            }
            Some(_) => {
                self.history_index = None;
                self.text = std::mem::take(&mut self.saved_current);
                self.cursor = self.len_chars();
                true
            }
        }
    }

    /// Says whether it is browsing the history right now.
    pub fn is_browsing_history(&self) -> bool {
        self.history_index.is_some()
    }

    /// Current history (oldest first), for persistence.
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Takes the history out, leaving the prompt with no entries.
    pub fn take_history(&mut self) -> Vec<String> {
        self.history_index = None;
        std::mem::take(&mut self.history)
    }
}

/// Completes a partial path with file-system entries.
///
/// Splits the parent directory from the typed prefix, lists the parent,
/// and returns the full paths starting with the prefix, sorted, with
/// `/` at the end of directories. Hidden files only appear if the
/// prefix starts with `.`. A leading `~` expands to the user's home
/// folder. Read errors result in an empty list.
pub fn complete_path(input: &str) -> Vec<String> {
    let expanded = expand_home(input);
    let (dir_part, prefix) = split_dir_prefix(&expanded);
    let dir_to_read = if dir_part.is_empty() {
        PathBuf::from(".")
    } else {
        PathBuf::from(&dir_part)
    };
    let entries = match std::fs::read_dir(&dir_to_read) {
        Ok(entries) => entries,
        Err(_) => return Vec::new(),
    };
    let show_hidden = prefix.starts_with('.');
    let mut results = Vec::new();
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if !show_hidden && name.starts_with('.') {
            continue;
        }
        if !name.starts_with(&prefix) {
            continue;
        }
        let is_dir = entry
            .file_type()
            .map(|t| t.is_dir())
            .unwrap_or_else(|_| entry.path().is_dir());
        let mut candidate = format!("{}{}", dir_part, name);
        if is_dir {
            candidate.push('/');
        }
        results.push(candidate);
    }
    results.sort();
    results
}

/// Expands a leading `~` or `~/` to the user's home folder.
fn expand_home(input: &str) -> String {
    if input == "~" || input.starts_with("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            let home = home.to_string_lossy();
            return format!("{}{}", home.trim_end_matches('/'), &input[1..]);
        }
    }
    input.to_string()
}

/// Splits into `(directory_with_slash, name_prefix)`.
fn split_dir_prefix(path: &str) -> (String, String) {
    match path.rfind('/') {
        Some(idx) => (path[..=idx].to_string(), path[idx + 1..].to_string()),
        None => (String::new(), path.to_string()),
    }
}

/// Longest common prefix of a list of candidates, useful for
/// completing as far as they all agree. Empty if the list is empty.
pub fn common_prefix(candidates: &[String]) -> String {
    let first = match candidates.first() {
        Some(f) => f,
        None => return String::new(),
    };
    let mut prefix: Vec<char> = first.chars().collect();
    for candidate in &candidates[1..] {
        let chars: Vec<char> = candidate.chars().collect();
        let mut i = 0;
        while i < prefix.len() && i < chars.len() && prefix[i] == chars[i] {
            i += 1;
        }
        prefix.truncate(i);
        if prefix.is_empty() {
            break;
        }
    }
    prefix.into_iter().collect()
}

/// Says whether a path exists and is a directory (shortcut for completion).
pub fn is_directory(path: &str) -> bool {
    Path::new(path).is_dir()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_and_deleting() {
        let mut prompt = Prompt::new("Search: ");
        assert!(prompt.is_empty());
        prompt.insert_str("caf\u{e9}");
        prompt.insert_char('!');
        assert_eq!(prompt.text(), "caf\u{e9}!");
        assert_eq!(prompt.cursor(), 5);
        assert!(prompt.backspace());
        assert_eq!(prompt.text(), "caf\u{e9}");
        prompt.move_home();
        assert!(!prompt.backspace());
        assert!(prompt.delete());
        assert_eq!(prompt.text(), "af\u{e9}");
        prompt.move_end();
        assert!(!prompt.delete());
        prompt.insert_char('\n'); // ignored
        assert_eq!(prompt.text(), "af\u{e9}");
    }

    #[test]
    fn moving_the_cursor() {
        let mut prompt = Prompt::new("");
        prompt.set_text("one two three");
        assert_eq!(prompt.cursor(), 13);
        prompt.move_word_left();
        assert_eq!(prompt.cursor(), 8);
        prompt.move_word_left();
        assert_eq!(prompt.cursor(), 4);
        prompt.move_home();
        prompt.move_word_right();
        assert_eq!(prompt.cursor(), 3);
        prompt.move_left();
        assert_eq!(prompt.cursor(), 2);
        prompt.move_right();
        prompt.move_right();
        assert_eq!(prompt.cursor(), 4);
    }

    #[test]
    fn deleting_words_and_kills() {
        let mut prompt = Prompt::new("");
        prompt.set_text("one two three");
        assert_eq!(prompt.delete_word_left(), "three");
        assert_eq!(prompt.text(), "one two ");
        prompt.move_home();
        prompt.move_word_right();
        assert_eq!(prompt.kill_to_end(), " two ");
        assert_eq!(prompt.text(), "one");
        prompt.set_text("abc def");
        prompt.move_word_left();
        assert_eq!(prompt.kill_to_start(), "abc ");
        assert_eq!(prompt.text(), "def");
        assert_eq!(prompt.cursor(), 0);
    }

    #[test]
    fn history_navigation() {
        let mut prompt = Prompt::with_history(
            "Cmd: ",
            vec!["first".into(), "second".into()],
        );
        prompt.set_text("typing");
        assert!(prompt.history_prev());
        assert_eq!(prompt.text(), "second");
        assert!(prompt.is_browsing_history());
        assert!(prompt.history_prev());
        assert_eq!(prompt.text(), "first");
        assert!(!prompt.history_prev());
        assert!(prompt.history_next());
        assert_eq!(prompt.text(), "second");
        assert!(prompt.history_next());
        assert_eq!(prompt.text(), "typing"); // restores the edit
        assert!(!prompt.history_next());
    }

    #[test]
    fn history_recording_and_limit() {
        let mut prompt = Prompt::new("");
        prompt.push_history_entry("  one  ");
        prompt.push_history_entry("one"); // consecutive duplicate
        prompt.push_history_entry("");
        prompt.push_history_entry("two");
        prompt.push_history_entry("one"); // not consecutive: kept
        assert_eq!(prompt.history(), &["one", "two", "one"]);
        let taken = prompt.take_history();
        assert_eq!(taken.len(), 3);
        assert!(prompt.history().is_empty());

        let mut big = Prompt::new("");
        for i in 0..(HISTORY_LIMIT + 10) {
            big.push_history_entry(&format!("cmd{}", i));
        }
        assert_eq!(big.history().len(), HISTORY_LIMIT);
        assert_eq!(big.history()[0], "cmd10");
    }

    #[test]
    fn accept_confirms_and_clears() {
        let mut prompt = Prompt::new("Name: ");
        prompt.insert_str("file.txt");
        assert_eq!(prompt.accept(), "file.txt");
        assert!(prompt.is_empty());
        assert_eq!(prompt.history(), &["file.txt"]);
        prompt.clear();
        assert_eq!(prompt.cursor(), 0);
    }

    #[test]
    fn completing_a_tmp_path() {
        let dir = std::env::temp_dir().join(format!(
            "quill-prompt-test-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("subfolder")).unwrap();
        std::fs::write(dir.join("file.txt"), "x").unwrap();
        std::fs::write(dir.join("file2.txt"), "x").unwrap();
        std::fs::write(dir.join("other.log"), "x").unwrap();
        std::fs::write(dir.join(".hidden"), "x").unwrap();

        let base = format!("{}/", dir.display());
        let all = complete_path(&base);
        assert!(all.contains(&format!("{}file.txt", base)), "{:?}", all);
        assert!(all.contains(&format!("{}subfolder/", base)), "{:?}", all);
        assert!(!all.iter().any(|p| p.contains(".hidden")));

        let filtered = complete_path(&format!("{}file", base));
        assert_eq!(filtered.len(), 2);
        assert_eq!(
            common_prefix(&filtered),
            format!("{}file", base)
        );

        let hidden = complete_path(&format!("{}.h", base));
        assert_eq!(hidden, vec![format!("{}.hidden", base)]);
        assert!(complete_path("/path/that/does/not/exist/x").is_empty());
        assert!(is_directory(&base));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn common_prefix_cases() {
        assert_eq!(common_prefix(&[]), "");
        assert_eq!(
            common_prefix(&["abc".into(), "abd".into(), "ab".into()]),
            "ab"
        );
        assert_eq!(common_prefix(&["unique".into()]), "unique");
    }
}
