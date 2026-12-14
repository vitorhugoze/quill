//! Syntax highlighting for the quill editor.
//!
//! A line-by-line tokenizer, written from scratch: it recognizes comments
//! (line and block comments, with state carried between lines), strings with escapes,
//! character literals, numbers in several bases, keywords for each
//! language, types, functions, constants, and operators. Span positions
//! are columns in characters (not bytes), which is what the renderer
//! uses to position the cursor.

use crate::theme::{Style, Theme};

/// Category of a highlighted span.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TokenKind {
    Keyword,
    StringLit,
    Number,
    Comment,
    Function,
    Type,
    Operator,
    Punctuation,
    Constant,
    Plain,
    Preprocessor,
    Heading,
    Link,
    Code,
}

/// A span of a line: columns in characters, `end` exclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Span {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
}

impl Span {
    pub fn new(start: usize, end: usize, kind: TokenKind) -> Span {
        Span { start, end, kind }
    }

    /// Width of the span in characters.
    pub fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    pub fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    pub fn contains(&self, column: usize) -> bool {
        column >= self.start && column < self.end
    }
}

/// Text of a span within the original line.
pub fn span_text(line: &str, span: &Span) -> String {
    line.chars()
        .skip(span.start)
        .take(span.len())
        .collect::<String>()
        .trim()
        .to_string()
}

/// Category at the given column, or `Plain` if no span covers it.
pub fn kind_at(spans: &[Span], column: usize) -> TokenKind {
    for span in spans {
        if span.contains(column) {
            return span.kind;
        }
    }
    TokenKind::Plain
}

/// Visual style for each category, taken from the active theme.
pub fn style_for(kind: TokenKind, theme: &Theme) -> Style {
    match kind {
        TokenKind::Keyword => theme.keyword,
        TokenKind::StringLit => theme.string,
        TokenKind::Number => theme.number,
        TokenKind::Comment => theme.comment,
        TokenKind::Function => theme.function,
        TokenKind::Type => theme.type_,
        TokenKind::Operator => theme.operator,
        TokenKind::Punctuation => theme.punctuation,
        TokenKind::Constant => theme.constant,
        TokenKind::Plain => Style::fg(theme.foreground),
        // Categories without their own color reuse nearby theme colors.
        TokenKind::Preprocessor => theme.constant,
        TokenKind::Heading => theme.keyword.bold(),
        TokenKind::Link => theme.function.underline(),
        TokenKind::Code => theme.string.with_bg(theme.current_line_bg),
    }
}

/// Canonical name of a language, accepting common aliases.
pub fn normalize_language(language: &str) -> &'static str {
    match language.trim().to_lowercase().as_str() {
        "rust" | "rs" => "rust",
        "python" | "py" | "python3" => "python",
        "javascript" | "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "typescript" | "ts" | "tsx" => "typescript",
        "c" | "h" => "c",
        "cpp" | "c++" | "cxx" | "cc" | "hpp" => "cpp",
        "go" | "golang" => "go",
        "java" => "java",
        "shell" | "sh" | "bash" | "zsh" | "fish" => "shell",
        "html" | "htm" | "xml" | "svg" => "html",
        "css" | "scss" | "sass" | "less" => "css",
        "json" | "jsonc" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "markdown" | "md" => "markdown",
        "sql" => "sql",
        _ => "text",
    }
}

/// Language for a path, based on its extension or file name.
pub fn language_for_path(path: &str) -> &'static str {
    let base = path.rsplit(['/', '\\']).next().unwrap_or(path);
    let lower = base.to_lowercase();
    match lower.as_str() {
        "makefile" | "gnumakefile" | "dockerfile" | "containerfile" => return "shell",
        "cargo.toml" => return "toml",
        "cargo.lock" => return "toml",
        ".gitignore" | ".dockerignore" | "license" | "readme" => return "text",
        ".bashrc" | ".zshrc" | ".profile" | ".bash_profile" => return "shell",
        _ => {}
    }
    if lower.starts_with("dockerfile.") {
        return "shell";
    }
    let Some(pos) = lower.rfind('.') else {
        return "text";
    };
    if pos == 0 {
        return "text";
    }
    match &lower[pos + 1..] {
        "rs" => "rust",
        "py" | "pyw" | "pyi" => "python",
        "js" | "jsx" | "mjs" | "cjs" => "javascript",
        "ts" | "tsx" | "mts" | "cts" => "typescript",
        "c" | "h" => "c",
        "cpp" | "cxx" | "cc" | "hpp" | "hh" | "hxx" => "cpp",
        "go" => "go",
        "java" => "java",
        "sh" | "bash" | "zsh" | "fish" => "shell",
        "html" | "htm" | "xml" | "svg" | "xhtml" => "html",
        "css" | "scss" | "sass" | "less" => "css",
        "json" | "jsonc" | "json5" => "json",
        "toml" => "toml",
        "yaml" | "yml" => "yaml",
        "md" | "markdown" | "mdx" => "markdown",
        "sql" => "sql",
        _ => "text",
    }
}

/// Language suggested by a shebang line (`#!/usr/bin/env python3`).
pub fn language_for_shebang(line: &str) -> &'static str {
    let Some(rest) = line.trim_start().strip_prefix("#!") else {
        return "text";
    };
    let rest = rest.to_lowercase();
    for (needle, language) in [
        ("python", "python"),
        ("node", "javascript"),
        ("deno", "typescript"),
        ("bash", "shell"),
        ("zsh", "shell"),
        ("sh", "shell"),
        ("fish", "shell"),
    ] {
        if rest.contains(needle) {
            return language;
        }
    }
    "text"
}

/// Keywords for each language.
fn keywords_for(language: &str) -> &'static [&'static str] {
    match language {
        "rust" => &[
            "as", "async", "await", "break", "const", "continue", "crate", "dyn",
            "else", "enum", "extern", "fn", "for", "if", "impl", "in", "let",
            "loop", "match", "mod", "move", "mut", "pub", "ref", "return",
            "self", "Self", "static", "struct", "super", "trait", "type",
            "unsafe", "use", "where", "while",
        ],
        "python" => &[
            "and", "as", "assert", "async", "await", "break", "class",
            "continue", "def", "del", "elif", "else", "except", "finally",
            "for", "from", "global", "if", "import", "in", "is", "lambda",
            "nonlocal", "not", "or", "pass", "raise", "return", "try",
            "while", "with", "yield",
        ],
        "javascript" | "typescript" => &[
            "async", "await", "break", "case", "catch", "class", "const",
            "continue", "default", "delete", "do", "else", "export",
            "extends", "finally", "for", "from", "function", "if", "import",
            "in", "instanceof", "let", "new", "of", "return", "static",
            "super", "switch", "this", "throw", "try", "typeof", "var",
            "void", "while", "yield", "interface", "type", "enum",
            "implements", "readonly", "private", "public", "protected",
            "abstract", "namespace", "declare", "keyof",
        ],
        "c" => &[
            "auto", "break", "case", "const", "continue", "default", "do",
            "else", "enum", "extern", "for", "goto", "if", "inline",
            "register", "restrict", "return", "sizeof", "static", "struct",
            "switch", "typedef", "union", "volatile", "while",
        ],
        "cpp" => &[
            "alignas", "auto", "break", "case", "catch", "class", "concept",
            "const", "constexpr", "consteval", "continue", "default",
            "delete", "do", "else", "enum", "explicit", "export", "extern",
            "for", "friend", "goto", "if", "inline", "mutable", "namespace",
            "new", "noexcept", "operator", "private", "protected", "public",
            "requires", "return", "sizeof", "static", "struct", "switch",
            "template", "this", "throw", "try", "typedef", "typename",
            "union", "using", "virtual", "volatile", "while",
        ],
        "go" => &[
            "break", "case", "chan", "const", "continue", "default", "defer",
            "else", "fallthrough", "for", "func", "go", "goto", "if",
            "import", "interface", "map", "package", "range", "return",
            "select", "struct", "switch", "type", "var",
        ],
        "java" => &[
            "abstract", "assert", "break", "case", "catch", "class", "const",
            "continue", "default", "do", "else", "enum", "extends", "final",
            "finally", "for", "goto", "if", "implements", "import",
            "instanceof", "interface", "native", "new", "package", "private",
            "protected", "public", "return", "static", "strictfp", "super",
            "switch", "synchronized", "this", "throw", "throws", "transient",
            "try", "volatile", "while", "var", "record", "sealed", "permits",
            "yield",
        ],
        "shell" => &[
            "if", "then", "else", "elif", "fi", "case", "esac", "for",
            "while", "until", "do", "done", "in", "function", "select",
            "time", "coproc", "return", "exit", "local", "export",
            "readonly", "declare", "typeset", "shift", "source",
        ],
        "css" => &[
            "important", "media", "supports", "keyframes", "font-face",
            "import", "charset", "root", "hover", "focus", "active",
            "visited", "first-child", "last-child", "nth-child", "before",
            "after", "not", "and", "or", "only", "screen", "print",
        ],
        "sql" => &[
            "select", "from", "where", "insert", "into", "values", "update",
            "set", "delete", "create", "table", "drop", "alter", "join",
            "left", "right", "inner", "outer", "full", "cross", "on",
            "group", "by", "order", "having", "limit", "offset", "union",
            "all", "distinct", "as", "and", "or", "not", "null", "primary",
            "key", "foreign", "references", "index", "view", "case", "when",
            "then", "else", "end", "between", "like", "in", "is", "exists",
            "count", "sum", "avg", "min", "max",
        ],
        "yaml" | "toml" | "json" => &[],
        _ => &[],
    }
}

/// Known types (primitives and common standard-library types).
fn known_types_for(language: &str) -> &'static [&'static str] {
    match language {
        "rust" => &[
            "bool", "char", "str", "i8", "i16", "i32", "i64", "i128", "isize",
            "u8", "u16", "u32", "u64", "u128", "usize", "f32", "f64",
            "String", "Vec", "Option", "Result", "Box", "Some", "None", "Ok",
            "Err",
        ],
        "python" => &[
            "int", "float", "str", "bool", "list", "dict", "set", "tuple",
            "bytes", "object", "type",
        ],
        "javascript" | "typescript" => &[
            "string", "number", "boolean", "any", "unknown", "never",
            "object", "symbol", "bigint", "Array", "Promise", "Map", "Set",
            "Date", "RegExp", "Error", "Record", "Partial",
        ],
        "c" | "cpp" => &[
            "void", "char", "short", "int", "long", "float", "double",
            "signed", "unsigned", "bool", "size_t", "uint8_t", "uint16_t",
            "uint32_t", "uint64_t", "int8_t", "int16_t", "int32_t",
            "int64_t", "string", "vector", "map", "auto_ptr",
        ],
        "go" => &[
            "bool", "byte", "rune", "string", "int", "int8", "int16",
            "int32", "int64", "uint", "uint8", "uint16", "uint32", "uint64",
            "uintptr", "float32", "float64", "complex64", "complex128",
            "error", "any",
        ],
        "java" => &[
            "boolean", "byte", "char", "short", "int", "long", "float",
            "double", "void", "String", "Object", "Integer", "Boolean",
            "List", "Map", "Set", "Optional",
        ],
        "sql" => &[
            "int", "integer", "bigint", "smallint", "varchar", "text",
            "boolean", "date", "timestamp", "numeric", "decimal", "real",
            "serial", "uuid",
        ],
        _ => &[],
    }
}

/// Named constants of the language (booleans, nulls, etc.).
fn known_constants_for(language: &str) -> &'static [&'static str] {
    match language {
        "rust" => &["true", "false"],
        "python" => &["True", "False", "None", "Ellipsis", "NotImplemented"],
        "javascript" | "typescript" => {
            &["true", "false", "null", "undefined", "NaN", "Infinity"]
        }
        "c" | "cpp" => &["true", "false", "NULL", "nullptr"],
        "go" => &["true", "false", "nil", "iota"],
        "java" => &["true", "false", "null"],
        "json" => &["true", "false", "null"],
        "toml" => &["true", "false"],
        "yaml" => &[
            "true", "false", "null", "yes", "no", "on", "off", "True",
            "False", "Null", "~",
        ],
        "sql" => &["true", "false", "null"],
        "css" => &[
            "none", "auto", "inherit", "initial", "unset", "transparent",
            "currentColor", "flex", "grid", "block", "inline", "absolute",
            "relative", "fixed", "sticky", "hidden", "visible", "center",
            "bold", "normal",
        ],
        _ => &[],
    }
}

/// Line-comment markers (to end of line).
fn line_comment_markers(language: &str) -> &'static [&'static str] {
    match language {
        "rust" | "javascript" | "typescript" | "c" | "cpp" | "go" | "java"
        | "json" => &["//"],
        "python" | "shell" | "toml" | "yaml" => &["#"],
        "sql" => &["--"],
        _ => &[],
    }
}

/// Block-comment delimiters, when the language has them.
fn block_comment_markers(language: &str) -> Option<(&'static str, &'static str)> {
    match language {
        "rust" | "javascript" | "typescript" | "c" | "cpp" | "go" | "java"
        | "css" | "sql" | "json" => Some(("/*", "*/")),
        "html" => Some(("<!--", "-->")),
        _ => None,
    }
}

/// Languages where single quotes delimit a string (not a character).
fn single_quote_is_string(language: &str) -> bool {
    matches!(
        language,
        "python" | "javascript" | "typescript" | "shell" | "sql" | "css"
            | "yaml" | "toml" | "html"
    )
}

/// Appends a span, merging it with the previous one if they share a kind
/// and are adjacent (avoids dozens of whitespace spans).
fn push_span(spans: &mut Vec<Span>, start: usize, end: usize, kind: TokenKind) {
    if end <= start {
        return;
    }
    if let Some(last) = spans.last_mut() {
        if last.kind == kind && last.end == start {
            last.end = end;
            return;
        }
    }
    spans.push(Span::new(start, end, kind));
}

/// `true` if `chars` starting at `pos` begins with `needle`.
fn starts_with_at(chars: &[char], pos: usize, needle: &str) -> bool {
    let mut i = pos;
    for c in needle.chars() {
        if chars.get(i) != Some(&c) {
            return false;
        }
        i += 1;
    }
    true
}

/// Searches for `needle` starting at `pos`; returns its starting position.
fn find_from(chars: &[char], pos: usize, needle: &str) -> Option<usize> {
    let width = needle.chars().count();
    if width == 0 || pos + width > chars.len() {
        return None;
    }
    (pos..=chars.len() - width).find(|&i| starts_with_at(chars, i, needle))
}

/// First index >= `pos` that is not a space or tab.
fn skip_spaces(chars: &[char], mut pos: usize) -> usize {
    while pos < chars.len() && (chars[pos] == ' ' || chars[pos] == '\t') {
        pos += 1;
    }
    pos
}

/// End of a plain string that opens at `start` with the quote `quote`.
///
/// Honors backslash escapes (except when `escapes` is false, as in
/// shell single-quoted strings). An unterminated string runs
/// to the end of the line, which is the useful behavior in an editor.
fn scan_quoted(chars: &[char], start: usize, quote: char, escapes: bool) -> usize {
    let mut i = start + 1;
    while i < chars.len() {
        match chars[i] {
            '\\' if escapes => i += 2,
            c if c == quote => return i + 1,
            _ => i += 1,
        }
    }
    chars.len()
}

/// End of a number starting at `start`: decimal, hexadecimal (`0x`),
/// binary (`0b`), octal (`0o`), floating point, exponent, and type
/// suffixes (`42u32`, `3.14f`, `1_000_000`, `10px` in CSS).
fn scan_number(chars: &[char], start: usize) -> usize {
    let mut i = start;
    if chars[i] == '.' {
        i += 1;
    }
    // Prefixed bases.
    if chars.get(i) == Some(&'0') {
        if let Some(&p) = chars.get(i + 1) {
            let valid_digit: fn(char) -> bool = match p {
                'x' | 'X' => |c: char| c.is_ascii_hexdigit(),
                'b' | 'B' => |c: char| c == '0' || c == '1',
                'o' | 'O' => |c: char| ('0'..='7').contains(&c),
                _ => |_| false,
            };
            if matches!(p, 'x' | 'X' | 'b' | 'B' | 'o' | 'O') {
                i += 2;
                while i < chars.len() && (valid_digit(chars[i]) || chars[i] == '_') {
                    i += 1;
                }
                // Type suffix, e.g. 0xffu8.
                while i < chars.len() && (chars[i].is_alphanumeric() || chars[i] == '_') {
                    i += 1;
                }
                return i;
            }
        }
    }
    let mut seen_dot = chars[start] == '.';
    while i < chars.len() {
        let c = chars[i];
        if c.is_ascii_digit() || c == '_' {
            i += 1;
        } else if c == '.' && !seen_dot && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit())
        {
            seen_dot = true;
            i += 1;
        } else if (c == 'e' || c == 'E')
            && chars
                .get(i + 1)
                .is_some_and(|d| d.is_ascii_digit() || *d == '+' || *d == '-')
        {
            i += 1;
            if matches!(chars.get(i), Some('+') | Some('-')) {
                i += 1;
            }
            while i < chars.len() && (chars[i].is_ascii_digit() || chars[i] == '_') {
                i += 1;
            }
        } else {
            break;
        }
    }
    // Suffix: unit or type attached to the number (10px, 2rem, 42u32, 50%).
    if i < chars.len() && chars[i] == '%' {
        i += 1;
    } else {
        while i < chars.len() && (chars[i].is_alphabetic() || chars[i] == '_') {
            i += 1;
        }
    }
    i
}

/// End of an identifier starting at `start`.
fn scan_identifier(chars: &[char], start: usize) -> usize {
    let mut i = start;
    while i < chars.len()
        && (chars[i].is_alphanumeric() || chars[i] == '_' || chars[i] == '$')
    {
        i += 1;
    }
    i
}

/// ALL-CAPS name (constant): at least two letters, none lowercase.
fn is_constant_name(word: &str) -> bool {
    let letters: Vec<char> = word.chars().filter(|c| c.is_alphabetic()).collect();
    letters.len() >= 2 && letters.iter().all(|c| c.is_uppercase())
}

/// PascalCase name: starts uppercase and has some lowercase letter.
fn is_pascal_case(word: &str) -> bool {
    let mut chars = word.chars();
    match chars.next() {
        Some(c) if c.is_uppercase() => word.chars().any(|c| c.is_lowercase()),
        _ => false,
    }
}

/// Multi-character operators, longest first.
const OPERATORS: &[&str] = &[
    "<<=", ">>=", "...", "..=", "===", "!==", "->*", "=>", "->", "==", "!=",
    "<=", ">=", "&&", "||", "++", "--", "+=", "-=", "*=", "/=", "%=", "&=",
    "|=", "^=", "<<", ">>", "::", "..", "?.", "??", "**", "//=", ":=", "<-",
    "##",
];

/// Highlights one line in the given language.
///
/// `in_block_comment` carries block-comment state between lines:
/// pass `&mut false` for the first line and reuse the same variable for
/// the following ones. It is ignored for languages without block comments.
pub fn highlight_line(
    line: &str,
    language: &str,
    in_block_comment: &mut bool,
) -> Vec<Span> {
    let language = normalize_language(language);
    let chars: Vec<char> = line.chars().collect();
    if chars.is_empty() {
        return Vec::new();
    }
    match language {
        "markdown" => return highlight_markdown(&chars),
        "html" => return highlight_html(&chars, in_block_comment),
        "text" => {
            return vec![Span::new(0, chars.len(), TokenKind::Plain)];
        }
        _ => {}
    }
    highlight_generic(&chars, language, in_block_comment)
}

/// Main tokenizer, used by most languages.
fn highlight_generic(
    chars: &[char],
    language: &str,
    in_block_comment: &mut bool,
) -> Vec<Span> {
    let mut spans: Vec<Span> = Vec::new();
    let n = chars.len();
    let mut i = 0usize;
    // Last significant character, for heuristics (regex, shell command).
    let mut prev_significant: Option<char> = None;
    let mut at_line_start = true;

    // Continuation of a block comment from the previous line.
    if *in_block_comment {
        if let Some((_, end)) = block_comment_markers(language) {
            match find_from(chars, 0, end) {
                Some(pos) => {
                    let after = pos + end.chars().count();
                    push_span(&mut spans, 0, after, TokenKind::Comment);
                    *in_block_comment = false;
                    i = after;
                }
                None => {
                    push_span(&mut spans, 0, n, TokenKind::Comment);
                    return spans;
                }
            }
        } else {
            *in_block_comment = false;
        }
    }

    // TOML section: a whole [package] or [[bin]] line as a heading.
    if language == "toml" {
        let start = skip_spaces(chars, 0);
        if chars.get(start) == Some(&'[') {
            push_span(&mut spans, 0, n, TokenKind::Heading);
            return spans;
        }
    }

    while i < n {
        let c = chars[i];
        let start = i;

        if c == ' ' || c == '\t' {
            i = skip_spaces(chars, i);
            push_span(&mut spans, start, i, TokenKind::Plain);
            continue;
        }

        // Block comment.
        if let Some((open, close)) = block_comment_markers(language) {
            if starts_with_at(chars, i, open) {
                match find_from(chars, i + open.chars().count(), close) {
                    Some(pos) => {
                        i = pos + close.chars().count();
                    }
                    None => {
                        i = n;
                        *in_block_comment = true;
                    }
                }
                push_span(&mut spans, start, i, TokenKind::Comment);
                prev_significant = Some('/');
                at_line_start = false;
                continue;
            }
        }

        // C/C++ preprocessor and Rust attributes at the start of a line.
        if c == '#'
            && matches!(language, "c" | "cpp")
            && at_line_start
        {
            push_span(&mut spans, start, n, TokenKind::Preprocessor);
            break;
        }
        if c == '#' && language == "rust" && matches!(chars.get(i + 1), Some('[') | Some('!')) {
            // Attribute #[derive(...)] / #![allow(...)] up to the matching ']'.
            let mut depth = 0i32;
            let mut j = i;
            while j < n {
                match chars[j] {
                    '[' => depth += 1,
                    ']' => {
                        depth -= 1;
                        if depth == 0 {
                            j += 1;
                            break;
                        }
                    }
                    _ => {}
                }
                j += 1;
            }
            i = j;
            push_span(&mut spans, start, i, TokenKind::Preprocessor);
            prev_significant = Some(']');
            at_line_start = false;
            continue;
        }

        // Line comment (in shell, '#' only comments at the start of a word).
        let is_comment = line_comment_markers(language)
            .iter()
            .any(|m| starts_with_at(chars, i, m));
        if is_comment {
            // In SQL, '--' glued to a number is minus-minus, not a comment,
            // but in practice '-- ' with a space is the common usage; we accept
            // both only when no digit follows immediately.
            let sql_minus = language == "sql"
                && chars.get(i + 2).is_some_and(|d| d.is_ascii_digit());
            if !sql_minus {
                push_span(&mut spans, start, n, TokenKind::Comment);
                break;
            }
        }

        // Python decorators and CSS rules (@media, @import).
        if c == '@'
            && chars
                .get(i + 1)
                .is_some_and(|d| d.is_alphabetic() || *d == '_' || *d == '-')
        {
            i = scan_identifier(chars, i + 1);
            // CSS allows a hyphen in the rule name: @font-face.
            while language == "css"
                && chars.get(i) == Some(&'-')
                && chars.get(i + 1).is_some_and(|d| d.is_alphabetic())
            {
                i = scan_identifier(chars, i + 1);
            }
            let kind = if language == "css" {
                TokenKind::Preprocessor
            } else {
                TokenKind::Function
            };
            push_span(&mut spans, start, i, kind);
            prev_significant = Some('@');
            at_line_start = false;
            continue;
        }

        // Shell variables: $name, ${name}, $1, $@.
        if c == '$' && language == "shell" {
            if chars.get(i + 1) == Some(&'{') {
                let end = find_from(chars, i + 2, "}").map(|p| p + 1).unwrap_or(n);
                i = end;
            } else if chars
                .get(i + 1)
                .is_some_and(|d| d.is_alphanumeric() || *d == '_' || "@*#?$!-".contains(*d))
            {
                i = scan_identifier(chars, i + 1).max(i + 2);
            } else {
                i += 1;
            }
            push_span(&mut spans, start, i, TokenKind::Constant);
            prev_significant = Some('$');
            at_line_start = false;
            continue;
        }

        // Plain and template strings.
        if c == '"' || c == '`' || (c == '\'' && single_quote_is_string(language)) {
            // Python triple-quoted on one line: """...""" or '''...'''.
            if language == "python"
                && starts_with_at(chars, i, &c.to_string().repeat(3))
            {
                let closing = c.to_string().repeat(3);
                let end = find_from(chars, i + 3, &closing)
                    .map(|p| p + 3)
                    .unwrap_or(n);
                i = end;
            } else {
                let escapes = !(language == "shell" && c == '\'')
                    && !(language == "go" && c == '`');
                i = scan_quoted(chars, i, c, escapes);
            }
            // JSON key: a string followed by ':' is a field name.
            let after = skip_spaces(chars, i);
            let kind = if language == "json" && chars.get(after) == Some(&':') {
                TokenKind::Type
            } else {
                TokenKind::StringLit
            };
            push_span(&mut spans, start, i, kind);
            prev_significant = Some(c);
            at_line_start = false;
            continue;
        }

        // Character literal (Rust/C/Java/Go) or Rust lifetime ('a).
        if c == '\'' {
            let is_char = match (chars.get(i + 1), chars.get(i + 2), chars.get(i + 3)) {
                (Some('\\'), _, _) => find_from(chars, i + 2, "'").is_some(),
                (Some(_), Some('\''), _) => true,
                _ => false,
            };
            if is_char {
                i = scan_quoted(chars, i, '\'', true);
                push_span(&mut spans, start, i, TokenKind::StringLit);
            } else {
                // Lifetime: 'a, 'static — treated as a type.
                i = scan_identifier(chars, i + 1).max(i + 1);
                push_span(&mut spans, start, i, TokenKind::Type);
            }
            prev_significant = Some('\'');
            at_line_start = false;
            continue;
        }

        // Numbers (including .5).
        if c.is_ascii_digit()
            || (c == '.' && chars.get(i + 1).is_some_and(|d| d.is_ascii_digit()))
        {
            i = scan_number(chars, i);
            push_span(&mut spans, start, i, TokenKind::Number);
            prev_significant = Some('0');
            at_line_start = false;
            continue;
        }

        // Hex color / id selector in CSS, class with a dot.
        if language == "css" && (c == '#' || c == '.')
            && chars
                .get(i + 1)
                .is_some_and(|d| d.is_alphanumeric() || *d == '-' || *d == '_')
        {
            let mut j = i + 1;
            while j < n && (chars[j].is_alphanumeric() || chars[j] == '-' || chars[j] == '_') {
                j += 1;
            }
            let name: String = chars[i + 1..j].iter().collect();
            let is_color = c == '#'
                && matches!(name.len(), 3 | 4 | 6 | 8)
                && name.chars().all(|d| d.is_ascii_hexdigit())
                && !at_line_start;
            i = j;
            push_span(
                &mut spans,
                start,
                i,
                if is_color {
                    TokenKind::Number
                } else {
                    TokenKind::Function
                },
            );
            prev_significant = Some(c);
            at_line_start = false;
            continue;
        }

        // JavaScript regex literal: /pattern/flags after = ( , : etc.
        if c == '/'
            && matches!(language, "javascript" | "typescript")
            && matches!(
                prev_significant,
                None | Some('=') | Some('(') | Some(',') | Some(':') | Some('[')
                    | Some('!') | Some('&') | Some('|') | Some('?') | Some('{')
                    | Some(';')
            )
        {
            let mut j = i + 1;
            let mut in_class = false;
            let mut closed = false;
            while j < n {
                match chars[j] {
                    '\\' => j += 1,
                    '[' => in_class = true,
                    ']' => in_class = false,
                    '/' if !in_class => {
                        closed = true;
                        break;
                    }
                    _ => {}
                }
                j += 1;
            }
            if closed && j > i + 1 {
                j += 1;
                while j < n && chars[j].is_alphabetic() {
                    j += 1;
                }
                i = j;
                push_span(&mut spans, start, i, TokenKind::StringLit);
                prev_significant = Some('/');
                at_line_start = false;
                continue;
            }
        }

        // Identifiers: keyword, type, function, constant...
        if c.is_alphabetic() || c == '_' || c == '$' {
            i = scan_identifier(chars, i);
            // Hyphens inside CSS names (background-color, sans-serif).
            if language == "css" {
                while chars.get(i) == Some(&'-')
                    && chars.get(i + 1).is_some_and(|d| d.is_alphabetic())
                {
                    i = scan_identifier(chars, i + 1);
                }
            }
            let word: String = chars[start..i].iter().collect();

            // String prefixes: f"...", r#"..."#, b'...', rb"..." etc.
            if let Some(end) = scan_string_prefix(chars, start, i, &word, language) {
                i = end;
                push_span(&mut spans, start, i, TokenKind::StringLit);
                prev_significant = Some('"');
                at_line_start = false;
                continue;
            }

            let after = skip_spaces(chars, i);
            let next = chars.get(after).copied();
            let kind = classify_word(
                &word,
                language,
                next,
                prev_significant,
                at_line_start,
            );
            push_span(&mut spans, start, i, kind);
            prev_significant = Some('a');
            at_line_start = false;
            continue;
        }

        // Multi-character operators.
        let mut found_operator = false;
        for op in OPERATORS {
            if starts_with_at(chars, i, op) {
                // '..' followed by a digit was already handled as a number above.
                i += op.chars().count();
                push_span(&mut spans, start, i, TokenKind::Operator);
                prev_significant = Some(op.chars().last().unwrap());
                found_operator = true;
                break;
            }
        }
        if found_operator {
            at_line_start = false;
            continue;
        }

        // A single character: operator, punctuation, or plain text.
        i += 1;
        let kind = match c {
            '+' | '-' | '*' | '/' | '%' | '=' | '<' | '>' | '!' | '&' | '|'
            | '^' | '~' => TokenKind::Operator,
            '(' | ')' | '[' | ']' | '{' | '}' | ';' | ',' | '.' | ':' | '?'
            => TokenKind::Punctuation,
            _ => TokenKind::Plain,
        };
        push_span(&mut spans, start, i, kind);
        if !matches!(c, ' ' | '\t') {
            prev_significant = Some(c);
            at_line_start = false;
        }
    }
    spans
}

/// If the word is a string prefix glued to a quote, returns the end of
/// the whole string. Covers Python f-strings, Rust raw strings
/// (`r"..."`, `r#"..."#`), and byte strings (`b"..."`).
fn scan_string_prefix(
    chars: &[char],
    start: usize,
    word_end: usize,
    word: &str,
    language: &str,
) -> Option<usize> {
    let lower = word.to_lowercase();
    let next = chars.get(word_end).copied()?;
    match language {
        "rust" => {
            if lower == "r" && next == '#' {
                // r#"..."# with any number of hashes.
                let mut hashes = 0;
                while chars.get(word_end + hashes) == Some(&'#') {
                    hashes += 1;
                }
                if chars.get(word_end + hashes) != Some(&'"') {
                    return None;
                }
                let closing = format!("\"{}", "#".repeat(hashes));
                let search_start = word_end + hashes + 1;
                return Some(
                    find_from(chars, search_start, &closing)
                        .map(|p| p + closing.chars().count())
                        .unwrap_or(chars.len()),
                );
            }
            if (lower == "r" || lower == "b") && next == '"' {
                // A raw string without hashes has no escapes; b"..." does.
                return Some(scan_quoted(chars, word_end, '"', lower == "b"));
            }
            if lower == "b" && next == '\'' {
                return Some(scan_quoted(chars, word_end, '\'', true));
            }
            let _ = start;
            None
        }
        "python" => {
            let prefixes = ["f", "r", "b", "u", "fr", "rf", "br", "rb"];
            if prefixes.contains(&lower.as_str())
                && matches!(next, '"' | '\'')
            {
                if starts_with_at(chars, word_end, &next.to_string().repeat(3)) {
                    let closing = next.to_string().repeat(3);
                    return Some(
                        find_from(chars, word_end + 3, &closing)
                            .map(|p| p + 3)
                            .unwrap_or(chars.len()),
                    );
                }
                let escapes = !lower.contains('r');
                return Some(scan_quoted(chars, word_end, next, escapes));
            }
            None
        }
        _ => None,
    }
}

/// Decides the category of an identifier from its context.
fn classify_word(
    word: &str,
    language: &str,
    next: Option<char>,
    prev_significant: Option<char>,
    at_line_start: bool,
) -> TokenKind {
    let comparison = if language == "sql" {
        word.to_lowercase()
    } else {
        word.to_string()
    };
    if keywords_for(language).contains(&comparison.as_str()) {
        // In CSS, pseudo-classes and keyword values are visual constants,
        // but @media etc. were already handled as preprocessor.
        return TokenKind::Keyword;
    }
    if known_constants_for(language).contains(&comparison.as_str())
        || known_constants_for(language).contains(&word)
    {
        return TokenKind::Constant;
    }
    // TOML/YAML key: a name before '=' or ':' at the start of a line
    // (or right after "- " in a YAML list).
    if language == "toml" && at_line_start && next == Some('=') {
        return TokenKind::Type;
    }
    if language == "yaml"
        && (at_line_start || prev_significant == Some('-'))
        && next == Some(':')
    {
        return TokenKind::Type;
    }
    // CSS property: a name before ':' inside a block.
    if language == "css" && next == Some(':') && !at_line_start {
        return TokenKind::Type;
    }
    if known_types_for(language).contains(&word) {
        return TokenKind::Type;
    }
    if is_constant_name(word) {
        return TokenKind::Constant;
    }
    if next == Some('(') {
        // A PascalCase constructor type stays a type; the rest is a function.
        if is_pascal_case(word) && matches!(language, "rust" | "java" | "go" | "cpp") {
            return TokenKind::Type;
        }
        return TokenKind::Function;
    }
    // Rust macro: name! followed by ( [ or {.
    if language == "rust" && next == Some('!') {
        return TokenKind::Function;
    }
    if is_pascal_case(word) {
        return TokenKind::Type;
    }
    // Command at the start of a shell line (or after | ; &).
    if language == "shell"
        && (at_line_start || matches!(prev_significant, Some('|') | Some(';') | Some('&')))
    {
        return TokenKind::Function;
    }
    TokenKind::Plain
}

/// Markdown highlighting: headings, code, links, bold, and lists.
fn highlight_markdown(chars: &[char]) -> Vec<Span> {
    let mut spans = Vec::new();
    let n = chars.len();
    let start = skip_spaces(chars, 0);

    // Heading: # through ###### followed by a space.
    let mut hashes = 0;
    while chars.get(start + hashes) == Some(&'#') {
        hashes += 1;
    }
    if (1..=6).contains(&hashes)
        && matches!(chars.get(start + hashes), Some(' ') | Some('\t') | None)
    {
        push_span(&mut spans, 0, n, TokenKind::Heading);
        return spans;
    }

    // Horizontal rule: ---, ***, ___.
    let text: String = chars[start..].iter().collect();
    let trimmed = text.trim();
    if trimmed.len() >= 3
        && trimmed
            .chars()
            .all(|c| c == '-' || c == '*' || c == '_' || c == ' ')
        && trimmed.chars().filter(|c| !c.is_whitespace()).count() >= 3
    {
        push_span(&mut spans, 0, n, TokenKind::Punctuation);
        return spans;
    }

    // Quote and list markers get their own color; the rest is inline.
    let mut i = 0usize;
    if chars.get(start) == Some(&'>') {
        push_span(&mut spans, 0, start + 1, TokenKind::Comment);
        i = start + 1;
    } else if matches!(chars.get(start), Some('-') | Some('*') | Some('+'))
        && chars.get(start + 1) == Some(&' ')
    {
        push_span(&mut spans, 0, start + 1, TokenKind::Operator);
        i = start + 1;
    } else {
        // Numbered list: "1. item".
        let mut j = start;
        while chars.get(j).is_some_and(|c| c.is_ascii_digit()) {
            j += 1;
        }
        if j > start && chars.get(j) == Some(&'.') && chars.get(j + 1) == Some(&' ') {
            push_span(&mut spans, 0, j + 1, TokenKind::Number);
            i = j + 1;
        }
    }

    while i < n {
        let start = i;
        // Inline code between backticks (one or two).
        if chars[i] == '`' {
            let double = chars.get(i + 1) == Some(&'`');
            let closing = if double { "``" } else { "`" };
            let search_start = i + closing.len();
            match find_from(chars, search_start, closing) {
                Some(pos) => {
                    i = pos + closing.len();
                    push_span(&mut spans, start, i, TokenKind::Code);
                }
                None => {
                    i = n;
                    push_span(&mut spans, start, i, TokenKind::Code);
                }
            }
            continue;
        }
        // Link or image: [text](url).
        if chars[i] == '[' || (chars[i] == '!' && chars.get(i + 1) == Some(&'[')) {
            if let Some(end) = scan_markdown_link(chars, i, &mut spans) {
                i = end;
                continue;
            }
        }
        // Bold **text** / __text__ and strikethrough ~~text~~.
        for (marker, kind) in [
            ("**", TokenKind::Keyword),
            ("__", TokenKind::Keyword),
            ("~~", TokenKind::Comment),
        ] {
            if starts_with_at(chars, i, marker) {
                if let Some(pos) = find_from(chars, i + 2, marker) {
                    if pos > i + 2 {
                        i = pos + 2;
                        push_span(&mut spans, start, i, kind);
                    }
                }
                break;
            }
        }
        if i != start {
            continue;
        }
        // Italic *text* or _text_ (no spaces glued to the markers).
        if (chars[i] == '*' || chars[i] == '_')
            && chars.get(i + 1).is_some_and(|c| !c.is_whitespace())
        {
            let marker = chars[i].to_string();
            if let Some(pos) = find_from(chars, i + 1, &marker) {
                if pos > i + 1 && !chars[pos - 1].is_whitespace() {
                    i = pos + 1;
                    push_span(&mut spans, start, i, TokenKind::Type);
                    continue;
                }
            }
        }
        // Bare address between < >.
        if chars[i] == '<'
            && (starts_with_at(chars, i + 1, "http://")
                || starts_with_at(chars, i + 1, "https://"))
        {
            if let Some(pos) = find_from(chars, i + 1, ">") {
                push_span(&mut spans, start, start + 1, TokenKind::Punctuation);
                push_span(&mut spans, start + 1, pos, TokenKind::Link);
                push_span(&mut spans, pos, pos + 1, TokenKind::Punctuation);
                i = pos + 1;
                continue;
            }
        }
        // Plain text up to the next possible marker.
        i += 1;
        while i < n && !matches!(chars[i], '`' | '[' | '*' | '_' | '~' | '<' | '!') {
            i += 1;
        }
        push_span(&mut spans, start, i, TokenKind::Plain);
    }
    spans
}

/// Tries to read `[text](url)` starting at `start`, emitting the spans.
/// Returns the position after the link, or `None` if it is not a link.
fn scan_markdown_link(
    chars: &[char],
    start: usize,
    spans: &mut Vec<Span>,
) -> Option<usize> {
    let mut i = start;
    if chars[i] == '!' {
        i += 1;
    }
    // chars[i] == '['
    let close_bracket = find_from(chars, i + 1, "]")?;
    if chars.get(close_bracket + 1) != Some(&'(') {
        return None;
    }
    let close_paren = find_from(chars, close_bracket + 2, ")")?;
    push_span(spans, start, i + 1, TokenKind::Punctuation);
    push_span(spans, i + 1, close_bracket, TokenKind::Link);
    push_span(
        spans,
        close_bracket,
        close_bracket + 2,
        TokenKind::Punctuation,
    );
    push_span(
        spans,
        close_bracket + 2,
        close_paren,
        TokenKind::StringLit,
    );
    push_span(
        spans,
        close_paren,
        close_paren + 1,
        TokenKind::Punctuation,
    );
    Some(close_paren + 1)
}

/// HTML/XML highlighting: tags, attributes, values, and comments.
fn highlight_html(chars: &[char], in_block_comment: &mut bool) -> Vec<Span> {
    let mut spans = Vec::new();
    let n = chars.len();
    let mut i = 0usize;

    if *in_block_comment {
        match find_from(chars, 0, "-->") {
            Some(pos) => {
                push_span(&mut spans, 0, pos + 3, TokenKind::Comment);
                *in_block_comment = false;
                i = pos + 3;
            }
            None => {
                push_span(&mut spans, 0, n, TokenKind::Comment);
                return spans;
            }
        }
    }

    while i < n {
        let start = i;
        if starts_with_at(chars, i, "<!--") {
            match find_from(chars, i + 4, "-->") {
                Some(pos) => i = pos + 3,
                None => {
                    i = n;
                    *in_block_comment = true;
                }
            }
            push_span(&mut spans, start, i, TokenKind::Comment);
            continue;
        }
        if chars[i] == '<'
            && chars
                .get(i + 1)
                .is_some_and(|c| c.is_alphabetic() || *c == '/' || *c == '!' || *c == '?')
        {
            i = scan_html_tag(chars, i, &mut spans);
            continue;
        }
        // Entity: &amp; &#233; &copy;
        if chars[i] == '&' {
            let mut j = i + 1;
            while j < n && (chars[j].is_alphanumeric() || chars[j] == '#') && j - i <= 10 {
                j += 1;
            }
            if j > i + 1 && chars.get(j) == Some(&';') {
                i = j + 1;
                push_span(&mut spans, start, i, TokenKind::Constant);
                continue;
            }
        }
        i += 1;
        while i < n && chars[i] != '<' && chars[i] != '&' {
            i += 1;
        }
        push_span(&mut spans, start, i, TokenKind::Plain);
    }
    spans
}

/// Reads a tag `<name attribute="value" ...>`, emitting its spans.
fn scan_html_tag(chars: &[char], start: usize, spans: &mut Vec<Span>) -> usize {
    let n = chars.len();
    let mut i = start + 1;
    // Whole <!DOCTYPE ...> declaration or <?xml ...?> instruction.
    if matches!(chars.get(i), Some('!') | Some('?')) {
        let end = find_from(chars, i, ">").map(|p| p + 1).unwrap_or(n);
        push_span(spans, start, end, TokenKind::Preprocessor);
        return end;
    }
    if chars.get(i) == Some(&'/') {
        i += 1;
    }
    push_span(spans, start, i, TokenKind::Punctuation);
    // Tag name (allows hyphens and colons: <my-component>, <x:tag>).
    let name_start = i;
    while i < n && (chars[i].is_alphanumeric() || matches!(chars[i], '-' | ':' | '_')) {
        i += 1;
    }
    push_span(spans, name_start, i, TokenKind::Keyword);

    while i < n {
        let segment = i;
        if chars[i] == ' ' || chars[i] == '\t' {
            i = skip_spaces(chars, i);
            push_span(spans, segment, i, TokenKind::Plain);
            continue;
        }
        if chars[i] == '>' {
            push_span(spans, i, i + 1, TokenKind::Punctuation);
            return i + 1;
        }
        if chars[i] == '/' && chars.get(i + 1) == Some(&'>') {
            push_span(spans, i, i + 2, TokenKind::Punctuation);
            return i + 2;
        }
        if chars[i] == '"' || chars[i] == '\'' {
            let end = scan_quoted(chars, i, chars[i], false);
            push_span(spans, i, end, TokenKind::StringLit);
            i = end;
            continue;
        }
        if chars[i] == '=' {
            push_span(spans, i, i + 1, TokenKind::Operator);
            i += 1;
            continue;
        }
        // Attribute name or unquoted value.
        let value_start = i;
        while i < n
            && !matches!(chars[i], ' ' | '\t' | '=' | '>' | '"' | '\'')
            && !(chars[i] == '/' && chars.get(i + 1) == Some(&'>'))
        {
            i += 1;
        }
        if i == value_start {
            i += 1;
            push_span(spans, value_start, i, TokenKind::Plain);
        } else {
            // If '=' follows, it is an attribute name; otherwise a bare value.
            let after = skip_spaces(chars, i);
            let kind = if chars.get(after) == Some(&'=') {
                TokenKind::Type
            } else {
                TokenKind::StringLit
            };
            push_span(spans, value_start, i, kind);
        }
    }
    i
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Spans as (text, kind) without spaces, to keep tests readable.
    fn tokens(line: &str, language: &str) -> Vec<(String, TokenKind)> {
        let mut state = false;
        highlight_line(line, language, &mut state)
            .iter()
            .map(|s| (span_text(line, s), s.kind))
            .filter(|(text, _)| !text.is_empty())
            .collect()
    }

    fn has(line: &str, language: &str, text: &str, kind: TokenKind) -> bool {
        tokens(line, language)
            .iter()
            .any(|(t, k)| t == text && *k == kind)
    }

    #[test]
    fn language_for_path_test() {
        assert_eq!(language_for_path("src/main.rs"), "rust");
        assert_eq!(language_for_path("app.py"), "python");
        assert_eq!(language_for_path("a/b/c.TSX"), "typescript");
        assert_eq!(language_for_path("Makefile"), "shell");
        assert_eq!(language_for_path("Dockerfile"), "shell");
        assert_eq!(language_for_path("Cargo.toml"), "toml");
        assert_eq!(language_for_path("no-extension"), "text");
        assert_eq!(language_for_path(".gitignore"), "text");
        assert_eq!(language_for_path("photo.png"), "text");
        assert_eq!(language_for_shebang("#!/usr/bin/env python3"), "python");
        assert_eq!(language_for_shebang("#!/bin/bash"), "shell");
        assert_eq!(normalize_language("C++"), "cpp");
        assert_eq!(normalize_language("unknown"), "text");
    }

    #[test]
    fn rust_basics() {
        let line = "let mut total: u32 = sum(42); // comment";
        assert!(has(line, "rust", "let", TokenKind::Keyword));
        assert!(has(line, "rust", "mut", TokenKind::Keyword));
        assert!(has(line, "rust", "u32", TokenKind::Type));
        assert!(has(line, "rust", "sum", TokenKind::Function));
        assert!(has(line, "rust", "42", TokenKind::Number));
        assert!(has(line, "rust", "// comment", TokenKind::Comment));
    }

    #[test]
    fn rust_strings_chars_and_lifetimes() {
        let line = r#"let s = "a\"b"; let c = 'x'; fn f<'a>(v: &'a str) {}"#;
        assert!(has(line, "rust", r#""a\"b""#, TokenKind::StringLit));
        assert!(has(line, "rust", "'x'", TokenKind::StringLit));
        assert!(has(line, "rust", "'a", TokenKind::Type));
        assert!(has(line, "rust", "str", TokenKind::Type));
        let raw = r##"let r = r#"no "escape" here"#;"##;
        assert!(has(raw, "rust", r##"r#"no "escape" here"#"##, TokenKind::StringLit));
        assert!(has("#[derive(Debug)]", "rust", "#[derive(Debug)]", TokenKind::Preprocessor));
        assert!(has("println!(\"hi\");", "rust", "println", TokenKind::Function));
    }

    #[test]
    fn block_comment_across_lines() {
        let mut state = false;
        let l1 = highlight_line("let a = 1; /* open", "rust", &mut state);
        assert!(state);
        assert_eq!(l1.last().unwrap().kind, TokenKind::Comment);
        let l2 = highlight_line("middle of comment!", "rust", &mut state);
        assert!(state);
        assert_eq!(l2, vec![Span::new(0, 18, TokenKind::Comment)]);
        let l3 = highlight_line("close */ let b = 2;", "rust", &mut state);
        assert!(!state);
        assert_eq!(l3.first().unwrap().kind, TokenKind::Comment);
        assert!(l3.iter().any(|s| s.kind == TokenKind::Keyword));
    }

    #[test]
    fn assorted_numbers() {
        let line = "a = 0xFF; b = 0b1010; c = 1_000; d = 3.14; e = 1e-5; f = 42u32; g = .5;";
        for number in ["0xFF", "0b1010", "1_000", "3.14", "1e-5", "42u32", ".5"] {
            assert!(has(line, "rust", number, TokenKind::Number), "{number}");
        }
        // 1..10 must not become a single number.
        assert!(has("for i in 1..10 {}", "rust", "..", TokenKind::Operator));
    }

    #[test]
    fn python_basics() {
        let line = "def sum(a, b=10):  # comment";
        assert!(has(line, "python", "def", TokenKind::Keyword));
        assert!(has(line, "python", "sum", TokenKind::Function));
        assert!(has(line, "python", "# comment", TokenKind::Comment));
        assert!(has("x = f\"value {y}\"", "python", "f\"value {y}\"", TokenKind::StringLit));
        assert!(has("ok = True and name is not None", "python", "True", TokenKind::Constant));
        assert!(has("ok = True and name is not None", "python", "None", TokenKind::Constant));
        assert!(has("@cache", "python", "@cache", TokenKind::Function));
        assert!(has("class Person:", "python", "Person", TokenKind::Type));
    }

    #[test]
    fn javascript_and_typescript() {
        let line = "const name: string = `hi ${who}`;";
        assert!(has(line, "typescript", "const", TokenKind::Keyword));
        assert!(has(line, "typescript", "string", TokenKind::Type));
        assert!(has(line, "javascript", "const", TokenKind::Keyword));
        assert!(has("if (a === null) return;", "javascript", "null", TokenKind::Constant));
        assert!(has("if (a === null) return;", "javascript", "===", TokenKind::Operator));
        assert!(has("const re = /ab+c/gi;", "javascript", "/ab+c/gi", TokenKind::StringLit));
        // Division is not a regex.
        assert!(has("let q = a / b;", "javascript", "/", TokenKind::Operator));
    }

    #[test]
    fn c_and_cpp() {
        assert!(has("#include <stdio.h>", "c", "#include <stdio.h>", TokenKind::Preprocessor));
        let line = "int main(void) { return NULL; }";
        assert!(has(line, "c", "int", TokenKind::Type));
        assert!(has(line, "c", "main", TokenKind::Function));
        assert!(has(line, "c", "return", TokenKind::Keyword));
        assert!(has(line, "c", "NULL", TokenKind::Constant));
        assert!(has("std::vector<int> v;", "cpp", "::", TokenKind::Operator));
        assert!(has("auto p = nullptr;", "cpp", "nullptr", TokenKind::Constant));
    }

    #[test]
    fn go_and_java() {
        assert!(has("func main() { x := nil }", "go", "func", TokenKind::Keyword));
        assert!(has("func main() { x := nil }", "go", "main", TokenKind::Function));
        assert!(has("func main() { x := nil }", "go", "nil", TokenKind::Constant));
        assert!(has("var name string", "go", "string", TokenKind::Type));
        let java = "public class App { String name; }";
        assert!(has(java, "java", "public", TokenKind::Keyword));
        assert!(has(java, "java", "App", TokenKind::Type));
        assert!(has(java, "java", "String", TokenKind::Type));
    }

    #[test]
    fn shell_basics() {
        let line = "echo \"hi $NAME\" # greeting";
        assert!(has(line, "shell", "echo", TokenKind::Function));
        assert!(has(line, "shell", "# greeting", TokenKind::Comment));
        assert!(has("total=$((a + b))", "shell", "total", TokenKind::Function));
        assert!(has("echo ${HOME}/bin", "shell", "${HOME}", TokenKind::Constant));
        assert!(has("if [ -f file ]; then", "shell", "if", TokenKind::Keyword));
        assert!(has("ls -la | grep txt", "shell", "grep", TokenKind::Function));
    }

    #[test]
    fn html_basics() {
        let line = "<a href=\"https://example.com\" class=link>text</a>";
        assert!(has(line, "html", "a", TokenKind::Keyword));
        assert!(has(line, "html", "href", TokenKind::Type));
        assert!(has(line, "html", "\"https://example.com\"", TokenKind::StringLit));
        assert!(has(line, "html", "text", TokenKind::Plain));
        assert!(has("<!-- note -->", "html", "<!-- note -->", TokenKind::Comment));
        assert!(has("<p>caf&eacute;</p>", "html", "&eacute;", TokenKind::Constant));
        let mut state = false;
        highlight_line("<!-- open", "html", &mut state);
        assert!(state);
        let spans = highlight_line("close --> <b>x</b>", "html", &mut state);
        assert!(!state);
        assert_eq!(spans.first().unwrap().kind, TokenKind::Comment);
    }

    #[test]
    fn css_basics() {
        let line = ".button { background-color: #ff8800; width: 10px; }";
        assert!(has(line, "css", ".button", TokenKind::Function));
        assert!(has(line, "css", "background-color", TokenKind::Type));
        assert!(has(line, "css", "#ff8800", TokenKind::Number));
        assert!(has(line, "css", "10px", TokenKind::Number));
        assert!(has("@media (max-width: 600px) {", "css", "@media", TokenKind::Preprocessor));
    }

    #[test]
    fn json_toml_yaml() {
        let json = "{\"name\": \"quill\", \"version\": 2, \"active\": true}";
        assert!(has(json, "json", "\"name\"", TokenKind::Type));
        assert!(has(json, "json", "\"quill\"", TokenKind::StringLit));
        assert!(has(json, "json", "true", TokenKind::Constant));
        assert!(has("[package]", "toml", "[package]", TokenKind::Heading));
        assert!(has("name = \"quill\"", "toml", "name", TokenKind::Type));
        assert!(has("name = \"quill\"", "toml", "\"quill\"", TokenKind::StringLit));
        assert!(has("active = true # yes", "toml", "# yes", TokenKind::Comment));
        assert!(has("name: quill", "yaml", "name", TokenKind::Type));
        assert!(has("active: true", "yaml", "true", TokenKind::Constant));
        assert!(has("- item # note", "yaml", "# note", TokenKind::Comment));
    }

    #[test]
    fn markdown_basics() {
        assert!(has("# Title", "markdown", "# Title", TokenKind::Heading));
        assert!(has("see `code` here", "markdown", "`code`", TokenKind::Code));
        assert!(has("a **bold** word", "markdown", "**bold**", TokenKind::Keyword));
        assert!(has("a *italic* word", "markdown", "*italic*", TokenKind::Type));
        let link = "[site](https://example.com)";
        assert!(has(link, "markdown", "site", TokenKind::Link));
        assert!(has(link, "markdown", "https://example.com", TokenKind::StringLit));
        assert!(has("- list item", "markdown", "-", TokenKind::Operator));
    }

    #[test]
    fn sql_basics() {
        let line = "SELECT name FROM users WHERE age >= 18 -- adults";
        assert!(has(line, "sql", "SELECT", TokenKind::Keyword));
        assert!(has(line, "sql", "FROM", TokenKind::Keyword));
        assert!(has(line, "sql", "18", TokenKind::Number));
        assert!(has(line, "sql", "-- adults", TokenKind::Comment));
        assert!(has("select count(*) from t", "sql", "count", TokenKind::Keyword));
    }

    #[test]
    fn constants_and_types_by_shape() {
        assert!(has("let MAXIMUM = 10;", "rust", "MAXIMUM", TokenKind::Constant));
        assert!(has("let p: Person = make();", "rust", "Person", TokenKind::Type));
        assert!(has("let p: Person = make();", "rust", "make", TokenKind::Function));
    }

    #[test]
    fn text_and_empty_line() {
        let mut state = false;
        assert!(highlight_line("", "rust", &mut state).is_empty());
        assert_eq!(
            highlight_line("whatever here!", "text", &mut state),
            vec![Span::new(0, 14, TokenKind::Plain)]
        );
        // Columns are in characters, not bytes: '\u{00e9}' counts as one column.
        let spans = highlight_line("caf\u{00e9} = 1", "python", &mut state);
        let number = spans.iter().find(|s| s.kind == TokenKind::Number).unwrap();
        assert_eq!(number.start, 7);
    }

    #[test]
    fn spans_cover_line_without_overlap() {
        for (line, language) in [
            ("let x = \"a\" + 42; // end", "rust"),
            ("def f(a): return a * 2", "python"),
            ("<div class=\"x\">hi</div>", "html"),
            ("# Title with `code`", "markdown"),
            ("{\"a\": [1, 2, 3]}", "json"),
        ] {
            let mut state = false;
            let spans = highlight_line(line, language, &mut state);
            let mut expected = 0;
            for span in &spans {
                assert_eq!(span.start, expected, "{line} ({language})");
                assert!(span.end > span.start);
                expected = span.end;
            }
            assert_eq!(expected, line.chars().count(), "{line}");
        }
    }

    #[test]
    fn style_by_kind() {
        let theme = crate::theme::default_theme();
        assert_eq!(style_for(TokenKind::Keyword, &theme), theme.keyword);
        assert_eq!(style_for(TokenKind::StringLit, &theme), theme.string);
        assert!(style_for(TokenKind::Heading, &theme).bold);
        assert!(style_for(TokenKind::Link, &theme).underline);
        assert_eq!(
            style_for(TokenKind::Plain, &theme).fg,
            Some(theme.foreground)
        );
        assert_eq!(kind_at(&[Span::new(2, 5, TokenKind::Number)], 3), TokenKind::Number);
        assert_eq!(kind_at(&[Span::new(2, 5, TokenKind::Number)], 9), TokenKind::Plain);
    }
}
