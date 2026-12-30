//! A menu item describes what is shown; its host owns selection and window events.

use gpui::{px, ElementId, Hsla, InteractiveElement, ParentElement, SharedString, Styled, div};
use gpui::prelude::FluentBuilder;
use crate::layout::h_stack;
use crate::menus::menu_row;
use crate::primitives::{tinted_icon, IconName};
use crate::theme::to_hsla;

#[derive(Clone)]
pub struct MenuItem<A, S> {
    pub action: A,
    pub label: String,
    pub icon: Option<IconName>,
    pub shortcut: &'static str,
    pub checked: bool,
    pub disabled: bool,
    pub submenu: Option<S>,
}

impl<A, S> MenuItem<A, S> {
    pub fn new(action: A, label: impl Into<String>) -> Self {
        Self {
            action, label: label.into(), icon: None, shortcut: "",
            checked: false, disabled: false, submenu: None,
        }
    }

    pub fn icon(mut self, value: IconName) -> Self {
        self.icon = Some(value);
        self
    }

    pub fn keys(mut self, value: &'static str) -> Self {
        self.shortcut = value;
        self
    }

    pub fn checked(mut self, value: bool) -> Self {
        self.checked = value;
        self
    }

    pub fn disabled(mut self, value: bool) -> Self {
        self.disabled = value;
        self
    }

    pub fn submenu(mut self, value: S) -> Self {
        self.submenu = Some(value);
        self
    }

    /// Draw presentation only; the host supplies a translated label and attaches events.
    pub fn draw(
        &self, id: impl Into<ElementId>, label: &str, radio: bool, is_hovered: bool,
        hover_bg: Hsla, mono_font: SharedString, cx: &gpui::App,
    ) -> gpui::Stateful<gpui::Div> {
        let ui = crate::theme::Theme::get(cx).ui;
        let Self { icon, shortcut, checked, disabled, .. } = *self;
        let row_bg = if is_hovered {
            hover_bg
        } else {
            gpui::transparent_black()
        };
        let label_col = if disabled {
            to_hsla(ui.muted).opacity(0.55)
        } else if is_hovered {
            to_hsla(ui.ink_active)
        } else {
            to_hsla(ui.control_text)
        };
        let icon_col = if disabled {
            to_hsla(ui.muted).opacity(0.45)
        } else if is_hovered {
            to_hsla(ui.ink)
        } else {
            to_hsla(ui.muted)
        };
        let hint_col = if disabled {
            to_hsla(ui.muted).opacity(0.45)
        } else {
            to_hsla(ui.muted)
        };
        menu_row(id, row_bg)
            .when(!disabled, |row| row.cursor_pointer().hover(move |s| s.bg(hover_bg)))
            .when(disabled, |el| el.cursor_default())
            .child(
                // Fixed 14×14 left icon / check column so all labels share one exact X axis (`image-5.png`)
                h_stack()
                    .w(px(14.0))
                    .h(px(14.0))
                    .flex_shrink_0()
                    .justify_center()
                    .when_some(icon, |slot, ic| slot.child(tinted_icon(ic, 14.0, icon_col)))
                    .when(icon.is_none() && checked, |slot| {
                        if radio {
                            slot.child(div().w(px(5.0)).h(px(5.0)).bg(to_hsla(ui.control_focus)))
                        } else {
                            slot.child(tinted_icon(IconName::Check, 13.0, to_hsla(ui.ink)))
                        }
                    }),
            )
            .child(
                div()
                    .ml(px(8.0))
                    .flex_1()
                    .min_w(px(0.0))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(crate::typography::ui_text_size(12.0))
                    .text_color(label_col)
                    .child(label.to_owned()),
            )
            .when(!shortcut.is_empty(), |el| {
                el.child(
                    div()
                        .ml(px(12.0))
                        .font_family(mono_font)
                        .text_size(crate::typography::ui_text_size(11.0))
                        .text_color(hint_col)
                        .child(shortcut),
                )
            })
            .when(self.submenu.is_some(), |el| {
                el.child(
                    h_stack()
                        .ml(px(8.0))
                        .w(px(12.0))
                        .justify_end()
                        .child(tinted_icon(IconName::ChevronRight, 12.0, icon_col)),
                )
            })
    }
}
