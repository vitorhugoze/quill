//! Configuration for the quill editor.
//!
//! The format is a simple TOML subset: `key = value` lines,
//! `#` comments, `[editor]` and `[keybindings]` sections. The parser never
//! aborts because of a bad line: it collects the errors and
//! continues with default values for what it did not understand, because an editor
//! that will not open because of a typo in the configuration is useless.

use std::path::PathBuf;

/// All user-adjustable options.
#[derive(Clone, Debug, PartialEq)]
pub struct Config {
    pub tab_width: usize,
    pub use_spaces: bool,
    pub line_numbers: bool,
    pub relative_line_numbers: bool,
    pub word_wrap: bool,
    pub theme: String,
    pub autosave_seconds: u64,
    pub backup: bool,
    pub trim_trailing_on_save: bool,
    pub ensure_final_newline: bool,
    pub highlight: bool,
    pub show_whitespace: bool,
    pub scroll_margin: usize,
    pub mouse: bool,
    pub indent_guides: bool,
    pub auto_indent: bool,
    pub auto_close_brackets: bool,
    pub font_size_hint: usize,
    pub keybindings: Vec<(String, String)>,
}

impl Default for Config {
    fn default() -> Config {
        Config {
            tab_width: 4,
            use_spaces: true,
            line_numbers: true,
            relative_line_numbers: false,
            word_wrap: false,
            theme: "quill-dark".to_string(),
            autosave_seconds: 0,
            backup: true,
            trim_trailing_on_save: true,
            ensure_final_newline: true,
            highlight: true,
            show_whitespace: false,
            scroll_margin: 3,
            mouse: true,
            indent_guides: true,
            auto_indent: true,
            auto_close_brackets: true,
            font_size_hint: 13,
            keybindings: Vec::new(),
        }
    }
}

impl Config {
    /// Clamps numeric values to sensible ranges.
    ///
    /// Called after parsing and also available to anyone building the
    /// configuration in code.
    pub fn clamp_values(&mut self) {
        self.tab_width = self.tab_width.clamp(1, 16);
        self.autosave_seconds = self.autosave_seconds.min(3600);
        self.scroll_margin = self.scroll_margin.min(20);
        self.font_size_hint = self.font_size_hint.clamp(6, 72);
        if self.theme.trim().is_empty() {
            self.theme = "quill-dark".to_string();
        }
    }

    /// One-line summary for the status bar / help screen.
    pub fn summary(&self) -> String {
        format!(
            "theme {}, tab {}, {}, wrap {}, autosave {}",
            self.theme,
            self.tab_width,
            if self.use_spaces { "spaces" } else { "tabs" },
            if self.word_wrap { "on" } else { "off" },
            if self.autosave_seconds == 0 {
                "off".to_string()
            } else {
                format!("{}s", self.autosave_seconds)
            }
        )
    }

    /// One level of indentation, per `tab_width` and `use_spaces`.
    pub fn indent_unit(&self) -> String {
        if self.use_spaces {
            " ".repeat(self.tab_width.max(1))
        } else {
            "\t".to_string()
        }
    }
}

/// Parses a boolean in several accepted formats.
fn parse_bool(value: &str) -> Option<bool> {
    match value.trim().trim_matches('"').trim_matches('\'').to_lowercase().as_str() {
        "true" | "yes" | "on" | "1" => Some(true),
        "false" | "no" | "off" | "0" => Some(false),
        _ => None,
    }
}

/// Removes single or double quotes around a value, resolving basic
/// escapes (`\"`, `\\`, `\n`, `\t`) inside double quotes.
fn parse_string(value: &str) -> String {
    let v = value.trim();
    if v.len() >= 2 && v.starts_with('"') && v.ends_with('"') {
        let inner = &v[1..v.len() - 1];
        let mut out = String::with_capacity(inner.len());
        let mut chars = inner.chars();
        while let Some(c) = chars.next() {
            if c == '\\' {
                match chars.next() {
                    Some('n') => out.push('\n'),
                    Some('t') => out.push('\t'),
                    Some(other) => out.push(other),
                    None => out.push('\\'),
                }
            } else {
                out.push(c);
            }
        }
        out
    } else if v.len() >= 2 && v.starts_with('\'') && v.ends_with('\'') {
        v[1..v.len() - 1].to_string()
    } else {
        v.to_string()
    }
}

/// Escapes a string to be written inside double quotes.
fn escape_string(value: &str) -> String {
    let mut out = String::with_capacity(value.len() + 2);
    out.push('"');
    for c in value.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            other => out.push(other),
        }
    }
    out.push('"');
    out
}

/// Removes a `# ...` comment from the end of the line, respecting quotes.
fn strip_comment(line: &str) -> &str {
    let mut in_quotes = false;
    let mut prev = '\0';
    for (i, c) in line.char_indices() {
        match c {
            '"' if prev != '\\' => in_quotes = !in_quotes,
            '#' if !in_quotes => return line[..i].trim_end(),
            _ => {}
        }
        prev = c;
    }
    line.trim_end()
}

/// Canonical name of a key, accepting English aliases.
fn canonical_key(key: &str) -> Option<&'static str> {
    Some(match key.trim().to_lowercase().as_str() {
        "tab_width" | "tabwidth" => "tab_width",
        "use_spaces" | "expand_tab" => "use_spaces",
        "line_numbers" => "line_numbers",
        "relative_line_numbers" => {
            "relative_line_numbers"
        }
        "word_wrap" | "wrap" => "word_wrap",
        "theme" => "theme",
        "autosave_seconds" | "autosave" => "autosave_seconds",
        "backup" => "backup",
        "trim_trailing_on_save" => "trim_trailing_on_save",
        "ensure_final_newline" | "final_newline" => "ensure_final_newline",
        "highlight" | "syntax_highlight" => "highlight",
        "show_whitespace" => "show_whitespace",
        "scroll_margin" => "scroll_margin",
        "mouse" => "mouse",
        "indent_guides" => "indent_guides",
        "auto_indent" => "auto_indent",
        "auto_close_brackets" => {
            "auto_close_brackets"
        }
        "font_size_hint" | "font_size" => "font_size_hint",
        _ => return None,
    })
}

/// Applies an already-canonicalized key/value pair; returns a readable error if any.
fn apply_value(cfg: &mut Config, key: &str, value: &str, line: usize) -> Option<String> {
    let bool_error = |name: &str| {
        Some(format!(
            "line {line}: invalid boolean value for '{name}': '{value}'"
        ))
    };
    macro_rules! bool_field {
        ($field:ident) => {
            match parse_bool(value) {
                Some(v) => cfg.$field = v,
                None => return bool_error(stringify!($field)),
            }
        };
    }
    macro_rules! num_field {
        ($field:ident, $type:ty, $min:expr, $max:expr) => {
            match value.trim().parse::<i64>() {
                Ok(n) => {
                    let clamped = n.clamp($min as i64, $max as i64);
                    cfg.$field = clamped as $type;
                }
                Err(_) => {
                    return Some(format!(
                        "line {line}: invalid number for '{}': '{}'",
                        stringify!($field),
                        value
                    ))
                }
            }
        };
    }
    match key {
        "tab_width" => num_field!(tab_width, usize, 1, 16),
        "autosave_seconds" => num_field!(autosave_seconds, u64, 0, 3600),
        "scroll_margin" => num_field!(scroll_margin, usize, 0, 20),
        "font_size_hint" => num_field!(font_size_hint, usize, 6, 72),
        "use_spaces" => bool_field!(use_spaces),
        "line_numbers" => bool_field!(line_numbers),
        "relative_line_numbers" => bool_field!(relative_line_numbers),
        "word_wrap" => bool_field!(word_wrap),
        "backup" => bool_field!(backup),
        "trim_trailing_on_save" => bool_field!(trim_trailing_on_save),
        "ensure_final_newline" => bool_field!(ensure_final_newline),
        "highlight" => bool_field!(highlight),
        "show_whitespace" => bool_field!(show_whitespace),
        "mouse" => bool_field!(mouse),
        "indent_guides" => bool_field!(indent_guides),
        "auto_indent" => bool_field!(auto_indent),
        "auto_close_brackets" => bool_field!(auto_close_brackets),
        "theme" => {
            let theme_name = parse_string(value);
            if theme_name.trim().is_empty() {
                return Some(format!("line {line}: empty theme name"));
            }
            cfg.theme = theme_name;
        }
        _ => return Some(format!("line {line}: unknown key '{key}'")),
    }
    None
}

/// Recognized sections of the configuration file.
#[derive(Clone, Copy, PartialEq)]
enum Section {
    Editor,
    Keybindings,
    Unknown,
}

/// Parses the configuration text.
///
/// Returns the resulting configuration (starting from the defaults) and the list of
/// errors found. Invalid lines are ignored, never fatal.
pub fn parse_config(text: &str) -> (Config, Vec<String>) {
    let mut cfg = Config::default();
    let mut errors: Vec<String> = Vec::new();
    let mut section = Section::Editor;
    let mut seen_keys: Vec<String> = Vec::new();

    for (index, raw_line) in text.lines().enumerate() {
        let number = index + 1;
        let line = strip_comment(raw_line).trim();
        if line.is_empty() {
            continue;
        }
        if line.starts_with('[') {
            if !line.ends_with(']') || line.len() < 3 {
                errors.push(format!("line {number}: malformed section: '{line}'"));
                section = Section::Unknown;
                continue;
            }
            let name = line[1..line.len() - 1].trim().to_lowercase();
            section = match name.as_str() {
                "editor" | "general" => Section::Editor,
                "keybindings" | "keys" => Section::Keybindings,
                _ => {
                    errors.push(format!("line {number}: unknown section '[{name}]'"));
                    Section::Unknown
                }
            };
            continue;
        }

        let Some(pos) = line.find('=') else {
            errors.push(format!(
                "line {number}: expected 'key = value', found '{line}'"
            ));
            continue;
        };
        let raw_key = line[..pos].trim();
        let value = line[pos + 1..].trim();
        if raw_key.is_empty() || value.is_empty() {
            errors.push(format!("line {number}: empty key or value in '{line}'"));
            continue;
        }

        match section {
            Section::Unknown => {
                errors.push(format!(
                    "line {number}: '{raw_key}' ignored (unknown section)"
                ));
            }
            Section::Keybindings => {
                // Accepts: "ctrl+s" = "save"  or  ctrl+s = save
                let key = parse_string(raw_key);
                let action = parse_string(value);
                if key.is_empty() || action.is_empty() {
                    errors.push(format!("line {number}: incomplete keybinding '{line}'"));
                } else if let Some(existing) =
                    cfg.keybindings.iter_mut().find(|(t, _)| *t == key)
                {
                    existing.1 = action;
                } else {
                    cfg.keybindings.push((key, action));
                }
            }
            Section::Editor => {
                // Standalone keybinding outside the section: keybinding = "ctrl+s:save"
                if raw_key == "keybinding" {
                    let text_value = parse_string(value);
                    match text_value.split_once(':') {
                        Some((key, action))
                            if !key.trim().is_empty() && !action.trim().is_empty() =>
                        {
                            cfg.keybindings
                                .push((key.trim().to_string(), action.trim().to_string()));
                        }
                        _ => errors.push(format!(
                            "line {number}: keybinding must be \"key:action\", found '{text_value}'"
                        )),
                    }
                    continue;
                }
                match canonical_key(raw_key) {
                    Some(canonical) => {
                        if seen_keys.iter().any(|c| c == canonical) {
                            errors.push(format!(
                                "line {number}: key '{canonical}' repeated; last one wins"
                            ));
                        } else {
                            seen_keys.push(canonical.to_string());
                        }
                        if let Some(error) = apply_value(&mut cfg, canonical, value, number) {
                            errors.push(error);
                        }
                    }
                    None => errors.push(format!(
                        "line {number}: unknown key '{raw_key}'"
                    )),
                }
            }
        }
    }

    cfg.clamp_values();
    (cfg, errors)
}

/// Serializes the configuration back to the file format.
///
/// `parse_config(&config_to_string(&cfg))` returns a configuration equal
/// to the original (for values already within the valid ranges).
pub fn config_to_string(cfg: &Config) -> String {
    let mut s = String::new();
    s.push_str("# quill editor configuration\n");
    s.push_str("[editor]\n");
    s.push_str(&format!("tab_width = {}\n", cfg.tab_width));
    s.push_str(&format!("use_spaces = {}\n", cfg.use_spaces));
    s.push_str(&format!("line_numbers = {}\n", cfg.line_numbers));
    s.push_str(&format!(
        "relative_line_numbers = {}\n",
        cfg.relative_line_numbers
    ));
    s.push_str(&format!("word_wrap = {}\n", cfg.word_wrap));
    s.push_str(&format!("theme = {}\n", escape_string(&cfg.theme)));
    s.push_str(&format!("autosave_seconds = {}\n", cfg.autosave_seconds));
    s.push_str(&format!("backup = {}\n", cfg.backup));
    s.push_str(&format!(
        "trim_trailing_on_save = {}\n",
        cfg.trim_trailing_on_save
    ));
    s.push_str(&format!(
        "ensure_final_newline = {}\n",
        cfg.ensure_final_newline
    ));
    s.push_str(&format!("highlight = {}\n", cfg.highlight));
    s.push_str(&format!("show_whitespace = {}\n", cfg.show_whitespace));
    s.push_str(&format!("scroll_margin = {}\n", cfg.scroll_margin));
    s.push_str(&format!("mouse = {}\n", cfg.mouse));
    s.push_str(&format!("indent_guides = {}\n", cfg.indent_guides));
    s.push_str(&format!("auto_indent = {}\n", cfg.auto_indent));
    s.push_str(&format!(
        "auto_close_brackets = {}\n",
        cfg.auto_close_brackets
    ));
    s.push_str(&format!("font_size_hint = {}\n", cfg.font_size_hint));
    s.push_str("\n[keybindings]\n");
    for (key, action) in &cfg.keybindings {
        s.push_str(&format!(
            "{} = {}\n",
            escape_string(key),
            escape_string(action)
        ));
    }
    s
}

/// Default configuration text, with comments, to write on
/// first run. Parsing it returns exactly `Config::default()`.
pub fn default_config_text() -> String {
    let text = r#"# quill editor configuration
# Lines starting with # are comments. Boolean values accept
# true/false, yes/no, on/off. Errors here do not stop the
# editor from opening: the bad line is ignored and a warning is shown.

[editor]
# Width of a tab, in columns (1 to 16).
tab_width = 4
# true: indent with spaces; false: indent with tabs.
use_spaces = true
# Show line numbers in the margin.
line_numbers = true
# Numbers relative to the current line (vim style).
relative_line_numbers = false
# Wrap long lines visually, without changing the file.
word_wrap = false
# Color theme: quill-dark, quill-light, ocean, forest, sunset, mono.
theme = "quill-dark"
# Autosave every N seconds; 0 turns autosave off.
autosave_seconds = 0
# Keep a .bak copy when saving.
backup = true
# Remove trailing spaces at line ends when saving.
trim_trailing_on_save = true
# Ensure a newline at the end of the file.
ensure_final_newline = true
# Colored syntax highlighting.
highlight = true
# Show spaces and tabs as discreet symbols.
show_whitespace = false
# Lines of context kept above/below the cursor when scrolling (0 to 20).
scroll_margin = 3
# Accept mouse clicks and scrolling.
mouse = true
# Vertical lines guiding the indentation.
indent_guides = true
# Keep indentation when opening a new line.
auto_indent = true
# Close parentheses/brackets/braces automatically.
auto_close_brackets = true
# Font size suggested to the terminal (a hint; not every terminal accepts it).
font_size_hint = 13

[keybindings]
# Custom keybindings, one per line: "key" = "action".
# Examples (uncomment to use):
# "ctrl+s" = "save"
# "ctrl+q" = "quit"
# "f5" = "help"
"#;
    text.to_string()
}

/// Configuration file path: `$XDG_CONFIG_HOME/quill/config.toml`
/// or, without XDG, `$HOME/.config/quill/config.toml`.
pub fn config_path() -> Option<PathBuf> {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        let xdg = xdg.trim();
        if !xdg.is_empty() {
            return Some(PathBuf::from(xdg).join("quill").join("config.toml"));
        }
    }
    let home = std::env::var("HOME").ok()?;
    let home = home.trim();
    if home.is_empty() {
        return None;
    }
    Some(
        PathBuf::from(home)
            .join(".config")
            .join("quill")
            .join("config.toml"),
    )
}

/// Configuration directory (the folder containing `config.toml`).
pub fn config_dir() -> Option<PathBuf> {
    config_path().and_then(|p| p.parent().map(|d| d.to_path_buf()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sensible_defaults() {
        let cfg = Config::default();
        assert_eq!(cfg.tab_width, 4);
        assert!(cfg.use_spaces);
        assert!(cfg.line_numbers);
        assert_eq!(cfg.theme, "quill-dark");
        assert_eq!(cfg.autosave_seconds, 0);
        assert!(cfg.keybindings.is_empty());
        assert_eq!(cfg.indent_unit(), "    ");
        assert!(cfg.summary().contains("quill-dark"));
    }

    #[test]
    fn basic_parse_with_comments() {
        let (cfg, errors) = parse_config(
            "# comment\n[editor]\ntab_width = 2 # two spaces\nword_wrap = true\ntheme = \"ocean\"\n",
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(cfg.tab_width, 2);
        assert!(cfg.word_wrap);
        assert_eq!(cfg.theme, "ocean");
        // Whatever was not mentioned keeps the default.
        assert!(cfg.line_numbers);
    }

    #[test]
    fn parse_without_section_and_english_aliases() {
        let (cfg, errors) = parse_config(
            "tabwidth = 8\nexpand_tab = no\ntheme = forest\nwrap = yes\n",
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(cfg.tab_width, 8);
        assert!(!cfg.use_spaces);
        assert_eq!(cfg.theme, "forest");
        assert!(cfg.word_wrap);
        assert_eq!(cfg.indent_unit(), "\t");
    }

    #[test]
    fn varied_booleans() {
        for (text, expected) in [
            ("true", true),
            ("false", false),
            ("yes", true),
            ("no", false),
            ("off", false),
            ("on", true),
            ("false", false),
            ("1", true),
            ("0", false),
            ("\"true\"", true),
        ] {
            let (cfg, errors) = parse_config(&format!("mouse = {text}\n"));
            assert!(errors.is_empty(), "{text}: {errors:?}");
            assert_eq!(cfg.mouse, expected, "{text}");
        }
        let (cfg, errors) = parse_config("mouse = maybe\n");
        assert_eq!(errors.len(), 1);
        assert!(cfg.mouse, "invalid value keeps the default");
    }

    #[test]
    fn numbers_are_clamped() {
        let (cfg, errors) = parse_config(
            "tab_width = 999\nautosave_seconds = -5\nscroll_margin = 500\nfont_size_hint = 2\n",
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(cfg.tab_width, 16);
        assert_eq!(cfg.autosave_seconds, 0);
        assert_eq!(cfg.scroll_margin, 20);
        assert_eq!(cfg.font_size_hint, 6);
        let (cfg, errors) = parse_config("tab_width = four\n");
        assert_eq!(errors.len(), 1);
        assert_eq!(cfg.tab_width, 4);
    }

    #[test]
    fn errors_do_not_abort_the_parse() {
        let (cfg, errors) = parse_config(
            "this is not valid\nmade_up_key = 1\n[bad_section]\nmouse = false\n[editor]\ntab_width = 3\n",
        );
        assert!(errors.len() >= 3, "{errors:?}");
        // The good part after the errors still counts.
        assert_eq!(cfg.tab_width, 3);
        // A line inside an unknown section is ignored.
        assert!(cfg.mouse);
    }

    #[test]
    fn repeated_key_warns_and_last_one_wins() {
        let (cfg, errors) = parse_config("tab_width = 2\ntab_width = 6\n");
        assert_eq!(cfg.tab_width, 6);
        assert_eq!(errors.len(), 1);
        assert!(errors[0].contains("repeated"));
    }

    #[test]
    fn keybindings_section() {
        let (cfg, errors) = parse_config(
            "[keybindings]\n\"ctrl+s\" = \"save_as\"\nctrl+q = quit\n\"ctrl+s\" = \"save\"\n",
        );
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            cfg.keybindings,
            vec![
                ("ctrl+s".to_string(), "save".to_string()),
                ("ctrl+q".to_string(), "quit".to_string()),
            ]
        );
    }

    #[test]
    fn standalone_and_invalid_keybinding() {
        let (cfg, errors) = parse_config("keybinding = \"ctrl+t:cycle_theme\"\n");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(
            cfg.keybindings,
            vec![("ctrl+t".to_string(), "cycle_theme".to_string())]
        );
        let (_, errors) = parse_config("keybinding = \"no-colons-here\"\n");
        assert_eq!(errors.len(), 1);
    }

    #[test]
    fn full_round_trip() {
        let mut cfg = Config {
            tab_width: 2,
            use_spaces: false,
            line_numbers: false,
            relative_line_numbers: true,
            word_wrap: true,
            theme: "sunset".to_string(),
            autosave_seconds: 30,
            backup: false,
            trim_trailing_on_save: false,
            ensure_final_newline: false,
            highlight: false,
            show_whitespace: true,
            scroll_margin: 7,
            mouse: false,
            indent_guides: false,
            auto_indent: false,
            auto_close_brackets: false,
            font_size_hint: 16,
            keybindings: vec![
                ("ctrl+s".to_string(), "save".to_string()),
                ("ctrl+\"x\"".to_string(), "quit".to_string()),
            ],
        };
        let text = config_to_string(&cfg);
        let (read_back, errors) = parse_config(&text);
        assert!(errors.is_empty(), "{errors:?}\n{text}");
        assert_eq!(read_back, cfg);
        cfg.keybindings.clear();
        let (read_back, errors) = parse_config(&config_to_string(&cfg));
        assert!(errors.is_empty());
        assert_eq!(read_back, cfg);
    }

    #[test]
    fn default_text_is_the_default() {
        let (cfg, errors) = parse_config(&default_config_text());
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(cfg, Config::default());
        assert!(default_config_text().contains("[keybindings]"));
    }

    #[test]
    fn hash_inside_quotes_is_not_a_comment() {
        let (cfg, errors) = parse_config("theme = \"theme#1\" # comment\n");
        assert!(errors.is_empty(), "{errors:?}");
        assert_eq!(cfg.theme, "theme#1");
    }

    #[test]
    fn config_path_format() {
        // We do not touch the test process environment variables in
        // parallel; we only check the format when HOME/XDG are set.
        if let Some(path) = config_path() {
            assert!(path.ends_with("quill/config.toml"), "{path:?}");
            let dir = config_dir().unwrap();
            assert!(dir.ends_with("quill"));
        }
    }

    #[test]
    fn manual_clamp_and_empty_theme() {
        let mut cfg = Config {
            tab_width: 0,
            theme: "  ".to_string(),
            font_size_hint: 500,
            ..Config::default()
        };
        cfg.clamp_values();
        assert_eq!(cfg.tab_width, 1);
        assert_eq!(cfg.theme, "quill-dark");
        assert_eq!(cfg.font_size_hint, 72);
    }
}
