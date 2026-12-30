//! Shared menu surfaces: the bordered panel, its shadows and placements.
use super::geometry::MENU_PANEL_PADDING;
use crate::layout::v_stack;
use crate::theme::to_hsla;
use gpui::{
    BoxShadow, ElementId, SharedString, StatefulInteractiveElement, Styled, point, px,
};

/// Floating menu drop shadow matching `--menu-shadow`.
#[must_use]
pub fn floating_menu_shadows(cx: &gpui::App) -> Vec<BoxShadow> {
        let ui = crate::theme::Theme::get(cx).ui;
    let primary = ui.menu_shadow;
    let contact = ui.menu_shadow.with_alpha((ui.menu_shadow.a / 2).max(16));
    vec![
        BoxShadow {
            color: to_hsla(primary),
            offset: point(px(0.0), px(6.0)),
            blur_radius: px(18.0),
            spread_radius: px(0.0),
            inset: false,
        },
        BoxShadow {
            color: to_hsla(contact),
            offset: point(px(0.0), px(2.0)),
            blur_radius: px(6.0),
            spread_radius: px(0.0),
            inset: false,
        },
    ]
}

/// Positioned in-window menu surface anchored at content-relative `x`/`y`.
/// Callers add click-away guards and rows.
pub fn positioned_menu_panel(
    id: impl Into<ElementId>,
    cx: &gpui::App,
    x: f32,
    y: f32,
    width: f32,
) -> gpui::Stateful<gpui::Div> {
    menu_panel(id, cx)
        .occlude()
        .absolute()
        .left(px(x))
        .top(px(y))
        .w(px(width))
        .shadow(floating_menu_shadows(cx))
}

/// Full-surface menu panel inside a detached native popup window.
pub fn native_menu_panel(
    id: impl Into<ElementId>,
    cx: &gpui::App,
    font_family: SharedString,
) -> gpui::Stateful<gpui::Div> {
    menu_panel(id, cx)
        .size_full()
        .font_family(font_family)
}

/// A compact, symmetric menu fade. The centered layer makes the left and top
/// edges legible even on a background close to the menu's own color.
#[must_use]
pub fn compact_menu_shadow(cx: &gpui::App) -> Vec<BoxShadow> {
        let ui = crate::theme::Theme::get(cx).ui;
    let mut shadows = crate::primitives::compact_popup_shadow(cx);
    shadows.push(BoxShadow {
        color: to_hsla(ui.menu_shadow).opacity(0.75),
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(1.5),
        spread_radius: px(0.0),
        inset: false,
    });
    shadows
}

/// Shared menu surface; callers supply placement, sizing, shadow and behavior.
pub fn menu_panel(id: impl Into<ElementId>, cx: &gpui::App) -> gpui::Stateful<gpui::Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    v_stack()
        .id(id)
        .bg(to_hsla(ui.menu_bg))
        .border_1()
        .border_color(to_hsla(ui.menu_line))
        .py(px(MENU_PANEL_PADDING))
}
