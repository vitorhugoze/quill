//! Commands typed on the command line (`:` prefix or palette).
//! The parser is forgiving: it accepts English names, common
//! abbreviations, and arguments with quoted spaces.

/// A parsed command, ready for the application to run.
#[derive(Clone, Debug, PartialEq)]
pub enum Command {
    Save,
    SaveAs(String),
    Quit { force: bool },
    SaveAndQuit,
    Open(String),
    NewBuffer,
    CloseBuffer { force: bool },
    NextBuffer,
    PrevBuffer,
    GotoBuffer(usize),
    GotoLine(usize),
    Find(String),
    Replace { from: String, to: String },
    Grep(String),
    Theme(String),
    SetOption { key: String, value: String },
    ToggleWrap,
    ToggleLineNumbers,
    ToggleHighlight,
    SortLines { descending: bool },
    TrimWhitespace,
    Stats,
    Help,
    Diff,
    SpellCheck,
    Macros,
    Marks,
    Registers,
    SessionSave,
    SessionRestore,
    Reload,
    Encoding(String),
    Eol(String),
    Shell(String),
    ConfigCreate,
    Unknown(String),
    Empty,
}

/// Splits the line into tokens, respecting single and double quotes.
pub fn split_args(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut quote: Option<char> = None;
    let mut escaped = false;
    let mut has_token = false;
    for ch in input.chars() {
        if escaped {
            current.push(ch);
            escaped = false;
            has_token = true;
            continue;
        }
        match quote {
            Some(q) => {
                if ch == q {
                    quote = None;
                } else if ch == '\\' && q == '"' {
                    escaped = true;
                } else {
                    current.push(ch);
                }
            }
            None => match ch {
                '"' | '\'' => {
                    quote = Some(ch);
                    has_token = true;
                }
                '\\' => escaped = true,
                c if c.is_whitespace() => {
                    if has_token || !current.is_empty() {
                        args.push(std::mem::take(&mut current));
                        has_token = false;
                    }
                }
                c => {
                    current.push(c);
                    has_token = true;
                }
            },
        }
    }
    if has_token || !current.is_empty() {
        args.push(current);
    }
    args
}

/// Parses a command line (with or without the leading `:`).
pub fn parse_command(input: &str) -> Command {
    let input = input.trim().trim_start_matches(':').trim();
    if input.is_empty() {
        return Command::Empty;
    }
    // A bare number = go to that line.
    if let Ok(n) = input.parse::<usize>() {
        return Command::GotoLine(n);
    }
    let args = split_args(input);
    let name = args[0].to_lowercase();
    let rest = args[1..].join(" ");
    let arg1 = args.get(1).cloned().unwrap_or_default();

    match name.as_str() {
        "w" | "save" => {
            if rest.is_empty() {
                Command::Save
            } else {
                Command::SaveAs(rest)
            }
        }
        "wa" | "save-as" | "saveas" => Command::SaveAs(rest),
        "q" | "quit" => Command::Quit { force: false },
        "q!" => Command::Quit { force: true },
        "wq" | "x" => Command::SaveAndQuit,
        "e" | "open" => Command::Open(rest),
        "new" => Command::NewBuffer,
        "bd" | "close" => Command::CloseBuffer { force: false },
        "bd!" => Command::CloseBuffer { force: true },
        "bn" | "next" => Command::NextBuffer,
        "bp" | "prev" => Command::PrevBuffer,
        "b" | "buffer" => arg1
            .parse::<usize>()
            .map(Command::GotoBuffer)
            .unwrap_or(Command::Unknown(input.to_string())),
        "goto" | "g" => arg1
            .parse::<usize>()
            .map(Command::GotoLine)
            .unwrap_or(Command::Unknown(input.to_string())),
        "find" => Command::Find(rest),
        "replace" | "s" => {
            // Formats: replace FROM TO  or  replace /from/to/
            if rest.starts_with('/') {
                let parts: Vec<&str> = rest.split('/').collect();
                if parts.len() >= 3 {
                    return Command::Replace {
                        from: parts[1].to_string(),
                        to: parts[2].to_string(),
                    };
                }
            }
            let from = args.get(1).cloned().unwrap_or_default();
            let to = args[2.min(args.len())..].join(" ");
            Command::Replace { from, to }
        }
        "grep" => Command::Grep(rest),
        "theme" => Command::Theme(arg1),
        "set" => {
            // set key=value  or  set key value
            if let Some((k, v)) = arg1.split_once('=') {
                Command::SetOption {
                    key: k.to_string(),
                    value: v.to_string(),
                }
            } else {
                Command::SetOption {
                    key: arg1,
                    value: args[2.min(args.len())..].join(" "),
                }
            }
        }
        "wrap" => Command::ToggleWrap,
        "numbers" => Command::ToggleLineNumbers,
        "highlight" => Command::ToggleHighlight,
        "sort" => Command::SortLines {
            descending: rest.contains("desc") || rest.contains("reverse"),
        },
        "trim" => Command::TrimWhitespace,
        "stats" => Command::Stats,
        "help" | "h" | "?" => Command::Help,
        "diff" => Command::Diff,
        "spell" => Command::SpellCheck,
        "macros" => Command::Macros,
        "marks" => Command::Marks,
        "registers" => Command::Registers,
        "session-save" => Command::SessionSave,
        "session-restore" => Command::SessionRestore,
        "reload" | "e!" => Command::Reload,
        "encoding" => Command::Encoding(arg1),
        "eol" => Command::Eol(arg1),
        "!" | "shell" => Command::Shell(rest),
        "config-create" => Command::ConfigCreate,
        _ => {
            if let Some(shell) = name.strip_prefix('!') {
                let cmd = if shell.is_empty() {
                    rest
                } else {
                    format!("{shell} {rest}").trim().to_string()
                };
                Command::Shell(cmd)
            } else {
                Command::Unknown(input.to_string())
            }
        }
    }
}

/// A command palette entry.
#[derive(Clone, Debug)]
pub struct PaletteEntry {
    pub name: &'static str,
    pub description: &'static str,
    pub example: &'static str,
}

/// All commands offered in the palette, with English descriptions.
pub fn palette_entries() -> Vec<PaletteEntry> {
    vec![
        PaletteEntry { name: "save", description: "Save the current file", example: ":save" },
        PaletteEntry { name: "save-as", description: "Save under another name", example: ":save-as new.txt" },
        PaletteEntry { name: "quit", description: "Quit the editor", example: ":quit" },
        PaletteEntry { name: "open", description: "Open a file", example: ":open src/main.rs" },
        PaletteEntry { name: "new", description: "New empty buffer", example: ":new" },
        PaletteEntry { name: "close", description: "Close the current buffer", example: ":close" },
        PaletteEntry { name: "next", description: "Next buffer", example: ":next" },
        PaletteEntry { name: "prev", description: "Previous buffer", example: ":prev" },
        PaletteEntry { name: "goto", description: "Go to line N", example: ":goto 42" },
        PaletteEntry { name: "find", description: "Find in the current file", example: ":find function" },
        PaletteEntry { name: "replace", description: "Replace all occurrences", example: ":replace /old/new/" },
        PaletteEntry { name: "grep", description: "Search all files in the project", example: ":grep TODO" },
        PaletteEntry { name: "theme", description: "Change the color theme", example: ":theme ocean" },
        PaletteEntry { name: "set", description: "Change an option", example: ":set tab_width=2" },
        PaletteEntry { name: "wrap", description: "Toggle visual line wrapping", example: ":wrap" },
        PaletteEntry { name: "numbers", description: "Toggle line numbers", example: ":numbers" },
        PaletteEntry { name: "sort", description: "Sort the selected lines, or all lines", example: ":sort" },
        PaletteEntry { name: "trim", description: "Remove trailing whitespace from lines", example: ":trim" },
        PaletteEntry { name: "stats", description: "Count words, lines, and characters", example: ":stats" },
        PaletteEntry { name: "diff", description: "Show differences from the saved version", example: ":diff" },
        PaletteEntry { name: "spell", description: "Check English spelling in the buffer", example: ":spell" },
        PaletteEntry { name: "macros", description: "List recorded macros", example: ":macros" },
        PaletteEntry { name: "marks", description: "List marks and bookmarks", example: ":marks" },
        PaletteEntry { name: "registers", description: "List registers", example: ":registers" },
        PaletteEntry { name: "reload", description: "Reload the file from disk", example: ":reload" },
        PaletteEntry { name: "encoding", description: "Change the encoding (utf8, latin1...)", example: ":encoding latin1" },
        PaletteEntry { name: "eol", description: "Change the line ending (lf, crlf)", example: ":eol crlf" },
        PaletteEntry { name: "session-save", description: "Save the session (open files)", example: ":session-save" },
        PaletteEntry { name: "session-restore", description: "Restore the saved session", example: ":session-restore" },
        PaletteEntry { name: "shell", description: "Run a system command", example: ":shell cargo test" },
        PaletteEntry { name: "config-create", description: "Create the default config file", example: ":config-create" },
        PaletteEntry { name: "help", description: "Open the built-in help", example: ":help" },
    ]
}

/// Filters the palette by typed text (fuzzy search on name and description).
pub fn filter_palette(query: &str) -> Vec<PaletteEntry> {
    let entries = palette_entries();
    if query.trim().is_empty() {
        return entries;
    }
    let mut scored: Vec<(i32, PaletteEntry)> = entries
        .into_iter()
        .filter_map(|e| {
            let s1 = crate::fuzzy::fuzzy_score(query, e.name);
            let s2 = crate::fuzzy::fuzzy_score(query, e.description);
            match (s1, s2) {
                (Some(a), Some(b)) => Some((a.max(b - 5), e)),
                (Some(a), None) => Some((a, e)),
                (None, Some(b)) => Some((b - 5, e)),
                (None, None) => None,
            }
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().map(|(_, e)| e).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_commands() {
        assert_eq!(parse_command(":save"), Command::Save);
        assert_eq!(parse_command("w"), Command::Save);
        assert_eq!(
            parse_command(":save-as other name.txt"),
            Command::SaveAs("other name.txt".to_string())
        );
        assert_eq!(parse_command(":q!"), Command::Quit { force: true });
        assert_eq!(parse_command(":wq"), Command::SaveAndQuit);
        assert_eq!(parse_command(":config-create"), Command::ConfigCreate);
        assert_eq!(parse_command(":42"), Command::GotoLine(42));
        assert_eq!(parse_command(":goto 7"), Command::GotoLine(7));
        assert_eq!(parse_command(""), Command::Empty);
        assert_eq!(
            parse_command(":open \"folder with space/file.txt\""),
            Command::Open("folder with space/file.txt".to_string())
        );
    }

    #[test]
    fn replace_and_set() {
        assert_eq!(
            parse_command(":replace /cat/dog/"),
            Command::Replace {
                from: "cat".to_string(),
                to: "dog".to_string()
            }
        );
        assert_eq!(
            parse_command(":replace old new value"),
            Command::Replace {
                from: "old".to_string(),
                to: "new value".to_string()
            }
        );
        assert_eq!(
            parse_command(":set tab_width=2"),
            Command::SetOption {
                key: "tab_width".to_string(),
                value: "2".to_string()
            }
        );
    }

    #[test]
    fn shell_and_unknown() {
        assert_eq!(
            parse_command(":shell cargo test"),
            Command::Shell("cargo test".to_string())
        );
        assert_eq!(
            parse_command(":!ls -la"),
            Command::Shell("ls -la".to_string())
        );
        assert!(matches!(
            parse_command(":xyzabc"),
            Command::Unknown(_)
        ));
    }

    #[test]
    fn split_with_quotes() {
        assert_eq!(
            split_args("open 'a b' c"),
            vec!["open".to_string(), "a b".to_string(), "c".to_string()]
        );
        assert_eq!(split_args(""), Vec::<String>::new());
        assert_eq!(
            split_args("a\\ b"),
            vec!["a b".to_string()]
        );
    }

    #[test]
    fn palette_filters() {
        assert!(!filter_palette("").is_empty());
        let r = filter_palette("save");
        assert!(r.iter().any(|e| e.name == "save"));
        assert!(filter_palette("zzzzqqqq").is_empty());
    }
}
