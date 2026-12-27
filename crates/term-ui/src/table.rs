//! Shared Metro table chrome: column specs plus header, row and cell builders.
//!
//! The Files and Monitor panels both draw sortable tables over the same Metro
//! language (ellipsized fixed cells, one flexible column, a quiet header with a
//! reserved sort slot). Business state, sorting policy and interaction wiring
//! stay with the callers; this module only owns the element chrome.

use gpui::prelude::FluentBuilder;
use gpui::prelude::Refineable;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, StatefulInteractiveElement, StyleRefinement, Styled,
    Window, div, px,
};
use std::rc::Rc;
use term_theme::UiTokens;

use crate::icon::{IconName, create_icon};
use crate::to_hsla;
use crate::tooltip::with_tooltip;

/// One column of a shared Metro table.
#[derive(Clone)]
pub struct MetroTableColumn {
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

impl MetroTableColumn {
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
        Self {
            label: label.into(),
            width: None,
            min_width: Some(min_width),
            right_align: false,
            sortable: false,
            sorted: None,
            tooltip: None,
        }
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
#[derive(gpui::IntoElement)]
pub struct TableHeaderCell {
    id: ElementId,
    column: MetroTableColumn,
    tokens: UiTokens,
    ink: Hsla,
    head_ink: Hsla,
    text_size: Pixels,
    always_show_sort_slot: bool,
    gap: f32,
    cursor_ink: Hsla,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl TableHeaderCell {
    pub fn new(
        id: (&'static str, usize),
        column: &MetroTableColumn,
        ui: &UiTokens,
        text_size: Pixels,
        always_show_sort_slot: bool,
        gap: f32,
    ) -> Self {
        Self {
            id: id.into(),
            column: column.clone(),
            tokens: *ui,
            ink: to_hsla(ui.ink),
            head_ink: to_hsla(ui.filer_head_ink),
            text_size,
            always_show_sort_slot,
            gap,
            cursor_ink: to_hsla(ui.ink),
            style: StyleRefinement::default(),
            children: Vec::new(),
            on_click: None,
        }
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl Styled for TableHeaderCell {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for TableHeaderCell {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for TableHeaderCell {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let column = &self.column;
        let sorted = column.sorted.is_some();
        let head_ink = self.head_ink;
        let label_el = div()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_color(if sorted { self.ink } else { head_ink })
            .text_size(self.text_size)
            .child(column.label.clone());
        let slot = |column: &MetroTableColumn| {
            div()
                .flex_shrink_0()
                .w(px(14.0))
                .h_full()
                .flex()
                .items_center()
                .justify_center()
                .when_some(column.sorted, |el, ascending| {
                    el.child(create_icon(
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
        let cursor_ink = self.cursor_ink;
        let cell = div()
            .id(self.id)
            .relative()
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(self.gap))
            .when_some(column.width, |el, w| el.w(px(w)))
            // Flex columns (no fixed width) must grow to fill the remaining space,
            // exactly like `TableCell` does for body cells. Without this the
            // header label collapses to its content width and pushes every column to
            // its right out of line with the body rows.
            .when(column.width.is_none(), |el| {
                el.flex_1().min_w(px(column.min_width.unwrap_or(0.0)))
            })
            .when(column.right_align, |el| el.justify_end())
            .when(!column.right_align, |el| el.justify_between())
            .when(column.sortable, |el| {
                el.cursor_pointer().hover(move |s| s.text_color(cursor_ink))
            });
        // `Div` is not `Clone`; each branch builds its own slot copy.
        let mut cell = if column.right_align {
            cell.child(slot(column)).child(label_el)
        } else {
            let cell = cell.child(label_el);
            if self.always_show_sort_slot || sorted {
                cell.child(slot(column))
            } else {
                cell
            }
        };
        cell.style().refine(&self.style);
        for child in self.children {
            cell = cell.child(child);
        }
        if let Some(handler) = &self.on_click {
            let handler = Rc::clone(handler);
            cell = cell.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        match column.tooltip.clone() {
            Some(tip) => with_tooltip(cell, tip, &self.tokens).into_any_element(),
            None => cell.into_any_element(),
        }
    }
}

/// Body cell chrome: fixed or flex width, ellipsized single line. Callers add
/// the text color and content.
#[derive(gpui::IntoElement)]
pub struct TableCell {
    column: MetroTableColumn,
    text_size: Pixels,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl TableCell {
    pub fn new(column: &MetroTableColumn, text_size: Pixels) -> Self {
        Self {
            column: column.clone(),
            text_size,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for TableCell {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for TableCell {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for TableCell {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let column = &self.column;
        let mut cell = div()
            .h_full()
            .flex_shrink_0()
            .overflow_hidden()
            .flex()
            .items_center()
            .whitespace_nowrap()
            .text_size(self.text_size)
            .when_some(column.width, |el, w| el.w(px(w)))
            .when(column.right_align, |el| el.justify_end().text_right());
        cell = match column.min_width {
            Some(min_w) => cell.flex_1().min_w(px(min_w)),
            None => cell,
        };
        cell.style().refine(&self.style);
        for child in self.children {
            cell = cell.child(child);
        }
        cell
    }
}

/// Row container chrome shared by Metro tables.
#[derive(gpui::IntoElement)]
pub struct TableRow {
    id: ElementId,
    height: f32,
    gap: f32,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    hover_style: Option<StyleRefinement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    on_mouse_down: Vec<(MouseButton, Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>)>,
}

impl TableRow {
    pub fn new(id: impl Into<ElementId>, height: f32, gap: f32) -> Self {
        Self {
            id: id.into(),
            height,
            gap,
            style: StyleRefinement::default(),
            children: Vec::new(),
            hover_style: None,
            on_click: None,
            on_mouse_down: Vec::new(),
        }
    }

    pub fn hover(mut self, style: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.hover_style = Some(style(StyleRefinement::default()));
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn on_mouse_down(
        mut self,
        button: MouseButton,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mouse_down.push((button, Rc::new(handler)));
        self
    }
}

impl Styled for TableRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for TableRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for TableRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .id(self.id)
            .h(px(self.height))
            // Rows sit under height-bounded scrollers; without `flex_shrink_0`
            // they shrink to fit and the wheel has nothing to scroll.
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(self.gap));
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        if let Some(hover) = &self.hover_style {
            let hover = hover.clone();
            el = el.hover(move |_| hover.clone());
        }
        if let Some(handler) = &self.on_click {
            let handler = Rc::clone(handler);
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        for (button, handler) in &self.on_mouse_down {
            let handler = Rc::clone(handler);
            el = el.on_mouse_down(*button, move |ev, window, cx| handler(ev, window, cx));
        }
        el
    }
}

/// Column-width grab bar drawn over a header cell's right edge. Callers chain
/// hover and mouse-drag handlers.
#[derive(gpui::IntoElement)]
pub struct TableResizer {
    id: ElementId,
    left: f32,
    active: bool,
    muted: Hsla,
    line: Hsla,
    style: StyleRefinement,
    on_hover: Option<Rc<dyn Fn(&bool, &mut Window, &mut App)>>,
    on_mouse_down: Vec<(MouseButton, Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>)>,
}

impl TableResizer {
    pub fn new(id: (&'static str, usize), left: f32, active: bool, ui: &UiTokens) -> Self {
        Self {
            id: id.into(),
            left,
            active,
            muted: to_hsla(ui.muted),
            line: to_hsla(ui.line),
            style: StyleRefinement::default(),
            on_hover: None,
            on_mouse_down: Vec::new(),
        }
    }

    pub fn on_hover(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hover = Some(Rc::new(handler));
        self
    }

    pub fn on_mouse_down(
        mut self,
        button: MouseButton,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mouse_down.push((button, Rc::new(handler)));
        self
    }
}

impl Styled for TableResizer {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui::RenderOnce for TableResizer {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .id(self.id)
            .absolute()
            .top_0()
            .bottom_0()
            .left(px(self.left + 1.5))
            .w(px(9.0))
            .cursor_ew_resize()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(1.0))
                    .h(px(if self.active { 25.0 } else { 15.0 }))
                    .bg(if self.active { self.muted } else { self.line }),
            );
        el.style().refine(&self.style);
        if let Some(handler) = &self.on_hover {
            let handler = Rc::clone(handler);
            el = el.on_hover(move |hovered, window, cx| handler(hovered, window, cx));
        }
        for (button, handler) in &self.on_mouse_down {
            let handler = Rc::clone(handler);
            el = el.on_mouse_down(*button, move |ev, window, cx| handler(ev, window, cx));
        }
        el
    }
}

/// Header container chrome shared by Metro tables (quiet bottom rule).
#[derive(gpui::IntoElement)]
pub struct TableHeader {
    id: ElementId,
    line: Hsla,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl TableHeader {
    pub fn new(id: impl Into<ElementId>, ui: &UiTokens) -> Self {
        Self {
            id: id.into(),
            line: to_hsla(ui.line_soft),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for TableHeader {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for TableHeader {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for TableHeader {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .id(self.id)
            .w_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(self.line);
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

