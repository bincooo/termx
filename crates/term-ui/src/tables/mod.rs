//! Shared TermX table chrome: column specs plus header, row and cell builders.
//!
//! The Files and Monitor panels both draw sortable tables over the same TermX
//! language (ellipsized fixed cells, one flexible column, a quiet header with a
//! reserved sort slot). Business state, sorting policy and interaction wiring
//! stay with the callers; this module only owns the element chrome.

use crate::layout::h_stack;
use crate::layout::LayoutExt as _;
use gpui::prelude::FluentBuilder;
use gpui::{Div, ElementId, InteractiveElement, ParentElement, Pixels, Styled, div, px};

use crate::primitives::{IconName, tinted_icon};
use crate::theme::to_hsla;
use crate::primitives::with_tooltip;

/// One column of a shared TermX table.
#[derive(Clone)]
pub struct TableColumn {
    /// Display label, already translated.
    pub label: String,
    /// Fixed width in px; `None` makes the column flex.
    pub width: Option<f32>,
    /// Minimum width for flex columns.
    pub min_width: Option<f32>,
    /// Right-align cell contents.
    pub right_align: bool,
    /// Column drives sorting when clicked.
    pub sortable: bool,
    /// `Some(ascending)` while this column is the active sort.
    pub sorted: Option<bool>,
    /// Optional header tooltip.
    pub tooltip: Option<String>,
}

impl TableColumn {
    /// Fixed-width column.
    #[must_use]
    pub fn fixed(label: impl Into<String>, width: f32) -> Self {
        Self {
            label: label.into(),
            width: Some(width),
            min_width: None,
            right_align: false,
            sortable: false,
            sorted: None,
            tooltip: None,
        }
    }

    /// Flexible column that takes the remaining width.
    #[must_use]
    pub fn flex(label: impl Into<String>, min_width: f32) -> Self {
        Self { width: None, min_width: Some(min_width), ..Self::fixed(label, 0.0) }
    }

    /// Right-align contents (numbers).
    #[must_use]
    pub fn right_aligned(mut self) -> Self {
        self.right_align = true;
        self
    }

    /// Mark the column sortable.
    #[must_use]
    pub fn sortable(mut self) -> Self {
        self.sortable = true;
        self
    }

    /// Mark the column as the active sort; `ascending` picks the chevron.
    #[must_use]
    pub fn sorted(mut self, ascending: bool) -> Self {
        self.sortable = true;
        self.sorted = Some(ascending);
        self
    }

    /// Add a header tooltip.
    #[must_use]
    pub fn tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = Some(text.into());
        self
    }
}

/// Header cell chrome: label, sort chevron and optional tooltip. Sortable cells
/// get the pointer cursor; callers chain `.on_click(...)` to run the sort.
/// `always_show_sort_slot` reserves the chevron slot on every cell so labels
/// stay aligned even when nothing is sorted.
pub fn table_header_cell(
    id: (&'static str, usize),
    column: &TableColumn,
    cx: &gpui::App,
    text_size: Pixels,
    always_show_sort_slot: bool,
    gap: f32,
) -> gpui::Stateful<Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    let sorted = column.sorted.is_some();
    let head_ink = to_hsla(ui.filer_head_ink);
    let label_el = div()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_color(if sorted { to_hsla(ui.ink) } else { head_ink })
        .text_size(text_size)
        .child(column.label.clone());
    let slot = |column: &TableColumn| {
        h_stack()
            .flex_shrink_0()
            .w(px(14.0))
            .h_full()
            .justify_center()
            .when_some(column.sorted, |el, ascending| {
                el.child(tinted_icon(
                    if ascending {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    },
                    12.0,
                    head_ink.opacity(0.68),
                ))
            })
    };
    let cell = h_stack()
        .id(id)
        .relative()
        .h_full()
        .flex_shrink_0()
        .gap(px(gap))
        .when_some(column.width, |el, w| el.w(px(w)))
        // Flex columns (no fixed width) must grow to fill the remaining space,
        // exactly like `table_cell` does for body cells. Without this the
        // header label collapses to its content width and pushes every column to
        // its right out of line with the body rows.
        .when(column.width.is_none(), |el| {
            el.flex_1().min_w(px(column.min_width.unwrap_or(0.0)))
        })
        .when(column.right_align, |el| el.justify_end())
        .when(!column.right_align, |el| el.justify_between())
        .when(column.sortable, |el| {
            el.cursor_pointer().hover(|s| s.text_color(to_hsla(ui.ink)))
        });
    // `Div` is not `Clone`; each branch builds its own slot copy.
    let cell = if column.right_align {
        cell.child(slot(column)).child(label_el)
    } else {
        let cell = cell.child(label_el);
        if always_show_sort_slot || sorted {
            cell.child(slot(column))
        } else {
            cell
        }
    };
    match column.tooltip.clone() {
        Some(tip) => with_tooltip(cell, tip),
        None => cell,
    }
}

/// Body cell chrome: fixed or flex width, ellipsized single line. Callers add
/// the text color and content.
pub fn table_cell(column: &TableColumn, text_size: Pixels) -> Div {
    let cell = h_stack()
        .h_full()
        .flex_shrink_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_size(text_size)
        .when_some(column.width, |el, w| el.w(px(w)))
        .when(column.right_align, |el| el.justify_end().text_right());
    match column.min_width {
        Some(min_w) => cell.flex_1().min_w(px(min_w)),
        None => cell,
    }
}

/// Row container chrome shared by TermX tables.
pub fn table_row(id: impl Into<ElementId>, height: f32, gap: f32) -> gpui::Stateful<Div> {
    h_stack()
        .id(id)
        .h(px(height))
        // Rows sit under height-bounded scrollers; without `flex_shrink_0`
        // they shrink to fit and the wheel has nothing to scroll.
        .flex_shrink_0()
        .gap(px(gap))
}

/// Column-width grab bar drawn over a header cell's right edge. Callers chain
/// hover and mouse-drag handlers.
pub fn table_resizer(
    id: (&'static str, usize),
    left: f32,
    active: bool,
    cx: &gpui::App,
) -> gpui::Stateful<Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    div()
        .id(id)
        .absolute()
        .top_0()
        .bottom_0()
        .left(px(left + 1.5))
        .w(px(9.0))
        .cursor_ew_resize()
        .row_center()
        .justify_center()
        .child(
            div()
                .w(px(1.0))
                .h(px(if active { 25.0 } else { 15.0 }))
                .bg(to_hsla(if active { ui.muted } else { ui.line })),
        )
}

/// Header container chrome shared by TermX tables (quiet bottom rule).
pub fn table_header(id: impl Into<ElementId>, cx: &gpui::App) -> gpui::Stateful<Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    h_stack()
        .id(id)
        .w_full()
        .flex_shrink_0()
        .border_b_1()
        .border_color(to_hsla(ui.line_soft))
}
