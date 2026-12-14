//! Simple English spell checker.
//!
//! The built-in dictionary is small on purpose (common words and
//! programming terms); larger dictionaries can be loaded with
//! [`SpellChecker::load_dictionary`]. Checking ignores numbers and
//! uppercase acronyms and splits camelCase identifiers.

use std::collections::HashSet;

/// Spell checker with a dictionary and personal words.
#[derive(Debug, Clone, Default)]
pub struct SpellChecker {
    dictionary: HashSet<String>,
    personal: HashSet<String>,
}

impl SpellChecker {
    /// Creates a checker with the built-in dictionary loaded.
    pub fn new() -> Self {
        let mut checker = SpellChecker {
            dictionary: HashSet::new(),
            personal: HashSet::new(),
        };
        for word in builtin_dictionary() {
            checker.dictionary.insert(word.to_string());
        }
        checker
    }

    /// Creates an empty checker, without the built-in dictionary.
    pub fn empty() -> Self {
        SpellChecker::default()
    }

    /// Adds a word to the personal dictionary (stored lowercase).
    pub fn add_word(&mut self, word: &str) {
        let w = word.trim().to_lowercase();
        if !w.is_empty() {
            self.personal.insert(w);
        }
    }

    /// Removes a word from the personal dictionary; says if it existed.
    pub fn remove_word(&mut self, word: &str) -> bool {
        self.personal.remove(&word.trim().to_lowercase())
    }

    /// Loads words from text, one per line or space-separated. Lines
    /// starting with `#` are comments. Returns how many new words were added.
    pub fn load_dictionary(&mut self, text: &str) -> usize {
        let mut added = 0;
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            for token in line.split_whitespace() {
                let w = token
                    .trim_matches(|c: char| !c.is_alphabetic())
                    .to_lowercase();
                if !w.is_empty() && self.dictionary.insert(w) {
                    added += 1;
                }
            }
        }
        added
    }

    /// Total known words (dictionary + personal).
    pub fn len(&self) -> usize {
        self.dictionary.len() + self.personal.len()
    }

    /// Says whether no words are loaded at all.
    pub fn is_empty(&self) -> bool {
        self.dictionary.is_empty() && self.personal.is_empty()
    }

    /// Personal words, sorted (for persisting to a file).
    pub fn personal_words(&self) -> Vec<String> {
        let mut words: Vec<String> = self.personal.iter().cloned().collect();
        words.sort();
        words
    }

    /// Checks a single word.
    ///
    /// Returns `true` (accepted) for: a known word in any case, numbers
    /// and codes with digits, all-uppercase acronyms with at least two
    /// letters, one-letter words, and camelCase/snake_case identifiers
    /// whose parts are all known.
    pub fn check(&self, word: &str) -> bool {
        let word = word.trim_matches(|c: char| !c.is_alphanumeric() && c != '_');
        if word.is_empty() {
            return true;
        }
        if word.chars().any(|c| c.is_ascii_digit()) {
            return true;
        }
        if word.chars().count() <= 1 {
            return true;
        }
        let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
        if letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase()) {
            return true; // acronym: HTTP, JSON, CPU...
        }
        let lower = word.to_lowercase();
        if self.dictionary.contains(&lower) || self.personal.contains(&lower) {
            return true;
        }
        // Compound identifiers: each part must be known or too short
        // to judge.
        let parts = split_identifier(word);
        if parts.len() > 1 {
            return parts.iter().all(|part| {
                part.chars().count() <= 2
                    || self.dictionary.contains(&part.to_lowercase())
                    || self.personal.contains(&part.to_lowercase())
            });
        }
        false
    }

    /// Suggestions for a word, sorted by edit distance (then
    /// alphabetically), at most `limit`.
    ///
    /// Only candidates within distance 2 (3 for long words) and with
    /// the same initial or distance 1 are included, which keeps the
    /// list useful and the search fast even with large dictionaries.
    pub fn suggestions(&self, word: &str, limit: usize) -> Vec<String> {
        if limit == 0 {
            return Vec::new();
        }
        let lower = word.trim().to_lowercase();
        if lower.is_empty() {
            return Vec::new();
        }
        let max_dist = if lower.chars().count() >= 7 { 3 } else { 2 };
        let first = lower.chars().next();
        let mut scored: Vec<(usize, String)> = Vec::new();
        for candidate in self.dictionary.iter().chain(self.personal.iter()) {
            let len_diff = (candidate.chars().count() as i64
                - lower.chars().count() as i64)
                .abs() as usize;
            if len_diff > max_dist {
                continue;
            }
            let dist = edit_distance(&lower, candidate);
            if dist == 0 || dist > max_dist {
                continue;
            }
            if dist > 1 && candidate.chars().next() != first {
                continue;
            }
            scored.push((dist, candidate.clone()));
        }
        scored.sort();
        scored.dedup_by(|a, b| a.1 == b.1);
        scored.truncate(limit);
        scored.into_iter().map(|(_, w)| w).collect()
    }

    /// Examines a line and returns `(start, end, word)` in char
    /// columns for each unknown word.
    ///
    /// Ignores backtick-quoted spans (code), URLs, and paths, on top
    /// of the [`SpellChecker::check`] rules.
    pub fn check_line(&self, line: &str) -> Vec<(usize, usize, String)> {
        let chars: Vec<char> = line.chars().collect();
        let ignored = ignored_ranges(&chars);
        let mut problems = Vec::new();
        let mut i = 0;
        while i < chars.len() {
            if is_word_char(chars[i]) {
                let start = i;
                while i < chars.len() && is_word_char(chars[i]) {
                    i += 1;
                }
                let word: String = chars[start..i].iter().collect();
                let in_ignored = ignored
                    .iter()
                    .any(|(s, e)| start >= *s && start < *e);
                if !in_ignored && !self.check(&word) {
                    problems.push((start, i, word));
                }
            } else {
                i += 1;
            }
        }
        problems
    }
}

/// Character that can be part of an examined word.
fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '\''
}

/// `[start, end)` ranges to ignore: backtick code and URLs.
fn ignored_ranges(chars: &[char]) -> Vec<(usize, usize)> {
    let mut ranges = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == '`' {
            let start = i;
            i += 1;
            while i < chars.len() && chars[i] != '`' {
                i += 1;
            }
            if i < chars.len() {
                i += 1; // closing backtick
            }
            ranges.push((start, i));
        } else if starts_url(chars, i) {
            let start = i;
            while i < chars.len() && !chars[i].is_whitespace() {
                i += 1;
            }
            ranges.push((start, i));
        } else {
            i += 1;
        }
    }
    ranges
}

/// Says whether something like a URL or file path starts at `i`.
fn starts_url(chars: &[char], i: usize) -> bool {
    let rest: String = chars[i..].iter().take(8).collect::<String>().to_lowercase();
    if rest.starts_with("http://")
        || rest.starts_with("https://")
        || rest.starts_with("www.")
        || rest.starts_with("ftp://")
    {
        return true;
    }
    // Absolute or explicit relative path.
    if chars[i] == '/' || (chars[i] == '.' && chars.get(i + 1) == Some(&'/')) {
        return i == 0 || chars[i - 1].is_whitespace();
    }
    false
}

/// Splits an identifier into parts: snake_case, camelCase, and
/// uppercase runs (`parseHTTPResponse` -> parse, HTTP, Response).
pub fn split_identifier(word: &str) -> Vec<String> {
    let mut parts = Vec::new();
    for chunk in word.split('_') {
        if chunk.is_empty() {
            continue;
        }
        let chars: Vec<char> = chunk.chars().collect();
        let mut start = 0;
        for i in 1..chars.len() {
            let prev = chars[i - 1];
            let cur = chars[i];
            let next_is_lower = chars
                .get(i + 1)
                .map(|c| c.is_lowercase())
                .unwrap_or(false);
            let boundary = (prev.is_lowercase() && cur.is_uppercase())
                || (prev.is_uppercase() && cur.is_uppercase() && next_is_lower)
                || (prev.is_alphabetic() && cur.is_ascii_digit())
                || (prev.is_ascii_digit() && cur.is_alphabetic());
            if boundary {
                parts.push(chars[start..i].iter().collect());
                start = i;
            }
        }
        parts.push(chars[start..].iter().collect());
    }
    parts
}

/// Levenshtein edit distance between two words (in chars).
pub fn edit_distance(a: &str, b: &str) -> usize {
    let a: Vec<char> = a.chars().collect();
    let b: Vec<char> = b.chars().collect();
    if a.is_empty() {
        return b.len();
    }
    if b.is_empty() {
        return a.len();
    }
    // Two rows of the matrix are enough.
    let mut prev: Vec<usize> = (0..=b.len()).collect();
    let mut cur = vec![0usize; b.len() + 1];
    for i in 1..=a.len() {
        cur[0] = i;
        for j in 1..=b.len() {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            cur[j] = (prev[j] + 1).min(cur[j - 1] + 1).min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut cur);
    }
    prev[b.len()]
}

/// Built-in dictionary: common English words and programming terms.
///
/// It is a lean list for immediate use, not a complete dictionary;
/// projects can load larger lists with `load_dictionary`.
pub fn builtin_dictionary() -> Vec<&'static str> {
    let mut seen = HashSet::new();
    let mut words = Vec::new();
    for word in EN_WORDS.iter().chain(TECH_WORDS) {
        if seen.insert(*word) {
            words.push(*word);
        }
    }
    words
}

/// Frequent English words.
const EN_WORDS: &[&str] = &[
    "the", "of", "and", "in", "to", "is", "you", "that", "it", "he", "was",
    "for", "on", "are", "with", "as", "his", "they", "be", "at", "one",
    "have", "this", "from", "or", "had", "by", "but", "what", "some", "we",
    "can", "out", "other", "were", "all", "there", "when", "up", "use",
    "your", "how", "said", "an", "each", "she", "which", "their", "will",
    "how", "if", "about", "get", "make", "like", "time", "very", "after",
    "thing", "our", "just", "name", "good", "sentence", "man", "think",
    "say", "great", "where", "help", "through", "much", "before", "line",
    "right", "too", "mean", "old", "any", "same", "tell", "follow", "came",
    "want", "show", "also", "around", "form", "three", "small", "set",
    "put", "end", "does", "another", "well", "large", "must", "big",
    "even", "such", "because", "turn", "here", "why", "ask", "went", "read",
    "need", "home", "try", "open", "example", "begin", "life",
    "always", "new", "first", "error", "file", "word", "text",
    "user", "true", "false", "null", "none", "empty", "list",
];

/// Programming and editor terms, in English as they usually appear.
const TECH_WORDS: &[&str] = &[
    "array", "string", "integer", "float", "boolean", "char", "byte",
    "struct", "enum", "trait", "impl", "fn", "let", "mut", "const",
    "static", "pub", "mod", "use", "match", "loop", "while", "break",
    "continue", "return", "async", "await", "move", "ref", "self",
    "super", "crate", "where", "unsafe", "dyn", "box", "vec", "hashmap",
    "hashset", "option", "result", "some", "ok", "err", "panic", "assert",
    "debug", "clone", "copy", "drop", "borrow", "owner", "lifetime",
    "generic", "function", "method", "class", "object", "interface",
    "variable", "parameter", "argument", "index", "length", "size",
    "count", "buffer", "cursor", "editor", "terminal", "window", "screen",
    "keyboard", "mouse", "input", "output", "stream", "thread", "process",
    "memory", "cache", "stack", "heap", "queue", "tree", "graph", "node",
    "edge", "path", "directory", "folder", "config", "settings", "option",
    "default", "custom", "plugin", "extension", "syntax", "highlight",
    "indent", "format", "lint", "compile", "compiler", "runtime",
    "library", "module", "package", "import", "export", "require",
    "include", "define", "macro", "template", "pattern", "regex",
    "search", "replace", "find", "sort", "filter", "map", "reduce",
    "parse", "parser", "token", "lexer", "render", "draw", "paint",
    "event", "handler", "callback", "listener", "server", "client",
    "request", "response", "header", "body", "status", "protocol",
    "socket", "port", "host", "address", "database", "query", "table",
    "column", "row", "field", "record", "schema", "migration", "backup",
    "restore", "save", "load", "open", "close", "read", "write", "delete",
    "update", "insert", "create", "remove", "rename", "copy", "paste",
    "undo", "redo", "select", "selection", "clipboard", "register",
    "bookmark", "macro", "history", "prompt", "command", "shortcut",
    "keybinding", "theme", "color", "font", "size", "width", "height",
    "scroll", "wrap", "fold", "unfold", "split", "tab", "pane", "layout",
    "statusline", "minibuffer", "mode", "insert", "normal", "visual",
    "replace", "search", "incremental", "regex", "wildcard", "glob",
    "git", "commit", "branch", "merge", "push", "pull", "version",
    "build", "test", "warning", "exception", "api", "session",
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edit_distance_cases() {
        assert_eq!(edit_distance("", ""), 0);
        assert_eq!(edit_distance("abc", ""), 3);
        assert_eq!(edit_distance("", "abc"), 3);
        assert_eq!(edit_distance("home", "home"), 0);
        assert_eq!(edit_distance("home", "homes"), 1);
        assert_eq!(edit_distance("kitten", "sitting"), 3);
        assert_eq!(edit_distance("r\u{e9}sum\u{e9}", "resume"), 2);
    }

    #[test]
    fn built_in_dictionary_size() {
        let words = builtin_dictionary();
        assert!(words.len() >= 300, "only {} words", words.len());
        assert!(words.len() <= 400, "{} words", words.len());
        assert!(words.contains(&"home"));
        assert!(words.contains(&"buffer"));
    }

    #[test]
    fn checking_words() {
        let checker = SpellChecker::new();
        assert!(checker.check("home"));
        assert!(checker.check("Home"));
        assert!(checker.check("HOME")); // acronym/uppercase
        assert!(checker.check("HTTP"));
        assert!(checker.check("abc123"));
        assert!(checker.check("42"));
        assert!(checker.check("a"));
        assert!(!checker.check("homee"));
        assert!(!checker.check("xyzqw"));
    }

    #[test]
    fn checking_identifiers() {
        let checker = SpellChecker::new();
        assert!(checker.check("open_file"));
        assert!(checker.check("openFile"));
        assert!(checker.check("parseBuffer"));
        assert!(!checker.check("openXyzqw"));
        assert_eq!(
            split_identifier("parseHTTPResponse"),
            vec!["parse", "HTTP", "Response"]
        );
        assert_eq!(split_identifier("open_file_now"), vec!["open", "file", "now"]);
    }

    #[test]
    fn personal_words_and_loading() {
        let mut checker = SpellChecker::empty();
        assert!(!checker.check("quill"));
        checker.add_word("Quill");
        assert!(checker.check("quill"));
        assert_eq!(checker.personal_words(), vec!["quill".to_string()]);
        assert!(checker.remove_word("quill"));
        assert!(!checker.check("quill"));
        let added = checker.load_dictionary("# comment\nfoo bar\nbaz\nfoo\n");
        assert_eq!(added, 3);
        assert!(checker.check("foo"));
        assert_eq!(checker.len(), 3);
    }

    #[test]
    fn suggestions_cases() {
        let checker = SpellChecker::new();
        let sug = checker.suggestions("homee", 5);
        assert!(sug.contains(&"home".to_string()), "{:?}", sug);
        assert!(sug.len() <= 5);
        assert_eq!(checker.suggestions("home", 0), Vec::<String>::new());
        // The word itself is not suggested.
        assert!(!checker.suggestions("home", 5).contains(&"home".to_string()));
        let sug2 = checker.suggestions("edtor", 5);
        assert!(sug2.contains(&"editor".to_string()), "{:?}", sug2);
    }

    #[test]
    fn checking_a_line() {
        let checker = SpellChecker::new();
        let problems = checker.check_line("the home xyzqw and the edtor");
        let words: Vec<&str> = problems.iter().map(|p| p.2.as_str()).collect();
        assert_eq!(words, vec!["xyzqw", "edtor"]);
        assert_eq!(problems[0].0, 9);
        assert_eq!(problems[0].1, 14);
    }

    #[test]
    fn line_ignores_code_and_urls() {
        let checker = SpellChecker::new();
        assert!(checker.check_line("use `xyzqw` here").is_empty());
        assert!(checker
            .check_line("open https://example.com/xyzqw here")
            .is_empty());
        assert!(checker.check_line("path /tmp/xyzqw here").is_empty());
        assert!(checker.check_line("").is_empty());
    }
}
