//! Keys and keybinding map for the quill editor.
//!
//! The terminal delivers byte sequences; another module translates them into the
//! [`Key`] enum. This module holds the translation from textual names (`"ctrl+s"`) to
//! keys, the reverse path, and the key -> action name map. Actions are
//! strings because user configuration can point at any of them
//! without recompiling the editor.

use std::collections::HashMap;

/// A key (or combination) recognized by the editor.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    BackTab,
    Backspace,
    Delete,
    Esc,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    F(u8),
    Ctrl(char),
    Alt(char),
    CtrlAlt(char),
    CtrlLeft,
    CtrlRight,
    CtrlUp,
    CtrlDown,
    ShiftLeft,
    ShiftRight,
    ShiftUp,
    ShiftDown,
    ShiftHome,
    ShiftEnd,
    Unknown,
}

impl Key {
    /// `true` for keys that insert ordinary text into the buffer.
    pub fn is_text_input(&self) -> bool {
        matches!(self, Key::Char(c) if !c.is_control())
    }

    /// `true` for arrows and navigation keys (with or without a modifier).
    pub fn is_navigation(&self) -> bool {
        matches!(
            self,
            Key::Up
                | Key::Down
                | Key::Left
                | Key::Right
                | Key::Home
                | Key::End
                | Key::PageUp
                | Key::PageDown
                | Key::CtrlLeft
                | Key::CtrlRight
                | Key::CtrlUp
                | Key::CtrlDown
                | Key::ShiftLeft
                | Key::ShiftRight
                | Key::ShiftUp
                | Key::ShiftDown
                | Key::ShiftHome
                | Key::ShiftEnd
        )
    }

    /// Associated character, when the key represents one.
    pub fn as_char(&self) -> Option<char> {
        match self {
            Key::Char(c) | Key::Ctrl(c) | Key::Alt(c) | Key::CtrlAlt(c) => Some(*c),
            Key::Enter => Some('\n'),
            Key::Tab => Some('\t'),
            _ => None,
        }
    }
}

/// Normalizes a combination letter: Ctrl/Alt always use lowercase,
/// so `ctrl+S` and `ctrl+s` are the same key.
fn combo_letter(c: char) -> char {
    c.to_lowercase().next().unwrap_or(c)
}

/// Translates the name of a special key (without modifiers).
fn special_key(name: &str) -> Option<Key> {
    Some(match name {
        "enter" | "return" => Key::Enter,
        "tab" => Key::Tab,
        "backtab" | "shift+tab" => Key::BackTab,
        "backspace" | "bspace" | "bs" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "esc" | "escape" => Key::Esc,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "pgup" | "page_up" => Key::PageUp,
        "pagedown" | "pgdown" | "pgdn" | "page_down" => Key::PageDown,
        "space" => Key::Char(' '),
        "plus" => Key::Char('+'),
        "minus" => Key::Char('-'),
        _ => return None,
    })
}

/// Parses a textual key name: `"a"`, `"A"`, `"ctrl+s"`,
/// `"alt+enter"`, `"ctrl+alt+x"`, `"shift+left"`, `"f5"`, `"space"`,
/// `"ctrl+left"`, `"ctrl+space"`, etc. Returns `None` if unrecognized.
///
/// Alt/Ctrl combinations over Enter/Tab/Esc/Backspace are stored
/// as `Alt('\n')`, `Ctrl('\t')`, etc., and `key_name` does the reverse.
pub fn parse_key_name(s: &str) -> Option<Key> {
    let text = s.trim();
    if text.is_empty() {
        return None;
    }
    // A single character is itself (including "+" and space via its name).
    let mut chars = text.chars();
    if let (Some(c), None) = (chars.next(), chars.next()) {
        return Some(Key::Char(c));
    }
    let lower = text.to_lowercase();
    if let Some(k) = special_key(&lower) {
        return Some(k);
    }
    // Function keys f1..f24.
    if let Some(rest) = lower.strip_prefix('f') {
        if let Ok(n) = rest.parse::<u8>() {
            if (1..=24).contains(&n) {
                return Some(Key::F(n));
            }
            return None;
        }
    }

    let parts: Vec<&str> = lower.split('+').map(|p| p.trim()).collect();
    if parts.len() < 2 || parts.iter().any(|p| p.is_empty()) {
        return None;
    }
    let (modifiers, base) = parts.split_at(parts.len() - 1);
    let base = base[0];
    let mut ctrl = false;
    let mut alt = false;
    let mut shift = false;
    for m in modifiers {
        match *m {
            "ctrl" | "control" | "ctl" | "c" => ctrl = true,
            "alt" | "meta" | "option" | "opt" | "m" => alt = true,
            "shift" | "s" => shift = true,
            _ => return None,
        }
    }

    // Arrows and Home/End with a modifier have their own variants.
    let directional = match (ctrl, alt, shift, base) {
        (true, false, false, "left") => Some(Key::CtrlLeft),
        (true, false, false, "right") => Some(Key::CtrlRight),
        (true, false, false, "up") => Some(Key::CtrlUp),
        (true, false, false, "down") => Some(Key::CtrlDown),
        (false, false, true, "left") => Some(Key::ShiftLeft),
        (false, false, true, "right") => Some(Key::ShiftRight),
        (false, false, true, "up") => Some(Key::ShiftUp),
        (false, false, true, "down") => Some(Key::ShiftDown),
        (false, false, true, "home") => Some(Key::ShiftHome),
        (false, false, true, "end") => Some(Key::ShiftEnd),
        (false, false, true, "tab") => Some(Key::BackTab),
        _ => None,
    };
    if let Some(k) = directional {
        return Some(k);
    }

    // Single-character base, or a special name that becomes a character.
    let character: char = {
        let mut it = base.chars();
        match (it.next(), it.next()) {
            (Some(c), None) => c,
            _ => match base {
                "space" => ' ',
                "enter" | "return" => '\n',
                "tab" => '\t',
                "esc" | "escape" => '\x1b',
                "backspace" => '\x7f',
                "plus" => '+',
                "minus" => '-',
                _ => return None,
            },
        }
    };

    match (ctrl, alt, shift) {
        (true, true, _) => Some(Key::CtrlAlt(combo_letter(character))),
        (true, false, _) => Some(Key::Ctrl(combo_letter(character))),
        (false, true, _) => Some(Key::Alt(combo_letter(character))),
        // Shift+letter is simply the uppercase letter.
        (false, false, true) => Some(Key::Char(
            character.to_uppercase().next().unwrap_or(character),
        )),
        (false, false, false) => Some(Key::Char(character)),
    }
}

/// Canonical textual name of a key; the inverse of [`parse_key_name`].
pub fn key_name(k: Key) -> String {
    fn char_name(c: char) -> String {
        match c {
            ' ' => "space".to_string(),
            '\n' | '\r' => "enter".to_string(),
            '\t' => "tab".to_string(),
            '\x1b' => "esc".to_string(),
            '\x7f' => "backspace".to_string(),
            '+' => "plus".to_string(),
            other => other.to_string(),
        }
    }
    match k {
        Key::Char(c) => char_name(c),
        Key::Enter => "enter".to_string(),
        Key::Tab => "tab".to_string(),
        Key::BackTab => "shift+tab".to_string(),
        Key::Backspace => "backspace".to_string(),
        Key::Delete => "delete".to_string(),
        Key::Esc => "esc".to_string(),
        Key::Up => "up".to_string(),
        Key::Down => "down".to_string(),
        Key::Left => "left".to_string(),
        Key::Right => "right".to_string(),
        Key::Home => "home".to_string(),
        Key::End => "end".to_string(),
        Key::PageUp => "pageup".to_string(),
        Key::PageDown => "pagedown".to_string(),
        Key::F(n) => format!("f{n}"),
        Key::Ctrl(c) => format!("ctrl+{}", char_name(c)),
        Key::Alt(c) => format!("alt+{}", char_name(c)),
        Key::CtrlAlt(c) => format!("ctrl+alt+{}", char_name(c)),
        Key::CtrlLeft => "ctrl+left".to_string(),
        Key::CtrlRight => "ctrl+right".to_string(),
        Key::CtrlUp => "ctrl+up".to_string(),
        Key::CtrlDown => "ctrl+down".to_string(),
        Key::ShiftLeft => "shift+left".to_string(),
        Key::ShiftRight => "shift+right".to_string(),
        Key::ShiftUp => "shift+up".to_string(),
        Key::ShiftDown => "shift+down".to_string(),
        Key::ShiftHome => "shift+home".to_string(),
        Key::ShiftEnd => "shift+end".to_string(),
        Key::Unknown => "unknown".to_string(),
    }
}

/// Map from keys to action names.
#[derive(Clone, Debug, Default)]
pub struct Keymap {
    bindings: HashMap<Key, String>,
}

impl Keymap {
    pub fn new() -> Keymap {
        Keymap {
            bindings: HashMap::new(),
        }
    }

    /// Binds a key to an action, returning the previous action if there was one.
    pub fn bind(&mut self, key: Key, action: &str) -> Option<String> {
        self.bindings.insert(key, action.to_string())
    }

    /// Binds using the key's textual name; `false` if the name is invalid.
    pub fn bind_named(&mut self, key_name_str: &str, action: &str) -> bool {
        match parse_key_name(key_name_str) {
            Some(k) => {
                self.bind(k, action);
                true
            }
            None => false,
        }
    }

    /// Removes a key's binding, returning the removed action.
    pub fn unbind(&mut self, key: Key) -> Option<String> {
        self.bindings.remove(&key)
    }

    /// Removes every key pointing at an action.
    pub fn unbind_action(&mut self, action: &str) -> usize {
        let before = self.bindings.len();
        self.bindings.retain(|_, a| a != action);
        before - self.bindings.len()
    }

    /// Action bound to a key, if any.
    pub fn action_for(&self, key: Key) -> Option<&str> {
        self.bindings.get(&key).map(|s| s.as_str())
    }

    /// Keys that trigger an action, sorted by name.
    pub fn keys_for_action(&self, action: &str) -> Vec<Key> {
        let mut keys: Vec<Key> = self
            .bindings
            .iter()
            .filter(|(_, a)| a.as_str() == action)
            .map(|(k, _)| *k)
            .collect();
        keys.sort_by_key(|k| key_name(*k));
        keys
    }

    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    pub fn contains(&self, key: Key) -> bool {
        self.bindings.contains_key(&key)
    }

    pub fn clear(&mut self) {
        self.bindings.clear();
    }

    /// All bindings, sorted by key name (for help/config).
    pub fn bindings_sorted(&self) -> Vec<(Key, String)> {
        let mut list: Vec<(Key, String)> =
            self.bindings.iter().map(|(k, a)| (*k, a.clone())).collect();
        list.sort_by(|a, b| key_name(a.0).cmp(&key_name(b.0)));
        list
    }

    /// Applies overrides from the configuration: pairs
    /// `(key_name, action_name)`. An empty action or `"none"`
    /// unbinds the key. Returns the list of errors found (without aborting
    /// on the first bad lines).
    pub fn apply_overrides(&mut self, overrides: &[(String, String)]) -> Vec<String> {
        let mut errors = Vec::new();
        for (key_label, action) in overrides {
            let key = match parse_key_name(key_label) {
                Some(k) => k,
                None => {
                    errors.push(format!("unknown key in configuration: '{key_label}'"));
                    continue;
                }
            };
            let action = action.trim();
            if action.is_empty() || action == "none" {
                self.unbind(key);
            } else if action_description(action) == UNKNOWN_DESCRIPTION
                && !action.starts_with("macro:")
            {
                errors.push(format!("unknown action in configuration: '{action}'"));
            } else {
                self.bind(key, action);
            }
        }
        errors
    }

    /// Overlays another whole map onto this one (the other wins).
    pub fn merge(&mut self, other: &Keymap) {
        for (k, a) in &other.bindings {
            self.bindings.insert(*k, a.clone());
        }
    }

    /// Help text: one line per shortcut, with its description.
    pub fn help_text(&self) -> String {
        let mut lines = Vec::new();
        for (key, action) in self.bindings_sorted() {
            lines.push(format!(
                "{:<18} {:<20} {}",
                key_name(key),
                action,
                action_description(&action)
            ));
        }
        lines.join("\n")
    }
}

const UNKNOWN_DESCRIPTION: &str = "Unknown action";

/// Description of a known action.
pub fn action_description(action: &str) -> &'static str {
    match action {
        "save" => "Save the file",
        "save_as" => "Save under another name",
        "save_all" => "Save all files",
        "quit" => "Quit the editor",
        "undo" => "Undo",
        "redo" => "Redo",
        "find" => "Find text",
        "replace" => "Find and replace",
        "next_match" => "Go to the next match",
        "prev_match" => "Go to the previous match",
        "goto_line" => "Go to a line by number",
        "open_file" => "Open a file",
        "fuzzy_open" => "Open a file by fuzzy name",
        "grep" => "Search text in the project files",
        "new_buffer" => "New empty buffer",
        "close_buffer" => "Close the current buffer",
        "next_buffer" => "Next buffer",
        "prev_buffer" => "Previous buffer",
        "buffer_list" => "List open buffers",
        "copy" => "Copy the selection",
        "cut" => "Cut the selection",
        "paste" => "Paste",
        "select_all" => "Select all",
        "select_word" => "Select the word under the cursor",
        "select_line" => "Select the whole line",
        "help" => "Show the shortcut help",
        "command_palette" => "Open the command palette",
        "toggle_wrap" => "Toggle visual line wrapping",
        "toggle_line_numbers" => "Toggle line numbers",
        "toggle_whitespace" => "Toggle whitespace display",
        "duplicate_line" => "Duplicate the current line",
        "delete_line" => "Delete the current line",
        "move_line_up" => "Move the line up",
        "move_line_down" => "Move the line down",
        "comment_toggle" => "Comment or uncomment the line",
        "complete" => "Complete the current word",
        "diff_view" => "View differences from the saved file",
        "macro_record" => "Start or stop recording a macro",
        "macro_play" => "Replay the recorded macro",
        "split_horizontal" => "Split the screen horizontally",
        "split_vertical" => "Split the screen vertically",
        "focus_next_pane" => "Focus the next pane",
        "zoom_in" => "Increase the font size (terminal hint)",
        "zoom_out" => "Decrease the font size (terminal hint)",
        "indent" => "Increase indentation",
        "outdent" => "Decrease indentation",
        "join_lines" => "Join the next line onto this one",
        "sort_lines" => "Sort the selected lines",
        "goto_definition" => "Go to the symbol definition",
        "rename_symbol" => "Rename the symbol across the project",
        "format_document" => "Format the document",
        "run_command" => "Run a shell command",
        "reload_file" => "Reload the file from disk",
        "toggle_readonly" => "Toggle read-only mode",
        "word_count" => "Count words and characters",
        "cycle_theme" => "Switch to the next theme",
        _ => UNKNOWN_DESCRIPTION,
    }
}

/// Names of all known actions, for the command palette.
pub fn all_actions() -> Vec<&'static str> {
    vec![
        "save", "save_as", "save_all", "quit", "undo", "redo", "find",
        "replace", "next_match", "prev_match", "goto_line", "open_file",
        "fuzzy_open", "grep", "new_buffer", "close_buffer", "next_buffer",
        "prev_buffer", "buffer_list", "copy", "cut", "paste", "select_all",
        "select_word", "select_line", "help", "command_palette",
        "toggle_wrap", "toggle_line_numbers", "toggle_whitespace",
        "duplicate_line", "delete_line", "move_line_up", "move_line_down",
        "comment_toggle", "complete", "diff_view", "macro_record",
        "macro_play", "split_horizontal", "split_vertical", "focus_next_pane",
        "zoom_in", "zoom_out", "indent", "outdent", "join_lines",
        "sort_lines", "goto_definition", "rename_symbol", "format_document",
        "run_command", "reload_file", "toggle_readonly", "word_count",
        "cycle_theme",
    ]
}

/// Default quill keybindings.
///
/// Conventions: Ctrl+letter for the essentials (save, quit, find), F1 for
/// help, Alt+letter for line/buffer operations, and Ctrl+Alt for less
/// frequent things. No ordinary text key is taken.
pub fn default_keymap() -> Keymap {
    let mut m = Keymap::new();
    let mut bind_key = |name: &str, action: &str| {
        let ok = m.bind_named(name, action);
        debug_assert!(ok, "invalid default shortcut: {name}");
    };

    // Files and buffers.
    bind_key("ctrl+s", "save");
    bind_key("ctrl+alt+s", "save_as");
    bind_key("alt+s", "save_all");
    bind_key("ctrl+q", "quit");
    bind_key("ctrl+o", "open_file");
    bind_key("ctrl+p", "fuzzy_open");
    bind_key("ctrl+n", "new_buffer");
    bind_key("ctrl+w", "close_buffer");
    bind_key("ctrl+tab", "next_buffer");
    bind_key("ctrl+alt+tab", "prev_buffer");
    bind_key("alt+.", "next_buffer");
    bind_key("alt+,", "prev_buffer");
    bind_key("ctrl+b", "buffer_list");
    bind_key("ctrl+r", "reload_file");

    // Basic editing.
    bind_key("ctrl+z", "undo");
    bind_key("ctrl+y", "redo");
        bind_key("ctrl+c", "copy");
    bind_key("ctrl+x", "cut");
    bind_key("ctrl+v", "paste");
    bind_key("ctrl+a", "select_all");
    bind_key("ctrl+d", "select_word");
    bind_key("ctrl+l", "select_line");
    bind_key("ctrl+k", "delete_line");
    bind_key("alt+d", "duplicate_line");
    bind_key("alt+k", "move_line_up");
    bind_key("alt+j", "move_line_down");
    bind_key("ctrl+/", "comment_toggle");
    bind_key("ctrl+space", "complete");
    bind_key("ctrl+j", "join_lines");
    bind_key("tab", "indent");
    bind_key("shift+tab", "outdent");

    // Search and navigation.
    bind_key("ctrl+f", "find");
    bind_key("alt+h", "replace");
    bind_key("f3", "next_match");
    bind_key("alt+p", "prev_match");
    bind_key("ctrl+g", "goto_line");
    bind_key("ctrl+alt+g", "grep");
    bind_key("f12", "goto_definition");
    bind_key("f2", "rename_symbol");

    // Interface and commands.
    bind_key("f1", "help");
    bind_key("ctrl+alt+p", "command_palette");
    bind_key("alt+z", "toggle_wrap");
    bind_key("alt+l", "toggle_line_numbers");
    bind_key("alt+w", "toggle_whitespace");
    bind_key("alt+t", "cycle_theme");
    bind_key("ctrl+=", "zoom_in");
    bind_key("ctrl+-", "zoom_out");

    // Panes, macros, and tools.
    bind_key("ctrl+alt+h", "split_horizontal");
    bind_key("ctrl+alt+v", "split_vertical");
    bind_key("f6", "focus_next_pane");
    bind_key("ctrl+alt+d", "diff_view");
    bind_key("f9", "macro_record");
    bind_key("f10", "macro_play");
    bind_key("ctrl+alt+f", "format_document");
    bind_key("ctrl+alt+r", "run_command");
    bind_key("ctrl+alt+o", "sort_lines");
    bind_key("ctrl+alt+c", "word_count");
    bind_key("ctrl+alt+l", "toggle_readonly");

    m
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_simple_characters() {
        assert_eq!(parse_key_name("a"), Some(Key::Char('a')));
        assert_eq!(parse_key_name("A"), Some(Key::Char('A')));
        assert_eq!(parse_key_name("+"), Some(Key::Char('+')));
        assert_eq!(parse_key_name("\u{e7}"), Some(Key::Char('\u{e7}')));
        assert_eq!(parse_key_name(""), None);
        assert_eq!(parse_key_name("   "), None);
    }

    #[test]
    fn parse_special_and_function_keys() {
        assert_eq!(parse_key_name("enter"), Some(Key::Enter));
        assert_eq!(parse_key_name("ESC"), Some(Key::Esc));
        assert_eq!(parse_key_name("space"), Some(Key::Char(' ')));
        assert_eq!(parse_key_name("pgup"), Some(Key::PageUp));
        assert_eq!(parse_key_name("f1"), Some(Key::F(1)));
        assert_eq!(parse_key_name("F12"), Some(Key::F(12)));
        assert_eq!(parse_key_name("f24"), Some(Key::F(24)));
        assert_eq!(parse_key_name("f25"), None);
        assert_eq!(parse_key_name("f0"), None);
        assert_eq!(parse_key_name("banana"), None);
    }

    #[test]
    fn parse_combinations() {
        assert_eq!(parse_key_name("ctrl+s"), Some(Key::Ctrl('s')));
        assert_eq!(parse_key_name("Ctrl+S"), Some(Key::Ctrl('s')));
        assert_eq!(parse_key_name("ctrl+shift+s"), Some(Key::Ctrl('s')));
        assert_eq!(parse_key_name("alt+x"), Some(Key::Alt('x')));
        assert_eq!(parse_key_name("ctrl+alt+x"), Some(Key::CtrlAlt('x')));
        assert_eq!(parse_key_name("alt+ctrl+x"), Some(Key::CtrlAlt('x')));
        assert_eq!(parse_key_name("shift+left"), Some(Key::ShiftLeft));
        assert_eq!(parse_key_name("ctrl+right"), Some(Key::CtrlRight));
        assert_eq!(parse_key_name("shift+home"), Some(Key::ShiftHome));
        assert_eq!(parse_key_name("shift+tab"), Some(Key::BackTab));
        assert_eq!(parse_key_name("shift+a"), Some(Key::Char('A')));
        assert_eq!(parse_key_name("ctrl+space"), Some(Key::Ctrl(' ')));
        assert_eq!(parse_key_name("alt+enter"), Some(Key::Alt('\n')));
        assert_eq!(parse_key_name("ctrl+/"), Some(Key::Ctrl('/')));
        assert_eq!(parse_key_name("ctrl+"), None);
        assert_eq!(parse_key_name("super+s"), None);
        assert_eq!(parse_key_name("ctrl+banana"), None);
    }

    #[test]
    fn name_and_parse_are_inverses() {
        let keys = [
            Key::Char('a'),
            Key::Char('A'),
            Key::Char(' '),
            Key::Char('+'),
            Key::Enter,
            Key::Tab,
            Key::BackTab,
            Key::Backspace,
            Key::Delete,
            Key::Esc,
            Key::Up,
            Key::PageDown,
            Key::F(5),
            Key::Ctrl('s'),
            Key::Ctrl(' '),
            Key::Ctrl('/'),
            Key::Alt('x'),
            Key::Alt('\n'),
            Key::CtrlAlt('d'),
            Key::CtrlLeft,
            Key::ShiftRight,
            Key::ShiftEnd,
        ];
        for key in keys {
            let name = key_name(key);
            assert_eq!(parse_key_name(&name), Some(key), "name={name}");
        }
        assert_eq!(key_name(Key::Ctrl('s')), "ctrl+s");
        assert_eq!(key_name(Key::Unknown), "unknown");
    }

    #[test]
    fn basic_map() {
        let mut m = Keymap::new();
        assert!(m.is_empty());
        assert_eq!(m.bind(Key::Ctrl('s'), "save"), None);
        assert_eq!(m.bind(Key::Ctrl('s'), "save_as"), Some("save".to_string()));
        assert_eq!(m.action_for(Key::Ctrl('s')), Some("save_as"));
        assert_eq!(m.action_for(Key::Ctrl('q')), None);
        assert!(m.contains(Key::Ctrl('s')));
        assert_eq!(m.len(), 1);
        assert_eq!(m.unbind(Key::Ctrl('s')), Some("save_as".to_string()));
        assert!(m.is_empty());
        assert!(!m.bind_named("invalid-key", "save"));
        assert!(m.bind_named("f5", "help"));
    }

    #[test]
    fn sorted_map_and_by_action() {
        let mut m = Keymap::new();
        m.bind(Key::Ctrl('z'), "undo");
        m.bind(Key::Ctrl('a'), "select_all");
        m.bind(Key::F(1), "help");
        m.bind(Key::CtrlAlt('z'), "undo");
        let names: Vec<String> = m.bindings_sorted().iter().map(|(k, _)| key_name(*k)).collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
        assert_eq!(m.keys_for_action("undo").len(), 2);
        assert_eq!(m.unbind_action("undo"), 2);
        assert!(m.keys_for_action("undo").is_empty());
    }

    #[test]
    fn overrides_with_errors_and_unbinding() {
        let mut m = default_keymap();
        let errors = m.apply_overrides(&[
            ("ctrl+s".to_string(), "save_as".to_string()),
            ("ctrl+q".to_string(), "none".to_string()),
            ("bad-key".to_string(), "save".to_string()),
            ("ctrl+t".to_string(), "nonexistent_action".to_string()),
        ]);
        assert_eq!(errors.len(), 2, "{errors:?}");
        assert_eq!(m.action_for(Key::Ctrl('s')), Some("save_as"));
        assert_eq!(m.action_for(Key::Ctrl('q')), None);
        // An invalid action does not enter the map.
        assert_eq!(m.action_for(Key::Ctrl('t')), None);
    }

    #[test]
    fn merge_overlays() {
        let mut a = Keymap::new();
        a.bind(Key::Ctrl('s'), "save");
        let mut b = Keymap::new();
        b.bind(Key::Ctrl('s'), "save_as");
        b.bind(Key::Ctrl('q'), "quit");
        a.merge(&b);
        assert_eq!(a.action_for(Key::Ctrl('s')), Some("save_as"));
        assert_eq!(a.action_for(Key::Ctrl('q')), Some("quit"));
        a.clear();
        assert!(a.is_empty());
    }

    #[test]
    fn default_map_covers_essential_actions() {
        let m = default_keymap();
        for action in [
            "save", "quit", "undo", "redo", "find", "replace", "goto_line",
            "open_file", "new_buffer", "close_buffer", "next_buffer",
            "prev_buffer", "copy", "cut", "paste", "select_all", "help",
            "command_palette", "fuzzy_open", "grep", "toggle_wrap",
            "toggle_line_numbers", "duplicate_line", "delete_line",
            "move_line_up", "move_line_down", "comment_toggle", "complete",
            "save_as", "buffer_list", "diff_view", "macro_record",
            "macro_play", "next_match", "prev_match",
        ] {
            assert!(
                !m.keys_for_action(action).is_empty(),
                "action without a default shortcut: {action}"
            );
        }
        assert_eq!(m.action_for(Key::Ctrl('s')), Some("save"));
        assert_eq!(m.action_for(Key::Ctrl('q')), Some("quit"));
        assert_eq!(m.action_for(Key::F(1)), Some("help"));
        // No ordinary letter is taken: typing keeps working.
        for c in 'a'..='z' {
            assert_eq!(m.action_for(Key::Char(c)), None, "letter {c} is taken");
        }
    }

    #[test]
    fn descriptions_in_english() {
        for action in all_actions() {
            let description = action_description(action);
            assert_ne!(description, UNKNOWN_DESCRIPTION, "no description: {action}");
            assert!(!description.is_empty());
        }
        assert_eq!(action_description("save"), "Save the file");
        assert_eq!(action_description("xyz"), UNKNOWN_DESCRIPTION);
        let help = default_keymap().help_text();
        assert!(help.contains("ctrl+s"));
        assert!(help.contains("Save the file"));
    }

    #[test]
    fn key_classification() {
        assert!(Key::Char('a').is_text_input());
        assert!(!Key::Ctrl('a').is_text_input());
        assert!(!Key::Char('\n').is_text_input());
        assert!(Key::Left.is_navigation());
        assert!(Key::ShiftDown.is_navigation());
        assert!(!Key::Char('a').is_navigation());
        assert_eq!(Key::Enter.as_char(), Some('\n'));
        assert_eq!(Key::F(1).as_char(), None);
    }
}
