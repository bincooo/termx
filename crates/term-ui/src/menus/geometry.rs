//! Menu geometry shared by rows, panels and popup placement.

/// Height shared by top-menu and contextual-menu option rows.
pub const MENU_ROW_HEIGHT: f32 = 31.0;
/// Height consumed by a one-pixel divider with symmetric vertical margins.
pub const MENU_SEPARATOR_HEIGHT: f32 = 9.0;
/// Icon size used by compact context menu rows, matching other main view menus.
pub const MENU_ICON_SIZE: f32 = 14.0;
/// Vertical space inside the common bordered menu surface.
pub const MENU_PANEL_PADDING: f32 = 4.0;
/// Height of the common one-pixel frame on each side.
pub const MENU_PANEL_BORDER: f32 = 1.0;

/// Natural visible panel height, including its frame and symmetric padding.
/// Popup placement and the rendered panel must use the same geometry.
#[must_use]
pub fn menu_panel_height(rows: usize, separators: usize) -> f32 {
    rows as f32 * MENU_ROW_HEIGHT
        + separators as f32 * MENU_SEPARATOR_HEIGHT
        + 2.0 * (MENU_PANEL_PADDING + MENU_PANEL_BORDER)
}

/// Match GPUI's per-length device-pixel rounding when sizing a fixed popup.
/// Rounding the sum instead accumulates an error for each row and separator.
#[must_use]
pub fn menu_panel_height_at_scale(rows: usize, separators: usize, scale: f32) -> f32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let device = |length: f32| (length * scale - 0.5).ceil();
    let border = device(MENU_PANEL_BORDER).max(1.0);
    let separator = device(1.0) + 2.0 * device((MENU_SEPARATOR_HEIGHT - 1.0) / 2.0);
    (rows as f32 * device(MENU_ROW_HEIGHT)
        + separators as f32 * separator
        + 2.0 * (device(MENU_PANEL_PADDING) + border))
        / scale
}
