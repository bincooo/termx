//! Generic mouse-event guards for GPUI elements.
//!
//! These are the reusable `on_mouse_down` / `on_click` handlers behind the
//! Metro chrome: hit areas that must swallow the event instead of letting it
//! bubble to the surface below, native buttons that must not take text
//! input, and titlebars that start a window move.
use gpui::{App, ClickEvent, MouseDownEvent, Window};

/// `on_mouse_down` handler that only stops propagation.
pub fn stop_mouse_down(_: &MouseDownEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// `on_click` handler that only stops propagation.
pub fn stop_click(_: &ClickEvent, _: &mut Window, cx: &mut App) {
    cx.stop_propagation();
}

/// `on_mouse_down` handler that prevents the default (focus/text-input)
/// handling, used by native buttons.
pub fn prevent_default_down(_: &MouseDownEvent, window: &mut Window, _: &mut App) {
    window.prevent_default();
}

/// `on_mouse_down` handler that starts moving the window, used by dialog
/// titlebar drag regions.
pub fn start_window_move(_: &MouseDownEvent, window: &mut Window, _: &mut App) {
    window.start_window_move();
}
