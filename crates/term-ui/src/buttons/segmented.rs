use crate::layout::LayoutExt as _;
use crate::theme::to_hsla;
use gpui::{BoxShadow, ElementId, InteractiveElement, Styled, div, point, px, prelude::FluentBuilder};

/// Compact, square-cornered single-choice control track. Add two or more flexible
/// `segmented_option` children; the caller owns the selected value.
pub fn segmented_group(cx: &gpui::App) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    div()
        .w_full()
        .h(px(crate::theme::SEGMENTED_HEIGHT))
        .flex_shrink_0()
        .p(px(2.0))
        .border_1()
        .border_color(to_hsla(ui.segmented_line))
        .bg(to_hsla(ui.segmented_track))
        .flex()
        .items_stretch()
}

/// An option in a compact segmented control. Only attach an action when
/// `enabled` is true; callers may supply any number of children or labels.
pub fn segmented_option(
    id: impl Into<ElementId>,
    selected: bool,
    enabled: bool,
    cx: &gpui::App,
) -> gpui::Stateful<gpui::Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    let hover = to_hsla(ui.hover);
    div()
        .id(id)
        .flex_auto()
        .min_w_0()
        .h_full()
        .row_center()
        .justify_center()
        .px(px(4.0))
        .overflow_hidden()
        .whitespace_nowrap()
        .text_size(crate::typography::ui_text_size(12.0))
        .text_color(to_hsla(if selected {
            ui.segmented_selected_ink
        } else {
            ui.control_text
        }))
        .when(selected, |el| {
            el.bg(to_hsla(ui.segmented_selected))
                .border_1()
                .border_color(to_hsla(ui.segmented_selected_line))
                .shadow(vec![BoxShadow {
                    color: to_hsla(ui.menu_shadow.with_alpha(20)),
                    offset: point(px(0.0), px(1.0)),
                    blur_radius: px(2.0),
                    spread_radius: px(0.0),
                    inset: false,
                }])
        })
        .when(enabled, |el| {
            el.cursor_pointer()
                .when(!selected, |el| el.hover(move |style| style.bg(hover)))
        })
        .when(!enabled, |el| el.opacity(0.55))
}
