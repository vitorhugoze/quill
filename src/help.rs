//! Built-in help: generates the help screen lines from the current
//! keymap, so the documentation never drifts out of sync with the
//! real shortcuts (including those customized in the config file).

use crate::keymap::{action_description, key_name, Keymap};

/// Title and body of a help section.
pub struct HelpSection {
    pub title: &'static str,
    pub lines: Vec<String>,
}

/// Generates all help sections.
pub fn help_sections(keymap: &Keymap) -> Vec<HelpSection> {
    vec![
        HelpSection {
            title: "Welcome to quill",
            lines: vec![
                "quill is a terminal text editor written from scratch in Rust,".to_string(),
                "with no external dependencies. You type directly in the text; the".to_string(),
                "shortcuts below handle the rest. Press Esc or F1 to close this help.".to_string(),
                String::new(),
                "Quick tips:".to_string(),
                "  \u{2022} Ctrl+P opens the file finder (fuzzy search).".to_string(),
                "  \u{2022} Ctrl+Alt+P opens the command palette.".to_string(),
                "  \u{2022} Type ':' for the command line (e.g. :save, :goto 42).".to_string(),
                "  \u{2022} Shift+arrows selects; Ctrl+C/X/V copies, cuts, and pastes.".to_string(),
                "  \u{2022} :spell checks English spelling in the current buffer.".to_string(),
                "  \u{2022} Configuration lives in ~/.config/quill/config.toml".to_string(),
            ],
        },
        HelpSection {
            title: "Keyboard shortcuts",
            lines: shortcut_lines(keymap),
        },
        HelpSection {
            title: "Command line",
            lines: command_lines(),
        },
        HelpSection {
            title: "Configuration",
            lines: vec![
                "File: ~/.config/quill/config.toml (created with :config-create".to_string(),
                "or automatically on the first run with --init-config).".to_string(),
                String::new(),
                "Main options (key = value):".to_string(),
                "  tab_width = 4            tab width".to_string(),
                "  use_spaces = true        indent with spaces".to_string(),
                "  line_numbers = true      line numbers".to_string(),
                "  relative_line_numbers    numbers relative to the cursor".to_string(),
                "  word_wrap = false        visual wrapping of long lines".to_string(),
                "  theme = \"quill-dark\"     color theme".to_string(),
                "  autosave_seconds = 0     autosave (0 = off)".to_string(),
                "  backup = true            create a .bak file when saving".to_string(),
                "  mouse = true             mouse support".to_string(),
                String::new(),
                "In the [keybindings] section, bind keys to actions:".to_string(),
                "  ctrl+b = \"next_buffer\"".to_string(),
            ],
        },
        HelpSection {
            title: "Themes",
            lines: theme_lines(),
        },
    ]
}

fn shortcut_lines(keymap: &Keymap) -> Vec<String> {
    let mut lines = Vec::new();
    // Group by action so descriptions are not repeated.
    let mut by_action: Vec<(String, Vec<String>)> = Vec::new();
    for (key, action) in keymap.bindings_sorted() {
        if let Some(entry) = by_action.iter_mut().find(|(a, _)| *a == action) {
            entry.1.push(key_name(key));
        } else {
            by_action.push((action, vec![key_name(key)]));
        }
    }
    by_action.sort_by(|a, b| a.0.cmp(&b.0));
    for (action, keys) in by_action {
        let desc = action_description(&action);
        lines.push(format!("  {:<28} {}", keys.join(", "), desc));
    }
    lines.push(String::new());
    lines.push("  Arrows/Home/End/PgUp/PgDn    move the cursor".to_string());
    lines.push("  Ctrl+\u{2190}/\u{2192}                     jump between words".to_string());
    lines.push("  Shift+arrows                 select".to_string());
    lines.push("  Esc                          cancel / close window".to_string());
    lines
}

fn command_lines() -> Vec<String> {
    crate::commands::palette_entries()
        .iter()
        .map(|e| format!("  {:<34} {}", e.example, e.description))
        .collect()
}

fn theme_lines() -> Vec<String> {
    let mut lines = vec![
        "Switch with :theme NAME or in the configuration. Available themes:".to_string(),
        String::new(),
    ];
    for theme in crate::theme::builtin_themes() {
        lines.push(format!("  {}", theme.name));
    }
    lines
}

/// All help lines flattened, with titles marked, ready
/// to show in a scrollable window. Returns (text, is_title).
pub fn help_lines(keymap: &Keymap) -> Vec<(String, bool)> {
    let mut out = Vec::new();
    for section in help_sections(keymap) {
        out.push((section.title.to_string(), true));
        out.push((String::new(), false));
        for line in section.lines {
            out.push((line, false));
        }
        out.push((String::new(), false));
    }
    out
}

/// Searches the help: returns the indices of lines containing the term.
pub fn search_help(keymap: &Keymap, term: &str) -> Vec<usize> {
    let term = term.to_lowercase();
    help_lines(keymap)
        .iter()
        .enumerate()
        .filter(|(_, (line, _))| line.to_lowercase().contains(&term))
        .map(|(i, _)| i)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keymap::default_keymap;

    #[test]
    fn help_has_sections_and_shortcuts() {
        let km = default_keymap();
        let sections = help_sections(&km);
        assert!(sections.len() >= 4);
        let lines = help_lines(&km);
        assert!(lines.iter().any(|(l, _)| l.contains("save") || l.contains("Save")));
        assert!(lines.iter().any(|(_, is_title)| *is_title));
    }

    #[test]
    fn search_in_help() {
        let km = default_keymap();
        assert!(!search_help(&km, "theme").is_empty());
        assert!(search_help(&km, "xyzzy-nonexistent").is_empty());
    }
}
