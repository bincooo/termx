use std::rc::Rc;

use gpui::{App, Context, EventEmitter, IntoElement, Render, ScrollHandle, SharedString, Window};
use term_i18n::{i18n, i18n_args};
use term_theme::ThemeMode;
use term_ui::shell::StatusBar;

/// Events emitted by the status bar to its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusBarEvent {
    ThemeSelected(ThemeMode),
}

impl EventEmitter<StatusBarEvent> for StatusBarView {}

/// Bottom status bar snapshot. The parent supplies all durable state and only
/// subscribes when an action needs to return data to it.
pub struct StatusBarView {
    message: SharedString,
    width: f32,
    height: f32,
    workspace_scroll: ScrollHandle,
}

impl StatusBarView {
    pub fn new(
        message: impl Into<SharedString>,
        width: f32,
        height: f32,
        workspace_scroll: ScrollHandle,
    ) -> Self {
        Self {
            message: message.into(),
            width,
            height,
            workspace_scroll,
        }
    }

    pub(super) fn set_width(&mut self, width: f32, cx: &mut Context<Self>) {
        if self.width != width {
            self.width = width;
            cx.notify();
        }
    }
}

impl Render for StatusBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme_mode = term_ui::theme::Theme::get(cx).mode;
        let host = cx.weak_entity();
        let message = self.message.clone();
        let width = self.width;
        let height = self.height;
        let workspace_scroll = self.workspace_scroll.clone();
        let theme_icon = match theme_mode {
            ThemeMode::Dark => term_ui::primitives::IconName::Moon,
            ThemeMode::Light => term_ui::primitives::IconName::Sun,
            ThemeMode::Gold => term_ui::primitives::IconName::Crown,
        };
        let theme_tip = i18n_args(
            "theme.switch_tip",
            &[(
                "theme",
                i18n(if theme_mode == ThemeMode::Gold {
                    "theme.gold_name"
                } else {
                    theme_mode.label()
                }),
            )],
        );
        let on_theme_click: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_window, app| {
            let _ = host.update(app, |_, cx| {
                cx.emit(StatusBarEvent::ThemeSelected(theme_mode.next()));
            });
        });

        StatusBar::<()> {
            message,
            badge: None,
            size_text: String::new(),
            cursor_text: String::new(),
            key_mode_label: SharedString::new(""),
            key_mode_tip: SharedString::new(""),
            lock_tip: i18n("lock.screen_tip").to_owned().into(),
            theme_icon,
            theme_tip,
            workspaces: Vec::new(),
            workspace_scroll,
            width,
            height,
            on_workspace_click: Rc::new(|_idx, _clicks, _window, _cx| {}),
            on_workspace_context: Rc::new(|_idx, _pos, _window, _cx| {}),
            on_workspace_drop: None,
            drag_highlight: None,
            on_key_mode_click: Rc::new(|_window, _cx| {}),
            on_lock_click: Rc::new(|_window, _cx| {}),
            on_lock_setup: Rc::new(|_window, _cx| {}),
            on_theme_click,
        }
    }
}
