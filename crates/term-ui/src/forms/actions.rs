//! Text-editing events, defined once in term-ui (Ely `ely_input` parity).
//!
//! The gpui actions below are the library's editing vocabulary: hosts bind
//! them under the `TermxInput` key context via [`bind_keys`], the `TextInput`
//! entity handles them with `on_action`, and [`super::edit_text`] — the
//! keystroke entry point panels still use — translates each keystroke to the
//! same [`InputAction`] so there is exactly one editing implementation.
//! Panel-level semantic keys (Escape, Enter-to-submit-a-form, Ctrl+Enter)
//! stay in the panels; only editing keys live here.

use gpui::{App, KeyBinding, actions};

actions!(
    termx_input,
    [
        /// Deletes the selection, or the grapheme before the caret.
        Backspace,
        /// Deletes the selection, or the word before the caret.
        DeleteWordLeft,
        /// Deletes the selection, or the word after the caret.
        DeleteWordRight,
        /// Deletes the selection, or the grapheme after the caret.
        Delete,
        /// Moves the caret one grapheme left (collapsing a selection first).
        Left,
        /// Moves the caret one grapheme right (collapsing a selection first).
        Right,
        /// Moves the caret to the start of the word before it.
        WordLeft,
        /// Moves the caret to the end of the word after it.
        WordRight,
        /// Extends the selection one grapheme left.
        SelectLeft,
        /// Extends the selection one grapheme right.
        SelectRight,
        /// Extends the selection to the start of the word before the caret.
        SelectWordLeft,
        /// Extends the selection to the end of the word after the caret.
        SelectWordRight,
        /// Moves the caret to the line's start (field start when one-line).
        Home,
        /// Moves the caret to the line's end (field end when one-line).
        End,
        /// Extends the selection to the line's start.
        SelectHome,
        /// Extends the selection to the line's end.
        SelectEnd,
        /// Selects all the text.
        SelectAll,
        /// Copies the selection.
        Copy,
        /// Copies the selection and deletes it.
        Cut,
        /// Puts the clipboard's text at the caret.
        Paste,
        /// Submits the field (Enter in a one-line editor); hosts subscribe
        /// to `InputEvent::Submit` instead of polling keys.
        Enter,
    ]
);

/// Key context carried by every `TextInput` element; bindings apply only
/// while one of those elements (or its subtree) holds focus.
pub(crate) const CONTEXT: &str = "TermxInput";

/// Plain counterpart of the gpui actions above, plus the vertical motions
/// only multiline hosts reach through `edit_text`. `from_keystroke` is the
/// single keystroke-to-action mapping shared by the entity's `on_action`
/// handlers and `edit_text`; `Enter` is never produced by it (Enter inserts
/// text on the keystroke path and submits on the action path).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum InputAction {
    Backspace,
    DeleteWordLeft,
    DeleteWordRight,
    Delete,
    Left,
    Right,
    WordLeft,
    WordRight,
    SelectLeft,
    SelectRight,
    SelectWordLeft,
    SelectWordRight,
    Up,
    Down,
    SelectUp,
    SelectDown,
    Home,
    End,
    SelectHome,
    SelectEnd,
    SelectAll,
    Copy,
    Cut,
    Paste,
    Enter,
}

impl InputAction {
    /// Maps a keystroke to its editing action, or `None` for keys that insert
    /// text (`key_char`, multiline Enter/Tab) on the `edit_text` path.
    pub(crate) fn from_keystroke(key: &gpui::Keystroke) -> Option<Self> {
        let command = key.modifiers.control || key.modifiers.platform;
        let shift = key.modifiers.shift;
        let name = key.key.to_ascii_lowercase();
        Some(match name.as_str() {
            "left" | "arrowleft" => match (command, shift) {
                (true, true) => Self::SelectWordLeft,
                (true, false) => Self::WordLeft,
                (false, true) => Self::SelectLeft,
                (false, false) => Self::Left,
            },
            "right" | "arrowright" => match (command, shift) {
                (true, true) => Self::SelectWordRight,
                (true, false) => Self::WordRight,
                (false, true) => Self::SelectRight,
                (false, false) => Self::Right,
            },
            "up" | "arrowup" => {
                if shift { Self::SelectUp } else { Self::Up }
            }
            "down" | "arrowdown" => {
                if shift { Self::SelectDown } else { Self::Down }
            }
            "home" => {
                if shift { Self::SelectHome } else { Self::Home }
            }
            "end" => {
                if shift { Self::SelectEnd } else { Self::End }
            }
            "backspace" => {
                if command { Self::DeleteWordLeft } else { Self::Backspace }
            }
            "delete" => {
                if command { Self::DeleteWordRight } else { Self::Delete }
            }
            "a" if command => Self::SelectAll,
            "c" if command => Self::Copy,
            "x" if command => Self::Cut,
            "v" if command => Self::Paste,
            _ => return None,
        })
    }
}

/// Binds the text keys under [`CONTEXT`]. `term_ui::init` calls it.
pub(crate) fn bind_keys(cx: &mut App) {
    let mut bindings = vec![
        KeyBinding::new("backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("alt-backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("shift-backspace", Backspace, Some(CONTEXT)),
        KeyBinding::new("ctrl-backspace", DeleteWordLeft, Some(CONTEXT)),
        KeyBinding::new("cmd-backspace", DeleteWordLeft, Some(CONTEXT)),
        KeyBinding::new("delete", Delete, Some(CONTEXT)),
        KeyBinding::new("alt-delete", Delete, Some(CONTEXT)),
        KeyBinding::new("shift-delete", Delete, Some(CONTEXT)),
        KeyBinding::new("ctrl-delete", DeleteWordRight, Some(CONTEXT)),
        KeyBinding::new("cmd-delete", DeleteWordRight, Some(CONTEXT)),
        KeyBinding::new("left", Left, Some(CONTEXT)),
        KeyBinding::new("alt-left", Left, Some(CONTEXT)),
        KeyBinding::new("shift-left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("alt-shift-left", SelectLeft, Some(CONTEXT)),
        KeyBinding::new("ctrl-left", WordLeft, Some(CONTEXT)),
        KeyBinding::new("cmd-left", WordLeft, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-left", SelectWordLeft, Some(CONTEXT)),
        KeyBinding::new("cmd-shift-left", SelectWordLeft, Some(CONTEXT)),
        KeyBinding::new("right", Right, Some(CONTEXT)),
        KeyBinding::new("alt-right", Right, Some(CONTEXT)),
        KeyBinding::new("shift-right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("alt-shift-right", SelectRight, Some(CONTEXT)),
        KeyBinding::new("ctrl-right", WordRight, Some(CONTEXT)),
        KeyBinding::new("cmd-right", WordRight, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-right", SelectWordRight, Some(CONTEXT)),
        KeyBinding::new("cmd-shift-right", SelectWordRight, Some(CONTEXT)),
        KeyBinding::new("home", Home, Some(CONTEXT)),
        KeyBinding::new("alt-home", Home, Some(CONTEXT)),
        KeyBinding::new("ctrl-home", Home, Some(CONTEXT)),
        KeyBinding::new("cmd-home", Home, Some(CONTEXT)),
        KeyBinding::new("shift-home", SelectHome, Some(CONTEXT)),
        KeyBinding::new("alt-shift-home", SelectHome, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-home", SelectHome, Some(CONTEXT)),
        KeyBinding::new("cmd-shift-home", SelectHome, Some(CONTEXT)),
        KeyBinding::new("end", End, Some(CONTEXT)),
        KeyBinding::new("alt-end", End, Some(CONTEXT)),
        KeyBinding::new("ctrl-end", End, Some(CONTEXT)),
        KeyBinding::new("cmd-end", End, Some(CONTEXT)),
        KeyBinding::new("shift-end", SelectEnd, Some(CONTEXT)),
        KeyBinding::new("alt-shift-end", SelectEnd, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-end", SelectEnd, Some(CONTEXT)),
        KeyBinding::new("cmd-shift-end", SelectEnd, Some(CONTEXT)),
        KeyBinding::new("ctrl-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("cmd-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("cmd-shift-a", SelectAll, Some(CONTEXT)),
        KeyBinding::new("ctrl-c", Copy, Some(CONTEXT)),
        KeyBinding::new("cmd-c", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-c", Copy, Some(CONTEXT)),
        KeyBinding::new("cmd-shift-c", Copy, Some(CONTEXT)),
        KeyBinding::new("ctrl-x", Cut, Some(CONTEXT)),
        KeyBinding::new("cmd-x", Cut, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-x", Cut, Some(CONTEXT)),
        KeyBinding::new("cmd-shift-x", Cut, Some(CONTEXT)),
        KeyBinding::new("ctrl-v", Paste, Some(CONTEXT)),
        KeyBinding::new("cmd-v", Paste, Some(CONTEXT)),
        KeyBinding::new("ctrl-shift-v", Paste, Some(CONTEXT)),
        KeyBinding::new("cmd-shift-v", Paste, Some(CONTEXT)),
        KeyBinding::new("enter", Enter, Some(CONTEXT)),
    ];
    // Note: Up/Down stay unbound so one-line fields keep passing them to
    // ancestor list navigation; multiline hosts reach them via `edit_text`.
    bindings.dedup_by(|a, b| a.keystrokes() == b.keystrokes() && a.action().type_id() == b.action().type_id());
    cx.bind_keys(bindings);
}
