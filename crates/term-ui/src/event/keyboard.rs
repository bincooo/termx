//! Generic keyboard-event classification shared by text fields and dialogs.
//!
//! Business crates decide what Escape or Enter *do* (cancel a dialog, submit
//! a form, return focus to the terminal, …); this module only names what a
//! keystroke *is*, plus the plain-text propagation guard every focused field
//! needs so the platform text-input fallback cannot insert the same character
//! a second time.
use gpui::{Context, Keystroke};

/// Whether the keystroke is the Escape key.
#[must_use]
pub fn is_escape_key(ks: &Keystroke) -> bool {
    ks.key == "escape"
}

/// Whether the keystroke is Enter (`enter` or `return`).
#[must_use]
pub fn is_enter_key(ks: &Keystroke) -> bool {
    matches!(ks.key.as_str(), "enter" | "return")
}

/// Whether the keystroke is the undo chord (Ctrl/Cmd+Z without Shift):
/// hosts route it to the focused control's own undo history (see
/// [`crate::ValueHistory`]); with no focused value control it falls
/// through untouched (e.g. to the terminal, where Ctrl+Z suspends).
#[must_use]
pub fn is_undo_key(ks: &Keystroke) -> bool {
    (ks.modifiers.control || ks.modifiers.platform)
        && !ks.modifiers.shift
        && ks.key.eq_ignore_ascii_case("z")
}

/// Whether the keystroke is the redo chord (Ctrl/Cmd+Shift+Z): the
/// counterpart of [`is_undo_key`], routed to the same focused control's
/// redo stack.
#[must_use]
pub fn is_redo_key(ks: &Keystroke) -> bool {
    (ks.modifiers.control || ks.modifiers.platform)
        && ks.modifiers.shift
        && ks.key.eq_ignore_ascii_case("z")
}

/// Whether the keystroke is the Up arrow.
#[must_use]
pub fn is_up_key(ks: &Keystroke) -> bool {
    matches!(ks.key.as_str(), "up" | "arrowup")
}

/// Whether the keystroke activates a control (Enter, Return or Space):
/// confirms an open select, or toggles a checkbox/radio/switch when the
/// caller handles keyboard activation for the focused control.
#[must_use]
pub fn is_activation_key(ks: &Keystroke) -> bool {
    matches!(ks.key.as_str(), "enter" | "return" | "space")
}

/// Whether the keystroke is the Home key.
#[must_use]
pub fn is_home_key(ks: &Keystroke) -> bool {
    ks.key == "home"
}

/// Whether the keystroke is the End key.
#[must_use]
pub fn is_end_key(ks: &Keystroke) -> bool {
    ks.key == "end"
}

/// Whether the keystroke is the Tab key.
#[must_use]
pub fn is_tab_key(ks: &Keystroke) -> bool {
    ks.key == "tab"
}

/// Whether the keystroke is the Delete (forward-delete) key.
#[must_use]
pub fn is_delete_key(ks: &Keystroke) -> bool {
    ks.key == "delete"
}

/// Whether the keystroke is the Down arrow.
#[must_use]
pub fn is_down_key(ks: &Keystroke) -> bool {
    matches!(ks.key.as_str(), "down" | "arrowdown")
}

/// Whether the keystroke inserts a plain character: it carries a character
/// and none of Control, Alt or the platform modifier is held.
#[must_use]
pub fn is_plain_text_key(ks: &Keystroke) -> bool {
    ks.key_char.is_some()
        && !ks.modifiers.control
        && !ks.modifiers.alt
        && !ks.modifiers.platform
}

/// Stops a plain-text keystroke from propagating to the platform text-input
/// fallback while `focused` holds. Callers keep their own focus predicate;
/// command shortcuts (with modifiers) keep propagating.
pub fn guard_plain_text<V>(focused: bool, ks: &Keystroke, cx: &mut Context<V>)
where
    V: 'static,
{
    if focused && is_plain_text_key(ks) {
        cx.stop_propagation();
    }
}
