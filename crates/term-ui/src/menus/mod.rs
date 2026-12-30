//! Compact menu building blocks; routing, placement and state remain with callers.
mod bar;
mod dropdown;
mod geometry;
mod item;
mod panel;
mod rows;

#[cfg(test)]
mod tests;

pub use bar::*;
pub use dropdown::*;
pub use geometry::{
    MENU_ICON_SIZE, MENU_PANEL_BORDER, MENU_PANEL_PADDING, MENU_ROW_HEIGHT, MENU_SEPARATOR_HEIGHT,
    menu_panel_height, menu_panel_height_at_scale,
};
pub use item::MenuItem;
pub use panel::{
    compact_menu_shadow, floating_menu_shadows, menu_panel, native_menu_panel, positioned_menu_panel,
};
pub use rows::{
    MenuRowStyle, check_menu_row, drag_preview, menu_row, menu_scroll_content, menu_separator,
};
