use term_ui::layout::LayoutExt as _;
use super::*;

impl Focusable for MainView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus_handle.clone()
    }
}

impl MainView {
    fn zone_splitter_v(
        &self,
        id: &'static str,
        target: DragTarget,
        cx: &mut Context<Self>,
    ) -> term_ui::shell::VerticalSplitter {
        let host = cx.entity();
        term_ui::shell::VerticalSplitter {
            id,
            target,
            active: self.drag_target == Some(target),
            thickness: self.theme.metrics.splitter_hairline,
            on_start: Rc::new(move |_window, cx| {
                let _ = host.update(cx, |wb, cx| {
                    wb.drag_target = Some(target);
                    cx.notify();
                });
            }),
        }
    }

    fn zone_splitter_h(
        &self,
        id: &'static str,
        target: DragTarget,
        cx: &mut Context<Self>,
    ) -> term_ui::shell::HorizontalSplitter {
        let host = cx.entity();
        term_ui::shell::HorizontalSplitter {
            id,
            target,
            active: self.drag_target == Some(target),
            thickness: self.theme.metrics.splitter_hairline,
            on_start: Rc::new(move |_window, cx| {
                let _ = host.update(cx, |wb, cx| {
                    wb.drag_target = Some(target);
                    cx.notify();
                });
            }),
        }
    }

    fn panel_header(
        &self,
        zone: PaneZone,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<gpui::Div> {
        let ui = self.theme.ui;
        let header_bg = if self.layout.theme_mode == ThemeMode::Light {
            ui.panel_2
        } else {
            ui.panel
        };
        let (header_id, panel_id, close_id) = match zone {
            PaneZone::Left => ("left-panel-header", "left-pane-settings", "left-pane-close"),
            PaneZone::Right => {
                ("right-panel-header", "right-pane-settings", "right-pane-close")
            }
            PaneZone::Footer => {
                ("footer-panel-header", "footer-pane-settings", "footer-pane-close")
            }
        };
        div()
            .id(header_id)
            .h(px(28.0))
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
                    .id(panel_id)
                    .w(px(24.0))
                    .h(px(24.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(to_hsla(ui.hover)))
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
                        cx.listener(move |this, _, _, cx| {
                            match zone {
                                PaneZone::Left => {
                                    this.layout.set_panel_visible(PaneZone::Left, false)
                                }
                                PaneZone::Right => {
                                    this.layout.set_panel_visible(PaneZone::Right, false)
                                }
                                PaneZone::Footer => {
                                    this.layout.set_panel_visible(PaneZone::Footer, false)
                                }
                            }
                            cx.notify();
                        }),
                    )
                    .child(tinted_icon(IconName::Close, 14.0, to_hsla(ui.muted))),
            )
    }

}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if cfg!(target_os = "linux") && self.requested_decorations != Some(self.native_titlebar) {
            self.requested_decorations = Some(self.native_titlebar);
            window.request_decorations(if self.native_titlebar {
                WindowDecorations::Server
            } else {
                WindowDecorations::Client
            });
        }
        self.native_decorations_active =
            cfg!(target_os = "linux") && matches!(window.window_decorations(), Decorations::Server);
        if self.native_decorations_active && self.native_window_title != "TermX" {
            window.set_window_title("TermX");
            self.native_window_title = "TermX".to_owned();
        }

        let desired_opacity = self
            .window_opacity
            .clamp(opacity::MIN_WINDOW_OPACITY, opacity::MAX_WINDOW_OPACITY);
        if self.window_opacity_supported && self.applied_window_opacity != Some(desired_opacity) {
            match opacity::apply(window, desired_opacity) {
                Ok(()) => self.applied_window_opacity = Some(desired_opacity),
                Err(error) => {
                    log::warn!("Failed to apply window opacity: {error}");
                    self.applied_window_opacity = Some(desired_opacity);
                }
            }
        }
        let ui = self.theme.ui;
        let m = self.theme.metrics;
        self.last_window_bounds = Some(window.window_bounds().get_bounds());
        let win_bounds = window.bounds();
        // Shadows occupy transparent client-side margins. Keep all main view geometry
        // in content-local coordinates, while GPUI events and anchors are window-local.
        let (left, right, top, bottom) = apply_shadow_margins(window, WINDOW_SHADOW_INSET);
        let win_w: f32 = (win_bounds.size.width / px(1.0) - left - right).max(1.0);
        let win_h: f32 = (win_bounds.size.height / px(1.0) - top - bottom).max(1.0);
        let chrome_height = if self.native_decorations_active {
            0.0
        } else {
            m.window_chrome_height
        };
        let top_h = chrome_height;
        let status_visible = self.layout.status_bar_visible;
        let show_panels = !self.layout.terminal_fullscreen;

        let content = div()
            .id("termx-root")
            .track_focus(&self.focus_handle)
            .font_family(Self::ui_font_family(window))
            .text_color(to_hsla(ui.ink))
            .text_size(px(m.ui_font_size))
            // Global GPUI Actions
            .on_action(cx.listener(|this, _: &ToggleLeftPanel, _, cx| {
                this.layout.set_panel_visible(PaneZone::Left, !this.layout.panel_visible(PaneZone::Left));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleRightPanel, _, cx| {
                this.layout.set_panel_visible(PaneZone::Right, !this.layout.panel_visible(PaneZone::Right));
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleFooterPanel, _, cx| {
                this.layout.set_panel_visible(PaneZone::Footer, !this.layout.panel_visible(PaneZone::Footer));
                this.layout.footer_upper_collapsed = false;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleTerminalFullscreen, _, cx| {
                this.layout.terminal_fullscreen = !this.layout.terminal_fullscreen;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleFocusMode, _, cx| {
                this.status_message = "Focus mode removed.".to_owned();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &IncreaseFontSize, _, cx| {
                this.update_terminal_font_size(1.0, cx);
            }))
            .on_action(cx.listener(|this, _: &DecreaseFontSize, _, cx| {
                this.update_terminal_font_size(-1.0, cx);
            }))
            .on_action(cx.listener(|this, _: &ResetFontSize, _, cx| {
                let delta = this.theme.metrics.terminal_font_size - this.layout.font_size_px;
                this.update_terminal_font_size(delta, cx);
            }))
            .on_action(cx.listener(|this, _: &QuitApp, window, cx| {
                this.request_exit(window, cx);
            }))
            // Root mouse move/up handlers for smooth 4px splitter dragging
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if let Some(target) = this.drag_target {
                    let raw_x: f32 = ev.position.x / px(1.0);
                    let raw_y: f32 = ev.position.y / px(1.0);
                    let x = raw_x - left;
                    let y = raw_y - top;
                    let splitter_half = m.splitter_hairline * 0.5;
                    match target {
                        DragTarget::TerminalSplitResize { .. } => {}
                        DragTarget::LeftWidth => {
                            let proposed_w = x - splitter_half;
                            if proposed_w < m.panel_min_width {
                                this.layout.set_panel_visible(PaneZone::Left, false);
                            } else {
                                this.layout.set_panel_visible(PaneZone::Left, true);
                                this.layout.left_width = proposed_w;
                                this.layout.clamp_sizes();
                            }
                        }
                        DragTarget::RightWidth => {
                            let right_col_x = if this.layout.panel_visible(PaneZone::Left) {
                                this.layout.left_width + m.splitter_hairline
                            } else {
                                m.splitter_hairline
                            };
                            let right_col_w = (win_w - right_col_x).max(m.panel_min_width);
                            let proposed_w = (win_w - x) - splitter_half;
                            if proposed_w < m.panel_min_width {
                                this.layout.set_panel_visible(PaneZone::Right, false);
                            } else if right_col_w - proposed_w - m.splitter_hairline >= 200.0 {
                                this.layout.set_panel_visible(PaneZone::Right, true);
                                this.layout.right_width = proposed_w;
                                this.layout.clamp_sizes();
                            }
                        }
                        DragTarget::FooterHeight => {
                            let status_h = if this.layout.status_bar_visible {
                                m.status_bar_height
                            } else {
                                0.0
                            };
                            let proposed_footer_h = (win_h - status_h - y) - splitter_half;
                            let proposed_upper_h = (y - top_h) - splitter_half;
                            if proposed_footer_h < m.footer_panel_min_height {
                                this.layout.set_panel_visible(PaneZone::Footer, false);
                                this.layout.footer_upper_collapsed = false;
                            } else if proposed_upper_h < m.panel_min_width {
                                this.layout.set_panel_visible(PaneZone::Footer, true);
                                this.layout.footer_upper_collapsed = true;
                            } else {
                                this.layout.set_panel_visible(PaneZone::Footer, true);
                                this.layout.footer_upper_collapsed = false;
                                this.layout.footer_height = proposed_footer_h;
                                this.layout.clamp_sizes();
                            }
                        }
                        DragTarget::ScrollbarThumb { .. } => {}
                    }
                    cx.notify();
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.drag_target.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    if this.drag_target.take().is_some() {
                        cx.notify();
                    }
                }),
            )
            .when_some(self.drag_target, |el, target| match target {
                DragTarget::LeftWidth | DragTarget::RightWidth => el.cursor_ew_resize(),
                DragTarget::FooterHeight => el.cursor_ns_resize(),
                DragTarget::TerminalSplitResize { vertical, .. } => {
                    if vertical {
                        el.cursor_ns_resize()
                    } else {
                        el.cursor_ew_resize()
                    }
                }
                DragTarget::ScrollbarThumb { .. } => el.cursor_default(),
            })
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(to_hsla(ui.bg))
            .column_stack()
            .when(chrome_height > 0.0, |el| {
                el.child(self.window_chrome(window, cx))
            })
            .child(
                // Four-zone body with empty shells: left panel | (center |
                // right panel) over the footer strip. Panel contents were
                // removed; only the frames and drag splitters remain.
                div()
                    .flex_1()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .when(show_panels && !self.layout.panel_visible(PaneZone::Left), |el| {
                        el.child(self.zone_splitter_v(
                            "left-edge-splitter",
                            DragTarget::LeftWidth,
                            cx,
                        ))
                    })
                    .when(show_panels && self.layout.panel_visible(PaneZone::Left), |el| {
                        el.child(
                            div()
                                .id("left-panel")
                                .w(px(self.layout.left_width))
                                .h_full()
                                .flex_shrink_0()
                                .overflow_hidden()
                                .flex()
                                .flex_col()
                                .relative()
                                .bg(to_hsla(ui.panel))
                                .child(self.panel_header(PaneZone::Left, cx))
                                .child(div().flex_1().w_full().overflow_hidden()),
                        )
                        .child(self.zone_splitter_v("left-splitter", DragTarget::LeftWidth, cx))
                    })
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex_1()
                                    .w_full()
                                    .overflow_hidden()
                                    .flex()
                                    .flex_row()
                                    .child(div().flex_1().h_full().overflow_hidden())
                                    .when(
                                        show_panels && self.layout.panel_visible(PaneZone::Right),
                                        |el| {
                                            el.child(self.zone_splitter_v(
                                                "right-splitter",
                                                DragTarget::RightWidth,
                                                cx,
                                            ))
                                            .child(
                                                div()
                                                    .id("right-panel")
                                                    .w(px(self.layout.right_width))
                                                    .h_full()
                                                    .flex_shrink_0()
                                                    .overflow_hidden()
                                                    .flex()
                                                    .flex_col()
                                                    .relative()
                                                    .bg(to_hsla(ui.panel))
                                                    .child(self.panel_header(PaneZone::Right, cx))
                                                    .child(div().flex_1().w_full().overflow_hidden()),
                                            )
                                        },
                                    )
                                    .when(
                                        show_panels && !self.layout.panel_visible(PaneZone::Right),
                                        |el| {
                                            el.child(self.zone_splitter_v(
                                                "right-edge-splitter",
                                                DragTarget::RightWidth,
                                                cx,
                                            ))
                                        },
                                    ),
                            )
                            .when(show_panels && self.layout.panel_visible(PaneZone::Footer), |el| {
                                el.child(self.zone_splitter_h(
                                    "footer-splitter",
                                    DragTarget::FooterHeight,
                                    cx,
                                ))
                            })
                            .when(
                                show_panels
                                    && self.layout.panel_visible(PaneZone::Footer)
                                    && !self.layout.footer_upper_collapsed,
                                |el| {
                                    el.child(
                                        div()
                                            .id("footer-panel")
                                            .w_full()
                                            .h(px(self.layout.footer_height))
                                            .flex_shrink_0()
                                            .overflow_hidden()
                                            .flex()
                                            .flex_col()
                                            .relative()
                                            .bg(to_hsla(ui.panel))
                                            .child(self.panel_header(PaneZone::Footer, cx))
                                            .child(div().flex_1().w_full().overflow_hidden()),
                                    )
                                },
                            )
                            .when(show_panels && !self.layout.panel_visible(PaneZone::Footer), |el| {
                                el.child(self.zone_splitter_h(
                                    "footer-edge-splitter",
                                    DragTarget::FooterHeight,
                                    cx,
                                ))
                            }),
                    ),
            )
            // Full-Width Bottom Status Bar (26px)
            .when(status_visible, |el| {
                el.child(gpui::RenderOnce::render(
                    self.render_status_bar(win_w, cx),
                    window,
                    cx,
                ))
            })
            // macOS-style crisp `1px` outer window perimeter border (adapts to Dark / Light / Gold)
            .child(term_ui::shell::WindowBorderOverlay {
                visible: !self.native_decorations_active,
            });

        // Unpadded window root: the inset panel sits inside, while the resize
        // handle layer is a sibling measured from the real window edge so its
        // corners cover the transparent shadow margin too.
        term_ui::shell::window_root_with_inset(content, left, right, top, bottom, &ui)
            .child(term_ui::shell::WindowResizeHandles {
                thin_left: show_panels && !self.layout.panel_visible(PaneZone::Left),
                thin_right: show_panels && !self.layout.panel_visible(PaneZone::Right),
                shadow_inset: WINDOW_SHADOW_INSET,
            })
            .into_any_element()
    }
}
