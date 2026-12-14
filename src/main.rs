//! quill -- a terminal text editor, written from scratch in Rust.
//!
//! No external dependencies at all: terminal handling via ANSI sequences
//! and `stty`, search with a custom pattern engine, custom syntax
//! highlighting, custom themes. See README.md for usage and architecture.

#![allow(dead_code)]

mod app;
mod buffer;
mod clipboard;
mod commands;
mod completion;
mod config;
mod cursor;
mod diff;
mod encoding;
mod fileio;
mod fuzzy;
mod help;
mod highlight;
mod history;
mod indent;
mod keymap;
mod macros;
mod marks;
mod mouse;
mod prompt;
mod registers;
mod render;
mod search;
mod selection;
mod session;
mod snippets;
mod spell;
mod statistics;
mod terminal;
mod theme;
mod unicode_width;
mod workspace;
mod wrap;

use std::path::PathBuf;
use std::process::ExitCode;

const VERSION: &str = env!("CARGO_PKG_VERSION");

fn print_help() {
    println!(
        "quill {VERSION} -- terminal text editor\n\
         \n\
         USAGE:\n\
         \x20   quill [OPTIONS] [FILES...]\n\
         \n\
         OPTIONS:\n\
         \x20   -h, --help          show this help\n\
         \x20   -v, --version       show the version\n\
         \x20       --init-config   create the default config file and exit\n\
         \x20       --restore       restore the previous session (open files)\n\
         \x20       --theme NAME    use the given theme for this run\n\
         \x20   +LINE               open the first file at the given line\n\
         \n\
         EXAMPLES:\n\
         \x20   quill notes.txt\n\
         \x20   quill +42 src/main.rs\n\
         \x20   quill --restore\n\
         \n\
         Inside the editor, press F1 for the full help.\n\
         Configuration: ~/.config/quill/config.toml"
    );
}

struct Args {
    files: Vec<PathBuf>,
    start_line: Option<usize>,
    restore: bool,
    init_config: bool,
    theme: Option<String>,
}

fn parse_args() -> Result<Args, String> {
    let mut args = Args {
        files: Vec::new(),
        start_line: None,
        restore: false,
        init_config: false,
        theme: None,
    };
    let mut iter = std::env::args().skip(1).peekable();
    while let Some(arg) = iter.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                print_help();
                std::process::exit(0);
            }
            "-v" | "--version" => {
                println!("quill {VERSION}");
                std::process::exit(0);
            }
            "--init-config" => args.init_config = true,
            "--restore" => args.restore = true,
            "--theme" => {
                args.theme = Some(
                    iter.next()
                        .ok_or_else(|| "--theme needs a theme name".to_string())?,
                );
            }
            "--" => {
                for rest in iter.by_ref() {
                    args.files.push(PathBuf::from(rest));
                }
            }
            s if s.starts_with('+') && s[1..].chars().all(|c| c.is_ascii_digit()) && s.len() > 1 => {
                args.start_line = s[1..].parse().ok();
            }
            s if s.starts_with('-') && s.len() > 1 => {
                return Err(format!("unknown option: {s} (use --help)"));
            }
            s => args.files.push(PathBuf::from(s)),
        }
    }
    Ok(args)
}

fn init_config() -> Result<PathBuf, String> {
    let path = config::config_path()
        .ok_or_else(|| "could not determine the configuration directory".to_string())?;
    if path.exists() {
        println!("Configuration already exists at {}", path.display());
        return Ok(path);
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    std::fs::write(&path, config::default_config_text()).map_err(|e| e.to_string())?;
    println!("Configuration created at {}", path.display());
    Ok(path)
}

fn load_config() -> (config::Config, Vec<String>) {
    if let Some(path) = config::config_path() {
        if let Ok(text) = std::fs::read_to_string(&path) {
            return config::parse_config(&text);
        }
    }
    (config::Config::default(), Vec::new())
}

fn main() -> ExitCode {
    let args = match parse_args() {
        Ok(a) => a,
        Err(e) => {
            eprintln!("quill: {e}");
            return ExitCode::from(2);
        }
    };

    if args.init_config {
        return match init_config() {
            Ok(_) => ExitCode::SUCCESS,
            Err(e) => {
                eprintln!("quill: {e}");
                ExitCode::from(1)
            }
        };
    }

    if !terminal::is_interactive() {
        eprintln!(
            "quill: an interactive terminal is required for editing.\n\
             Run `quill --help` to see the options."
        );
        return ExitCode::from(1);
    }

    let (mut cfg, config_errors) = load_config();
    if let Some(theme) = &args.theme {
        cfg.theme = theme.clone();
    }

    let mut app = app::App::new(cfg);
    for err in config_errors {
        app.push_startup_message(format!("config: {err}"));
    }

    if args.restore && args.files.is_empty() {
        app.restore_session();
    }
    for file in &args.files {
        app.open_path(file.clone());
    }
    if app.buffer_count() == 0 {
        app.new_buffer();
    }
    if let Some(line) = args.start_line {
        app.goto_line(line);
    }

    match app.run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("quill: {e}");
            ExitCode::from(1)
        }
    }
}
