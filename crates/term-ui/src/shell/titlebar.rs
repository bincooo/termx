//! Custom-decorated window title bar: left drag grip, centered title and
//! the minimize/maximize/close controls. Minimize and maximize are pure
//! window operations; the host supplies the title text and close action.
use std::rc::Rc;

use gpui::{
    App, InteractiveElement, MouseButton, ParentElement, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, div, px,
};

use crate::buttons::{Button, ButtonVariant, window_close_button};
use crate::layout::{LayoutExt as _, h_stack};
use crate::primitives::{IconName, tinted_icon, with_tooltip};
use crate::theme::to_hsla;

/// Snapshot for [`WindowChrome`]. Tooltip strings arrive pre-translated.
#[derive(gpui::IntoElement)]
pub struct WindowChrome {
    pub title: SharedString,
    pub height: f32,
    pub light_theme: bool,
    pub minimize_tip: SharedString,
    pub maximize_tip: SharedString,
    pub restore_tip: SharedString,
    pub close_tip: SharedString,
    /// Close-button action; `None` renders the button inert.
    pub on_close: Option<Rc<dyn Fn(&mut Window, &mut App)>>,
}

impl RenderOnce for WindowChrome {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let is_maximized = window.is_maximized();
        let control_hover = if self.light_theme { ui.active } else { ui.hover };
        let button_h = px((self.height - 1.0).max(0.0));
        let on_close = self.on_close.clone();

        div()
            .h(px(self.height))
            .w_full()
            .flex_shrink_0()
            .bg(to_hsla(ui.chrome_2))
            .border_b_1()
            .border_color(to_hsla(ui.window_chrome_line))
            .row_center()
            .justify_between()
            .child(
                // Empty left balancer, draggable on CSD.
                div()
                    .id("win-left-drag")
                    .window_control_area(WindowControlArea::Drag)
                    .w(px(114.0))
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |ev, window, _| {
                        if ev.click_count == 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    }),
            )
            .child(
                // Centered title, draggable on CSD.
                div()
                    .id("win-title-drag")
                    .window_control_area(WindowControlArea::Drag)
                    .flex_1()
                    .h_full()
                    .row_center()
                    .justify_center()
                    .ui_text(12.0, ui.window_name_ink)
                    .on_mouse_down(MouseButton::Left, |ev, window, _| {
                        if ev.click_count == 2 {
                            window.zoom_window();
                        } else {
                            window.start_window_move();
                        }
                    })
                    .child(self.title),
            )
            .child(
                h_stack()
                    .w(px(114.0))
                    .h_full()
                    .justify_end()
                    .child(
                        Button::new("win-min", ButtonVariant::Ghost)
                            .w(px(38.0))
                            .h(button_h)
                            .hover_color(to_hsla(control_hover))
                            .prefix(tinted_icon(
                                IconName::Minimize,
                                14.0,
                                to_hsla(ui.window_chrome_ink),
                            ))
                            .tooltip(self.minimize_tip.clone())
                            .on_click(|_, window, _| window.minimize_window()),
                    )
                    .child(
                        Button::new("win-max", ButtonVariant::Ghost)
                            .w(px(38.0))
                            .h(button_h)
                            .hover_color(to_hsla(control_hover))
                            .prefix(tinted_icon(
                                if is_maximized {
                                    IconName::Restore
                                } else {
                                    IconName::Maximize
                                },
                                14.0,
                                to_hsla(ui.window_chrome_ink),
                            ))
                            .tooltip(if is_maximized {
                                self.restore_tip.clone()
                            } else {
                                self.maximize_tip.clone()
                            })
                            .on_click(|_, window, _| window.zoom_window()),
                    )
                    .child(with_tooltip(
                        window_close_button("win-close", 38.0, cx, self.light_theme).on_click(
                            move |_, window, cx| {
                                if let Some(handler) = &on_close {
                                    handler(window, cx);
                                }
                            },
                        ),
                        self.close_tip.clone(),
                    )),
            )
    }
}
