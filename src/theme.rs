//! Themes and colors for the quill editor.
//!
//! This module does not depend on any other module in the project: it only
//! describes RGB colors, text styles (bold, italic, etc.) and a set of
//! built-in themes. Conversion to ANSI sequences lives here so the
//! renderer does not need to know the details of the escape codes.

/// A 24-bit RGB color, with one byte per channel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Color {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

impl Color {
    pub const BLACK: Color = Color::new(0, 0, 0);
    pub const WHITE: Color = Color::new(255, 255, 255);
    pub const RED: Color = Color::new(255, 0, 0);
    pub const GREEN: Color = Color::new(0, 255, 0);
    pub const BLUE: Color = Color::new(0, 0, 255);
    pub const TRANSPARENT_HINT: Color = Color::new(0, 0, 0);

    /// Creates a color from its three channels.
    pub const fn new(r: u8, g: u8, b: u8) -> Color {
        Color { r, g, b }
    }

    /// Creates a gray color, with all three channels equal.
    pub const fn gray(v: u8) -> Color {
        Color { r: v, g: v, b: v }
    }

    /// Parses `#rgb`, `#rrggbb`, `rgb` or `rrggbb` (hexadecimal).
    ///
    /// Returns `None` for any other format, including `#rgba`,
    /// empty strings and non-hexadecimal digits.
    pub fn from_hex(s: &str) -> Option<Color> {
        let t = s.trim();
        let hex = t.strip_prefix('#').unwrap_or(t);
        if hex.is_empty() || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
            return None;
        }
        let nibble = |c: u8| -> Option<u8> {
            match c {
                b'0'..=b'9' => Some(c - b'0'),
                b'a'..=b'f' => Some(c - b'a' + 10),
                b'A'..=b'F' => Some(c - b'A' + 10),
                _ => None,
            }
        };
        let bytes = hex.as_bytes();
        match bytes.len() {
            3 => {
                let r = nibble(bytes[0])?;
                let g = nibble(bytes[1])?;
                let b = nibble(bytes[2])?;
                // #f80 means #ff8800: each digit is doubled.
                Some(Color::new(r * 17, g * 17, b * 17))
            }
            6 => {
                let pair = |i: usize| -> Option<u8> {
                    Some(nibble(bytes[i])? * 16 + nibble(bytes[i + 1])?)
                };
                Some(Color::new(pair(0)?, pair(2)?, pair(4)?))
            }
            _ => None,
        }
    }

    /// Lowercase hexadecimal representation, `#rrggbb`.
    pub fn to_hex(&self) -> String {
        format!("#{:02x}{:02x}{:02x}", self.r, self.g, self.b)
    }

    /// Truecolor ANSI sequence for the foreground (text) color.
    pub fn to_ansi_fg(&self) -> String {
        format!("\x1b[38;2;{};{};{}m", self.r, self.g, self.b)
    }

    /// Truecolor ANSI sequence for the background color.
    pub fn to_ansi_bg(&self) -> String {
        format!("\x1b[48;2;{};{};{}m", self.r, self.g, self.b)
    }

    /// 256-color ANSI sequence for the foreground color.
    pub fn to_ansi256_fg(&self) -> String {
        format!("\x1b[38;5;{}m", self.nearest_ansi256())
    }

    /// 256-color ANSI sequence for the background color.
    pub fn to_ansi256_bg(&self) -> String {
        format!("\x1b[48;5;{}m", self.nearest_ansi256())
    }

    /// Closest index in the 256-color ANSI palette.
    ///
    /// The palette has 16 system colors, a 6x6x6 cube (indices 16..=231)
    /// and a ramp of 24 grays (232..=255). We compare the color against the
    /// best cube candidate and the best gray and keep whichever is closest
    /// by squared Euclidean distance.
    pub fn nearest_ansi256(&self) -> u8 {
        // Levels of each axis of the color cube.
        const LEVELS: [u8; 6] = [0, 95, 135, 175, 215, 255];
        let nearest_level = |v: u8| -> usize {
            let mut best = 0usize;
            let mut best_dist = u32::MAX;
            for (i, &level) in LEVELS.iter().enumerate() {
                let d = (v as i32 - level as i32).unsigned_abs();
                if d < best_dist {
                    best_dist = d;
                    best = i;
                }
            }
            best
        };
        let ri = nearest_level(self.r);
        let gi = nearest_level(self.g);
        let bi = nearest_level(self.b);
        let cube = Color::new(LEVELS[ri], LEVELS[gi], LEVELS[bi]);
        let cube_index = (16 + 36 * ri + 6 * gi + bi) as u8;

        // Gray ramp: values 8, 18, 28, ..., 238.
        let average = (self.r as u32 + self.g as u32 + self.b as u32) / 3;
        let gray_step = if average <= 8 {
            0
        } else if average >= 238 {
            23
        } else {
            ((average - 8 + 5) / 10).min(23)
        };
        let gray_value = (8 + gray_step * 10) as u8;
        let gray = Color::gray(gray_value);
        let gray_index = (232 + gray_step) as u8;

        if self.distance_squared(&gray) < self.distance_squared(&cube) {
            gray_index
        } else {
            cube_index
        }
    }

    /// Squared Euclidean distance to another color.
    pub fn distance_squared(&self, other: &Color) -> u32 {
        let dr = self.r as i32 - other.r as i32;
        let dg = self.g as i32 - other.g as i32;
        let db = self.b as i32 - other.b as i32;
        (dr * dr + dg * dg + db * db) as u32
    }

    /// Perceived relative luminance, between 0.0 (black) and 1.0 (white).
    ///
    /// Uses the usual human-perception coefficients: green weighs much
    /// more than blue.
    pub fn luminance(&self) -> f32 {
        (0.2126 * self.r as f32 + 0.7152 * self.g as f32 + 0.0722 * self.b as f32) / 255.0
    }

    /// `true` when the color is perceived as dark.
    pub fn is_dark(&self) -> bool {
        self.luminance() < 0.5
    }

    /// Blends this color with another; `t` is clamped to 0.0..=1.0.
    ///
    /// With `t == 0.0` it returns `self`; with `t == 1.0`, `other`.
    pub fn mix(&self, other: Color, t: f32) -> Color {
        let t = if t.is_nan() { 0.0 } else { t.clamp(0.0, 1.0) };
        let channel = |a: u8, b: u8| -> u8 {
            (a as f32 + (b as f32 - a as f32) * t).round().clamp(0.0, 255.0) as u8
        };
        Color::new(
            channel(self.r, other.r),
            channel(self.g, other.g),
            channel(self.b, other.b),
        )
    }

    /// Lightens the color by blending it with white. `amount` is clamped to 0.0..=1.0.
    pub fn lighten(&self, amount: f32) -> Color {
        self.mix(Color::WHITE, amount)
    }

    /// Darkens the color by blending it with black. `amount` is clamped to 0.0..=1.0.
    pub fn darken(&self, amount: f32) -> Color {
        self.mix(Color::BLACK, amount)
    }

    /// Inverts all three channels (photographic complement).
    pub fn invert(&self) -> Color {
        Color::new(255 - self.r, 255 - self.g, 255 - self.b)
    }

    /// Grayscale version with the same perceived luminance.
    pub fn grayscale(&self) -> Color {
        let v = (self.luminance() * 255.0).round().clamp(0.0, 255.0) as u8;
        Color::gray(v)
    }

    /// Approximate WCAG contrast ratio between this color and another.
    ///
    /// The result ranges from 1.0 (identical colors) to about 21.0
    /// (black against white). It is used to warn when a theme has
    /// barely readable text on its background.
    pub fn contrast_ratio(&self, other: &Color) -> f32 {
        let linear = |c: &Color| -> f32 {
            let channel = |v: u8| -> f32 {
                let x = v as f32 / 255.0;
                if x <= 0.03928 {
                    x / 12.92
                } else {
                    ((x + 0.055) / 1.055).powf(2.4)
                }
            };
            0.2126 * channel(c.r) + 0.7152 * channel(c.g) + 0.0722 * channel(c.b)
        };
        let a = linear(self);
        let b = linear(other);
        let (lighter, darker) = if a >= b { (a, b) } else { (b, a) };
        (lighter + 0.05) / (darker + 0.05)
    }

    /// Picks black or white, whichever has better contrast on `self`.
    pub fn readable_foreground(&self) -> Color {
        if self.contrast_ratio(&Color::WHITE) >= self.contrast_ratio(&Color::BLACK) {
            Color::WHITE
        } else {
            Color::BLACK
        }
    }

    /// Raises or lowers saturation by blending with its own gray version.
    ///
    /// A positive `amount` saturates (moves away from gray); negative desaturates.
    pub fn saturate(&self, amount: f32) -> Color {
        let amount = if amount.is_nan() {
            0.0
        } else {
            amount.clamp(-1.0, 1.0)
        };
        if amount >= 0.0 {
            let gray = self.grayscale();
            let channel = |v: u8, g: u8| -> u8 {
                (v as f32 + (v as f32 - g as f32) * amount)
                    .round()
                    .clamp(0.0, 255.0) as u8
            };
            Color::new(
                channel(self.r, gray.r),
                channel(self.g, gray.g),
                channel(self.b, gray.b),
            )
        } else {
            self.mix(self.grayscale(), -amount)
        }
    }
}

/// Style of a span of text: optional colors and attributes.
#[derive(Clone, Copy, Debug, PartialEq, Default)]
pub struct Style {
    pub fg: Option<Color>,
    pub bg: Option<Color>,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub dim: bool,
}

impl Style {
    /// Sequence that clears all attributes.
    pub const RESET: &'static str = "\x1b[0m";

    /// Empty style: no colors and no attributes.
    pub const fn plain() -> Style {
        Style {
            fg: None,
            bg: None,
            bold: false,
            italic: false,
            underline: false,
            dim: false,
        }
    }

    /// Style with only a foreground color.
    pub const fn fg(color: Color) -> Style {
        Style {
            fg: Some(color),
            bg: None,
            bold: false,
            italic: false,
            underline: false,
            dim: false,
        }
    }

    /// Style with foreground and background colors.
    pub const fn fg_bg(fg: Color, bg: Color) -> Style {
        Style {
            fg: Some(fg),
            bg: Some(bg),
            bold: false,
            italic: false,
            underline: false,
            dim: false,
        }
    }

    pub fn with_fg(mut self, color: Color) -> Style {
        self.fg = Some(color);
        self
    }

    pub fn with_bg(mut self, color: Color) -> Style {
        self.bg = Some(color);
        self
    }

    pub fn bold(mut self) -> Style {
        self.bold = true;
        self
    }

    pub fn italic(mut self) -> Style {
        self.italic = true;
        self
    }

    pub fn underline(mut self) -> Style {
        self.underline = true;
        self
    }

    pub fn dim(mut self) -> Style {
        self.dim = true;
        self
    }

    /// `true` if the style changes nothing visually.
    pub fn is_plain(&self) -> bool {
        *self == Style::plain()
    }

    /// Overlays `other` on top of `self`: fields set in `other` win,
    /// boolean attributes are combined (OR).
    pub fn merge(&self, other: &Style) -> Style {
        Style {
            fg: other.fg.or(self.fg),
            bg: other.bg.or(self.bg),
            bold: self.bold || other.bold,
            italic: self.italic || other.italic,
            underline: self.underline || other.underline,
            dim: self.dim || other.dim,
        }
    }

    /// Full ANSI sequence for the style (truecolor).
    ///
    /// An empty style returns an empty string, so the renderer does not
    /// emit unnecessary escapes for every cell.
    pub fn to_ansi(&self) -> String {
        if self.is_plain() {
            return String::new();
        }
        let mut codes: Vec<String> = Vec::new();
        if self.bold {
            codes.push("1".to_string());
        }
        if self.dim {
            codes.push("2".to_string());
        }
        if self.italic {
            codes.push("3".to_string());
        }
        if self.underline {
            codes.push("4".to_string());
        }
        if let Some(fg) = self.fg {
            codes.push(format!("38;2;{};{};{}", fg.r, fg.g, fg.b));
        }
        if let Some(bg) = self.bg {
            codes.push(format!("48;2;{};{};{}", bg.r, bg.g, bg.b));
        }
        format!("\x1b[{}m", codes.join(";"))
    }

    /// Variant of `to_ansi` using the 256-color palette.
    pub fn to_ansi256(&self) -> String {
        if self.is_plain() {
            return String::new();
        }
        let mut codes: Vec<String> = Vec::new();
        if self.bold {
            codes.push("1".to_string());
        }
        if self.dim {
            codes.push("2".to_string());
        }
        if self.italic {
            codes.push("3".to_string());
        }
        if self.underline {
            codes.push("4".to_string());
        }
        if let Some(fg) = self.fg {
            codes.push(format!("38;5;{}", fg.nearest_ansi256()));
        }
        if let Some(bg) = self.bg {
            codes.push(format!("48;5;{}", bg.nearest_ansi256()));
        }
        format!("\x1b[{}m", codes.join(";"))
    }

    /// Applies the style to a text, with the reset already at the end.
    pub fn wrap(&self, text: &str) -> String {
        if self.is_plain() {
            text.to_string()
        } else {
            format!("{}{}{}", self.to_ansi(), text, Style::RESET)
        }
    }
}

/// Internal shortcut for building styles from the themes' hex values.
/// Theme values are known constants; an error here is our bug, so the
/// `expect` is acceptable and never fires with the built-in themes.
fn hex_color(hex: &str) -> Color {
    Color::from_hex(hex).expect("invalid hex color in built-in theme")
}

fn fg_style(hex: &str) -> Style {
    Style::fg(hex_color(hex))
}

fn fg_style_bold(hex: &str) -> Style {
    Style::fg(hex_color(hex)).bold()
}

fn fg_style_italic(hex: &str) -> Style {
    Style::fg(hex_color(hex)).italic()
}

/// A complete editor theme.
#[derive(Clone, Debug, PartialEq)]
pub struct Theme {
    pub name: String,
    pub background: Color,
    pub foreground: Color,
    pub cursor: Color,
    pub selection_bg: Color,
    pub line_number: Color,
    pub current_line_bg: Color,
    pub status_bg: Color,
    pub status_fg: Color,
    pub keyword: Style,
    pub string: Style,
    pub number: Style,
    pub comment: Style,
    pub function: Style,
    pub type_: Style,
    pub operator: Style,
    pub punctuation: Style,
    pub constant: Style,
    pub error: Style,
    pub search_match_bg: Color,
    pub bracket_match_bg: Color,
}

impl Theme {
    /// `true` if the theme background is dark.
    pub fn is_dark(&self) -> bool {
        self.background.is_dark()
    }

    /// Style for ordinary text (foreground on the theme background).
    pub fn plain_style(&self) -> Style {
        Style::fg_bg(self.foreground, self.background)
    }

    /// Style for the status bar.
    pub fn status_style(&self) -> Style {
        Style::fg_bg(self.status_fg, self.status_bg)
    }

    /// Style for line numbers; the current line is highlighted.
    pub fn line_number_style(&self, current: bool) -> Style {
        if current {
            Style::fg_bg(self.foreground, self.current_line_bg).bold()
        } else {
            Style::fg_bg(self.line_number, self.background).dim()
        }
    }

    /// Contrast between text and background; good themes stay above 4.5.
    pub fn text_contrast(&self) -> f32 {
        self.foreground.contrast_ratio(&self.background)
    }

    /// List of legibility problems found in the theme.
    ///
    /// This is not a fatal error: it warns the user when they build a
    /// custom theme with colors that are too similar.
    pub fn legibility_warnings(&self) -> Vec<String> {
        let mut warnings = Vec::new();
        if self.text_contrast() < 4.5 {
            warnings.push(format!(
                "main text contrast is low ({:.2})",
                self.text_contrast()
            ));
        }
        if self.status_fg.contrast_ratio(&self.status_bg) < 3.0 {
            warnings.push("status bar contrast is low".to_string());
        }
        if self.cursor.distance_squared(&self.background) < 900 {
            warnings.push("cursor is almost invisible against the background".to_string());
        }
        if self.selection_bg.distance_squared(&self.background) < 400 {
            warnings.push("selection is almost invisible against the background".to_string());
        }
        if let Some(fg) = self.comment.fg {
            if fg.contrast_ratio(&self.background) < 2.0 {
                warnings.push("comments are almost invisible against the background".to_string());
            }
        }
        warnings
    }

    /// One-line summary, for the help screen / theme list.
    pub fn summary(&self) -> String {
        let kind = if self.is_dark() { "dark" } else { "light" };
        format!(
            "{} ({}, background {}, text {}, contrast {:.1})",
            self.name,
            kind,
            self.background.to_hex(),
            self.foreground.to_hex(),
            self.text_contrast()
        )
    }
}

/// Default dark theme: near-black bluish background, warm accents.
fn quill_dark_theme() -> Theme {
    Theme {
        name: "quill-dark".to_string(),
        background: hex_color("#16181d"),
        foreground: hex_color("#d8dce6"),
        cursor: hex_color("#ffb454"),
        selection_bg: hex_color("#2e3a52"),
        line_number: hex_color("#5a6378"),
        current_line_bg: hex_color("#1e2129"),
        status_bg: hex_color("#232733"),
        status_fg: hex_color("#c9d1e3"),
        keyword: fg_style_bold("#ff7a93"),
        string: fg_style("#a8d97c"),
        number: fg_style("#ffb454"),
        comment: fg_style_italic("#6b7488"),
        function: fg_style("#7cc7ff"),
        type_: fg_style("#ffd479"),
        operator: fg_style("#89ddff"),
        punctuation: fg_style("#9aa4ba"),
        constant: fg_style_bold("#f78c6c"),
        error: Style::fg_bg(hex_color("#ffffff"), hex_color("#b3261e")).bold(),
        search_match_bg: hex_color("#6b5a1e"),
        bracket_match_bg: hex_color("#3d4a6b"),
    }
}

/// Light theme for brightly lit environments.
fn quill_light_theme() -> Theme {
    Theme {
        name: "quill-light".to_string(),
        background: hex_color("#faf7f0"),
        foreground: hex_color("#2b2b26"),
        cursor: hex_color("#c2410c"),
        selection_bg: hex_color("#f5d9a8"),
        line_number: hex_color("#a39a86"),
        current_line_bg: hex_color("#f1ead9"),
        status_bg: hex_color("#e8dfca"),
        status_fg: hex_color("#4a4436"),
        keyword: fg_style_bold("#9d2235"),
        string: fg_style("#2e7d32"),
        number: fg_style("#b45309"),
        comment: fg_style_italic("#8a8271"),
        function: fg_style("#1d4ed8"),
        type_: fg_style("#7c3aed"),
        operator: fg_style("#0e7490"),
        punctuation: fg_style("#6b6655"),
        constant: fg_style_bold("#c2410c"),
        error: Style::fg_bg(hex_color("#ffffff"), hex_color("#b3261e")).bold(),
        search_match_bg: hex_color("#fde68a"),
        bracket_match_bg: hex_color("#e7c98a"),
    }
}

/// Deep blues, evoking water and depth.
fn ocean_theme() -> Theme {
    Theme {
        name: "ocean".to_string(),
        background: hex_color("#06202e"),
        foreground: hex_color("#d3eef7"),
        cursor: hex_color("#ffd166"),
        selection_bg: hex_color("#0f4c63"),
        line_number: hex_color("#3f7d94"),
        current_line_bg: hex_color("#0a2e40"),
        status_bg: hex_color("#0a3549"),
        status_fg: hex_color("#bfe6f2"),
        keyword: fg_style_bold("#4cc9f0"),
        string: fg_style("#90e0b8"),
        number: fg_style("#ffd166"),
        comment: fg_style_italic("#5b8a9c"),
        function: fg_style("#72efdd"),
        type_: fg_style("#c3fae8"),
        operator: fg_style("#a5d8ff"),
        punctuation: fg_style("#7fb3c4"),
        constant: fg_style_bold("#ffb703"),
        error: Style::fg_bg(hex_color("#ffffff"), hex_color("#9d0208")).bold(),
        search_match_bg: hex_color("#7a6210"),
        bracket_match_bg: hex_color("#155e75"),
    }
}

/// Greens and browns, low brightness, for long sessions.
fn forest_theme() -> Theme {
    Theme {
        name: "forest".to_string(),
        background: hex_color("#14201a"),
        foreground: hex_color("#dce8d8"),
        cursor: hex_color("#e9c46a"),
        selection_bg: hex_color("#2d4a38"),
        line_number: hex_color("#5f7a66"),
        current_line_bg: hex_color("#1b2c23"),
        status_bg: hex_color("#1e3328"),
        status_fg: hex_color("#cfe3cf"),
        keyword: fg_style_bold("#95d5b2"),
        string: fg_style("#e9c46a"),
        number: fg_style("#f4a261"),
        comment: fg_style_italic("#718a77"),
        function: fg_style("#b7e4c7"),
        type_: fg_style("#d8f3dc"),
        operator: fg_style("#a7c4a0"),
        punctuation: fg_style("#93a892"),
        constant: fg_style_bold("#e76f51"),
        error: Style::fg_bg(hex_color("#ffffff"), hex_color("#9d0208")).bold(),
        search_match_bg: hex_color("#5c5316"),
        bracket_match_bg: hex_color("#38604a"),
    }
}

/// Late-afternoon oranges and purples.
fn sunset_theme() -> Theme {
    Theme {
        name: "sunset".to_string(),
        background: hex_color("#241423"),
        foreground: hex_color("#f3e2d8"),
        cursor: hex_color("#ffcf87"),
        selection_bg: hex_color("#4a2545"),
        line_number: hex_color("#8a6a84"),
        current_line_bg: hex_color("#2e1a2e"),
        status_bg: hex_color("#351d33"),
        status_fg: hex_color("#ecd6e4"),
        keyword: fg_style_bold("#ff8fa3"),
        string: fg_style("#ffd6a5"),
        number: fg_style("#ffcf87"),
        comment: fg_style_italic("#9c7f96"),
        function: fg_style("#cdb4f6"),
        type_: fg_style("#ffc8dd"),
        operator: fg_style("#ffafcc"),
        punctuation: fg_style("#b79db2"),
        constant: fg_style_bold("#fb8500"),
        error: Style::fg_bg(hex_color("#ffffff"), hex_color("#b3261e")).bold(),
        search_match_bg: hex_color("#7a4a12"),
        bracket_match_bg: hex_color("#5b2a52"),
    }
}

/// Monochrome: only grays and one accent, for total focus on the text.
fn mono_theme() -> Theme {
    Theme {
        name: "mono".to_string(),
        background: hex_color("#101010"),
        foreground: hex_color("#e8e8e8"),
        cursor: hex_color("#ffffff"),
        selection_bg: hex_color("#3a3a3a"),
        line_number: hex_color("#666666"),
        current_line_bg: hex_color("#1c1c1c"),
        status_bg: hex_color("#222222"),
        status_fg: hex_color("#dddddd"),
        keyword: Style::fg(hex_color("#ffffff")).bold(),
        string: fg_style("#c8c8c8"),
        number: fg_style("#f0f0f0"),
        comment: fg_style_italic("#777777"),
        function: Style::fg(hex_color("#e8e8e8")).underline(),
        type_: Style::fg(hex_color("#d0d0d0")).bold(),
        operator: fg_style("#aaaaaa"),
        punctuation: fg_style("#888888"),
        constant: Style::fg(hex_color("#ffffff")).bold().underline(),
        error: Style::fg_bg(hex_color("#000000"), hex_color("#ffffff")).bold(),
        search_match_bg: hex_color("#555555"),
        bracket_match_bg: hex_color("#444444"),
    }
}

/// All built-in themes, in the order they should be listed.
pub fn builtin_themes() -> Vec<Theme> {
    vec![
        quill_dark_theme(),
        quill_light_theme(),
        ocean_theme(),
        forest_theme(),
        sunset_theme(),
        mono_theme(),
    ]
}

/// Names of the built-in themes, without making the caller build whole themes.
pub fn builtin_theme_names() -> Vec<String> {
    builtin_themes().into_iter().map(|t| t.name).collect()
}

/// Looks up a theme by name, ignoring case and surrounding whitespace.
///
/// Also accepts the short aliases `dark`, `light` and `default`.
pub fn theme_by_name(name: &str) -> Option<Theme> {
    let key = name.trim().to_lowercase();
    let canonical = match key.as_str() {
        "dark" | "default" => "quill-dark",
        "light" => "quill-light",
        other => other,
    };
    builtin_themes().into_iter().find(|t| t.name == canonical)
}

/// Theme used when the configuration says nothing (or something invalid).
pub fn default_theme() -> Theme {
    quill_dark_theme()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex_long_and_short() {
        assert_eq!(Color::from_hex("#ff8800"), Some(Color::new(255, 136, 0)));
        assert_eq!(Color::from_hex("#f80"), Some(Color::new(255, 136, 0)));
        assert_eq!(Color::from_hex("00ff00"), Some(Color::new(0, 255, 0)));
        assert_eq!(Color::from_hex(" #ABC "), Some(Color::new(170, 187, 204)));
    }

    #[test]
    fn hex_invalid() {
        assert_eq!(Color::from_hex(""), None);
        assert_eq!(Color::from_hex("#"), None);
        assert_eq!(Color::from_hex("#1234"), None);
        assert_eq!(Color::from_hex("#gggggg"), None);
        assert_eq!(Color::from_hex("#1234567"), None);
    }

    #[test]
    fn hex_round_trip() {
        let c = Color::new(18, 52, 86);
        assert_eq!(c.to_hex(), "#123456");
        assert_eq!(Color::from_hex(&c.to_hex()), Some(c));
    }

    #[test]
    fn ansi_truecolor() {
        let c = Color::new(1, 2, 3);
        assert_eq!(c.to_ansi_fg(), "\x1b[38;2;1;2;3m");
        assert_eq!(c.to_ansi_bg(), "\x1b[48;2;1;2;3m");
    }

    #[test]
    fn ansi256_extremes_and_cube() {
        assert_eq!(Color::BLACK.nearest_ansi256(), 16);
        assert_eq!(Color::WHITE.nearest_ansi256(), 231);
        assert_eq!(Color::RED.nearest_ansi256(), 196);
        assert_eq!(Color::GREEN.nearest_ansi256(), 46);
        assert_eq!(Color::BLUE.nearest_ansi256(), 21);
        // Medium gray falls on the gray ramp.
        let gray = Color::gray(128).nearest_ansi256();
        assert!((232..=255).contains(&gray), "gray={gray}");
    }

    #[test]
    fn luminance_and_darkness() {
        assert!(Color::BLACK.luminance() < 0.01);
        assert!(Color::WHITE.luminance() > 0.99);
        assert!(Color::BLACK.is_dark());
        assert!(!Color::WHITE.is_dark());
        // Pure green looks lighter than pure blue.
        assert!(Color::GREEN.luminance() > Color::BLUE.luminance());
    }

    #[test]
    fn mix_and_limits() {
        let midpoint = Color::BLACK.mix(Color::WHITE, 0.5);
        assert_eq!(midpoint, Color::gray(128));
        assert_eq!(Color::BLACK.mix(Color::WHITE, 0.0), Color::BLACK);
        assert_eq!(Color::BLACK.mix(Color::WHITE, 1.0), Color::WHITE);
        // t outside the range is clamped, it does not overflow.
        assert_eq!(Color::BLACK.mix(Color::WHITE, 9.0), Color::WHITE);
        assert_eq!(Color::BLACK.mix(Color::WHITE, -9.0), Color::BLACK);
        assert_eq!(Color::BLACK.mix(Color::WHITE, f32::NAN), Color::BLACK);
    }

    #[test]
    fn lighten_darken_invert() {
        let c = Color::new(100, 100, 100);
        assert!(c.lighten(0.5).luminance() > c.luminance());
        assert!(c.darken(0.5).luminance() < c.luminance());
        assert_eq!(c.lighten(0.0), c);
        assert_eq!(c.darken(0.0), c);
        assert_eq!(Color::new(0, 128, 255).invert(), Color::new(255, 127, 0));
        assert_eq!(c.invert().invert(), c);
    }

    #[test]
    fn grayscale_and_saturation() {
        let red = Color::new(200, 30, 30);
        let gray = red.grayscale();
        assert_eq!(gray.r, gray.g);
        assert_eq!(gray.g, gray.b);
        let desaturated = red.saturate(-1.0);
        assert_eq!(desaturated, gray);
        let saturated = red.saturate(0.5);
        assert!(saturated.r >= red.r);
    }

    #[test]
    fn contrast() {
        let ratio = Color::WHITE.contrast_ratio(&Color::BLACK);
        assert!(ratio > 20.0, "ratio={ratio}");
        assert!((Color::WHITE.contrast_ratio(&Color::WHITE) - 1.0).abs() < 0.01);
        assert_eq!(Color::BLACK.readable_foreground(), Color::WHITE);
        assert_eq!(Color::WHITE.readable_foreground(), Color::BLACK);
    }

    #[test]
    fn style_full_ansi() {
        let s = Style::fg_bg(Color::new(255, 0, 0), Color::new(0, 0, 255))
            .bold()
            .italic()
            .underline()
            .dim();
        let ansi = s.to_ansi();
        assert!(ansi.starts_with("\x1b["));
        assert!(ansi.ends_with('m'));
        for fragment in ["1", "2", "3", "4", "38;2;255;0;0", "48;2;0;0;255"] {
            assert!(ansi.contains(fragment), "missing {fragment} in {ansi:?}");
        }
    }

    #[test]
    fn empty_style_emits_no_escape() {
        assert_eq!(Style::plain().to_ansi(), "");
        assert_eq!(Style::default().to_ansi(), "");
        assert_eq!(Style::plain().wrap("abc"), "abc");
        assert!(Style::fg(Color::RED).wrap("abc").ends_with(Style::RESET));
    }

    #[test]
    fn style_merge() {
        let base = Style::fg(Color::RED).bold();
        let top = Style::default().with_bg(Color::BLUE).italic();
        let merged = base.merge(&top);
        assert_eq!(merged.fg, Some(Color::RED));
        assert_eq!(merged.bg, Some(Color::BLUE));
        assert!(merged.bold && merged.italic);
        // A color set on top wins over the one below.
        let overridden = base.merge(&Style::fg(Color::GREEN));
        assert_eq!(overridden.fg, Some(Color::GREEN));
    }

    #[test]
    fn builtin_themes_are_distinct_and_legible() {
        let themes = builtin_themes();
        assert!(themes.len() >= 5);
        let mut names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), themes.len(), "duplicate theme names");
        for theme in &themes {
            assert!(
                theme.text_contrast() > 4.5,
                "theme {} has low contrast: {}",
                theme.name,
                theme.summary()
            );
            assert!(
                theme.legibility_warnings().is_empty(),
                "theme {}: {:?}",
                theme.name,
                theme.legibility_warnings()
            );
        }
        // There is at least one light theme and several dark ones.
        assert!(themes.iter().any(|t| !t.is_dark()));
        assert!(themes.iter().filter(|t| t.is_dark()).count() >= 3);
    }

    #[test]
    fn theme_lookup_by_name_and_alias() {
        assert_eq!(theme_by_name("ocean").unwrap().name, "ocean");
        assert_eq!(theme_by_name("  OCEAN ").unwrap().name, "ocean");
        assert_eq!(theme_by_name("light").unwrap().name, "quill-light");
        assert_eq!(theme_by_name("dark").unwrap().name, "quill-dark");
        assert!(theme_by_name("does-not-exist").is_none());
        assert_eq!(default_theme().name, "quill-dark");
        assert_eq!(builtin_theme_names().len(), builtin_themes().len());
    }

    #[test]
    fn theme_derived_styles() {
        let theme = default_theme();
        assert_eq!(theme.plain_style().fg, Some(theme.foreground));
        assert_eq!(theme.status_style().bg, Some(theme.status_bg));
        assert!(theme.line_number_style(true).bold);
        assert!(theme.line_number_style(false).dim);
        assert!(theme.summary().contains("quill-dark"));
    }
}
