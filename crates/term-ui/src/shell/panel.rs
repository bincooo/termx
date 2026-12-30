//! Shared dock-panel chrome shells. Business state, actions and translations
//! stay with callers.
use crate::layout::LayoutExt as _;
use crate::primitives::{IconName, tinted_icon};
use crate::theme::to_hsla;
use gpui::{Div, Hsla, Styled, div, px};

/// Inner padding of a dock panel's filter bar.
pub const PANEL_FILTER_BAR_PADDING: f32 = 6.0;
/// Size of the trailing filter glyph.
pub const PANEL_FILTER_ICON_SIZE: f32 = 14.5;

/// Outer bar shell for a dock panel's filter row.
pub fn panel_filter_bar(cx: &gpui::App) -> Div {
    let ui = crate::theme::Theme::get(cx).ui;
    div()
        .p(px(PANEL_FILTER_BAR_PADDING))
        .border_b_1()
        .border_color(to_hsla(ui.line_soft))
        .flex_shrink_0()
        .row_center()
        .gap(px(4.0))
}

/// Filter glyph shown at the trailing edge of a filter input; highlights when
/// the filter is active.
pub fn panel_filter_indicator(cx: &gpui::App, active: bool, active_color: Hsla) -> gpui::Svg {
    let ui = crate::theme::Theme::get(cx).ui;
    tinted_icon(
        IconName::Filter,
        PANEL_FILTER_ICON_SIZE,
        if active {
            active_color
        } else {
            to_hsla(ui.muted)
        },
    )
}

/// Generates the accessors every dock panel shares — `state`, `state_mut`,
/// `focus_handle`, the panel's primary `scroll_handle` (when it has one) and
/// the `Focusable` impl — so each panel crate writes the boilerplate once,
/// here (Ely: one component, one home).
///
/// ```ignore
/// term_ui::panel_impl!(Panel, State, scroll_handle);
/// term_ui::panel_impl!(Panel, State); // panel without a scroll handle
/// ```
#[macro_export]
macro_rules! panel_impl {
    ($panel:ident, $state:ty) => {
        impl $panel {
            #[must_use]
            pub fn state(&self) -> &$state {
                &self.state
            }

            pub fn state_mut(&mut self) -> &mut $state {
                &mut self.state
            }

            #[must_use]
            pub fn focus_handle(&self) -> gpui::FocusHandle {
                self.focus_handle.clone()
            }
        }

        impl gpui::Focusable for $panel {
            fn focus_handle(&self, _cx: &gpui::App) -> gpui::FocusHandle {
                self.focus_handle.clone()
            }
        }
    };
    ($panel:ident, $state:ty, $scroll:ident) => {
        impl $panel {
            #[must_use]
            pub fn state(&self) -> &$state {
                &self.state
            }

            pub fn state_mut(&mut self) -> &mut $state {
                &mut self.state
            }

            #[must_use]
            pub fn focus_handle(&self) -> gpui::FocusHandle {
                self.focus_handle.clone()
            }

            #[must_use]
            pub fn scroll_handle(&self) -> gpui::ScrollHandle {
                self.$scroll.clone()
            }
        }

        impl gpui::Focusable for $panel {
            fn focus_handle(&self, _cx: &gpui::App) -> gpui::FocusHandle {
                self.focus_handle.clone()
            }
        }
    };
}
