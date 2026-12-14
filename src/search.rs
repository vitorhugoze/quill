//! Search and replace in lines of text, with a pattern engine
//! of its own (`regex_lite`) written from scratch using only std.
//!
//! All public positions are `(line, column)` where the column is
//! counted in `char`s (not bytes), which simplifies use in the editor
//! with Unicode text.

use std::cell::Cell;

/// Search options.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SearchOptions {
    pub case_sensitive: bool,
    pub whole_word: bool,
    pub regex_lite: bool,
}

impl Default for SearchOptions {
    fn default() -> Self {
        SearchOptions {
            case_sensitive: false,
            whole_word: false,
            regex_lite: false,
        }
    }
}

impl SearchOptions {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn case_sensitive(mut self, value: bool) -> Self {
        self.case_sensitive = value;
        self
    }

    pub fn whole_word(mut self, value: bool) -> Self {
        self.whole_word = value;
        self
    }

    pub fn regex_lite(mut self, value: bool) -> Self {
        self.regex_lite = value;
        self
    }
}

/// A match that was found. `end_col` is exclusive.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Match {
    pub line: usize,
    pub start_col: usize,
    pub end_col: usize,
}

impl Match {
    pub fn new(line: usize, start_col: usize, end_col: usize) -> Self {
        Match {
            line,
            start_col,
            end_col,
        }
    }

    pub fn len_chars(&self) -> usize {
        self.end_col.saturating_sub(self.start_col)
    }

    pub fn is_empty(&self) -> bool {
        self.start_col >= self.end_col
    }

    pub fn start(&self) -> (usize, usize) {
        (self.line, self.start_col)
    }

    pub fn end(&self) -> (usize, usize) {
        (self.line, self.end_col)
    }

    /// Extracts the corresponding text from `lines`, if the indices are valid.
    pub fn text<'a>(&self, lines: &'a [String]) -> Option<String> {
        let line = lines.get(self.line)?;
        let chars: Vec<char> = line.chars().collect();
        if self.start_col > chars.len() || self.end_col > chars.len() {
            return None;
        }
        Some(chars[self.start_col..self.end_col].iter().collect())
    }
}

// ---------------------------------------------------------------------------
// Pattern engine (regex_lite)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
enum ClassItem {
    Range(char, char),
    Digit(bool), // true = \d, false = \D
    Word(bool),
    Space(bool),
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Atom {
    Literal(char),
    AnyChar,
    Class {
        negated: bool,
        items: Vec<ClassItem>,
    },
    AnchorStart,
    AnchorEnd,
    Group(usize, Box<Expr>),
    NonCapturing(Box<Expr>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Piece {
    atom: Atom,
    min: usize,
    max: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Seq {
    pieces: Vec<Piece>,
}

/// An expression is an alternation of sequences: `a|bc|d`.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Expr {
    alternatives: Vec<Seq>,
}

/// Compiled pattern for the `regex_lite` engine.
///
/// Supported syntax:
/// - literals and `.` (any character except `\n`)
/// - quantifiers `*`, `+`, `?`, and `{m}`, `{m,}`, `{m,n}` (greedy)
/// - classes `[abc]`, `[^abc]`, `[a-z]`, with escapes inside
/// - anchors `^` and `$` (start/end of line)
/// - escapes `\d \w \s \D \W \S \n \t \r` and `\.` `\\` etc. (literal)
/// - capture groups `(...)`, groups `(?:...)`, and alternation `|`
#[derive(Debug, Clone)]
pub struct Pattern {
    source: String,
    expr: Expr,
    group_count: usize,
    case_sensitive: bool,
}

struct Parser {
    chars: Vec<char>,
    pos: usize,
    group_count: usize,
}

impl Parser {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn bump(&mut self) -> Option<char> {
        let c = self.peek()?;
        self.pos += 1;
        Some(c)
    }

    fn expect(&mut self, expected: char) -> Result<(), String> {
        match self.bump() {
            Some(c) if c == expected => Ok(()),
            Some(c) => Err(format!(
                "expected '{expected}' at position {}, found '{c}'",
                self.pos - 1
            )),
            None => Err(format!(
                "expected '{expected}' at position {}, end of pattern",
                self.pos
            )),
        }
    }

    fn parse_expr(&mut self) -> Result<Expr, String> {
        let mut alternatives = vec![self.parse_seq()?];
        while self.peek() == Some('|') {
            self.bump();
            alternatives.push(self.parse_seq()?);
        }
        Ok(Expr { alternatives })
    }

    fn parse_seq(&mut self) -> Result<Seq, String> {
        let mut pieces = Vec::new();
        while let Some(c) = self.peek() {
            if c == '|' || c == ')' {
                break;
            }
            pieces.push(self.parse_piece()?);
        }
        Ok(Seq { pieces })
    }

    fn parse_piece(&mut self) -> Result<Piece, String> {
        let atom = self.parse_atom()?;
        let (min, max) = match self.peek() {
            Some('*') => {
                self.bump();
                (0, None)
            }
            Some('+') => {
                self.bump();
                (1, None)
            }
            Some('?') => {
                self.bump();
                (0, Some(1))
            }
            Some('{') => match self.try_parse_braces() {
                Some(bounds) => bounds,
                None => (1, Some(1)),
            },
            _ => (1, Some(1)),
        };
        // A `?` right after the quantifier (lazy) is accepted and ignored:
        // the engine is always greedy, but we do not want to reject the pattern.
        if (min, max) != (1, Some(1)) && self.peek() == Some('?') {
            self.bump();
        }
        Ok(Piece { atom, min, max })
    }

    /// Tries to read `{m}`, `{m,}`, or `{m,n}`. If it is not valid, it consumes
    /// nothing and the `{` will be treated as a literal in the next piece.
    fn try_parse_braces(&mut self) -> Option<(usize, Option<usize>)> {
        let start = self.pos;
        let mut i = start + 1;
        let mut min_text = String::new();
        while let Some(c) = self.chars.get(i) {
            if c.is_ascii_digit() {
                min_text.push(*c);
                i += 1;
            } else {
                break;
            }
        }
        if min_text.is_empty() {
            return None;
        }
        let min: usize = min_text.parse().ok()?;
        match self.chars.get(i) {
            Some('}') => {
                self.pos = i + 1;
                Some((min, Some(min)))
            }
            Some(',') => {
                i += 1;
                let mut max_text = String::new();
                while let Some(c) = self.chars.get(i) {
                    if c.is_ascii_digit() {
                        max_text.push(*c);
                        i += 1;
                    } else {
                        break;
                    }
                }
                if self.chars.get(i) != Some(&'}') {
                    return None;
                }
                self.pos = i + 1;
                if max_text.is_empty() {
                    Some((min, None))
                } else {
                    let max: usize = max_text.parse().ok()?;
                    if max < min {
                        None
                    } else {
                        Some((min, Some(max)))
                    }
                }
            }
            _ => None,
        }
    }

    fn parse_atom(&mut self) -> Result<Atom, String> {
        let pos = self.pos;
        match self.bump() {
            None => Err("unexpected end of pattern".to_string()),
            Some('.') => Ok(Atom::AnyChar),
            Some('^') => Ok(Atom::AnchorStart),
            Some('$') => Ok(Atom::AnchorEnd),
            Some('(') => {
                if self.peek() == Some('?') && self.peek_at(1) == Some(':') {
                    self.bump();
                    self.bump();
                    let inner = self.parse_expr()?;
                    self.expect(')')?;
                    Ok(Atom::NonCapturing(Box::new(inner)))
                } else {
                    self.group_count += 1;
                    let id = self.group_count;
                    let inner = self.parse_expr()?;
                    self.expect(')')?;
                    Ok(Atom::Group(id, Box::new(inner)))
                }
            }
            Some('[') => self.parse_class(),
            Some('\\') => self.parse_escape(),
            Some(c @ ('*' | '+' | '?')) => Err(format!(
                "quantifier '{c}' with no preceding element at position {pos}"
            )),
            Some(c) => Ok(Atom::Literal(c)),
        }
    }

    fn parse_escape(&mut self) -> Result<Atom, String> {
        match self.bump() {
            None => Err("incomplete escape at end of pattern".to_string()),
            Some('d') => Ok(class_atom(ClassItem::Digit(true))),
            Some('D') => Ok(class_atom(ClassItem::Digit(false))),
            Some('w') => Ok(class_atom(ClassItem::Word(true))),
            Some('W') => Ok(class_atom(ClassItem::Word(false))),
            Some('s') => Ok(class_atom(ClassItem::Space(true))),
            Some('S') => Ok(class_atom(ClassItem::Space(false))),
            Some('n') => Ok(Atom::Literal('\n')),
            Some('t') => Ok(Atom::Literal('\t')),
            Some('r') => Ok(Atom::Literal('\r')),
            Some('0') => Ok(Atom::Literal('\0')),
            Some(c) => Ok(Atom::Literal(c)),
        }
    }

    fn parse_class(&mut self) -> Result<Atom, String> {
        let negated = if self.peek() == Some('^') {
            self.bump();
            true
        } else {
            false
        };
        let mut items: Vec<ClassItem> = Vec::new();
        let mut first = true;
        loop {
            let c = match self.peek() {
                None => return Err("unclosed character class: missing ']'".to_string()),
                Some(c) => c,
            };
            if c == ']' && !first {
                self.bump();
                break;
            }
            first = false;
            // An item can be a class escape (\d etc.) or a character.
            let lo = if c == '\\' {
                self.bump();
                match self.bump() {
                    None => return Err("incomplete escape inside character class".to_string()),
                    Some('d') => {
                        items.push(ClassItem::Digit(true));
                        continue;
                    }
                    Some('D') => {
                        items.push(ClassItem::Digit(false));
                        continue;
                    }
                    Some('w') => {
                        items.push(ClassItem::Word(true));
                        continue;
                    }
                    Some('W') => {
                        items.push(ClassItem::Word(false));
                        continue;
                    }
                    Some('s') => {
                        items.push(ClassItem::Space(true));
                        continue;
                    }
                    Some('S') => {
                        items.push(ClassItem::Space(false));
                        continue;
                    }
                    Some('n') => '\n',
                    Some('t') => '\t',
                    Some('r') => '\r',
                    Some(other) => other,
                }
            } else {
                self.bump();
                c
            };
            // Range `a-z`, but `-` at the end is a literal.
            if self.peek() == Some('-')
                && self.peek_at(1).is_some()
                && self.peek_at(1) != Some(']')
            {
                self.bump(); // '-'
                let hi = if self.peek() == Some('\\') {
                    self.bump();
                    match self.bump() {
                        None => return Err("incomplete escape inside character class".to_string()),
                        Some('n') => '\n',
                        Some('t') => '\t',
                        Some('r') => '\r',
                        Some(other) => other,
                    }
                } else {
                    self.bump().unwrap()
                };
                if hi < lo {
                    return Err(format!("invalid range '{lo}-{hi}' in character class"));
                }
                items.push(ClassItem::Range(lo, hi));
            } else {
                items.push(ClassItem::Range(lo, lo));
            }
        }
        if items.is_empty() {
            return Err("empty character class".to_string());
        }
        Ok(Atom::Class { negated, items })
    }
}

fn class_atom(item: ClassItem) -> Atom {
    Atom::Class {
        negated: false,
        items: vec![item],
    }
}

type Captures = Vec<Option<(usize, usize)>>;
type Cont<'a> = &'a dyn Fn(usize, Captures) -> Option<(usize, Captures)>;

/// Backtracking step limit, so pathological patterns do not hang.
const STEP_LIMIT: usize = 500_000;

struct Matcher<'a> {
    text: &'a [char],
    case_sensitive: bool,
    steps: Cell<usize>,
}

impl<'a> Matcher<'a> {
    fn tick(&self) -> bool {
        let remaining = self.steps.get();
        if remaining == 0 {
            return false;
        }
        self.steps.set(remaining - 1);
        true
    }

    fn chars_equal(&self, a: char, b: char) -> bool {
        if a == b {
            return true;
        }
        if self.case_sensitive {
            return false;
        }
        a.to_lowercase().eq(b.to_lowercase())
    }

    fn class_matches(&self, items: &[ClassItem], negated: bool, c: char) -> bool {
        let raw = |ch: char| {
            items.iter().any(|item| match *item {
                ClassItem::Range(lo, hi) => lo <= ch && ch <= hi,
                ClassItem::Digit(positive) => ch.is_ascii_digit() == positive,
                ClassItem::Word(positive) => is_word_char(ch) == positive,
                ClassItem::Space(positive) => ch.is_whitespace() == positive,
            })
        };
        let mut found = raw(c);
        if !found && !self.case_sensitive {
            // `[a-z]` should also match 'A' in case-insensitive mode.
            if let Some(lower) = c.to_lowercase().next() {
                found = raw(lower);
            }
            if !found {
                if let Some(upper) = c.to_uppercase().next() {
                    found = raw(upper);
                }
            }
        }
        found != negated
    }

    fn match_expr(
        &self,
        expr: &Expr,
        pos: usize,
        caps: Captures,
        cont: Cont<'_>,
    ) -> Option<(usize, Captures)> {
        if !self.tick() {
            return None;
        }
        for alt in &expr.alternatives {
            if let Some(result) = self.match_seq(alt, 0, pos, caps.clone(), cont) {
                return Some(result);
            }
            if self.steps.get() == 0 {
                return None;
            }
        }
        None
    }

    fn match_seq(
        &self,
        seq: &Seq,
        index: usize,
        pos: usize,
        caps: Captures,
        cont: Cont<'_>,
    ) -> Option<(usize, Captures)> {
        if !self.tick() {
            return None;
        }
        if index >= seq.pieces.len() {
            return cont(pos, caps);
        }
        let piece = &seq.pieces[index];
        let next = |p: usize, c: Captures| self.match_seq(seq, index + 1, p, c, cont);
        self.match_repeat(piece, 0, pos, caps, &next)
    }

    fn match_repeat(
        &self,
        piece: &Piece,
        count: usize,
        pos: usize,
        caps: Captures,
        cont: Cont<'_>,
    ) -> Option<(usize, Captures)> {
        if !self.tick() {
            return None;
        }
        let can_grow = piece.max.map(|max| count < max).unwrap_or(true);
        if can_grow {
            // Greedy: tries to consume one more repetition first.
            let again = |p: usize, c: Captures| {
                if p == pos {
                    // Empty repetition: do not recurse forever.
                    if count + 1 >= piece.min {
                        cont(p, c)
                    } else {
                        None
                    }
                } else {
                    self.match_repeat(piece, count + 1, p, c, cont)
                }
            };
            if let Some(result) = self.match_atom(&piece.atom, pos, caps.clone(), &again) {
                return Some(result);
            }
        }
        if count >= piece.min {
            return cont(pos, caps);
        }
        None
    }

    fn match_atom(
        &self,
        atom: &Atom,
        pos: usize,
        caps: Captures,
        cont: Cont<'_>,
    ) -> Option<(usize, Captures)> {
        if !self.tick() {
            return None;
        }
        match atom {
            Atom::Literal(expected) => {
                let c = *self.text.get(pos)?;
                if self.chars_equal(c, *expected) {
                    cont(pos + 1, caps)
                } else {
                    None
                }
            }
            Atom::AnyChar => {
                let c = *self.text.get(pos)?;
                if c != '\n' {
                    cont(pos + 1, caps)
                } else {
                    None
                }
            }
            Atom::Class { negated, items } => {
                let c = *self.text.get(pos)?;
                if self.class_matches(items, *negated, c) {
                    cont(pos + 1, caps)
                } else {
                    None
                }
            }
            Atom::AnchorStart => {
                if pos == 0 {
                    cont(pos, caps)
                } else {
                    None
                }
            }
            Atom::AnchorEnd => {
                if pos == self.text.len() {
                    cont(pos, caps)
                } else {
                    None
                }
            }
            Atom::Group(id, inner) => {
                let id = *id;
                let after = |p: usize, mut c: Captures| {
                    if id < c.len() {
                        c[id] = Some((pos, p));
                    }
                    cont(p, c)
                };
                self.match_expr(inner, pos, caps, &after)
            }
            Atom::NonCapturing(inner) => self.match_expr(inner, pos, caps, cont),
        }
    }
}

impl Pattern {
    pub fn compile(src: &str, case_sensitive: bool) -> Result<Pattern, String> {
        let mut parser = Parser {
            chars: src.chars().collect(),
            pos: 0,
            group_count: 0,
        };
        let expr = parser.parse_expr()?;
        if parser.pos != parser.chars.len() {
            return Err(format!(
                "unexpected character '{}' at position {}",
                parser.chars[parser.pos], parser.pos
            ));
        }
        Ok(Pattern {
            source: src.to_string(),
            expr,
            group_count: parser.group_count,
            case_sensitive,
        })
    }

    pub fn source(&self) -> &str {
        &self.source
    }

    pub fn group_count(&self) -> usize {
        self.group_count
    }

    pub fn is_case_sensitive(&self) -> bool {
        self.case_sensitive
    }

    /// Finds the first match starting at or after `start_char` (in chars).
    ///
    /// Returns `(start, end, captures)` in chars. `captures[0]` is the
    /// whole match (the `$0`) and `captures[i]` is group `i` (`$i`),
    /// or `None` if the group did not take part in the match.
    pub fn find_in(
        &self,
        text: &str,
        start_char: usize,
    ) -> Option<(usize, usize, Vec<Option<(usize, usize)>>)> {
        let chars: Vec<char> = text.chars().collect();
        self.find_in_chars(&chars, start_char)
    }

    pub(crate) fn find_in_chars(
        &self,
        chars: &[char],
        start_char: usize,
    ) -> Option<(usize, usize, Vec<Option<(usize, usize)>>)> {
        if start_char > chars.len() {
            return None;
        }
        let matcher = Matcher {
            text: chars,
            case_sensitive: self.case_sensitive,
            steps: Cell::new(STEP_LIMIT),
        };
        for start in start_char..=chars.len() {
            let caps: Captures = vec![None; self.group_count + 1];
            let identity = |p: usize, c: Captures| Some((p, c));
            if let Some((end, mut caps)) =
                matcher.match_expr(&self.expr, start, caps, &identity)
            {
                caps[0] = Some((start, end));
                return Some((start, end, caps));
            }
            if matcher.steps.get() == 0 {
                return None;
            }
        }
        None
    }

    /// `true` if the pattern matches anywhere in the text.
    pub fn is_match(&self, text: &str) -> bool {
        self.find_in(text, 0).is_some()
    }

    /// All non-overlapping matches in the text, in chars.
    pub fn find_all_in(&self, text: &str) -> Vec<(usize, usize)> {
        let chars: Vec<char> = text.chars().collect();
        let mut out = Vec::new();
        let mut pos = 0usize;
        while pos <= chars.len() {
            match self.find_in_chars(&chars, pos) {
                Some((start, end, _)) => {
                    out.push((start, end));
                    pos = if end > start { end } else { end + 1 };
                }
                None => break,
            }
        }
        out
    }
}

/// Word character: Unicode alphanumeric or `_`.
pub fn is_word_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

fn is_whole_word(chars: &[char], start: usize, end: usize) -> bool {
    let before_ok = start == 0 || !is_word_char(chars[start - 1]);
    let after_ok = end >= chars.len() || !is_word_char(chars[end]);
    before_ok && after_ok
}

fn literal_eq(a: char, b: char, case_sensitive: bool) -> bool {
    if a == b {
        return true;
    }
    if case_sensitive {
        return false;
    }
    a.to_lowercase().eq(b.to_lowercase())
}

/// Literal matches (non-overlapping) in a line, in chars.
fn find_literal_in_line(
    chars: &[char],
    pattern: &[char],
    opts: &SearchOptions,
) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    if pattern.is_empty() || pattern.len() > chars.len() {
        return out;
    }
    let mut i = 0usize;
    while i + pattern.len() <= chars.len() {
        let matches = pattern
            .iter()
            .enumerate()
            .all(|(k, p)| literal_eq(chars[i + k], *p, opts.case_sensitive));
        if matches {
            let end = i + pattern.len();
            if !opts.whole_word || is_whole_word(chars, i, end) {
                out.push((i, end));
                i = end;
                continue;
            }
        }
        i += 1;
    }
    out
}

/// Matches via a compiled pattern in a line, with captures.
fn find_pattern_in_line(
    chars: &[char],
    pattern: &Pattern,
    opts: &SearchOptions,
) -> Vec<(usize, usize, Captures)> {
    let mut out = Vec::new();
    let mut pos = 0usize;
    while pos <= chars.len() {
        match pattern.find_in_chars(chars, pos) {
            Some((start, end, caps)) => {
                if opts.whole_word && !is_whole_word(chars, start, end) {
                    pos = start + 1;
                    continue;
                }
                out.push((start, end, caps));
                pos = if end > start { end } else { end + 1 };
            }
            None => break,
        }
    }
    out
}

/// All matches of `pattern` in `lines`, in reading order.
/// An empty pattern or an invalid `regex_lite` pattern returns an empty list.
pub fn find_all(lines: &[String], pattern: &str, opts: &SearchOptions) -> Vec<Match> {
    if pattern.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    if opts.regex_lite {
        let compiled = match Pattern::compile(pattern, opts.case_sensitive) {
            Ok(p) => p,
            Err(_) => return Vec::new(),
        };
        for (line_idx, line) in lines.iter().enumerate() {
            let chars: Vec<char> = line.chars().collect();
            for (start, end, _) in find_pattern_in_line(&chars, &compiled, opts) {
                out.push(Match::new(line_idx, start, end));
            }
        }
    } else {
        let pat: Vec<char> = pattern.chars().collect();
        for (line_idx, line) in lines.iter().enumerate() {
            let chars: Vec<char> = line.chars().collect();
            for (start, end) in find_literal_in_line(&chars, &pat, opts) {
                out.push(Match::new(line_idx, start, end));
            }
        }
    }
    out
}

/// First match starting at `from` or after it.
/// With `wrap`, wraps to the start of the document if there is none.
pub fn find_next(
    lines: &[String],
    pattern: &str,
    opts: &SearchOptions,
    from: (usize, usize),
    wrap: bool,
) -> Option<Match> {
    let all = find_all(lines, pattern, opts);
    for m in &all {
        if m.start() >= from {
            return Some(*m);
        }
    }
    if wrap {
        return all.first().copied();
    }
    None
}

/// Last match starting strictly before `from`.
/// With `wrap`, wraps to the end of the document if there is none.
pub fn find_prev(
    lines: &[String],
    pattern: &str,
    opts: &SearchOptions,
    from: (usize, usize),
    wrap: bool,
) -> Option<Match> {
    let all = find_all(lines, pattern, opts);
    for m in all.iter().rev() {
        if m.start() < from {
            return Some(*m);
        }
    }
    if wrap {
        return all.last().copied();
    }
    None
}

pub fn count_matches(lines: &[String], pattern: &str, opts: &SearchOptions) -> usize {
    find_all(lines, pattern, opts).len()
}

/// Expands `$0`..`$9` and `${n}` in the replacement text using the captures.
/// `$$` becomes a literal `$`; a nonexistent group or one that did not
/// take part becomes empty text. A `$` followed by anything else is kept literally.
fn expand_replacement(
    replacement: &str,
    chars: &[char],
    caps: &Captures,
) -> String {
    let rep: Vec<char> = replacement.chars().collect();
    let mut out = String::new();
    let mut i = 0usize;
    while i < rep.len() {
        if rep[i] != '$' {
            out.push(rep[i]);
            i += 1;
            continue;
        }
        match rep.get(i + 1) {
            Some('$') => {
                out.push('$');
                i += 2;
            }
            Some(c) if c.is_ascii_digit() => {
                let group = (*c as usize) - ('0' as usize);
                push_capture(&mut out, chars, caps, group);
                i += 2;
            }
            Some('{') => {
                let mut j = i + 2;
                let mut digits = String::new();
                while let Some(c) = rep.get(j) {
                    if c.is_ascii_digit() {
                        digits.push(*c);
                        j += 1;
                    } else {
                        break;
                    }
                }
                if !digits.is_empty() && rep.get(j) == Some(&'}') {
                    if let Ok(group) = digits.parse::<usize>() {
                        push_capture(&mut out, chars, caps, group);
                    }
                    i = j + 1;
                } else {
                    out.push('$');
                    i += 1;
                }
            }
            _ => {
                out.push('$');
                i += 1;
            }
        }
    }
    out
}

fn push_capture(out: &mut String, chars: &[char], caps: &Captures, group: usize) {
    if let Some(Some((start, end))) = caps.get(group) {
        if *start <= *end && *end <= chars.len() {
            out.extend(&chars[*start..*end]);
        }
    }
}

/// Replaces all matches and returns how many were replaced.
///
/// In `regex_lite` mode, the replacement can use `$1`..`$9`, `$0`
/// (the whole match), and `$$`. In literal mode, the replacement is direct.
pub fn replace_all(
    lines: &mut Vec<String>,
    pattern: &str,
    replacement: &str,
    opts: &SearchOptions,
) -> usize {
    if pattern.is_empty() {
        return 0;
    }
    let mut total = 0usize;
    if opts.regex_lite {
        let compiled = match Pattern::compile(pattern, opts.case_sensitive) {
            Ok(p) => p,
            Err(_) => return 0,
        };
        for line in lines.iter_mut() {
            let chars: Vec<char> = line.chars().collect();
            let hits = find_pattern_in_line(&chars, &compiled, opts);
            if hits.is_empty() {
                continue;
            }
            let mut rebuilt = String::new();
            let mut cursor = 0usize;
            for (start, end, caps) in &hits {
                rebuilt.extend(&chars[cursor..*start]);
                rebuilt.push_str(&expand_replacement(replacement, &chars, caps));
                cursor = *end;
                total += 1;
            }
            rebuilt.extend(&chars[cursor..]);
            *line = rebuilt;
        }
    } else {
        let pat: Vec<char> = pattern.chars().collect();
        for line in lines.iter_mut() {
            let chars: Vec<char> = line.chars().collect();
            let hits = find_literal_in_line(&chars, &pat, opts);
            if hits.is_empty() {
                continue;
            }
            let mut rebuilt = String::new();
            let mut cursor = 0usize;
            for (start, end) in &hits {
                rebuilt.extend(&chars[cursor..*start]);
                rebuilt.push_str(replacement);
                cursor = *end;
                total += 1;
            }
            rebuilt.extend(&chars[cursor..]);
            *line = rebuilt;
        }
    }
    total
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(texts: &[&str]) -> Vec<String> {
        texts.iter().map(|s| s.to_string()).collect()
    }

    fn opts() -> SearchOptions {
        SearchOptions::default()
    }

    fn regex_opts() -> SearchOptions {
        SearchOptions::default().regex_lite(true).case_sensitive(true)
    }

    fn compile(src: &str) -> Pattern {
        Pattern::compile(src, true).unwrap()
    }

    #[test]
    fn literal_simple() {
        let doc = lines(&["a cat sleeps", "the dog barks", "cat and cat"]);
        let found = find_all(&doc, "cat", &opts());
        assert_eq!(
            found,
            vec![
                Match::new(0, 2, 5),
                Match::new(2, 0, 3),
                Match::new(2, 8, 11)
            ]
        );
    }

    #[test]
    fn literal_case_insensitive_by_default() {
        let doc = lines(&["Cat CAT cat"]);
        assert_eq!(count_matches(&doc, "cat", &opts()), 3);
        let sensitive = opts().case_sensitive(true);
        assert_eq!(count_matches(&doc, "cat", &sensitive), 1);
    }

    #[test]
    fn literal_whole_word() {
        let doc = lines(&["cat cats scat cat."]);
        let whole = opts().whole_word(true);
        let found = find_all(&doc, "cat", &whole);
        assert_eq!(found, vec![Match::new(0, 0, 3), Match::new(0, 14, 17)]);
    }

    #[test]
    fn literal_non_overlapping() {
        let doc = lines(&["aaaa"]);
        assert_eq!(count_matches(&doc, "aa", &opts()), 2);
        let doc2 = lines(&["aaa"]);
        assert_eq!(count_matches(&doc2, "aa", &opts()), 1);
    }

    #[test]
    fn empty_pattern_matches_nothing() {
        let doc = lines(&["abc"]);
        assert!(find_all(&doc, "", &opts()).is_empty());
        assert!(find_all(&doc, "", &regex_opts()).is_empty());
    }

    #[test]
    fn columns_are_chars_not_bytes() {
        let doc = lines(&["caf\u{00e9} \u{2615} caf\u{00e9}"]);
        let found = find_all(&doc, "caf\u{00e9}", &opts());
        assert_eq!(found, vec![Match::new(0, 0, 4), Match::new(0, 7, 11)]);
        assert_eq!(found[1].text(&doc).as_deref(), Some("caf\u{00e9}"));
    }

    #[test]
    fn find_next_and_prev_with_wrap() {
        let doc = lines(&["one two one", "three one"]);
        let o = opts();
        assert_eq!(
            find_next(&doc, "one", &o, (0, 0), false),
            Some(Match::new(0, 0, 3))
        );
        assert_eq!(
            find_next(&doc, "one", &o, (0, 1), false),
            Some(Match::new(0, 8, 11))
        );
        assert_eq!(find_next(&doc, "one", &o, (1, 7), false), None);
        assert_eq!(
            find_next(&doc, "one", &o, (1, 7), true),
            Some(Match::new(0, 0, 3))
        );
        assert_eq!(
            find_prev(&doc, "one", &o, (1, 6), false),
            Some(Match::new(0, 8, 11))
        );
        assert_eq!(find_prev(&doc, "one", &o, (0, 0), false), None);
        assert_eq!(
            find_prev(&doc, "one", &o, (0, 0), true),
            Some(Match::new(1, 6, 9))
        );
        assert_eq!(find_next(&doc, "four", &o, (0, 0), true), None);
    }

    #[test]
    fn replace_literal() {
        let mut doc = lines(&["cat and cat", "nothing here"]);
        let n = replace_all(&mut doc, "cat", "dog", &opts());
        assert_eq!(n, 2);
        assert_eq!(doc, lines(&["dog and dog", "nothing here"]));
    }

    #[test]
    fn replace_literal_does_not_expand_dollar() {
        let mut doc = lines(&["value"]);
        replace_all(&mut doc, "value", "$1", &opts());
        assert_eq!(doc, lines(&["$1"]));
    }

    #[test]
    fn dot_matches_any_character() {
        let p = compile("h.me");
        assert_eq!(p.find_in("a home here", 0).map(|m| (m.0, m.1)), Some((2, 6)));
        assert!(p.is_match("hame"));
        assert!(!p.is_match("hme"));
    }

    #[test]
    fn star_plus_and_question() {
        assert!(compile("ab*c").is_match("ac"));
        assert!(compile("ab*c").is_match("abbbc"));
        assert!(!compile("ab+c").is_match("ac"));
        assert!(compile("ab+c").is_match("abc"));
        assert!(compile("colou?r").is_match("color"));
        assert!(compile("colou?r").is_match("colour"));
        assert!(!compile("colou?r").is_match("colouur"));
    }

    #[test]
    fn brace_quantifier() {
        let p = compile("a{2,3}");
        assert_eq!(p.find_in("aaaa", 0).map(|m| (m.0, m.1)), Some((0, 3)));
        assert!(compile("a{3}").is_match("aaa"));
        assert!(!compile("^a{3}$").is_match("aa"));
        assert!(compile("a{2,}").is_match("aaaaa"));
        // An invalid brace becomes a literal.
        assert!(compile("a{x}").is_match("a{x}"));
    }

    #[test]
    fn character_classes() {
        assert!(compile("[abc]+").is_match("cba"));
        assert_eq!(
            compile("[0-9]+").find_in("abc123def", 0).map(|m| (m.0, m.1)),
            Some((3, 6))
        );
        assert!(compile("[^0-9]+").is_match("123abc"));
        assert_eq!(
            compile("[^0-9]+").find_in("123abc", 0).map(|m| (m.0, m.1)),
            Some((3, 6))
        );
        assert!(compile("[]a]").is_match("]"));
        assert!(compile("[a-]+").is_match("a-a"));
        assert!(compile("[\\d]+").is_match("42"));
    }

    #[test]
    fn class_escapes() {
        assert_eq!(
            compile("\\d+").find_in("ab42cd", 0).map(|m| (m.0, m.1)),
            Some((2, 4))
        );
        assert!(compile("\\w+").is_match("  word_1 "));
        assert!(compile("\\s").is_match("a b"));
        assert!(compile("\\S+").is_match("  abc  "));
        assert!(compile("\\D+").is_match("123abc"));
        assert!(compile("\\W").is_match("a!b"));
        assert!(compile("a\\.b").is_match("a.b"));
        assert!(!compile("a\\.b").is_match("axb"));
        assert!(compile("a\\\\b").is_match("a\\b"));
        assert!(compile("\\t").is_match("\t"));
    }

    #[test]
    fn anchors() {
        assert!(compile("^abc").is_match("abcdef"));
        assert!(!compile("^abc").is_match("xabc"));
        assert!(compile("xyz$").is_match("abcxyz"));
        assert!(!compile("xyz$").is_match("xyzabc"));
        assert!(compile("^$").is_match(""));
        assert!(!compile("^$").is_match("a"));
        assert!(compile("^a+$").is_match("aaa"));
        assert!(!compile("^a+$").is_match("aaab"));
    }

    #[test]
    fn groups_and_captures() {
        let p = compile("(\\d{4})-(\\d{2})-(\\d{2})");
        let (start, end, caps) = p.find_in("date 2026-12-13 end", 0).unwrap();
        assert_eq!((start, end), (5, 15));
        assert_eq!(caps[0], Some((5, 15)));
        assert_eq!(caps[1], Some((5, 9)));
        assert_eq!(caps[2], Some((10, 12)));
        assert_eq!(caps[3], Some((13, 15)));
        assert_eq!(p.group_count(), 3);
    }

    #[test]
    fn non_participating_group() {
        let p = compile("(a)|(b)");
        let (_, _, caps) = p.find_in("b", 0).unwrap();
        assert_eq!(caps[1], None);
        assert_eq!(caps[2], Some((0, 1)));
    }

    #[test]
    fn non_capturing_group() {
        let p = compile("(?:ab)+c");
        assert!(p.is_match("ababc"));
        assert_eq!(p.group_count(), 0);
    }

    #[test]
    fn alternation_plain_and_in_group() {
        assert!(compile("cat|dog").is_match("a dog"));
        assert!(compile("(cat|dog)s").is_match("cats"));
        assert!(compile("(cat|dog)s").is_match("dogs"));
        assert!(!compile("^(cat|dog)$").is_match("fish"));
        // Alternation respects order: the first that matches wins.
        let p = compile("a|ab");
        assert_eq!(p.find_in("ab", 0).map(|m| (m.0, m.1)), Some((0, 1)));
    }

    #[test]
    fn backtracking_works() {
        // Greedy `.*` must give back characters so the final `c` can match.
        let p = compile("a.*c");
        assert_eq!(p.find_in("abcabc", 0).map(|m| (m.0, m.1)), Some((0, 6)));
        assert!(compile("(a+)+b").is_match("aaab"));
        assert!(compile("\\d+\\s*\\w+").is_match("42  answers"));
    }

    #[test]
    fn pathological_pattern_does_not_hang() {
        // Without a step limit this would explode combinatorially.
        let p = compile("(a+)+$");
        let text = "a".repeat(28) + "b";
        assert!(!p.is_match(&text));
    }

    #[test]
    fn empty_group_repetition_does_not_hang() {
        assert!(compile("(a?)*b").is_match("aab"));
        assert!(compile("(x*)*").is_match(""));
    }

    #[test]
    fn invalid_patterns() {
        assert!(Pattern::compile("(abc", true).is_err());
        assert!(Pattern::compile("abc)", true).is_err());
        assert!(Pattern::compile("[abc", true).is_err());
        assert!(Pattern::compile("*abc", true).is_err());
        assert!(Pattern::compile("abc\\", true).is_err());
        assert!(Pattern::compile("[z-a]", true).is_err());
        assert!(Pattern::compile("[]", true).is_err());
    }

    #[test]
    fn regex_case_insensitive() {
        let p = Pattern::compile("[a-z]+", false).unwrap();
        assert_eq!(p.find_in("123ABC", 0).map(|m| (m.0, m.1)), Some((3, 6)));
        let p2 = Pattern::compile("CAT", false).unwrap();
        assert!(p2.is_match("a cat"));
        let p3 = Pattern::compile("CAT", true).unwrap();
        assert!(!p3.is_match("a cat"));
    }

    #[test]
    fn find_in_respects_start() {
        let p = compile("\\d+");
        assert_eq!(p.find_in("a1b22c333", 3).map(|m| (m.0, m.1)), Some((3, 5)));
        assert_eq!(p.find_in("abc", 10), None);
    }

    #[test]
    fn find_all_in_text() {
        let p = compile("\\d+");
        assert_eq!(p.find_all_in("a1 b22 c333"), vec![(1, 2), (4, 6), (8, 11)]);
    }

    #[test]
    fn regex_search_in_lines() {
        let doc = lines(&["abc123", "no numbers", "x9y88"]);
        let found = find_all(&doc, "\\d+", &regex_opts());
        assert_eq!(
            found,
            vec![
                Match::new(0, 3, 6),
                Match::new(2, 1, 2),
                Match::new(2, 3, 5)
            ]
        );
    }

    #[test]
    fn invalid_regex_search_returns_empty() {
        let doc = lines(&["abc"]);
        assert!(find_all(&doc, "(abc", &regex_opts()).is_empty());
        let mut doc2 = lines(&["abc"]);
        assert_eq!(replace_all(&mut doc2, "(abc", "x", &regex_opts()), 0);
        assert_eq!(doc2, lines(&["abc"]));
    }

    #[test]
    fn replace_with_groups() {
        let mut doc = lines(&["2026-12-13", "other 2000-01-02 date"]);
        let n = replace_all(&mut doc, "(\\d{4})-(\\d{2})-(\\d{2})", "$3/$2/$1", &regex_opts());
        assert_eq!(n, 2);
        assert_eq!(doc, lines(&["13/12/2026", "other 02/01/2000 date"]));
    }

    #[test]
    fn replace_with_zero_and_double_dollar() {
        let mut doc = lines(&["price 42"]);
        replace_all(&mut doc, "\\d+", "$$$0.00", &regex_opts());
        assert_eq!(doc, lines(&["price $42.00"]));
    }

    #[test]
    fn replace_missing_group_becomes_empty() {
        let mut doc = lines(&["abc"]);
        replace_all(&mut doc, "(b)", "[$1][$9]", &regex_opts());
        assert_eq!(doc, lines(&["a[b][]c"]));
    }

    #[test]
    fn replace_with_braces() {
        let mut doc = lines(&["ab"]);
        replace_all(&mut doc, "(a)(b)", "${2}${1}", &regex_opts());
        assert_eq!(doc, lines(&["ba"]));
    }

    #[test]
    fn regex_whole_word() {
        let doc = lines(&["cat scatter cat"]);
        let o = regex_opts().whole_word(true);
        assert_eq!(
            find_all(&doc, "cat", &o),
            vec![Match::new(0, 0, 3), Match::new(0, 12, 15)]
        );
    }

    #[test]
    fn options_builder() {
        let o = SearchOptions::new()
            .case_sensitive(true)
            .whole_word(true)
            .regex_lite(true);
        assert!(o.case_sensitive && o.whole_word && o.regex_lite);
        let d = SearchOptions::default();
        assert!(!d.case_sensitive && !d.whole_word && !d.regex_lite);
    }
}
