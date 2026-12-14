//! The editor application: buffer state, event loop, actions,
//! overlay windows (help, palette, file finder, grep,
//! completion), prompts, and composing each screen frame.

use crate::buffer::Document;
use crate::clipboard::Clipboard;
use crate::commands::{filter_palette, parse_command, Command};
use crate::completion::{collect_words, complete, keywords_for, CompletionItem, CompletionKind};
use crate::config::Config;
use crate::cursor::{self, Pos};
use crate::encoding::{Encoding, Eol};
use crate::fileio;
use crate::fuzzy::fuzzy_score;
use crate::highlight::{highlight_line, language_for_path, style_for};
use crate::history::{Edit, History};
use crate::indent;
use crate::keymap::{default_keymap, key_name, Key, Keymap};
use crate::macros::MacroRecorder;
use crate::marks::Marks;
use crate::mouse::{hit_test, is_double_click, HitRegion, MouseButton, MouseEvent, MouseKind};
use crate::prompt::{complete_path, Prompt};
use crate::registers::Registers;
use crate::render::{draw_list, expand_tabs, fit_text, ListItem, ScreenBuffer};
use crate::search::{find_all, Match, SearchOptions};
use crate::selection::Selection;
use crate::session::{self, SessionState};
use crate::snippets::{builtin_snippets, expand as expand_snippet, find_snippet};
use crate::spell::SpellChecker;
use crate::statistics::{compute_stats, format_stats};
use crate::terminal::{terminal_size, InputEvent, InputReader, RawTerminal, TermSize};
use crate::theme::{theme_by_name, Color, Style, Theme};
use crate::unicode_width::{char_width, str_width};
use crate::workspace;
use std::io::{self, Write};
use std::path::PathBuf;
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

/// Complete state of an open buffer.
pub struct BufferState {
    pub doc: Document,
    pub path: Option<PathBuf>,
    pub name: String,
    pub cursor: Pos,
    pub goal_col: usize,
    pub selection: Option<Selection>,
    pub history: History,
    pub scroll_line: usize,
    pub scroll_col: usize,
    pub language: String,
    pub encoding: Encoding,
    pub eol: Eol,
    pub readonly: bool,
    pub saved_lines: Vec<String>,
    pub disk_mtime: Option<SystemTime>,
    pub warned_disk_change: bool,
    /// Remaining snippet tab stops: (start, end) as Pos.
    pub snippet_stops: Vec<(Pos, Pos)>,
}

impl BufferState {
    fn new_empty(number: usize) -> Self {
        let mut history = History::new();
        history.mark_saved();
        BufferState {
            doc: Document::new(),
            path: None,
            name: format!("untitled-{number}"),
            cursor: Pos::zero(),
            goal_col: 0,
            selection: None,
            history,
            scroll_line: 0,
            scroll_col: 0,
            language: "text".to_string(),
            encoding: Encoding::Utf8,
            eol: Eol::Lf,
            readonly: false,
            saved_lines: vec![String::new()],
            disk_mtime: None,
            warned_disk_change: false,
            snippet_stops: Vec::new(),
        }
    }

    pub fn is_dirty(&self) -> bool {
        !self.history.is_at_saved_state()
    }

    pub fn title(&self) -> String {
        let dirty = if self.is_dirty() { "● " } else { "" };
        format!("{dirty}{}", self.name)
    }

    fn clamp_cursor(&mut self) {
        self.cursor = cursor::clamp_pos(self.cursor, self.doc.lines());
    }
}

/// What the current prompt is for.
#[derive(Clone, Debug, PartialEq)]
enum PromptKind {
    Command,
    Find,
    ReplaceFrom,
    ReplaceTo { from: String },
    OpenFile,
    SaveAs,
    GotoLine,
    Grep,
    RenameSymbol { old: String },
    Shell,
}

/// Windows overlaid on the text.
enum Overlay {
    Help { scroll: usize },
    Palette { query: Prompt, selected: usize },
    Finder { query: Prompt, files: Vec<PathBuf>, selected: usize },
    GrepResults { hits: Vec<workspace::GrepHit>, selected: usize, term: String },
    BufferList { selected: usize },
    Completion { items: Vec<CompletionItem>, selected: usize, start: Pos },
    TextView { title: String, lines: Vec<String>, scroll: usize },
    ChoiceList { title: String, items: Vec<String>, selected: usize, kind: ChoiceKind },
}

#[derive(Clone, Copy, PartialEq)]
enum ChoiceKind {
    Themes,
    Macros,
    Marks,
    Registers,
    Spell,
    Recent,
}

/// Pending confirmation (y/n).
enum Confirm {
    QuitWithUnsaved,
    CloseBufferWithUnsaved,
    ReloadDiscard,
}

/// Split screen: shows a second buffer.
#[derive(Clone, Copy, PartialEq)]
enum Split {
    None,
    Horizontal,
    Vertical,
}

pub struct App {
    buffers: Vec<BufferState>,
    active: usize,
    split: Split,
    split_buffer: usize,
    config: Config,
    theme: Theme,
    keymap: Keymap,
    clipboard: Clipboard,
    registers: Registers,
    marks: Marks,
    macros: MacroRecorder,
    spell: SpellChecker,
    prompt: Option<(PromptKind, Prompt)>,
    overlay: Option<Overlay>,
    confirm: Option<Confirm>,
    message: String,
    message_at: Instant,
    startup_messages: Vec<String>,
    search_pattern: String,
    search_options: SearchOptions,
    search_matches: Vec<Match>,
    should_quit: bool,
    root: PathBuf,
    recent: Vec<String>,
    prompt_histories: Vec<(String, Vec<String>)>,
    size: TermSize,
    prev_frame: Option<ScreenBuffer>,
    tab_regions: Vec<HitRegion>,
    last_click: Option<(MouseEvent, Instant)>,
    last_autosave: Instant,
    playing_macro: bool,
    untitled_counter: usize,
    find_history: Vec<String>,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

impl App {
    pub fn new(config: Config) -> App {
        let theme = theme_by_name(&config.theme).unwrap_or_else(crate::theme::default_theme);
        let mut keymap = default_keymap();
        let key_errors = keymap.apply_overrides(&config.keybindings);
        let root = workspace::find_project_root(
            &std::env::current_dir().unwrap_or_else(|_| PathBuf::from(".")),
        );
        let session = session::load_session();
        let mut app = App {
            buffers: Vec::new(),
            active: 0,
            split: Split::None,
            split_buffer: 0,
            config,
            theme,
            keymap,
            clipboard: Clipboard::new(),
            registers: Registers::new(),
            marks: Marks::new(),
            macros: MacroRecorder::new(),
            spell: SpellChecker::new(),
            prompt: None,
            overlay: None,
            confirm: None,
            message: String::new(),
            message_at: Instant::now(),
            startup_messages: Vec::new(),
            search_pattern: String::new(),
            search_options: SearchOptions::default(),
            search_matches: Vec::new(),
            should_quit: false,
            root,
            recent: session.recent_files,
            prompt_histories: Vec::new(),
            size: terminal_size(),
            prev_frame: None,
            tab_regions: Vec::new(),
            last_click: None,
            last_autosave: Instant::now(),
            playing_macro: false,
            untitled_counter: 0,
            find_history: Vec::new(),
        };
        for e in key_errors {
            app.push_startup_message(format!("keybindings: {e}"));
        }
        app
    }

    pub fn push_startup_message(&mut self, msg: String) {
        self.startup_messages.push(msg);
    }

    pub fn buffer_count(&self) -> usize {
        self.buffers.len()
    }

    fn buf(&self) -> &BufferState {
        &self.buffers[self.active]
    }

    fn buf_mut(&mut self) -> &mut BufferState {
        &mut self.buffers[self.active]
    }

    fn set_message(&mut self, msg: impl Into<String>) {
        self.message = msg.into();
        self.message_at = Instant::now();
    }

    // -----------------------------------------------------------------
    // Opening, saving, session
    // -----------------------------------------------------------------

    pub fn new_buffer(&mut self) {
        self.untitled_counter += 1;
        self.buffers.push(BufferState::new_empty(self.untitled_counter));
        self.active = self.buffers.len() - 1;
    }

    pub fn open_path(&mut self, path: PathBuf) {
        let path = fileio::expand_tilde(&path.to_string_lossy());
        // Already open? Just switch to it.
        if let Some(i) = self.buffers.iter().position(|b| b.path.as_deref() == Some(path.as_path())) {
            self.active = i;
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.to_string_lossy().into_owned());
        let language = language_for_path(&path.to_string_lossy()).to_string();
        let mut buffer = BufferState::new_empty(0);
        buffer.name = name;
        buffer.language = language;
        if path.exists() {
            match fileio::load_file(&path) {
                Ok(loaded) => {
                    buffer.doc = Document::from_text(&loaded.text);
                    buffer.encoding = loaded.encoding;
                    buffer.eol = loaded.eol;
                    buffer.readonly = loaded.readonly;
                    buffer.saved_lines = buffer.doc.lines().to_vec();
                    buffer.disk_mtime = fileio::file_modified_time(&path);
                    if loaded.size_bytes > 5_000_000 {
                        self.set_message(format!(
                            "large file ({}); syntax highlighting may be slow",
                            fileio::human_size(loaded.size_bytes)
                        ));
                    }
                }
                Err(e) => {
                    self.set_message(format!("could not open {}: {e}", path.display()));
                    return;
                }
            }
        } else {
            self.set_message(format!("new file: {}", path.display()));
        }
        buffer.path = Some(path.clone());
        buffer.history.mark_saved();
        self.buffers.push(buffer);
        self.active = self.buffers.len() - 1;
        session::push_recent(&mut self.recent, &path.to_string_lossy(), 30);
    }

    fn open_at(&mut self, path: PathBuf, line: usize, col: usize) {
        self.open_path(path);
        let b = self.buf_mut();
        b.cursor = Pos::new(line, col);
        b.clamp_cursor();
        b.goal_col = b.cursor.col;
        b.selection = None;
    }

    pub fn goto_line(&mut self, line: usize) {
        if self.buffers.is_empty() {
            return;
        }
        let b = self.buf_mut();
        let target = line.saturating_sub(1).min(b.doc.line_count().saturating_sub(1));
        b.cursor = Pos::new(target, 0);
        b.goal_col = 0;
        b.selection = None;
    }

    fn save_buffer(&mut self, index: usize) -> bool {
        let (path, text, encoding, eol) = {
            let b = &mut self.buffers[index];
            if b.readonly {
                self.set_message("read-only buffer (Ctrl+Alt+L toggles)");
                return false;
            }
            if self.config.trim_trailing_on_save {
                b.doc.trim_trailing_whitespace();
            }
            if self.config.ensure_final_newline {
                b.doc.ensure_final_newline();
            }
            b.clamp_cursor();
            let Some(path) = b.path.clone() else {
                return false;
            };
            (path, b.doc.to_text(b.eol.as_str()), b.encoding, b.eol)
        };
        match fileio::save_file(&path, &text, encoding, eol, self.config.backup) {
            Ok(()) => {
                let b = &mut self.buffers[index];
                b.history.mark_saved();
                b.saved_lines = b.doc.lines().to_vec();
                b.disk_mtime = fileio::file_modified_time(&path);
                b.warned_disk_change = false;
                self.set_message(format!("saved: {}", fileio::shorten_home(&path)));
                true
            }
            Err(e) => {
                self.set_message(format!("error saving: {e}"));
                false
            }
        }
    }

    fn save_active(&mut self) {
        if self.buf().path.is_none() {
            self.start_prompt(PromptKind::SaveAs, "Save as: ", "");
        } else {
            self.save_buffer(self.active);
        }
    }

    fn save_all(&mut self) {
        let mut saved = 0;
        for i in 0..self.buffers.len() {
            if self.buffers[i].path.is_some() && self.buffers[i].is_dirty() {
                if self.save_buffer(i) {
                    saved += 1;
                }
            }
        }
        self.set_message(format!("{saved} file(s) saved"));
    }

    pub fn restore_session(&mut self) {
        let state = session::load_session();
        for file in &state.open_files {
            let p = PathBuf::from(file);
            if p.exists() {
                self.open_path(p);
            }
        }
        if !self.buffers.is_empty() {
            self.active = state.active_index.min(self.buffers.len() - 1);
            for (file, line, col) in &state.cursors {
                if let Some(b) = self
                    .buffers
                    .iter_mut()
                    .find(|b| b.path.as_ref().map(|p| p.to_string_lossy().into_owned()).as_deref() == Some(file.as_str()))
                {
                    b.cursor = Pos::new(*line, *col);
                    b.clamp_cursor();
                }
            }
            self.set_message("session restored");
        }
    }

    fn save_session(&mut self) {
        let state = SessionState {
            open_files: self
                .buffers
                .iter()
                .filter_map(|b| b.path.as_ref().map(|p| p.to_string_lossy().into_owned()))
                .collect(),
            active_index: self.active,
            cursors: self
                .buffers
                .iter()
                .filter_map(|b| {
                    b.path
                        .as_ref()
                        .map(|p| (p.to_string_lossy().into_owned(), b.cursor.line, b.cursor.col))
                })
                .collect(),
            recent_files: self.recent.clone(),
        };
        match session::save_session(&state) {
            Ok(()) => self.set_message("session saved"),
            Err(e) => self.set_message(format!("error saving session: {e}")),
        }
    }

    fn any_dirty(&self) -> bool {
        self.buffers.iter().any(|b| b.is_dirty())
    }

    // -----------------------------------------------------------------
    // Primitive editing with history
    // -----------------------------------------------------------------

    /// Applies an edit (deletes `removed` at `start`, inserts `inserted`)
    /// recording it in history. Returns the final cursor position.
    fn apply_edit(&mut self, start: Pos, removed: &str, inserted: &str) -> Pos {
        let b = self.buf_mut();
        if !removed.is_empty() {
            let end = cursor::advance(start, removed);
            b.doc.delete_range(start, end);
        }
        let end = if inserted.is_empty() {
            start
        } else {
            b.doc.insert_text(start, inserted)
        };
        b.history.record(
            Edit {
                start,
                removed: removed.to_string(),
                inserted: inserted.to_string(),
            },
            now_ms(),
        );
        b.cursor = end;
        b.goal_col = end.col;
        b.selection = None;
        end
    }

    fn delete_selection(&mut self) -> bool {
        let Some(sel) = self.buf().selection else {
            return false;
        };
        if sel.is_empty() {
            return false;
        }
        let (start, end) = sel.normalized();
        let text = self.buf().doc.text_range(start, end);
        self.apply_edit(start, &text, "");
        true
    }

    fn selected_text(&self) -> Option<String> {
        let sel = self.buf().selection?;
        if sel.is_empty() {
            return None;
        }
        let (start, end) = sel.normalized();
        Some(self.buf().doc.text_range(start, end))
    }

    fn insert_text_at_cursor(&mut self, text: &str) {
        if self.buf().readonly {
            self.set_message("read-only");
            return;
        }
        self.buf_mut().history.begin_group();
        self.delete_selection();
        let pos = self.buf().cursor;
        self.apply_edit(pos, "", text);
        self.buf_mut().history.end_group();
    }

    fn undo(&mut self) {
        let Some(edits) = self.buf_mut().history.undo() else {
            self.set_message("nothing to undo");
            return;
        };
        for edit in edits {
            let b = self.buf_mut();
            if !edit.removed.is_empty() {
                let end = cursor::advance(edit.start, &edit.removed);
                b.doc.delete_range(edit.start, end);
            }
            let end = if edit.inserted.is_empty() {
                edit.start
            } else {
                b.doc.insert_text(edit.start, &edit.inserted)
            };
            b.cursor = end;
            b.goal_col = end.col;
            b.selection = None;
        }
    }

    fn redo(&mut self) {
        let Some(edits) = self.buf_mut().history.redo() else {
            self.set_message("nothing to redo");
            return;
        };
        for edit in edits {
            let b = self.buf_mut();
            if !edit.removed.is_empty() {
                let end = cursor::advance(edit.start, &edit.removed);
                b.doc.delete_range(edit.start, end);
            }
            let end = if edit.inserted.is_empty() {
                edit.start
            } else {
                b.doc.insert_text(edit.start, &edit.inserted)
            };
            b.cursor = end;
            b.goal_col = end.col;
            b.selection = None;
        }
    }

    // -----------------------------------------------------------------
    // Main loop
    // -----------------------------------------------------------------

    pub fn run(&mut self) -> io::Result<()> {
        let mut term = RawTerminal::enter(self.config.mouse)?;
        let (tx, rx) = mpsc::channel::<InputEvent>();
        std::thread::spawn(move || {
            let stdin = io::stdin();
            let mut reader = InputReader::new(stdin.lock());
            loop {
                let ev = reader.read_event();
                let done = ev == InputEvent::Eof;
                if tx.send(ev).is_err() || done {
                    break;
                }
            }
        });

        if let Some(first) = self.startup_messages.first().cloned() {
            self.set_message(first);
        } else if self.buf().path.is_none() && self.buf().doc.is_empty() {
            self.set_message("quill — F1 help · Ctrl+P open file · Ctrl+Alt+P commands · Ctrl+Q quit");
        }

        let mut stdout = io::stdout().lock();
        loop {
            self.size = terminal_size();
            let frame = self.render_frame();
            let ansi = frame.diff_ansi(self.prev_frame.as_ref());
            let (crow, ccol) = self.cursor_screen_pos(&frame);
            write!(stdout, "{ansi}{}", ScreenBuffer::cursor_ansi(crow, ccol))?;
            stdout.flush()?;
            self.prev_frame = Some(frame);

            if self.should_quit {
                break;
            }

            match rx.recv_timeout(Duration::from_millis(250)) {
                Ok(InputEvent::Eof) => break,
                Ok(ev) => self.handle_event(ev),
                Err(mpsc::RecvTimeoutError::Timeout) => self.on_tick(),
                Err(mpsc::RecvTimeoutError::Disconnected) => break,
            }
        }

        term.leave();
        // Save the session silently so --restore works.
        let state = SessionState {
            open_files: self
                .buffers
                .iter()
                .filter_map(|b| b.path.as_ref().map(|p| p.to_string_lossy().into_owned()))
                .collect(),
            active_index: self.active,
            cursors: self
                .buffers
                .iter()
                .filter_map(|b| {
                    b.path
                        .as_ref()
                        .map(|p| (p.to_string_lossy().into_owned(), b.cursor.line, b.cursor.col))
                })
                .collect(),
            recent_files: self.recent.clone(),
        };
        let _ = session::save_session(&state);
        Ok(())
    }

    fn on_tick(&mut self) {
        // Autosave.
        if self.config.autosave_seconds > 0
            && self.last_autosave.elapsed() >= Duration::from_secs(self.config.autosave_seconds)
        {
            self.last_autosave = Instant::now();
            for i in 0..self.buffers.len() {
                if self.buffers[i].path.is_some() && self.buffers[i].is_dirty() {
                    self.save_buffer(i);
                }
            }
        }
        // File changed on disk?
        let b = self.buf_mut();
        if let (Some(path), Some(mtime)) = (&b.path, b.disk_mtime) {
            if !b.warned_disk_change && fileio::has_changed_on_disk(path, mtime) {
                b.warned_disk_change = true;
                let name = b.name.clone();
                self.set_message(format!(
                    "warning: {name} changed on disk (:reload to re-read)"
                ));
            }
        }
    }

    fn handle_event(&mut self, ev: InputEvent) {
        match ev {
            InputEvent::Key(key) => {
                if self.macros.is_recording() && !self.playing_macro {
                    if key != Key::F(9) {
                        self.macros.record(&key_name(key));
                    }
                }
                self.handle_key(key);
            }
            InputEvent::Mouse(m) => self.handle_mouse(m),
            InputEvent::Paste(text) => {
                if self.prompt.is_some() {
                    if let Some((_, p)) = &mut self.prompt {
                        p.insert_str(&text.replace(['\n', '\r'], " "));
                    }
                } else if self.overlay.is_none() {
                    let text = text.replace("\r\n", "\n").replace('\r', "\n");
                    self.insert_text_at_cursor(&text);
                }
            }
            InputEvent::Eof => self.should_quit = true,
        }
    }

    fn handle_key(&mut self, key: Key) {
        if self.confirm.is_some() {
            self.handle_confirm_key(key);
            return;
        }
        if self.prompt.is_some() {
            self.handle_prompt_key(key);
            return;
        }
        if self.overlay.is_some() {
            self.handle_overlay_key(key);
            return;
        }
        // Navigation and direct editing keys.
        match key {
            Key::Char(c) if !c.is_control() => {
                if c == ':' && self.at_line_start_or_empty() {
                    self.start_prompt(PromptKind::Command, ":", "");
                } else {
                    self.type_char(c);
                }
                return;
            }
            Key::Enter => {
                self.type_enter();
                return;
            }
            Key::Backspace => {
                self.backspace(false);
                return;
            }
            Key::Delete => {
                self.delete_forward(false);
                return;
            }
            Key::Alt('\u{7f}') => {
                self.backspace(true);
                return;
            }
            Key::Alt('d') => {
                // Alt+D is duplicate_line in the keymap; Alt+Delete deletes a word.
                // (handled below by the keymap)
            }
            Key::Esc => {
                let b = self.buf_mut();
                b.selection = None;
                b.snippet_stops.clear();
                return;
            }
            _ => {}
        }
        if self.handle_navigation(key) {
            return;
        }
        if let Some(action) = self.keymap.action_for(key).map(|s| s.to_string()) {
            self.run_action(&action);
            return;
        }
        // Additional fixed shortcuts.
        match key {
            Key::Alt('m') => self.toggle_bookmark(),
            Key::Alt('n') => self.goto_bookmark(true),
            Key::Alt('b') => self.goto_bookmark(false),
            Key::Alt('y') => self.yank_pop(),
            Key::Alt('1') | Key::Alt('2') | Key::Alt('3') | Key::Alt('4') | Key::Alt('5')
            | Key::Alt('6') | Key::Alt('7') | Key::Alt('8') | Key::Alt('9') => {
                if let Key::Alt(c) = key {
                    let idx = c as usize - '1' as usize;
                    if idx < self.buffers.len() {
                        self.active = idx;
                    }
                }
            }
            _ => {}
        }
    }

    fn at_line_start_or_empty(&self) -> bool {
        // ':' opens the command line only at the start of an empty line or
        // a line with spaces; in the middle of text it is just a character.
        let b = self.buf();
        let line = b.doc.line(b.cursor.line);
        line.chars().take(b.cursor.col).all(|c| c.is_whitespace())
            && b.cursor.col == cursor::char_len(line)
    }

    fn handle_navigation(&mut self, key: Key) -> bool {
        let page = self.text_area_height().max(1);
        let extend = matches!(
            key,
            Key::ShiftLeft
                | Key::ShiftRight
                | Key::ShiftUp
                | Key::ShiftDown
                | Key::ShiftHome
                | Key::ShiftEnd
        );
        let b = self.buf_mut();
        let lines = b.doc.lines().to_vec();
        let pos = b.cursor;
        let goal = b.goal_col;
        let new_pos = match key {
            Key::Left | Key::ShiftLeft => Some(cursor::move_left(pos, &lines, 1)),
            Key::Right | Key::ShiftRight => Some(cursor::move_right(pos, &lines, 1)),
            Key::Up | Key::ShiftUp => Some(cursor::move_up(pos, &lines, 1, goal)),
            Key::Down | Key::ShiftDown => Some(cursor::move_down(pos, &lines, 1, goal)),
            Key::CtrlLeft => Some(cursor::word_left(pos, &lines)),
            Key::CtrlRight => Some(cursor::word_right(pos, &lines)),
            Key::CtrlUp => Some(cursor::move_up(pos, &lines, 5, goal)),
            Key::CtrlDown => Some(cursor::move_down(pos, &lines, 5, goal)),
            Key::Home | Key::ShiftHome => Some(cursor::smart_home(pos, &lines)),
            Key::End | Key::ShiftEnd => Some(cursor::line_end(pos, &lines)),
            Key::PageUp => Some(cursor::move_up(pos, &lines, page, goal)),
            Key::PageDown => Some(cursor::move_down(pos, &lines, page, goal)),
            _ => None,
        };
        let Some(new_pos) = new_pos else {
            return false;
        };
        if extend {
            match &mut b.selection {
                Some(sel) => sel.extend_to(new_pos),
                None => b.selection = Some(Selection::new(pos)),
            }
            if let Some(sel) = &mut b.selection {
                sel.head = new_pos;
            }
        } else if key == Key::Left && b.selection.map(|s| !s.is_empty()).unwrap_or(false) {
            // Left arrow with a selection: go to its start.
            let start = b.selection.unwrap().start();
            b.selection = None;
            b.cursor = start;
            b.goal_col = start.col;
            return true;
        } else if key == Key::Right && b.selection.map(|s| !s.is_empty()).unwrap_or(false) {
            let end = b.selection.unwrap().end();
            b.selection = None;
            b.cursor = end;
            b.goal_col = end.col;
            return true;
        } else {
            b.selection = None;
        }
        b.cursor = new_pos;
        if !matches!(key, Key::Up | Key::Down | Key::ShiftUp | Key::ShiftDown | Key::PageUp | Key::PageDown) {
            b.goal_col = new_pos.col;
        }
        true
    }

    fn type_char(&mut self, c: char) {
        if self.buf().readonly {
            self.set_message("read-only");
            return;
        }
        // Type over an auto-closed parenthesis/bracket/brace/quote.
        if self.config.auto_close_brackets && matches!(c, ')' | ']' | '}' | '"' | '\'') {
            let b = self.buf();
            if cursor::char_after(b.cursor, b.doc.lines()) == Some(c) && b.selection.is_none() {
                let b = self.buf_mut();
                b.cursor = cursor::move_right(b.cursor, b.doc.lines(), 1);
                b.goal_col = b.cursor.col;
                return;
            }
        }
        let pairs = [('(', ')'), ('[', ']'), ('{', '}'), ('"', '"')];
        if self.config.auto_close_brackets {
            if let Some((_, close)) = pairs.iter().find(|(open, _)| *open == c) {
                // Quotes only auto-close if the next character is not a
                // letter/digit (avoids interfering with apostrophes and strings).
                let next = cursor::char_after(self.buf().cursor, self.buf().doc.lines());
                let ok = c != '"' || next.map(|n| !n.is_alphanumeric()).unwrap_or(true);
                if ok {
                    let pos = self.buf().cursor;
                    self.buf_mut().history.begin_group();
                    self.delete_selection();
                    let text = format!("{c}{close}");
                    self.apply_edit(pos, "", &text);
                    let b = self.buf_mut();
                    b.cursor = Pos::new(pos.line, pos.col + 1);
                    b.goal_col = b.cursor.col;
                    b.history.end_group();
                    return;
                }
            }
        }
        self.insert_text_at_cursor(&c.to_string());
    }

    fn type_enter(&mut self) {
        if self.buf().readonly {
            self.set_message("read-only");
            return;
        }
        let b = self.buf();
        let line_text = b.doc.line(b.cursor.line).to_string();
        let language = b.language.clone();
        let unit = self.indent_unit();
        let before: String = line_text.chars().take(b.cursor.col).collect();
        let after: String = line_text.chars().skip(b.cursor.col).collect();
        let mut indent_str = indent::leading_whitespace(&line_text).to_string();
        if self.config.auto_indent {
            indent_str = indent::auto_indent_for(&before, &language, &unit);
            // Enter between { and } opens a block with an indented middle line.
            if before.trim_end().ends_with('{') && after.trim_start().starts_with('}') {
                let inner = format!("{indent_str}{unit}");
                let text = format!("\n{inner}\n{indent_str}");
                self.buf_mut().history.begin_group();
                self.delete_selection();
                let pos = self.buf().cursor;
                self.apply_edit(pos, "", &text);
                let b = self.buf_mut();
                b.cursor = Pos::new(pos.line + 1, cursor::char_len(&inner));
                b.goal_col = b.cursor.col;
                b.history.end_group();
                return;
            }
        }
        self.insert_text_at_cursor(&format!("\n{indent_str}"));
    }

    fn indent_unit(&self) -> String {
        if self.config.use_spaces {
            " ".repeat(self.config.tab_width.max(1))
        } else {
            "\t".to_string()
        }
    }

    fn backspace(&mut self, word: bool) {
        if self.buf().readonly {
            return;
        }
        if self.delete_selection() {
            return;
        }
        let b = self.buf();
        if b.cursor == Pos::zero() {
            return;
        }
        let start = if word {
            cursor::word_left(b.cursor, b.doc.lines())
        } else if b.cursor.col > 0 {
            // Delete one indentation unit at once if there are only spaces.
            let line = b.doc.line(b.cursor.line);
            let before: String = line.chars().take(b.cursor.col).collect();
            if !before.is_empty() && before.chars().all(|c| c == ' ') && self.config.use_spaces {
                let tab = self.config.tab_width.max(1);
                let remove = ((before.len() - 1) % tab) + 1;
                Pos::new(b.cursor.line, b.cursor.col - remove)
            } else {
                Pos::new(b.cursor.line, b.cursor.col - 1)
            }
        } else {
            cursor::move_left(b.cursor, b.doc.lines(), 1)
        };
        let end = b.cursor;
        let text = b.doc.text_range(start, end);
        self.apply_edit(start, &text, "");
    }

    fn delete_forward(&mut self, word: bool) {
        if self.buf().readonly {
            return;
        }
        if self.delete_selection() {
            return;
        }
        let b = self.buf();
        let end = if word {
            cursor::word_right(b.cursor, b.doc.lines())
        } else {
            cursor::move_right(b.cursor, b.doc.lines(), 1)
        };
        if end == b.cursor {
            return;
        }
        let start = b.cursor;
        let text = b.doc.text_range(start, end);
        self.apply_edit(start, &text, "");
        self.buf_mut().cursor = start;
    }

    // -----------------------------------------------------------------
    // Named actions (keymap / palette)
    // -----------------------------------------------------------------

    fn run_action(&mut self, action: &str) {
        match action {
            "save" => self.save_active(),
            "save_as" => {
                let current = self
                    .buf()
                    .path
                    .as_ref()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                self.start_prompt(PromptKind::SaveAs, "Save as: ", &current);
            }
            "save_all" => self.save_all(),
            "quit" => self.request_quit(),
            "undo" => self.undo(),
            "redo" => self.redo(),
            "find" => {
                let initial = self.selected_text().unwrap_or_else(|| self.search_pattern.clone());
                self.start_prompt(PromptKind::Find, "Find: ", &initial);
            }
            "replace" => self.start_prompt(PromptKind::ReplaceFrom, "Replace: ", ""),
            "next_match" => self.jump_match(true),
            "prev_match" => self.jump_match(false),
            "goto_line" => self.start_prompt(PromptKind::GotoLine, "Go to line: ", ""),
            "open_file" => self.start_prompt(PromptKind::OpenFile, "Open file: ", ""),
            "fuzzy_open" => self.open_finder(),
            "grep" => self.start_prompt(PromptKind::Grep, "Search in files: ", ""),
            "new_buffer" => self.new_buffer(),
            "close_buffer" => self.request_close_buffer(),
            "next_buffer" => {
                if !self.buffers.is_empty() {
                    self.active = (self.active + 1) % self.buffers.len();
                }
            }
            "prev_buffer" => {
                if !self.buffers.is_empty() {
                    self.active = (self.active + self.buffers.len() - 1) % self.buffers.len();
                }
            }
            "buffer_list" => {
                self.overlay = Some(Overlay::BufferList { selected: self.active });
            }
            "copy" => self.copy_selection(false),
            "cut" => self.copy_selection(true),
            "paste" => {
                if let Some(text) = self.clipboard.get() {
                    let text = text.replace("\r\n", "\n").replace('\r', "\n");
                    self.insert_text_at_cursor(&text);
                } else {
                    self.set_message("clipboard is empty");
                }
            }
            "select_all" => {
                let b = self.buf_mut();
                b.selection = Some(Selection {
                    anchor: Pos::zero(),
                    head: b.doc.end_pos(),
                });
                b.cursor = b.doc.end_pos();
            }
            "select_word" => {
                let b = self.buf_mut();
                let (s, e) = cursor::word_bounds(b.cursor, b.doc.lines());
                b.selection = Some(Selection { anchor: s, head: e });
                b.cursor = e;
            }
            "select_line" => {
                let b = self.buf_mut();
                let line = b.cursor.line;
                let end = if line + 1 < b.doc.line_count() {
                    Pos::new(line + 1, 0)
                } else {
                    cursor::line_end(b.cursor, b.doc.lines())
                };
                b.selection = Some(Selection {
                    anchor: Pos::new(line, 0),
                    head: end,
                });
                b.cursor = end;
            }
            "help" => self.overlay = Some(Overlay::Help { scroll: 0 }),
            "command_palette" => {
                self.overlay = Some(Overlay::Palette {
                    query: Prompt::new("Command: "),
                    selected: 0,
                });
            }
            "toggle_wrap" => {
                self.config.word_wrap = !self.config.word_wrap;
                self.set_message(if self.config.word_wrap {
                    "visual line wrap on"
                } else {
                    "visual line wrap off"
                });
            }
            "toggle_line_numbers" => {
                self.config.line_numbers = !self.config.line_numbers;
            }
            "toggle_whitespace" => {
                self.config.show_whitespace = !self.config.show_whitespace;
            }
            "duplicate_line" => self.duplicate_lines(),
            "delete_line" => self.delete_current_line(),
            "move_line_up" => self.move_lines(-1),
            "move_line_down" => self.move_lines(1),
            "comment_toggle" => self.toggle_comment(),
            "complete" => self.open_completion(),
            "diff_view" => self.open_diff(),
            "macro_record" => {
                if self.macros.is_recording() {
                    let events = self.macros.stop();
                    let n = events.len();
                    self.macros.save_macro("last", events);
                    self.set_message(format!("macro recorded ({n} keys) — F10 replays"));
                } else {
                    self.macros.start();
                    self.set_message("recording macro... F9 to stop");
                }
            }
            "macro_play" => self.play_macro(),
            "split_horizontal" => self.toggle_split(Split::Horizontal),
            "split_vertical" => self.toggle_split(Split::Vertical),
            "focus_next_pane" => {
                if self.split != Split::None {
                    std::mem::swap(&mut self.active, &mut self.split_buffer);
                }
            }
            "zoom_in" | "zoom_out" => {
                self.set_message("font size is controlled by your terminal (Ctrl++ / Ctrl+- there)");
            }
            "indent" => self.indent_or_tab(),
            "outdent" => self.outdent(),
            "join_lines" => self.join_line(),
            "sort_lines" => self.sort_selected(false),
            "goto_definition" => self.goto_definition(),
            "rename_symbol" => {
                let (s, e) = cursor::word_bounds(self.buf().cursor, self.buf().doc.lines());
                let old = self.buf().doc.text_range(s, e);
                if old.is_empty() {
                    self.set_message("place the cursor on a name to rename it");
                } else {
                    self.start_prompt(
                        PromptKind::RenameSymbol { old: old.clone() },
                        &format!("Rename '{old}' to: "),
                        &old,
                    );
                }
            }
            "format_document" => self.format_document(),
            "run_command" => self.start_prompt(PromptKind::Shell, "Run: ", ""),
            "reload_file" => self.reload_active(),
            "toggle_readonly" => {
                let b = self.buf_mut();
                b.readonly = !b.readonly;
                let msg = if b.readonly { "read-only" } else { "editing enabled" };
                self.set_message(msg);
            }
            "word_count" => self.open_stats(),
            "cycle_theme" => self.cycle_theme(),
            _ => self.set_message(format!("unknown action: {action}")),
        }
    }

    fn request_quit(&mut self) {
        if self.any_dirty() {
            self.confirm = Some(Confirm::QuitWithUnsaved);
            self.set_message("there are unsaved changes. Quit anyway? (y/n)");
        } else {
            self.should_quit = true;
        }
    }

    fn request_close_buffer(&mut self) {
        if self.buf().is_dirty() {
            self.confirm = Some(Confirm::CloseBufferWithUnsaved);
            self.set_message("buffer has unsaved changes. Close anyway? (y/n)");
        } else {
            self.close_active_buffer();
        }
    }

    fn close_active_buffer(&mut self) {
        if self.buffers.len() <= 1 {
            self.buffers.clear();
            self.new_buffer();
            return;
        }
        self.buffers.remove(self.active);
        if self.active >= self.buffers.len() {
            self.active = self.buffers.len() - 1;
        }
        if self.split_buffer >= self.buffers.len() {
            self.split_buffer = 0;
        }
    }

    fn handle_confirm_key(&mut self, key: Key) {
        let yes = matches!(key, Key::Char('y') | Key::Char('Y') | Key::Enter);
        let confirm = self.confirm.take();
        if !yes {
            self.set_message("cancelled");
            return;
        }
        match confirm {
            Some(Confirm::QuitWithUnsaved) => self.should_quit = true,
            Some(Confirm::CloseBufferWithUnsaved) => self.close_active_buffer(),
            Some(Confirm::ReloadDiscard) => self.reload_active_forced(),
            None => {}
        }
    }

    fn reload_active(&mut self) {
        if self.buf().is_dirty() {
            self.confirm = Some(Confirm::ReloadDiscard);
            self.set_message("discard changes and reload from disk? (y/n)");
        } else {
            self.reload_active_forced();
        }
    }

    fn reload_active_forced(&mut self) {
        let Some(path) = self.buf().path.clone() else {
            self.set_message("buffer has no file");
            return;
        };
        match fileio::load_file(&path) {
            Ok(loaded) => {
                let b = self.buf_mut();
                b.doc = Document::from_text(&loaded.text);
                b.encoding = loaded.encoding;
                b.eol = loaded.eol;
                b.saved_lines = b.doc.lines().to_vec();
                b.disk_mtime = fileio::file_modified_time(&path);
                b.warned_disk_change = false;
                b.history = History::new();
                b.history.mark_saved();
                b.clamp_cursor();
                b.selection = None;
                self.set_message("reloaded from disk");
            }
            Err(e) => self.set_message(format!("error reloading: {e}")),
        }
    }

    fn copy_selection(&mut self, cut: bool) {
        let Some(text) = self.selected_text() else {
            // With no selection, copy/cut the whole line (common convention).
            let b = self.buf();
            let line = b.doc.line(b.cursor.line).to_string();
            self.clipboard.set(&format!("{line}\n"));
            self.registers.push_kill(&format!("{line}\n"));
            if cut {
                self.delete_current_line();
            } else {
                self.set_message("line copied");
            }
            return;
        };
        self.clipboard.set(&text);
        self.registers.push_kill(&text);
        if cut {
            self.delete_selection();
        } else {
            self.set_message("copied");
        }
    }

    fn yank_pop(&mut self) {
        if let Some(text) = self.registers.rotate_kill().map(|s| s.to_string()) {
            self.set_message(format!("kill ring: {} characters", text.chars().count()));
            self.clipboard.set(&text);
        }
    }

    fn duplicate_lines(&mut self) {
        if self.buf().readonly {
            return;
        }
        let (start_line, end_line) = self.selected_line_range();
        let b = self.buf();
        let text: Vec<String> = (start_line..=end_line)
            .map(|i| b.doc.line(i).to_string())
            .collect();
        let insert_at = if end_line + 1 < b.doc.line_count() {
            Pos::new(end_line + 1, 0)
        } else {
            b.doc.end_pos()
        };
        let prefix = if end_line + 1 < b.doc.line_count() { "" } else { "\n" };
        let payload = format!("{prefix}{}\n", text.join("\n"));
        let payload = if end_line + 1 < b.doc.line_count() {
            payload
        } else {
            format!("\n{}", text.join("\n"))
        };
        self.apply_edit(insert_at, "", &payload);
    }

    fn delete_current_line(&mut self) {
        if self.buf().readonly {
            return;
        }
        let (start_line, end_line) = self.selected_line_range();
        let b = self.buf();
        let start = Pos::new(start_line, 0);
        let end = if end_line + 1 < b.doc.line_count() {
            Pos::new(end_line + 1, 0)
        } else {
            b.doc.end_pos()
        };
        let text = b.doc.text_range(start, end);
        self.registers.push_kill(&text);
        self.buf_mut().history.begin_group();
        self.apply_edit(start, &text, "");
        self.buf_mut().history.end_group();
        let b = self.buf_mut();
        b.cursor = Pos::new(start_line.min(b.doc.line_count().saturating_sub(1)), 0);
        b.goal_col = 0;
    }

    fn selected_line_range(&self) -> (usize, usize) {
        let b = self.buf();
        match b.selection {
            Some(sel) if !sel.is_empty() => {
                let (s, e) = sel.normalized();
                let end = if e.col == 0 && e.line > s.line { e.line - 1 } else { e.line };
                (s.line, end)
            }
            _ => (b.cursor.line, b.cursor.line),
        }
    }

    fn move_lines(&mut self, delta: i32) {
        if self.buf().readonly {
            return;
        }
        let (start_line, end_line) = self.selected_line_range();
        let count = self.buf().doc.line_count();
        if delta < 0 && start_line == 0 {
            return;
        }
        if delta > 0 && end_line + 1 >= count {
            return;
        }
        // Implemented as a single edit, so it undoes in one step.
        let b = self.buf();
        let block: Vec<String> = (start_line..=end_line)
            .map(|i| b.doc.line(i).to_string())
            .collect();
        let (range_start, range_end, new_text) = if delta < 0 {
            let other = b.doc.line(start_line - 1).to_string();
            let mut lines = block.clone();
            lines.push(other);
            (
                Pos::new(start_line - 1, 0),
                if end_line + 1 < count {
                    Pos::new(end_line + 1, 0)
                } else {
                    b.doc.end_pos()
                },
                if end_line + 1 < count {
                    format!("{}\n", lines.join("\n"))
                } else {
                    lines.join("\n")
                },
            )
        } else {
            let other = b.doc.line(end_line + 1).to_string();
            let mut lines = vec![other];
            lines.extend(block.clone());
            (
                Pos::new(start_line, 0),
                if end_line + 2 < count {
                    Pos::new(end_line + 2, 0)
                } else {
                    b.doc.end_pos()
                },
                if end_line + 2 < count {
                    format!("{}\n", lines.join("\n"))
                } else {
                    lines.join("\n")
                },
            )
        };
        let old_text = self.buf().doc.text_range(range_start, range_end);
        let cursor_line = (self.buf().cursor.line as i32 + delta).max(0) as usize;
        let cursor_col = self.buf().cursor.col;
        self.apply_edit(range_start, &old_text, &new_text);
        let b = self.buf_mut();
        b.cursor = Pos::new(cursor_line, cursor_col);
        b.clamp_cursor();
    }

    fn toggle_comment(&mut self) {
        if self.buf().readonly {
            return;
        }
        let (start_line, end_line) = self.selected_line_range();
        let language = self.buf().language.clone();
        let mut lines = self.buf().doc.lines().to_vec();
        let commented = indent::toggle_comment(&mut lines, start_line, end_line, &language);
        self.replace_lines_range(start_line, end_line, &lines[start_line..=end_line]);
        self.set_message(if commented { "commented" } else { "uncommented" });
    }

    /// Replaces a range of lines, recording it in history.
    fn replace_lines_range(&mut self, start_line: usize, end_line: usize, new_lines: &[String]) {
        let b = self.buf();
        let start = Pos::new(start_line, 0);
        let end = if end_line + 1 < b.doc.line_count() {
            Pos::new(end_line + 1, 0)
        } else {
            b.doc.end_pos()
        };
        let old = b.doc.text_range(start, end);
        let mut new_text = new_lines.join("\n");
        if end_line + 1 < b.doc.line_count() {
            new_text.push('\n');
        }
        let cursor = b.cursor;
        self.apply_edit(start, &old, &new_text);
        let b = self.buf_mut();
        b.cursor = cursor;
        b.clamp_cursor();
    }

    fn indent_or_tab(&mut self) {
        if self.buf().readonly {
            return;
        }
        // Inside a snippet, Tab jumps to the next tab stop.
        if !self.buf().snippet_stops.is_empty() {
            self.next_snippet_stop();
            return;
        }
        let (start_line, end_line) = self.selected_line_range();
        let has_selection = self.buf().selection.map(|s| !s.is_empty()).unwrap_or(false);
        if has_selection || start_line != end_line {
            let unit = self.indent_unit();
            let mut lines = self.buf().doc.lines().to_vec();
            for line in lines.iter_mut().take(end_line + 1).skip(start_line) {
                if !line.is_empty() {
                    *line = format!("{unit}{line}");
                }
            }
            self.replace_lines_range(start_line, end_line, &lines[start_line..=end_line]);
        } else if self.config.use_spaces {
            let tab = self.config.tab_width.max(1);
            let col = self.buf().cursor.col;
            let spaces = tab - (col % tab);
            self.insert_text_at_cursor(&" ".repeat(spaces));
        } else {
            self.insert_text_at_cursor("\t");
        }
    }

    fn outdent(&mut self) {
        if self.buf().readonly {
            return;
        }
        let (start_line, end_line) = self.selected_line_range();
        let unit = self.indent_unit();
        let mut lines = self.buf().doc.lines().to_vec();
        for line in lines.iter_mut().take(end_line + 1).skip(start_line) {
            if let Some(rest) = line.strip_prefix(&unit) {
                *line = rest.to_string();
            } else {
                let remove = line
                    .chars()
                    .take_while(|c| *c == ' ')
                    .count()
                    .min(self.config.tab_width.max(1));
                *line = line.chars().skip(remove).collect();
            }
        }
        self.replace_lines_range(start_line, end_line, &lines[start_line..=end_line]);
    }

    fn join_line(&mut self) {
        if self.buf().readonly {
            return;
        }
        let b = self.buf();
        let line = b.cursor.line;
        if line + 1 >= b.doc.line_count() {
            return;
        }
        let current = b.doc.line(line).trim_end().to_string();
        let next = b.doc.line(line + 1).trim_start().to_string();
        let joined = if current.is_empty() || next.is_empty() {
            format!("{current}{next}")
        } else {
            format!("{current} {next}")
        };
        self.replace_lines_range(line, line + 1, &[joined]);
        let b = self.buf_mut();
        b.cursor = Pos::new(line, cursor::char_len(&current));
    }

    fn sort_selected(&mut self, descending: bool) {
        if self.buf().readonly {
            return;
        }
        let (start_line, end_line) = match self.buf().selection {
            Some(sel) if !sel.is_empty() => self.selected_line_range(),
            _ => (0, self.buf().doc.line_count().saturating_sub(1)),
        };
        let mut lines: Vec<String> = (start_line..=end_line)
            .map(|i| self.buf().doc.line(i).to_string())
            .collect();
        lines.sort_by(|a, b| a.to_lowercase().cmp(&b.to_lowercase()));
        if descending {
            lines.reverse();
        }
        self.replace_lines_range(start_line, end_line, &lines);
        self.set_message(format!("{} lines sorted", end_line - start_line + 1));
    }

    fn format_document(&mut self) {
        if self.buf().readonly {
            return;
        }
        // Conservative, safe formatting: trims trailing whitespace,
        // normalizes indentation to the configured unit, and ensures a
        // final newline. Does not try to reformat syntax.
        let mut lines = self.buf().doc.lines().to_vec();
        let changed = indent::convert_indentation(
            &mut lines,
            !self.config.use_spaces,
            self.config.tab_width,
        );
        for line in lines.iter_mut() {
            *line = line.trim_end().to_string();
        }
        while lines.last().map(|l| l.is_empty()).unwrap_or(false) && lines.len() > 1 {
            lines.pop();
        }
        lines.push(String::new());
        let last = self.buf().doc.line_count().saturating_sub(1);
        self.replace_lines_range(0, last, &lines);
        self.set_message(format!("document formatted ({changed} lines reindented)"));
    }

    fn toggle_split(&mut self, kind: Split) {
        if self.split == kind {
            self.split = Split::None;
        } else {
            self.split = kind;
            self.split_buffer = if self.buffers.len() > 1 {
                (self.active + 1) % self.buffers.len()
            } else {
                self.active
            };
        }
        self.prev_frame = None;
    }

    fn cycle_theme(&mut self) {
        let themes = crate::theme::builtin_themes();
        let idx = themes.iter().position(|t| t.name == self.theme.name).unwrap_or(0);
        let next = &themes[(idx + 1) % themes.len()];
        self.theme = next.clone();
        self.config.theme = next.name.clone();
        self.prev_frame = None;
        self.set_message(format!("theme: {}", next.name));
    }

    fn toggle_bookmark(&mut self) {
        let name = self.buf().name.clone();
        let line = self.buf().cursor.line;
        let added = self.marks.toggle_bookmark(&name, line);
        self.set_message(if added {
            format!("bookmark on line {}", line + 1)
        } else {
            "bookmark removed".to_string()
        });
    }

    fn goto_bookmark(&mut self, next: bool) {
        let name = self.buf().name.clone();
        let line = self.buf().cursor.line;
        let target = if next {
            self.marks.next_bookmark(&name, line)
        } else {
            self.marks.prev_bookmark(&name, line)
        };
        if let Some(target) = target {
            self.goto_line(target + 1);
        } else {
            self.set_message("no bookmarks in this buffer (Alt+M sets one)");
        }
    }

    fn play_macro(&mut self) {
        let Some(events) = self.macros.get_macro("last").cloned() else {
            self.set_message("no macro recorded (F9 records)");
            return;
        };
        self.playing_macro = true;
        for event in events {
            if let Some(key) = crate::keymap::parse_key_name(&event) {
                self.handle_key(key);
            }
        }
        self.playing_macro = false;
    }

    // -----------------------------------------------------------------
    // Prompts and command line
    // -----------------------------------------------------------------

    fn start_prompt(&mut self, kind: PromptKind, label: &str, initial: &str) {
        let history = match kind {
            PromptKind::Find | PromptKind::ReplaceFrom | PromptKind::Grep => self.find_history.clone(),
            _ => Vec::new(),
        };
        let mut prompt = Prompt::with_history(label, history);
        if !initial.is_empty() {
            prompt.set_text(initial);
        }
        self.prompt = Some((kind, prompt));
    }

    fn handle_prompt_key(&mut self, key: Key) {
        let Some((kind, prompt)) = &mut self.prompt else {
            return;
        };
        match key {
            Key::Esc => {
                self.prompt = None;
                self.set_message("cancelled");
            }
            Key::Enter => {
                let (kind, prompt) = self.prompt.take().unwrap();
                let text = prompt.text().to_string();
                if matches!(kind, PromptKind::Find | PromptKind::ReplaceFrom | PromptKind::Grep)
                    && !text.is_empty()
                {
                    self.find_history.retain(|h| h != &text);
                    self.find_history.push(text.clone());
                    if self.find_history.len() > 50 {
                        self.find_history.remove(0);
                    }
                }
                self.submit_prompt(kind, text);
            }
            Key::Char(c) if !c.is_control() => prompt.insert_char(c),
            Key::Backspace => { prompt.backspace(); }
            Key::Delete => { prompt.delete(); }
            Key::Left => { prompt.move_left(); }
            Key::Right => { prompt.move_right(); }
            Key::Home => { prompt.move_home(); }
            Key::End => { prompt.move_end(); }
            Key::Up => { prompt.history_prev(); }
            Key::Down => { prompt.history_next(); }
            Key::Ctrl('w') => { prompt.delete_word_left(); }
            Key::Ctrl('u') => { prompt.kill_to_start(); }
            Key::Ctrl('k') => { prompt.kill_to_end(); }
            Key::Ctrl('a') => { prompt.move_home(); }
            Key::Ctrl('e') => { prompt.move_end(); }
            Key::Tab => {
                // Complete paths in file prompts.
                if matches!(kind, PromptKind::OpenFile | PromptKind::SaveAs) {
                    let completions = complete_path(prompt.text());
                    if completions.len() == 1 {
                        prompt.set_text(&completions[0]);
                    } else if completions.len() > 1 {
                        let common = crate::completion::common_prefix(&completions);
                        if common.len() > prompt.text().len() {
                            prompt.set_text(&common);
                        }
                        self.set_message(completions.join("  "));
                    }
                }
            }
            _ => {}
        }
    }

    fn submit_prompt(&mut self, kind: PromptKind, text: String) {
        match kind {
            PromptKind::Command => {
                let cmd = parse_command(&text);
                self.execute_command(cmd);
            }
            PromptKind::Find => self.do_find(&text),
            PromptKind::ReplaceFrom => {
                self.start_prompt(
                    PromptKind::ReplaceTo { from: text.clone() },
                    &format!("Replace '{text}' with: "),
                    "",
                );
            }
            PromptKind::ReplaceTo { from } => self.do_replace(&from, &text),
            PromptKind::OpenFile => {
                if !text.trim().is_empty() {
                    self.open_path(PathBuf::from(text.trim()));
                }
            }
            PromptKind::SaveAs => {
                if text.trim().is_empty() {
                    return;
                }
                let path = fileio::expand_tilde(text.trim());
                let b = self.buf_mut();
                b.name = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| text.clone());
                b.language = language_for_path(&path.to_string_lossy()).to_string();
                b.path = Some(path);
                self.save_buffer(self.active);
            }
            PromptKind::GotoLine => {
                if let Ok(n) = text.trim().parse::<usize>() {
                    self.goto_line(n);
                } else {
                    self.set_message("invalid line number");
                }
            }
            PromptKind::Grep => self.do_grep(&text),
            PromptKind::RenameSymbol { old } => {
                if !text.trim().is_empty() && text.trim() != old {
                    self.do_replace_word(&old, text.trim());
                }
            }
            PromptKind::Shell => self.run_shell(&text),
        }
    }

    fn execute_command(&mut self, cmd: Command) {
        match cmd {
            Command::Empty => {}
            Command::Save => self.save_active(),
            Command::SaveAs(path) => {
                self.submit_prompt(PromptKind::SaveAs, path);
            }
            Command::Quit { force } => {
                if force {
                    self.should_quit = true;
                } else {
                    self.request_quit();
                }
            }
            Command::SaveAndQuit => {
                self.save_all();
                if !self.any_dirty() {
                    self.should_quit = true;
                } else {
                    self.set_message("there are still unsaved buffers (unnamed?)");
                }
            }
            Command::Open(path) => {
                if path.is_empty() {
                    self.open_finder();
                } else {
                    self.open_path(PathBuf::from(path));
                }
            }
            Command::NewBuffer => self.new_buffer(),
            Command::CloseBuffer { force } => {
                if force {
                    self.close_active_buffer();
                } else {
                    self.request_close_buffer();
                }
            }
            Command::NextBuffer => self.run_action("next_buffer"),
            Command::PrevBuffer => self.run_action("prev_buffer"),
            Command::GotoBuffer(n) => {
                if n >= 1 && n <= self.buffers.len() {
                    self.active = n - 1;
                } else {
                    self.set_message(format!("buffer {n} does not exist"));
                }
            }
            Command::GotoLine(n) => self.goto_line(n),
            Command::Find(p) => self.do_find(&p),
            Command::Replace { from, to } => self.do_replace(&from, &to),
            Command::Grep(p) => self.do_grep(&p),
            Command::Theme(name) => {
                if name.is_empty() {
                    let items: Vec<String> = crate::theme::builtin_themes()
                        .iter()
                        .map(|t| t.name.clone())
                        .collect();
                    self.overlay = Some(Overlay::ChoiceList {
                        title: "Themes".to_string(),
                        items,
                        selected: 0,
                        kind: ChoiceKind::Themes,
                    });
                } else if let Some(theme) = theme_by_name(&name) {
                    self.config.theme = theme.name.clone();
                    self.theme = theme;
                    self.prev_frame = None;
                    self.set_message(format!("theme: {name}"));
                } else {
                    self.set_message(format!("unknown theme: {name} (:theme lists them)"));
                }
            }
            Command::SetOption { key, value } => self.set_option(&key, &value),
            Command::ToggleWrap => self.run_action("toggle_wrap"),
            Command::ToggleLineNumbers => self.run_action("toggle_line_numbers"),
            Command::ToggleHighlight => {
                self.config.highlight = !self.config.highlight;
                self.prev_frame = None;
            }
            Command::SortLines { descending } => self.sort_selected(descending),
            Command::TrimWhitespace => {
                let last = self.buf().doc.line_count().saturating_sub(1);
                let mut lines = self.buf().doc.lines().to_vec();
                let mut changed = 0;
                for line in lines.iter_mut() {
                    let trimmed = line.trim_end().to_string();
                    if trimmed != *line {
                        changed += 1;
                        *line = trimmed;
                    }
                }
                self.replace_lines_range(0, last, &lines);
                self.set_message(format!("{changed} line(s) trimmed"));
            }
            Command::Stats => self.open_stats(),
            Command::Help => self.overlay = Some(Overlay::Help { scroll: 0 }),
            Command::Diff => self.open_diff(),
            Command::SpellCheck => self.open_spell(),
            Command::Macros => {
                let items = self.macros.list_macros();
                self.overlay = Some(Overlay::ChoiceList {
                    title: "Macros (Enter runs)".to_string(),
                    items: if items.is_empty() {
                        vec!["(no macros — F9 records)".to_string()]
                    } else {
                        items
                    },
                    selected: 0,
                    kind: ChoiceKind::Macros,
                });
            }
            Command::Marks => {
                let mut items: Vec<String> = self
                    .marks
                    .list_marks()
                    .iter()
                    .map(|m| format!("'{} {}:{}:{}", m.name, m.buffer, m.line + 1, m.col + 1))
                    .collect();
                let name = self.buf().name.clone();
                for line in self.marks.bookmarks_in(&name) {
                    items.push(format!("★ {name}:{}", line + 1));
                }
                if items.is_empty() {
                    items.push("(no marks — Alt+M sets a bookmark)".to_string());
                }
                self.overlay = Some(Overlay::ChoiceList {
                    title: "Marks and bookmarks".to_string(),
                    items,
                    selected: 0,
                    kind: ChoiceKind::Marks,
                });
            }
            Command::Registers => {
                let items: Vec<String> = self
                    .registers
                    .list_named()
                    .iter()
                    .map(|(c, size)| format!("\"{c}  ({size} characters)"))
                    .collect();
                self.overlay = Some(Overlay::ChoiceList {
                    title: "Registers".to_string(),
                    items: if items.is_empty() {
                        vec!["(no named registers in use)".to_string()]
                    } else {
                        items
                    },
                    selected: 0,
                    kind: ChoiceKind::Registers,
                });
            }
            Command::SessionSave => self.save_session(),
            Command::SessionRestore => self.restore_session(),
            Command::Reload => self.reload_active(),
            Command::Encoding(name) => {
                if let Some(enc) = Encoding::from_name(&name) {
                    self.buf_mut().encoding = enc;
                    self.set_message(format!(
                        "encoding will be {} when saving",
                        enc.name()
                    ));
                } else {
                    self.set_message("encodings: utf8, utf8-bom, latin1, utf16le, utf16be");
                }
            }
            Command::Eol(name) => {
                if let Some(eol) = Eol::from_name(&name) {
                    self.buf_mut().eol = eol;
                    self.set_message(format!("line ending: {}", eol.name()));
                } else {
                    self.set_message("use :eol lf or :eol crlf");
                }
            }
            Command::ConfigCreate => {
                match crate::config::config_path() {
                    Some(path) if path.exists() => {
                        self.set_message(format!(
                            "configuration already exists at {}",
                            path.display()
                        ));
                    }
                    Some(path) => {
                        let parent_ok = path
                            .parent()
                            .map(|dir| std::fs::create_dir_all(dir).is_ok())
                            .unwrap_or(true);
                        if parent_ok
                            && std::fs::write(&path, crate::config::default_config_text()).is_ok()
                        {
                            self.set_message(format!(
                                "configuration created at {}",
                                path.display()
                            ));
                        } else {
                            self.set_message(format!(
                                "could not create configuration at {}",
                                path.display()
                            ));
                        }
                    }
                    None => {
                        self.set_message("could not determine the configuration directory");
                    }
                }
            }
            Command::Shell(cmd) => self.run_shell(&cmd),
            Command::Unknown(text) => {
                self.set_message(format!("unknown command: {text} (:help)"));
            }
        }
    }

    fn set_option(&mut self, key: &str, value: &str) {
        let value = value.trim().trim_matches('"');
        let parse_bool = |v: &str| match v.to_lowercase().as_str() {
            "true" | "yes" | "1" | "on" => Some(true),
            "false" | "no" | "0" | "off" => Some(false),
            _ => None,
        };
        let mut ok = true;
        match key {
            "tab_width" => match value.parse::<usize>() {
                Ok(n) if (1..=16).contains(&n) => self.config.tab_width = n,
                _ => ok = false,
            },
            "use_spaces" => match parse_bool(value) {
                Some(v) => self.config.use_spaces = v,
                None => ok = false,
            },
            "line_numbers" => match parse_bool(value) {
                Some(v) => self.config.line_numbers = v,
                None => ok = false,
            },
            "relative_line_numbers" => match parse_bool(value) {
                Some(v) => self.config.relative_line_numbers = v,
                None => ok = false,
            },
            "word_wrap" => match parse_bool(value) {
                Some(v) => self.config.word_wrap = v,
                None => ok = false,
            },
            "highlight" => match parse_bool(value) {
                Some(v) => self.config.highlight = v,
                None => ok = false,
            },
            "show_whitespace" => match parse_bool(value) {
                Some(v) => self.config.show_whitespace = v,
                None => ok = false,
            },
            "mouse" => match parse_bool(value) {
                Some(v) => self.config.mouse = v,
                None => ok = false,
            },
            "backup" => match parse_bool(value) {
                Some(v) => self.config.backup = v,
                None => ok = false,
            },
            "autosave_seconds" => match value.parse::<u64>() {
                Ok(n) => self.config.autosave_seconds = n,
                Err(_) => ok = false,
            },
            "scroll_margin" => match value.parse::<usize>() {
                Ok(n) => self.config.scroll_margin = n.min(20),
                Err(_) => ok = false,
            },
            "theme" => {
                if let Some(theme) = theme_by_name(value) {
                    self.config.theme = theme.name.clone();
                    self.theme = theme;
                } else {
                    ok = false;
                }
            }
            _ => ok = false,
        }
        self.prev_frame = None;
        if ok {
            self.set_message(format!("{key} = {value}"));
        } else {
            self.set_message(format!("invalid option or value: {key}={value}"));
        }
    }

    fn run_shell(&mut self, cmd: &str) {
        if cmd.trim().is_empty() {
            return;
        }
        let output = std::process::Command::new("sh")
            .arg("-c")
            .arg(cmd)
            .current_dir(&self.root)
            .output();
        match output {
            Ok(out) => {
                let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
                let err = String::from_utf8_lossy(&out.stderr);
                if !err.trim().is_empty() {
                    if !text.is_empty() {
                        text.push('\n');
                    }
                    text.push_str(&err);
                }
                if text.trim().is_empty() {
                    text = format!("(no output; exit code {})", out.status.code().unwrap_or(-1));
                }
                self.overlay = Some(Overlay::TextView {
                    title: format!("$ {cmd}"),
                    lines: text.lines().map(|l| l.to_string()).collect(),
                    scroll: 0,
                });
            }
            Err(e) => self.set_message(format!("error running command: {e}")),
        }
    }

    // -----------------------------------------------------------------
    // Find, replace, grep, definition
    // -----------------------------------------------------------------

    fn refresh_matches(&mut self) {
        if self.search_pattern.is_empty() {
            self.search_matches.clear();
            return;
        }
        self.search_matches = find_all(
            self.buf().doc.lines(),
            &self.search_pattern,
            &self.search_options,
        );
    }

    fn do_find(&mut self, pattern: &str) {
        if pattern.is_empty() {
            return;
        }
        self.search_pattern = pattern.to_string();
        self.refresh_matches();
        if self.search_matches.is_empty() {
            self.set_message(format!("nothing found for '{pattern}'"));
        } else {
            let total = self.search_matches.len();
            self.jump_match(true);
            self.set_message(format!("{total} occurrence(s) of '{pattern}' — F3 for next"));
        }
    }

    fn jump_match(&mut self, forward: bool) {
        if self.search_matches.is_empty() {
            if !self.search_pattern.is_empty() {
                self.refresh_matches();
            }
            if self.search_matches.is_empty() {
                self.set_message("no active search (Ctrl+F)");
                return;
            }
        }
        let cursor = self.buf().cursor;
        let target = if forward {
            self.search_matches
                .iter()
                .find(|m| (m.line, m.start_col) > (cursor.line, cursor.col))
                .or_else(|| self.search_matches.first())
        } else {
            self.search_matches
                .iter()
                .rev()
                .find(|m| (m.line, m.start_col) < (cursor.line, cursor.col))
                .or_else(|| self.search_matches.last())
        };
        if let Some(m) = target.copied() {
            let b = self.buf_mut();
            b.cursor = Pos::new(m.line, m.start_col);
            b.goal_col = m.start_col;
            b.selection = Some(Selection {
                anchor: Pos::new(m.line, m.start_col),
                head: Pos::new(m.line, m.end_col),
            });
        }
    }

    fn do_replace(&mut self, from: &str, to: &str) {
        if from.is_empty() || self.buf().readonly {
            return;
        }
        let matches = find_all(self.buf().doc.lines(), from, &self.search_options);
        if matches.is_empty() {
            self.set_message(format!("nothing found for '{from}'"));
            return;
        }
        self.buf_mut().history.begin_group();
        // Backwards, so positions do not shift.
        for m in matches.iter().rev() {
            let start = Pos::new(m.line, m.start_col);
            let old = self.buf().doc.text_range(start, Pos::new(m.line, m.end_col));
            self.apply_edit(start, &old, to);
        }
        self.buf_mut().history.end_group();
        self.set_message(format!("{} replacement(s)", matches.len()));
        self.search_pattern = from.to_string();
        self.refresh_matches();
    }

    fn do_replace_word(&mut self, old: &str, new: &str) {
        let options = SearchOptions {
            case_sensitive: true,
            whole_word: true,
            regex_lite: false,
        };
        let matches = find_all(self.buf().doc.lines(), old, &options);
        if matches.is_empty() {
            self.set_message(format!("'{old}' not found"));
            return;
        }
        self.buf_mut().history.begin_group();
        for m in matches.iter().rev() {
            let start = Pos::new(m.line, m.start_col);
            let old_text = self.buf().doc.text_range(start, Pos::new(m.line, m.end_col));
            self.apply_edit(start, &old_text, new);
        }
        self.buf_mut().history.end_group();
        self.set_message(format!("'{old}' -> '{new}': {} occurrence(s) in this file", matches.len()));
    }

    fn do_grep(&mut self, pattern: &str) {
        if pattern.trim().is_empty() {
            return;
        }
        let hits = workspace::grep_files(&self.root, pattern, false, 500);
        if hits.is_empty() {
            self.set_message(format!("nothing found in files for '{pattern}'"));
        } else {
            self.overlay = Some(Overlay::GrepResults {
                hits,
                selected: 0,
                term: pattern.to_string(),
            });
        }
    }

    fn goto_definition(&mut self) {
        let (s, e) = cursor::word_bounds(self.buf().cursor, self.buf().doc.lines());
        let word = self.buf().doc.text_range(s, e);
        if word.is_empty() {
            self.set_message("place the cursor on a name");
            return;
        }
        // Search for definition patterns across the whole project.
        let patterns = [
            format!("fn {word}"),
            format!("def {word}"),
            format!("function {word}"),
            format!("class {word}"),
            format!("struct {word}"),
            format!("enum {word}"),
            format!("trait {word}"),
            format!("impl {word}"),
            format!("const {word}"),
            format!("let {word}"),
            format!("{word} ="),
            format!("{word}:"),
        ];
        for pattern in &patterns {
            let hits = workspace::grep_files(&self.root, pattern, true, 20);
            if let Some(hit) = hits.first() {
                let (path, line, col) = (hit.path.clone(), hit.line.saturating_sub(1), hit.col.saturating_sub(1));
                self.open_at(path, line, col);
                self.set_message(format!("definition of '{word}'"));
                return;
            }
        }
        // Fallback: first occurrence in the file itself.
        let options = SearchOptions {
            case_sensitive: true,
            whole_word: true,
            regex_lite: false,
        };
        let matches = find_all(self.buf().doc.lines(), &word, &options);
        if let Some(m) = matches.first() {
            self.goto_line(m.line + 1);
            self.buf_mut().cursor.col = m.start_col;
        } else {
            self.set_message(format!("definition of '{word}' not found"));
        }
    }

    // -----------------------------------------------------------------
    // Windows: finder, completion, diff, statistics, spelling
    // -----------------------------------------------------------------

    fn open_finder(&mut self) {
        let files = workspace::list_files(&self.root, 12, 5000);
        self.overlay = Some(Overlay::Finder {
            query: Prompt::new("Open: "),
            files,
            selected: 0,
        });
    }

    fn finder_filtered(&self, files: &[PathBuf], query: &str) -> Vec<PathBuf> {
        if query.is_empty() {
            return files.iter().take(200).cloned().collect();
        }
        let mut scored: Vec<(i32, PathBuf)> = files
            .iter()
            .filter_map(|p| {
                let rel = workspace::relative_display(p, &self.root);
                fuzzy_score(query, &rel).map(|s| (s, p.clone()))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0));
        scored.into_iter().take(200).map(|(_, p)| p).collect()
    }

    fn open_completion(&mut self) {
        let b = self.buf();
        let (word_start, _) = cursor::word_bounds(b.cursor, b.doc.lines());
        let prefix = if word_start.line == b.cursor.line && word_start.col <= b.cursor.col {
            b.doc.text_range(word_start, b.cursor)
        } else {
            String::new()
        };
        let mut words: Vec<String> = Vec::new();
        for buffer in &self.buffers {
            words.extend(collect_words(buffer.doc.lines(), 3));
        }
        let keywords = keywords_for(&b.language);
        let mut items = complete(&prefix, &words, &keywords, 12);
        // Snippets whose trigger matches the prefix come first.
        let snippets = builtin_snippets(&b.language);
        let mut snippet_items: Vec<CompletionItem> = snippets
            .iter()
            .filter(|s| s.trigger.starts_with(&prefix) && !prefix.is_empty())
            .map(|s| CompletionItem {
                label: s.trigger.clone(),
                detail: s.name.clone(),
                kind: CompletionKind::Snippet,
            })
            .collect();
        snippet_items.extend(items);
        items = snippet_items;
        items.truncate(14);
        if items.is_empty() {
            self.set_message("no suggestions");
            return;
        }
        self.overlay = Some(Overlay::Completion {
            items,
            selected: 0,
            start: Pos::new(b.cursor.line, word_start.col),
        });
    }

    fn accept_completion(&mut self, item: CompletionItem, start: Pos) {
        let cursor = self.buf().cursor;
        let prefix = self.buf().doc.text_range(start, cursor);
        self.buf_mut().history.begin_group();
        if item.kind == CompletionKind::Snippet {
            let snippets = builtin_snippets(&self.buf().language.clone());
            if let Some(snippet) = find_snippet(&snippets, &item.label) {
                let expanded = expand_snippet(&snippet.body);
                self.apply_edit(start, &prefix, &expanded.text);
                // Convert tab stops (chars from the start) to Pos.
                let mut stops: Vec<(Pos, Pos)> = Vec::new();
                for (_, s, e) in &expanded.tabstops {
                    let text_before: String = expanded.text.chars().take(*s).collect();
                    let text_span: String =
                        expanded.text.chars().skip(*s).take(e - s).collect();
                    let p1 = cursor::advance(start, &text_before);
                    let p2 = cursor::advance(p1, &text_span);
                    stops.push((p1, p2));
                }
                self.buf_mut().snippet_stops = stops;
                self.buf_mut().history.end_group();
                self.next_snippet_stop();
                return;
            }
        }
        self.apply_edit(start, &prefix, &item.label);
        self.buf_mut().history.end_group();
    }

    fn next_snippet_stop(&mut self) {
        let b = self.buf_mut();
        if b.snippet_stops.is_empty() {
            return;
        }
        let (start, end) = b.snippet_stops.remove(0);
        b.cursor = end;
        b.goal_col = end.col;
        b.selection = if start != end {
            Some(Selection {
                anchor: start,
                head: end,
            })
        } else {
            None
        };
    }

    fn open_diff(&mut self) {
        let b = self.buf();
        let name = b.name.clone();
        let text = crate::diff::unified_diff(
            &b.saved_lines,
            b.doc.lines(),
            &format!("{name} (saved)"),
            &format!("{name} (current)"),
            3,
        );
        let lines: Vec<String> = if text.trim().is_empty() {
            vec!["No differences from the saved version.".to_string()]
        } else {
            text.lines().map(|l| l.to_string()).collect()
        };
        self.overlay = Some(Overlay::TextView {
            title: format!("Differences — {name}"),
            lines,
            scroll: 0,
        });
    }

    fn open_stats(&mut self) {
        let stats = compute_stats(self.buf().doc.lines());
        let mut lines: Vec<String> = format_stats(&stats).lines().map(|l| l.to_string()).collect();
        lines.push(String::new());
        lines.push("Most frequent words:".to_string());
        for (word, count) in crate::statistics::word_frequencies(self.buf().doc.lines(), 15) {
            lines.push(format!("  {word:<24} {count}"));
        }
        self.overlay = Some(Overlay::TextView {
            title: format!("Statistics — {}", self.buf().name),
            lines,
            scroll: 0,
        });
    }

    fn open_spell(&mut self) {
        let mut items = Vec::new();
        for (i, line) in self.buf().doc.lines().iter().enumerate() {
            for (start, _end, word) in self.spell.check_line(line) {
                let suggestions = self.spell.suggestions(&word, 3);
                let hint = if suggestions.is_empty() {
                    String::new()
                } else {
                    format!("  -> {}", suggestions.join(", "))
                };
                items.push(format!("{}:{}  {word}{hint}", i + 1, start + 1));
                if items.len() >= 200 {
                    break;
                }
            }
            if items.len() >= 200 {
                break;
            }
        }
        if items.is_empty() {
            self.set_message("no spelling errors found");
            return;
        }
        self.overlay = Some(Overlay::ChoiceList {
            title: "Spelling (Enter jumps to the word)".to_string(),
            items,
            selected: 0,
            kind: ChoiceKind::Spell,
        });
    }

    // -----------------------------------------------------------------
    // Keys inside overlay windows
    // -----------------------------------------------------------------

    fn handle_overlay_key(&mut self, key: Key) {
        // Take the window out so App methods can be called without borrow
        // conflicts; returns whether it stays open.
        let Some(overlay) = self.overlay.take() else {
            return;
        };
        match overlay {
            Overlay::Help { mut scroll } => {
                let total = crate::help::help_lines(&self.keymap).len();
                let page = self.text_area_height().max(1);
                match key {
                    Key::Esc | Key::F(1) | Key::Char('q') => {}
                    Key::Down | Key::Char('j') => {
                        scroll = (scroll + 1).min(total.saturating_sub(1));
                        self.overlay = Some(Overlay::Help { scroll });
                    }
                    Key::Up | Key::Char('k') => {
                        scroll = scroll.saturating_sub(1);
                        self.overlay = Some(Overlay::Help { scroll });
                    }
                    Key::PageDown | Key::Char(' ') => {
                        scroll = (scroll + page).min(total.saturating_sub(1));
                        self.overlay = Some(Overlay::Help { scroll });
                    }
                    Key::PageUp => {
                        scroll = scroll.saturating_sub(page);
                        self.overlay = Some(Overlay::Help { scroll });
                    }
                    Key::Home => self.overlay = Some(Overlay::Help { scroll: 0 }),
                    Key::End => {
                        self.overlay = Some(Overlay::Help {
                            scroll: total.saturating_sub(page),
                        })
                    }
                    _ => self.overlay = Some(Overlay::Help { scroll }),
                }
            }
            Overlay::TextView { title, lines, mut scroll } => {
                let page = self.text_area_height().max(1);
                match key {
                    Key::Esc | Key::Char('q') => {}
                    Key::Down | Key::Char('j') => {
                        scroll = (scroll + 1).min(lines.len().saturating_sub(1));
                        self.overlay = Some(Overlay::TextView { title, lines, scroll });
                    }
                    Key::Up | Key::Char('k') => {
                        scroll = scroll.saturating_sub(1);
                        self.overlay = Some(Overlay::TextView { title, lines, scroll });
                    }
                    Key::PageDown | Key::Char(' ') => {
                        scroll = (scroll + page).min(lines.len().saturating_sub(1));
                        self.overlay = Some(Overlay::TextView { title, lines, scroll });
                    }
                    Key::PageUp => {
                        scroll = scroll.saturating_sub(page);
                        self.overlay = Some(Overlay::TextView { title, lines, scroll });
                    }
                    _ => self.overlay = Some(Overlay::TextView { title, lines, scroll }),
                }
            }
            Overlay::Palette { mut query, mut selected } => {
                let entries = filter_palette(query.text());
                match key {
                    Key::Esc => {}
                    Key::Down => {
                        selected = (selected + 1).min(entries.len().saturating_sub(1));
                        self.overlay = Some(Overlay::Palette { query, selected });
                    }
                    Key::Up => {
                        selected = selected.saturating_sub(1);
                        self.overlay = Some(Overlay::Palette { query, selected });
                    }
                    Key::Enter => {
                        if let Some(entry) = entries.get(selected) {
                            let name = entry.name.to_string();
                            // Commands that take an argument open the prompt
                            // prefilled; the others run directly.
                            let needs_arg = matches!(
                                name.as_str(),
                                "save-as" | "open" | "goto" | "find" | "replace"
                                    | "grep" | "theme" | "set" | "encoding" | "eol" | "shell"
                            );
                            if needs_arg {
                                self.start_prompt(
                                    PromptKind::Command,
                                    ":",
                                    &format!("{name} "),
                                );
                            } else {
                                self.execute_command(parse_command(&name));
                            }
                        }
                    }
                    Key::Char(c) if !c.is_control() => {
                        query.insert_char(c);
                        self.overlay = Some(Overlay::Palette { query, selected: 0 });
                    }
                    Key::Backspace => {
                        query.backspace();
                        self.overlay = Some(Overlay::Palette { query, selected: 0 });
                    }
                    _ => self.overlay = Some(Overlay::Palette { query, selected }),
                }
            }
            Overlay::Finder { mut query, files, mut selected } => {
                let filtered = self.finder_filtered(&files, query.text());
                match key {
                    Key::Esc => {}
                    Key::Down => {
                        selected = (selected + 1).min(filtered.len().saturating_sub(1));
                        self.overlay = Some(Overlay::Finder { query, files, selected });
                    }
                    Key::Up => {
                        selected = selected.saturating_sub(1);
                        self.overlay = Some(Overlay::Finder { query, files, selected });
                    }
                    Key::Enter => {
                        if let Some(path) = filtered.get(selected).cloned() {
                            self.open_path(path);
                        }
                    }
                    Key::Char(c) if !c.is_control() => {
                        query.insert_char(c);
                        self.overlay = Some(Overlay::Finder { query, files, selected: 0 });
                    }
                    Key::Backspace => {
                        query.backspace();
                        self.overlay = Some(Overlay::Finder { query, files, selected: 0 });
                    }
                    _ => self.overlay = Some(Overlay::Finder { query, files, selected }),
                }
            }
            Overlay::GrepResults { hits, mut selected, term } => match key {
                Key::Esc | Key::Char('q') => {}
                Key::Down | Key::Char('j') => {
                    selected = (selected + 1).min(hits.len().saturating_sub(1));
                    self.overlay = Some(Overlay::GrepResults { hits, selected, term });
                }
                Key::Up | Key::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.overlay = Some(Overlay::GrepResults { hits, selected, term });
                }
                Key::Enter => {
                    if let Some(hit) = hits.get(selected) {
                        let (path, line, col) = (hit.path.clone(), hit.line.saturating_sub(1), hit.col.saturating_sub(1));
                        self.open_at(path, line, col);
                        self.search_pattern = term;
                        self.refresh_matches();
                    }
                }
                _ => self.overlay = Some(Overlay::GrepResults { hits, selected, term }),
            },
            Overlay::BufferList { mut selected } => match key {
                Key::Esc | Key::Char('q') => {}
                Key::Down | Key::Char('j') => {
                    selected = (selected + 1).min(self.buffers.len().saturating_sub(1));
                    self.overlay = Some(Overlay::BufferList { selected });
                }
                Key::Up | Key::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.overlay = Some(Overlay::BufferList { selected });
                }
                Key::Enter => {
                    if selected < self.buffers.len() {
                        self.active = selected;
                    }
                }
                _ => self.overlay = Some(Overlay::BufferList { selected }),
            },
            Overlay::Completion { items, mut selected, start } => match key {
                Key::Esc => {}
                Key::Down | Key::Tab => {
                    selected = (selected + 1) % items.len().max(1);
                    self.overlay = Some(Overlay::Completion { items, selected, start });
                }
                Key::Up | Key::BackTab => {
                    selected = (selected + items.len().saturating_sub(1)) % items.len().max(1);
                    self.overlay = Some(Overlay::Completion { items, selected, start });
                }
                Key::Enter => {
                    if let Some(item) = items.get(selected).cloned() {
                        self.accept_completion(item, start);
                    }
                }
                Key::Char(c) if !c.is_control() => {
                    self.type_char(c);
                    self.open_completion();
                }
                Key::Backspace => {
                    self.backspace(false);
                    self.open_completion();
                }
                _ => self.overlay = Some(Overlay::Completion { items, selected, start }),
            },
            Overlay::ChoiceList { title, items, mut selected, kind } => match key {
                Key::Esc | Key::Char('q') => {}
                Key::Down | Key::Char('j') => {
                    selected = (selected + 1).min(items.len().saturating_sub(1));
                    self.overlay = Some(Overlay::ChoiceList { title, items, selected, kind });
                }
                Key::Up | Key::Char('k') => {
                    selected = selected.saturating_sub(1);
                    self.overlay = Some(Overlay::ChoiceList { title, items, selected, kind });
                }
                Key::Enter => {
                    if let Some(item) = items.get(selected).cloned() {
                        match kind {
                            ChoiceKind::Themes => {
                                self.execute_command(Command::Theme(item));
                            }
                            ChoiceKind::Macros => {
                                if let Some(events) = self.macros.get_macro(&item).cloned() {
                                    self.playing_macro = true;
                                    for event in events {
                                        if let Some(k) = crate::keymap::parse_key_name(&event) {
                                            self.handle_key(k);
                                        }
                                    }
                                    self.playing_macro = false;
                                }
                            }
                            ChoiceKind::Spell => {
                                // Format "line:column  word -> suggestions"
                                if let Some((pos, _)) = item.split_once(' ') {
                                    if let Some((l, c)) = pos.split_once(':') {
                                        if let (Ok(l), Ok(c)) =
                                            (l.parse::<usize>(), c.parse::<usize>())
                                        {
                                            self.goto_line(l);
                                            self.buf_mut().cursor.col = c.saturating_sub(1);
                                        }
                                    }
                                }
                            }
                            ChoiceKind::Marks | ChoiceKind::Registers | ChoiceKind::Recent => {}
                        }
                    }
                }
                _ => self.overlay = Some(Overlay::ChoiceList { title, items, selected, kind }),
            },
        }
    }

    // -----------------------------------------------------------------
    // Mouse
    // -----------------------------------------------------------------

    fn handle_mouse(&mut self, ev: MouseEvent) {
        if ev.is_wheel() {
            let delta = ev.wheel_delta();
            let b = self.buf_mut();
            if delta > 0 {
                b.scroll_line = (b.scroll_line + delta as usize)
                    .min(b.doc.line_count().saturating_sub(1));
            } else {
                b.scroll_line = b.scroll_line.saturating_sub((-delta) as usize);
            }
            return;
        }
        if ev.row == 0 && ev.is_click() {
            if let Some(id) = hit_test(&self.tab_regions, ev.col, ev.row) {
                if id < self.buffers.len() {
                    self.active = id;
                }
            }
            return;
        }
        if self.overlay.is_some() || self.prompt.is_some() {
            return;
        }
        if ev.kind == MouseKind::Press && ev.button == MouseButton::Left {
            if let Some(pos) = self.screen_to_pos(ev.col, ev.row) {
                let double = self
                    .last_click
                    .map(|(prev, at)| is_double_click(&prev, &ev, at.elapsed().as_millis() as u64))
                    .unwrap_or(false);
                let b = self.buf_mut();
                b.cursor = pos;
                b.goal_col = pos.col;
                if double {
                    let (s, e) = cursor::word_bounds(pos, b.doc.lines());
                    b.selection = Some(Selection { anchor: s, head: e });
                    b.cursor = e;
                } else {
                    b.selection = Some(Selection::new(pos));
                }
                self.last_click = Some((ev, Instant::now()));
            }
        } else if ev.kind == MouseKind::Drag && ev.button == MouseButton::Left {
            if let Some(pos) = self.screen_to_pos(ev.col, ev.row) {
                let b = self.buf_mut();
                if let Some(sel) = &mut b.selection {
                    sel.head = pos;
                } else {
                    b.selection = Some(Selection {
                        anchor: b.cursor,
                        head: pos,
                    });
                }
                b.cursor = pos;
                b.goal_col = pos.col;
            }
        } else if ev.kind == MouseKind::Release {
            if self.buf().selection.map(|s| s.is_empty()).unwrap_or(false) {
                self.buf_mut().selection = None;
            }
        }
    }

    /// Converts screen coordinates to a position in the active buffer
    /// (accounts for the tab bar, line numbers, and scrolling; no wrap).
    fn screen_to_pos(&self, col: usize, row: usize) -> Option<Pos> {
        let (text_row, text_height, text_col, _text_width) = self.text_geometry();
        if row < text_row || row >= text_row + text_height {
            return None;
        }
        let b = self.buf();
        let line = (b.scroll_line + (row - text_row)).min(b.doc.line_count().saturating_sub(1));
        let gutter = self.gutter_width(b);
        let visual_col = col.saturating_sub(text_col + gutter) + b.scroll_col;
        let line_text = b.doc.line(line);
        let (_, map) = expand_tabs(line_text, self.config.tab_width);
        let char_col = crate::render::visual_to_char_col(&map, visual_col)
            .min(cursor::char_len(line_text));
        Some(Pos::new(line, char_col))
    }

    // -----------------------------------------------------------------
    // Geometry and rendering
    // -----------------------------------------------------------------

    fn gutter_width(&self, b: &BufferState) -> usize {
        if !self.config.line_numbers {
            return 1;
        }
        let digits = format!("{}", b.doc.line_count()).len().max(3);
        digits + 2 // space + bookmark marker
    }

    /// (start row, height, start column, width) of the text area
    /// of the active pane.
    fn text_geometry(&self) -> (usize, usize, usize, usize) {
        let rows = self.size.rows.max(4);
        let cols = self.size.cols.max(10);
        // Row 0: tabs. Last 2: status + prompt/message.
        let area_row = 1;
        let area_height = rows - 3;
        match self.split {
            Split::None => (area_row, area_height, 0, cols),
            Split::Horizontal => (area_row, area_height / 2, 0, cols),
            Split::Vertical => (area_row, area_height, 0, cols / 2),
        }
    }

    fn text_area_height(&self) -> usize {
        self.text_geometry().1
    }

    fn ensure_cursor_visible(&mut self) {
        let (_, height, _, width) = self.text_geometry();
        let margin = self.config.scroll_margin.min(height / 3);
        let tab_width = self.config.tab_width;
        let wrap = self.config.word_wrap;
        let line_numbers = self.config.line_numbers;
        let b = self.buf_mut();
        if b.cursor.line < b.scroll_line + margin && b.scroll_line > 0 {
            b.scroll_line = b.cursor.line.saturating_sub(margin);
        }
        if b.cursor.line >= b.scroll_line + height.saturating_sub(margin) {
            b.scroll_line = b.cursor.line + margin + 1 - height.min(b.cursor.line + margin + 1);
            if b.cursor.line >= b.scroll_line + height {
                b.scroll_line = b.cursor.line + 1 - height;
            }
        }
        if !wrap {
            let gutter = if line_numbers {
                format!("{}", b.doc.line_count()).len().max(3) + 2
            } else {
                1
            };
            let text_width = width.saturating_sub(gutter + 1).max(1);
            let line_text = b.doc.line(b.cursor.line).to_string();
            let (_, map) = expand_tabs(&line_text, tab_width);
            let visual = map.get(b.cursor.col).copied().unwrap_or(0);
            if visual < b.scroll_col {
                b.scroll_col = visual;
            }
            if visual >= b.scroll_col + text_width {
                b.scroll_col = visual + 1 - text_width;
            }
        } else {
            b.scroll_col = 0;
        }
    }

    fn render_frame(&mut self) -> ScreenBuffer {
        self.ensure_cursor_visible();
        let cols = self.size.cols.max(10);
        let rows = self.size.rows.max(4);
        let theme = self.theme.clone();
        let mut frame = ScreenBuffer::new(cols, rows, theme.background);
        self.tab_regions.clear();
        self.render_tabs(&mut frame, &theme);

        let (row, height, col, width) = self.text_geometry();
        self.render_buffer(&mut frame, self.active, row, col, width, height, true);
        if self.split != Split::None && self.split_buffer < self.buffers.len() {
            let (r2, h2, c2, w2) = match self.split {
                Split::Horizontal => (row + height + 1, (rows - 3) - height - 1, 0, cols),
                Split::Vertical => (row, height, width + 1, cols - width - 1),
                Split::None => (0, 0, 0, 0),
            };
            // Separator.
            let sep_style = Style {
                fg: Some(theme.line_number),
                bg: Some(theme.background),
                ..Style::default()
            };
            if self.split == Split::Horizontal {
                frame.fill_rect(0, row + height, cols, 1, '─', sep_style);
            } else if self.split == Split::Vertical {
                for r in row..row + height {
                    frame.set_char(width, r, '│', sep_style);
                }
            }
            if h2 > 0 && w2 > 0 {
                self.render_buffer(&mut frame, self.split_buffer, r2, c2, w2, h2, false);
            }
        }

        self.render_status(&mut frame, &theme);
        self.render_prompt_line(&mut frame, &theme);
        if self.overlay.is_some() {
            self.render_overlay(&mut frame, &theme);
        }
        frame
    }

    fn render_tabs(&mut self, frame: &mut ScreenBuffer, theme: &Theme) {
        let cols = frame.cols;
        let bar_style = Style {
            fg: Some(theme.status_fg),
            bg: Some(theme.status_bg),
            ..Style::default()
        };
        frame.fill_rect(0, 0, cols, 1, ' ', bar_style);
        let mut x = 0usize;
        for (i, b) in self.buffers.iter().enumerate() {
            let label = format!(" {} ", b.title());
            let label = fit_text(&label, 24);
            let w = str_width(&label);
            if x + w > cols {
                break;
            }
            let style = if i == self.active {
                Style {
                    fg: Some(theme.foreground),
                    bg: Some(theme.background),
                    bold: true,
                    ..Style::default()
                }
            } else {
                bar_style
            };
            frame.set_text(x, 0, &label, style);
            self.tab_regions.push(HitRegion::new(0, x, x + w, i));
            x += w;
        }
        // Macro recording indicator.
        if self.macros.is_recording() {
            let label = " ● REC ";
            let style = Style {
                fg: Some(Color { r: 255, g: 80, b: 80 }),
                bg: Some(theme.status_bg),
                bold: true,
                ..Style::default()
            };
            frame.set_text(cols.saturating_sub(label.len()), 0, label, style);
        }
    }

    fn render_buffer(
        &self,
        frame: &mut ScreenBuffer,
        index: usize,
        row: usize,
        col: usize,
        width: usize,
        height: usize,
        is_active: bool,
    ) {
        let theme = &self.theme;
        let b = &self.buffers[index];
        let gutter = self.gutter_width(b);
        let text_width = width.saturating_sub(gutter + 1).max(1);
        let base_style = Style {
            fg: Some(theme.foreground),
            bg: Some(theme.background),
            ..Style::default()
        };
        let bookmarks = self.marks.bookmarks_in(&b.name);
        let bracket_pair = if is_active {
            indent::bracket_at_or_near(b.doc.lines(), (b.cursor.line, b.cursor.col))
        } else {
            None
        };

        // Block comment state: approximated by scanning up to 500
        // lines before the visible area.
        let mut in_block = false;
        if self.config.highlight {
            let start = b.scroll_line.saturating_sub(500);
            for i in start..b.scroll_line.min(b.doc.line_count()) {
                let _ = highlight_line(b.doc.line(i), &b.language, &mut in_block);
            }
        }

        // Visual lines: without wrap, one per file line; with wrap,
        // long lines take several segments (start/end in chars).
        let mut visual_rows: Vec<(usize, usize, usize, bool)> = Vec::new();
        if self.config.word_wrap {
            let mut li = b.scroll_line;
            while visual_rows.len() < height && li < b.doc.line_count() {
                let segments = crate::wrap::wrap_offsets(
                    b.doc.line(li),
                    text_width,
                    self.config.tab_width,
                );
                if segments.is_empty() {
                    visual_rows.push((li, 0, 0, true));
                } else {
                    for (i, (seg_start, seg_end)) in segments.into_iter().enumerate() {
                        if visual_rows.len() >= height {
                            break;
                        }
                        visual_rows.push((li, seg_start, seg_end, i == 0));
                    }
                }
                li += 1;
            }
        } else {
            for i in 0..height {
                visual_rows.push((b.scroll_line + i, 0, usize::MAX, true));
            }
        }
        let mut span_cache: std::collections::HashMap<usize, Vec<crate::highlight::Span>> =
            std::collections::HashMap::new();

        for screen_row in 0..height {
            let y = row + screen_row;
            let (line_idx, seg_start, seg_end, seg_first) = visual_rows
                .get(screen_row)
                .copied()
                .unwrap_or((usize::MAX, 0, 0, true));
            frame.fill_rect(col, y, width, 1, ' ', base_style);
            if line_idx >= b.doc.line_count() {
                // Lines past the end of the file.
                let style = Style {
                    fg: Some(theme.line_number),
                    bg: Some(theme.background),
                    dim: true,
                    ..Style::default()
                };
                frame.set_char(col + gutter.saturating_sub(2), y, '~', style);
                continue;
            }
            let is_current = is_active && line_idx == b.cursor.line;
            if is_current {
                frame.paint_bg(col, y, width, theme.current_line_bg);
            }
            // Line number and bookmark marker (only on the 1st segment).
            if self.config.line_numbers && seg_first {
                let number = if self.config.relative_line_numbers && !is_current {
                    (line_idx as i64 - b.cursor.line as i64).unsigned_abs() as usize
                } else {
                    line_idx + 1
                };
                let num_text = format!("{number:>width$}", width = gutter - 2);
                let num_style = Style {
                    fg: Some(if is_current {
                        theme.foreground
                    } else {
                        theme.line_number
                    }),
                    bg: Some(if is_current {
                        theme.current_line_bg
                    } else {
                        theme.background
                    }),
                    bold: is_current,
                    ..Style::default()
                };
                frame.set_text(col, y, &num_text, num_style);
                if seg_first && bookmarks.contains(&line_idx) {
                    let star = Style {
                        fg: Some(Color { r: 240, g: 200, b: 80 }),
                        bg: num_style.bg,
                        ..Style::default()
                    };
                    frame.set_char(col + gutter - 2, y, '★', star);
                }
            }

            let line_text = b.doc.line(line_idx);
            let (expanded, map) = expand_tabs(line_text, self.config.tab_width);
            let spans = if self.config.highlight {
                span_cache
                    .entry(line_idx)
                    .or_insert_with(|| highlight_line(line_text, &b.language, &mut in_block))
                    .clone()
            } else {
                Vec::new()
            };
            // Visual offset: horizontal scroll or segment start.
            let visual_offset = if self.config.word_wrap {
                map.get(seg_start).copied().unwrap_or(0)
            } else {
                b.scroll_col
            };
            // Indentation guide.
            if self.config.indent_guides {
                let indent_cols = indent::indent_level(line_text, self.config.tab_width);
                let mut guide_col = self.config.tab_width;
                while guide_col < indent_cols {
                    let gx = col + gutter + guide_col - visual_offset.min(guide_col);
                    if guide_col >= visual_offset && gx < col + gutter + text_width {
                        let style = Style {
                            fg: Some(theme.line_number),
                            bg: Some(if is_current {
                                theme.current_line_bg
                            } else {
                                theme.background
                            }),
                            dim: true,
                            ..Style::default()
                        };
                        frame.set_char(gx, y, '┊', style);
                    }
                    guide_col += self.config.tab_width.max(1);
                }
            }

            // Draw character by character to apply styles,
            // selection, search, and visible whitespace.
            let mut visual = 0usize;
            for (char_idx, ch) in line_text.chars().enumerate() {
                if char_idx < seg_start {
                    continue;
                }
                if char_idx >= seg_end {
                    break;
                }
                let char_visual = map.get(char_idx).copied().unwrap_or(visual);
                let next_visual = map.get(char_idx + 1).copied().unwrap_or(char_visual + 1);
                visual = next_visual;
                if next_visual <= visual_offset {
                    continue;
                }
                if char_visual >= visual_offset + text_width {
                    break;
                }
                let x = col + gutter + char_visual - visual_offset;
                let mut style = base_style;
                if is_current {
                    style.bg = Some(theme.current_line_bg);
                }
                for span in &spans {
                    if char_idx >= span.start && char_idx < span.end {
                        let mut s = style_for(span.kind, theme);
                        if s.bg.is_none() {
                            s.bg = style.bg;
                        }
                        style = s;
                        break;
                    }
                }
                // Search matches.
                if is_active
                    && self
                        .search_matches
                        .iter()
                        .any(|m| m.line == line_idx && char_idx >= m.start_col && char_idx < m.end_col)
                {
                    style.bg = Some(theme.search_match_bg);
                }
                // Matching bracket.
                if let Some(((l1, c1), (l2, c2))) = bracket_pair {
                    if (line_idx == l1 && char_idx == c1) || (line_idx == l2 && char_idx == c2) {
                        style.bg = Some(theme.bracket_match_bg);
                        style.bold = true;
                    }
                }
                // Selection on top of everything.
                if let Some(sel) = b.selection {
                    let (s, e) = sel.normalized();
                    let pos = Pos::new(line_idx, char_idx);
                    if pos >= s && pos < e {
                        style.bg = Some(theme.selection_bg);
                    }
                }
                let display = if ch == '\t' {
                    if self.config.show_whitespace {
                        '→'
                    } else {
                        ' '
                    }
                } else if ch == ' ' && self.config.show_whitespace {
                    '·'
                } else {
                    ch
                };
                frame.set_char(x, y, display, style);
                let _ = expanded;
            }
            // Selection that includes the newline.
            if let Some(sel) = b.selection {
                let (s, e) = sel.normalized();
                if line_idx >= s.line && line_idx < e.line {
                    let line_len = cursor::char_len(line_text);
                    let x = col + gutter + line_len.saturating_sub(visual_offset);
                    if x < col + width {
                        let style = Style {
                            bg: Some(theme.selection_bg),
                            ..base_style
                        };
                        frame.set_char(x, y, ' ', style);
                    }
                }
            }
        }

        // Scrollbar.
        let sb_style = Style {
            fg: Some(theme.line_number),
            bg: Some(theme.background),
            dim: true,
            ..Style::default()
        };
        let thumb_style = Style {
            fg: Some(theme.foreground),
            bg: Some(theme.background),
            ..Style::default()
        };
        frame.draw_scrollbar(
            col + width - 1,
            row,
            height,
            b.doc.line_count(),
            height,
            b.scroll_line,
            sb_style,
            thumb_style,
        );
    }

    fn render_status(&self, frame: &mut ScreenBuffer, theme: &Theme) {
        let y = frame.rows - 2;
        let style = Style {
            fg: Some(theme.status_fg),
            bg: Some(theme.status_bg),
            ..Style::default()
        };
        frame.fill_rect(0, y, frame.cols, 1, ' ', style);
        let b = self.buf();
        let path = b
            .path
            .as_ref()
            .map(|p| fileio::shorten_home(p))
            .unwrap_or_else(|| b.name.clone());
        let dirty = if b.is_dirty() { " [modified]" } else { "" };
        let readonly = if b.readonly { " [read-only]" } else { "" };
        let left = format!(" {path}{dirty}{readonly}");
        frame.set_text(0, y, &fit_text(&left, frame.cols / 2), style);

        let selection_info = match b.selection {
            Some(sel) if !sel.is_empty() => {
                let (s, e) = sel.normalized();
                let chars = cursor::distance(s, e, b.doc.lines());
                format!(" · {chars} selected")
            }
            _ => String::new(),
        };
        let right = format!(
            "{} · {} · {} · Ln {}, Col {}{} ",
            b.language,
            b.encoding.name(),
            b.eol.name(),
            b.cursor.line + 1,
            b.cursor.col + 1,
            selection_info
        );
        let right = fit_text(&right, frame.cols / 2);
        let x = frame.cols.saturating_sub(str_width(&right));
        frame.set_text(x, y, &right, style);
    }

    fn render_prompt_line(&self, frame: &mut ScreenBuffer, theme: &Theme) {
        let y = frame.rows - 1;
        let style = Style {
            fg: Some(theme.foreground),
            bg: Some(theme.background),
            ..Style::default()
        };
        frame.fill_rect(0, y, frame.cols, 1, ' ', style);
        if let Some((_, prompt)) = &self.prompt {
            let text = format!("{}{}", prompt.label, prompt.text());
            frame.set_text(0, y, &fit_text(&text, frame.cols), style);
        } else if self.confirm.is_some() || self.message_at.elapsed() < Duration::from_secs(8) {
            frame.set_text(0, y, &fit_text(&self.message, frame.cols), style);
        }
    }

    fn render_overlay(&self, frame: &mut ScreenBuffer, theme: &Theme) {
        let cols = frame.cols;
        let rows = frame.rows;
        let box_style = Style {
            fg: Some(theme.foreground),
            bg: Some(theme.background),
            ..Style::default()
        };
        let border_style = Style {
            fg: Some(theme.line_number),
            bg: Some(theme.background),
            ..Style::default()
        };
        let selected_style = Style {
            fg: Some(theme.foreground),
            bg: Some(theme.selection_bg),
            bold: true,
            ..Style::default()
        };
        let detail_style = Style {
            fg: Some(theme.line_number),
            bg: Some(theme.background),
            dim: true,
            ..Style::default()
        };
        let highlight_style = Style {
            fg: Some(theme.keyword.fg.unwrap_or(theme.foreground)),
            bg: Some(theme.selection_bg),
            bold: true,
            ..Style::default()
        };

        // Centered window geometry.
        let width = (cols * 3 / 4).clamp(30, 110).min(cols);
        let height = (rows * 3 / 4).clamp(8, 40).min(rows);
        let x = (cols - width) / 2;
        let y = (rows - height) / 2;

        let draw_frame = |frame: &mut ScreenBuffer, title: &str| {
            frame.fill_rect(x, y, width, height, ' ', box_style);
            frame.draw_box(x, y, width, height, title, border_style);
        };

        match self.overlay.as_ref().unwrap() {
            Overlay::Help { scroll } => {
                draw_frame(frame, "Help — Esc closes");
                let lines = crate::help::help_lines(&self.keymap);
                for i in 0..height.saturating_sub(2) {
                    if let Some((text, is_title)) = lines.get(scroll + i) {
                        let style = if *is_title {
                            Style {
                                fg: Some(theme.keyword.fg.unwrap_or(theme.foreground)),
                                bg: Some(theme.background),
                                bold: true,
                                ..Style::default()
                            }
                        } else {
                            box_style
                        };
                        frame.set_text(
                            x + 2,
                            y + 1 + i,
                            &fit_text(text, width - 4),
                            style,
                        );
                    }
                }
            }
            Overlay::TextView { title, lines, scroll } => {
                draw_frame(frame, title);
                for i in 0..height.saturating_sub(2) {
                    if let Some(text) = lines.get(scroll + i) {
                        let mut style = box_style;
                        if text.starts_with('+') && !text.starts_with("+++") {
                            style.fg = Some(Color { r: 120, g: 220, b: 120 });
                        } else if text.starts_with('-') && !text.starts_with("---") {
                            style.fg = Some(Color { r: 240, g: 120, b: 120 });
                        } else if text.starts_with("@@") {
                            style.fg = Some(theme.keyword.fg.unwrap_or(theme.foreground));
                        }
                        frame.set_text(x + 2, y + 1 + i, &fit_text(text, width - 4), style);
                    }
                }
            }
            Overlay::Palette { query, selected } => {
                draw_frame(frame, "Command palette");
                frame.set_text(
                    x + 2,
                    y + 1,
                    &fit_text(&format!("> {}", query.text()), width - 4),
                    box_style,
                );
                let entries = filter_palette(query.text());
                let items: Vec<ListItem> = entries
                    .iter()
                    .enumerate()
                    .map(|(i, e)| ListItem {
                        text: e.name.to_string(),
                        detail: e.description.to_string(),
                        selected: i == *selected,
                        highlight: crate::fuzzy::matched_indices(query.text(), e.name)
                            .unwrap_or_default(),
                    })
                    .collect();
                draw_list(
                    frame,
                    x + 1,
                    y + 3,
                    width - 2,
                    height - 4,
                    &items,
                    0,
                    box_style,
                    selected_style,
                    detail_style,
                    highlight_style,
                );
            }
            Overlay::Finder { query, files, selected } => {
                draw_frame(frame, "Open file");
                frame.set_text(
                    x + 2,
                    y + 1,
                    &fit_text(&format!("> {}", query.text()), width - 4),
                    box_style,
                );
                let filtered = self.finder_filtered(files, query.text());
                let items: Vec<ListItem> = filtered
                    .iter()
                    .enumerate()
                    .map(|(i, p)| {
                        let rel = workspace::relative_display(p, &self.root);
                        ListItem {
                            highlight: crate::fuzzy::matched_indices(query.text(), &rel)
                                .unwrap_or_default(),
                            text: rel,
                            detail: String::new(),
                            selected: i == *selected,
                        }
                    })
                    .collect();
                draw_list(
                    frame,
                    x + 1,
                    y + 3,
                    width - 2,
                    height - 4,
                    &items,
                    0,
                    box_style,
                    selected_style,
                    detail_style,
                    highlight_style,
                );
            }
            Overlay::GrepResults { hits, selected, term } => {
                draw_frame(frame, &format!("Search in files: {term}"));
                let items: Vec<ListItem> = hits
                    .iter()
                    .enumerate()
                    .map(|(i, h)| ListItem {
                        text: format!(
                            "{}:{}  {}",
                            workspace::relative_display(&h.path, &self.root),
                            h.line,
                            h.text.trim()
                        ),
                        detail: String::new(),
                        selected: i == *selected,
                        highlight: vec![],
                    })
                    .collect();
                draw_list(
                    frame,
                    x + 1,
                    y + 1,
                    width - 2,
                    height - 2,
                    &items,
                    0,
                    box_style,
                    selected_style,
                    detail_style,
                    highlight_style,
                );
            }
            Overlay::BufferList { selected } => {
                draw_frame(frame, "Open buffers");
                let items: Vec<ListItem> = self
                    .buffers
                    .iter()
                    .enumerate()
                    .map(|(i, b)| ListItem {
                        text: b.title(),
                        detail: b
                            .path
                            .as_ref()
                            .map(|p| fileio::shorten_home(p))
                            .unwrap_or_default(),
                        selected: i == *selected,
                        highlight: vec![],
                    })
                    .collect();
                draw_list(
                    frame,
                    x + 1,
                    y + 1,
                    width - 2,
                    height - 2,
                    &items,
                    0,
                    box_style,
                    selected_style,
                    detail_style,
                    highlight_style,
                );
            }
            Overlay::ChoiceList { title, items, selected, .. } => {
                draw_frame(frame, title);
                let list: Vec<ListItem> = items
                    .iter()
                    .enumerate()
                    .map(|(i, text)| ListItem {
                        text: text.clone(),
                        detail: String::new(),
                        selected: i == *selected,
                        highlight: vec![],
                    })
                    .collect();
                draw_list(
                    frame,
                    x + 1,
                    y + 1,
                    width - 2,
                    height - 2,
                    &list,
                    0,
                    box_style,
                    selected_style,
                    detail_style,
                    highlight_style,
                );
            }
            Overlay::Completion { items, selected, .. } => {
                // Smaller window, near the top of the text area.
                let w = 48.min(cols);
                let h = (items.len() + 2).min(rows.saturating_sub(2));
                let cx = (cols - w) / 2;
                let cy = 2.min(rows.saturating_sub(h));
                frame.fill_rect(cx, cy, w, h, ' ', box_style);
                frame.draw_box(cx, cy, w, h, "Complete — Enter accepts", border_style);
                let list: Vec<ListItem> = items
                    .iter()
                    .enumerate()
                    .map(|(i, item)| ListItem {
                        text: item.label.clone(),
                        detail: item.detail.clone(),
                        selected: i == *selected,
                        highlight: vec![],
                    })
                    .collect();
                draw_list(
                    frame,
                    cx + 1,
                    cy + 1,
                    w - 2,
                    h - 2,
                    &list,
                    0,
                    box_style,
                    selected_style,
                    detail_style,
                    highlight_style,
                );
            }
        }
    }

    /// Cursor position on screen (row, column) for the current frame.
    fn cursor_screen_pos(&self, _frame: &ScreenBuffer) -> (usize, usize) {
        if let Some((_, prompt)) = &self.prompt {
            let col = str_width(&prompt.label)
                + prompt
                    .text()
                    .chars()
                    .take(prompt.cursor())
                    .map(char_width)
                    .sum::<usize>();
            return (self.size.rows - 1, col.min(self.size.cols - 1));
        }
        if self.overlay.is_some() {
            // Cursor hidden behind the window: park it in the corner.
            return (self.size.rows - 1, 0);
        }
        let (row, height, col, width) = self.text_geometry();
        let b = self.buf();
        let gutter = self.gutter_width(b);
        let line_text = b.doc.line(b.cursor.line);
        let (_, map) = expand_tabs(line_text, self.config.tab_width);
        let visual = map.get(b.cursor.col).copied().unwrap_or(0);
        let (screen_line, screen_col) = if self.config.word_wrap {
            // Count visual segments between the scroll position and the cursor.
            let text_width = width.saturating_sub(gutter + 1).max(1);
            let mut rows_before = 0usize;
            let mut li = b.scroll_line;
            while li < b.cursor.line && li < b.doc.line_count() {
                rows_before += crate::wrap::wrap_offsets(
                    b.doc.line(li),
                    text_width,
                    self.config.tab_width,
                )
                .len()
                .max(1);
                li += 1;
            }
            let segments =
                crate::wrap::wrap_offsets(line_text, text_width, self.config.tab_width);
            let seg_idx = segments
                .iter()
                .position(|(seg_start, seg_end)| {
                    b.cursor.col >= *seg_start && b.cursor.col < *seg_end
                })
                .unwrap_or_else(|| segments.len().saturating_sub(1));
            let seg_offset = segments
                .get(seg_idx)
                .map(|(seg_start, _)| map.get(*seg_start).copied().unwrap_or(0))
                .unwrap_or(0);
            (
                row + (rows_before + seg_idx).min(height - 1),
                col + gutter + visual.saturating_sub(seg_offset),
            )
        } else {
            (
                row + b.cursor.line.saturating_sub(b.scroll_line).min(height - 1),
                col + gutter + visual.saturating_sub(b.scroll_col),
            )
        };
        (
            screen_line.min(self.size.rows - 1),
            screen_col.min(col + width - 1).min(self.size.cols - 1),
        )
    }
}
