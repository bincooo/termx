//! Square checkbox with an optional label. The caller owns the checked
//! state and attaches the action with `.on_click(...)`; this component owns
//! only the chrome (box, check mark, label) and click wiring. Configuration
//! is resolved from the theme in `new` and stored through builder methods,
//! following the component paradigm in `rules/STYLED.md`.
use crate::{IconName, create_icon, to_hsla};
use gpui::{
    App, ClickEvent, ElementId, Hsla, InteractiveElement, ParentElement, StatefulInteractiveElement,
    StyleRefinement, Styled, Window, div, prelude::FluentBuilder, prelude::Refineable, px,
};
use std::rc::Rc;
use term_theme::UiTokens;

/// Square checkbox and optional label; the caller owns and updates its
/// checked state and attaches the action with `.on_click(...)`.
#[derive(gpui::IntoElement)]
pub struct Checkbox {
    id: ElementId,
    checked: bool,
    label: &'static str,
    box_bg: Hsla,
    box_line: Hsla,
    focus: Hsla,
    hover_bg: Hsla,
    mark: Hsla,
    label_ink: Hsla,
    style: StyleRefinement,
    children: Vec<gpui::AnyElement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl Checkbox {
    pub fn new(id: impl Into<ElementId>, checked: bool, label: &'static str, ui: &UiTokens) -> Self {
        Self {
            id: id.into(),
            checked,
            label,
            box_bg: to_hsla(if checked { ui.active } else { ui.control_bg }),
            box_line: to_hsla(if checked {
                ui.checkbox_checked_line
            } else {
                ui.sender_field_line
            }),
            focus: to_hsla(ui.control_focus),
            hover_bg: to_hsla(ui.control_hover),
            mark: to_hsla(ui.checkbox_mark),
            label_ink: to_hsla(if checked { ui.ink } else { ui.sender_controls_ink }),
            style: StyleRefinement::default(),
            children: Vec::new(),
            on_click: None,
        }
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl ParentElement for Checkbox {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl Styled for Checkbox {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui::RenderOnce for Checkbox {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let focus = self.focus;
        let hover_bg = self.hover_bg;
        let checked = self.checked;
        let mut el = div()
            .id(self.id)
            .px(px(3.0))
            .h(px(22.0))
            .flex()
            .items_center()
            .gap(px(5.0))
            .hover(move |s| s.bg(hover_bg))
            .cursor_pointer()
            .child(
                div()
                    .w(px(14.0))
                    .h(px(14.0))
                    .bg(self.box_bg)
                    .border_1()
                    .border_color(self.box_line)
                    .hover(move |s| s.border_color(focus))
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(checked, |el| {
                        el.child(create_icon(IconName::Check, 12.0, self.mark))
                    }),
            )
            .when(!self.label.is_empty(), |el| {
                el.child(
                    div()
                        .h_full()
                        .flex()
                        .items_center()
                        .text_size(crate::ui_text_size(12.0))
                        .text_color(self.label_ink)
                        .child(self.label),
                )
            });
        el.style().refine(&self.style);
        if let Some(handler) = &self.on_click {
            let handler = Rc::clone(handler);
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        el
    }
}
