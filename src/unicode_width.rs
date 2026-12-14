//! Display width of characters in the terminal.
//!
//! Not every character takes one column: combining accents take zero
//! (they sit on the previous letter), CJK ideographs and most emoji
//! take two, and a tab advances to the next tab stop. Getting this
//! wrong misaligns the cursor, makes the ruler lie, and wraps text in
//! the wrong place — which is why quill has this module of its own,
//! using only the standard library.
//!
//! The range tables are a reasonable approximation of Unicode's East
//! Asian Width and combining-mark tables, covering what shows up in
//! real text: accented Latin (precomposed and combining), CJK, Hangul,
//! common emoji, and symbols. Ambiguous characters (arrows, Greek
//! letters...) count as 1, which is how most terminals outside East
//! Asia behave.

/// Display width of a character, in terminal columns.
///
/// - 0: controls (including `\t`, handled separately in the functions
///   that take `tab_width`), combining marks, variation selectors,
///   ZWJ/ZWNJ, and other invisible formatters;
/// - 2: East Asian wide characters (CJK, Hangul, fullwidth forms) and
///   common emoji/pictographs;
/// - 1: everything else, including precomposed accented letters.
pub fn char_width(c: char) -> usize {
    let cp = c as u32;
    if is_zero_width(cp) {
        0
    } else if is_wide(cp) {
        2
    } else {
        1
    }
}

/// True for characters that do not advance the cursor.
fn is_zero_width(cp: u32) -> bool {
    match cp {
        // C0 and C1 controls, including tab and DEL.
        0x00..=0x1F | 0x7F..=0x9F => true,
        // Soft hyphen and general combining marks.
        0x00AD => false, // the soft hyphen takes 1 when it appears
        0x0300..=0x036F => true, // combining diacritics (a-acute = a + U+0301)
        0x0483..=0x0489 => true, // combining Cyrillic
        0x0591..=0x05BD | 0x05BF | 0x05C1..=0x05C2 | 0x05C4..=0x05C7 => true, // Hebrew
        0x0610..=0x061A | 0x064B..=0x065F | 0x0670 => true, // Arabic
        0x06D6..=0x06DC | 0x06DF..=0x06E4 | 0x06E7..=0x06E8 | 0x06EA..=0x06ED => true,
        0x0711 | 0x0730..=0x074A => true, // Syriac
        0x07A6..=0x07B0 => true,          // Thaana
        0x07EB..=0x07F3 => true,          // NKo
        0x0816..=0x0819 | 0x081B..=0x0823 | 0x0825..=0x0827 | 0x0829..=0x082D => true,
        0x0859..=0x085B => true, // Mandaic
        0x08E3..=0x0902 => true, // extended Arabic / early Devanagari
        0x093A | 0x093C | 0x0941..=0x0948 | 0x094D | 0x0951..=0x0957 => true,
        0x0962..=0x0963 => true,
        0x0981 => true, // Bengali
        0x09BC | 0x09C1..=0x09C4 | 0x09CD | 0x09E2..=0x09E3 => true,
        0x0A01..=0x0A02 | 0x0A3C | 0x0A41..=0x0A42 | 0x0A47..=0x0A48 => true, // Gurmukhi
        0x0A4B..=0x0A4D | 0x0A51 | 0x0A70..=0x0A71 | 0x0A75 => true,
        0x0A81..=0x0A82 | 0x0ABC | 0x0AC1..=0x0AC5 | 0x0AC7..=0x0AC8 | 0x0ACD => true,
        0x0AE2..=0x0AE3 => true, // Gujarati
        0x0B01 | 0x0B3C | 0x0B3F | 0x0B41..=0x0B44 | 0x0B4D | 0x0B56 => true, // Oriya
        0x0B62..=0x0B63 | 0x0B82 | 0x0BC0 | 0x0BCD => true, // Tamil
        0x0C3E..=0x0C40 | 0x0C46..=0x0C48 | 0x0C4A..=0x0C4D | 0x0C55..=0x0C56 => true,
        0x0C62..=0x0C63 | 0x0C81 | 0x0CBC | 0x0CBF | 0x0CC6 => true, // Kannada
        0x0CCC..=0x0CCD | 0x0CE2..=0x0CE3 => true,
        0x0D41..=0x0D44 | 0x0D4D | 0x0D62..=0x0D63 => true, // Malayalam
        0x0DCA | 0x0DD2..=0x0DD4 | 0x0DD6 => true,          // Sinhala
        0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E => true, // Thai
        0x0EB1 | 0x0EB4..=0x0EB9 | 0x0EBB..=0x0EBC | 0x0EC8..=0x0ECD => true, // Lao
        0x0F18..=0x0F19 | 0x0F35 | 0x0F37 | 0x0F39 => true, // Tibetan
        0x0F71..=0x0F7E | 0x0F80..=0x0F84 | 0x0F86..=0x0F87 | 0x0F8D..=0x0F97 => true,
        0x0F99..=0x0FBC | 0x0FC6 => true,
        0x102D..=0x1030 | 0x1032..=0x1037 | 0x1039..=0x103A | 0x103D..=0x103E => true,
        0x1058..=0x1059 | 0x105E..=0x1060 | 0x1071..=0x1074 | 0x1082 => true, // Myanmar
        0x1085..=0x1086 | 0x108D | 0x109D => true,
        0x1160..=0x11FF => true, // Hangul medial/final jamo (composes a syllable)
        0x135D..=0x135F => true, // Ethiopic
        0x1712..=0x1714 | 0x1732..=0x1734 | 0x1752..=0x1753 => true, // Philippine
        0x1772..=0x1773 | 0x17B4..=0x17B5 | 0x17B7..=0x17BD | 0x17C6 => true, // Khmer
        0x17C9..=0x17D3 | 0x17DD => true,
        0x180B..=0x180E => true, // Mongolian selectors
        0x18A9 => true,
        0x1920..=0x1922 | 0x1927..=0x1928 | 0x1932 | 0x1939..=0x193B => true, // Limbu
        0x1A17..=0x1A18 | 0x1A1B | 0x1A56 | 0x1A58..=0x1A5E | 0x1A60 => true,
        0x1A62 | 0x1A65..=0x1A6C | 0x1A73..=0x1A7C | 0x1A7F => true, // Tai Tham
        0x1B00..=0x1B03 | 0x1B34 | 0x1B36..=0x1B3A | 0x1B3C | 0x1B42 => true, // Balinese
        0x1B6B..=0x1B73 | 0x1B80..=0x1B81 | 0x1BA2..=0x1BA5 | 0x1BA8..=0x1BA9 => true,
        0x1BAB | 0x1BE6 | 0x1BE8..=0x1BE9 | 0x1BED | 0x1BEF..=0x1BF1 => true, // Sundanese
        0x1C2C..=0x1C33 | 0x1C36..=0x1C37 => true, // Lepcha
        0x1CD0..=0x1CD2 | 0x1CD4..=0x1CE0 | 0x1CE2..=0x1CE8 => true, // Vedic
        0x1CED | 0x1CF4 | 0x1CF8..=0x1CF9 => true,
        0x1DC0..=0x1DF5 | 0x1DFC..=0x1DFF => true, // supplementary combining marks
        0x200B..=0x200F => true, // zero-width space, ZWNJ, ZWJ, directional marks
        0x202A..=0x202E => true, // bidirectional controls
        0x2060..=0x2064 | 0x2066..=0x206F => true, // invisible formatters
        0x20D0..=0x20F0 => true, // combining marks for symbols
        0x2CEF..=0x2CF1 | 0x2D7F | 0x2DE0..=0x2DFF => true,
        0x302A..=0x302D | 0x3099..=0x309A => true, // combining ideographic/Japanese marks
        0xA66F..=0xA672 | 0xA674..=0xA67D | 0xA69E..=0xA69F => true, // extended Cyrillic
        0xA6F0..=0xA6F1 | 0xA802 | 0xA806 | 0xA80B | 0xA825..=0xA826 => true,
        0xA8C4 | 0xA8E0..=0xA8F1 => true, // extended Devanagari
        0xA926..=0xA92D | 0xA947..=0xA951 | 0xA980..=0xA982 => true,
        0xA9B3 | 0xA9B6..=0xA9B9 | 0xA9BC | 0xA9E5 => true, // Javanese
        0xAA29..=0xAA2E | 0xAA31..=0xAA32 | 0xAA35..=0xAA36 | 0xAA43 => true, // Cham
        0xAA4C | 0xAA7C => true,
        0xAAB0 | 0xAAB2..=0xAAB4 | 0xAAB7..=0xAAB8 | 0xAABE..=0xAABF => true,
        0xAAC1 | 0xAAEC..=0xAAED | 0xAAF6 => true, // Tai Viet
        0xABE5 | 0xABE8 | 0xABED => true,
        0xFB1E => true,
        0xFE00..=0xFE0F => true, // variation selectors (e.g. U+2764 U+FE0F)
        0xFE20..=0xFE2F => true, // halfwidth combining marks
        0xFEFF => true,          // BOM / zero-width no-break space
        0xFFF9..=0xFFFB => true, // interlinear annotations
        0x101FD | 0x102E0 | 0x10376..=0x1037A => true,
        0x10A01..=0x10A03 | 0x10A05..=0x10A06 | 0x10A0C..=0x10A0F => true,
        0x10A38..=0x10A3A | 0x10A3F | 0x10AE5..=0x10AE6 => true,
        0x11001 | 0x11038..=0x11046 | 0x1107F..=0x11081 | 0x110B3..=0x110B6 => true,
        0x110B9..=0x110BA | 0x11100..=0x11102 | 0x11127..=0x1112B => true,
        0x1112D..=0x11134 | 0x11173 | 0x11180..=0x11181 | 0x111B6..=0x111BE => true,
        0x111CA..=0x111CC | 0x1122F..=0x11231 | 0x11234 | 0x11236..=0x11237 => true,
        0x112DF | 0x112E3..=0x112EA | 0x11300..=0x11301 | 0x1133C => true,
        0x11340 | 0x11366..=0x1136C | 0x11370..=0x11374 => true,
        0x11438..=0x1143F | 0x11442..=0x11444 | 0x11446 => true,
        0x114B3..=0x114B8 | 0x114BA | 0x114BF..=0x114C0 | 0x114C2..=0x114C3 => true,
        0x115B2..=0x115B5 | 0x115BC..=0x115BD | 0x115BF..=0x115C0 => true,
        0x115DC..=0x115DD | 0x11633..=0x1163A | 0x1163D | 0x1163F..=0x11640 => true,
        0x116AB | 0x116AD | 0x116B0..=0x116B5 | 0x116B7 => true,
        0x1171D..=0x1171F | 0x11722..=0x11725 | 0x11727..=0x1172B => true,
        0x11C30..=0x11C36 | 0x11C38..=0x11C3D | 0x11C3F | 0x11C92..=0x11CA7 => true,
        0x11CAA..=0x11CB0 | 0x11CB2..=0x11CB3 | 0x11CB5..=0x11CB6 => true,
        0x16AF0..=0x16AF4 | 0x16B30..=0x16B36 | 0x16F8F..=0x16F92 => true,
        0x1BC9D..=0x1BC9E | 0x1BCA0..=0x1BCA3 | 0x1D167..=0x1D169 => true,
        0x1D173..=0x1D182 | 0x1D185..=0x1D18B | 0x1D1AA..=0x1D1AD => true,
        0x1D242..=0x1D244 => true,
        0x1DA00..=0x1DA36 | 0x1DA3B..=0x1DA6C | 0x1DA75 | 0x1DA84 => true,
        0x1DA9B..=0x1DA9F | 0x1DAA1..=0x1DAAF => true,
        0x1E8D0..=0x1E8D6 => true,
        0xE0100..=0xE01EF => true, // supplementary variation selectors
        _ => false,
    }
}

/// True for wide characters (two columns).
fn is_wide(cp: u32) -> bool {
    match cp {
        0x1100..=0x115F => true, // Hangul initial jamo
        0x231A..=0x231B | 0x23E9..=0x23EC | 0x23F0 | 0x23F3 => true, // clocks etc.
        0x25FD..=0x25FE | 0x2614..=0x2615 | 0x2648..=0x2653 => true, // emoji symbols
        0x267F | 0x2693 | 0x26A1 | 0x26AA..=0x26AB | 0x26BD..=0x26BE => true,
        0x26C4..=0x26C5 | 0x26CE | 0x26D1 | 0x26EA | 0x26F2..=0x26F3 => true,
        0x26F5 | 0x26FA | 0x26FD | 0x2705 | 0x270A..=0x270B => true,
        0x2728 | 0x274C | 0x274E | 0x2753..=0x2755 | 0x2757 => true,
        0x2795..=0x2797 | 0x27B0 | 0x27BF | 0x2B1B..=0x2B1C => true,
        0x2B50 | 0x2B55 => true, // star and circle
        0x2E80..=0x303E => true, // CJK radicals, ideographic description
        0x3041..=0x33FF => true, // hiragana, katakana, bopomofo, compatibility
        0x3400..=0x4DBF => true, // unified ideographs, extension A
        0x4E00..=0x9FFF => true, // unified ideographs
        0xA000..=0xA4CF => true, // Yi
        0xAC00..=0xD7A3 => true, // Hangul syllables
        0xF900..=0xFAFF => true, // compatibility ideographs
        0xFE10..=0xFE19 => true, // vertical forms
        0xFE30..=0xFE6F => true, // CJK compatibility forms
        0xFF00..=0xFF60 => true, // fullwidth forms
        0xFFE0..=0xFFE6 => true, // fullwidth signs
        0x16FE0..=0x16FE4 | 0x17000..=0x187F7 | 0x18800..=0x18CD5 => true, // Tangut etc.
        0x1B000..=0x1B152 | 0x1B164..=0x1B167 | 0x1B170..=0x1B2FB => true, // extended kana
        0x1F000..=0x1F02F => true, // mahjong, dominoes
        0x1F0A0..=0x1F0FF => true, // playing cards
        0x1F10D..=0x1F10F | 0x1F12F | 0x1F16C..=0x1F171 => true,
        0x1F17E..=0x1F17F | 0x1F18E | 0x1F191..=0x1F19A => true,
        0x1F200..=0x1F202 | 0x1F210..=0x1F23B | 0x1F240..=0x1F248 => true,
        0x1F250..=0x1F251 => true,
        0x1F260..=0x1F265 => true,
        0x1F300..=0x1F320 => true, // miscellaneous symbols and pictographs
        0x1F32D..=0x1F335 | 0x1F337..=0x1F37C | 0x1F37E..=0x1F393 => true,
        0x1F3A0..=0x1F3CA | 0x1F3CF..=0x1F3D3 | 0x1F3E0..=0x1F3F0 => true,
        0x1F3F4 | 0x1F3F8..=0x1F43E | 0x1F440 | 0x1F442..=0x1F4FC => true,
        0x1F4FF..=0x1F53D | 0x1F54B..=0x1F54E | 0x1F550..=0x1F567 => true,
        0x1F57A | 0x1F595..=0x1F596 | 0x1F5A4 | 0x1F5FB..=0x1F64F => true, // faces
        0x1F680..=0x1F6C5 | 0x1F6CC | 0x1F6D0..=0x1F6D2 => true, // transport
        0x1F6D5..=0x1F6D7 | 0x1F6DC..=0x1F6DF | 0x1F6EB..=0x1F6EC => true,
        0x1F6F4..=0x1F6FC | 0x1F7E0..=0x1F7EB | 0x1F7F0 => true,
        0x1F90C..=0x1F93A | 0x1F93C..=0x1F945 | 0x1F947..=0x1F9FF => true, // supplementary symbols
        0x1FA70..=0x1FA74 | 0x1FA78..=0x1FA7C | 0x1FA80..=0x1FA86 => true,
        0x1FA90..=0x1FAAC | 0x1FAB0..=0x1FABA | 0x1FAC0..=0x1FAC5 => true,
        0x1FAD0..=0x1FAD9 | 0x1FAE0..=0x1FAE7 | 0x1FAF0..=0x1FAF6 => true,
        0x20000..=0x2FFFD => true, // ideographs, extensions B onward
        0x30000..=0x3FFFD => true,
        _ => false,
    }
}

/// Total width of `s` in columns, with no special tab handling.
///
/// A tab counts as 0 here (it is a control); for text with tabs, use
/// [`str_width_tab`], which knows which column the line starts at.
pub fn str_width(s: &str) -> usize {
    s.chars().map(char_width).sum()
}

/// Width of `s` expanding tabs starting from `start_col`.
///
/// Each `\t` advances to the next multiple of `tab_width` (classic
/// tab stops). A zero `tab_width` is treated as 1 so it neither hangs
/// nor divides by zero.
pub fn str_width_tab(s: &str, tab_width: usize, start_col: usize) -> usize {
    let tab = tab_width.max(1);
    let mut col = start_col;
    for c in s.chars() {
        if c == '\t' {
            col += tab - (col % tab);
        } else {
            col += char_width(c);
        }
    }
    col - start_col
}

/// Expands the tabs in `s` into spaces, starting from column 0.
pub fn expand_tabs(s: &str, tab_width: usize) -> String {
    let tab = tab_width.max(1);
    let mut out = String::with_capacity(s.len());
    let mut col = 0usize;
    for c in s.chars() {
        if c == '\t' {
            let spaces = tab - (col % tab);
            out.extend(std::iter::repeat(' ').take(spaces));
            col += spaces;
        } else {
            out.push(c);
            col += char_width(c);
        }
    }
    out
}

/// Truncates `s` to fit in `max_width` columns.
///
/// If it already fits, returns it as-is. With `ellipsis` true and room
/// for it, ends with `…` (one column) marking the cut. Never splits a
/// wide character in half: if it does not fit whole, it is left out
/// (a column may be left empty). Combining marks of the last kept
/// character are preserved.
pub fn truncate_to_width(s: &str, max_width: usize, ellipsis: bool) -> String {
    if str_width(s) <= max_width {
        return s.to_string();
    }
    if max_width == 0 {
        return String::new();
    }
    let budget = if ellipsis { max_width - 1 } else { max_width };
    let mut out = String::new();
    let mut width = 0;
    for c in s.chars() {
        let w = char_width(c);
        if width + w > budget {
            break;
        }
        out.push(c);
        width += w;
    }
    if ellipsis {
        out.push('…');
    }
    out
}

/// Pads `s` with spaces on the right up to `width` columns.
///
/// If it is already wider, returns it as-is (padding is not
/// truncating; to truncate, see [`truncate_to_width`]).
pub fn pad_to_width(s: &str, width: usize) -> String {
    let current = str_width(s);
    if current >= width {
        return s.to_string();
    }
    let mut out = s.to_string();
    out.extend(std::iter::repeat(' ').take(width - current));
    out
}

/// Like [`pad_to_width`], but padding on the left (numbers,
/// right-aligned line counters).
pub fn pad_left_to_width(s: &str, width: usize) -> String {
    let current = str_width(s);
    if current >= width {
        return s.to_string();
    }
    let mut out = String::with_capacity(s.len() + (width - current));
    out.extend(std::iter::repeat(' ').take(width - current));
    out.push_str(s);
    out
}

/// Wraps `s` into lines of at most `width` columns, by words.
///
/// - Words are separated by spaces; runs of spaces become one in the
///   output (this is wrapping for display, not editing).
/// - A word wider than the line is cut into pieces that fit, without
///   splitting a wide character or separating combining marks.
/// - Empty text yields one empty line; a zero `width` returns the
///   whole text on one line instead of looping forever.
pub fn wrap_line(s: &str, width: usize) -> Vec<String> {
    if width == 0 {
        return vec![s.to_string()];
    }
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut current_width = 0usize;
    for word in s.split_whitespace() {
        let word_width = str_width(word);
        if word_width > width {
            // Giant word: close the current line and slice the word.
            if !current.is_empty() {
                lines.push(std::mem::take(&mut current));
            }
            let mut chunks = split_long_word(word, width);
            // The last piece becomes the current line: following words
            // may still fit beside it.
            let last = chunks.pop().unwrap_or_default();
            lines.extend(chunks);
            current_width = str_width(&last);
            current = last;
            continue;
        }
        let needed = if current.is_empty() {
            word_width
        } else {
            current_width + 1 + word_width
        };
        if needed > width {
            lines.push(std::mem::take(&mut current));
            current.push_str(word);
            current_width = word_width;
        } else {
            if !current.is_empty() {
                current.push(' ');
                current_width += 1;
            }
            current.push_str(word);
            current_width += word_width;
        }
    }
    lines.push(current);
    lines
}

/// Slices a long word into pieces of up to `width` columns.
fn split_long_word(word: &str, width: usize) -> Vec<String> {
    let mut chunks = Vec::new();
    let mut chunk = String::new();
    let mut chunk_width = 0usize;
    for c in word.chars() {
        let w = char_width(c);
        if chunk_width + w > width && !chunk.is_empty() {
            chunks.push(std::mem::take(&mut chunk));
            chunk_width = 0;
        }
        chunk.push(c);
        chunk_width += w;
    }
    if !chunk.is_empty() || chunks.is_empty() {
        chunks.push(chunk);
    }
    chunks
}

/// Index of the character (in `chars`, not bytes) occupying visual
/// column `visual_col` of `s`, expanding tabs with `tab_width`.
///
/// Clicking the second half of a wide character returns its index. A
/// column past the end returns the character count (the position
/// "after the last one"), which is where the cursor may sit.
pub fn visual_col_to_char_index(s: &str, visual_col: usize, tab_width: usize) -> usize {
    let tab = tab_width.max(1);
    let mut col = 0usize;
    for (index, c) in s.chars().enumerate() {
        let w = if c == '\t' {
            tab - (col % tab)
        } else {
            char_width(c)
        };
        if w > 0 && visual_col < col + w {
            return index;
        }
        col += w;
    }
    s.chars().count()
}

/// Visual column where the character at index `char_index` starts.
///
/// An index past the end is clamped to the end of the line. It is the
/// inverse of [`visual_col_to_char_index`] for valid cursor positions.
pub fn char_index_to_visual_col(s: &str, char_index: usize, tab_width: usize) -> usize {
    let tab = tab_width.max(1);
    let mut col = 0usize;
    for (index, c) in s.chars().enumerate() {
        if index >= char_index {
            break;
        }
        if c == '\t' {
            col += tab - (col % tab);
        } else {
            col += char_width(c);
        }
    }
    col
}

/// Byte index corresponding to visual column `visual_col`.
///
/// A bridge between a mouse click (column) and `String` slicing
/// (bytes), with no risk of cutting UTF-8 in the middle.
pub fn visual_col_to_byte_index(s: &str, visual_col: usize, tab_width: usize) -> usize {
    let char_index = visual_col_to_char_index(s, visual_col, tab_width);
    s.char_indices()
        .nth(char_index)
        .map(|(byte, _)| byte)
        .unwrap_or(s.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn basic_widths_and_accents() {
        assert_eq!(char_width('a'), 1);
        assert_eq!(char_width('\u{e7}'), 1); // precomposed
        assert_eq!(char_width('\u{e3}'), 1);
        assert_eq!(char_width(' '), 1);
        assert_eq!(char_width('\u{0301}'), 0); // combining accent
        assert_eq!(char_width('\u{0327}'), 0); // combining cedilla
        assert_eq!(char_width('\t'), 0); // tab is handled separately
        assert_eq!(char_width('\n'), 0);
        assert_eq!(char_width('\u{200D}'), 0); // ZWJ
        assert_eq!(str_width("caf\u{e9}bar"), 7);
        // The same word with combining marks is still 7 columns.
        assert_eq!(str_width("cafe\u{0301}bar"), 7);
        assert_eq!(str_width(""), 0);
    }

    #[test]
    fn cjk_and_emoji_take_two() {
        assert_eq!(char_width('漢'), 2);
        assert_eq!(char_width('字'), 2);
        assert_eq!(char_width('あ'), 2); // hiragana
        assert_eq!(char_width('ア'), 2); // katakana
        assert_eq!(char_width('한'), 2); // Hangul
        assert_eq!(char_width('\u{ff21}'), 2); // fullwidth
        assert_eq!(char_width('🎉'), 2);
        assert_eq!(char_width('🚀'), 2);
        assert_eq!(char_width('😀'), 2);
        assert_eq!(str_width("漢字"), 4);
        assert_eq!(str_width("a漢b"), 4);
        assert_eq!(str_width("hi 🎉!"), 6);
        // Heart with a variation selector: base 1 + VS16 0.
        assert_eq!(str_width("\u{2764}\u{fe0f}"), 1);
    }

    #[test]
    fn tabs_expand_to_stops() {
        assert_eq!(str_width_tab("\tx", 4, 0), 5);
        assert_eq!(str_width_tab("ab\tx", 4, 0), 5);
        assert_eq!(str_width_tab("abcd\tx", 4, 0), 9);
        assert_eq!(str_width_tab("\tx", 8, 0), 9);
        // Starting offset, the stop accounts for the initial column.
        assert_eq!(str_width_tab("\tx", 4, 2), 3);
        assert_eq!(str_width_tab("no tabs", 4, 0), 7);
        assert_eq!(expand_tabs("a\tb", 4), "a   b");
        assert_eq!(expand_tabs("\tb", 4), "    b");
        assert_eq!(expand_tabs("漢\tb", 4), "漢  b");
    }

    #[test]
    fn truncate_with_and_without_ellipsis() {
        assert_eq!(truncate_to_width("morning", 10, true), "morning");
        assert_eq!(truncate_to_width("morning coffee", 7, false), "morning");
        assert_eq!(truncate_to_width("morning coffee", 7, true), "mornin…");
        assert_eq!(truncate_to_width("abc", 0, true), "");
        assert_eq!(truncate_to_width("abc", 1, true), "…");
        // A wide character that does not fit whole is left out.
        assert_eq!(truncate_to_width("a漢b", 2, false), "a");
        assert_eq!(truncate_to_width("a漢b", 3, false), "a漢");
        assert_eq!(truncate_to_width("漢字漢字", 5, true), "漢字…");
    }

    #[test]
    fn pad_to_a_width() {
        assert_eq!(pad_to_width("hi", 5), "hi   ");
        assert_eq!(pad_to_width("morning", 7), "morning");
        assert_eq!(pad_to_width("morning", 3), "morning"); // does not truncate
        assert_eq!(pad_to_width("漢", 4), "漢  ");
        assert_eq!(pad_left_to_width("42", 5), "   42");
        assert_eq!(pad_left_to_width("12345", 3), "12345");
    }

    #[test]
    fn wraps_by_words() {
        assert_eq!(
            wrap_line("the cat sat down", 10),
            vec!["the cat", "sat down"]
        );
        assert_eq!(wrap_line("one word", 20), vec!["one word"]);
        assert_eq!(wrap_line("", 10), vec![""]);
        assert_eq!(wrap_line("abc", 0), vec!["abc"]);
        // Repeated spaces collapse in the display.
        assert_eq!(wrap_line("a   b", 10), vec!["a b"]);
    }

    #[test]
    fn wraps_long_words_and_cjk() {
        assert_eq!(
            wrap_line("supercalifragilistic", 5),
            vec!["super", "calif", "ragil", "istic"]
        );
        // After the final piece, a short word may follow it.
        assert_eq!(wrap_line("abcdefghij ok", 6), vec!["abcdef", "ghij", "ok"]);
        // CJK: each ideograph is worth 2, so 2 fit per line of 4.
        assert_eq!(wrap_line("漢字漢字", 4), vec!["漢字", "漢字"]);
        for line in wrap_line("some sample text to wrap across several lines", 12) {
            assert!(str_width(&line) <= 12, "line too wide: {line:?}");
        }
    }

    #[test]
    fn visual_column_and_character_index() {
        // a(0) 漢(1-2) b(3)
        let s = "a漢b";
        assert_eq!(visual_col_to_char_index(s, 0, 4), 0);
        assert_eq!(visual_col_to_char_index(s, 1, 4), 1);
        assert_eq!(visual_col_to_char_index(s, 2, 4), 1); // second half of the wide char
        assert_eq!(visual_col_to_char_index(s, 3, 4), 2);
        assert_eq!(visual_col_to_char_index(s, 99, 4), 3); // past the end
        assert_eq!(char_index_to_visual_col(s, 0, 4), 0);
        assert_eq!(char_index_to_visual_col(s, 1, 4), 1);
        assert_eq!(char_index_to_visual_col(s, 2, 4), 3);
        assert_eq!(char_index_to_visual_col(s, 99, 4), 4);
    }

    #[test]
    fn visual_column_with_tabs_and_combining_marks() {
        let s = "\tab"; // tab to column 4, a at 4, b at 5
        assert_eq!(visual_col_to_char_index(s, 0, 4), 0);
        assert_eq!(visual_col_to_char_index(s, 3, 4), 0);
        assert_eq!(visual_col_to_char_index(s, 4, 4), 1);
        assert_eq!(char_index_to_visual_col(s, 1, 4), 4);
        assert_eq!(char_index_to_visual_col(s, 2, 4), 5);
        // A combining mark does not shift the next character.
        let accented = "a\u{0301}b";
        assert_eq!(char_index_to_visual_col(accented, 2, 4), 1);
        assert_eq!(visual_col_to_byte_index("a漢b", 3, 4), 4); // 'b' at byte 4
        assert_eq!(visual_col_to_byte_index("a漢b", 99, 4), 5);
    }
}
