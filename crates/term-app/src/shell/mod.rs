//! Root `MainView` GPUI Entity assembling all 4 TermX zones + full-width StatusBar,
//! interactive 4px drag splitters, Chinese TermX menus, crisp vector SVG icons, and modal dialogs.

pub(in crate::shell) mod workspace;
pub(in crate::shell) mod opacity;
mod render;
mod scroll_state;
pub(in crate::shell) mod status;
use term_ui::shell::apply_shadow_margins;
use std::rc::Rc;

use gpui::{
    App, Bounds, Context, Decorations, FocusHandle, Focusable, InteractiveElement,
    IntoElement, MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Render, SharedString, Styled, Window, WindowDecorations, WindowHandle, div,
    prelude::FluentBuilder, px,
};
use term_i18n::{i18n, i18n_args, set_language};
use term_theme::{Theme, ThemeMode};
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
    native_titlebar: bool,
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
            native_titlebar: false,
        }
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
