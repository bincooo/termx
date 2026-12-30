//! Top menu bar shell: menu titles with bounds probes and the trailing
//! tool buttons. Row data, open-state and command dispatch stay with the
//! host, which receives menu/tool clicks through the snapshot callbacks.
use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    App, Bounds, Hsla, InteractiveElement, MouseButton, ParentElement, Pixels, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, linear_color_stop,
    linear_gradient, px,
};

use crate::layout::{LayoutExt as _, h_stack};
use crate::primitives::{IconName, tinted_icon, with_tooltip};
use crate::theme::to_hsla;

/// Left padding of the menu bar.
pub const MENU_BAR_LEFT: f32 = 6.0;
/// Horizontal gap between top-level menu titles.
pub const MENU_BAR_GAP: f32 = 2.0;

/// One top-level menu title. `bounds` is the host-owned probe cell the
/// rendered title reports its bounds into (for native popup anchoring).
pub struct MenuBarEntry {
    pub label: SharedString,
    pub tooltip: SharedString,
    pub width: f32,
    pub is_open: bool,
    pub bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

/// One trailing tool button (icon-only or icon + label), colors pre-resolved
/// by the host.
pub struct MenuToolButton {
    pub id: &'static str,
    pub icon: IconName,
    pub label: Option<SharedString>,
    pub tooltip: SharedString,
    pub bg: Hsla,
    pub ink: Hsla,
    pub label_ink: term_theme::ColorRgba,
    pub hover_bg: Hsla,
    pub hover_ink: Option<Hsla>,
    pub active_bg: Hsla,
    pub icon_only: bool,
}

/// Snapshot for the menu bar. Menu clicks report the entry index; tool
/// clicks report the button id.
#[derive(gpui::IntoElement)]
pub struct MenuBar {
    pub menus: Vec<MenuBarEntry>,
    pub tools: Vec<MenuToolButton>,
    pub height: f32,
    pub on_menu_click: Rc<dyn Fn(usize, &mut Window, &mut App)>,
    pub on_tool_click: Rc<dyn Fn(&'static str, &mut Window, &mut App)>,
    pub on_tool_right_click: Option<Rc<dyn Fn(&'static str, &mut Window, &mut App)>>,
}

impl RenderOnce for MenuBar {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let menu_hover = to_hsla(ui.active);
        // Gold paints the bar with a static top-lit gradient; the other
        // themes keep the solid token so their flat chrome is unchanged.
        let menu_bar_fill = ui
            .menu_bar_gradient
            .map(|(top, bottom)| {
                linear_gradient(
                    180.0,
                    linear_color_stop(to_hsla(top), 0.0),
                    linear_color_stop(to_hsla(bottom), 1.0),
                )
            })
            .unwrap_or_else(|| to_hsla(ui.menu_bar_bg).into());

        let on_menu_click = self.on_menu_click.clone();
        let entries = self.menus.into_iter().enumerate().map(|(idx, entry)| {
            let MenuBarEntry {
                label,
                tooltip,
                width,
                is_open,
                bounds,
            } = entry;
            let probe = bounds.clone();
            let on_click = on_menu_click.clone();
            with_tooltip(
                div()
                    .id(("menu-top", idx))
                    .relative()
                    .child(
                        gpui::canvas(
                            move |b, _, _| probe.set(Some(b)),
                            |_, (), _, _| {},
                        )
                        .absolute()
                        .top_0()
                        .left_0()
                        .size_full(),
                    )
                    .w(px(width))
                    .flex_shrink_0()
                    .h_full()
                    .row_center()
                    .justify_center()
                    .bg(if is_open {
                        menu_hover
                    } else {
                        gpui::transparent_black()
                    })
                    .text_size(crate::typography::ui_text_size(11.5))
                    .font_weight(gpui::FontWeight::NORMAL)
                    .text_color(to_hsla(ui.menu_item_ink))
                    .hover(move |s| s.bg(menu_hover))
                    .active(|s| s.bg(to_hsla(ui.active)))
                    .cursor_pointer()
                    .on_click(move |_, window, cx| on_click(idx, window, cx))
                    .child(label),
                tooltip,
            )
        });

        let on_tool_click = self.on_tool_click.clone();
        let on_tool_right_click = self.on_tool_right_click.clone();
        let tools = self.tools.into_iter().map(|tool| {
            let MenuToolButton {
                id,
                icon,
                label,
                tooltip,
                bg,
                ink,
                label_ink,
                hover_bg,
                hover_ink,
                active_bg,
                icon_only,
            } = tool;
            let click_cb = on_tool_click.clone();
            let right_cb = on_tool_right_click.clone();
            let mut el = h_stack()
                .id(id)
                .h_full()
                .justify_center()
                .bg(bg)
                .hover(move |s| {
                    let s = s.bg(hover_bg);
                    match hover_ink {
                        Some(c) => s.text_color(c),
                        None => s,
                    }
                })
                .active(move |s| s.bg(active_bg))
                .cursor_pointer()
                .on_click(move |_, window, cx| click_cb(id, window, cx));
            if icon_only {
                el = el.w(px(28.0));
            } else {
                el = el.px(px(7.0)).gap(px(4.0)).row_center().ui_text(11.5, label_ink);
            }
            let right_cb2 = right_cb.clone();
            el = el.when(right_cb.is_some(), move |el| {
                el.on_mouse_down(MouseButton::Right, move |_, window, cx| {
                    if let Some(cb) = &right_cb2 {
                        cb(id, window, cx);
                    }
                })
            });
            let el = el.child(tinted_icon(icon, 14.0, ink));
            let el = match label {
                Some(label) => el.child(label),
                None => el,
            };
            with_tooltip(el, tooltip)
        });

        div()
            .h(px(self.height))
            .w_full()
            .flex_shrink_0()
            .bg(menu_bar_fill)
            .border_b_1()
            .border_color(to_hsla(ui.menu_bar_line))
            .pl(px(MENU_BAR_LEFT))
            .pr(px(4.0))
            .flex()
            .items_stretch()
            .justify_between()
            .child(
                // Top menus open and switch only on click.
                div()
                    .h_full()
                    .flex()
                    .items_stretch()
                    .gap(px(MENU_BAR_GAP))
                    .children(entries),
            )
            .child(
                // Right-side tool buttons (borderless, full row height).
                div()
                    .h_full()
                    .flex()
                    .items_stretch()
                    .gap(px(2.0))
                    .children(tools),
            )
    }
}
