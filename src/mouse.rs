//! Mouse events in the SGR protocol (1006), the most common in modern
//! terminals. The terminal sends sequences like `ESC [ < b ; x ; y M` for
//! presses and ending in `m` for releases, with 1-based coordinates.

/// Mouse button or gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
    Unknown(u8),
}

/// Kind of mouse event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MouseKind {
    Press,
    Release,
    Drag,
    Move,
}

/// A decoded mouse event, with 0-based coordinates.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MouseEvent {
    pub button: MouseButton,
    pub kind: MouseKind,
    /// 0-based column.
    pub col: usize,
    /// 0-based row.
    pub row: usize,
    pub shift: bool,
    pub alt: bool,
    pub ctrl: bool,
}

impl MouseEvent {
    pub fn new(button: MouseButton, kind: MouseKind, col: usize, row: usize) -> Self {
        MouseEvent {
            button,
            kind,
            col,
            row,
            shift: false,
            alt: false,
            ctrl: false,
        }
    }

    /// True for clicks that should position the cursor.
    pub fn is_click(&self) -> bool {
        self.kind == MouseKind::Press && self.button == MouseButton::Left
    }

    pub fn is_wheel(&self) -> bool {
        matches!(
            self.button,
            MouseButton::WheelUp
                | MouseButton::WheelDown
                | MouseButton::WheelLeft
                | MouseButton::WheelRight
        )
    }

    /// Suggested vertical scroll offset (+ is down).
    pub fn wheel_delta(&self) -> i32 {
        match self.button {
            MouseButton::WheelUp => -3,
            MouseButton::WheelDown => 3,
            _ => 0,
        }
    }
}

/// Decodes the numeric button code of the SGR protocol.
///
/// Bits: 0-1 base button, 2 shift, 3 alt, 4 ctrl, 5 motion (drag),
/// 6 mouse wheel.
pub fn decode_button(code: u8, release: bool) -> (MouseButton, MouseKind, bool, bool, bool) {
    let shift = code & 0b0000_0100 != 0;
    let alt = code & 0b0000_1000 != 0;
    let ctrl = code & 0b0001_0000 != 0;
    let motion = code & 0b0010_0000 != 0;
    let wheel = code & 0b0100_0000 != 0;
    let base = code & 0b0000_0011;

    let button = if wheel {
        match base {
            0 => MouseButton::WheelUp,
            1 => MouseButton::WheelDown,
            2 => MouseButton::WheelLeft,
            _ => MouseButton::WheelRight,
        }
    } else {
        match base {
            0 => MouseButton::Left,
            1 => MouseButton::Middle,
            2 => MouseButton::Right,
            _ => MouseButton::Unknown(code),
        }
    };

    let kind = if release {
        MouseKind::Release
    } else if motion {
        if base == 3 {
            MouseKind::Move
        } else {
            MouseKind::Drag
        }
    } else {
        MouseKind::Press
    };

    (button, kind, shift, alt, ctrl)
}

/// Parses the parameters of an SGR sequence already stripped of the
/// `ESC[<` prefix and the terminator. Example: `parse_sgr("0;10;5", false)`.
pub fn parse_sgr(params: &str, release: bool) -> Option<MouseEvent> {
    let mut parts = params.split(';');
    let code: u8 = parts.next()?.parse().ok()?;
    let x: usize = parts.next()?.parse().ok()?;
    let y: usize = parts.next()?.parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    let (button, kind, shift, alt, ctrl) = decode_button(code, release);
    Some(MouseEvent {
        button,
        kind,
        col: x.saturating_sub(1),
        row: y.saturating_sub(1),
        shift,
        alt,
        ctrl,
    })
}

/// Sequences to turn mouse reporting on/off (modes 1000, 1002,
/// 1006). Includes dragging with a button held down.
pub const MOUSE_ENABLE: &str = "\x1b[?1000h\x1b[?1002h\x1b[?1006h";
pub const MOUSE_DISABLE: &str = "\x1b[?1006l\x1b[?1002l\x1b[?1000l";

/// Detects a double click by comparing two events and the interval in ms.
pub fn is_double_click(prev: &MouseEvent, now: &MouseEvent, elapsed_ms: u64) -> bool {
    elapsed_ms <= 400
        && prev.col == now.col
        && prev.row == now.row
        && prev.button == MouseButton::Left
        && now.button == MouseButton::Left
        && now.kind == MouseKind::Press
}

/// Clickable rectangular screen region, used for tabs and list items.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitRegion {
    pub row: usize,
    pub col_start: usize,
    pub col_end: usize, // exclusive
    pub id: usize,
}

impl HitRegion {
    pub fn new(row: usize, col_start: usize, col_end: usize, id: usize) -> Self {
        HitRegion {
            row,
            col_start,
            col_end,
            id,
        }
    }

    pub fn contains(&self, col: usize, row: usize) -> bool {
        row == self.row && col >= self.col_start && col < self.col_end
    }
}

/// Finds the region hit by a click; the last one registered wins,
/// which allows overlapping regions (e.g. a close button over a tab).
pub fn hit_test(regions: &[HitRegion], col: usize, row: usize) -> Option<usize> {
    regions
        .iter()
        .rev()
        .find(|r| r.contains(col, row))
        .map(|r| r.id)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_left_click() {
        let ev = parse_sgr("0;10;5", false).unwrap();
        assert_eq!(ev.button, MouseButton::Left);
        assert_eq!(ev.kind, MouseKind::Press);
        assert_eq!((ev.col, ev.row), (9, 4));
        assert!(ev.is_click());
    }

    #[test]
    fn parse_release_and_modifiers() {
        // 16 = ctrl, 2 = right button
        let ev = parse_sgr("18;1;1", true).unwrap();
        assert_eq!(ev.button, MouseButton::Right);
        assert_eq!(ev.kind, MouseKind::Release);
        assert!(ev.ctrl);
        assert!(!ev.shift);
    }

    #[test]
    fn parse_wheel() {
        let up = parse_sgr("64;3;3", false).unwrap();
        assert_eq!(up.button, MouseButton::WheelUp);
        assert_eq!(up.wheel_delta(), -3);
        let down = parse_sgr("65;3;3", false).unwrap();
        assert_eq!(down.button, MouseButton::WheelDown);
        assert_eq!(down.wheel_delta(), 3);
        assert!(down.is_wheel());
    }

    #[test]
    fn parse_drag() {
        // 32 = motion, 0 = left
        let ev = parse_sgr("32;7;2", false).unwrap();
        assert_eq!(ev.kind, MouseKind::Drag);
        assert_eq!(ev.button, MouseButton::Left);
    }

    #[test]
    fn parse_invalid() {
        assert!(parse_sgr("", false).is_none());
        assert!(parse_sgr("0;1", false).is_none());
        assert!(parse_sgr("a;b;c", false).is_none());
        assert!(parse_sgr("0;1;2;3", false).is_none());
    }

    #[test]
    fn double_click() {
        let a = MouseEvent::new(MouseButton::Left, MouseKind::Press, 5, 5);
        let b = MouseEvent::new(MouseButton::Left, MouseKind::Press, 5, 5);
        assert!(is_double_click(&a, &b, 200));
        assert!(!is_double_click(&a, &b, 900));
        let c = MouseEvent::new(MouseButton::Left, MouseKind::Press, 6, 5);
        assert!(!is_double_click(&a, &c, 200));
    }

    #[test]
    fn clickable_regions() {
        let regions = vec![
            HitRegion::new(0, 0, 10, 1),
            HitRegion::new(0, 8, 10, 2), // button over the tab
            HitRegion::new(1, 0, 5, 3),
        ];
        assert_eq!(hit_test(&regions, 3, 0), Some(1));
        assert_eq!(hit_test(&regions, 9, 0), Some(2));
        assert_eq!(hit_test(&regions, 3, 1), Some(3));
        assert_eq!(hit_test(&regions, 20, 0), None);
    }
}
