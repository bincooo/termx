use gpui::{Context, InteractiveElement, IntoElement, Render, Styled, Window, div};
use term_ui::theme::to_hsla;

/// Center terminal region. It is deliberately a stateless view until a
/// terminal model is attached; no parent callback is needed for this placeholder.
pub struct TerminalView;

impl TerminalView {
    pub fn new() -> Self {
        Self
    }
}

impl Render for TerminalView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = term_ui::theme::Theme::get(cx).ui;
        div()
            .id("terminal-panel")
            .flex_1()
            .h_full()
            .overflow_hidden()
            .bg(to_hsla(ui.bg))
    }
}
