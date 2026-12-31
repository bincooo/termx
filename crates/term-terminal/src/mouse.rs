//! Xterm-compatible mouse reporting for terminal applications.
//!
//! Alacritty's terminal crate tracks the DEC private modes but does not
//! encode mouse input. This module keeps the wire format independent from
//! GPUI so the session worker can encode events without a UI-thread grid lock.

use alacritty_terminal::term::TermMode;

/// The subset of Alacritty's mouse modes needed by the UI to choose between
/// local selection/scrolling and reporting to the application.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TerminalMouseMode {
    pub click: bool,
    pub drag: bool,
    pub motion: bool,
}

impl TerminalMouseMode {
    pub fn is_active(self) -> bool {
        self.click || self.drag || self.motion
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalMouseButton {
    Left,
    Middle,
    Right,
}

impl TerminalMouseButton {
    fn code(self) -> u8 {
        match self {
            Self::Left => 0,
            Self::Middle => 1,
            Self::Right => 2,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TerminalMouseEventKind {
    Press,
    Release,
    /// Motion with a pressed button is a drag; `button: None` is hover motion.
    Motion,
    WheelUp,
    WheelDown,
    WheelLeft,
    WheelRight,
}

/// A viewport-relative mouse event. Rows and columns are zero-based and are
/// clamped to the terminal grid by the engine before encoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TerminalMouseEvent {
    pub kind: TerminalMouseEventKind,
    pub button: Option<TerminalMouseButton>,
    pub row: usize,
    pub column: usize,
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
}

/// Encode one event using the encoding requested by the application.
pub(crate) fn encode_mouse_event(
    mode: TermMode,
    event: TerminalMouseEvent,
) -> Option<Vec<u8>> {
    if !mode.intersects(TermMode::MOUSE_MODE) {
        return None;
    }

    let mut modifiers = 0_u8;
    if event.shift {
        modifiers += 4;
    }
    if event.alt {
        modifiers += 8;
    }
    if event.control {
        modifiers += 16;
    }

    let (button_code, released, motion) = match event.kind {
        TerminalMouseEventKind::Press => (event.button?.code(), false, false),
        TerminalMouseEventKind::Release => (event.button?.code(), true, false),
        TerminalMouseEventKind::Motion => match event.button {
            Some(button) => (32 + button.code(), false, true),
            None => (35, false, true),
        },
        TerminalMouseEventKind::WheelUp => (64, false, false),
        TerminalMouseEventKind::WheelDown => (65, false, false),
        TerminalMouseEventKind::WheelLeft => (66, false, false),
        TerminalMouseEventKind::WheelRight => (67, false, false),
    };

    if motion {
        if event.button.is_some() {
            if !mode.intersects(TermMode::MOUSE_DRAG | TermMode::MOUSE_MOTION) {
                return None;
            }
        } else if !mode.contains(TermMode::MOUSE_MOTION) {
            return None;
        }
    }

    let code = button_code + modifiers;
    if mode.contains(TermMode::SGR_MOUSE) {
        let terminator = if released { 'm' } else { 'M' };
        return Some(
            format!(
                "\x1b[<{};{};{}{}",
                code,
                event.column.saturating_add(1),
                event.row.saturating_add(1),
                terminator
            )
            .into_bytes(),
        );
    }

    let utf8 = mode.contains(TermMode::UTF8_MOUSE);
    let max_point = if utf8 { 2015 } else { 223 };
    if event.row >= max_point || event.column >= max_point {
        return None;
    }

    // Classic X10 uses button 3 for release; SGR instead uses `m` and keeps
    // the actual button number.
    let code = if released { 3 + modifiers } else { code };
    let mut message = vec![0x1b, b'[', b'M', 32 + code];
    message.extend(encode_coordinate(event.column, utf8));
    message.extend(encode_coordinate(event.row, utf8));
    Some(message)
}

fn encode_coordinate(value: usize, utf8: bool) -> Vec<u8> {
    let position = value.saturating_add(33);
    if utf8 && value >= 95 {
        vec![
            (0xC0 + position / 64) as u8,
            (0x80 + (position & 63)) as u8,
        ]
    } else {
        vec![position as u8]
    }
}
