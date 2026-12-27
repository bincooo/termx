//! Shared dock-panel chrome shells. Business state, actions and translations
//! stay with callers.
use crate::{IconName, create_icon, to_hsla};
use gpui::prelude::Refineable;
use gpui::{
    AnyElement, App, ClickEvent, ElementId, Hsla, InteractiveElement, ParentElement,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, div, px,
};
use std::rc::Rc;
use term_theme::UiTokens;

/// Inner padding of a dock panel's filter bar.
pub const PANEL_FILTER_BAR_PADDING: f32 = 6.0;
/// Height of the filter input container shared by dock panels.
pub const PANEL_FILTER_INPUT_HEIGHT: f32 = 26.0;
/// Size of the trailing filter glyph.
pub const PANEL_FILTER_ICON_SIZE: f32 = 14.5;

/// Outer bar shell for a dock panel's filter row.
#[derive(gpui::IntoElement)]
pub struct PanelFilterBar {
    line: Hsla,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl PanelFilterBar {
    pub fn new(ui: &UiTokens) -> Self {
        Self {
            line: to_hsla(ui.line_soft),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for PanelFilterBar {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for PanelFilterBar {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for PanelFilterBar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .p(px(PANEL_FILTER_BAR_PADDING))
            .border_b_1()
            .border_color(self.line)
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(4.0));
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

/// Styled filter input container shared by dock panels. Callers attach click
/// handling, IME anchor, edit content and trailing controls.
#[derive(gpui::IntoElement)]
pub struct PanelFilterInput {
    id: ElementId,
    bg: Hsla,
    line: Hsla,
    focus: Hsla,
    hover_bg: Hsla,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl PanelFilterInput {
    pub fn new(id: impl Into<ElementId>, ui: &UiTokens, focused: bool) -> Self {
        let focus = to_hsla(ui.control_focus);
        Self {
            id: id.into(),
            bg: to_hsla(ui.filter_bg),
            line: if focused {
                focus
            } else {
                to_hsla(ui.filter_line)
            },
            focus,
            hover_bg: to_hsla(ui.control_hover),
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

impl Styled for PanelFilterInput {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for PanelFilterInput {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for PanelFilterInput {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let focus = self.focus;
        let hover_bg = self.hover_bg;
        let mut el = div()
            .id(self.id)
            .relative()
            .flex_1()
            .h(px(PANEL_FILTER_INPUT_HEIGHT))
            .px(px(8.0))
            .bg(self.bg)
            .border_1()
            .border_color(self.line)
            .hover(move |s| s.border_color(focus).bg(hover_bg))
            .flex()
            .items_center()
            .justify_between()
            .cursor_text();
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        if let Some(handler) = &self.on_click {
            let handler = Rc::clone(handler);
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        el
    }
}

/// Filter glyph shown at the trailing edge of a filter input; highlights when
/// the filter is active.
#[derive(gpui::IntoElement)]
pub struct PanelFilterIndicator {
    color: Hsla,
}

impl PanelFilterIndicator {
    pub fn new(ui: &UiTokens, active: bool, active_color: Hsla) -> Self {
        Self {
            color: if active {
                active_color
            } else {
                to_hsla(ui.muted)
            },
        }
    }
}

impl gpui::RenderOnce for PanelFilterIndicator {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        create_icon(IconName::Filter, PANEL_FILTER_ICON_SIZE, self.color)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use term_theme::{MetroTheme, MetroThemeMode};

    #[test]
    fn filter_bar_shells_construct_in_every_theme() {
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            let bar = PanelFilterBar::new(&ui);
            assert_eq!(bar.line, to_hsla(ui.line_soft));
            let input = PanelFilterInput::new("filter-test", &ui, false);
            assert_eq!(input.line, to_hsla(ui.filter_line));
            assert!(input.style.corner_radii.top_left.is_none());
            let focused = PanelFilterInput::new("filter-test", &ui, true);
            assert_eq!(focused.line, to_hsla(ui.control_focus));
        }
    }
}
