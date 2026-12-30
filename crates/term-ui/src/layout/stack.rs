//! Flex stacks and the extension methods every component styles with.

use gpui::{Div, Styled, div};

/// Vertical flex container; sizing and spacing belong to the caller.
pub fn v_stack() -> Div {
    div().flex().flex_col()
}

/// Horizontal flex container with children centered across the row.
pub fn h_stack() -> Div {
    div().flex().items_center()
}

pub trait LayoutExt: Styled + Sized {
    fn ui_text(self, size: f32, color: term_theme::ColorRgba) -> Self {
        self.text_size(crate::typography::ui_text_size(size)).text_color(crate::theme::to_hsla(color))
    }

    fn row_center(self) -> Self {
        self.flex().items_center()
    }
    fn column_stack(self) -> Self {
        self.flex().flex_col()
    }
    fn flexible_width(self) -> Self {
        self.flex_1().min_w_0()
    }
    fn ellipsis_line(self) -> Self {
        self.overflow_hidden().whitespace_nowrap().text_ellipsis()
    }
}

impl<T: Styled> LayoutExt for T {}
