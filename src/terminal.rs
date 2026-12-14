//! Terminal access using only the standard library.
//!
//! With no external crates, "raw" mode is obtained by calling the
//! system `stty` utility (present on any Linux/macOS), and all output
//! uses ANSI escape sequences written directly. Input is read byte by
//! byte and decoded into keys, mouse events, and pastes (bracketed paste).

use crate::keymap::Key;
use crate::mouse::{parse_sgr, MouseEvent, MOUSE_DISABLE, MOUSE_ENABLE};
use std::io::{self, Read, Write};
use std::process::{Command, Stdio};

/// An already-decoded input event.
#[derive(Clone, Debug, PartialEq)]
pub enum InputEvent {
    Key(Key),
    Mouse(MouseEvent),
    /// Text pasted via bracketed paste.
    Paste(String),
    /// End of input (stdin closed).
    Eof,
}

/// Terminal size in columns and rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TermSize {
    pub cols: usize,
    pub rows: usize,
}

impl Default for TermSize {
    fn default() -> Self {
        TermSize { cols: 80, rows: 24 }
    }
}

/// Queries the current terminal size via `stty size`, falling back
/// to the COLUMNS/LINES variables and, finally, 80x24.
pub fn terminal_size() -> TermSize {
    if let Ok(out) = Command::new("stty").arg("size").stdin(Stdio::inherit()).output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            let mut it = text.split_whitespace();
            if let (Some(rows), Some(cols)) = (it.next(), it.next()) {
                if let (Ok(rows), Ok(cols)) = (rows.parse::<usize>(), cols.parse::<usize>()) {
                    if rows > 0 && cols > 0 {
                        return TermSize { cols, rows };
                    }
                }
            }
        }
    }
    let cols = std::env::var("COLUMNS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&v| v > 0)
        .unwrap_or(80);
    let rows = std::env::var("LINES")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&v| v > 0)
        .unwrap_or(24);
    TermSize { cols, rows }
}

/// Guard that puts the terminal in raw mode + alternate screen and
/// restores everything when dropped (including on panic, via Drop).
pub struct RawTerminal {
    saved_stty: Option<String>,
    mouse: bool,
    active: bool,
}

impl RawTerminal {
    pub fn enter(mouse: bool) -> io::Result<RawTerminal> {
        let saved = Command::new("stty")
            .arg("-g")
            .stdin(Stdio::inherit())
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string());

        // raw: no echo, no line buffering, byte-by-byte reads.
        let status = Command::new("stty")
            .args(["raw", "-echo"])
            .status()
            .map_err(|e| io::Error::new(e.kind(), format!("could not run stty: {e}")))?;
        if !status.success() {
            return Err(io::Error::new(
                io::ErrorKind::Other,
                "stty raw failed; quill needs an interactive terminal",
            ));
        }

        let mut out = io::stdout().lock();
        // Alternate screen, hide the cursor during the initial draw,
        // enable bracketed paste and, if requested, the mouse.
        write!(out, "\x1b[?1049h\x1b[?25l\x1b[?2004h")?;
        if mouse {
            write!(out, "{MOUSE_ENABLE}")?;
        }
        out.flush()?;

        Ok(RawTerminal {
            saved_stty: saved,
            mouse,
            active: true,
        })
    }

    pub fn leave(&mut self) {
        if !self.active {
            return;
        }
        self.active = false;
        let mut out = io::stdout().lock();
        if self.mouse {
            let _ = write!(out, "{MOUSE_DISABLE}");
        }
        let _ = write!(out, "\x1b[?2004l\x1b[?25h\x1b[0m\x1b[?1049l");
        let _ = out.flush();
        if let Some(saved) = &self.saved_stty {
            let _ = Command::new("stty").arg(saved).status();
        } else {
            let _ = Command::new("stty").arg("sane").status();
        }
    }
}

impl Drop for RawTerminal {
    fn drop(&mut self) {
        self.leave();
    }
}

/// Event reader over a byte stream (stdin).
pub struct InputReader<R: Read> {
    reader: R,
    buf: Vec<u8>,
    pos: usize,
}

impl<R: Read> InputReader<R> {
    pub fn new(reader: R) -> Self {
        InputReader {
            reader,
            buf: Vec::new(),
            pos: 0,
        }
    }

    fn next_byte(&mut self) -> Option<u8> {
        if self.pos >= self.buf.len() {
            let mut chunk = [0u8; 4096];
            match self.reader.read(&mut chunk) {
                Ok(0) => return None,
                Ok(n) => {
                    self.buf.clear();
                    self.buf.extend_from_slice(&chunk[..n]);
                    self.pos = 0;
                }
                Err(_) => return None,
            }
        }
        let b = self.buf[self.pos];
        self.pos += 1;
        Some(b)
    }

    fn peek_byte(&mut self) -> Option<u8> {
        if self.pos >= self.buf.len() {
            // Do not block waiting for more data just to peek: if the
            // buffer ran out, treat it as "nothing for now". On real
            // stdin, escape sequences arrive in a single block.
            return None;
        }
        Some(self.buf[self.pos])
    }

    /// Reads the next event. Blocks until there is input or EOF.
    pub fn read_event(&mut self) -> InputEvent {
        let Some(first) = self.next_byte() else {
            return InputEvent::Eof;
        };
        match first {
            0x1b => self.read_escape(),
            b'\r' | b'\n' => InputEvent::Key(Key::Enter),
            b'\t' => InputEvent::Key(Key::Tab),
            0x7f | 0x08 => InputEvent::Key(Key::Backspace),
            0x01..=0x1a => {
                // Ctrl+letter (Ctrl+I = Tab and Ctrl+M = Enter already
                // handled; Ctrl+H lands in Backspace above, as in terminals).
                let c = (b'a' + first - 1) as char;
                InputEvent::Key(Key::Ctrl(c))
            }
            0x00 => InputEvent::Key(Key::Ctrl(' ')),
            0x1f => InputEvent::Key(Key::Ctrl('/')),
            0x1e => InputEvent::Key(Key::Ctrl('^')),
            0x1c => InputEvent::Key(Key::Ctrl('\\')),
            _ => {
                // Ordinary UTF-8 character.
                let mut bytes = vec![first];
                let need = utf8_len(first);
                while bytes.len() < need {
                    match self.next_byte() {
                        Some(b) => bytes.push(b),
                        None => break,
                    }
                }
                match std::str::from_utf8(&bytes) {
                    Ok(s) => match s.chars().next() {
                        Some(c) => InputEvent::Key(Key::Char(c)),
                        None => InputEvent::Key(Key::Unknown),
                    },
                    Err(_) => InputEvent::Key(Key::Unknown),
                }
            }
        }
    }

    fn read_escape(&mut self) -> InputEvent {
        // A lone ESC (nothing in the buffer) is the Esc key.
        let Some(second) = self.peek_byte() else {
            return InputEvent::Key(Key::Esc);
        };
        match second {
            b'[' => {
                self.next_byte();
                self.read_csi()
            }
            b'O' => {
                self.next_byte();
                self.read_ss3()
            }
            0x01..=0x07 | 0x0b | 0x0c | 0x0e..=0x1a => {
                // Alt+Ctrl+letter arrives as ESC + control byte.
                self.next_byte();
                InputEvent::Key(Key::CtrlAlt((b'a' + second - 1) as char))
            }
            _ => {
                // Alt+key: consume the next character.
                self.next_byte();
                if second == b'\r' || second == b'\n' {
                    return InputEvent::Key(Key::Alt('\n'));
                }
                if second == 0x7f {
                    return InputEvent::Key(Key::Alt('\u{7f}'));
                }
                let mut bytes = vec![second];
                let need = utf8_len(second);
                while bytes.len() < need {
                    match self.next_byte() {
                        Some(b) => bytes.push(b),
                        None => break,
                    }
                }
                match std::str::from_utf8(&bytes).ok().and_then(|s| s.chars().next()) {
                    Some(c) => InputEvent::Key(Key::Alt(c)),
                    None => InputEvent::Key(Key::Esc),
                }
            }
        }
    }

    fn read_ss3(&mut self) -> InputEvent {
        // ESC O P/Q/R/S = F1..F4; ESC O A/B/C/D/H/F = arrows/Home/End.
        match self.next_byte() {
            Some(b'P') => InputEvent::Key(Key::F(1)),
            Some(b'Q') => InputEvent::Key(Key::F(2)),
            Some(b'R') => InputEvent::Key(Key::F(3)),
            Some(b'S') => InputEvent::Key(Key::F(4)),
            Some(b'A') => InputEvent::Key(Key::Up),
            Some(b'B') => InputEvent::Key(Key::Down),
            Some(b'C') => InputEvent::Key(Key::Right),
            Some(b'D') => InputEvent::Key(Key::Left),
            Some(b'H') => InputEvent::Key(Key::Home),
            Some(b'F') => InputEvent::Key(Key::End),
            _ => InputEvent::Key(Key::Unknown),
        }
    }

    fn read_csi(&mut self) -> InputEvent {
        // Collect parameters up to the final byte (0x40..=0x7e).
        let mut params = String::new();
        let mut private = false;
        loop {
            let Some(b) = self.next_byte() else {
                return InputEvent::Key(Key::Esc);
            };
            match b {
                b'<' => private = true,
                0x30..=0x3b => params.push(b as char),
                0x40..=0x7e => {
                    return self.finish_csi(&params, private, b);
                }
                _ => return InputEvent::Key(Key::Unknown),
            }
            if params.len() > 32 {
                return InputEvent::Key(Key::Unknown);
            }
        }
    }

    fn finish_csi(&mut self, params: &str, private: bool, final_byte: u8) -> InputEvent {
        if private {
            // Mouse SGR: ESC[<b;x;yM/m
            if final_byte == b'M' || final_byte == b'm' {
                if let Some(ev) = parse_sgr(params, final_byte == b'm') {
                    return InputEvent::Mouse(ev);
                }
            }
            return InputEvent::Key(Key::Unknown);
        }

        let nums: Vec<i64> = params
            .split(';')
            .map(|p| p.parse().unwrap_or(0))
            .collect();
        let code = nums.first().copied().unwrap_or(0);
        let modifier = nums.get(1).copied().unwrap_or(1);
        let shift = modifier == 2 || modifier == 4 || modifier == 6 || modifier == 8;
        let ctrl = modifier >= 5;

        match final_byte {
            b'A' => InputEvent::Key(if ctrl {
                Key::CtrlUp
            } else if shift {
                Key::ShiftUp
            } else {
                Key::Up
            }),
            b'B' => InputEvent::Key(if ctrl {
                Key::CtrlDown
            } else if shift {
                Key::ShiftDown
            } else {
                Key::Down
            }),
            b'C' => InputEvent::Key(if ctrl {
                Key::CtrlRight
            } else if shift {
                Key::ShiftRight
            } else {
                Key::Right
            }),
            b'D' => InputEvent::Key(if ctrl {
                Key::CtrlLeft
            } else if shift {
                Key::ShiftLeft
            } else {
                Key::Left
            }),
            b'H' => InputEvent::Key(if shift { Key::ShiftHome } else { Key::Home }),
            b'F' => InputEvent::Key(if shift { Key::ShiftEnd } else { Key::End }),
            b'Z' => InputEvent::Key(Key::BackTab),
            b'I' => InputEvent::Key(Key::Ctrl('\t')), // Ctrl+Tab (kitty)
            b'M' if code == 27 => InputEvent::Key(Key::Unknown),
            b'~' => match code {
                1 | 7 => InputEvent::Key(Key::Home),
                2 => InputEvent::Key(Key::Char('\u{0}')), // Insert: ignored by the app
                3 => InputEvent::Key(Key::Delete),
                4 | 8 => InputEvent::Key(Key::End),
                5 => InputEvent::Key(Key::PageUp),
                6 => InputEvent::Key(Key::PageDown),
                11 => InputEvent::Key(Key::F(1)),
                12 => InputEvent::Key(Key::F(2)),
                13 => InputEvent::Key(Key::F(3)),
                14 => InputEvent::Key(Key::F(4)),
                15 => InputEvent::Key(Key::F(5)),
                17 => InputEvent::Key(Key::F(6)),
                18 => InputEvent::Key(Key::F(7)),
                19 => InputEvent::Key(Key::F(8)),
                20 => InputEvent::Key(Key::F(9)),
                21 => InputEvent::Key(Key::F(10)),
                23 => InputEvent::Key(Key::F(11)),
                24 => InputEvent::Key(Key::F(12)),
                27 => {
                    // modifyOtherKeys: ESC[27;5;9~ = Ctrl+Tab
                    if modifier == 5 && nums.get(2).copied() == Some(9) {
                        InputEvent::Key(Key::Ctrl('\t'))
                    } else {
                        InputEvent::Key(Key::Unknown)
                    }
                }
                200 => self.read_paste(),
                201 => InputEvent::Key(Key::Unknown),
                _ => InputEvent::Key(Key::Unknown),
            },
            _ => InputEvent::Key(Key::Unknown),
        }
    }

    /// Reads bracketed-paste content up to ESC[201~.
    fn read_paste(&mut self) -> InputEvent {
        let mut bytes: Vec<u8> = Vec::new();
        let terminator: &[u8] = b"\x1b[201~";
        loop {
            let Some(b) = self.next_byte() else {
                break;
            };
            bytes.push(b);
            if bytes.len() >= terminator.len()
                && &bytes[bytes.len() - terminator.len()..] == terminator
            {
                bytes.truncate(bytes.len() - terminator.len());
                break;
            }
            if bytes.len() > 4_000_000 {
                break; // guard against absurdly large pastes
            }
        }
        InputEvent::Paste(String::from_utf8_lossy(&bytes).into_owned())
    }
}

/// Expected length of a UTF-8 sequence from its first byte.
pub fn utf8_len(first: u8) -> usize {
    if first < 0x80 {
        1
    } else if first >> 5 == 0b110 {
        2
    } else if first >> 4 == 0b1110 {
        3
    } else if first >> 3 == 0b1111_0 {
        4
    } else {
        1
    }
}

/// Sequence to move the cursor to (row, column), 0-based.
pub fn move_cursor(row: usize, col: usize) -> String {
    format!("\x1b[{};{}H", row + 1, col + 1)
}

pub const HIDE_CURSOR: &str = "\x1b[?25l";
pub const SHOW_CURSOR: &str = "\x1b[?25h";
pub const CLEAR_SCREEN: &str = "\x1b[2J";
pub const RESET_STYLE: &str = "\x1b[0m";

/// Sets the terminal window title.
pub fn set_title(title: &str) -> String {
    let clean: String = title.chars().filter(|c| !c.is_control()).collect();
    format!("\x1b]0;{clean}\x07")
}

/// True if stdout looks like an interactive terminal. With no crates,
/// we use the presence of TERM and `stty size` succeeding on stdin.
pub fn is_interactive() -> bool {
    if std::env::var_os("TERM").is_none() {
        return false;
    }
    Command::new("stty")
        .arg("size")
        .stdin(Stdio::inherit())
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Cursor;

    fn events(bytes: &[u8]) -> Vec<InputEvent> {
        let mut reader = InputReader::new(Cursor::new(bytes.to_vec()));
        let mut out = Vec::new();
        loop {
            let ev = reader.read_event();
            if ev == InputEvent::Eof {
                break;
            }
            out.push(ev);
        }
        out
    }

    #[test]
    fn simple_keys() {
        assert_eq!(
            events(b"ab\r\t\x7f"),
            vec![
                InputEvent::Key(Key::Char('a')),
                InputEvent::Key(Key::Char('b')),
                InputEvent::Key(Key::Enter),
                InputEvent::Key(Key::Tab),
                InputEvent::Key(Key::Backspace),
            ]
        );
    }

    #[test]
    fn ctrl_and_unicode() {
        assert_eq!(
            events(&[0x13, 0x11]),
            vec![InputEvent::Key(Key::Ctrl('s')), InputEvent::Key(Key::Ctrl('q'))]
        );
        assert_eq!(events("\u{e7}\u{e3}\u{e9}".as_bytes()).len(), 3);
        assert_eq!(
            events("\u{1f3a8}".as_bytes()),
            vec![InputEvent::Key(Key::Char('\u{1f3a8}'))]
        );
    }

    #[test]
    fn arrows_and_modifiers() {
        assert_eq!(events(b"\x1b[A"), vec![InputEvent::Key(Key::Up)]);
        assert_eq!(events(b"\x1b[1;5C"), vec![InputEvent::Key(Key::CtrlRight)]);
        assert_eq!(events(b"\x1b[1;2D"), vec![InputEvent::Key(Key::ShiftLeft)]);
        assert_eq!(events(b"\x1b[5~"), vec![InputEvent::Key(Key::PageUp)]);
        assert_eq!(events(b"\x1b[3~"), vec![InputEvent::Key(Key::Delete)]);
        assert_eq!(events(b"\x1b[Z"), vec![InputEvent::Key(Key::BackTab)]);
        assert_eq!(events(b"\x1bOP"), vec![InputEvent::Key(Key::F(1))]);
        assert_eq!(events(b"\x1b[24~"), vec![InputEvent::Key(Key::F(12))]);
    }

    #[test]
    fn esc_and_alt() {
        assert_eq!(events(b"\x1b"), vec![InputEvent::Key(Key::Esc)]);
        assert_eq!(events(b"\x1bx"), vec![InputEvent::Key(Key::Alt('x'))]);
        assert_eq!(events(b"\x1b\r"), vec![InputEvent::Key(Key::Alt('\n'))]);
    }

    #[test]
    fn mouse_sgr() {
        let evs = events(b"\x1b[<0;10;5M");
        assert_eq!(evs.len(), 1);
        match &evs[0] {
            InputEvent::Mouse(m) => {
                assert_eq!((m.col, m.row), (9, 4));
                assert!(m.is_click());
            }
            other => panic!("expected mouse, got {other:?}"),
        }
    }

    #[test]
    fn bracketed_paste() {
        let evs = events(b"\x1b[200~hello\nworld\x1b[201~x");
        assert_eq!(
            evs,
            vec![
                InputEvent::Paste("hello\nworld".to_string()),
                InputEvent::Key(Key::Char('x')),
            ]
        );
    }

    #[test]
    fn utilities() {
        assert_eq!(utf8_len(b'a'), 1);
        assert_eq!(utf8_len(0xC3), 2);
        assert_eq!(utf8_len(0xE2), 3);
        assert_eq!(utf8_len(0xF0), 4);
        assert_eq!(move_cursor(0, 0), "\x1b[1;1H");
        assert_eq!(move_cursor(4, 9), "\x1b[5;10H");
        assert!(set_title("quill - file.rs").contains("file.rs"));
    }
}
