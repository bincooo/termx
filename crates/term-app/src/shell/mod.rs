//! Root `MainView` GPUI Entity assembling all 4 TermX zones + full-width StatusBar,
//! interactive 4px drag splitters, Chinese TermX menus, crisp vector SVG icons, and modal dialogs.

pub(in crate::shell) mod workspace;
pub(in crate::shell) mod opacity;
mod scroll_state;
pub(in crate::shell) mod status;
use term_ui::shell::apply_shadow_margins;
use std::rc::Rc;

use gpui::{
    Bounds, Context, Decorations, FocusHandle, InteractiveElement,
    IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Render, SharedString, Styled, Window, WindowDecorations, WindowHandle, div,
    prelude::FluentBuilder, px,
};
use term_i18n::{i18n, i18n_args, set_language};
use term_theme::{Theme, ThemeMode};
use term_ui::layout::LayoutExt;
use term_ui::primitives::{IconName, tinted_icon, dismiss_tooltips};
use term_ui::theme::to_hsla;
use crate::shell::workspace::{PaneZone, LayoutState};

use crate::actions::{
    DecreaseFontSize, IncreaseFontSize, QuitApp, ResetFontSize,
    ToggleFocusMode, ToggleFooterPanel, ToggleLeftPanel, ToggleRightPanel,
    ToggleTerminalFullscreen,
};

// Transparent margin around every client-side window edge. It also hosts the
// window shadow: the blur radius matches this value so the shadow diffuses
// across the whole margin. On Linux it doubles as the edge-resize hit area.
pub const WINDOW_SHADOW_INSET: f32 = 10.0;
pub(in crate::shell) use term_ui::shell::DragTarget;

pub struct WorkWindow {
    pub name: String,
}

pub struct MainView {
    pub focus_handle: FocusHandle,
    pub layout: LayoutState,
    pub theme: Theme,
    pub status_message: String,
    scrolls: scroll_state::ScrollState,
    requested_decorations: Option<bool>,
    native_decorations_active: bool,
    native_window_title: String,
    last_window_bounds: Option<Bounds<Pixels>>,
    main_window_handle: Option<WindowHandle<MainView>>,
    drag_target: Option<DragTarget>,
    windows: Vec<WorkWindow>,
    current_window: usize,
    window_opacity: u8,
    applied_window_opacity: Option<u8>,
    window_opacity_supported: bool,
    ui_font_size: u8,
    native_title_bar: bool,
}

impl MainView {
    /// Dismiss tooltips when the main window loses OS focus.
    pub fn observe_popup_parent(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.observe_window_activation(window, |_this, window, cx| {
            cx.notify();
            if !window.is_window_active() {
                dismiss_tooltips(cx);
            }
        })
        .detach();
        self.window_opacity_supported = opacity::is_supported(window);
        self.main_window_handle = window.window_handle().downcast::<MainView>();
    }

    /// Build the title-bar snapshot for the custom-decorated main window.
    pub(in crate::shell) fn window_chrome(
        &self,
        _window: &Window,
        cx: &mut Context<Self>,
    ) -> term_ui::shell::WindowChrome {
        let host = cx.entity();
        term_ui::shell::WindowChrome {
            title: "TermX \u{2014} localhost".into(),
            height: self.theme.metrics.window_chrome_height,
            light_theme: self.layout.theme_mode == ThemeMode::Light,
            minimize_tip: i18n("window.minimize").into(),
            maximize_tip: i18n("window.maximize").into(),
            restore_tip: i18n("window.restore").into(),
            close_tip: i18n("window.close").into(),
            on_close: Some(Rc::new(move |window, cx| {
                let _ = host.update(cx, |wb, cx| wb.request_exit(window, cx));
            })),
        }
    }

    pub fn new(initial_theme: ThemeMode, cx: &mut Context<Self>) -> Self {
        let initial_theme = cx
            .try_global::<term_ui::theme::Theme>()
            .map_or(initial_theme, |t| t.mode);
        term_ui::theme::Theme::set(initial_theme, cx);
        cx.observe_global::<term_ui::theme::Theme>(|wb, cx| {
            let mode = term_ui::theme::Theme::get(cx).mode;
            if wb.theme.mode != mode {
                wb.set_theme_mode(mode, cx);
            }
        })
        .detach();
        let layout = LayoutState {
            theme_mode: initial_theme,
            ..Default::default()
        };
        set_language("en");
        Self {
            focus_handle: cx.focus_handle(),
            layout,
            theme: Theme::for_mode(initial_theme),
            status_message: String::new(),
            scrolls: scroll_state::ScrollState::new(),
            requested_decorations: None,
            native_decorations_active: false,
            native_window_title: String::new(),
            last_window_bounds: None,
            main_window_handle: None,
            drag_target: None,
            windows: vec![WorkWindow {
                name: "Window 1".into(),
            }],
            current_window: 0,
            window_opacity: 100,
            applied_window_opacity: None,
            window_opacity_supported: false,
            ui_font_size: 13,
            native_title_bar: false,
        }
    }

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

    pub fn request_exit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }

    pub(in crate::shell) fn sync_ui_font_metrics(&mut self) {
        let size = self.ui_font_size as f32;
        self.theme.metrics.ui_font_size = size;
        self.theme.metrics.ui_font_small = (size * 11.0 / 12.0).round();
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        term_ui::theme::Theme::set(mode, cx);
        self.layout.theme_mode = mode;
        self.theme = Theme::for_mode(mode);
        self.sync_ui_font_metrics();
        self.status_message =
            i18n_args("theme.switched", &[("theme", i18n(mode.label()))]);
        cx.notify();
    }

    pub fn update_terminal_font_size(&mut self, delta: f32, cx: &mut Context<Self>) {
        self.layout.font_size_px = (self.layout.font_size_px + delta).clamp(10.0, 24.0);
        let sz = self.layout.font_size_px;
        self.status_message = i18n_args(
            "font.size_status",
            &[("size", &format!("{sz:.0}"))],
        );
        cx.notify();
    }

    pub(in crate::shell) fn ui_font_family(window: &Window) -> SharedString {
        if let Some(font) = term_ui::typography::resolve_ui_font_override(window) {
            return font;
        }
        static UI_FONT: std::sync::OnceLock<SharedString> = std::sync::OnceLock::new();
        UI_FONT
            .get_or_init(|| {
                let names = window.text_system().all_font_names();
                #[cfg(target_os = "windows")]
                let preferred = [
                    "Microsoft YaHei",
                    "DejaVu Sans Mono",
                    "Noto Sans CJK SC",
                    "sans-serif",
                ];
                #[cfg(not(target_os = "windows"))]
                let preferred = [
                    "DejaVu Sans Mono",
                    "Noto Sans Mono",
                    "Noto Sans CJK SC",
                    "Noto Sans",
                    "sans-serif",
                ];
                for wanted in preferred {
                    if let Some(found) = names.iter().find(|name| name.eq_ignore_ascii_case(wanted))
                    {
                        return SharedString::from(found.clone());
                    }
                }
                SharedString::from("sans-serif")
            })
            .clone()
    }
}

impl Render for MainView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if cfg!(target_os = "linux") && self.requested_decorations != Some(self.native_title_bar) {
            self.requested_decorations = Some(self.native_title_bar);
            window.request_decorations(if self.native_title_bar {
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
