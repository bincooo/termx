//! Controlled choice widgets. A host supplies the value and attaches its change handler.
use crate::layout::LayoutExt as _;
use crate::layout::h_stack;
use crate::primitives::{IconName, tinted_icon};
use crate::theme::to_hsla;
use gpui::{
    Div, ElementId, InteractiveElement, ParentElement, SharedString, Stateful, Styled, div,
    prelude::FluentBuilder, px,
};

/// Labelled, host-controlled checkbox or radio; the mark is chosen by the public alias.
pub struct ChoiceMark<const CHECKBOX: bool> {
    id: ElementId,
    selected: bool,
    label: Option<SharedString>,
}
pub type Checkbox = ChoiceMark<true>;
pub type Radio = ChoiceMark<false>;

impl<const CHECKBOX: bool> ChoiceMark<CHECKBOX> {
    pub fn new(id: impl Into<ElementId>, selected: bool) -> Self {
        Self {
            id: id.into(),
            selected,
            label: None,
        }
    }
    pub fn label(mut self, text: impl Into<SharedString>) -> Self {
        self.label = Some(text.into());
        self
    }
    pub fn draw(self, cx: &gpui::App) -> Stateful<Div> {
        let Self {
            id,
            selected,
            label,
        } = self;
        let ui = crate::theme::Theme::get(cx).ui;
        let line = match (CHECKBOX, selected) {
            (true, true) => ui.checkbox_checked_line,
            (true, false) => ui.footer_panel_field_line,
            (false, true) => ui.control_focus,
            (false, false) => ui.control_line,
        };
        let mark = h_stack()
            .size(px(14.0))
            .justify_center()
            .border_1()
            .border_color(to_hsla(line))
            .bg(to_hsla(if CHECKBOX && selected {
                ui.active
            } else {
                ui.control_bg
            }))
            .hover(move |s| s.border_color(to_hsla(ui.control_focus)))
            .when(CHECKBOX && selected, |el| {
                el.child(tinted_icon(
                    IconName::Check,
                    12.0,
                    to_hsla(ui.checkbox_mark),
                ))
            })
            .when(!CHECKBOX && selected, |el| {
                el.child(div().size(px(6.0)).bg(to_hsla(ui.radio_dot)))
            });
        h_stack()
            .id(id)
            .px(px(3.0))
            .h(px(22.0))
            .gap(px(5.0))
            .cursor_pointer()
            .hover(move |s| s.bg(to_hsla(ui.control_hover)))
            .child(mark)
            .when_some(label.filter(|text| !text.is_empty()), |row, text| {
                row.child(
                    h_stack()
                        .h_full()
                        .line_height(px(22.0))
                        .ui_text(
                            12.0,
                            if selected {
                                ui.ink
                            } else {
                                ui.footer_panel_controls_ink
                            },
                        )
                        .child(text),
                )
            })
    }
}

/// Square switch geometry: generous hit area around a padded 31×18 track.
pub const SWITCH_HIT_PADDING: f32 = 6.0;
pub const SWITCH_TRACK_WIDTH: f32 = 31.0;
pub const SWITCH_TRACK_HEIGHT: f32 = 18.0;
pub const SWITCH_THUMB_SIZE: f32 = 13.0;
pub const SWITCH_TRACK_INSET: f32 = 3.0;

/// Compact square-cornered on/off switch. The caller owns state and behavior.
pub struct Switch {
    id: ElementId,
    checked: bool,
}

impl Switch {
    pub fn new(id: impl Into<ElementId>, checked: bool) -> Self {
        Self {
            id: id.into(),
            checked,
        }
    }

    pub fn draw(self, cx: &gpui::App) -> gpui::Stateful<gpui::Div> {
        let ui = crate::theme::Theme::get(cx).ui;
        let Self { id, checked } = self;
        let track = to_hsla(if checked {
            ui.control_focus
        } else {
            ui.control_line
        });
        let thumb = to_hsla(if checked { ui.ink } else { ui.muted });
        div()
            .id(id)
            .w(px(SWITCH_TRACK_WIDTH + 2.0 * SWITCH_HIT_PADDING))
            .h(px(SWITCH_TRACK_HEIGHT + 2.0 * SWITCH_HIT_PADDING))
            .p(px(SWITCH_HIT_PADDING))
            .flex_shrink_0()
            .cursor_pointer()
            .child(
                h_stack()
                    .w(px(SWITCH_TRACK_WIDTH))
                    .h(px(SWITCH_TRACK_HEIGHT))
                    .px(px(SWITCH_TRACK_INSET))
                    .when(checked, |el| el.justify_end())
                    .bg(track)
                    .child(
                        div()
                            .w(px(SWITCH_THUMB_SIZE))
                            .h(px(SWITCH_THUMB_SIZE))
                            .bg(thumb),
                    ),
            )
    }
}
