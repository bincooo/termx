use std::{cell::Cell, rc::Rc};

use gpui::{
    AnyElement, App, Bounds, Context, EventEmitter, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, StatefulInteractiveElement, Styled, Window,
    canvas, div, prelude::FluentBuilder, px,
};
use term_i18n::i18n;
use term_theme::ThemeMode;
use term_ui::menus::{
    MENU_PANEL_BORDER, MENU_PANEL_PADDING, MenuClickHandler, MenuDropdown, MenuHoverHandler,
    MenuItem, MenuRowData, menu_panel_height_at_scale,
};
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::theme::to_hsla;

use super::workspace::PaneZone;

/// Identifies one rendered panel instance within a zone. Index zero is the
/// original panel; index one is the empty panel created by `Split`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PanelRef {
    pub zone: PaneZone,
    pub index: usize,
}

/// Events emitted by a panel to its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PanelEvent {
    Close(PanelRef),
    SettingsOpened(PanelRef),
    Split(PanelRef),
}

impl EventEmitter<PanelEvent> for PanelView {}

/// A left, right, or footer panel frame and its header.
pub struct PanelView {
    zone: PaneZone,
    index: usize,
    size: f32,
    split_pane: bool,
    settings_menu_open: bool,
    settings_bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    hovered_settings_row: Option<usize>,
    settings_anim_seq: u64,
}

fn close_settings(host: &gpui::WeakEntity<PanelView>, app: &mut App) {
    let _ = host.update(app, |this, cx| {
        this.settings_menu_open = false;
        this.hovered_settings_row = None;
        cx.notify();
    });
}

fn backdrop_close_handler(
    host: gpui::WeakEntity<PanelView>,
) -> impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static {
    move |_, _, app| close_settings(&host, app)
}

impl PanelView {
    pub fn new(zone: PaneZone, size: f32) -> Self {
        Self {
            zone,
            index: 0,
            size,
            split_pane: false,
            settings_menu_open: false,
            settings_bounds: Rc::new(Cell::new(None)),
            hovered_settings_row: None,
            settings_anim_seq: 0,
        }
    }

    pub fn new_split(zone: PaneZone, size: f32) -> Self {
        let mut panel = Self::new(zone, size);
        panel.index = 1;
        panel.split_pane = true;
        panel
    }

    fn panel_ref(&self) -> PanelRef {
        PanelRef {
            zone: self.zone,
            index: self.index,
        }
    }

    pub(super) fn set_split_pane(&mut self, split_pane: bool, cx: &mut Context<Self>) {
        if self.split_pane != split_pane {
            self.split_pane = split_pane;
            cx.notify();
        }
    }

    pub(super) fn settings_menu_open(&self) -> bool {
        self.settings_menu_open
    }

    pub(super) fn close_settings_menu(&mut self, cx: &mut Context<Self>) {
        if !self.settings_menu_open && self.hovered_settings_row.is_none() {
            return;
        }
        self.settings_menu_open = false;
        self.hovered_settings_row = None;
        cx.notify();
    }

    pub(super) fn set_size(&mut self, size: f32, cx: &mut Context<Self>) {
        if self.size != size {
            self.size = size;
            cx.notify();
        }
    }

    /// Floating settings menu for this panel. The parent mounts the returned
    /// layer above the workspace so the panel's overflow clipping cannot cut
    /// off the menu. Coordinates are content-local, like `MenuBarView`'s layer.
    pub(super) fn settings_dropdown_layer(
        &self,
        content_left: f32,
        content_top: f32,
        win_w: f32,
        win_h: f32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let ui = term_ui::theme::Theme::get(cx).ui;
        let family = super::MainView::ui_font_family(window);
        let mono_font = family.clone();
        let panel_width = 180.0_f32;
        let (button_x, button_y, button_width, button_height) =
            if let Some(bounds) = self.settings_bounds.get() {
                (
                    f32::from(bounds.origin.x) - content_left,
                    f32::from(bounds.origin.y) - content_top,
                    f32::from(bounds.size.width),
                    f32::from(bounds.size.height),
                )
            } else {
                // The bounds probe is populated by the settings button's first
                // paint. Use the click position as a safe fallback.
                let position = window.mouse_position();
                (
                    f32::from(position.x) - content_left,
                    f32::from(position.y) - content_top,
                    24.0,
                    24.0,
                )
            };

        // Only Split and its separator are populated for now. The multi-select
        // rows shown in the reference are intentionally left for a later change.
        let label = i18n("panel.settings.split").to_owned();
        let rows: Vec<Option<MenuRowData<usize, ()>>> = vec![
            Some(MenuRowData {
                item: MenuItem {
                    action: 0,
                    label: label.clone(),
                    icon: Some(IconName::SplitRow),
                    shortcut: "",
                    checked: false,
                    disabled: false,
                    submenu: None,
                },
                label: label.into(),
                raw: false,
            }),
            None,
        ];
        let height = menu_panel_height_at_scale(1, 1, window.scale_factor())
            .min((win_h - 8.0).max(80.0));
        let top = (button_y + button_height + 4.0)
            .clamp(4.0, (win_h - height - 4.0).max(4.0));
        // Right-align the floating panel with the settings button, then keep
        // it inside the usable window rather than letting it cover the chrome.
        let left = (button_x + button_width - panel_width)
            .clamp(4.0, (win_w - panel_width - 4.0).max(4.0));
        let (panel_id, scroll_id) = match self.zone {
            PaneZone::Left => ("left-panel-settings-dropdown", "left-panel-settings-scroll"),
            PaneZone::Right => (
                "right-panel-settings-dropdown",
                "right-panel-settings-scroll",
            ),
            PaneZone::Footer => (
                "footer-panel-settings-dropdown",
                "footer-panel-settings-scroll",
            ),
        };

        let host = cx.weak_entity();
        let on_hover: MenuHoverHandler<usize, ()> =
            Rc::new(move |code, _, _, _, entered, _, app| {
                let _ = host.update(app, |this, cx| {
                    let next = if entered {
                        Some(code)
                    } else if this.hovered_settings_row == Some(code) {
                        None
                    } else {
                        this.hovered_settings_row
                    };
                    if this.hovered_settings_row != next {
                        this.hovered_settings_row = next;
                        cx.notify();
                    }
                });
            });
        let host = cx.weak_entity();
        let panel_ref = self.panel_ref();
        let on_click: MenuClickHandler<usize, ()> =
            Rc::new(move |code, _, _, _, _, app| {
                let _ = host.update(app, |this, cx| {
                    this.settings_menu_open = false;
                    this.hovered_settings_row = None;
                    if code == 0 {
                        cx.emit(PanelEvent::Split(panel_ref));
                    }
                    cx.notify();
                });
            });

        let dropdown = MenuDropdown {
            panel_id,
            scroll_id,
            id_prefix: "panel-settings-item",
            rows,
            top,
            left,
            width: panel_width,
            height,
            start_y: top + MENU_PANEL_PADDING + MENU_PANEL_BORDER,
            hovered: self.hovered_settings_row,
            open_submenu: None,
            hover_bg: to_hsla(ui.menu_hover),
            mono_font,
            anim_seq: self.settings_anim_seq,
            on_hover,
            on_click,
            submenu: None,
        };

        div()
            .id("panel-settings-backdrop")
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .cursor_default()
            .on_mouse_down(MouseButton::Left, backdrop_close_handler(cx.weak_entity()))
            .on_mouse_down(MouseButton::Right, backdrop_close_handler(cx.weak_entity()))
            .on_mouse_down(MouseButton::Middle, backdrop_close_handler(cx.weak_entity()))
            .on_scroll(|_, _, cx| cx.stop_propagation())
            .child(dropdown)
            .into_any_element()
    }

}

impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (theme_mode, ui) = {
            let theme = term_ui::theme::Theme::get(cx);
            (theme.mode, theme.ui)
        };
        let header_height = term_theme::Theme::for_mode(theme_mode).metrics.pane_title_height;
        let zone = self.zone;
        let panel_ref = self.panel_ref();
        let size = self.size;
        let split_pane = self.split_pane;
        let host = cx.weak_entity();
        let settings_host = cx.weak_entity();
        let settings_probe = self.settings_bounds.clone();
        let settings_open = self.settings_menu_open;
        let (panel_id, header_id, settings_id, close_id) = match zone {
            PaneZone::Left => (
                "left-panel",
                "left-panel-header",
                "left-pane-settings",
                "left-pane-close",
            ),
            PaneZone::Right => (
                "right-panel",
                "right-panel-header",
                "right-pane-settings",
                "right-pane-close",
            ),
            PaneZone::Footer => (
                "footer-panel",
                "footer-panel-header",
                "footer-pane-settings",
                "footer-pane-close",
            ),
        };
        // Keep primary and split-pane element IDs distinct while both are visible.
        let panel_id = (panel_id, self.index);
        let header_id = (header_id, self.index);
        let settings_id = (settings_id, self.index);
        let close_id = (close_id, self.index);
        let header_bg = if theme_mode == ThemeMode::Light {
            ui.panel_2
        } else {
            ui.panel
        };
        let header = div()
            .id(header_id)
            .h(px(header_height))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .pr(px(4.0))
            .bg(to_hsla(header_bg))
            .border_b_1()
            .border_color(to_hsla(ui.line))
            // Left side intentionally empty: reserved for future tab expansion.
            .child(div().flex_1())
            .child(
                div()
                    .id(settings_id)
                    .relative()
                    .w(px(24.0))
                    .h(px(24.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .bg(if settings_open {
                        to_hsla(ui.active)
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|s| s.bg(to_hsla(ui.hover)))
                    .on_click(move |_, _window, app| {
                        let _ = settings_host.update(app, |this, cx| {
                            this.settings_menu_open = !this.settings_menu_open;
                            this.hovered_settings_row = None;
                            if this.settings_menu_open {
                                this.settings_anim_seq = this.settings_anim_seq.wrapping_add(1);
                                cx.emit(PanelEvent::SettingsOpened(panel_ref));
                            }
                            cx.notify();
                        });
                    })
                    .child(
                        canvas(
                            move |bounds, _, _| settings_probe.set(Some(bounds)),
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .child(tinted_icon(IconName::Settings, 14.0, to_hsla(ui.muted))),
            )
            .child(
                div()
                    .id(close_id)
                    .w(px(24.0))
                    .h(px(24.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(to_hsla(ui.hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        move |_event, _window, app| {
                            let _ = host.update(app, |this, cx| {
                                this.settings_menu_open = false;
                                this.hovered_settings_row = None;
                                cx.emit(PanelEvent::Close(panel_ref));
                            });
                        },
                    )
                    .child(tinted_icon(IconName::Close, 14.0, to_hsla(ui.muted))),
            );

        div()
            .id(panel_id)
            .flex_shrink_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .relative()
            .bg(to_hsla(ui.panel))
            .child(header)
            .child(div().flex_1().w_full().overflow_hidden())
            .when(split_pane, |el| {
                el.w_full().h_full()
            })
            .when(!split_pane && zone == PaneZone::Footer, |el| {
                el.w_full().h(px(size))
            })
            .when(!split_pane && zone != PaneZone::Footer, |el| {
                el.w(px(size)).h_full()
            })
    }
}
