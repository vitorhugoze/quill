//! Indentation, comments, and bracket matching.
//!
//! All positions are `(line, column_in_chars)` tuples, with the column
//! counting Unicode characters (not bytes or visual columns), except
//! where the documentation explicitly says otherwise.

/// Returns the leading spaces and tabs of a line.
pub fn leading_whitespace(line: &str) -> &str {
    let end = line
        .char_indices()
        .find(|(_, c)| *c != ' ' && *c != '\t')
        .map(|(i, _)| i)
        .unwrap_or(line.len());
    &line[..end]
}

/// Visual width of the leading indentation, expanding tabs.
///
/// A tab advances to the next multiple of `tab_width`
/// (with a minimum of 1). Spaces count as one column each.
pub fn indent_level(line: &str, tab_width: usize) -> usize {
    let tab_width = tab_width.max(1);
    let mut col = 0usize;
    for c in leading_whitespace(line).chars() {
        match c {
            ' ' => col += 1,
            '\t' => col += tab_width - (col % tab_width),
            _ => break,
        }
    }
    col
}

/// Normalizes the language name for internal comparisons.
fn lang_key(language: &str) -> String {
    language.trim().to_ascii_lowercase()
}

/// Languages where a trailing `:` opens an indented block.
fn colon_opens_block(lang: &str) -> bool {
    matches!(lang, "python" | "py" | "ruby" | "rb" | "yaml" | "yml")
}

/// Words that, alone at the end of a line, call for more indentation.
fn ends_with_block_keyword(trimmed: &str, lang: &str) -> bool {
    let last_word: String = trimmed
        .chars()
        .rev()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    match lang {
        "ruby" | "rb" => matches!(
            last_word.as_str(),
            "do" | "begin" | "then" | "else" | "elsif" | "rescue" | "ensure"
        ),
        "lua" => matches!(last_word.as_str(), "do" | "then" | "else" | "repeat"),
        "shell" | "sh" | "bash" | "zsh" => {
            matches!(last_word.as_str(), "do" | "then" | "else")
        }
        "python" | "py" => matches!(last_word.as_str(), "else" | "try" | "finally"),
        _ => false,
    }
}

/// Python line that ends a block, suggesting the next one dedents.
fn python_dedent_after(trimmed: &str) -> bool {
    let first_word: String = trimmed
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    matches!(
        first_word.as_str(),
        "return" | "pass" | "break" | "continue" | "raise"
    )
}

/// Strips a simple line comment for analysis purposes.
fn strip_line_comment<'a>(line: &'a str, lang: &str) -> &'a str {
    let markers: &[&str] = match lang {
        "python" | "py" | "ruby" | "rb" | "shell" | "sh" | "bash" | "zsh"
        | "yaml" | "yml" | "toml" | "perl" | "r" => &["#"],
        "lua" | "sql" | "haskell" | "hs" => &["--"],
        _ => &["//"],
    };
    let mut in_str: Option<char> = None;
    let mut escaped = false;
    let bytes = line.as_bytes();
    let mut i = 0;
    while i < line.len() {
        let c = line[i..].chars().next().unwrap();
        if escaped {
            escaped = false;
            i += c.len_utf8();
            continue;
        }
        match in_str {
            Some(q) => {
                if c == '\\' {
                    escaped = true;
                } else if c == q {
                    in_str = None;
                }
                i += c.len_utf8();
            }
            None => {
                if c == '"' || c == '\'' || c == '`' {
                    in_str = Some(c);
                    i += c.len_utf8();
                } else if markers.iter().any(|m| line[i..].starts_with(m)) {
                    return &line[..i];
                } else {
                    let _ = bytes;
                    i += c.len_utf8();
                }
            }
        }
    }
    line
}

/// Balance of opening minus closing brackets on a line,
/// ignoring those that appear inside strings.
fn bracket_balance(text: &str) -> i32 {
    let mut balance = 0i32;
    let mut in_str: Option<char> = None;
    let mut escaped = false;
    for c in text.chars() {
        if escaped {
            escaped = false;
            continue;
        }
        match in_str {
            Some(q) => {
                if c == '\\' {
                    escaped = true;
                } else if c == q {
                    in_str = None;
                }
            }
            None => match c {
                '"' | '\'' | '`' => in_str = Some(c),
                '{' | '(' | '[' => balance += 1,
                '}' | ')' | ']' => balance -= 1,
                _ => {}
            },
        }
    }
    balance
}

/// Computes the suggested indentation for the line after `prev_line`.
///
/// `unit` is one indentation level (for example `"    "` or `"\t"`).
/// Adds a level after `{`, `(`, `[`, after `:` in languages such as
/// Python, and after block-opening keywords; removes a level after
/// Python exit statements (`return`, `pass`, etc.), never going
/// negative.
pub fn auto_indent_for(prev_line: &str, language: &str, unit: &str) -> String {
    let lang = lang_key(language);
    let base = leading_whitespace(prev_line).to_string();
    let code = strip_line_comment(prev_line, &lang);
    let trimmed = code.trim_end();
    if trimmed.is_empty() {
        return base;
    }
    let mut delta: i32 = 0;
    let balance = bracket_balance(trimmed);
    if balance > 0 {
        delta += 1;
    } else if trimmed.ends_with(':') && colon_opens_block(&lang) {
        delta += 1;
    } else if ends_with_block_keyword(trimmed, &lang) {
        delta += 1;
    }
    if delta == 0 && (lang == "python" || lang == "py") {
        if python_dedent_after(trimmed.trim_start()) {
            delta -= 1;
        }
    }
    apply_delta(&base, unit, delta)
}

/// Applies `delta` levels of `unit` to an existing indentation.
fn apply_delta(base: &str, unit: &str, delta: i32) -> String {
    if delta > 0 {
        let mut out = base.to_string();
        for _ in 0..delta {
            out.push_str(unit);
        }
        out
    } else if delta < 0 {
        let mut out = base.to_string();
        for _ in 0..(-delta) {
            if !unit.is_empty() && out.ends_with(unit) {
                out.truncate(out.len() - unit.len());
            } else {
                // Remove up to one level of spaces, or a single tab.
                let remove = if out.ends_with('\t') {
                    1
                } else {
                    out.chars()
                        .rev()
                        .take_while(|c| *c == ' ')
                        .count()
                        .min(unit.chars().count().max(1))
                };
                for _ in 0..remove {
                    out.pop();
                }
            }
        }
        out
    } else {
        base.to_string()
    }
}

/// Tells whether the current line should dedent by one level.
///
/// True when the first content is a closing bracket (`}`, `]`, `)`)
/// or a word that closes/reopens a block (`else`, `elif`, `catch`, ...).
pub fn should_dedent(line: &str, language: &str) -> bool {
    let lang = lang_key(language);
    let trimmed = line.trim_start();
    if trimmed.is_empty() {
        return false;
    }
    let first = trimmed.chars().next().unwrap();
    if matches!(first, '}' | ']' | ')') {
        return true;
    }
    let word: String = trimmed
        .chars()
        .take_while(|c| c.is_alphanumeric() || *c == '_')
        .collect();
    match lang.as_str() {
        "python" | "py" => matches!(
            word.as_str(),
            "else" | "elif" | "except" | "finally" | "case"
        ),
        "ruby" | "rb" => matches!(
            word.as_str(),
            "else" | "elsif" | "end" | "rescue" | "ensure" | "when"
        ),
        "lua" => matches!(word.as_str(), "else" | "elseif" | "end" | "until"),
        "shell" | "sh" | "bash" | "zsh" => {
            matches!(word.as_str(), "else" | "elif" | "fi" | "done" | "esac")
        }
        _ => matches!(
            word.as_str(),
            "else" | "catch" | "finally" | "case" | "default"
        ),
    }
}

/// Matching open/close pair, if `c` is a bracket.
fn bracket_pair(c: char) -> Option<(char, char, bool)> {
    match c {
        '(' => Some(('(', ')', true)),
        ')' => Some(('(', ')', false)),
        '[' => Some(('[', ']', true)),
        ']' => Some(('[', ']', false)),
        '{' => Some(('{', '}', true)),
        '}' => Some(('{', '}', false)),
        _ => None,
    }
}

/// State of the scanner that ignores strings and line comments.
///
/// Since line comments end at the end of the line and simple strings
/// are also handled per line, the state resets on each line; that is
/// enough for the usual matching in source code.
#[derive(Clone, Copy, PartialEq)]
enum ScanState {
    Normal,
    InString(char),
    InComment,
}

/// Marks, for each `(line, column)` position, whether the character is in
/// "real" code (outside a string and a line comment).
fn code_mask(lines: &[String]) -> Vec<Vec<bool>> {
    let mut mask = Vec::with_capacity(lines.len());
    for line in lines {
        let chars: Vec<char> = line.chars().collect();
        let mut row = vec![true; chars.len()];
        let mut state = ScanState::Normal;
        let mut escaped = false;
        let mut i = 0;
        while i < chars.len() {
            let c = chars[i];
            match state {
                ScanState::InComment => {
                    row[i] = false;
                    i += 1;
                }
                ScanState::InString(q) => {
                    row[i] = false;
                    if escaped {
                        escaped = false;
                    } else if c == '\\' {
                        escaped = true;
                    } else if c == q {
                        state = ScanState::Normal;
                    }
                    i += 1;
                }
                ScanState::Normal => {
                    let next = chars.get(i + 1).copied();
                    if (c == '/' && next == Some('/'))
                        || (c == '-' && next == Some('-'))
                    {
                        row[i] = false;
                        if i + 1 < chars.len() {
                            row[i + 1] = false;
                        }
                        state = ScanState::InComment;
                        i += 2;
                    } else if c == '#' {
                        row[i] = false;
                        state = ScanState::InComment;
                        i += 1;
                    } else if c == '"' || c == '\'' || c == '`' {
                        row[i] = false;
                        state = ScanState::InString(c);
                        escaped = false;
                        i += 1;
                    } else {
                        i += 1;
                    }
                }
            }
        }
        mask.push(row);
    }
    mask
}

/// Character at the given position, if it exists.
fn char_at(lines: &[String], pos: (usize, usize)) -> Option<char> {
    lines.get(pos.0)?.chars().nth(pos.1)
}

/// Finds the bracket matching the one at `pos`.
///
/// Works in both directions (open to close and vice versa),
/// counting nesting of the same kind and ignoring brackets inside
/// strings and simple line comments (`//`, `#`, `--`).
/// Returns `None` if there is no bracket in code at `pos` or if the
/// pair does not exist in the text.
pub fn find_matching_bracket(
    lines: &[String],
    pos: (usize, usize),
) -> Option<(usize, usize)> {
    let c = char_at(lines, pos)?;
    let (open, close, is_open) = bracket_pair(c)?;
    let mask = code_mask(lines);
    if !mask.get(pos.0).and_then(|r| r.get(pos.1)).copied().unwrap_or(false) {
        return None;
    }
    if is_open {
        let mut depth = 0i32;
        for (li, line) in lines.iter().enumerate().skip(pos.0) {
            for (ci, ch) in line.chars().enumerate() {
                if li == pos.0 && ci < pos.1 {
                    continue;
                }
                if !mask[li][ci] {
                    continue;
                }
                if ch == open {
                    depth += 1;
                } else if ch == close {
                    depth -= 1;
                    if depth == 0 {
                        return Some((li, ci));
                    }
                }
            }
        }
        None
    } else {
        let mut depth = 0i32;
        for li in (0..=pos.0).rev() {
            let chars: Vec<char> = lines[li].chars().collect();
            let last = if li == pos.0 {
                pos.1.min(chars.len().saturating_sub(1))
            } else {
                chars.len().saturating_sub(1)
            };
            if chars.is_empty() {
                continue;
            }
            for ci in (0..=last).rev() {
                if !mask[li][ci] {
                    continue;
                }
                let ch = chars[ci];
                if ch == close {
                    depth += 1;
                } else if ch == open {
                    depth -= 1;
                    if depth == 0 {
                        return Some((li, ci));
                    }
                }
            }
        }
        None
    }
}

/// Finds a bracket at `pos` or immediately before it, and its pair.
///
/// Useful for highlighting the pair when the cursor is just after a close.
/// Returns `(bracket_position, pair_position)`.
pub fn bracket_at_or_near(
    lines: &[String],
    pos: (usize, usize),
) -> Option<((usize, usize), (usize, usize))> {
    let mut candidates = vec![pos];
    if pos.1 > 0 {
        candidates.push((pos.0, pos.1 - 1));
    } else if pos.0 > 0 {
        let prev_len = lines.get(pos.0 - 1).map(|l| l.chars().count()).unwrap_or(0);
        if prev_len > 0 {
            candidates.push((pos.0 - 1, prev_len - 1));
        }
    }
    candidates.push((pos.0, pos.1 + 1));
    for cand in candidates {
        if let Some(c) = char_at(lines, cand) {
            if bracket_pair(c).is_some() {
                if let Some(m) = find_matching_bracket(lines, cand) {
                    return Some((cand, m));
                }
            }
        }
    }
    None
}

/// Line comment prefix for the language, if it has a simple one.
pub fn comment_prefix(language: &str) -> Option<&'static str> {
    match lang_key(language).as_str() {
        "rust" | "rs" | "c" | "cpp" | "c++" | "java" | "javascript" | "js"
        | "typescript" | "ts" | "go" | "swift" | "kotlin" | "scala" | "php"
        | "dart" | "zig" | "csharp" | "c#" => Some("//"),
        "python" | "py" | "ruby" | "rb" | "shell" | "sh" | "bash" | "zsh"
        | "yaml" | "yml" | "toml" | "perl" | "r" | "makefile" | "dockerfile"
        | "elixir" | "julia" => Some("#"),
        "lua" | "sql" | "haskell" | "hs" | "elm" => Some("--"),
        "lisp" | "clojure" | "scheme" | "ini" => Some(";"),
        "vim" | "vimscript" => Some("\""),
        "tex" | "latex" | "matlab" | "erlang" => Some("%"),
        _ => None,
    }
}

/// Block comment pair, for languages without a line comment.
fn block_comment(language: &str) -> Option<(&'static str, &'static str)> {
    match lang_key(language).as_str() {
        "html" | "xml" | "markdown" | "md" | "svg" => Some(("<!--", "-->")),
        "css" | "scss" | "less" => Some(("/*", "*/")),
        _ => None,
    }
}

/// Comments or uncomments the line range (inclusive at both ends).
///
/// If all non-empty lines are already commented, removes the
/// comment; otherwise, comments them all. The prefix is inserted at the
/// smallest common indentation, preserving alignment. Empty lines are
/// ignored. Returns `true` if it commented, `false` if it uncommented (or if
/// nothing was done).
pub fn toggle_comment(
    lines: &mut Vec<String>,
    start_line: usize,
    end_line: usize,
    language: &str,
) -> bool {
    if lines.is_empty() || start_line >= lines.len() {
        return false;
    }
    let start = start_line.min(end_line);
    let end = end_line.max(start_line).min(lines.len() - 1);
    if let Some((open, close)) = block_comment(language) {
        return toggle_block_comment(lines, start, end, open, close);
    }
    let prefix = match comment_prefix(language) {
        Some(p) => p,
        None => return false,
    };
    let non_empty: Vec<usize> = (start..=end)
        .filter(|&i| !lines[i].trim().is_empty())
        .collect();
    if non_empty.is_empty() {
        return false;
    }
    let all_commented = non_empty
        .iter()
        .all(|&i| lines[i].trim_start().starts_with(prefix));
    if all_commented {
        for &i in &non_empty {
            let indent_len = leading_whitespace(&lines[i]).len();
            let rest = &lines[i][indent_len + prefix.len()..];
            let rest = rest.strip_prefix(' ').unwrap_or(rest);
            lines[i] = format!("{}{}", &lines[i][..indent_len], rest);
        }
        false
    } else {
        let min_indent = non_empty
            .iter()
            .map(|&i| leading_whitespace(&lines[i]).len())
            .min()
            .unwrap_or(0);
        for &i in &non_empty {
            let line = lines[i].clone();
            lines[i] = format!(
                "{}{} {}",
                &line[..min_indent],
                prefix,
                &line[min_indent..]
            );
        }
        true
    }
}

/// Block version (`<!-- -->`, `/* */`) of the comment toggle.
fn toggle_block_comment(
    lines: &mut Vec<String>,
    start: usize,
    end: usize,
    open: &str,
    close: &str,
) -> bool {
    let first = lines[start].trim_start().to_string();
    let last = lines[end].trim_end().to_string();
    if first.starts_with(open) && last.ends_with(close) {
        // Uncomment: remove the opening and closing markers.
        let indent_len = leading_whitespace(&lines[start]).len();
        let rest = lines[start][indent_len + open.len()..]
            .strip_prefix(' ')
            .map(|s| s.to_string())
            .unwrap_or_else(|| lines[start][indent_len + open.len()..].to_string());
        lines[start] = format!("{}{}", &lines[start][..indent_len], rest);
        let trimmed_end = lines[end].trim_end().len();
        let mut tail = lines[end][..trimmed_end - close.len()].to_string();
        if tail.ends_with(' ') {
            tail.pop();
        }
        tail.push_str(&lines[end][trimmed_end..]);
        lines[end] = tail;
        false
    } else {
        let indent_len = leading_whitespace(&lines[start]).len();
        lines[start] = format!(
            "{}{} {}",
            &lines[start][..indent_len],
            open,
            &lines[start][indent_len..]
        );
        lines[end] = format!("{} {}", lines[end], close);
        true
    }
}

/// Converts leading indentation between tabs and spaces.
///
/// With `from_tab = true`, each leading tab becomes `tab_width`
/// spaces; otherwise, groups of `tab_width` leading spaces
/// become a tab (leftover spaces are kept). Only the
/// leading indentation is touched. Returns how many lines changed.
pub fn convert_indentation(
    lines: &mut Vec<String>,
    from_tab: bool,
    tab_width: usize,
) -> usize {
    let tab_width = tab_width.max(1);
    let mut changed = 0usize;
    for line in lines.iter_mut() {
        let indent = leading_whitespace(line).to_string();
        if indent.is_empty() {
            continue;
        }
        let rest = line[indent.len()..].to_string();
        let new_indent = if from_tab {
            if !indent.contains('\t') {
                continue;
            }
            let mut out = String::new();
            let mut col = 0usize;
            for c in indent.chars() {
                match c {
                    '\t' => {
                        let n = tab_width - (col % tab_width);
                        out.extend(std::iter::repeat(' ').take(n));
                        col += n;
                    }
                    _ => {
                        out.push(' ');
                        col += 1;
                    }
                }
            }
            out
        } else {
            let spaces = indent.chars().take_while(|c| *c == ' ').count();
            if spaces < tab_width {
                continue;
            }
            let tabs = spaces / tab_width;
            let leftover = spaces % tab_width;
            let mut out = "\t".repeat(tabs);
            out.push_str(&" ".repeat(leftover));
            out.push_str(&indent[spaces..]);
            out
        };
        if new_indent != indent {
            *line = format!("{}{}", new_indent, rest);
            changed += 1;
        }
    }
    changed
}

#[cfg(test)]
mod tests {
    use super::*;

    fn to_lines(v: &[&str]) -> Vec<String> {
        v.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn whitespace_and_level() {
        assert_eq!(leading_whitespace("    x"), "    ");
        assert_eq!(leading_whitespace("\t\tx"), "\t\t");
        assert_eq!(leading_whitespace("x"), "");
        assert_eq!(leading_whitespace("   "), "   ");
        assert_eq!(indent_level("    x", 4), 4);
        assert_eq!(indent_level("\tx", 4), 4);
        assert_eq!(indent_level("  \tx", 4), 4);
        assert_eq!(indent_level("\t\tx", 2), 4);
        assert_eq!(indent_level("x", 4), 0);
    }

    #[test]
    fn auto_indent_braces_and_parentheses() {
        assert_eq!(auto_indent_for("fn main() {", "rust", "    "), "    ");
        assert_eq!(auto_indent_for("    if x {", "rust", "    "), "        ");
        assert_eq!(auto_indent_for("foo(", "rust", "  "), "  ");
        assert_eq!(auto_indent_for("let v = [", "rust", "\t"), "\t");
        assert_eq!(auto_indent_for("    let x = 1;", "rust", "    "), "    ");
        assert_eq!(auto_indent_for("", "rust", "    "), "");
        assert_eq!(auto_indent_for("fn f() { // opens", "rust", "    "), "    ");
    }

    #[test]
    fn auto_indent_python() {
        assert_eq!(auto_indent_for("def f():", "python", "    "), "    ");
        assert_eq!(auto_indent_for("    if x:", "python", "    "), "        ");
        assert_eq!(auto_indent_for("    return 1", "python", "    "), "");
        assert_eq!(auto_indent_for("        pass", "python", "    "), "    ");
        assert_eq!(auto_indent_for("    x = 1  # note:", "python", "    "), "    ");
    }

    #[test]
    fn auto_indent_keywords() {
        assert_eq!(auto_indent_for("if x then", "lua", "  "), "  ");
        assert_eq!(auto_indent_for("items.each do", "ruby", "  "), "  ");
        assert_eq!(auto_indent_for("if x; then", "bash", "  "), "  ");
    }

    #[test]
    fn dedent() {
        assert!(should_dedent("}", "rust"));
        assert!(should_dedent("    ]", "rust"));
        assert!(should_dedent(") ", "rust"));
        assert!(should_dedent("} else {", "rust"));
        assert!(should_dedent("else:", "python"));
        assert!(should_dedent("elif x:", "python"));
        assert!(should_dedent("end", "ruby"));
        assert!(should_dedent("fi", "bash"));
        assert!(!should_dedent("let x = 1;", "rust"));
        assert!(!should_dedent("", "rust"));
        assert!(!should_dedent("elsewhere = 1", "python"));
    }

    #[test]
    fn simple_and_nested_matching() {
        let ls = to_lines(&["fn f() {", "    g(x[0]);", "}"]);
        assert_eq!(find_matching_bracket(&ls, (0, 7)), Some((2, 0)));
        assert_eq!(find_matching_bracket(&ls, (2, 0)), Some((0, 7)));
        assert_eq!(find_matching_bracket(&ls, (1, 5)), Some((1, 10)));
        assert_eq!(find_matching_bracket(&ls, (1, 7)), Some((1, 9)));
        assert_eq!(find_matching_bracket(&ls, (1, 9)), Some((1, 7)));
        assert_eq!(find_matching_bracket(&ls, (0, 0)), None);
    }

    #[test]
    fn matching_ignores_strings_and_comments() {
        let ls = to_lines(&["let s = \"(\";", "foo(); // )", "bar();"]);
        // The '(' inside the string matches nothing.
        assert_eq!(find_matching_bracket(&ls, (0, 9)), None);
        // foo's pair is the ')' before the comment.
        assert_eq!(find_matching_bracket(&ls, (1, 3)), Some((1, 4)));
        let ls2 = to_lines(&["a {", "  // }", "  b();", "}"]);
        assert_eq!(find_matching_bracket(&ls2, (0, 2)), Some((3, 0)));
        let ls3 = to_lines(&["x = (1 # )", "     + 2)"]);
        assert_eq!(find_matching_bracket(&ls3, (0, 4)), Some((1, 8)));
    }

    #[test]
    fn matching_without_pair() {
        let ls = to_lines(&["foo(", "bar"]);
        assert_eq!(find_matching_bracket(&ls, (0, 3)), None);
        assert_eq!(find_matching_bracket(&ls, (9, 0)), None);
    }

    #[test]
    fn bracket_near_cursor() {
        let ls = to_lines(&["foo(bar)"]);
        assert_eq!(bracket_at_or_near(&ls, (0, 8)), Some(((0, 7), (0, 3))));
        assert_eq!(bracket_at_or_near(&ls, (0, 3)), Some(((0, 3), (0, 7))));
        assert_eq!(bracket_at_or_near(&ls, (0, 5)), None);
    }

    #[test]
    fn comment_prefixes() {
        assert_eq!(comment_prefix("rust"), Some("//"));
        assert_eq!(comment_prefix("Python"), Some("#"));
        assert_eq!(comment_prefix("lua"), Some("--"));
        assert_eq!(comment_prefix("html"), None);
        assert_eq!(comment_prefix("unknownlang"), None);
    }

    #[test]
    fn comment_and_uncomment() {
        let mut ls = to_lines(&["let a = 1;", "    let b = 2;", ""]);
        assert!(toggle_comment(&mut ls, 0, 2, "rust"));
        assert_eq!(ls[0], "// let a = 1;");
        assert_eq!(ls[1], "//     let b = 2;");
        assert_eq!(ls[2], "");
        assert!(!toggle_comment(&mut ls, 0, 2, "rust"));
        assert_eq!(ls[0], "let a = 1;");
        assert_eq!(ls[1], "    let b = 2;");
    }

    #[test]
    fn mixed_commenting_comments_everything() {
        let mut ls = to_lines(&["# already", "x = 1"]);
        assert!(toggle_comment(&mut ls, 0, 1, "python"));
        assert_eq!(ls[0], "# # already");
        assert_eq!(ls[1], "# x = 1");
    }

    #[test]
    fn comment_html_and_css() {
        let mut ls = to_lines(&["<p>hi</p>"]);
        assert!(toggle_comment(&mut ls, 0, 0, "html"));
        assert_eq!(ls[0], "<!-- <p>hi</p> -->");
        assert!(!toggle_comment(&mut ls, 0, 0, "html"));
        assert_eq!(ls[0], "<p>hi</p>");
        let mut css = to_lines(&["a {", "  color: red;", "}"]);
        assert!(toggle_comment(&mut css, 0, 2, "css"));
        assert_eq!(css[0], "/* a {");
        assert_eq!(css[2], "} */");
        assert!(!toggle_comment(&mut css, 0, 2, "css"));
        assert_eq!(css[0], "a {");
        assert_eq!(css[2], "}");
    }

    #[test]
    fn convert_indentation_test() {
        let mut ls = to_lines(&["\tx", "\t\ty", "z", "  \tw"]);
        assert_eq!(convert_indentation(&mut ls, true, 4), 3);
        assert_eq!(ls, to_lines(&["    x", "        y", "z", "    w"]));
        let mut ls2 = to_lines(&["        x", "      y", "  z"]);
        assert_eq!(convert_indentation(&mut ls2, false, 4), 2);
        assert_eq!(ls2, to_lines(&["\t\tx", "\t  y", "  z"]));
    }
}
