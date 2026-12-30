//! Bottom status bar: status message (or shortcut-prefix badge), the
//! workspace strip, terminal size/cursor readouts and the key-mode, lock
//! and theme controls. The host pre-formats every label and supplies all
//! actions; `D` is the host's tab-drag payload type for the workspace
//! strip's drop targets.
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point,
    RenderOnce, ScrollDelta, ScrollHandle, SharedString, StatefulInteractiveElement, Styled,
    Window, div, point, px,
};

use crate::buttons::{Button, ButtonVariant};
use crate::layout::{LayoutExt as _, h_stack};
use crate::primitives::{IconName, tinted_icon, with_tooltip};
use crate::theme::to_hsla;

use super::{status_shortcut_badge, status_workspace_width_limit};

/// One workspace chip in the status bar strip.
pub struct WorkspaceChip {
    pub name: SharedString,
    pub active: bool,
}

/// Snapshot for the status bar. `badge` replaces the message text with a
/// shortcut-prefix badge when `Some`.
#[derive(gpui::IntoElement)]
pub struct StatusBar<D: 'static> {
    pub message: SharedString,
    pub badge: Option<SharedString>,
    pub size_text: String,
    pub cursor_text: String,
    pub key_mode_label: SharedString,
    pub key_mode_tip: SharedString,
    pub lock_tip: SharedString,
    pub theme_icon: IconName,
    pub theme_tip: String,
    pub workspaces: Vec<WorkspaceChip>,
    pub workspace_scroll: ScrollHandle,
    pub width: f32,
    pub height: f32,
    pub on_workspace_click: Rc<dyn Fn(usize, usize, &mut Window, &mut App)>,
    pub on_workspace_context: Rc<dyn Fn(usize, Point<Pixels>, &mut Window, &mut App)>,
    pub on_workspace_drop: Option<Rc<dyn Fn(&D, usize, &mut Window, &mut App)>>,
    pub drag_highlight: Option<Rc<dyn Fn(&D, usize) -> bool>>,
    pub on_key_mode_click: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_lock_click: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_lock_setup: Rc<dyn Fn(&mut Window, &mut App)>,
    pub on_theme_click: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl<D: 'static> RenderOnce for StatusBar<D> {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let StatusBar {
            message,
            badge,
            size_text,
            cursor_text,
            key_mode_label,
            key_mode_tip,
            lock_tip,
            theme_icon,
            theme_tip,
            workspaces,
            workspace_scroll,
            width,
            height,
            on_workspace_click,
            on_workspace_context,
            on_workspace_drop,
            drag_highlight,
            on_key_mode_click,
            on_lock_click,
            on_lock_setup,
            on_theme_click,
        } = self;

        let drag_color = to_hsla(ui.control_focus);
        let chips: Vec<_> = workspaces
            .into_iter()
            .enumerate()
            .map(|(idx, chip)| {
                let drop_cb = on_workspace_drop.clone();
                let highlight = drag_highlight.clone();
                let click_cb = on_workspace_click.clone();
                let context_cb = on_workspace_context.clone();
                div()
                    .id(("status-window", idx))
                    .h(px(23.0))
                    .px(px(8.0))
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .row_center()
                    .bg(if chip.active {
                        to_hsla(ui.active)
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(to_hsla(if chip.active { ui.ink } else { ui.muted }))
                    .hover(|s| s.bg(to_hsla(ui.hover)))
                    .cursor_pointer()
                    .when(drop_cb.is_some(), move |el| {
                        el.drag_over::<D>(move |style, drag, _, _| {
                            if highlight.as_ref().is_some_and(|h| h(drag, idx)) {
                                style.border_b_2().border_color(drag_color)
                            } else {
                                style
                            }
                        })
                        .on_drop(move |drag: &D, window, cx| {
                            if let Some(cb) = &drop_cb {
                                cb(drag, idx, window, cx);
                            }
                        })
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        move |ev, window, cx| click_cb(idx, ev.click_count, window, cx),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        move |ev, window, cx| context_cb(idx, ev.position, window, cx),
                    )
                    .child(chip.name)
                    .into_any_element()
            })
            .collect();

        let scroll_handle = workspace_scroll.clone();
        div()
            .h(px(height))
            .w_full()
            .overflow_hidden()
            .flex_shrink_0()
            .bg(to_hsla(ui.status_bar_bg))
            .border_t_1()
            .border_color(to_hsla(ui.status_bar_line))
            .px(px(10.0))
            .row_center()
            .justify_between()
            .ui_text(11.0, ui.status_bar_ink)
            .child(
                // Left: activity glyph + status message (or prefix badge).
                div()
                    .flexible_width()
                    .overflow_hidden()
                    .row_center()
                    .gap(px(8.0))
                    .child(
                        tinted_icon(IconName::Activity, 15.0, to_hsla(ui.status_bar_ink))
                            .flex_shrink_0(),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .when(badge.is_some(), |el| {
                                el.child(status_shortcut_badge(
                                    badge.clone().unwrap_or_default(),
                                    cx,
                                ))
                            })
                            .when(badge.is_none(), |el| el.child(message.clone())),
                    ),
            )
            .child(
                // Right: workspace strip | size | cursor | key mode | lock | theme
                h_stack()
                    .min_w_0()
                    .max_w(px((width - 120.0).max(0.0)))
                    .flex_shrink_0()
                    .overflow_hidden()
                    .gap(px(14.0))
                    .child(
                        div()
                            .h_full()
                            .min_w_0()
                            .flex_shrink_1()
                            .row_center()
                            .gap(px(1.0))
                            .child(
                                div()
                                    .id("status-workspace-scroll")
                                    .h_full()
                                    .min_w_0()
                                    .max_w(px(status_workspace_width_limit(width)))
                                    .overflow_x_scroll()
                                    .track_scroll(&scroll_handle)
                                    .on_scroll(move |ev, window, cx| {
                                        let (dx, dy) = match ev.delta {
                                            ScrollDelta::Lines(pt) => {
                                                (pt.x * 32.0, pt.y * 32.0)
                                            }
                                            ScrollDelta::Pixels(pt) => {
                                                (pt.x / px(1.0), pt.y / px(1.0))
                                            }
                                        };
                                        let delta = if dx.abs() > 0.1 { dx } else { dy };
                                        if delta.abs() > 0.1 {
                                            let current = scroll_handle.offset();
                                            let max_x = scroll_handle.max_offset().x / px(1.0);
                                            scroll_handle.set_offset(point(
                                                px(((current.x / px(1.0)) + delta)
                                                    .clamp(-max_x, 0.0)),
                                                current.y,
                                            ));
                                            cx.stop_propagation();
                                            window.refresh();
                                        }
                                    })
                                    .row_center()
                                    .children(chips),
                            ),
                    )
                    .child(size_text)
                    .child(cursor_text)
                    .when(!key_mode_label.is_empty(), |el| el.child(with_tooltip(
                        h_stack()
                            .id("status-key-mode")
                            .px(px(5.0))
                            .h(px(20.0))
                            .hover(|s| s.bg(to_hsla(ui.hover)))
                            .cursor_pointer()
                            .text_color(to_hsla(ui.status_bar_ink))
                            .on_click(move |_, window, cx| on_key_mode_click(window, cx))
                            .child(key_mode_label),
                        key_mode_tip,
                    )))
                    .child(
                        Button::new("status-lock", ButtonVariant::Ghost)
                            .w(px(24.0))
                            .h(px(20.0))
                            .prefix(tinted_icon(
                                IconName::Lock,
                                14.5,
                                to_hsla(ui.status_bar_ink),
                            ))
                            .tooltip(lock_tip)
                            .on_mouse_down(
                                MouseButton::Right,
                                move |_, window, cx| on_lock_setup(window, cx),
                            )
                            .on_click(move |_, window, cx| on_lock_click(window, cx)),
                    )
                    .child(
                        Button::new("status-theme", ButtonVariant::Ghost)
                            .w(px(24.0))
                            .h(px(20.0))
                            .prefix(tinted_icon(
                                theme_icon,
                                14.5,
                                to_hsla(ui.status_theme_ink),
                            ))
                            .tooltip(theme_tip)
                            .on_click(move |_, window, cx| on_theme_click(window, cx)),
                    ),
            )
    }
}
