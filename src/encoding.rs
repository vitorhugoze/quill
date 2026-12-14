//! Text encodings and line endings supported by quill.
//!
//! The editor works internally with `String` (UTF-8) and line endings
//! normalized to `\n`. This module bridges to what is on
//! disk: it detects a file's encoding when opening, decodes to
//! UTF-8 and, when saving, encodes back to the original format so as not to
//! mangle legacy files (Latin-1 from old systems, UTF-16 from
//! Windows tools, etc.).
//!
//! It only uses the standard library. Detection is heuristic and conservative:
//! a BOM wins; without a BOM, a strong pattern of zero bytes suggests UTF-16;
//! valid UTF-8 is UTF-8; the rest falls back to Latin-1, which accepts any
//! byte and therefore never fails to decode.

use std::fmt;

/// Encoding of a text file on disk.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Encoding {
    /// UTF-8 without a byte order mark (BOM).
    Utf8,
    /// UTF-8 with a BOM (`EF BB BF`) at the start.
    Utf8Bom,
    /// ISO-8859-1: each byte is a character U+0000..=U+00FF.
    Latin1,
    /// UTF-16 little-endian, with a `FF FE` BOM when encoding.
    Utf16Le,
    /// UTF-16 big-endian, with a `FE FF` BOM when encoding.
    Utf16Be,
}

impl Encoding {
    /// Short, stable name, for display in the status bar.
    pub fn name(&self) -> &'static str {
        match self {
            Encoding::Utf8 => "UTF-8",
            Encoding::Utf8Bom => "UTF-8 BOM",
            Encoding::Latin1 => "Latin-1",
            Encoding::Utf16Le => "UTF-16 LE",
            Encoding::Utf16Be => "UTF-16 BE",
        }
    }

    /// Parses an encoding name (accepts common variations).
    ///
    /// Useful for reading user configuration, for example
    /// `"utf8"`, `"iso-8859-1"` or `"utf-16le"`.
    pub fn from_name(name: &str) -> Option<Encoding> {
        let normalized: String = name
            .trim()
            .to_ascii_lowercase()
            .chars()
            .filter(|c| *c != '-' && *c != '_' && *c != ' ')
            .collect();
        match normalized.as_str() {
            "utf8" => Some(Encoding::Utf8),
            "utf8bom" => Some(Encoding::Utf8Bom),
            "latin1" | "iso88591" | "iso8859" | "windows1252" | "cp1252" => {
                Some(Encoding::Latin1)
            }
            "utf16le" | "utf16" => Some(Encoding::Utf16Le),
            "utf16be" => Some(Encoding::Utf16Be),
            _ => None,
        }
    }

    /// BOM bytes this encoding writes at the start of the file.
    pub fn bom_bytes(&self) -> &'static [u8] {
        match self {
            Encoding::Utf8 | Encoding::Latin1 => &[],
            Encoding::Utf8Bom => &[0xEF, 0xBB, 0xBF],
            Encoding::Utf16Le => &[0xFF, 0xFE],
            Encoding::Utf16Be => &[0xFE, 0xFF],
        }
    }

    /// True for the UTF-16 variants.
    pub fn is_utf16(&self) -> bool {
        matches!(self, Encoding::Utf16Le | Encoding::Utf16Be)
    }
}

impl fmt::Display for Encoding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// Line ending style of a file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Eol {
    /// `\n` -- Unix/Linux and modern macOS.
    Lf,
    /// `\r\n` -- Windows.
    CrLf,
    /// `\r` alone -- classic Mac OS (rare today).
    Cr,
}

impl Eol {
    /// The character sequence of this line ending.
    pub fn as_str(&self) -> &'static str {
        match self {
            Eol::Lf => "\n",
            Eol::CrLf => "\r\n",
            Eol::Cr => "\r",
        }
    }

    /// Short name for the status bar.
    pub fn name(&self) -> &'static str {
        match self {
            Eol::Lf => "LF",
            Eol::CrLf => "CRLF",
            Eol::Cr => "CR",
        }
    }

    /// Parses `"lf"`, `"crlf"` or `"cr"` (case-insensitively).
    pub fn from_name(name: &str) -> Option<Eol> {
        match name.trim().to_ascii_lowercase().as_str() {
            "lf" | "unix" => Some(Eol::Lf),
            "crlf" | "windows" | "dos" => Some(Eol::CrLf),
            "cr" | "mac" => Some(Eol::Cr),
            _ => None,
        }
    }
}

impl fmt::Display for Eol {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// How many bytes from the start of the file the heuristics examine.
const SAMPLE_LEN: usize = 8192;

/// Detects the likely encoding of `bytes`.
///
/// Order of checks:
/// 1. An explicit BOM (UTF-8, UTF-16 LE or BE) decides immediately.
/// 2. A pattern of alternating zero bytes suggests UTF-16 without a BOM: Latin
///    text in UTF-16 LE has a zero in almost every odd position
///    (`a\0b\0c\0`), and in BE in the even positions (`\0a\0b\0c`). This
///    check comes before the UTF-8 one because UTF-16 bytes of ASCII
///    text are also "valid" UTF-8 (NUL is a valid code point).
/// 3. If the content is valid UTF-8, it is UTF-8.
/// 4. Otherwise, Latin-1 (never fails).
///
/// Known limitation: UTF-16 CJK text without a BOM has no zero
/// bytes and may fall back to Latin-1; with a BOM, the normal case,
/// detection is exact.
pub fn detect_encoding(bytes: &[u8]) -> Encoding {
    if bytes.starts_with(&[0xEF, 0xBB, 0xBF]) {
        return Encoding::Utf8Bom;
    }
    if bytes.starts_with(&[0xFF, 0xFE]) {
        return Encoding::Utf16Le;
    }
    if bytes.starts_with(&[0xFE, 0xFF]) {
        return Encoding::Utf16Be;
    }
    if let Some(enc) = detect_utf16_by_zeros(bytes) {
        return enc;
    }
    if std::str::from_utf8(bytes).is_ok() {
        return Encoding::Utf8;
    }
    Encoding::Latin1
}

/// UTF-16-without-BOM heuristic based on alternating zero bytes.
///
/// Requires at least 4 bytes and a high fraction of zeros on one side only:
/// more than 30% of one parity's positions zeroed and less than 5% of the
/// other. Random binary data rarely passes this filter, and
/// ordinary UTF-8 text has no NUL at all.
fn detect_utf16_by_zeros(bytes: &[u8]) -> Option<Encoding> {
    let sample = &bytes[..bytes.len().min(SAMPLE_LEN)];
    if sample.len() < 4 {
        return None;
    }
    let pairs = sample.len() / 2;
    let mut zeros_even = 0usize;
    let mut zeros_odd = 0usize;
    for i in 0..pairs {
        if sample[2 * i] == 0 {
            zeros_even += 1;
        }
        if sample[2 * i + 1] == 0 {
            zeros_odd += 1;
        }
    }
    let even_ratio = zeros_even as f64 / pairs as f64;
    let odd_ratio = zeros_odd as f64 / pairs as f64;
    if odd_ratio > 0.30 && even_ratio < 0.05 {
        Some(Encoding::Utf16Le)
    } else if even_ratio > 0.30 && odd_ratio < 0.05 {
        Some(Encoding::Utf16Be)
    } else {
        None
    }
}

/// Decodes `bytes` to a `String` according to `enc`.
///
/// Never fails: invalid sequences become U+FFFD (the replacement
/// character), unpaired UTF-16 surrogates do too, and a leftover odd
/// byte at the end of a UTF-16 stream becomes a U+FFFD. The BOM, when
/// present and consistent with `enc`, is removed from the result.
pub fn decode(bytes: &[u8], enc: Encoding) -> String {
    match enc {
        Encoding::Utf8 => String::from_utf8_lossy(bytes).into_owned(),
        Encoding::Utf8Bom => {
            let body = strip_prefix(bytes, &[0xEF, 0xBB, 0xBF]);
            String::from_utf8_lossy(body).into_owned()
        }
        Encoding::Latin1 => bytes.iter().map(|&b| b as char).collect(),
        Encoding::Utf16Le => decode_utf16(strip_prefix(bytes, &[0xFF, 0xFE]), true),
        Encoding::Utf16Be => decode_utf16(strip_prefix(bytes, &[0xFE, 0xFF]), false),
    }
}

/// Removes `prefix` from `bytes` if it is present.
fn strip_prefix<'a>(bytes: &'a [u8], prefix: &[u8]) -> &'a [u8] {
    if bytes.starts_with(prefix) {
        &bytes[prefix.len()..]
    } else {
        bytes
    }
}

/// Decodes UTF-16 (LE or BE), handling surrogate pairs.
///
/// A high surrogate (D800..=DBFF) followed by a low one (DC00..=DFFF)
/// forms a character outside the BMP (an emoji, for example). An unpaired
/// surrogate becomes U+FFFD, following the practice of the standard
/// library's `decode_utf16`, reimplemented here to control the final
/// odd byte and avoid depending on intermediate iterators.
fn decode_utf16(bytes: &[u8], little_endian: bool) -> String {
    let unit_at = |i: usize| -> u16 {
        let (a, b) = (bytes[2 * i], bytes[2 * i + 1]);
        if little_endian {
            u16::from_le_bytes([a, b])
        } else {
            u16::from_be_bytes([a, b])
        }
    };
    let units = bytes.len() / 2;
    let mut out = String::with_capacity(units);
    let mut i = 0;
    while i < units {
        let unit = unit_at(i);
        if (0xD800..=0xDBFF).contains(&unit) {
            // High surrogate: needs the low one right after it.
            if i + 1 < units {
                let next = unit_at(i + 1);
                if (0xDC00..=0xDFFF).contains(&next) {
                    let c = 0x10000
                        + (((unit as u32 - 0xD800) << 10) | (next as u32 - 0xDC00));
                    out.push(char::from_u32(c).unwrap_or('\u{FFFD}'));
                    i += 2;
                    continue;
                }
            }
            out.push('\u{FFFD}');
            i += 1;
        } else if (0xDC00..=0xDFFF).contains(&unit) {
            // Low surrogate without a preceding high one: invalid.
            out.push('\u{FFFD}');
            i += 1;
        } else {
            out.push(char::from_u32(unit as u32).unwrap_or('\u{FFFD}'));
            i += 1;
        }
    }
    if bytes.len() % 2 == 1 {
        // Half a character left over: mark the loss instead of ignoring it.
        out.push('\u{FFFD}');
    }
    out
}

/// Encodes `text` to bytes according to `enc`.
///
/// Includes the BOM in the variants that have one. In Latin-1, characters outside
/// U+0000..=U+00FF (emoji, typographic quotes, etc.) become `?`,
/// which is the expected loss when saving modern text in a legacy format;
/// callers can warn the user by comparing with
/// [`count_unrepresentable`].
pub fn encode(text: &str, enc: Encoding) -> Vec<u8> {
    let mut out = Vec::with_capacity(text.len() + 2);
    out.extend_from_slice(enc.bom_bytes());
    match enc {
        Encoding::Utf8 | Encoding::Utf8Bom => out.extend_from_slice(text.as_bytes()),
        Encoding::Latin1 => {
            for c in text.chars() {
                let cp = c as u32;
                if cp <= 0xFF {
                    out.push(cp as u8);
                } else {
                    out.push(b'?');
                }
            }
        }
        Encoding::Utf16Le => {
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_le_bytes());
            }
        }
        Encoding::Utf16Be => {
            for unit in text.encode_utf16() {
                out.extend_from_slice(&unit.to_be_bytes());
            }
        }
    }
    out
}

/// Counts characters of `text` that `enc` cannot represent.
///
/// Only Latin-1 loses characters among the supported formats; the
/// others represent any `char`. Useful for warning before
/// saving, instead of silently swapping emoji for `?`.
pub fn count_unrepresentable(text: &str, enc: Encoding) -> usize {
    match enc {
        Encoding::Latin1 => text.chars().filter(|c| (*c as u32) > 0xFF).count(),
        _ => 0,
    }
}

/// Count of each line ending style in a text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct EolCounts {
    /// Occurrences of `\r\n`.
    pub crlf: usize,
    /// Occurrences of `\n` without a preceding `\r`.
    pub lf: usize,
    /// Occurrences of `\r` without a following `\n`.
    pub cr: usize,
}

/// Counts the line endings of each style present in `text`.
pub fn count_eols(text: &str) -> EolCounts {
    let bytes = text.as_bytes();
    let mut counts = EolCounts::default();
    let mut i = 0;
    while i < bytes.len() {
        match bytes[i] {
            b'\r' => {
                if i + 1 < bytes.len() && bytes[i + 1] == b'\n' {
                    counts.crlf += 1;
                    i += 2;
                } else {
                    counts.cr += 1;
                    i += 1;
                }
            }
            b'\n' => {
                counts.lf += 1;
                i += 1;
            }
            _ => i += 1,
        }
    }
    counts
}

/// Detects the predominant line ending (simple majority).
///
/// Ties prefer CRLF, then LF: a Windows file with one stray LF
/// line in the middle is still treated as CRLF. Text with no
/// line break at all is considered LF, the editor default.
pub fn detect_eol(text: &str) -> Eol {
    let counts = count_eols(text);
    if counts.crlf == 0 && counts.lf == 0 && counts.cr == 0 {
        return Eol::Lf;
    }
    if counts.crlf >= counts.lf && counts.crlf >= counts.cr {
        Eol::CrLf
    } else if counts.lf >= counts.cr {
        Eol::Lf
    } else {
        Eol::Cr
    }
}

/// Normalizes all line endings to `\n` (the internal format).
pub fn normalize_eol(text: &str) -> String {
    if !text.contains('\r') {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\r' {
            if chars.peek() == Some(&'\n') {
                chars.next();
            }
            out.push('\n');
        } else {
            out.push(c);
        }
    }
    out
}

/// Converts the line endings of `text` to the `eol` style.
///
/// Accepts input in any style (it normalizes first), so it can
/// be used directly on the editor's internal text when saving.
pub fn convert_eol(text: &str, eol: Eol) -> String {
    let normalized = normalize_eol(text);
    match eol {
        Eol::Lf => normalized,
        Eol::CrLf => normalized.replace('\n', "\r\n"),
        Eol::Cr => normalized.replace('\n', "\r"),
    }
}

/// Tells whether `bytes` looks like binary content rather than editable text.
///
/// Criteria, over a sample from the start of the file:
/// - a UTF-16/UTF-8 BOM indicates text, even with UTF-16's NULs;
/// - a strong UTF-16-without-BOM pattern is also text;
/// - any NUL byte outside those cases indicates binary;
/// - a high proportion (> 30%) of control characters other than
///   tab, line feed, carriage return, or form feed indicates binary.
///
/// An empty file is not binary.
pub fn is_binary(bytes: &[u8]) -> bool {
    if bytes.is_empty() {
        return false;
    }
    if bytes.starts_with(&[0xFF, 0xFE])
        || bytes.starts_with(&[0xFE, 0xFF])
        || bytes.starts_with(&[0xEF, 0xBB, 0xBF])
    {
        return false;
    }
    if detect_utf16_by_zeros(bytes).is_some() {
        return false;
    }
    let sample = &bytes[..bytes.len().min(SAMPLE_LEN)];
    if sample.contains(&0) {
        return true;
    }
    let controls = sample
        .iter()
        .filter(|&&b| (b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0C)) || b == 0x7F)
        .count();
    controls as f64 / sample.len() as f64 > 0.30
}

#[cfg(test)]
mod tests {
    use super::*;

    const ACCENTED: &str = "Accented: caf\u{e9}, na\u{ef}ve, r\u{e9}sum\u{e9}, fa\u{e7}ade, pi\u{f1}ata.";

    #[test]
    fn names_and_from_name() {
        assert_eq!(Encoding::Utf8.name(), "UTF-8");
        assert_eq!(Encoding::Utf8Bom.name(), "UTF-8 BOM");
        assert_eq!(Encoding::Latin1.name(), "Latin-1");
        assert_eq!(Encoding::Utf16Le.name(), "UTF-16 LE");
        assert_eq!(Encoding::Utf16Be.name(), "UTF-16 BE");
        assert_eq!(Encoding::from_name("utf-8"), Some(Encoding::Utf8));
        assert_eq!(Encoding::from_name("ISO-8859-1"), Some(Encoding::Latin1));
        assert_eq!(Encoding::from_name("utf16be"), Some(Encoding::Utf16Be));
        assert_eq!(Encoding::from_name("ebcdic"), None);
        assert_eq!(Eol::Lf.as_str(), "\n");
        assert_eq!(Eol::CrLf.as_str(), "\r\n");
        assert_eq!(Eol::Cr.as_str(), "\r");
        assert_eq!(Eol::from_name("CRLF"), Some(Eol::CrLf));
        assert_eq!(Eol::from_name("x"), None);
    }

    #[test]
    fn detects_boms() {
        assert_eq!(detect_encoding(&[0xEF, 0xBB, 0xBF, b'a']), Encoding::Utf8Bom);
        assert_eq!(detect_encoding(&[0xFF, 0xFE, b'a', 0]), Encoding::Utf16Le);
        assert_eq!(detect_encoding(&[0xFE, 0xFF, 0, b'a']), Encoding::Utf16Be);
    }

    #[test]
    fn detects_utf8_and_latin1() {
        assert_eq!(detect_encoding(ACCENTED.as_bytes()), Encoding::Utf8);
        assert_eq!(detect_encoding(b"plain text\n"), Encoding::Utf8);
        assert_eq!(detect_encoding(b""), Encoding::Utf8);
        // Accented word in Latin-1: \u{e9}=0xE9 -- invalid as UTF-8.
        let latin1: &[u8] = b"caf\xe9 and fa\xe7ade";
        assert_eq!(detect_encoding(latin1), Encoding::Latin1);
    }

    #[test]
    fn detects_utf16_without_bom_by_zeros() {
        let le: Vec<u8> = "hello world, how are you?".encode_utf16().flat_map(|u| u.to_le_bytes()).collect();
        assert_eq!(detect_encoding(&le), Encoding::Utf16Le);
        let be: Vec<u8> = "hello world, how are you?".encode_utf16().flat_map(|u| u.to_be_bytes()).collect();
        assert_eq!(detect_encoding(&be), Encoding::Utf16Be);
    }

    #[test]
    fn round_trip_all_encodings() {
        for enc in [
            Encoding::Utf8,
            Encoding::Utf8Bom,
            Encoding::Latin1,
            Encoding::Utf16Le,
            Encoding::Utf16Be,
        ] {
            let bytes = encode(ACCENTED, enc);
            assert_eq!(decode(&bytes, enc), ACCENTED, "failed for {}", enc.name());
            assert_eq!(detect_encoding(&bytes), enc, "detection for {}", enc.name());
        }
    }

    #[test]
    fn round_trip_emoji_utf16_with_surrogates() {
        let text = "party \u{1f389}\u{1f680} and heart \u{2764}\u{fe0f} end";
        for enc in [Encoding::Utf16Le, Encoding::Utf16Be, Encoding::Utf8] {
            let bytes = encode(text, enc);
            assert_eq!(decode(&bytes, enc), text, "failed for {}", enc.name());
        }
        // The party emoji is U+1F389: high surrogate D83C, low DF89 in LE.
        let bytes = encode("\u{1f389}", Encoding::Utf16Le);
        assert_eq!(bytes, vec![0xFF, 0xFE, 0x3C, 0xD8, 0x89, 0xDF]);
    }

    #[test]
    fn latin1_maps_bytes_and_loses_out_of_range() {
        assert_eq!(decode(b"caf\xe9", Encoding::Latin1), "caf\u{e9}");
        assert_eq!(encode("caf\u{e9}", Encoding::Latin1), b"caf\xe9".to_vec());
        assert_eq!(encode("hi \u{1f389}", Encoding::Latin1), b"hi ?".to_vec());
        assert_eq!(count_unrepresentable("hi \u{1f389}\u{1f680}", Encoding::Latin1), 2);
        assert_eq!(count_unrepresentable("hi \u{1f389}", Encoding::Utf8), 0);
    }

    #[test]
    fn invalid_utf16_becomes_replacement() {
        // Lone high surrogate, lone low surrogate, odd byte.
        let bytes = [0xFF, 0xFE, 0x3C, 0xD8, b'a', 0x00, 0x89, 0xDF, 0x42];
        let text = decode(&bytes, Encoding::Utf16Le);
        assert_eq!(text, "\u{FFFD}a\u{FFFD}\u{FFFD}");
    }

    #[test]
    fn invalid_utf8_becomes_replacement() {
        assert_eq!(decode(b"a\xffb", Encoding::Utf8), "a\u{FFFD}b");
    }

    #[test]
    fn detects_eol_by_majority() {
        assert_eq!(detect_eol("a\nb\nc\n"), Eol::Lf);
        assert_eq!(detect_eol("a\r\nb\r\nc\n"), Eol::CrLf);
        assert_eq!(detect_eol("a\rb\rc\r"), Eol::Cr);
        assert_eq!(detect_eol("no line break"), Eol::Lf);
        assert_eq!(detect_eol(""), Eol::Lf);
        // CRLF vs LF tie: prefers CRLF.
        assert_eq!(detect_eol("a\r\nb\n"), Eol::CrLf);
    }

    #[test]
    fn normalizes_and_converts_eol() {
        assert_eq!(normalize_eol("a\r\nb\rc\nd"), "a\nb\nc\nd");
        assert_eq!(normalize_eol("a\nb"), "a\nb");
        assert_eq!(convert_eol("a\nb\n", Eol::CrLf), "a\r\nb\r\n");
        assert_eq!(convert_eol("a\r\nb", Eol::Lf), "a\nb");
        assert_eq!(convert_eol("a\nb", Eol::Cr), "a\rb");
        let counts = count_eols("a\r\nb\nc\rd\r\n");
        assert_eq!(counts, EolCounts { crlf: 2, lf: 1, cr: 1 });
    }

    #[test]
    fn binary_detected_and_text_allowed() {
        assert!(!is_binary(b""));
        assert!(!is_binary(ACCENTED.as_bytes()));
        assert!(!is_binary(b"with\ttabs\nand breaks\r\n"));
        assert!(is_binary(b"ELF\x7f\x02\x01\x00\x00binary"));
        assert!(is_binary(&[0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]));
        // UTF-16 with and without a BOM is not binary, despite the NULs.
        assert!(!is_binary(&encode("some text here", Encoding::Utf16Le)));
        let without_bom: Vec<u8> = "some text here"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect();
        assert!(!is_binary(&without_bom));
    }
}
