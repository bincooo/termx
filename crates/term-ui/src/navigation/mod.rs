//! Shared TermX tab chrome for dock-panel and terminal-pane tab strips.
//!
//! Drag routing, activation and close semantics stay with the callers; this
//! module owns the visual language: a full-height strip with an optional soft
//! rule, selection backgrounds, title ink and the selected-tab close box.

use crate::layout::h_stack;
use crate::layout::LayoutExt as _;
use gpui::{
    Div, ElementId, Hsla, InteractiveElement, ParentElement, Pixels, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

use crate::primitives::{IconName, tinted_icon};
use crate::theme::to_hsla;
use crate::primitives::with_tooltip;

/// Tab strip container chrome: full width, fixed height, optional bottom rule.
pub fn tab_bar(
    id: impl Into<ElementId>,
    height: f32,
    background: Hsla,
    rule: Option<Hsla>,
) -> gpui::Stateful<Div> {
    let bar = h_stack()
        .id(id)
        .h(px(height))
        .w_full()
        .bg(background);
    match rule {
        Some(color) => bar.border_b_1().border_color(color),
        None => bar,
    }
}

/// One tab item's base chrome: full height, selection background, pointer.
pub fn tab_item(
    id: impl Into<ElementId>,
    selected: bool,
    active_bg: Hsla,
    inactive_bg: Hsla,
) -> gpui::Stateful<Div> {
    h_stack()
        .id(id)
        .h_full()
        .cursor_pointer()
        .bg(if selected { active_bg } else { inactive_bg })
}

/// Tab title label with selection-aware ink.
pub fn tab_title(
    text: impl Into<SharedString>,
    selected: bool,
    selected_ink: Hsla,
    normal_ink: Hsla,
    text_size: Pixels,
) -> Div {
    let text: SharedString = text.into();
    div()
        .h_full()
        .flex()
        .items_center()
        .ellipsis_line()
        .text_size(text_size)
        .text_color(if selected { selected_ink } else { normal_ink })
        .child(text)
}

/// Close box shown inside the selected tab. Callers chain `.on_click(...)`
/// and any mouse guards the strip needs.
pub fn tab_close_button(
    id: impl Into<ElementId>,
    tip: impl Into<SharedString>,
    cx: &gpui::App,
    box_size: f32,
    icon_size: f32,
) -> gpui::Stateful<Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    with_tooltip(
        h_stack()
            .id(id)
            .w(px(box_size))
            .h(px(box_size))
            .justify_center()
            .hover(|s| s.bg(to_hsla(ui.hover)))
            .active(|s| s.bg(to_hsla(ui.active)))
            .child(tinted_icon(IconName::Close, icon_size, to_hsla(ui.muted))),
        tip)
}
