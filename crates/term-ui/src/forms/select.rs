//! Select controls: trigger, popup geometry, popup surfaces and option rows.
use super::group::COMPACT_FORM_HEIGHT;
use crate::layout::LayoutExt as _;
use crate::primitives::{IconName, tinted_icon};
use crate::theme::to_hsla;
use gpui::prelude::FluentBuilder;
use gpui::{
    ElementId, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, px,
};

/// Shared geometry and appearance for select controls and their detached menus.
pub const SELECT_GAP: f32 = 6.0;
/// Height of one compact select option.
pub const SELECT_ROW_HEIGHT: f32 = 26.0;
/// Vertical inset surrounding a detached select menu.
pub const SELECT_MENU_PADDING: f32 = 4.0;

/// Position a menu to the same width as its trigger, with a visible gap; flip
/// above only if there is insufficient room below. Coordinates share an origin.
#[must_use]
pub fn select_popup_rect(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    menu_height: f32,
    viewport_height: f32,
) -> (f32, f32, f32, bool) {
    let below = viewport_height - (y + height);
    if below < menu_height + SELECT_GAP && y > below {
        (
            x,
            width.max(1.0),
            (y - menu_height - SELECT_GAP).max(4.0),
            false,
        )
    } else {
        (x, width.max(1.0), y + height + SELECT_GAP, true)
    }
}

/// Fit a scrolling popup on the roomier side of its trigger without covering it.
/// Returns (x, width, top, actual height, opens below) in viewport coordinates.
#[must_use]
pub fn select_popup_rect_fit(
    x: f32,
    y: f32,
    width: f32,
    height: f32,
    desired_height: f32,
    viewport_height: f32,
) -> (f32, f32, f32, f32, bool) {
    let above = (y - SELECT_GAP - 4.0).max(0.0);
    let below = (viewport_height - y - height - SELECT_GAP - 4.0).max(0.0);
    let opens_below = below >= desired_height || (above < desired_height && below >= above);
    let actual = desired_height
        .min(if opens_below { below } else { above })
        .max(1.0);
    let top = if opens_below {
        y + height + SELECT_GAP
    } else {
        y - SELECT_GAP - actual
    };
    (x, width.max(1.0), top, actual, opens_below)
}

#[must_use]
/// Compute the height of a select popup including its border and insets.
pub fn select_menu_height(option_count: usize) -> f32 {
    option_count as f32 * SELECT_ROW_HEIGHT + 2.0 * SELECT_MENU_PADDING + 2.0
}

/// Match independently rounded option, padding and frame lengths at display scale.
#[must_use]
pub fn select_menu_height_at_scale(option_count: usize, scale: f32) -> f32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let device = |length: f32| (length * scale - 0.5).ceil();
    (option_count as f32 * device(SELECT_ROW_HEIGHT)
        + 2.0 * (device(SELECT_MENU_PADDING) + device(1.0).max(1.0)))
        / scale
}

/// Natural menu height unless the caller explicitly supplies a height limit.
/// Viewport fitting is separate; when content exceeds the actual viewport, show a scrollbar.
#[must_use]
pub fn select_requested_height(option_count: usize, height_limit: Option<f32>) -> f32 {
    let natural = select_menu_height(option_count);
    height_limit.map_or(natural, |limit| natural.min(limit.max(1.0)))
}

/// Clip a select label to its inner content area, leaving padding and any trailing icon clear.
pub fn select_value(value: impl Into<SharedString>) -> gpui::Div {
    div()
        .flexible_width()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(value.into())
}

/// A select's trailing icon keeps its size while the adjacent value truncates.
pub fn select_indicator(name: IconName, size_px: f32, color: Hsla) -> gpui::Svg {
    tinted_icon(name, size_px, color).flex_shrink_0()
}

/// Themed select trigger shell with explicit open and hover feedback.
pub fn select_trigger(
    id: impl Into<ElementId>,
    cx: &gpui::App,
    open: bool,
) -> gpui::Stateful<gpui::Div> {
    select_trigger_configured(
        id,
        cx,
        SelectTriggerConfig {
            open,
            ..Default::default()
        },
    )
}

/// Presentation configuration for a reusable select. Editable controls supply their own
/// text hitbox and IME handler; the indicator remains a separately clickable menu trigger.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SelectTriggerConfig {
    pub open: bool,
    pub editable: bool,
    pub focused: bool,
}

pub fn select_trigger_configured(
    id: impl Into<ElementId>,
    cx: &gpui::App,
    config: SelectTriggerConfig,
) -> gpui::Stateful<gpui::Div> {
    let colors = crate::theme::DesignColors::from_ui(cx);
    let focus = colors.border_focus;
    let hover = colors.control_hover;
    let open = config.open;
    div()
        .id(id)
        .h(px(COMPACT_FORM_HEIGHT))
        .flex_shrink_0()
        .min_w_0()
        .overflow_hidden()
        .px(px(crate::theme::INPUT_INSET))
        .bg(to_hsla(if open { hover } else { colors.surface_control }))
        .border_1()
        .border_color(to_hsla(if open || config.focused {
            focus
        } else {
            colors.border_control
        }))
        .hover(move |s| s.border_color(to_hsla(focus)).bg(to_hsla(hover)))
        .when(!config.editable, |el| el.cursor_pointer())
        .row_center()
        .justify_between()
        .gap(px(crate::theme::SPACE_RELATED))
}

/// Bordered and shadowed select popup; the caller supplies position and options.
pub fn select_menu(id: impl Into<ElementId>, cx: &gpui::App) -> gpui::Stateful<gpui::Div> {
    let colors = crate::theme::DesignColors::from_ui(cx);
    div()
        .id(id)
        .occlude()
        .bg(to_hsla(colors.surface_overlay))
        .border_1()
        .border_color(to_hsla(colors.border_overlay))
        .shadow(crate::menus::floating_menu_shadows(cx))
        .py(px(SELECT_MENU_PADDING))
        .column_stack()
}

/// Positioned select popup surface used by in-window dropdowns. The caller
/// supplies scroll handling, rows and any animation.
pub fn positioned_select_menu(
    id: impl Into<ElementId>,
    cx: &gpui::App,
    left: f32,
    top: f32,
    width: f32,
    height: f32,
) -> gpui::Stateful<gpui::Div> {
    select_menu(id, cx)
        .absolute()
        .top(px(top))
        .left(px(left))
        .w(px(width))
        .h(px(height))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
}

/// Compact select row with selected and hover feedback; caller attaches action.
pub fn select_option(
    id: impl Into<ElementId>,
    cx: &gpui::App,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    let hover = ui.menu_hover;
    div()
        .id(id)
        .h(px(SELECT_ROW_HEIGHT))
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .px(px(10.0))
        .bg(if selected {
            to_hsla(ui.active)
        } else {
            gpui::transparent_black()
        })
        .hover(move |s| s.bg(to_hsla(hover)))
        .text_color(to_hsla(ui.ink))
        .text_size(crate::typography::ui_text_size(12.0))
        .cursor_pointer()
        .row_center()
        .justify_between()
        .gap(px(crate::theme::SPACE_RELATED))
}

/// Render a choice list; the host owns focus, dismissal and selection changes.
pub fn select_rows<T, L: Into<SharedString>>(
    id: &'static str, cx: &gpui::App, options: impl IntoIterator<Item = (T, bool, L)>,
    bind: impl Fn(T, gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div>,
) -> Vec<gpui::AnyElement> {
    options.into_iter().enumerate().map(|(i, (value, selected, label))| {
        bind(value, select_option((id, i), cx, selected).child(select_value(label))).into_any_element()
    }).collect()
}
