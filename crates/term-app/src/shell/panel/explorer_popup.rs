//! Floating-menu binding and top-layer rendering for the
//! explorer's context menus.
//!
//! The host window stores the binding (bound via the cx
//! window-handle registry) and mounts `context_menu_layer` on its
//! top layer, so the menus escape the explorer panel; entries are
//! built by `ExplorerView`'s `folder_menu_entries` /
//! `profile_menu_entries` in `explorer_v`.

use std::rc::Rc;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point,
    StatefulInteractiveElement, Styled, Window, div,
};
use term_ui::menus::{MenuRowStyle, menu_panel_height, menu_separator, positioned_menu_panel};
use term_ui::primitives::IconName;

/// Click handler of one floating-menu item. Runs after the menu has
/// been unbound (`on_close`); owners typically capture a weak
/// entity of their view and dispatch back into it (with `window`
/// for focus changes).
pub(crate) type FloatingLayerAction = Rc<dyn Fn(&mut Window, &mut App)>;

/// Unbind handler supplied by the host window's top layer: called
/// when a row is picked or the backdrop is clicked.
pub(crate) type FloatingMenuCloseHandler = Rc<dyn Fn(&mut App)>;

/// One clickable floating-menu row, as plain data plus its handler.
pub(crate) struct MenuItem {
    pub icon: Option<IconName>,
    pub label: String,
    pub enabled: bool,
    pub action: FloatingLayerAction,
}

impl MenuItem {
    pub fn new(
        icon: Option<IconName>,
        label: String,
        enabled: bool,
        action: FloatingLayerAction,
    ) -> Self {
        Self {
            icon,
            label,
            enabled,
            action,
        }
    }
}

/// One row of a bound floating menu.
pub(crate) enum MenuEntry {
    Item(MenuItem),
    Separator,
}

/// Floating content bound to a host window's top layer: the rows
/// its owner built plus the window-local click point it anchors to.
pub(crate) struct FloatingLayerBinding {
    entries: Vec<MenuEntry>,
    width: f32,
    x: f32,
    y: f32,
}

impl FloatingLayerBinding {
    /// Bind at a window-space click point with the default width.
    pub fn new(position: Point<Pixels>, entries: Vec<MenuEntry>) -> Self {
        Self {
            entries,
            width: 190.0,
            x: f32::from(position.x),
            y: f32::from(position.y),
        }
    }

}

/// Build the bound floating menu for a host window's top layer, or
/// an empty element when nothing is bound. `content_left` /
/// `content_top` convert the stored window-local click point into
/// the top layer's content-local coordinates; the panel is clamped
/// into the content area instead of the owning panel's bounds.
/// Picking a row (or clicking the backdrop) calls `on_close` first,
/// then the row's own action.
pub(crate) fn context_menu_layer(
    binding: Option<&FloatingLayerBinding>,
    on_close: &FloatingMenuCloseHandler,
    content_left: f32,
    content_top: f32,
    content_width: f32,
    content_height: f32,
    cx: &App,
) -> AnyElement {
    let Some(binding) = binding else {
        return div().into_any_element();
    };
    let width = binding.width;
    let mut item_count = 0;
    let mut separator_count = 0;
    for entry in &binding.entries {
        match entry {
            MenuEntry::Item(_) => item_count += 1,
            MenuEntry::Separator => separator_count += 1,
        }
    }
    let height = menu_panel_height(item_count, separator_count);
    let x = (binding.x - content_left).clamp(4.0, (content_width - width - 4.0).max(4.0));
    let y = (binding.y - content_top).clamp(4.0, (content_height - height - 4.0).max(4.0));

    let mut rows: Vec<AnyElement> = Vec::new();
    for (index, entry) in binding.entries.iter().enumerate() {
        match entry {
            MenuEntry::Separator => rows.push(menu_separator(cx).into_any_element()),
            MenuEntry::Item(item) => {
                let row_close = on_close.clone();
                let row_action = item.action.clone();
                rows.push(
                    MenuRowStyle::Action
                        .row(
                            ("main-floating-layer-item", index),
                            item.icon,
                            item.label.clone(),
                            "",
                            item.enabled,
                            cx,
                        )
                        .on_click(move |_, window, cx| {
                            row_close(cx);
                            row_action(window, cx);
                        })
                        .into_any_element(),
                );
            }
        }
    }

    let panel = positioned_menu_panel("main-floating-layer-panel", cx, x, y, width)
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .children(rows);

    let backdrop_left = on_close.clone();
    let backdrop_right = on_close.clone();
    let backdrop_middle = on_close.clone();
    div()
        .id("main-floating-layer-backdrop")
        .occlude()
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .cursor_default()
        .on_mouse_down(MouseButton::Left, move |_, _, cx| backdrop_left(cx))
        .on_mouse_down(MouseButton::Right, move |_, _, cx| backdrop_right(cx))
        .on_mouse_down(
            MouseButton::Middle,
            move |_, _, cx| backdrop_middle(cx),
        )
        .on_scroll(|_, _, cx| cx.stop_propagation())
        .child(panel)
        .into_any_element()
}
