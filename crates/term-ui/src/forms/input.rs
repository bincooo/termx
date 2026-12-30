//! Single-line frames around entity-owned editors.
use super::COMPACT_FORM_HEIGHT;
use crate::buttons::{Button, ButtonVariant};
use crate::layout::LayoutExt as _;
use crate::layout::h_stack;
use crate::primitives::{IconName, tinted_icon};
use crate::theme::{INPUT_ICON_BOX, INPUT_ICON_GAP, INPUT_INSET, to_hsla};
use gpui::{
    AnyElement, App, ClickEvent, Div, ElementId, Entity, Focusable, InteractiveElement,
    Interactivity, IntoElement, MouseButton, ParentElement, RenderOnce, SharedString, Stateful,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, div, px,
};
/// A compact frame around one editor. Decorations never become part of its editable value.
#[derive(gpui::IntoElement)]
pub struct Input {
    frame: Stateful<Div>,
    editor: Entity<super::TextInput>,
    prefix: Option<AnyElement>,
    suffix: Option<AnyElement>,
    clear: Option<(ElementId, SharedString)>,
    invalid: bool,
    filter: bool,
    placeholder: Option<SharedString>,
}

impl Input {
    pub fn new(id: impl Into<ElementId>, state: &Entity<super::TextInput>) -> Self {
        let edit = state.clone();
        let frame = h_stack()
            .id(id)
            .relative()
            .min_w_0()
            .h(px(COMPACT_FORM_HEIGHT))
            .px(px(INPUT_INSET))
            .gap(px(INPUT_ICON_GAP))
            .flex_shrink_0()
            .border_1()
            .overflow_hidden()
            .cursor_text()
            .text_size(crate::typography::ui_text_size(12.0));
        let frame = frame.on_mouse_down(MouseButton::Left, move |_, w, cx| {
            w.focus(&edit.read(cx).focus_handle(cx), cx);
            cx.stop_propagation();
        });
        Self {
            frame,
            editor: state.clone(),
            prefix: None,
            suffix: None,
            clear: None,
            invalid: false,
            filter: false,
            placeholder: None,
        }
    }

    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }
    pub fn invalid(mut self, yes: bool) -> Self {
        self.invalid = yes;
        self
    }
    pub fn prefix(mut self, el: impl IntoElement) -> Self {
        self.prefix = Some(el.into_any_element());
        self
    }
    pub fn suffix(mut self, el: impl IntoElement) -> Self {
        self.suffix = Some(el.into_any_element());
        self
    }

    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.frame = self.frame.on_click(f);
        self
    }

    pub fn clearable(mut self, id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        self.clear = Some((id.into(), label.into()));
        self
    }

    pub fn filter_surface(mut self) -> Self {
        self.filter = true;
        self
    }
}

impl Styled for Input {
    fn style(&mut self) -> &mut StyleRefinement {
        self.frame.style()
    }
}
impl InteractiveElement for Input {
    fn interactivity(&mut self) -> &mut Interactivity {
        self.frame.interactivity()
    }
}
impl RenderOnce for Input {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let focused = self.editor.read(cx).focus_handle(cx).is_focused(window);
        let placeholder = (!focused && self.editor.read(cx).text().is_empty())
            .then_some(self.placeholder)
            .flatten();
        let clear = self
            .clear
            .filter(|_| !self.editor.read(cx).text().is_empty())
            .map(|(id, label)| {
                let edit = self.editor.clone();
                Button::new(id, ButtonVariant::Ghost)
                    .size(px(20.0))
                    .tooltip(label)
                    .prefix(tinted_icon(IconName::Close, 12.0, to_hsla(ui.muted)))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(move |_, w, cx| {
                        edit.update(cx, |e, cx| e.set_text("", cx));
                        w.focus(&edit.read(cx).focus_handle(cx), cx);
                        cx.stop_propagation();
                    })
            });
        let hot = to_hsla(if self.invalid {
            ui.error_dot
        } else {
            ui.control_focus
        });
        let line = to_hsla(if self.filter {
            ui.filter_line
        } else {
            ui.control_line
        });
        let hover = to_hsla(ui.control_hover);
        self.frame
            .text_color(to_hsla(ui.ink))
            .bg(to_hsla(if self.filter {
                ui.filter_bg
            } else {
                ui.control_bg
            }))
            .border_color(if self.invalid || focused { hot } else { line })
            .hover(move |s| s.border_color(hot).bg(hover))
            .children(self.prefix)
            .child(
                div()
                    .relative()
                    .flexible_width()
                    .h_full()
                    .row_center()
                    .overflow_hidden()
                    .children(placeholder.map(|label| {
                        div()
                            .absolute()
                            .text_color(to_hsla(ui.placeholder))
                            .child(label)
                    }))
                    .child(self.editor),
            )
            .children(clear)
            .children(self.suffix)
    }
}

/// A password frame around an already masked (or explicitly revealed) editor.
/// Does not retain a second copy of the secret or own the visibility setting.
#[derive(gpui::IntoElement)]
pub struct PasswordInput {
    input: Input,
    eye: ElementId,
}

impl PasswordInput {
    pub fn new(input: Input, eye: impl Into<ElementId>) -> Self {
        Self {
            input,
            eye: eye.into(),
        }
    }
}
impl RenderOnce for PasswordInput {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let edit = self.input.editor.clone();
        let visible = edit.read(cx).is_revealed();
        let eye = Button::new(self.eye, ButtonVariant::Ghost)
            .w(px(INPUT_ICON_BOX))
            .h_full()
            .justify_end()
            .prefix(tinted_icon(
                if visible {
                    IconName::EyeOff
                } else {
                    IconName::Eye
                },
                14.0,
                to_hsla(if visible { ui.ink } else { ui.muted }),
            ))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, w, cx| {
                edit.update(cx, |e, cx| e.toggle_reveal(cx));
                w.refresh();
                cx.stop_propagation();
            });
        self.input
            .prefix(tinted_icon(IconName::Lock, 14.0, to_hsla(ui.muted)))
            .suffix(eye)
    }
}
