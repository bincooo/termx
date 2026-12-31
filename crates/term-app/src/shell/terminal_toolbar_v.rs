//! Terminal-panel toolbar and active-session breadcrumb.
//!
//! `TerminalView` owns tabs and sessions. This child view owns only the
//! toolbar presentation and receives the active session's display metadata.

use gpui::{
    Context, InteractiveElement, IntoElement, ParentElement, Render, Styled, Window, div, px,
};
use term_i18n::i18n;
use term_terminal::{SessionState, TransportKind};
use term_ui::buttons::{Button, ButtonVariant};
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::theme::{Theme as UiTheme, to_hsla};
use term_ui::typography::ui_text_size;

fn terminal_location(transport: TransportKind) -> &'static str {
    match transport {
        TransportKind::Tty => "terminal.location.local",
        TransportKind::Ssh => "terminal.location.ssh",
        TransportKind::Tcp | TransportKind::Telnet => "terminal.location.network",
        TransportKind::Serial => "terminal.location.serial",
    }
}

pub(crate) fn session_dot_color(
    state: SessionState,
    ui: term_theme::UiTokens,
) -> term_theme::ColorRgba {
    match state {
        SessionState::Online => ui.accent_online,
        SessionState::Connecting => ui.status_connecting,
        SessionState::Disconnected | SessionState::ReadClosed => ui.muted,
    }
}

fn toolbar_button(
    id: &'static str,
    icon: IconName,
    label_key: &'static str,
    ui: term_theme::UiTokens,
) -> Button {
    Button::new(id, ButtonVariant::Ghost)
        .w(px(28.0))
        .h(px(28.0))
        .prefix(tinted_icon(icon, 16.0, to_hsla(ui.muted)))
        .tooltip(i18n(label_key).to_owned())
}

/// Top chrome for a terminal panel, including its active-session breadcrumb.
pub struct TerminalToolbarView {
    /// `None` represents the localized empty state; tab titles remain user data.
    title: Option<String>,
    transport: TransportKind,
    state: SessionState,
}

impl TerminalToolbarView {
    pub fn new(
        title: impl Into<String>,
        transport: TransportKind,
        state: SessionState,
    ) -> Self {
        Self {
            title: Some(title.into()),
            transport,
            state,
        }
    }

    fn update(
        &mut self,
        title: Option<String>,
        transport: TransportKind,
        state: SessionState,
        cx: &mut Context<Self>,
    ) {
        if self.title.as_deref() == title.as_deref()
            && self.transport == transport
            && self.state == state
        {
            return;
        }
        self.title = title;
        self.transport = transport;
        self.state = state;
        cx.notify();
    }

    /// Update the active-session props without notifying when nothing changed.
    pub fn set_session(
        &mut self,
        title: impl Into<String>,
        transport: TransportKind,
        state: SessionState,
        cx: &mut Context<Self>,
    ) {
        self.update(Some(title.into()), transport, state, cx);
    }

    pub fn clear(&mut self, cx: &mut Context<Self>) {
        self.update(
            None,
            TransportKind::Tty,
            SessionState::Disconnected,
            cx,
        );
    }
}

impl Render for TerminalToolbarView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = UiTheme::get(cx);
        let ui = theme.ui;
        let metrics = term_theme::Theme::for_mode(theme.mode).metrics;
        let location = terminal_location(self.transport);
        let title = self
            .title
            .clone()
            .unwrap_or_else(|| i18n("terminal.empty").to_owned());

        let breadcrumb = div()
            .flex_1()
            .min_w_0()
            .h(px(26.0))
            .px(px(10.0))
            .bg(to_hsla(ui.terminal_breadcrumb_bg))
            .border_1()
            .border_color(to_hsla(ui.terminal_breadcrumb_line))
            .overflow_hidden()
            .flex()
            .items_center()
            .gap(px(6.0))
            .child(
                div()
                    .text_size(ui_text_size(11.5))
                    .text_color(to_hsla(ui.muted))
                    .child(i18n("terminal.breadcrumb.shell_sessions").to_owned()),
            )
            .child(tinted_icon(
                IconName::ChevronRight,
                12.5,
                to_hsla(ui.muted),
            ))
            .child(
                div()
                    .text_size(ui_text_size(11.5))
                    .text_color(to_hsla(ui.muted))
                    .child(i18n(location).to_owned()),
            )
            .child(tinted_icon(
                IconName::ChevronRight,
                12.5,
                to_hsla(ui.muted),
            ))
            .child(
                div()
                    .text_size(ui_text_size(12.0))
                    .text_color(to_hsla(ui.terminal_breadcrumb_ink))
                    .child(title),
            )
            .child(
                div()
                    .w(px(6.0))
                    .h(px(6.0))
                    .rounded(px(3.0))
                    .bg(to_hsla(session_dot_color(self.state, ui))),
            );

        // These controls are deliberately visual only for now. Tab creation,
        // activation and closing remain interactive terminal-chrome actions.
        div()
            .id("terminal-toolbar")
            .h(px(metrics.terminal_toolbar_height))
            .w_full()
            .flex_shrink_0()
            .bg(to_hsla(ui.terminal_toolbar_bg))
            .border_b_1()
            .border_color(to_hsla(ui.line))
            .px(px(8.0))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(toolbar_button(
                        "tb-fullscreen",
                        IconName::Fullscreen,
                        "terminal.toolbar.maximize",
                        ui,
                    ))
                    .child(toolbar_button(
                        "tb-find",
                        IconName::Search,
                        "terminal.toolbar.find",
                        ui,
                    ))
                    .child(
                        div()
                            .mx(px(3.0))
                            .w(px(1.0))
                            .h(px(15.0))
                            .bg(to_hsla(ui.line)),
                    )
                    .child(toolbar_button(
                        "tb-copy",
                        IconName::Copy,
                        "terminal.toolbar.copy",
                        ui,
                    ))
                    .child(toolbar_button(
                        "tb-refresh",
                        IconName::Refresh,
                        "terminal.toolbar.refresh",
                        ui,
                    )),
            )
            .child(breadcrumb)
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(2.0))
                    .child(toolbar_button(
                        "tb-star",
                        IconName::Star,
                        "terminal.toolbar.add_to_favorites",
                        ui,
                    ))
                    .child(toolbar_button(
                        "tb-more",
                        IconName::Kebab,
                        "terminal.toolbar.pane_menu",
                        ui,
                    )),
            )
    }
}
