//! Root `MainView` GPUI Entity assembling the TermX workspace.
//!
//! Stateful application data lives here. Visual regions are implemented by the
//! sibling `*_v` modules and are composed here.

mod box_drawing;
pub mod dialog;
pub mod menu_v;
pub mod opacity;
pub mod panel_v;
pub mod status_v;
pub mod terminal_toolbar_v;
pub mod terminal_v;
pub mod title_v;
pub mod workspace;

use std::rc::Rc;

use gpui::{
    AppContext, Bounds, Context, Decorations, Entity, FocusHandle, InteractiveElement,
    IntoElement, ParentElement, Pixels, Render, ScrollHandle, SharedString, Styled, Window,
    WindowDecorations, WindowHandle, div, prelude::FluentBuilder, px,
};
use term_i18n::{i18n, i18n_args};
use term_theme::{Theme, ThemeMode};
use term_ui::layout::LayoutExt;
use term_ui::primitives::dismiss_tooltips;
use term_ui::shell::apply_shadow_margins;
use term_ui::theme::to_hsla;

use crate::actions::{
    DecreaseFontSize, IncreaseFontSize, QuitApp, ResetFontSize, ToggleFocusMode,
    ToggleFooterPanel, ToggleLeftPanel, ToggleRightPanel, ToggleTerminalFullscreen,
};

use crate::shell::{
    dialog::{AboutView, with_about_options},
    menu_v::{ABOUT_CODE, MenuBarEvent, MenuBarView},
    panel_v::{PanelEvent, PanelResize, PanelView},
    status_v::{StatusBarEvent, StatusBarView},
    terminal_v::TerminalView,
    title_v::{TitleBarEvent, TitleBarView},
    workspace::{LayoutState, PaneZone},
};

// Transparent margin around every client-side window edge. It also hosts the
// window shadow: the blur radius matches this value so the shadow diffuses
// across the whole margin. On Linux it doubles as the edge-resize hit area.
pub const WINDOW_SHADOW_INSET: f32 = 10.0;
pub use term_ui::shell::DragTarget;

/// Scroll handles and related state owned by `MainView`.
struct ScrollState {
    status_workspace_scroll: ScrollHandle,
}

impl ScrollState {
    fn new() -> Self {
        Self {
            status_workspace_scroll: ScrollHandle::new(),
        }
    }
}

#[derive(Clone, Copy)]
struct PanelGeometry {
    left: f32,
    top: f32,
    width: f32,
    height: f32,
}

pub struct MainView {
    pub focus_handle: FocusHandle,
    pub layout: LayoutState,
    pub theme: Theme,
    pub status_message: String,
    title: Entity<TitleBarView>,
    menu_bar: Entity<MenuBarView>,
    left_panel: Entity<PanelView>,
    right_panel: Entity<PanelView>,
    footer_panel: Entity<PanelView>,
    terminal: Entity<TerminalView>,
    status: Entity<StatusBarView>,
    requested_decorations: Option<bool>,
    native_decorations_active: bool,
    native_window_title: String,
    win_bounds: Option<Bounds<Pixels>>,
    main_window_handle: Option<WindowHandle<MainView>>,
    panel_geometry: Option<PanelGeometry>,
    window_opacity: u8,
    applied_window_opacity: Option<u8>,
    window_opacity_supported: bool,
    ui_font_size: u8,
    native_title_bar: bool,
}

impl MainView {
    /// Give keyboard input to the terminal instead of the root workspace when
    /// the window opens. Other child views can explicitly take focus later.
    pub fn focus_initial_terminal(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.terminal.read(cx).focus_handle.clone();
        window.focus(&focus, cx);
    }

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
        let theme = Theme::for_mode(initial_theme);
        let metrics = theme.metrics;
        let scrolls = ScrollState::new();

        let title = cx.new(move |_| {
            TitleBarView::new_localized("window.title", metrics.window_chrome_height)
        });
        let menu_bar = cx.new(move |_| MenuBarView::new(metrics.menu_bar_height));

        let left_width = layout.left_width;
        let right_width = layout.right_width;
        let footer_height = layout.footer_height;
        let left_panel = cx.new(move |_| PanelView::new(PaneZone::Left, left_width));
        let right_panel = cx.new(move |_| PanelView::new(PaneZone::Right, right_width));
        let footer_panel = cx.new(move |_| PanelView::new(PaneZone::Footer, footer_height));
        let terminal_session = terminal_v::local_session(theme.terminal.clone());
        let terminal_scheme = theme.terminal.clone();
        let terminal_font_size = metrics.terminal_font_size;
        let terminal = cx.new(move |cx| {
            TerminalView::new(terminal_session, terminal_font_size, terminal_scheme, cx)
        });

        let workspace_scroll = scrolls.status_workspace_scroll.clone();
        let status = cx.new(move |_| {
            StatusBarView::new(
                String::new(),
                1.0,
                metrics.status_bar_height,
                workspace_scroll,
            )
        });

        // Subscribe directly to the child views' typed events.
        cx.subscribe(&title, |_this, _emitter, event, cx| {
            match *event {
                TitleBarEvent::Close => cx.quit(),
            }
        })
        .detach();

        // Menu titles and tool buttons manage their own open/close state; item
        // clicks are routed to the actions that own them.
        cx.subscribe(&menu_bar, |this, _emitter, event, cx| {
            match *event {
                MenuBarEvent::MenuClicked(_) | MenuBarEvent::ToolClicked(_) => {}
                MenuBarEvent::MenuItemClicked(code) => this.open_menu_item(code, cx),
            }
        })
        .detach();

        for panel in [&left_panel, &right_panel, &footer_panel] {
            cx.subscribe(panel, |this, _emitter, event, cx| {
                match *event {
                    PanelEvent::Close(zone) => {
                        this.layout.set_panel_visible(zone, false);
                        cx.notify();
                    }
                    PanelEvent::Resize(resize) => {
                        this.resize_panel(resize);
                        cx.notify();
                    }
                    PanelEvent::DragStarted(_) | PanelEvent::DragEnded(_) => {
                        cx.notify();
                    }
                }
            })
            .detach();
        }

        cx.subscribe(&status, |this, _emitter, event, cx| {
            match *event {
                StatusBarEvent::ThemeSelected(mode) => {
                    this.set_theme_mode(mode, cx);
                }
            }
        })
        .detach();

        Self {
            focus_handle: cx.focus_handle(),
            layout,
            theme,
            status_message: String::new(),
            title,
            menu_bar,
            left_panel,
            right_panel,
            footer_panel,
            terminal,
            status,
            requested_decorations: None,
            native_decorations_active: false,
            native_window_title: String::new(),
            win_bounds: None,
            main_window_handle: None,
            panel_geometry: None,
            window_opacity: 100,
            applied_window_opacity: None,
            window_opacity_supported: false,
            ui_font_size: 13,
            native_title_bar: false,
        }
    }

    pub fn request_exit(&mut self, _window: &mut Window, cx: &mut Context<Self>) {
        cx.quit();
    }

    /// Route a dropdown menu item click to the action that owns it.
    pub fn open_menu_item(&mut self, code: usize, cx: &mut Context<Self>) {
        if code == ABOUT_CODE {
            self.open_about_window(cx);
        }
    }

    /// Open the `About TermX` dialog window, centered on the main window.
    fn open_about_window(&self, cx: &mut Context<Self>) {
        let options = with_about_options(self.win_bounds, cx);
        cx.open_window(options, |window, cx| {
            window.set_client_inset(px(WINDOW_SHADOW_INSET));
            cx.new(|vcx| AboutView::new(vcx))
        })
        .detach();
    }

    pub fn sync_ui_font_metrics(&mut self) {
        let size = self.ui_font_size as f32;
        self.theme.metrics.ui_font_size = size;
        self.theme.metrics.ui_font_small = (size * 11.0 / 12.0).round();
    }

    pub fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        term_ui::theme::Theme::set(mode, cx);
        self.layout.theme_mode = mode;
        self.theme = Theme::for_mode(mode);
        self.sync_ui_font_metrics();
        let terminal_scheme = self.theme.terminal.clone();
        self.terminal.update(cx, |view, _| {
            view.set_scheme(terminal_scheme);
        });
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
        self.terminal.update(cx, |view, terminal_cx| {
            view.set_font_size(sz, terminal_cx);
        });
        cx.notify();
    }

    pub fn ui_font_family(window: &Window) -> SharedString {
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

impl MainView {
    /// Apply a panel resize emitted by `PanelView`. The panel owns the drag
    /// session; this method only applies the persisted layout constraints.
    fn resize_panel(&mut self, resize: PanelResize) {
        let m = self.theme.metrics;
        let Some(geometry) = self.panel_geometry else {
            // A drag can only start from a rendered splitter, so geometry is
            // normally present. Keep a safe fallback for programmatic events.
            let minimum = match resize.zone {
                PaneZone::Footer => m.footer_panel_min_height,
                PaneZone::Left | PaneZone::Right => m.panel_min_width,
            };
            if resize.size < minimum {
                self.layout.set_panel_visible(resize.zone, false);
            } else {
                self.layout.set_panel_visible(resize.zone, true);
                match resize.zone {
                    PaneZone::Left => self.layout.left_width = resize.size,
                    PaneZone::Right => self.layout.right_width = resize.size,
                    PaneZone::Footer => {
                        self.layout.footer_height = resize.size;
                    }
                }
            }
            self.layout.clamp_sizes();
            return;
        };

        let x = resize.position_x - geometry.left;
        let y = resize.position_y - geometry.top;
        let splitter_half = m.splitter_hairline * 0.5;
        match resize.zone {
            PaneZone::Left => {
                let proposed_w = x - splitter_half;
                if proposed_w < m.panel_min_width {
                    self.layout.set_panel_visible(PaneZone::Left, false);
                } else {
                    self.layout.set_panel_visible(PaneZone::Left, true);
                    self.layout.left_width = proposed_w;
                    self.layout.clamp_sizes();
                }
            }
            PaneZone::Right => {
                let right_col_x = if self.layout.panel_visible(PaneZone::Left) {
                    self.layout.left_width + m.splitter_hairline
                } else {
                    m.splitter_hairline
                };
                let right_col_w = (geometry.width - right_col_x).max(m.panel_min_width);
                let proposed_w = (geometry.width - x) - splitter_half;
                if proposed_w < m.panel_min_width {
                    self.layout.set_panel_visible(PaneZone::Right, false);
                } else if right_col_w - proposed_w - m.splitter_hairline >= 200.0 {
                    self.layout.set_panel_visible(PaneZone::Right, true);
                    self.layout.right_width = proposed_w;
                    self.layout.clamp_sizes();
                }
            }
            PaneZone::Footer => {
                let status_h = if self.layout.status_bar_visible {
                    m.status_bar_height
                } else {
                    0.0
                };
                let proposed_footer_h = (geometry.height - status_h - y) - splitter_half;
                if proposed_footer_h < m.footer_panel_min_height {
                    self.layout.set_panel_visible(PaneZone::Footer, false);
                } else {
                    self.layout.set_panel_visible(PaneZone::Footer, true);
                    self.layout.footer_height = proposed_footer_h;
                    self.layout.clamp_sizes();
                }
            }
        }
    }

    /// Keep child props aligned with the parent's layout state. Child views
    /// still read theme values from their own GPUI context.
    fn sync_child_props(&mut self, cx: &mut Context<Self>, status_width: f32) {
        let left_width = self.layout.left_width;
        let right_width = self.layout.right_width;
        let footer_height = self.layout.footer_height;
        self.left_panel.update(cx, |view, cx| {
            view.set_size(left_width, cx);
        });
        self.right_panel.update(cx, |view, cx| {
            view.set_size(right_width, cx);
        });
        self.footer_panel.update(cx, |view, cx| {
            view.set_size(footer_height, cx);
        });
        self.status.update(cx, |view, cx| {
            view.set_width(status_width, cx);
        });
    }

    fn zone_splitter_v(
        &self,
        id: &'static str,
        target: DragTarget,
        panel: &Entity<PanelView>,
        cx: &mut Context<Self>,
    ) -> term_ui::shell::VerticalSplitter {
        let active = panel.read(cx).is_dragging();
        let panel = panel.clone();
        term_ui::shell::VerticalSplitter {
            id,
            target,
            active,
            thickness: self.theme.metrics.splitter_hairline,
            on_start: Rc::new(move |window, cx| {
                let _ = panel.update(cx, |view, cx| view.start_drag(window, cx));
            }),
        }
    }

    fn zone_splitter_h(
        &self,
        id: &'static str,
        target: DragTarget,
        panel: &Entity<PanelView>,
        cx: &mut Context<Self>,
    ) -> term_ui::shell::HorizontalSplitter {
        let active = panel.read(cx).is_dragging();
        let panel = panel.clone();
        term_ui::shell::HorizontalSplitter {
            id,
            target,
            active,
            thickness: self.theme.metrics.splitter_hairline,
            on_start: Rc::new(move |window, cx| {
                let _ = panel.update(cx, |view, cx| view.start_drag(window, cx));
            }),
        }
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
        self.win_bounds = Some(window.window_bounds().get_bounds());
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
        self.panel_geometry = Some(PanelGeometry {
            left,
            top,
            width: win_w,
            height: win_h,
        });
        let status_visible = self.layout.status_bar_visible;
        let show_panels = !self.layout.terminal_fullscreen;
        let menu_open = self.menu_bar.read(cx).is_open();

        self.sync_child_props(cx, win_w);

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
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleTerminalFullscreen, _, cx| {
                this.layout.terminal_fullscreen = !this.layout.terminal_fullscreen;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleFocusMode, _, cx| {
                this.status_message = i18n("status.focus_mode_removed").to_owned();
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
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(to_hsla(ui.bg))
            .column_stack()
            // Mount these first so capture-phase drag events are not blocked
            // by foreground controls. They remain active for collapsed panels.
            .child(PanelView::drag_listener(self.left_panel.clone()))
            .child(PanelView::drag_listener(self.right_panel.clone()))
            .child(PanelView::drag_listener(self.footer_panel.clone()))
            .when(chrome_height > 0.0, |el| {
                el.child(self.title.clone())
            })
            // Top menu bar under the title bar (see `shell::menu_v`).
            // Shown even with native decorations,
            // where there is no client title bar above it.
            .child(self.menu_bar.clone())
            .child(
                // Four-zone body with empty shells: left panel | (center |
                // right panel) over the footer strip. Panel contents were
                // removed; only the frames and drag splitters remain.
                div()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .when(show_panels && !self.layout.panel_visible(PaneZone::Left), |el| {
                        el.child(self.zone_splitter_v(
                            "left-edge-splitter",
                            DragTarget::LeftWidth,
                            &self.left_panel,
                            cx,
                        ))
                    })
                    .when(show_panels && self.layout.panel_visible(PaneZone::Left), |el| {
                        el.child(self.left_panel.clone())
                            .child(self.zone_splitter_v(
                                "left-splitter",
                                DragTarget::LeftWidth,
                                &self.left_panel,
                                cx,
                            ))
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .h_full()
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .min_h_0()
                                    .w_full()
                                    .overflow_hidden()
                                    .flex()
                                    .flex_row()
                                    .child(self.terminal.clone())
                                    .when(
                                        show_panels && self.layout.panel_visible(PaneZone::Right),
                                        |el| {
                                            el.child(self.zone_splitter_v(
                                                "right-splitter",
                                                DragTarget::RightWidth,
                                                &self.right_panel,
                                                cx,
                                            ))
                                                .child(self.right_panel.clone())
                                        },
                                    )
                                    .when(
                                        show_panels && !self.layout.panel_visible(PaneZone::Right),
                                        |el| {
                                            el.child(self.zone_splitter_v(
                                                "right-edge-splitter",
                                                DragTarget::RightWidth,
                                                &self.right_panel,
                                                cx,
                                            ))
                                        },
                                    ),
                            )
                            .when(show_panels && self.layout.panel_visible(PaneZone::Footer), |el| {
                                el.child(self.zone_splitter_h(
                                    "footer-splitter",
                                    DragTarget::FooterHeight,
                                    &self.footer_panel,
                                    cx,
                                ))
                            })
                            .when(show_panels && self.layout.panel_visible(PaneZone::Footer), |el| {
                                el.child(self.footer_panel.clone())
                            })
                            .when(show_panels && !self.layout.panel_visible(PaneZone::Footer), |el| {
                                el.child(self.zone_splitter_h(
                                    "footer-edge-splitter",
                                    DragTarget::FooterHeight,
                                    &self.footer_panel,
                                    cx,
                                ))
                            }),
                    ),
            )
            // Full-Width Bottom Status Bar (26px)
            .when(status_visible, |el| {
                el.child(self.status.clone())
            })
            // Floating menu dropdown (click-away backdrop + panel), mounted
            // after the body so it paints over the workspace.
            .when(menu_open, |el| {
                el.child(self.menu_bar.update(cx, |view, view_cx| {
                    view.dropdown_layer(chrome_height, win_w, win_h, window, view_cx)
                }))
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
