//! Compact square-cornered on/off switch. The caller owns the checked state
//! and behavior; this component owns only the chrome and click wiring. Like
//! [`crate::NumberField`], configuration is stored through builder methods
//! and the element is built in the `RenderOnce` impl.
use crate::to_hsla;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement, IntoElement,
    ParentElement, StatefulInteractiveElement, Styled, Window, div, prelude::FluentBuilder, px,
};
use std::rc::Rc;
use term_theme::UiTokens;

/// Square switch geometry: generous hit area around a padded 31×18 track.
pub const SWITCH_HIT_PADDING: f32 = 6.0;
pub const SWITCH_TRACK_WIDTH: f32 = 31.0;
pub const SWITCH_TRACK_HEIGHT: f32 = 18.0;
pub const SWITCH_THUMB_SIZE: f32 = 13.0;
pub const SWITCH_TRACK_INSET: f32 = 3.0;

/// An on/off switch; callers chain `.on_click(...)` to flip their own state.
#[derive(gpui::IntoElement)]
pub struct Switch {
    id: ElementId,
    checked: bool,
    track: Hsla,
    thumb: Hsla,
    relative: bool,
    children: Vec<AnyElement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl Switch {
    /// A switch showing `checked`; theme colors resolve from `ui` here so
    /// callers pass no palette of their own.
    pub fn new(id: impl Into<ElementId>, checked: bool, ui: &UiTokens) -> Self {
        Self {
            id: id.into(),
            checked,
            track: to_hsla(if checked {
                ui.control_focus
            } else {
                ui.control_line
            }),
            thumb: to_hsla(if checked { ui.ink } else { ui.muted }),
            relative: false,
            children: Vec::new(),
            on_click: None,
        }
    }

    /// Extra child painted after the track (bounds probes in tests), if any.
    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    /// Position the root relatively (needed by absolute-positioned children).
    pub fn relative(mut self) -> Self {
        self.relative = true;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl gpui::RenderOnce for Switch {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .id(self.id)
            .w(px(SWITCH_TRACK_WIDTH + 2.0 * SWITCH_HIT_PADDING))
            .h(px(SWITCH_TRACK_HEIGHT + 2.0 * SWITCH_HIT_PADDING))
            .p(px(SWITCH_HIT_PADDING))
            .flex_shrink_0()
            .cursor_pointer()
            .when(self.relative, |el| el.relative())
            .child(
                div()
                    .w(px(SWITCH_TRACK_WIDTH))
                    .h(px(SWITCH_TRACK_HEIGHT))
                    .px(px(SWITCH_TRACK_INSET))
                    .flex()
                    .items_center()
                    .when(self.checked, |el| el.justify_end())
                    .bg(self.track)
                    .child(div().w(px(SWITCH_THUMB_SIZE)).h(px(SWITCH_THUMB_SIZE)).bg(self.thumb)),
            );
        for child in self.children {
            el = el.child(child);
        }
        if let Some(handler) = self.on_click {
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        el
    }
}
