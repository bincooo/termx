//! Menu rows: plain shells, styled option rows, checks, separators and drag previews.
use super::geometry::{MENU_ICON_SIZE, MENU_ROW_HEIGHT, MENU_SEPARATOR_HEIGHT};
use crate::layout::LayoutExt as _;
use crate::layout::h_stack;
use crate::primitives::{IconName, tinted_icon};
use crate::theme::to_hsla;
use gpui::prelude::FluentBuilder;
use gpui::{
    BoxShadow, ElementId, Hsla, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, div, point, px,
};

/// Empty, square menu row shell. Callers provide content, state and actions.
pub fn menu_row(id: impl Into<ElementId>, background: Hsla) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .h(px(MENU_ROW_HEIGHT))
        .flex_shrink_0()
        .relative()
        .pl(px(10.0))
        .pr(px(8.0))
        // Counter the font's optical baseline bias without shifting the row hitbox.
        .pt(px(2.0))
        .bg(background)
        .row_center()
}

/// Scrollable menu contents. Place this inside the menu panel's border and
/// vertical padding so the panel edges remain fixed while options scroll.
pub fn menu_scroll_content(id: impl Into<ElementId>) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .column_stack()
}

/// Visual roles for menu options with a leading icon and trailing shortcut or hint.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum MenuRowStyle { Command, Tab, Action }

impl MenuRowStyle {
    pub fn row(self, id: impl Into<ElementId>, icon: impl Into<Option<IconName>>,
        label: impl Into<SharedString>, hint: impl Into<SharedString>, enabled: bool, cx: &gpui::App,
    ) -> gpui::Stateful<gpui::Div> {
        let ui = crate::theme::Theme::get(cx).ui;
        let action = self == Self::Action;
        let command = self == Self::Command;
        let ink = if enabled || action { ui.ink } else { ui.stepper_disabled };
        let muted = if enabled || action { ui.muted } else { ui.stepper_disabled };
        menu_row(id, gpui::transparent_black())
            .gap(px(if command {6.0} else {8.0}))
            .when(self == Self::Tab, |row| row.pr(px(10.0)))
            .when(action && !enabled, |row| row.opacity(0.45))
            .when(enabled, |row| row.cursor_pointer().hover(|s| s.bg(to_hsla(ui.menu_hover))))
            .child(h_stack().w(px(if command {16.0} else {14.0})).flex_shrink_0()
                .when_some(icon.into(), |slot,icon| slot.child(tinted_icon(icon,MENU_ICON_SIZE,to_hsla(muted)))))
            .child(div().flexible_width().overflow_hidden().whitespace_nowrap()
                .when(!command, |el| el.text_ellipsis()).ui_text(if action {11.5} else {12.0},ink).child(label.into()))
            .child(div().flex_shrink_0().when(command, |el| el.whitespace_nowrap()).ui_text(11.0,muted).child(hint.into()))
    }
}

/// Shared chrome for a pane-switch row: 14x14 check slot (6x6 `menu_check`
/// dot) plus a plain label. Callers chain padding/`.on_click(...)`.
pub fn check_menu_row(
    id: (&'static str, usize),
    checked: bool,
    label: gpui::SharedString,
    cx: &gpui::App,
) -> gpui::Stateful<gpui::Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    menu_row(id, gpui::transparent_black())
        .gap(px(8.0))
        .cursor_pointer()
        .hover(|s| s.bg(to_hsla(ui.menu_hover)))
        .child(
            h_stack()
                .w(px(14.0))
                .h(px(14.0))
                .flex_shrink_0()
                .justify_center()
                .when(checked, |slot| {
                    slot.child(div().w(px(6.0)).h(px(6.0)).bg(to_hsla(ui.menu_check)))
                }),
        )
        .child(
            div()
                .ui_text(11.5, ui.ink)
                .child(label),
        )
}

/// Compact, square, theme-aware drag preview for tree and list items.
pub fn drag_preview(
    cursor: gpui::Point<gpui::Pixels>,
    label: impl Into<SharedString>,
    icon: IconName,
    cx: &gpui::App,
) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    div().pl(cursor.x + px(12.0)).pt(cursor.y + px(10.0)).child(
        div()
            .h(px(22.0))
            .px(px(8.0))
            .border_1()
            .border_color(to_hsla(ui.menu_line))
            .bg(to_hsla(ui.menu_bg))
            .text_color(to_hsla(ui.ink))
            .text_size(crate::typography::ui_text_size(12.0))
            .shadow(vec![BoxShadow {
                color: to_hsla(ui.menu_shadow),
                offset: point(px(0.0), px(3.0)),
                blur_radius: px(8.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .row_center()
            .gap(px(6.0))
            .whitespace_nowrap()
            .child(tinted_icon(icon, 14.0, to_hsla(ui.muted)))
            .child(label.into()),
    )
}

/// Horizontal divider with the same rhythm as the top-menu geometry.
pub fn menu_separator(cx: &gpui::App) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    div()
        .w_full()
        .h(px(1.0))
        .flex_shrink_0()
        .my(px((MENU_SEPARATOR_HEIGHT - 1.0) / 2.0))
        .bg(to_hsla(ui.menu_line))
}
