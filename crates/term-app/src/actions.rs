//! Global GPUI `actions!` & keymap bindings (`oxideterm` + `TermX` shortcut conventions).

use gpui::{App, KeyBinding, actions};

/// Key context for commands owned by the focused terminal view.
pub const TERMINAL_KEY_CONTEXT: &str = "TermxTerminal";
/// Additional context used only while a terminal selection exists.
pub const TERMINAL_SELECTION_KEY_CONTEXT: &str = "TermxTerminalSelection";
/// Both contexts are present together so selection does not disable other commands.
pub const TERMINAL_WITH_SELECTION_KEY_CONTEXT: &str =
    "TermxTerminal TermxTerminalSelection";

actions!(
    termx,
    [
        ToggleCommandPalette,
        ToggleLeftPanel,
        ToggleRightPanel,
        ToggleFooterPanel,
        ToggleTerminalFullscreen,
        ToggleFocusMode,
        IncreaseFontSize,
        DecreaseFontSize,
        ResetFontSize,
        PreviousWindow,
        NextWindow,
        SelectWindow1,
        SelectWindow2,
        SelectWindow3,
        SelectWindow4,
        SelectWindow5,
        SelectWindow6,
        SelectWindow7,
        SelectWindow8,
        SelectWindow9,
        QuitApp,
        TerminalCopySelection,
        TerminalPasteClipboard,
        TerminalClearScrollback,
        TerminalClearSelection,
    ]
);

pub fn register_keybindings(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("ctrl-shift-p", ToggleCommandPalette, None),
        KeyBinding::new("ctrl-shift-b", ToggleLeftPanel, None),
        KeyBinding::new("ctrl-alt-m", ToggleRightPanel, None),
        KeyBinding::new("ctrl-shift-m", ToggleRightPanel, None),
        KeyBinding::new("ctrl-j", ToggleFooterPanel, None),
        KeyBinding::new("f11", ToggleTerminalFullscreen, None),
        KeyBinding::new("ctrl-shift-f", ToggleFocusMode, None),
        KeyBinding::new("ctrl-=", IncreaseFontSize, None),
        KeyBinding::new("ctrl--", DecreaseFontSize, None),
        KeyBinding::new("ctrl-0", ResetFontSize, None),
        KeyBinding::new("ctrl-shift-pageup", PreviousWindow, None),
        KeyBinding::new("ctrl-shift-pagedown", NextWindow, None),
        KeyBinding::new("ctrl-shift-1", SelectWindow1, None),
        KeyBinding::new("ctrl-shift-2", SelectWindow2, None),
        KeyBinding::new("ctrl-shift-3", SelectWindow3, None),
        KeyBinding::new("ctrl-shift-4", SelectWindow4, None),
        KeyBinding::new("ctrl-shift-5", SelectWindow5, None),
        KeyBinding::new("ctrl-shift-6", SelectWindow6, None),
        KeyBinding::new("ctrl-shift-7", SelectWindow7, None),
        KeyBinding::new("ctrl-shift-8", SelectWindow8, None),
        KeyBinding::new("ctrl-shift-9", SelectWindow9, None),
        KeyBinding::new("ctrl-q", QuitApp, None),
        KeyBinding::new("alt-f4", QuitApp, None),
    ]);

    // Terminal commands are scoped so they do not intercept input fields or
    // other widgets. Plain Ctrl+C/Ctrl+L deliberately remain terminal input.
    cx.bind_keys([
        KeyBinding::new(
            "ctrl-shift-c",
            TerminalCopySelection,
            Some(TERMINAL_KEY_CONTEXT),
        ),
        KeyBinding::new(
            "cmd-shift-c",
            TerminalCopySelection,
            Some(TERMINAL_KEY_CONTEXT),
        ),
        KeyBinding::new(
            "ctrl-shift-v",
            TerminalPasteClipboard,
            Some(TERMINAL_KEY_CONTEXT),
        ),
        KeyBinding::new(
            "cmd-shift-v",
            TerminalPasteClipboard,
            Some(TERMINAL_KEY_CONTEXT),
        ),
        KeyBinding::new(
            "ctrl-shift-l",
            TerminalClearScrollback,
            Some(TERMINAL_KEY_CONTEXT),
        ),
        // This context is present only while a selection exists. With no
        // selection, Escape falls through to the terminal byte encoder.
        KeyBinding::new(
            "escape",
            TerminalClearSelection,
            Some(TERMINAL_SELECTION_KEY_CONTEXT),
        ),
    ]);
}
