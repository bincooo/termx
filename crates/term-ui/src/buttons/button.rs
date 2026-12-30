//! Reusable square-cornered actions. Callers own business actions and enablement.
use crate::layout::h_stack;
use crate::layout::LayoutExt as _;
use crate::primitives::{IconName, tinted_icon, with_tooltip};
use crate::theme::to_hsla;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement, Interactivity, IntoElement, ParentElement, SharedString,
    RenderOnce, StatefulInteractiveElement, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder, px,
};
use term_theme::{ColorRgba};

/// Native GPUI compact button retaining caller-owned events and TermX colors.
#[derive(gpui::IntoElement)]
pub struct Button {
    id: ElementId,
    button: gpui::Stateful<gpui::Div>,
    hover: Option<Hsla>,
    variant: ButtonVariant,
    prefix: Option<AnyElement>,
    content: Vec<AnyElement>,
    suffix: Option<AnyElement>,
}

impl Styled for Button {
    fn style(&mut self) -> &mut StyleRefinement {
        self.button.style()
    }
}

impl ParentElement for Button {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.content.extend(elements);
    }
}

impl InteractiveElement for Button {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.button.interactivity()
    }
}

impl Button {
    /// Leading slot. A slot without a label makes an icon-only button.
    pub fn prefix(mut self, element: impl IntoElement) -> Self {
        self.prefix = Some(element.into_any_element());
        self
    }

    /// Trailing slot. Always follows the content, independent of builder call order.
    pub fn suffix(mut self, element: impl IntoElement) -> Self {
        self.suffix = Some(element.into_any_element());
        self
    }

    pub fn tooltip(mut self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.button = with_tooltip(self.button.aria_label(text.clone()), text);
        self
    }

    pub fn hover_color(mut self, color: Hsla) -> Self {
        self.hover = Some(color);
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.button = self.button.on_click(handler);
        self
    }
}

impl RenderOnce for Button {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let colors = crate::theme::DesignColors::from_ui(cx);
        let (button, hover) = match self.variant {
            ButtonVariant::Ghost => (self.button, ui.hover),
            ButtonVariant::Primary => (self.button.bg(to_hsla(colors.primary_bg)).text_color(to_hsla(colors.primary_text)), colors.primary_hover),
            ButtonVariant::Danger => (self.button.bg(to_hsla(colors.danger_bg)).text_color(to_hsla(colors.danger_text)), colors.danger_hover),
            ButtonVariant::Secondary => (self.button.bg(to_hsla(ui.control_bg)).text_color(to_hsla(ui.ink)).border_color(to_hsla(ui.control_line)), ui.control_hover),
        };
        let active = to_hsla(if self.variant == ButtonVariant::Ghost { ui.active } else { hover });
        let hover = self.hover.unwrap_or_else(|| to_hsla(hover));
        let focus = to_hsla(colors.border_focus);
        let button = button.role(gpui::accesskit::Role::Button)
            .children(self.prefix).children(self.content).children(self.suffix)
            .hover(move |s| s.bg(hover)).active(move |s| s.bg(active));
        if self.variant == ButtonVariant::Ghost { return button; }
        let handle = window.use_keyed_state(self.id, cx, |_, cx| cx.focus_handle())
            .read(cx).clone().tab_index(0).tab_stop(true);
        button.track_focus(&handle)
            .focus_visible(move |s| s.border_1().border_color(focus))
            .on_any_mouse_down(|_, window, _| window.prevent_default())
    }
}

/// Ghost actions have no fill or border at rest and leave focus with the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonVariant { Primary, Secondary, Danger, Ghost }

impl Button {
    pub fn new(id: impl Into<ElementId>, variant: ButtonVariant) -> Self {
        let id = id.into();
        let button = h_stack().id(id.clone()).flex_shrink_0().justify_center().cursor_pointer();
        let button = match variant {
            ButtonVariant::Ghost => button.size(px(24.0)),
            _ => button.h(px(crate::forms::COMPACT_FORM_HEIGHT)).px(px(14.0))
                .overflow_hidden().whitespace_nowrap().text_size(crate::typography::ui_text_size(11.5))
                .when(variant == ButtonVariant::Primary, |el| el.gap(px(7.0)))
                .when(variant == ButtonVariant::Secondary, |el| el.border_1()),
        };
        Self { id, button, variant, hover: None, prefix: None, content: Vec::new(), suffix: None }
    }
}

/// Square close control: a light-theme hover uses a white mark on a red background.
/// Callers attach the close action; default styling remains neutral.
pub fn window_close_button(
    id: &'static str,
    width: f32,
    cx: &gpui::App,
    light_theme: bool,
) -> gpui::Stateful<gpui::Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    let ink = to_hsla(ui.window_chrome_ink);
    let hover = to_hsla(ui.window_close_hover);
    div()
        .id(id)
        .group("termx-window-close")
        .w(px(width))
        .h_full()
        .row_center()
        .justify_center()
        .hover(move |style| style.bg(hover))
        .cursor_pointer()
        .child(
            tinted_icon(IconName::Close, 14.0, ink).when(light_theme, |icon| {
                icon.group_hover("termx-window-close", |style| {
                    style.text_color(to_hsla(ColorRgba::rgb(0xffffff)))
                })
            }),
        )
}
