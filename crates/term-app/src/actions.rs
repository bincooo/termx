//! Global GPUI `actions!` & keymap bindings (`oxideterm` + `TermX` shortcut conventions).

use gpui::{App, KeyBinding, actions};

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
}
