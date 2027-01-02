//! Form grouping chrome: fieldsets, labels, hints, icon slots and previews.
use crate::layout::{LayoutExt as _, h_stack, v_stack};
use crate::primitives::{IconName, tinted_icon};
use crate::theme::to_hsla;
use gpui::{
    AnyElement, App, IntoElement, ParentElement, RenderOnce, SharedString, StyleRefinement,
    Styled, Window, div, px, relative,
};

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

/// A row of side-by-side fields, top-aligned so the fields' labels
/// line up even when one field carries a hint or error under its
/// control (centred alignment would float the shorter field).
pub fn form_row() -> gpui::Div {
    h_stack()
        .w_full()
        .items_start()
        .gap(px(10.0))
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

/// Danger-colored note shown in place of a field's hint after a failed
/// check. Adapted from Ely's `FormError` (`ely-core` `forms/structure.rs`):
/// same "error replaces the hint" role, drawn with term-ui tokens instead
/// of Ely's theme (info mark in `error_dot`, no entry animation).
pub fn form_error(text: impl Into<SharedString>, cx: &App) -> gpui::Div {
    let ui = crate::theme::Theme::get(cx).ui;
    h_stack()
        .gap(px(4.0))
        .child(tinted_icon(IconName::Info, 12.0, to_hsla(ui.error_dot)))
        .child(div().ui_text(HINT_TEXT_SIZE, ui.error_dot).child(text.into()))
}

/// A labelled control with a hint beneath it, or the error once the field
/// fails. Adapted from Ely's `FormField` (`ely-core` `forms/structure.rs`)
/// to term-ui's idiom: like [`settings_fieldset`] it is a builder over
/// [`form_section`], and `Styled` delegates to that root so hosts can
/// still place the field with `.flex_1()` / `.w(px(..))` in a row.
#[derive(gpui::IntoElement)]
pub struct FormField {
    root: gpui::Div,
    label: SharedString,
    hint: Option<SharedString>,
    error: Option<SharedString>,
    children: Vec<AnyElement>,
}

impl FormField {
    /// A field labelled `label`, with nothing beneath the control yet.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            root: form_section(),
            label: label.into(),
            hint: None,
            error: None,
            children: Vec::new(),
        }
    }

    /// A muted line under the control.
    pub fn hint(mut self, text: impl Into<SharedString>) -> Self {
        self.hint = Some(text.into());
        self
    }

    /// Shown in place of the hint once the field fails validation.
    pub fn error(mut self, text: impl Into<SharedString>) -> Self {
        self.error = Some(text.into());
        self
    }
}

impl ParentElement for FormField {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for FormField {
    fn style(&mut self) -> &mut StyleRefinement {
        self.root.style()
    }
}

impl RenderOnce for FormField {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let note = match &self.error {
            Some(error) => Some(form_error(error.clone(), cx).into_any_element()),
            None => self
                .hint
                .as_ref()
                .map(|hint| form_hint(hint.clone(), cx).into_any_element()),
        };
        self.root
            .child(form_label(self.label, cx))
            .children(self.children)
            .children(note)
    }
}
