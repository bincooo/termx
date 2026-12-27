//! Shared Metro tab chrome for dock-panel and terminal-pane tab strips.
//!
//! Drag routing, activation and close semantics stay with the callers; this
//! module owns the visual language: a full-height strip with an optional soft
//! rule, selection backgrounds, title ink and the selected-tab close box.
//!
//! `TabTitle` and `TabCloseButton` are field-stored components.
//! `create_tab_bar` / `create_tab_item` deliberately remain plain
//! constructors: their callers chain gpui's generic drag/drop handlers
//! (`drag_over`, `on_drag`, `on_drop`) directly on the stateful surface,
//! which a component cannot forward without type-erased appliers.

use gpui::{
    App, ClickEvent, Div, ElementId, Hsla, InteractiveElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, SharedString, StatefulInteractiveElement, StyleRefinement, Styled,
    Window, div, prelude::Refineable, px,
};
use std::rc::Rc;
use term_theme::UiTokens;

use crate::icon::{IconName, create_icon};
use crate::to_hsla;
use crate::tooltip::with_tooltip;

/// Tab strip container chrome: full width, fixed height, optional bottom rule.
pub fn create_tab_bar(
    id: impl Into<ElementId>,
    height: f32,
    background: Hsla,
    rule: Option<Hsla>,
) -> gpui::Stateful<Div> {
    let bar = div()
        .id(id)
        .h(px(height))
        .w_full()
        .bg(background)
        .flex()
        .items_center();
    match rule {
        Some(color) => bar.border_b_1().border_color(color),
        None => bar,
    }
}

/// One tab item's base chrome: full height, selection background, pointer.
pub fn create_tab_item(
    id: impl Into<ElementId>,
    selected: bool,
    active_bg: Hsla,
    inactive_bg: Hsla,
) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .h_full()
        .flex()
        .items_center()
        .cursor_pointer()
        .bg(if selected { active_bg } else { inactive_bg })
}

/// Tab title label with selection-aware ink, vertically centered in its full-height slot.
#[derive(gpui::IntoElement)]
pub struct TabTitle {
    text: SharedString,
    ink: Hsla,
    text_size: Pixels,
    style: StyleRefinement,
}

impl TabTitle {
    pub fn new(
        text: impl Into<SharedString>,
        selected: bool,
        selected_ink: Hsla,
        normal_ink: Hsla,
        text_size: Pixels,
    ) -> Self {
        Self {
            text: text.into(),
            ink: if selected { selected_ink } else { normal_ink },
            text_size,
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for TabTitle {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui::RenderOnce for TabTitle {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .h_full()
            .flex()
            .flex_col()
            .justify_center()
            .overflow_hidden()
            .whitespace_nowrap()
            .text_ellipsis()
            .text_size(self.text_size)
            .text_color(self.ink)
            .child(self.text);
        el.style().refine(&self.style);
        el
    }
}

/// Close box shown inside the selected tab. Attach `.on_mouse_down(...)`
/// guards and `.on_click(...)` as the strip needs; the tooltip is built in.
#[derive(gpui::IntoElement)]
pub struct TabCloseButton {
    id: ElementId,
    tip: SharedString,
    ui: UiTokens,
    box_size: f32,
    icon_size: f32,
    on_mouse_down: Vec<(MouseButton, Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>)>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl TabCloseButton {
    pub fn new(
        id: impl Into<ElementId>,
        tip: impl Into<SharedString>,
        ui: &UiTokens,
        box_size: f32,
        icon_size: f32,
    ) -> Self {
        Self {
            id: id.into(),
            tip: tip.into(),
            ui: *ui,
            box_size,
            icon_size,
            on_mouse_down: Vec::new(),
            on_click: None,
        }
    }

    pub fn on_mouse_down(
        mut self,
        button: MouseButton,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mouse_down.push((button, Rc::new(handler)));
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

impl gpui::RenderOnce for TabCloseButton {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let hover_bg = to_hsla(self.ui.hover);
        let active_bg = to_hsla(self.ui.active);
        let icon_ink = to_hsla(self.ui.muted);
        let mut el = div()
            .id(self.id)
            .w(px(self.box_size))
            .h(px(self.box_size))
            .flex()
            .items_center()
            .justify_center()
            .hover(move |s| s.bg(hover_bg))
            .active(move |s| s.bg(active_bg))
            .child(create_icon(IconName::Close, self.icon_size, icon_ink));
        for (button, handler) in &self.on_mouse_down {
            let handler = Rc::clone(handler);
            let button = *button;
            el = el.on_mouse_down(button, move |ev, window, cx| handler(ev, window, cx));
        }
        if let Some(handler) = &self.on_click {
            let handler = Rc::clone(handler);
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        with_tooltip(el, self.tip, &self.ui)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use term_theme::{MetroTheme, MetroThemeMode};

    #[test]
    fn tab_title_resolves_selection_ink() {
        let ui = MetroTheme::for_mode(MetroThemeMode::Dark).ui;
        let selected = TabTitle::new(
            "Session",
            true,
            to_hsla(ui.ink),
            to_hsla(ui.muted),
            px(12.0),
        );
        assert_eq!(selected.ink, to_hsla(ui.ink));
        assert_eq!(selected.text.as_ref(), "Session");
        let normal = TabTitle::new(
            "Session",
            false,
            to_hsla(ui.ink),
            to_hsla(ui.muted),
            px(12.0),
        );
        assert_eq!(normal.ink, to_hsla(ui.muted));
    }
}
