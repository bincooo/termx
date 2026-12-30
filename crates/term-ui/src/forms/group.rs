//! Form grouping chrome: fieldsets, labels, hints, icon slots and previews.
use crate::layout::{h_stack, v_stack};
use crate::theme::to_hsla;
use gpui::{IntoElement, ParentElement, SharedString, Styled, div, px, relative};

/// Font size used for secondary explanatory text in compact forms.
pub const HINT_TEXT_SIZE: f32 = 11.0;

/// Height shared by compact input fields and dialog actions.
pub const COMPACT_FORM_HEIGHT: f32 = 26.0;

/// Fieldset with a real gap in the top border for the title. The line is
/// built from separate segments so it cannot show through text in any theme.
pub fn settings_fieldset(
    title: impl Into<SharedString>,
    body: impl IntoElement,
    cx: &gpui::App,
) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    let title = title.into();
    let line = to_hsla(ui.control_line);
    v_stack()
        .w_full()
        .flex_shrink_0()
        .child(
            h_stack()
                .relative()
                .w_full()
                .child(div().w(px(12.0)).h(px(1.0)).flex_shrink_0().bg(line))
                .child(
                    form_label(title.as_ref().to_uppercase(), cx)
                        .px(px(4.0))
                        .flex_shrink_0(),
                )
                .child(div().flex_1().h(px(1.0)).bg(line))
                .child(
                    div()
                        .absolute()
                        .top(relative(0.5))
                        .bottom_0()
                        .left_0()
                        .w(px(1.0))
                        .bg(line),
                )
                .child(
                    div()
                        .absolute()
                        .top(relative(0.5))
                        .bottom_0()
                        .right_0()
                        .w(px(1.0))
                        .bg(line),
                ),
        )
        .child(
            form_section()
                .border_l_1()
                .border_r_1()
                .border_b_1()
                .border_color(line)
                .p(px(12.0))
                .child(body),
        )
}

/// Left-aligned form group with a small label-to-control gap.
pub fn form_section() -> gpui::Div {
    v_stack()
        .w_full()
        .flex_shrink_0()
        .gap(px(crate::theme::SPACE_TIGHT))
}
/// A muted, consistently sized form field label.
pub fn form_label(text: impl Into<SharedString>, cx: &gpui::App) -> gpui::Div {
    form_text(text.into(), cx, 12.0)
}
/// Secondary explanatory text for a form field or group.
pub fn form_hint(text: impl Into<SharedString>, cx: &gpui::App) -> gpui::Div {
    form_text(text.into(), cx, HINT_TEXT_SIZE)
}

fn form_text(text: SharedString, cx: &gpui::App, size: f32) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    div()
        .text_size(crate::typography::ui_text_size(size))
        .text_color(to_hsla(ui.muted))
        .child(text)
}
/// Fixed trailing icon slot for form controls. It right-aligns its child so the
/// icon edge matches `INPUT_INSET`; the caller supplies interaction.
#[must_use]
pub fn input_icon_slot() -> gpui::Div {
    h_stack()
        .w(px(crate::theme::INPUT_ICON_BOX))
        .h_full()
        .flex_shrink_0()
        .justify_end()
}

/// A bordered, theme-aware preview area for form content.
pub fn form_preview(cx: &gpui::App) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    v_stack()
        .w_full()
        .px(px(10.0))
        .py(px(8.0))
        .bg(to_hsla(ui.control_bg))
        .border_1()
        .border_color(to_hsla(ui.control_line))
        .gap(px(4.0))
}
