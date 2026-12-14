//! Autocomplete: buffer words, per-language keywords, and paths.
//! Ranking mixes prefix matches (best) with fuzzy subsequence
//! matches (fallback), without duplicating items.

use std::collections::{HashMap, HashSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CompletionKind {
    Word,
    Keyword,
    Snippet,
    Path,
}

impl CompletionKind {
    pub fn as_str(&self) -> &'static str {
        match self {
            CompletionKind::Word => "word",
            CompletionKind::Keyword => "keyword",
            CompletionKind::Snippet => "snippet",
            CompletionKind::Path => "path",
        }
    }

    /// Short letter shown in the list, as other editors do.
    pub fn icon(&self) -> char {
        match self {
            CompletionKind::Word => 'w',
            CompletionKind::Keyword => 'k',
            CompletionKind::Snippet => 's',
            CompletionKind::Path => 'f',
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CompletionItem {
    pub label: String,
    pub detail: String,
    pub kind: CompletionKind,
}

impl CompletionItem {
    pub fn new(label: impl Into<String>, detail: impl Into<String>, kind: CompletionKind) -> Self {
        CompletionItem {
            label: label.into(),
            detail: detail.into(),
            kind,
        }
    }

    pub fn word(label: impl Into<String>) -> Self {
        CompletionItem::new(label, "buffer", CompletionKind::Word)
    }

    pub fn keyword(label: impl Into<String>) -> Self {
        CompletionItem::new(label, "keyword", CompletionKind::Keyword)
    }
}

fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Words (identifiers) in a line, in the order they appear.
/// All-digit words are ignored (they are numbers, not identifiers).
pub fn words_in_line(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut current = String::new();
    let flush = |current: &mut String, words: &mut Vec<String>| {
        if !current.is_empty() {
            if current.chars().any(|c| c.is_alphabetic() || c == '_') {
                words.push(std::mem::take(current));
            } else {
                current.clear();
            }
        }
    };
    for c in line.chars() {
        if is_word_char(c) {
            current.push(c);
        } else {
            flush(&mut current, &mut words);
        }
    }
    flush(&mut current, &mut words);
    words
}

/// Collects distinct buffer words with at least `min_len` chars,
/// sorted by descending frequency and, on ties, alphabetically.
pub fn collect_words(lines: &[String], min_len: usize) -> Vec<String> {
    collect_words_with_counts(lines, min_len)
        .into_iter()
        .map(|(word, _)| word)
        .collect()
}

/// Like [`collect_words`], but keeps the count of each word.
pub fn collect_words_with_counts(lines: &[String], min_len: usize) -> Vec<(String, usize)> {
    let mut counts: HashMap<String, usize> = HashMap::new();
    for line in lines {
        for word in words_in_line(line) {
            if word.chars().count() >= min_len {
                *counts.entry(word).or_insert(0) += 1;
            }
        }
    }
    let mut pairs: Vec<(String, usize)> = counts.into_iter().collect();
    pairs.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    pairs
}

/// Simple subsequence score, used as a fallback when the candidate
/// does not start with the prefix. Higher is better; `None` means no match.
fn subsequence_score(prefix: &[char], candidate: &[char]) -> Option<i32> {
    let mut score = 0i32;
    let mut pos = 0usize;
    let mut previous_matched = false;
    for wanted in prefix {
        let mut found = false;
        while pos < candidate.len() {
            let c = candidate[pos];
            pos += 1;
            if c == *wanted || c.to_lowercase().eq(wanted.to_lowercase()) {
                score += 10;
                if previous_matched {
                    score += 15;
                }
                if c == *wanted {
                    score += 5;
                }
                previous_matched = true;
                found = true;
                break;
            }
            score -= 1;
            previous_matched = false;
        }
        if !found {
            return None;
        }
    }
    Some(score)
}

/// Relevance of a candidate for the typed prefix.
/// Exact prefix > case-insensitive prefix > fuzzy; shorter
/// candidates (they complete less text) get a small bonus.
fn relevance(prefix: &str, candidate: &str) -> Option<i32> {
    if prefix.is_empty() {
        return Some(0);
    }
    let prefix_chars: Vec<char> = prefix.chars().collect();
    let candidate_chars: Vec<char> = candidate.chars().collect();
    if candidate_chars.len() < prefix_chars.len() {
        // Could it still match fuzzily? No: a subsequence needs length.
        return None;
    }
    let length_bonus = 40i32.saturating_sub(candidate_chars.len() as i32).max(0);
    if candidate.starts_with(prefix) {
        if candidate == prefix {
            // Already fully typed: there is nothing to complete.
            return None;
        }
        return Some(10_000 + length_bonus);
    }
    let lower_prefix: String = prefix.to_lowercase();
    if candidate.to_lowercase().starts_with(&lower_prefix) {
        return Some(8_000 + length_bonus);
    }
    subsequence_score(&prefix_chars, &candidate_chars).map(|score| score + length_bonus)
}

/// Completes `prefix` from buffer words and keywords.
///
/// No duplicates (the first source wins: keywords before buffer
/// words, so the detail stays more informative), sorted by
/// relevance and capped at `limit` items (`0` returns empty).
/// An empty prefix lists keywords and frequent words, in the given order.
pub fn complete(
    prefix: &str,
    buffer_words: &[String],
    keywords: &[&str],
    limit: usize,
) -> Vec<CompletionItem> {
    if limit == 0 {
        return Vec::new();
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut scored: Vec<(i32, usize, CompletionItem)> = Vec::new();
    let mut order = 0usize;
    let mut consider = |item: CompletionItem,
                        scored: &mut Vec<(i32, usize, CompletionItem)>,
                        seen: &mut HashSet<String>| {
        if item.label.is_empty() || seen.contains(&item.label) {
            return;
        }
        if let Some(score) = relevance(prefix, &item.label) {
            seen.insert(item.label.clone());
            scored.push((score, order, item));
            order += 1;
        }
    };
    for keyword in keywords {
        consider(
            CompletionItem::keyword(keyword.to_string()),
            &mut scored,
            &mut seen,
        );
    }
    for word in buffer_words {
        consider(CompletionItem::word(word.clone()), &mut scored, &mut seen);
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.2.label.chars().count().cmp(&b.2.label.chars().count()))
            .then_with(|| a.1.cmp(&b.1))
    });
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, item)| item)
        .collect()
}

/// Also completes with snippets (label = trigger) and paths, in
/// addition to buffer words and keywords, in [`complete`]'s order.
pub fn complete_all(
    prefix: &str,
    buffer_words: &[String],
    keywords: &[&str],
    snippet_triggers: &[(&str, &str)], // (trigger, name)
    paths: &[String],
    limit: usize,
) -> Vec<CompletionItem> {
    if limit == 0 {
        return Vec::new();
    }
    let mut seen: HashSet<String> = HashSet::new();
    let mut scored: Vec<(i32, usize, CompletionItem)> = Vec::new();
    let mut order = 0usize;
    let mut push = |item: CompletionItem,
                    scored: &mut Vec<(i32, usize, CompletionItem)>,
                    seen: &mut HashSet<String>| {
        if item.label.is_empty() || seen.contains(&item.label) {
            return;
        }
        if let Some(score) = relevance(prefix, &item.label) {
            seen.insert(item.label.clone());
            scored.push((score, order, item));
            order += 1;
        }
    };
    for (trigger, name) in snippet_triggers {
        push(
            CompletionItem::new(
                trigger.to_string(),
                name.to_string(),
                CompletionKind::Snippet,
            ),
            &mut scored,
            &mut seen,
        );
    }
    for keyword in keywords {
        push(
            CompletionItem::keyword(keyword.to_string()),
            &mut scored,
            &mut seen,
        );
    }
    for word in buffer_words {
        push(CompletionItem::word(word.clone()), &mut scored, &mut seen);
    }
    for path in paths {
        push(
            CompletionItem::new(path.clone(), "file", CompletionKind::Path),
            &mut scored,
            &mut seen,
        );
    }
    scored.sort_by(|a, b| {
        b.0.cmp(&a.0)
            .then_with(|| a.2.label.chars().count().cmp(&b.2.label.chars().count()))
            .then_with(|| a.1.cmp(&b.1))
    });
    scored
        .into_iter()
        .take(limit)
        .map(|(_, _, item)| item)
        .collect()
}

/// Longest common prefix (in chars) of all items; empty if there are none.
pub fn common_prefix(items: &[String]) -> String {
    let Some(first) = items.first() else {
        return String::new();
    };
    let mut prefix: Vec<char> = first.chars().collect();
    for item in &items[1..] {
        let chars: Vec<char> = item.chars().collect();
        let mut keep = 0usize;
        while keep < prefix.len() && keep < chars.len() && prefix[keep] == chars[keep] {
            keep += 1;
        }
        prefix.truncate(keep);
        if prefix.is_empty() {
            break;
        }
    }
    prefix.into_iter().collect()
}

/// Word being typed before the cursor: `(start_in_chars, text)`.
/// Returns `None` if the character before the cursor is not a word character.
pub fn word_before_cursor(line: &str, cursor_col: usize) -> Option<(usize, String)> {
    let chars: Vec<char> = line.chars().collect();
    let end = cursor_col.min(chars.len());
    if end == 0 || !is_word_char(chars[end - 1]) {
        return None;
    }
    let mut start = end;
    while start > 0 && is_word_char(chars[start - 1]) {
        start -= 1;
    }
    Some((start, chars[start..end].iter().collect()))
}

/// Real, useful keywords per language. Accepts common aliases
/// (`rs`, `py`, `js`, `ts`, `sh`, `bash`, `golang`...). An unknown
/// language returns an empty list.
pub fn keywords_for(language: &str) -> Vec<&'static str> {
    match language.to_ascii_lowercase().as_str() {
        "rust" | "rs" => vec![
            "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
            "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop",
            "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self",
            "static", "struct", "super", "trait", "true", "type", "unsafe", "use", "where",
            "while",
        ],
        "python" | "py" => vec![
            "and", "as", "assert", "async", "await", "break", "class", "continue", "def",
            "del", "elif", "else", "except", "False", "finally", "for", "from", "global",
            "if", "import", "in", "is", "lambda", "None", "nonlocal", "not", "or", "pass",
            "raise", "return", "True", "try", "while", "with", "yield",
        ],
        "javascript" | "js" | "typescript" | "ts" => vec![
            "async", "await", "break", "case", "catch", "class", "const", "continue",
            "default", "delete", "do", "else", "export", "extends", "false", "finally",
            "for", "function", "if", "import", "in", "instanceof", "let", "new", "null",
            "of", "return", "static", "super", "switch", "this", "throw", "true", "try",
            "typeof", "undefined", "var", "void", "while", "yield",
        ],
        "c" | "h" => vec![
            "auto", "break", "case", "char", "const", "continue", "default", "do", "double",
            "else", "enum", "extern", "float", "for", "goto", "if", "inline", "int",
            "long", "register", "restrict", "return", "short", "signed", "sizeof",
            "static", "struct", "switch", "typedef", "union", "unsigned", "void",
            "volatile", "while",
        ],
        "go" | "golang" => vec![
            "break", "case", "chan", "const", "continue", "default", "defer", "else",
            "fallthrough", "for", "func", "go", "goto", "if", "import", "interface",
            "map", "package", "range", "return", "select", "struct", "switch", "type",
            "var",
        ],
        "shell" | "sh" | "bash" | "zsh" => vec![
            "case", "do", "done", "echo", "elif", "else", "esac", "exit", "export", "fi",
            "for", "function", "if", "in", "local", "read", "return", "select", "set",
            "shift", "source", "then", "until", "while",
        ],
        _ => Vec::new(),
    }
}

/// Detects the language from the file extension, for [`keywords_for`].
pub fn language_for_extension(extension: &str) -> Option<&'static str> {
    match extension.trim_start_matches('.').to_ascii_lowercase().as_str() {
        "rs" => Some("rust"),
        "py" | "pyi" => Some("python"),
        "js" | "mjs" | "cjs" => Some("javascript"),
        "ts" | "tsx" | "jsx" => Some("typescript"),
        "c" | "h" => Some("c"),
        "go" => Some("go"),
        "sh" | "bash" | "zsh" => Some("shell"),
        "md" | "markdown" => Some("markdown"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|s| s.to_string()).collect()
    }

    fn labels(items: &[CompletionItem]) -> Vec<&str> {
        items.iter().map(|item| item.label.as_str()).collect()
    }

    #[test]
    fn words_in_a_line() {
        assert_eq!(
            words_in_line("let total = sum(a, b_2) + 42;"),
            vec!["let", "total", "sum", "a", "b_2"]
        );
        assert_eq!(words_in_line("caf\u{e9} and tea"), vec!["caf\u{e9}", "and", "tea"]);
        assert!(words_in_line("123 4.5 !!!").is_empty());
        assert!(words_in_line("").is_empty());
    }

    #[test]
    fn collect_by_frequency() {
        let doc = lines(&["cat black", "cat white", "dog black", "cat"]);
        assert_eq!(
            collect_words(&doc, 3),
            vec!["cat", "black", "dog", "white"]
        );
        // min_len filters out short words.
        assert_eq!(collect_words(&doc, 5), vec!["black", "white"]);
        let with_counts = collect_words_with_counts(&doc, 3);
        assert_eq!(with_counts[0], ("cat".to_string(), 3));
    }

    #[test]
    fn collect_ties_alphabetically() {
        let doc = lines(&["zebra apple", "apple zebra"]);
        assert_eq!(collect_words(&doc, 3), vec!["apple", "zebra"]);
    }

    #[test]
    fn completes_by_prefix() {
        let words = lines(&["println", "print", "private", "public", "fn"]);
        let items = complete("pri", &words, &[], 10);
        assert_eq!(labels(&items), vec!["print", "println", "private"]);
        assert!(items.iter().all(|i| i.kind == CompletionKind::Word));
    }

    #[test]
    fn completes_with_keywords_without_duplicates() {
        let words = lines(&["function", "funnel"]);
        let items = complete("fun", &words, keywords_for("javascript").as_slice(), 10);
        assert_eq!(labels(&items), vec!["funnel", "function"]);
        // "function" came from the keywords (first source).
        assert_eq!(items[1].kind, CompletionKind::Keyword);
    }

    #[test]
    fn completes_fuzzily_when_not_a_prefix() {
        let words = lines(&["println", "private", "other"]);
        let items = complete("prln", &words, &[], 10);
        assert_eq!(labels(&items), vec!["println"]);
        // A real prefix always comes before a fuzzy match.
        let words = lines(&["xprint", "print"]);
        let items = complete("print", &words, &[], 10);
        assert_eq!(labels(&items), vec!["xprint"]);
    }

    #[test]
    fn completes_ignoring_prefix_case() {
        let words = lines(&["Println", "print"]);
        let items = complete("pri", &words, &[], 10);
        // Exact case first.
        assert_eq!(labels(&items), vec!["print", "Println"]);
    }

    #[test]
    fn does_not_suggest_what_was_already_typed() {
        let words = lines(&["print", "println"]);
        let items = complete("print", &words, &[], 10);
        assert_eq!(labels(&items), vec!["println"]);
    }

    #[test]
    fn completion_respects_the_limit() {
        let words = lines(&["alpha", "alphabet", "alpine", "algae"]);
        assert_eq!(complete("al", &words, &[], 2).len(), 2);
        assert!(complete("al", &words, &[], 0).is_empty());
        assert!(complete("zz", &words, &[], 10).is_empty());
    }

    #[test]
    fn empty_prefix_lists_sources() {
        let words = lines(&["my_word"]);
        let items = complete("", &words, &["fn", "let"], 10);
        assert_eq!(labels(&items), vec!["fn", "let", "my_word"]);
    }

    #[test]
    fn completes_everything_with_snippets_and_paths() {
        let words = lines(&["primary"]);
        let items = complete_all(
            "pri",
            &words,
            &[],
            &[("println", "print line")],
            &lines(&["src/primary.rs"]),
            10,
        );
        let names = labels(&items);
        assert!(names.contains(&"println"));
        assert!(names.contains(&"primary"));
        let snippet = items.iter().find(|i| i.label == "println").unwrap();
        assert_eq!(snippet.kind, CompletionKind::Snippet);
        assert_eq!(snippet.detail, "print line");
    }

    #[test]
    fn common_prefix_cases() {
        assert_eq!(
            common_prefix(&lines(&["println", "print", "private"])),
            "pri"
        );
        assert_eq!(common_prefix(&lines(&["abc"])), "abc");
        assert_eq!(common_prefix(&lines(&["abc", "xyz"])), "");
        assert_eq!(common_prefix(&[]), "");
        assert_eq!(common_prefix(&lines(&["caf\u{e9}", "caf\u{e9}s"])), "caf\u{e9}");
    }

    #[test]
    fn word_before_the_cursor() {
        assert_eq!(
            word_before_cursor("let total = sum", 15),
            Some((12, "sum".to_string()))
        );
        assert_eq!(word_before_cursor("let x = ", 8), None);
        assert_eq!(word_before_cursor("", 0), None);
        assert_eq!(
            word_before_cursor("caf\u{e9}", 4),
            Some((0, "caf\u{e9}".to_string()))
        );
        // A cursor past the end is clamped to the line length.
        assert_eq!(word_before_cursor("abc", 99), Some((0, "abc".to_string())));
    }

    #[test]
    fn keywords_by_language() {
        for language in ["rust", "python", "javascript", "c", "go", "shell"] {
            let words = keywords_for(language);
            assert!(words.len() >= 20, "{language}");
        }
        assert!(keywords_for("rust").contains(&"fn"));
        assert!(keywords_for("python").contains(&"def"));
        assert!(keywords_for("javascript").contains(&"const"));
        assert!(keywords_for("c").contains(&"sizeof"));
        assert!(keywords_for("go").contains(&"func"));
        assert!(keywords_for("shell").contains(&"fi"));
        // Aliases and case.
        assert_eq!(keywords_for("rs"), keywords_for("Rust"));
        assert_eq!(keywords_for("py"), keywords_for("python"));
        assert!(keywords_for("cobol").is_empty());
        // No duplicates in any list.
        for language in ["rust", "python", "javascript", "c", "go", "shell"] {
            let words = keywords_for(language);
            let unique: HashSet<&&str> = words.iter().collect();
            assert_eq!(unique.len(), words.len(), "{language}");
        }
    }

    #[test]
    fn language_by_extension() {
        assert_eq!(language_for_extension("rs"), Some("rust"));
        assert_eq!(language_for_extension(".py"), Some("python"));
        assert_eq!(language_for_extension("MD"), Some("markdown"));
        assert_eq!(language_for_extension("xyz"), None);
    }

    #[test]
    fn item_kinds() {
        assert_eq!(CompletionKind::Keyword.as_str(), "keyword");
        assert_eq!(CompletionKind::Snippet.icon(), 's');
        let item = CompletionItem::word("test");
        assert_eq!(item.detail, "buffer");
    }
}
