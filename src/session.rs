//! Editor session: open files, cursors, and recent files.
//!
//! On exit, quill writes a small session file; on the next start it
//! restores the tabs and the cursor position in each file.
//! The format is custom, simple, and forgiving: one piece of
//! information per line, `key=value`, with escapes for odd paths
//! (spaces, tabs, line breaks in the name). Unknown or broken lines
//! are ignored when reading -- a corrupted session must never
//! prevent the editor from opening.
//!
//! Example of the format:
//!
//! ```text
//! # quill session v1
//! active=1
//! open=/home/ana/project/src/main.rs
//! open=/home/ana/project/README.md
//! cursor=/home/ana/project/src/main.rs	42	7
//! recent=/home/ana/project/README.md
//! ```

use std::fs;
use std::io::{self, Write};
use std::path::PathBuf;

/// Session state that survives between editor runs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SessionState {
    /// Paths of the open files, in tab order.
    pub open_files: Vec<String>,
    /// Index of the active tab within `open_files`.
    pub active_index: usize,
    /// Cursor position per file: (path, line, column),
    /// with line and column counting from 0, as in the buffer.
    pub cursors: Vec<(String, usize, usize)>,
    /// Recent files, from most to least recent.
    pub recent_files: Vec<String>,
}

impl SessionState {
    /// Empty session (first run or unreadable session).
    pub fn new() -> SessionState {
        SessionState::default()
    }

    /// Path of the active tab's file, if any is open.
    pub fn active_file(&self) -> Option<&str> {
        self.open_files.get(self.active_index).map(|s| s.as_str())
    }

    /// Saved cursor for `path`, if any.
    pub fn cursor_for(&self, path: &str) -> Option<(usize, usize)> {
        self.cursors
            .iter()
            .find(|(p, _, _)| p == path)
            .map(|(_, line, col)| (*line, *col))
    }

    /// Records (or updates) the cursor for `path`.
    pub fn set_cursor(&mut self, path: &str, line: usize, col: usize) {
        if let Some(entry) = self.cursors.iter_mut().find(|(p, _, _)| p == path) {
            entry.1 = line;
            entry.2 = col;
        } else {
            self.cursors.push((path.to_string(), line, col));
        }
    }

    /// Ensures internal consistency: active tab in range and no
    /// duplicates among recent files. Called after deserializing.
    fn sanitize(&mut self) {
        if self.open_files.is_empty() {
            self.active_index = 0;
        } else if self.active_index >= self.open_files.len() {
            self.active_index = self.open_files.len() - 1;
        }
        let mut seen: Vec<String> = Vec::new();
        self.recent_files.retain(|path| {
            if seen.contains(path) {
                false
            } else {
                seen.push(path.clone());
                true
            }
        });
    }
}

/// Escapes a path so it fits on one line of the session format.
///
/// Backslash, tab, line break, and carriage return become
/// `\x` sequences; everything else (including accents) is kept as is,
/// so the file stays human-readable.
fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\t"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            _ => out.push(c),
        }
    }
    out
}

/// Undoes [`escape`]. An unknown escape is kept literally,
/// instead of discarding the whole path over one odd character.
fn unescape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('\\') => out.push('\\'),
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some(other) => {
                    out.push('\\');
                    out.push(other);
                }
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// Serializes the session in the line format described in the module docs.
pub fn serialize(state: &SessionState) -> String {
    let mut out = String::from("# quill session v1\n");
    out.push_str(&format!("active={}\n", state.active_index));
    for path in &state.open_files {
        out.push_str(&format!("open={}\n", escape(path)));
    }
    for (path, line, col) in &state.cursors {
        // Real tabs separate the fields; tabs in the path
        // were escaped as \t, so there is no ambiguity.
        out.push_str(&format!("cursor={}\t{}\t{}\n", escape(path), line, col));
    }
    for path in &state.recent_files {
        out.push_str(&format!("recent={}\n", escape(path)));
    }
    out
}

/// Reads a serialized session, tolerating any damage.
///
/// Blank lines, comments (`#`), unknown keys, and
/// malformed values are simply ignored. The result
/// is always a usable session, even if empty.
pub fn deserialize(text: &str) -> SessionState {
    let mut state = SessionState::new();
    for raw_line in text.lines() {
        let line = raw_line.trim_end_matches('\r');
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let (key, value) = match line.split_once('=') {
            Some(pair) => pair,
            None => continue,
        };
        match key {
            "active" => {
                if let Ok(index) = value.trim().parse::<usize>() {
                    state.active_index = index;
                }
            }
            "open" => {
                let path = unescape(value);
                if !path.is_empty() {
                    state.open_files.push(path);
                }
            }
            "recent" => {
                let path = unescape(value);
                if !path.is_empty() {
                    state.recent_files.push(path);
                }
            }
            "cursor" => {
                if let Some(cursor) = parse_cursor(value) {
                    state.cursors.push(cursor);
                }
            }
            _ => {} // key from a future version: ignore without complaining
        }
    }
    state.sanitize();
    state
}

/// Parses the value of a `cursor=` line: path, line, and column
/// separated by tabs. Any deviation returns `None`.
fn parse_cursor(value: &str) -> Option<(String, usize, usize)> {
    let mut parts = value.split('\t');
    let path = unescape(parts.next()?);
    let line: usize = parts.next()?.trim().parse().ok()?;
    let col: usize = parts.next()?.trim().parse().ok()?;
    if path.is_empty() || parts.next().is_some() {
        return None;
    }
    Some((path, line, col))
}

/// Path of the session file, following the XDG standard.
///
/// `$XDG_DATA_HOME/quill/session` if the variable is set and
/// absolute; otherwise `~/.local/share/quill/session`. With neither `HOME`
/// nor XDG, returns `None` and the editor runs without restoring a session.
pub fn session_path() -> Option<PathBuf> {
    session_path_from(
        std::env::var_os("XDG_DATA_HOME").map(PathBuf::from),
        std::env::var_os("HOME").map(PathBuf::from),
    )
}

/// Version of [`session_path`] with explicit variables, for
/// testing without touching the process environment.
pub fn session_path_from(xdg_data_home: Option<PathBuf>, home: Option<PathBuf>) -> Option<PathBuf> {
    if let Some(xdg) = xdg_data_home {
        if xdg.is_absolute() {
            return Some(xdg.join("quill").join("session"));
        }
        // A relative XDG path is invalid per the spec: ignore it.
    }
    home.map(|h| h.join(".local").join("share").join("quill").join("session"))
}

/// Writes the session to the default path, creating directories.
///
/// The write is atomic (temp file + rename in the same directory):
/// if the editor dies midway, the previous session remains valid.
/// With no session path available, it is an empty success -- running
/// without persistence is better than failing on exit.
pub fn save_session(state: &SessionState) -> io::Result<()> {
    match session_path() {
        Some(path) => save_session_to(state, &path),
        None => Ok(()),
    }
}

/// Writes the session to a specific path (also used in tests).
pub fn save_session_to(state: &SessionState, path: &std::path::Path) -> io::Result<()> {
    if let Some(parent) = path.parent() {
        if !parent.as_os_str().is_empty() {
            fs::create_dir_all(parent)?;
        }
    }
    let temp = path.with_extension(format!("tmp-{}", std::process::id()));
    let result = (|| -> io::Result<()> {
        let mut file = fs::File::create(&temp)?;
        file.write_all(serialize(state).as_bytes())?;
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result
}

/// Loads the session from the default path.
///
/// A missing, unreadable, or corrupted file yields an empty session:
/// restoring is a convenience, never a reason not to open the editor.
pub fn load_session() -> SessionState {
    match session_path() {
        Some(path) => load_session_from(&path),
        None => SessionState::new(),
    }
}

/// Loads the session from a specific path (used in tests).
pub fn load_session_from(path: &std::path::Path) -> SessionState {
    match fs::read_to_string(path) {
        Ok(text) => deserialize(&text),
        Err(_) => SessionState::new(),
    }
}

/// Puts `path` at the top of the recent-files list.
///
/// Removes any previous occurrence of the same path (recents are a
/// list of unique entries, ordered by use), inserts at the front, and
/// truncates to `limit`. A zero limit empties the list and stores nothing.
pub fn push_recent(recent: &mut Vec<String>, path: &str, limit: usize) {
    recent.retain(|p| p != path);
    if limit == 0 {
        recent.clear();
        return;
    }
    recent.insert(0, path.to_string());
    recent.truncate(limit);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_session() -> SessionState {
        SessionState {
            open_files: vec![
                "/home/ana/project/src/main.rs".to_string(),
                "/home/ana/project/README.md".to_string(),
            ],
            active_index: 1,
            cursors: vec![
                ("/home/ana/project/src/main.rs".to_string(), 42, 7),
                ("/home/ana/project/README.md".to_string(), 0, 0),
            ],
            recent_files: vec![
                "/home/ana/project/README.md".to_string(),
                "/home/ana/notes.txt".to_string(),
            ],
        }
    }

    #[test]
    fn full_round_trip() {
        let state = sample_session();
        let text = serialize(&state);
        assert!(text.starts_with("# quill session v1\n"));
        assert_eq!(deserialize(&text), state);
    }

    #[test]
    fn round_trip_odd_paths() {
        let state = SessionState {
            open_files: vec![
                "/home/ana/my files/caf\u{00e9}.txt".to_string(),
                "/tmp/with\ttab.txt".to_string(),
                "/tmp/with\\slash.txt".to_string(),
                "/tmp/with\nbreak.txt".to_string(),
            ],
            active_index: 2,
            cursors: vec![("/tmp/with\ttab.txt".to_string(), 3, 9)],
            recent_files: vec!["/tmp/with\nbreak.txt".to_string()],
        };
        assert_eq!(deserialize(&serialize(&state)), state);
    }

    #[test]
    fn empty_session_round_trip() {
        let state = SessionState::new();
        assert_eq!(deserialize(&serialize(&state)), state);
        assert_eq!(deserialize(""), state);
    }

    #[test]
    fn deserialize_tolerates_garbage() {
        let text = "\
# comment
line without equals
future_key=anything
active=abc
open=/home/ana/ok.txt
cursor=broken
cursor=/home/ana/ok.txt\tnot-a-number\t2
cursor=/home/ana/ok.txt\t10\t5
recent=
recent=/home/ana/ok.txt
recent=/home/ana/ok.txt
";
        let state = deserialize(text);
        assert_eq!(state.open_files, vec!["/home/ana/ok.txt".to_string()]);
        assert_eq!(state.active_index, 0);
        assert_eq!(state.cursors, vec![("/home/ana/ok.txt".to_string(), 10, 5)]);
        // A duplicate recent entry is removed during sanitizing.
        assert_eq!(state.recent_files, vec!["/home/ana/ok.txt".to_string()]);
    }

    #[test]
    fn active_out_of_range_is_fixed() {
        let state = deserialize("active=99\nopen=/a.txt\nopen=/b.txt\n");
        assert_eq!(state.active_index, 1);
        assert_eq!(state.active_file(), Some("/b.txt"));
        let empty = deserialize("active=3\n");
        assert_eq!(empty.active_index, 0);
        assert_eq!(empty.active_file(), None);
    }

    #[test]
    fn push_recent_orders_dedupes_and_limits() {
        let mut recent: Vec<String> = Vec::new();
        push_recent(&mut recent, "/a.txt", 3);
        push_recent(&mut recent, "/b.txt", 3);
        push_recent(&mut recent, "/c.txt", 3);
        assert_eq!(recent, vec!["/c.txt", "/b.txt", "/a.txt"]);
        // Reopening moves it to the top without duplicating.
        push_recent(&mut recent, "/a.txt", 3);
        assert_eq!(recent, vec!["/a.txt", "/c.txt", "/b.txt"]);
        // A new item pushes the last one past the limit.
        push_recent(&mut recent, "/d.txt", 3);
        assert_eq!(recent, vec!["/d.txt", "/a.txt", "/c.txt"]);
        push_recent(&mut recent, "/e.txt", 0);
        assert!(recent.is_empty());
    }

    #[test]
    fn cursors_per_file() {
        let mut state = SessionState::new();
        assert_eq!(state.cursor_for("/a.txt"), None);
        state.set_cursor("/a.txt", 10, 2);
        state.set_cursor("/b.txt", 1, 1);
        state.set_cursor("/a.txt", 20, 4); // updates, does not duplicate
        assert_eq!(state.cursor_for("/a.txt"), Some((20, 4)));
        assert_eq!(state.cursors.len(), 2);
    }

    #[test]
    fn session_path_xdg_and_default() {
        assert_eq!(
            session_path_from(
                Some(PathBuf::from("/home/ana/.local/share")),
                Some(PathBuf::from("/home/ana")),
            ),
            Some(PathBuf::from("/home/ana/.local/share/quill/session"))
        );
        assert_eq!(
            session_path_from(None, Some(PathBuf::from("/home/ana"))),
            Some(PathBuf::from("/home/ana/.local/share/quill/session"))
        );
        // A relative XDG path is ignored; falls back to the HOME default.
        assert_eq!(
            session_path_from(
                Some(PathBuf::from("relative")),
                Some(PathBuf::from("/home/ana")),
            ),
            Some(PathBuf::from("/home/ana/.local/share/quill/session"))
        );
        assert_eq!(session_path_from(None, None), None);
    }

    #[test]
    fn saves_and_loads_from_disk() {
        let dir = std::env::temp_dir().join(format!(
            "quill-session-{}",
            std::process::id()
        ));
        let path = dir.join("sub").join("session");
        let state = sample_session();
        save_session_to(&state, &path).unwrap();
        assert_eq!(load_session_from(&path), state);
        // A missing file yields an empty session, without an error.
        assert_eq!(
            load_session_from(&dir.join("does-not-exist")),
            SessionState::new()
        );
        std::fs::remove_dir_all(&dir).ok();
    }
}
