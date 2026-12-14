//! Text statistics: counts, word frequency, and a formatted report.

use std::collections::HashMap;

/// Average reading speed used in the estimate (words/minute).
pub const WORDS_PER_MINUTE: f64 = 200.0;

/// Statistical summary of a document.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStats {
    /// Number of lines.
    pub lines: usize,
    /// Number of words (whitespace-separated sequences).
    pub words: usize,
    /// Total characters, including spaces and line breaks.
    pub chars: usize,
    /// Characters not counting whitespace.
    pub chars_no_spaces: usize,
    /// Bytes in UTF-8, including line breaks.
    pub bytes: usize,
    /// Sentences, counted by ending punctuation (`.`, `!`, `?`, `\u{2026}`).
    pub sentences: usize,
    /// Paragraphs: blocks of non-empty lines separated by empty ones.
    pub paragraphs: usize,
    /// Length in chars of the longest line.
    pub longest_line: usize,
    /// Average word length, in chars.
    pub average_word_len: f64,
    /// Estimated reading time, in minutes.
    pub reading_time_minutes: f64,
}

impl Default for TextStats {
    fn default() -> Self {
        TextStats {
            lines: 0,
            words: 0,
            chars: 0,
            chars_no_spaces: 0,
            bytes: 0,
            sentences: 0,
            paragraphs: 0,
            longest_line: 0,
            average_word_len: 0.0,
            reading_time_minutes: 0.0,
        }
    }
}

/// Words in a line: whitespace-separated chunks.
fn words_in(line: &str) -> impl Iterator<Item = &str> {
    line.split_whitespace()
}

/// Counts sentences in a text.
///
/// A sentence ends with `.`, `!`, `?`, or an ellipsis followed by a space
/// or the end of the text; sequences like `...` or `?!` count once.
/// Decimal numbers (`3.14`) do not end a sentence.
fn count_sentences(text: &str) -> usize {
    let chars: Vec<char> = text.chars().collect();
    let mut count = 0;
    let mut i = 0;
    while i < chars.len() {
        if matches!(chars[i], '.' | '!' | '?' | '\u{2026}') {
            // Skip the whole run of ending punctuation.
            let start = i;
            while i < chars.len() && matches!(chars[i], '.' | '!' | '?' | '\u{2026}') {
                i += 1;
            }
            let prev_is_digit = start > 0 && chars[start - 1].is_ascii_digit();
            let next = chars.get(i);
            let next_is_digit = next.map(|c| c.is_ascii_digit()).unwrap_or(false);
            let followed_by_space_or_end =
                next.map(|c| c.is_whitespace()).unwrap_or(true);
            if followed_by_space_or_end && !(prev_is_digit && next_is_digit) {
                count += 1;
            }
        } else {
            i += 1;
        }
    }
    count
}

/// Computes statistics for a document given as lines.
///
/// Line breaks count as one character (and one byte) between
/// lines, as in a plain text file.
pub fn compute_stats(lines: &[String]) -> TextStats {
    let mut stats = TextStats {
        lines: lines.len(),
        ..TextStats::default()
    };
    let mut word_chars = 0usize;
    let mut in_paragraph = false;
    for (idx, line) in lines.iter().enumerate() {
        let line_chars = line.chars().count();
        stats.chars += line_chars;
        stats.bytes += line.len();
        if idx + 1 < lines.len() {
            stats.chars += 1; // the line break
            stats.bytes += 1;
        }
        stats.chars_no_spaces += line.chars().filter(|c| !c.is_whitespace()).count();
        stats.longest_line = stats.longest_line.max(line_chars);
        for word in words_in(line) {
            stats.words += 1;
            word_chars += word.chars().count();
        }
        if line.trim().is_empty() {
            in_paragraph = false;
        } else if !in_paragraph {
            stats.paragraphs += 1;
            in_paragraph = true;
        }
    }
    let full_text = lines.join("\n");
    stats.sentences = count_sentences(&full_text);
    if stats.words > 0 {
        stats.average_word_len = word_chars as f64 / stats.words as f64;
        stats.reading_time_minutes = stats.words as f64 / WORDS_PER_MINUTE;
    }
    stats
}

/// Cleans a word for frequency counting: lowercase, without
/// punctuation at the edges. Returns empty if no letter/digit remains.
fn normalize_word(word: &str) -> String {
    word.trim_matches(|c: char| !c.is_alphanumeric())
        .to_lowercase()
}

/// Most frequent words, from most to least common
/// (alphabetical tiebreak), at most `limit` of them.
///
/// Counting ignores case and punctuation at word edges.
pub fn word_frequencies(lines: &[String], limit: usize) -> Vec<(String, usize)> {
    if limit == 0 {
        return Vec::new();
    }
    let mut counts: HashMap<String, usize> = HashMap::new();
    for line in lines {
        for raw in words_in(line) {
            let word = normalize_word(raw);
            if !word.is_empty() {
                *counts.entry(word).or_insert(0) += 1;
            }
        }
    }
    let mut freq: Vec<(String, usize)> = counts.into_iter().collect();
    freq.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
    freq.truncate(limit);
    freq
}

/// Formats a number with an English thousands separator (`1,234`).
fn format_number(n: usize) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// Reading time in words: seconds, minutes, or hours.
fn format_reading_time(minutes: f64) -> String {
    if minutes < 1.0 {
        let seconds = (minutes * 60.0).round() as usize;
        format!("{} second{}", seconds, if seconds == 1 { "" } else { "s" })
    } else if minutes < 60.0 {
        let rounded = minutes.round() as usize;
        format!(
            "{} minute{}",
            rounded,
            if rounded == 1 { "" } else { "s" }
        )
    } else {
        let hours = (minutes / 60.0).floor() as usize;
        let rest = (minutes % 60.0).round() as usize;
        format!("{}h{:02}min", hours, rest)
    }
}

/// Statistics report, one line per item.
pub fn format_stats(stats: &TextStats) -> String {
    let mut out = String::new();
    out.push_str(&format!("Lines: {}\n", format_number(stats.lines)));
    out.push_str(&format!("Words: {}\n", format_number(stats.words)));
    out.push_str(&format!(
        "Characters: {} (without spaces: {})\n",
        format_number(stats.chars),
        format_number(stats.chars_no_spaces)
    ));
    out.push_str(&format!("Bytes: {}\n", format_number(stats.bytes)));
    out.push_str(&format!("Sentences: {}\n", format_number(stats.sentences)));
    out.push_str(&format!(
        "Paragraphs: {}\n",
        format_number(stats.paragraphs)
    ));
    out.push_str(&format!(
        "Longest line: {} characters\n",
        format_number(stats.longest_line)
    ));
    out.push_str(&format!(
        "Average word length: {:.1} characters\n",
        stats.average_word_len
    ));
    out.push_str(&format!(
        "Estimated reading time: {}",
        format_reading_time(stats.reading_time_minutes)
    ));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn empty_document() {
        let stats = compute_stats(&[]);
        assert_eq!(stats.lines, 0);
        assert_eq!(stats.words, 0);
        assert_eq!(stats.chars, 0);
        assert_eq!(stats.average_word_len, 0.0);
        let stats = compute_stats(&make_lines(&[""]));
        assert_eq!(stats.lines, 1);
        assert_eq!(stats.paragraphs, 0);
    }

    #[test]
    fn basic_counts() {
        let stats = compute_stats(&make_lines(&["we have caf\u{00e9}", "purple"]));
        assert_eq!(stats.lines, 2);
        assert_eq!(stats.words, 4);
        // 12 + line break + 6
        assert_eq!(stats.chars, 19);
        assert_eq!(stats.chars_no_spaces, 2 + 4 + 4 + 6);
        assert_eq!(stats.longest_line, 12);
        // The accented word takes an extra byte in UTF-8.
        assert_eq!(stats.bytes, 20);
        assert!((stats.average_word_len - 4.0).abs() < 0.01);
        assert!((stats.reading_time_minutes - 0.02).abs() < 0.001);
    }

    #[test]
    fn sentences_and_paragraphs() {
        let stats = compute_stats(&make_lines(&[
            "Hello world! How are you?",
            "All good...",
            "",
            "Second paragraph. Value 3.14 exactly.",
            "",
            "",
            "Third",
        ]));
        assert_eq!(stats.sentences, 5);
        assert_eq!(stats.paragraphs, 3);
    }

    #[test]
    fn frequencies() {
        let freq = word_frequencies(
            &make_lines(&["house, House! street.", "house street street", "tree"]),
            10,
        );
        assert_eq!(
            freq,
            vec![
                ("house".to_string(), 3),
                ("street".to_string(), 3),
                ("tree".to_string(), 1),
            ]
        );
        assert_eq!(word_frequencies(&make_lines(&["a b"]), 0).len(), 0);
        assert_eq!(word_frequencies(&make_lines(&["a a b"]), 1).len(), 1);
    }

    #[test]
    fn format_the_report() {
        let stats = compute_stats(&make_lines(&["we have caf\u{00e9}"]));
        let text = format_stats(&stats);
        assert!(text.contains("Lines: 1"));
        assert!(text.contains("Words: 3"));
        assert!(text.contains("Estimated reading time:"));
        assert_eq!(format_number(0), "0");
        assert_eq!(format_number(999), "999");
        assert_eq!(format_number(1234567), "1,234,567");
    }

    #[test]
    fn reading_time() {
        assert_eq!(format_reading_time(0.5), "30 seconds");
        assert_eq!(format_reading_time(1.0), "1 minute");
        assert_eq!(format_reading_time(5.4), "5 minutes");
        assert_eq!(format_reading_time(90.0), "1h30min");
    }
}
