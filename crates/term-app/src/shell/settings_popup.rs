//! Floating-dropdown binding and top-layer rendering for a panel's
//! settings menu.
//!
//! Same paradigm as the explorer context menus
//! (`panel::explorer_popup`): `PanelView` owns the open mirror (for
//! the settings button highlight), its tabs and the settings-button
//! bounds probe; clicking the settings button binds a
//! [`PanelSettingsBinding`] snapshot to the main window through the
//! cx window-handle registry, `MainView` stores it and mounts
//! [`settings_layer`] on its detached top layer, and the host
//! supplies the close handler that unbinds the binding and clears
//! the owner's mirror. Hover state lives in the binding; picking a
//! row closes first, then dispatches back into `PanelView`.

use std::rc::Rc;

use gpui::{
    AnyElement, App, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled,
    WeakEntity, Window, div,
};
use term_ui::menus::{
    MENU_PANEL_BORDER, MENU_PANEL_PADDING, MenuClickHandler, MenuDropdown, MenuHoverHandler,
    MenuItem, MenuRowData, menu_panel_height_at_scale,
};
use term_ui::primitives::IconName;
use term_ui::theme::to_hsla;

use super::MainView;
use super::panel::explorer_popup::FloatingMenuCloseHandler;
use super::panel_v::{PanelEvent, PanelRef, PanelTab, PanelView};

/// Fixed width of the panel settings dropdown.
const PANEL_WIDTH: f32 = 180.0;

/// One row of the settings dropdown, built by the owning panel.
#[derive(Clone)]
pub(crate) struct PanelSettingRow {
    pub action: usize,
    pub label: String,
    pub icon: Option<IconName>,
    pub checked: bool,
}

/// Snapshot of an open panel settings dropdown, bound to the main
/// window's top layer: the rows and settings-button anchor its
/// owner captured when it opened, plus its hover state.
pub(crate) struct PanelSettingsBinding {
    pub(super) panel_ref: PanelRef,
    rows: Vec<Option<PanelSettingRow>>,
    /// Settings-button bounds in window space, captured at open time.
    anchor_x: f32,
    anchor_y: f32,
    anchor_width: f32,
    anchor_height: f32,
    panel_id: &'static str,
    scroll_id: &'static str,
    anim_seq: u64,
    hovered_row: Option<usize>,
}

impl PanelSettingsBinding {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        panel_ref: PanelRef,
        rows: Vec<Option<PanelSettingRow>>,
        anchor: (f32, f32, f32, f32),
        panel_id: &'static str,
        scroll_id: &'static str,
        anim_seq: u64,
    ) -> Self {
        Self {
            panel_ref,
            rows,
            anchor_x: anchor.0,
            anchor_y: anchor.1,
            anchor_width: anchor.2,
            anchor_height: anchor.3,
            panel_id,
            scroll_id,
            anim_seq,
            hovered_row: None,
        }
    }
}

/// Build the bound panel settings dropdown for the host window's
/// top layer: a full-window click-away backdrop with the panel
/// anchored under the settings button. `content_left` /
/// `content_top` convert the stored window-space anchor into the
/// top layer's content-local coordinates; the panel is right-aligned
/// with the button and clamped into the content area. Picking a row
/// (or the backdrop) calls `on_close` first, then the row's own
/// dispatch into the owning panel.
#[allow(clippy::too_many_arguments)]
pub(crate) fn settings_layer(
    binding: &PanelSettingsBinding,
    on_close: &FloatingMenuCloseHandler,
    main: &WeakEntity<MainView>,
    panel: &WeakEntity<PanelView>,
    content_left: f32,
    content_top: f32,
    win_w: f32,
    win_h: f32,
    window: &mut Window,
    cx: &App,
) -> AnyElement {
    let ui = term_ui::theme::Theme::get(cx).ui;
    let family = MainView::ui_font_family(window);
    let panel_width = PANEL_WIDTH;
    let button_x = binding.anchor_x - content_left;
    let button_y = binding.anchor_y - content_top;
    let button_width = binding.anchor_width;
    let button_height = binding.anchor_height;

    let rows: Vec<Option<MenuRowData<usize, ()>>> = binding
        .rows
        .iter()
        .map(|row| {
            row.as_ref().map(|row| MenuRowData {
                item: MenuItem {
                    action: row.action,
                    label: row.label.clone(),
                    icon: row.icon,
                    shortcut: "",
                    checked: row.checked,
                    disabled: false,
                    submenu: None,
                },
                label: row.label.clone().into(),
                raw: false,
            })
        })
        .collect();
    let height = menu_panel_height_at_scale(3, 1, window.scale_factor())
        .min((win_h - 8.0).max(80.0));
    let top = (button_y + button_height + 4.0).clamp(4.0, (win_h - height - 4.0).max(4.0));
    // Right-align the floating panel with the settings button, then keep
    // it inside the usable window rather than letting it cover the chrome.
    let left = (button_x + button_width - panel_width)
        .clamp(4.0, (win_w - panel_width - 4.0).max(4.0));

    let main_hover = main.clone();
    let on_hover: MenuHoverHandler<usize, ()> =
        Rc::new(move |code, _, _, _, entered, _, app| {
            let _ = main_hover.update(app, |main, cx| {
                let Some(binding) = main.panel_settings_layer.as_mut() else {
                    return;
                };
                let next = if entered {
                    Some(code)
                } else if binding.hovered_row == Some(code) {
                    None
                } else {
                    binding.hovered_row
                };
                if binding.hovered_row != next {
                    binding.hovered_row = next;
                    cx.notify();
                }
            });
        });
    let owner_click = panel.clone();
    let close_click = on_close.clone();
    let panel_ref = binding.panel_ref;
    let on_click: MenuClickHandler<usize, ()> =
        Rc::new(move |code, _, _, _, _, app| {
            close_click(app);
            let _ = owner_click.update(app, |this, cx| {
                match code {
                    0 => cx.emit(PanelEvent::Split(panel_ref)),
                    1 => this.select_tab(PanelTab::Explorer, cx),
                    2 => this.select_tab(PanelTab::Files, cx),
                    _ => {}
                }
                cx.notify();
            });
        });

    let dropdown = MenuDropdown {
        panel_id: binding.panel_id,
        scroll_id: binding.scroll_id,
        id_prefix: "panel-settings-item",
        rows,
        top,
        left,
        width: panel_width,
        height,
        start_y: top + MENU_PANEL_PADDING + MENU_PANEL_BORDER,
        hovered: binding.hovered_row,
        open_submenu: None,
        hover_bg: to_hsla(ui.menu_hover),
        mono_font: family,
        anim_seq: binding.anim_seq,
        on_hover,
        on_click,
        submenu: None,
    };

    let backdrop_left = on_close.clone();
    let backdrop_right = on_close.clone();
    let backdrop_middle = on_close.clone();
    div()
        .id("panel-settings-backdrop")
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
        .child(dropdown)
        .into_any_element()
}
