//! Recording and replaying keyboard macros.
//!
//! An event is just a text name, such as `"ctrl+s"`, `"char:a"`,
//! `"enter"`, or `"move:left"`. This module does not interpret events;
//! whoever replays the macro translates each name back into an editor
//! action. That keeps the format simple to save and inspect.

use std::collections::HashMap;

/// Reserved name for the last recorded macro.
pub const LAST_MACRO_NAME: &str = "@last";

/// Limit on events in a recording, so it cannot grow without bound.
pub const MAX_EVENTS: usize = 10_000;

/// Macro recorder with a collection of named macros.
#[derive(Debug, Clone, Default)]
pub struct MacroRecorder {
    recording: bool,
    events: Vec<String>,
    saved: HashMap<String, Vec<String>>,
}

impl MacroRecorder {
    /// Creates a stopped recorder with no saved macros.
    pub fn new() -> Self {
        MacroRecorder::default()
    }

    /// Starts recording, discarding the previous unsaved recording.
    /// Returns `false` if it was already recording.
    pub fn start(&mut self) -> bool {
        if self.recording {
            return false;
        }
        self.recording = true;
        self.events.clear();
        true
    }

    /// Stops recording and returns the recorded events.
    ///
    /// The recording is also kept as the last macro
    /// ([`MacroRecorder::last_macro`]). If it was not recording,
    /// returns an empty vector.
    pub fn stop(&mut self) -> Vec<String> {
        if !self.recording {
            return Vec::new();
        }
        self.recording = false;
        let events = std::mem::take(&mut self.events);
        if !events.is_empty() {
            self.saved
                .insert(LAST_MACRO_NAME.to_string(), events.clone());
        }
        events
    }

    /// Cancels the current recording without keeping anything.
    pub fn cancel(&mut self) {
        self.recording = false;
        self.events.clear();
    }

    /// Whether it is recording right now.
    pub fn is_recording(&self) -> bool {
        self.recording
    }

    /// Number of events recorded so far in the current session.
    pub fn recorded_len(&self) -> usize {
        self.events.len()
    }

    /// Records an event, if recording.
    ///
    /// Empty events are ignored. Returns `true` if the event was added.
    pub fn record(&mut self, event: &str) -> bool {
        if !self.recording || event.is_empty() {
            return false;
        }
        if self.events.len() >= MAX_EVENTS {
            return false;
        }
        self.events.push(event.to_string());
        true
    }

    /// Records several events at once; returns how many were added.
    pub fn record_all(&mut self, events: &[&str]) -> usize {
        events.iter().filter(|e| self.record(e)).count()
    }

    /// Saves a named macro, replacing any previous one with the same name.
    /// An empty or whitespace-only name is refused.
    pub fn save_macro(&mut self, name: &str, events: Vec<String>) -> bool {
        let name = name.trim();
        if name.is_empty() {
            return false;
        }
        self.saved.insert(name.to_string(), events);
        true
    }

    /// Saves the last recording under a name; `false` if there is none.
    pub fn save_last_as(&mut self, name: &str) -> bool {
        match self.saved.get(LAST_MACRO_NAME).cloned() {
            Some(events) => self.save_macro(name, events),
            None => false,
        }
    }

    /// Events of a saved macro, if it exists.
    pub fn get_macro(&self, name: &str) -> Option<&Vec<String>> {
        self.saved.get(name.trim())
    }

    /// Names of the saved macros, sorted (without the last recording).
    pub fn list_macros(&self) -> Vec<String> {
        let mut names: Vec<String> = self
            .saved
            .keys()
            .filter(|n| n.as_str() != LAST_MACRO_NAME)
            .cloned()
            .collect();
        names.sort();
        names
    }

    /// Deletes a saved macro; says whether it existed.
    pub fn delete_macro(&mut self, name: &str) -> bool {
        self.saved.remove(name.trim()).is_some()
    }

    /// The last recorded macro, if any.
    pub fn last_macro(&self) -> Option<&Vec<String>> {
        self.saved.get(LAST_MACRO_NAME)
    }

    /// Access to the whole map, for serializing.
    pub fn saved_map(&self) -> &HashMap<String, Vec<String>> {
        &self.saved
    }

    /// Replaces the whole collection (for example, when loading from disk).
    pub fn load_map(&mut self, map: HashMap<String, Vec<String>>) {
        self.saved = map;
    }
}

/// Escapes text so it fits in one field of the serialized format.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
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

/// Undoes the escaping from [`escape`]; unknown sequences stay literal.
fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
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

/// Serializes macros in a simple, stable text format:
///
/// ```text
/// # quill macros v1
/// name<TAB>event1<TAB>event2...
/// ```
///
/// One macro per line, fields separated by tabs and escaped.
/// Lines are ordered alphabetically by name.
pub fn serialize_macros(map: &HashMap<String, Vec<String>>) -> String {
    let mut names: Vec<&String> = map.keys().collect();
    names.sort();
    let mut out = String::from("# quill macros v1\n");
    for name in names {
        out.push_str(&escape(name));
        for event in &map[name] {
            out.push('\t');
            out.push_str(&escape(event));
        }
        out.push('\n');
    }
    out
}

/// Reads the [`serialize_macros`] format. Empty lines and comments
/// (`#`) are ignored; malformed lines are skipped.
pub fn deserialize_macros(text: &str) -> HashMap<String, Vec<String>> {
    let mut map = HashMap::new();
    for line in text.lines() {
        if line.trim().is_empty() || line.starts_with('#') {
            continue;
        }
        let mut fields = line.split('\t');
        let name = match fields.next() {
            Some(n) if !n.trim().is_empty() => unescape(n),
            _ => continue,
        };
        let events: Vec<String> = fields.map(unescape).collect();
        map.insert(name, events);
    }
    map
}

/// Human-readable summary of a macro, for showing in a list:
/// `name (N events): ev1 ev2 ...` with truncation.
pub fn describe_macro(name: &str, events: &[String], max_events: usize) -> String {
    let shown: Vec<&str> = events
        .iter()
        .take(max_events)
        .map(|e| e.as_str())
        .collect();
    let mut text = format!("{} ({} events): {}", name, events.len(), shown.join(" "));
    if events.len() > max_events {
        text.push_str(" ...");
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn record_and_stop() {
        let mut rec = MacroRecorder::new();
        assert!(!rec.is_recording());
        assert!(!rec.record("char:a")); // stopped: ignored
        assert!(rec.start());
        assert!(!rec.start()); // already recording
        assert!(rec.record("char:a"));
        assert!(rec.record("enter"));
        assert!(!rec.record(""));
        assert_eq!(rec.recorded_len(), 2);
        let events = rec.stop();
        assert_eq!(events, vec!["char:a".to_string(), "enter".to_string()]);
        assert!(!rec.is_recording());
        assert_eq!(rec.stop(), Vec::<String>::new());
        assert_eq!(rec.last_macro(), Some(&events));
    }

    #[test]
    fn cancel_discards() {
        let mut rec = MacroRecorder::new();
        rec.start();
        rec.record("char:x");
        rec.cancel();
        assert!(!rec.is_recording());
        assert_eq!(rec.recorded_len(), 0);
        assert_eq!(rec.last_macro(), None);
    }

    #[test]
    fn save_list_delete() {
        let mut rec = MacroRecorder::new();
        assert!(rec.save_macro("greet", vec!["char:h".into(), "char:i".into()]));
        assert!(rec.save_macro("bye", vec!["ctrl+q".into()]));
        assert!(!rec.save_macro("  ", vec![]));
        assert_eq!(rec.list_macros(), vec!["bye".to_string(), "greet".to_string()]);
        assert_eq!(rec.get_macro("greet").map(|v| v.len()), Some(2));
        assert_eq!(rec.get_macro("nothing"), None);
        // Replacing under the same name.
        assert!(rec.save_macro("greet", vec!["char:x".into()]));
        assert_eq!(rec.get_macro("greet").map(|v| v.len()), Some(1));
        assert!(rec.delete_macro("greet"));
        assert!(!rec.delete_macro("greet"));
        assert_eq!(rec.list_macros(), vec!["bye".to_string()]);
    }

    #[test]
    fn save_last_under_a_name() {
        let mut rec = MacroRecorder::new();
        assert!(!rec.save_last_as("m1"));
        rec.start();
        rec.record_all(&["char:a", "char:b"]);
        rec.stop();
        assert!(rec.save_last_as("m1"));
        assert_eq!(
            rec.get_macro("m1"),
            Some(&vec!["char:a".to_string(), "char:b".to_string()])
        );
        // The last recording does not appear in the list of names.
        assert_eq!(rec.list_macros(), vec!["m1".to_string()]);
    }

    #[test]
    fn serialize_round_trip() {
        let mut map = HashMap::new();
        map.insert(
            "greet".to_string(),
            vec!["char:h".to_string(), "enter".to_string()],
        );
        map.insert("empty".to_string(), Vec::new());
        map.insert(
            "with\ttab".to_string(),
            vec!["char:\\".to_string(), "new\nline".to_string()],
        );
        let text = serialize_macros(&map);
        assert!(text.starts_with("# quill macros v1\n"));
        let back = deserialize_macros(&text);
        assert_eq!(back, map);
    }

    #[test]
    fn deserialize_is_forgiving() {
        let text = "# comment\n\nm1\tchar:a\tenter\nline-without-tab\n\tchar:x\n";
        let map = deserialize_macros(text);
        assert_eq!(
            map.get("m1"),
            Some(&vec!["char:a".to_string(), "enter".to_string()])
        );
        assert_eq!(map.get("line-without-tab"), Some(&Vec::new()));
        assert_eq!(map.len(), 2);
        assert!(deserialize_macros("").is_empty());
    }

    #[test]
    fn describe_a_macro() {
        let events: Vec<String> = (0..5).map(|i| format!("char:{}", i)).collect();
        let text = describe_macro("m", &events, 3);
        assert_eq!(text, "m (5 events): char:0 char:1 char:2 ...");
        let text2 = describe_macro("m", &events[..2], 3);
        assert_eq!(text2, "m (2 events): char:0 char:1");
    }
}
