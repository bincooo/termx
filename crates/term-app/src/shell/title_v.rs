use std::rc::Rc;

use gpui::{App, Context, EventEmitter, IntoElement, Render, SharedString, Window};
use term_i18n::i18n;
use term_theme::ThemeMode;
use term_ui::shell::WindowChrome;

/// Events emitted by the title bar to its parent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TitleBarEvent {
    Close,
}

impl EventEmitter<TitleBarEvent> for TitleBarView {}

/// Custom-decorated window title bar.
pub struct TitleBarView {
    title: SharedString,
    height: f32,
}

impl TitleBarView {
    pub fn new(title: impl Into<SharedString>, height: f32) -> Self {
        Self {
            title: title.into(),
            height,
        }
    }
}

impl Render for TitleBarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let light_theme = term_ui::theme::Theme::get(cx).mode == ThemeMode::Light;
        let host = cx.weak_entity();
        let on_close: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_window, app| {
            let _ = host.update(app, |_, cx| {
                cx.emit(TitleBarEvent::Close);
            });
        });

        WindowChrome {
            title: self.title.clone(),
            height: self.height,
            light_theme,
            minimize_tip: i18n("window.minimize").into(),
            maximize_tip: i18n("window.maximize").into(),
            restore_tip: i18n("window.restore").into(),
            close_tip: i18n("window.close").into(),
            on_close: Some(on_close),
        }
    }
}
