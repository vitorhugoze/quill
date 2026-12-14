//! Snippets: reusable text pieces with tabstops (`$1`, `$2`, ..., `$0`)
//! and placeholders (`${1:default text}`), in the style established by editors.

use std::collections::HashMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snippet {
    pub trigger: String,
    pub name: String,
    pub body: String,
}

impl Snippet {
    pub fn new(
        trigger: impl Into<String>,
        name: impl Into<String>,
        body: impl Into<String>,
    ) -> Self {
        Snippet {
            trigger: trigger.into(),
            name: name.into(),
            body: body.into(),
        }
    }

    /// Expands this snippet's body.
    pub fn expand(&self) -> ExpandedSnippet {
        expand(&self.body)
    }
}

/// Expansion result: final text and tabstops to navigate with Tab.
///
/// Each tabstop is `(number, start_in_chars, end_in_chars)`, sorted
/// by number with `$0` (final cursor position) always last.
/// Mirrored occurrences of the same number appear once each,
/// in position order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExpandedSnippet {
    pub text: String,
    pub tabstops: Vec<(usize, usize, usize)>,
}

impl ExpandedSnippet {
    /// First tabstop the cursor should go to, if any.
    pub fn first_tabstop(&self) -> Option<(usize, usize, usize)> {
        self.tabstops.first().copied()
    }

    /// Distinct tabstop numbers, in navigation order.
    pub fn tabstop_numbers(&self) -> Vec<usize> {
        let mut numbers: Vec<usize> = Vec::new();
        for (number, _, _) in &self.tabstops {
            if !numbers.contains(number) {
                numbers.push(*number);
            }
        }
        numbers
    }
}

/// A parsed piece of the snippet body.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Piece {
    Text(String),
    Tabstop {
        number: usize,
        placeholder: Option<Vec<Piece>>,
    },
}

/// Parses the body into pieces. `\$`, `\}` and `\\` are literal escapes;
/// `$VAR` and `${VAR}` (variables) are not supported and stay literal.
fn parse(body: &str) -> Vec<Piece> {
    let chars: Vec<char> = body.chars().collect();
    let mut pos = 0usize;
    parse_pieces(&chars, &mut pos, false)
}

fn parse_pieces(chars: &[char], pos: &mut usize, inside_placeholder: bool) -> Vec<Piece> {
    let mut pieces = Vec::new();
    let mut text = String::new();
    let flush = |text: &mut String, pieces: &mut Vec<Piece>| {
        if !text.is_empty() {
            pieces.push(Piece::Text(std::mem::take(text)));
        }
    };
    while *pos < chars.len() {
        let c = chars[*pos];
        if inside_placeholder && c == '}' {
            *pos += 1;
            break;
        }
        if c == '\\' {
            if let Some(next) = chars.get(*pos + 1) {
                if matches!(next, '$' | '}' | '\\') {
                    text.push(*next);
                    *pos += 2;
                    continue;
                }
            }
            text.push(c);
            *pos += 1;
            continue;
        }
        if c == '$' {
            if let Some(piece) = try_parse_tabstop(chars, pos) {
                flush(&mut text, &mut pieces);
                pieces.push(piece);
                continue;
            }
            text.push(c);
            *pos += 1;
            continue;
        }
        text.push(c);
        *pos += 1;
    }
    flush(&mut text, &mut pieces);
    pieces
}

/// Tries to read `$1`, `${1}` or `${1:placeholder}` starting at `pos`
/// (which points at the `$`). On success it advances `pos`.
fn try_parse_tabstop(chars: &[char], pos: &mut usize) -> Option<Piece> {
    let start = *pos;
    match chars.get(start + 1) {
        Some(c) if c.is_ascii_digit() => {
            let mut end = start + 1;
            let mut digits = String::new();
            while let Some(c) = chars.get(end) {
                if c.is_ascii_digit() {
                    digits.push(*c);
                    end += 1;
                } else {
                    break;
                }
            }
            *pos = end;
            Some(Piece::Tabstop {
                number: digits.parse().ok()?,
                placeholder: None,
            })
        }
        Some('{') => {
            let mut end = start + 2;
            let mut digits = String::new();
            while let Some(c) = chars.get(end) {
                if c.is_ascii_digit() {
                    digits.push(*c);
                    end += 1;
                } else {
                    break;
                }
            }
            if digits.is_empty() {
                return None;
            }
            let number: usize = digits.parse().ok()?;
            match chars.get(end) {
                Some('}') => {
                    *pos = end + 1;
                    Some(Piece::Tabstop {
                        number,
                        placeholder: None,
                    })
                }
                Some(':') => {
                    let mut inner_pos = end + 1;
                    let placeholder = parse_pieces(chars, &mut inner_pos, true);
                    *pos = inner_pos;
                    Some(Piece::Tabstop {
                        number,
                        placeholder: Some(placeholder),
                    })
                }
                _ => None,
            }
        }
        _ => None,
    }
}

/// Plain text of a placeholder (inner tabstops become their defaults).
fn plain_text(pieces: &[Piece], defaults: &HashMap<usize, String>) -> String {
    let mut out = String::new();
    for piece in pieces {
        match piece {
            Piece::Text(text) => out.push_str(text),
            Piece::Tabstop {
                number,
                placeholder,
            } => {
                if let Some(inner) = placeholder {
                    out.push_str(&plain_text(inner, defaults));
                } else if let Some(default) = defaults.get(number) {
                    out.push_str(default);
                }
            }
        }
    }
    out
}

/// Collects the first placeholder of each number (the mirrored default).
fn collect_defaults(pieces: &[Piece], defaults: &mut HashMap<usize, String>) {
    for piece in pieces {
        if let Piece::Tabstop {
            number,
            placeholder: Some(inner),
        } = piece
        {
            // Collect the inner ones first, so the plain text resolves well.
            collect_defaults(inner, defaults);
            if !defaults.contains_key(number) {
                let text = plain_text(inner, defaults);
                defaults.insert(*number, text);
            }
        }
    }
}

/// Emits the pieces into the final text, recording the tabstops.
/// `char_len` tracks the current length in chars.
fn emit(
    pieces: &[Piece],
    defaults: &HashMap<usize, String>,
    out: &mut String,
    char_len: &mut usize,
    tabstops: &mut Vec<(usize, usize, usize)>,
) {
    for piece in pieces {
        match piece {
            Piece::Text(text) => {
                out.push_str(text);
                *char_len += text.chars().count();
            }
            Piece::Tabstop {
                number,
                placeholder,
            } => {
                let start = *char_len;
                match placeholder {
                    Some(inner) => emit(inner, defaults, out, char_len, tabstops),
                    None => {
                        if let Some(default) = defaults.get(number) {
                            out.push_str(default);
                            *char_len += default.chars().count();
                        }
                    }
                }
                tabstops.push((*number, start, *char_len));
            }
        }
    }
}

/// Expands a snippet body.
///
/// - `${1:default}` inserts the default and marks tabstop 1 over it.
/// - A later `$1` (mirrored) repeats tabstop 1's default.
/// - `$0` is the final position; if there is no `$0`, none is invented.
/// - Tabstops inside placeholders are also recorded.
pub fn expand(body: &str) -> ExpandedSnippet {
    let pieces = parse(body);
    let mut defaults: HashMap<usize, String> = HashMap::new();
    collect_defaults(&pieces, &mut defaults);
    let mut text = String::new();
    let mut char_len = 0usize;
    let mut tabstops = Vec::new();
    emit(&pieces, &defaults, &mut text, &mut char_len, &mut tabstops);
    // Sort by number, $0 last, keeping position order
    // among mirrored occurrences of the same number.
    tabstops.sort_by_key(|(number, start, _)| (*number == 0, *number, *start));
    ExpandedSnippet { text, tabstops }
}

/// Looks up a snippet by its exact trigger.
pub fn find_snippet<'a>(snippets: &'a [Snippet], trigger: &str) -> Option<&'a Snippet> {
    snippets.iter().find(|snippet| snippet.trigger == trigger)
}

/// Snippets whose trigger starts with `prefix` (for the completion list).
pub fn snippets_with_prefix<'a>(snippets: &'a [Snippet], prefix: &str) -> Vec<&'a Snippet> {
    snippets
        .iter()
        .filter(|snippet| snippet.trigger.starts_with(prefix))
        .collect()
}

fn snippet(trigger: &str, name: &str, body: &str) -> Snippet {
    Snippet::new(trigger, name, body)
}

/// Built-in snippets by language (8 to 12 per language).
/// An unknown language returns an empty list.
pub fn builtin_snippets(language: &str) -> Vec<Snippet> {
    match language.to_ascii_lowercase().as_str() {
        "rust" | "rs" => vec![
            snippet("fn", "function", "fn ${1:name}(${2}) ${3} {\n    $0\n}"),
            snippet(
                "main",
                "main function",
                "fn main() {\n    ${1:println!(\"hello\");}\n    $0\n}",
            ),
            snippet(
                "println",
                "println!",
                "println!(\"${1:{}}\", $2);$0",
            ),
            snippet(
                "struct",
                "struct",
                "struct ${1:Name} {\n    ${2:field}: ${3:Type},\n}\n$0",
            ),
            snippet(
                "impl",
                "impl block",
                "impl ${1:Name} {\n    fn ${2:new}() -> Self {\n        $0\n    }\n}",
            ),
            snippet(
                "enum",
                "enum",
                "enum ${1:Name} {\n    ${2:Variant},\n    $0\n}",
            ),
            snippet(
                "match",
                "match",
                "match ${1:value} {\n    ${2:pattern} => $3,\n    _ => $0,\n}",
            ),
            snippet(
                "iflet",
                "if let",
                "if let ${1:Some(x)} = ${2:value} {\n    $0\n}",
            ),
            snippet(
                "for",
                "for",
                "for ${1:item} in ${2:collection} {\n    $0\n}",
            ),
            snippet(
                "test",
                "unit test",
                "#[test]\nfn ${1:test_name}() {\n    assert_eq!($2, $3);\n    $0\n}",
            ),
            snippet(
                "derive",
                "common derive",
                "#[derive(Debug, Clone, PartialEq)]\n$0",
            ),
        ],
        "python" | "py" => vec![
            snippet(
                "def",
                "function",
                "def ${1:name}(${2}):\n    ${3:pass}\n    $0",
            ),
            snippet(
                "class",
                "class",
                "class ${1:Name}:\n    def __init__(self, ${2}):\n        $0",
            ),
            snippet(
                "ifmain",
                "if __name__",
                "if __name__ == \"__main__\":\n    ${1:main()}\n    $0",
            ),
            snippet(
                "for",
                "for",
                "for ${1:item} in ${2:collection}:\n    $0",
            ),
            snippet(
                "while",
                "while",
                "while ${1:condition}:\n    $0",
            ),
            snippet(
                "try",
                "try/except",
                "try:\n    ${1:pass}\nexcept ${2:Exception} as ${3:e}:\n    $0",
            ),
            snippet("print", "print", "print(${1})$0"),
            snippet(
                "with",
                "with open",
                "with open(${1:path}, \"${2:r}\") as ${3:file}:\n    $0",
            ),
            snippet(
                "comp",
                "list comprehension",
                "[${1:item} for ${2:item} in ${3:collection}]$0",
            ),
            snippet(
                "import",
                "import",
                "import ${1:module}\n$0",
            ),
        ],
        "javascript" | "js" | "typescript" | "ts" => vec![
            snippet(
                "fn",
                "function",
                "function ${1:name}(${2}) {\n  $0\n}",
            ),
            snippet(
                "arrow",
                "arrow function",
                "const ${1:name} = (${2}) => {\n  $0\n};",
            ),
            snippet(
                "log",
                "console.log",
                "console.log(${1});$0",
            ),
            snippet(
                "for",
                "for...of",
                "for (const ${1:item} of ${2:collection}) {\n  $0\n}",
            ),
            snippet(
                "if",
                "if",
                "if (${1:condition}) {\n  $0\n}",
            ),
            snippet(
                "try",
                "try/catch",
                "try {\n  ${1}\n} catch (${2:error}) {\n  $0\n}",
            ),
            snippet(
                "class",
                "class",
                "class ${1:Name} {\n  constructor(${2}) {\n    $0\n  }\n}",
            ),
            snippet(
                "fetch",
                "fetch async",
                "const ${1:response} = await fetch(${2:url});\nconst ${3:data} = await $1.json();\n$0",
            ),
            snippet(
                "import",
                "import",
                "import ${1:name} from \"${2:module}\";\n$0",
            ),
            snippet(
                "export",
                "export default",
                "export default ${1:name};$0",
            ),
        ],
        "c" | "h" => vec![
            snippet(
                "main",
                "main",
                "#include <stdio.h>\n\nint main(void) {\n    ${1:printf(\"hello\\n\");}\n    return 0;\n}\n$0",
            ),
            snippet(
                "printf",
                "printf",
                "printf(\"${1:%s}\\n\", ${2});$0",
            ),
            snippet(
                "for",
                "for",
                "for (int ${1:i} = 0; $1 < ${2:n}; $1++) {\n    $0\n}",
            ),
            snippet(
                "if",
                "if",
                "if (${1:condition}) {\n    $0\n}",
            ),
            snippet(
                "while",
                "while",
                "while (${1:condition}) {\n    $0\n}",
            ),
            snippet(
                "struct",
                "struct",
                "struct ${1:name} {\n    ${2:int field};\n};\n$0",
            ),
            snippet(
                "fn",
                "function",
                "${1:void} ${2:name}(${3:void}) {\n    $0\n}",
            ),
            snippet(
                "include",
                "#include",
                "#include <${1:stdio}.h>\n$0",
            ),
            snippet(
                "guard",
                "include guard",
                "#ifndef ${1:NAME}_H\n#define $1_H\n\n$0\n\n#endif /* $1_H */",
            ),
            snippet(
                "malloc",
                "malloc with check",
                "${1:type} *${2:ptr} = malloc(sizeof($1) * ${3:n});\nif ($2 == NULL) {\n    $0\n}",
            ),
        ],
        "go" | "golang" => vec![
            snippet(
                "main",
                "main",
                "package main\n\nimport \"fmt\"\n\nfunc main() {\n\t${1:fmt.Println(\"hello\")}\n\t$0\n}",
            ),
            snippet(
                "fn",
                "function",
                "func ${1:name}(${2}) ${3} {\n\t$0\n}",
            ),
            snippet(
                "iferr",
                "if err != nil",
                "if err != nil {\n\treturn ${1:err}\n}\n$0",
            ),
            snippet(
                "for",
                "for range",
                "for ${1:i}, ${2:item} := range ${3:collection} {\n\t$0\n}",
            ),
            snippet(
                "struct",
                "struct",
                "type ${1:Name} struct {\n\t${2:Field} ${3:string}\n}\n$0",
            ),
            snippet(
                "fmt",
                "fmt.Println",
                "fmt.Println(${1})$0",
            ),
            snippet(
                "defer",
                "defer",
                "defer ${1:file}.Close()\n$0",
            ),
            snippet(
                "goroutine",
                "goroutine",
                "go func() {\n\t$0\n}()",
            ),
            snippet(
                "test",
                "test",
                "func Test${1:Name}(t *testing.T) {\n\t$0\n}",
            ),
            snippet(
                "switch",
                "switch",
                "switch ${1:value} {\ncase ${2}:\n\t$0\ndefault:\n}",
            ),
        ],
        "markdown" | "md" => vec![
            snippet("h1", "heading 1", "# ${1:Title}\n\n$0"),
            snippet("h2", "heading 2", "## ${1:Section}\n\n$0"),
            snippet(
                "link",
                "link",
                "[${1:text}](${2:url})$0",
            ),
            snippet(
                "img",
                "image",
                "![${1:description}](${2:path})$0",
            ),
            snippet(
                "code",
                "code block",
                "```${1:rust}\n$2\n```\n$0",
            ),
            snippet(
                "table",
                "table",
                "| ${1:Column} | ${2:Column} |\n| --- | --- |\n| $3 | $4 |\n$0",
            ),
            snippet(
                "todo",
                "task list",
                "- [ ] ${1:task}\n- [ ] $0",
            ),
            snippet(
                "quote",
                "quote",
                "> ${1:quote}\n$0",
            ),
            snippet(
                "bold",
                "bold",
                "**${1:text}**$0",
            ),
            snippet(
                "hr",
                "horizontal rule",
                "\n---\n\n$0",
            ),
        ],
        _ => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn simple_expansion_without_tabstops() {
        let expanded = expand("plain text");
        assert_eq!(expanded.text, "plain text");
        assert!(expanded.tabstops.is_empty());
        assert_eq!(expand("").text, "");
    }

    #[test]
    fn tabstop_simples() {
        let expanded = expand("fn $1() { $0 }");
        assert_eq!(expanded.text, "fn () {  }");
        assert_eq!(expanded.tabstops, vec![(1, 3, 3), (0, 8, 8)]);
    }

    #[test]
    fn placeholder_with_default() {
        let expanded = expand("fn ${1:name}() {}");
        assert_eq!(expanded.text, "fn name() {}");
        assert_eq!(expanded.tabstops, vec![(1, 3, 7)]);
    }

    #[test]
    fn mirroring_repeats_the_default() {
        let expanded = expand("let ${1:value} = $1 + $1;");
        assert_eq!(expanded.text, "let value = value + value;");
        assert_eq!(
            expanded.tabstops,
            vec![(1, 4, 9), (1, 12, 17), (1, 20, 25)]
        );
        assert_eq!(expanded.tabstop_numbers(), vec![1]);
    }

    #[test]
    fn mirror_before_definition() {
        // The default is collected before emitting, so it works even
        // if the bare $1 comes first.
        let expanded = expand("$1 and ${1:after}");
        assert_eq!(expanded.text, "after and after");
    }

    #[test]
    fn ordering_by_number_with_zero_last() {
        let expanded = expand("$3 $1 $0 $2");
        assert_eq!(expanded.text, "   ");
        let numbers: Vec<usize> = expanded.tabstops.iter().map(|t| t.0).collect();
        assert_eq!(numbers, vec![1, 2, 3, 0]);
        assert_eq!(expanded.first_tabstop().map(|t| t.0), Some(1));
    }

    #[test]
    fn nested_placeholder() {
        let expanded = expand("${1:outside ${2:inside}} end");
        assert_eq!(expanded.text, "outside inside end");
        // Tabstop 1 covers everything; 2 covers only "inside".
        assert!(expanded.tabstops.contains(&(1, 0, 14)));
        assert!(expanded.tabstops.contains(&(2, 8, 14)));
    }

    #[test]
    fn literal_escapes() {
        let expanded = expand("costs \\$5 and \\\\ end \\}");
        assert_eq!(expanded.text, "costs $5 and \\ end }");
        assert!(expanded.tabstops.is_empty());
    }

    #[test]
    fn variables_stay_literal() {
        let expanded = expand("today is $DATE and ${HOME}");
        assert_eq!(expanded.text, "today is $DATE and ${HOME}");
        assert!(expanded.tabstops.is_empty());
    }

    #[test]
    fn positions_are_in_chars() {
        let expanded = expand("caf\u{e9} ${1:\u{e9}} $0");
        assert_eq!(expanded.text, "caf\u{e9} \u{e9} ");
        assert_eq!(expanded.tabstops, vec![(1, 5, 6), (0, 7, 7)]);
    }

    #[test]
    fn two_digit_tabstop() {
        let expanded = expand("${10:ten} $10");
        assert_eq!(expanded.text, "ten ten");
        assert_eq!(expanded.tabstop_numbers(), vec![10]);
    }

    #[test]
    fn empty_placeholder_and_braces_without_number() {
        let expanded = expand("${1:}x ${:none} ${abc}");
        assert_eq!(expanded.text, "x ${:none} ${abc}");
        assert_eq!(expanded.tabstops, vec![(1, 0, 0)]);
    }

    #[test]
    fn builtin_snippets_by_language() {
        for language in ["rust", "python", "javascript", "c", "go", "markdown"] {
            let snippets = builtin_snippets(language);
            assert!(
                (8..=12).contains(&snippets.len()),
                "{language}: {}",
                snippets.len()
            );
            // Unique triggers and non-empty bodies.
            let mut triggers: Vec<&str> =
                snippets.iter().map(|s| s.trigger.as_str()).collect();
            triggers.sort();
            triggers.dedup();
            assert_eq!(triggers.len(), snippets.len(), "{language}");
            assert!(snippets.iter().all(|s| !s.body.is_empty()));
            assert!(snippets.iter().all(|s| !s.name.is_empty()));
        }
        assert!(builtin_snippets("cobol").is_empty());
        assert_eq!(builtin_snippets("rs").len(), builtin_snippets("rust").len());
    }

    #[test]
    fn all_builtins_expand_with_zero() {
        for language in ["rust", "python", "javascript", "c", "go", "markdown"] {
            for snippet in builtin_snippets(language) {
                let expanded = snippet.expand();
                assert!(
                    expanded.tabstops.iter().any(|t| t.0 == 0),
                    "{language}/{} missing $0",
                    snippet.trigger
                );
                // No tabstop outside the text.
                let total = expanded.text.chars().count();
                assert!(expanded
                    .tabstops
                    .iter()
                    .all(|(_, start, end)| start <= end && *end <= total));
                // $0 is last in navigation order.
                assert_eq!(expanded.tabstops.last().map(|t| t.0), Some(0));
            }
        }
    }

    #[test]
    fn lookup_by_trigger_and_prefix() {
        let snippets = builtin_snippets("rust");
        let found = find_snippet(&snippets, "println").unwrap();
        assert_eq!(found.name, "println!");
        assert!(find_snippet(&snippets, "nonexistent").is_none());
        let with_f = snippets_with_prefix(&snippets, "f");
        assert!(with_f.iter().all(|s| s.trigger.starts_with('f')));
        assert!(with_f.len() >= 2);
    }

    #[test]
    fn realistic_rust_expansion() {
        let snippets = builtin_snippets("rust");
        let expanded = find_snippet(&snippets, "for").unwrap().expand();
        assert_eq!(expanded.text, "for item in collection {\n    \n}");
        assert_eq!(expanded.tabstop_numbers(), vec![1, 2, 0]);
    }

    #[test]
    fn mirror_in_builtin_snippet() {
        let snippets = builtin_snippets("c");
        let expanded = find_snippet(&snippets, "for").unwrap().expand();
        // The placeholder `i` appears in all three loop positions.
        assert_eq!(expanded.text.matches('i').count(), 4); // int + 3 uses
        assert!(expanded.text.contains("i < n"));
        assert!(expanded.text.contains("i++"));
    }
}
