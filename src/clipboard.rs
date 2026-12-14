//! quill's clipboard, without crates.
//!
//! Three layers, from most reliable to most portable:
//! 1. in-process memory -- always works, even without a
//!    graphical environment (SSH without X, plain console, tests);
//! 2. external system commands, when they exist and make sense
//!    in the environment: `wl-copy`/`wl-paste` on Wayland,
//!    `xclip` or `xsel` on X11, `pbcopy`/`pbpaste` on macOS;
//! 3. the OSC 52 sequence, which asks the terminal itself to store
//!    the text -- this is what makes copying work over SSH. It is only
//!    emitted if the `QUILL_OSC52` variable allows it (`1`, `true`, `yes`),
//!    because not every terminal accepts it and some users prefer
//!    to keep it off for security.
//!
//! It also keeps a short history of the last copies made in the
//! editor, for a future "paste from history".

use std::io::Write;
use std::process::{Command, Stdio};

/// How many copies the history keeps.
const HISTORY_LIMIT: usize = 50;

/// Clipboard with an internal fallback and history.
pub struct Clipboard {
    /// Last text copied inside the editor.
    internal: Option<String>,
    /// Copy history, from most to least recent.
    history: Vec<String>,
    /// Whether external commands and OSC 52 may be tried. Tests and
    /// internal-only mode turn this off so the system is not touched.
    allow_external: bool,
}

impl Default for Clipboard {
    fn default() -> Self {
        Clipboard::new()
    }
}

impl Clipboard {
    /// New clipboard, using the system when possible.
    pub fn new() -> Clipboard {
        Clipboard {
            internal: None,
            history: Vec::new(),
            allow_external: true,
        }
    }

    /// Memory-only clipboard, without touching the system.
    ///
    /// For tests and for anyone running without a graphical environment
    /// who would rather not waste time trying commands that will fail.
    pub fn new_internal_only() -> Clipboard {
        Clipboard {
            internal: None,
            history: Vec::new(),
            allow_external: false,
        }
    }

    /// Copies `text`: stores it internally, adds it to the history, and
    /// tries to publish it to the system (external command and/or OSC 52).
    ///
    /// External failures are silent on purpose: copying
    /// inside the editor always works, and that is what matters for
    /// the editing flow.
    pub fn set(&mut self, text: &str) {
        self.internal = Some(text.to_string());
        self.history.retain(|item| item != text);
        self.history.insert(0, text.to_string());
        self.history.truncate(HISTORY_LIMIT);
        if self.allow_external {
            copy_external(text);
            if osc52_allowed() {
                let mut stdout = std::io::stdout().lock();
                let _ = stdout.write_all(osc52_sequence(text).as_bytes());
                let _ = stdout.flush();
            }
        }
    }

    /// Pastes: tries the system first (the user may have copied
    /// in another program) and falls back to internal memory.
    ///
    /// Empty external text is treated as "nothing there" and also falls
    /// back to the internal copy -- pasting empty by mistake is worse than
    /// pasting the editor's own last copy.
    pub fn get(&mut self) -> Option<String> {
        if self.allow_external {
            if let Some(text) = paste_external() {
                if !text.is_empty() {
                    return Some(text);
                }
            }
        }
        self.internal.clone()
    }

    /// History of copies made in the editor, most recent first.
    pub fn history(&self) -> &[String] {
        &self.history
    }

    /// Forgets the internal content and the history.
    pub fn clear(&mut self) {
        self.internal = None;
        self.history.clear();
    }

    /// True if there has been no internal copy yet.
    pub fn is_empty(&self) -> bool {
        self.internal.is_none()
    }
}

/// Whether the `QUILL_OSC52` variable allows emitting OSC 52.
fn osc52_allowed() -> bool {
    match std::env::var("QUILL_OSC52") {
        Ok(value) => matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "yes" | "on"
        ),
        Err(_) => false,
    }
}

/// Builds the OSC 52 sequence that asks the terminal to copy `text`.
///
/// Format: `ESC ] 52 ; c ; <base64> BEL`, where `c` is the
/// "clipboard" selection. A pure, separate function so it can be tested
/// without a real terminal.
pub fn osc52_sequence(text: &str) -> String {
    format!("\x1b]52;c;{}\x07", base64_encode(text.as_bytes()))
}

/// Extracts the text from a received OSC 52 sequence, if it is one.
///
/// Accepts a BEL (`\x07`) or ST (`ESC \`) terminator. Useful for
/// tests and for future support for pasting via the terminal.
pub fn parse_osc52(sequence: &str) -> Option<String> {
    let body = sequence.strip_prefix("\x1b]52;")?;
    let body = body
        .strip_suffix('\x07')
        .or_else(|| body.strip_suffix("\x1b\\"))?;
    let (_selection, payload) = body.split_once(';')?;
    let bytes = base64_decode(payload)?;
    String::from_utf8(bytes).ok()
}

/// Candidate copy commands, in order of preference.
///
/// Wayland only counts with `WAYLAND_DISPLAY`, X11 only with `DISPLAY`:
/// without the variable, the command would either fail or, worse, hang
/// waiting for a server that does not exist.
fn copy_commands() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut commands = Vec::new();
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        commands.push(("wl-copy", vec![]));
    }
    if std::env::var_os("DISPLAY").is_some() {
        commands.push(("xclip", vec!["-selection", "clipboard", "-i"]));
        commands.push(("xsel", vec!["--clipboard", "--input"]));
    }
    if cfg!(target_os = "macos") {
        commands.push(("pbcopy", vec![]));
    }
    commands
}

/// Candidate paste commands, mirroring [`copy_commands`].
fn paste_commands() -> Vec<(&'static str, Vec<&'static str>)> {
    let mut commands = Vec::new();
    if std::env::var_os("WAYLAND_DISPLAY").is_some() {
        commands.push(("wl-paste", vec!["--no-newline"]));
    }
    if std::env::var_os("DISPLAY").is_some() {
        commands.push(("xclip", vec!["-selection", "clipboard", "-o"]));
        commands.push(("xsel", vec!["--clipboard", "--output"]));
    }
    if cfg!(target_os = "macos") {
        commands.push(("pbpaste", vec![]));
    }
    commands
}

/// Tries to publish `text` through an external command; true if one
/// accepted it. `xclip`/`xsel`/`wl-copy` fork and keep holding
/// the selection, so waiting for the parent process to exit is quick.
fn copy_external(text: &str) -> bool {
    for (program, args) in copy_commands() {
        let child = Command::new(program)
            .args(&args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        let mut child = match child {
            Ok(child) => child,
            Err(_) => continue, // not installed: try the next one
        };
        if let Some(mut stdin) = child.stdin.take() {
            if stdin.write_all(text.as_bytes()).is_err() {
                let _ = child.kill();
                continue;
            }
        }
        match child.wait() {
            Ok(status) if status.success() => return true,
            _ => continue,
        }
    }
    false
}

/// Tries to read the system clipboard.
fn paste_external() -> Option<String> {
    for (program, args) in paste_commands() {
        let output = Command::new(program)
            .args(&args)
            .stdin(Stdio::null())
            .stderr(Stdio::null())
            .output();
        if let Ok(output) = output {
            if output.status.success() {
                if let Ok(text) = String::from_utf8(output.stdout) {
                    return Some(text);
                }
            }
        }
    }
    None
}

/// Standard base64 alphabet (RFC 4648), with `+` and `/`.
const BASE64_ALPHABET: &[u8; 64] =
    b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";

/// Encodes bytes as base64, with `=` padding.
///
/// A hand-written implementation because the project uses only the
/// standard library and OSC 52 needs base64. Groups of 3 bytes become 4
/// 6-bit characters.
pub fn base64_encode(data: &[u8]) -> String {
    let mut out = String::with_capacity(data.len().div_ceil(3) * 4);
    for chunk in data.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = *chunk.get(1).unwrap_or(&0) as u32;
        let b2 = *chunk.get(2).unwrap_or(&0) as u32;
        let triple = (b0 << 16) | (b1 << 8) | b2;
        out.push(BASE64_ALPHABET[(triple >> 18) as usize & 0x3F] as char);
        out.push(BASE64_ALPHABET[(triple >> 12) as usize & 0x3F] as char);
        if chunk.len() > 1 {
            out.push(BASE64_ALPHABET[(triple >> 6) as usize & 0x3F] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(BASE64_ALPHABET[triple as usize & 0x3F] as char);
        } else {
            out.push('=');
        }
    }
    out
}

/// 6-bit value of a base64 character, or `None` if invalid.
fn base64_value(c: u8) -> Option<u32> {
    match c {
        b'A'..=b'Z' => Some((c - b'A') as u32),
        b'a'..=b'z' => Some((c - b'a' + 26) as u32),
        b'0'..=b'9' => Some((c - b'0' + 52) as u32),
        b'+' => Some(62),
        b'/' => Some(63),
        _ => None,
    }
}

/// Decodes base64, tolerating whitespace/line breaks and missing `=`.
///
/// Returns `None` for an invalid character or an impossible length
/// (a remainder of 1 modulo 4 is never valid base64).
pub fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let clean: Vec<u8> = s
        .bytes()
        .filter(|b| !b.is_ascii_whitespace() && *b != b'=')
        .collect();
    if clean.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        let mut values = [0u32; 4];
        for (i, &c) in chunk.iter().enumerate() {
            values[i] = base64_value(c)?;
        }
        let triple = (values[0] << 18) | (values[1] << 12) | (values[2] << 6) | values[3];
        out.push((triple >> 16) as u8);
        if chunk.len() > 2 {
            out.push((triple >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(triple as u8);
        }
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64_rfc_vectors() {
        // Classic RFC 4648 vectors.
        assert_eq!(base64_encode(b""), "");
        assert_eq!(base64_encode(b"f"), "Zg==");
        assert_eq!(base64_encode(b"fo"), "Zm8=");
        assert_eq!(base64_encode(b"foo"), "Zm9v");
        assert_eq!(base64_encode(b"foob"), "Zm9vYg==");
        assert_eq!(base64_encode(b"fooba"), "Zm9vYmE=");
        assert_eq!(base64_encode(b"foobar"), "Zm9vYmFy");
        assert_eq!(base64_decode("Zm9vYmFy"), Some(b"foobar".to_vec()));
        assert_eq!(base64_decode("Zg=="), Some(b"f".to_vec()));
        assert_eq!(base64_decode(""), Some(Vec::new()));
    }

    #[test]
    fn base64_round_trip_binary_and_text() {
        let binary: Vec<u8> = (0u8..=255).collect();
        assert_eq!(base64_decode(&base64_encode(&binary)), Some(binary));
        let text = "caf\u{00e9}, na\u{00ef}ve and \u{1f389}";
        assert_eq!(
            base64_decode(&base64_encode(text.as_bytes())),
            Some(text.as_bytes().to_vec())
        );
        // Without padding and with line breaks it also decodes.
        assert_eq!(base64_decode("Zm9v\nYmFy"), Some(b"foobar".to_vec()));
        assert_eq!(base64_decode("Zg"), Some(b"f".to_vec()));
    }

    #[test]
    fn invalid_base64_returns_none() {
        assert_eq!(base64_decode("Zm9v!"), None);
        assert_eq!(base64_decode("Z"), None); // impossible length
        assert_eq!(base64_decode("caf\u{00e9}"), None);
    }

    #[test]
    fn osc52_builds_and_parses() {
        let seq = osc52_sequence("caf\u{00e9}");
        assert!(seq.starts_with("\x1b]52;c;"));
        assert!(seq.ends_with('\x07'));
        assert_eq!(parse_osc52(&seq), Some("caf\u{00e9}".to_string()));
        // The ST terminator (ESC \) is also accepted when reading.
        let with_st = format!("\x1b]52;c;{}\x1b\\", base64_encode("hi".as_bytes()));
        assert_eq!(parse_osc52(&with_st), Some("hi".to_string()));
        assert_eq!(parse_osc52("plain text"), None);
        assert_eq!(parse_osc52("\x1b]52;c;!!!\x07"), None);
    }

    #[test]
    fn internal_copy_paste_and_history() {
        let mut clip = Clipboard::new_internal_only();
        assert!(clip.is_empty());
        assert_eq!(clip.get(), None);
        clip.set("first");
        assert_eq!(clip.get(), Some("first".to_string()));
        clip.set("second \u{1f389}");
        assert_eq!(clip.get(), Some("second \u{1f389}".to_string()));
        assert_eq!(clip.history(), &["second \u{1f389}", "first"]);
        // Copying again moves it to the top without duplicating.
        clip.set("first");
        assert_eq!(clip.history(), &["first", "second \u{1f389}"]);
        clip.clear();
        assert!(clip.is_empty());
        assert_eq!(clip.get(), None);
        assert!(clip.history().is_empty());
    }

    #[test]
    fn history_respects_limit() {
        let mut clip = Clipboard::new_internal_only();
        for i in 0..(HISTORY_LIMIT + 10) {
            clip.set(&format!("item {i}"));
        }
        assert_eq!(clip.history().len(), HISTORY_LIMIT);
        assert_eq!(clip.history()[0], format!("item {}", HISTORY_LIMIT + 9));
    }

    #[test]
    fn multiline_and_empty() {
        let mut clip = Clipboard::new_internal_only();
        clip.set("line one\nline two\n");
        assert_eq!(clip.get(), Some("line one\nline two\n".to_string()));
        clip.set("");
        assert_eq!(clip.get(), Some(String::new()));
    }
}
