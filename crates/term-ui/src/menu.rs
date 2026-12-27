//! Compact menu building blocks; routing, placement and state remain with callers.
use crate::{IconName, create_icon, to_hsla};
use gpui::prelude::FluentBuilder;
use gpui::prelude::Refineable;
use gpui::{
    AnyElement, App, BoxShadow, ClickEvent, ElementId, Hsla, InteractiveElement,
    MouseButton, MouseDownEvent, ParentElement, ScrollEvent, ScrollHandle, SharedString,
    StatefulInteractiveElement, StyleRefinement, Styled, Window, div, point, px,
};
use std::rc::Rc;
use term_theme::UiTokens;

/// Height shared by top-menu and contextual-menu option rows.
pub const METRO_MENU_ROW_HEIGHT: f32 = 31.0;
/// Height consumed by a one-pixel divider with symmetric vertical margins.
pub const METRO_MENU_SEPARATOR_HEIGHT: f32 = 9.0;
/// Icon size used by compact context menu rows, matching other workbench menus.
pub const METRO_MENU_ICON_SIZE: f32 = 14.0;
/// Vertical space inside the common bordered menu surface.
pub const METRO_MENU_PANEL_PADDING: f32 = 4.0;
/// Height of the common one-pixel frame on each side.
pub const METRO_MENU_PANEL_BORDER: f32 = 1.0;

/// Natural visible panel height, including its frame and symmetric padding.
/// Popup placement and the rendered panel must use the same geometry.
#[must_use]
pub fn create_menu_panel_height(rows: usize, separators: usize) -> f32 {
    rows as f32 * METRO_MENU_ROW_HEIGHT
        + separators as f32 * METRO_MENU_SEPARATOR_HEIGHT
        + 2.0 * (METRO_MENU_PANEL_PADDING + METRO_MENU_PANEL_BORDER)
}

/// Match GPUI's per-length device-pixel rounding when sizing a fixed popup.
/// Rounding the sum instead accumulates an error for each row and separator.
#[must_use]
pub fn create_menu_panel_height_at_scale(rows: usize, separators: usize, scale: f32) -> f32 {
    let scale = if scale.is_finite() && scale > 0.0 {
        scale
    } else {
        1.0
    };
    let device = |length: f32| (length * scale - 0.5).ceil();
    let border = device(METRO_MENU_PANEL_BORDER).max(1.0);
    let separator = device(1.0) + 2.0 * device((METRO_MENU_SEPARATOR_HEIGHT - 1.0) / 2.0);
    (rows as f32 * device(METRO_MENU_ROW_HEIGHT)
        + separators as f32 * separator
        + 2.0 * (device(METRO_MENU_PANEL_PADDING) + border))
        / scale
}

/// Space required on every side of the compact popup shadow, in logical pixels.
/// Allocate this space inside a transparent surface so the fade is not clipped.
pub const METRO_POPUP_SHADOW_INSET: f32 = 20.0;

/// Theme-aware shadow for compact detached menus.
#[must_use]
pub fn create_popup_shadow(ui: &UiTokens) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: to_hsla(ui.menu_shadow),
        offset: point(px(0.0), px(2.0)),
        blur_radius: px(6.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// Floating menu drop shadow matching `--menu-shadow`.
#[must_use]
pub fn create_floating_menu_shadows(ui: &UiTokens) -> Vec<BoxShadow> {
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

/// A compact, symmetric menu fade. The centered layer makes the left and top
/// edges legible even on a background close to the menu's own color.
#[must_use]
pub fn create_compact_menu_shadow(ui: &UiTokens) -> Vec<BoxShadow> {
    let mut shadows = crate::create_compact_popup_shadow(ui);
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
#[derive(gpui::IntoElement)]
pub struct MenuPanel {
    id: ElementId,
    bg: Hsla,
    line: Hsla,
    positioned: Option<(f32, f32, f32)>,
    native_font: Option<SharedString>,
    shadows: Vec<BoxShadow>,
    occlude: bool,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    on_mouse_down: Vec<(MouseButton, Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>)>,
    on_scroll: Option<Rc<dyn Fn(&ScrollEvent, &mut Window, &mut App)>>,
}

impl MenuPanel {
    pub fn new(id: impl Into<ElementId>, ui: &UiTokens) -> Self {
        Self {
            id: id.into(),
            bg: to_hsla(ui.menu_bg),
            line: to_hsla(ui.menu_line),
            positioned: None,
            native_font: None,
            shadows: Vec::new(),
            occlude: false,
            style: StyleRefinement::default(),
            children: Vec::new(),
            on_click: None,
            on_mouse_down: Vec::new(),
            on_scroll: None,
        }
    }

    /// Positioned in-window menu surface anchored at content-relative `x`/`y`.
    /// Callers add click-away guards and rows.
    pub fn positioned(id: impl Into<ElementId>, ui: &UiTokens, x: f32, y: f32, width: f32) -> Self {
        let mut panel = Self::new(id, ui);
        panel.positioned = Some((x, y, width));
        panel.shadows = create_floating_menu_shadows(ui);
        panel
    }

    /// Full-surface menu panel inside a detached native popup window.
    pub fn native(id: impl Into<ElementId>, ui: &UiTokens, font_family: SharedString) -> Self {
        let mut panel = Self::new(id, ui);
        panel.native_font = Some(font_family);
        panel
    }

    pub fn occlude(mut self) -> Self {
        self.occlude = true;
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

    pub fn on_scroll(
        mut self,
        handler: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_scroll = Some(Rc::new(handler));
        self
    }
}

impl Styled for MenuPanel {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for MenuPanel {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for MenuPanel {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .id(self.id)
            .bg(self.bg)
            .border_1()
            .border_color(self.line)
            .py(px(METRO_MENU_PANEL_PADDING))
            .flex()
            .flex_col();
        if let Some((x, y, width)) = self.positioned {
            el = el
                .occlude()
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .shadow(self.shadows.clone());
        }
        if let Some(font) = &self.native_font {
            el = el.size_full().font_family(font.clone());
        }
        el.style().refine(&self.style);
        if self.occlude {
            el = el.occlude();
        }
        for child in self.children {
            el = el.child(child);
        }
        if let Some(handler) = &self.on_click {
            let handler = Rc::clone(handler);
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        for (button, handler) in &self.on_mouse_down {
            let handler = Rc::clone(handler);
            el = el.on_mouse_down(*button, move |ev, window, cx| handler(ev, window, cx));
        }
        if let Some(handler) = &self.on_scroll {
            let handler = Rc::clone(handler);
            el = el.on_scroll(move |ev, window, cx| handler(ev, window, cx));
        }
        el
    }
}

/// Empty, square menu row shell. Callers provide content, state and actions.
#[derive(gpui::IntoElement)]
pub struct MenuRow {
    id: ElementId,
    background: Hsla,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    hover_style: Option<StyleRefinement>,
    on_hover: Option<Rc<dyn Fn(&bool, &mut Window, &mut App)>>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    on_mouse_down: Vec<(MouseButton, Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>)>,
}

impl MenuRow {
    pub fn new(id: impl Into<ElementId>, background: Hsla) -> Self {
        Self {
            id: id.into(),
            background,
            style: StyleRefinement::default(),
            children: Vec::new(),
            hover_style: None,
            on_hover: None,
            on_click: None,
            on_mouse_down: Vec::new(),
        }
    }

    pub fn hover(mut self, style: impl FnOnce(StyleRefinement) -> StyleRefinement) -> Self {
        self.hover_style = Some(style(StyleRefinement::default()));
        self
    }

    pub fn on_hover(
        mut self,
        handler: impl Fn(&bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_hover = Some(Rc::new(handler));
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

impl Styled for MenuRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for MenuRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for MenuRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .id(self.id)
            .h(px(METRO_MENU_ROW_HEIGHT))
            .flex_shrink_0()
            .relative()
            .pl(px(10.0))
            .pr(px(8.0))
            // Counter the font's optical baseline bias without shifting the row hitbox.
            .pt(px(2.0))
            .bg(self.background)
            .flex()
            .items_center();
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        if let Some(handler) = &self.on_hover {
            let handler = Rc::clone(handler);
            el = el.on_hover(move |hovered, window, cx| handler(hovered, window, cx));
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

/// Scrollable menu contents. Place this inside the menu panel's border and
/// vertical padding so the panel edges remain fixed while options scroll.
#[derive(gpui::IntoElement)]
pub struct MenuScrollContent {
    id: ElementId,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    scroll_handle: Option<ScrollHandle>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    on_scroll: Option<Rc<dyn Fn(&ScrollEvent, &mut Window, &mut App)>>,
}

impl MenuScrollContent {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            children: Vec::new(),
            scroll_handle: None,
            on_click: None,
            on_scroll: None,
        }
    }

    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll_handle = Some(handle.clone());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }

    pub fn on_scroll(
        mut self,
        handler: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_scroll = Some(Rc::new(handler));
        self
    }
}

impl Styled for MenuScrollContent {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for MenuScrollContent {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for MenuScrollContent {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .id(self.id)
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col();
        el.style().refine(&self.style);
        if let Some(handle) = &self.scroll_handle {
            el = el.track_scroll(handle);
        }
        for child in self.children {
            el = el.child(child);
        }
        if let Some(handler) = &self.on_click {
            let handler = Rc::clone(handler);
            el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
        }
        if let Some(handler) = &self.on_scroll {
            let handler = Rc::clone(handler);
            el = el.on_scroll(move |ev, window, cx| handler(ev, window, cx));
        }
        el
    }
}

/// A menu option with a reserved icon column and right-aligned shortcut.
/// The caller owns activation, dismissal, and keyboard behavior.
#[derive(gpui::IntoElement)]
pub struct IconMenuRow {
    id: ElementId,
    icon: Option<IconName>,
    label: SharedString,
    shortcut: SharedString,
    enabled: bool,
    ink: Hsla,
    secondary: Hsla,
    hover_bg: Hsla,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
}

impl IconMenuRow {
    pub fn new(
        id: impl Into<ElementId>,
        icon: Option<IconName>,
        label: impl Into<SharedString>,
        shortcut: impl Into<SharedString>,
        enabled: bool,
        ui: &UiTokens,
    ) -> Self {
        Self {
            id: id.into(),
            icon,
            label: label.into(),
            shortcut: shortcut.into(),
            enabled,
            ink: to_hsla(if enabled { ui.ink } else { ui.stepper_disabled }),
            secondary: to_hsla(if enabled {
                ui.muted
            } else {
                ui.stepper_disabled
            }),
            hover_bg: to_hsla(ui.menu_hover),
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

impl Styled for IconMenuRow {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for IconMenuRow {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for IconMenuRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let hover_bg = self.hover_bg;
        let enabled = self.enabled;
        let mut el = div()
            .id(self.id)
            .h(px(METRO_MENU_ROW_HEIGHT))
            .flex_shrink_0()
            .relative()
            .pl(px(10.0))
            .pr(px(8.0))
            .pt(px(2.0))
            .bg(gpui::transparent_black())
            .flex()
            .items_center()
            .gap(px(6.0))
            .when(enabled, |el| {
                el.cursor_pointer()
                    .hover(move |style| style.bg(hover_bg))
            })
            .child(
                div()
                    .w(px(16.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .when_some(self.icon, |slot, icon| {
                        slot.child(create_icon(icon, METRO_MENU_ICON_SIZE, self.secondary))
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(crate::ui_text_size(12.0))
                    .text_color(self.ink)
                    .child(self.label.clone()),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .whitespace_nowrap()
                    .text_size(crate::ui_text_size(11.0))
                    .text_color(self.secondary)
                    .child(self.shortcut.clone()),
            );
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

/// Compact, square, theme-aware drag preview for tree and list items.
#[derive(gpui::IntoElement)]
pub struct DragPreview {
    label: SharedString,
    icon: IconName,
    ink: Hsla,
    line: Hsla,
    bg: Hsla,
    muted: Hsla,
    shadow_color: Hsla,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl DragPreview {
    pub fn new(label: impl Into<SharedString>, icon: IconName, ui: &UiTokens) -> Self {
        Self {
            label: label.into(),
            icon,
            ink: to_hsla(ui.ink),
            line: to_hsla(ui.menu_line),
            bg: to_hsla(ui.menu_bg),
            muted: to_hsla(ui.muted),
            shadow_color: to_hsla(ui.menu_shadow),
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for DragPreview {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for DragPreview {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for DragPreview {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .h(px(22.0))
            .px(px(8.0))
            .border_1()
            .border_color(self.line)
            .bg(self.bg)
            .text_color(self.ink)
            .text_size(crate::ui_text_size(12.0))
            .shadow(vec![BoxShadow {
                color: self.shadow_color,
                offset: point(px(0.0), px(3.0)),
                blur_radius: px(8.0),
                spread_radius: px(0.0),
                inset: false,
            }])
            .flex()
            .items_center()
            .gap(px(6.0))
            .whitespace_nowrap()
            .child(create_icon(self.icon, 14.0, self.muted))
            .child(self.label.clone());
        el.style().refine(&self.style);
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

/// Horizontal divider with the same rhythm as the top-menu geometry.
#[derive(gpui::IntoElement)]
pub struct MenuSeparator {
    line: Hsla,
    style: StyleRefinement,
}

impl MenuSeparator {
    pub fn new(ui: &UiTokens) -> Self {
        Self {
            line: to_hsla(ui.menu_line),
            style: StyleRefinement::default(),
        }
    }
}

impl Styled for MenuSeparator {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl gpui::RenderOnce for MenuSeparator {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div()
            .w_full()
            .h(px(1.0))
            .flex_shrink_0()
            .my(px((METRO_MENU_SEPARATOR_HEIGHT - 1.0) / 2.0))
            .bg(self.line);
        el.style().refine(&self.style);
        el
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use term_theme::{MetroTheme, MetroThemeMode};

    #[test]
    fn popup_shadow_fits_its_transparent_inset_for_all_themes() {
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            let shadows = create_popup_shadow(&ui);
            let shadow = &shadows[0];
            assert!(shadow.blur_radius * 3.0 + shadow.offset.y <= px(METRO_POPUP_SHADOW_INSET));
            assert!(shadow.color.a > 0.0);
            assert!(!shadow.inset);
        }
    }

    #[test]
    fn compact_menu_shadow_has_a_centered_layer_and_fits_every_edge() {
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            let shadows = create_compact_menu_shadow(&ui);
            assert_eq!(shadows.len(), 2);
            assert_eq!(shadows[1].offset, point(px(0.0), px(0.0)));
            for shadow in shadows {
                assert!(shadow.color.a > 0.0);
                assert!(
                    shadow.blur_radius * 3.0 + shadow.offset.y
                        <= px(crate::METRO_COMPACT_SHADOW_INSET)
                );
                assert!(shadow.blur_radius * 3.0 <= px(crate::METRO_COMPACT_SHADOW_INSET));
            }
        }
    }

    #[test]
    fn scrollable_menu_content_constructs() {
        let content = MenuScrollContent::new("scroll-test");
        assert_eq!(content.id, ElementId::from("scroll-test"));
        assert!(content.style.padding.top.is_none());
        assert!(content.style.padding.bottom.is_none());
    }

    #[test]
    fn menu_height_includes_both_equal_insets_and_dividers() {
        assert_eq!(create_menu_panel_height(0, 0), 10.0);
        assert_eq!(
            create_menu_panel_height_at_scale(13, 6, 1.0),
            create_menu_panel_height(13, 6)
        );
        // 31px rows and 1+4+4px separators are rounded independently.
        assert_eq!(
            create_menu_panel_height_at_scale(13, 6, 1.1),
            (13.0 * 34.0 + 6.0 * 9.0 + 2.0 * 5.0) / 1.1
        );
        assert_eq!(create_menu_panel_height(3, 1), 3.0 * 31.0 + 9.0 + 10.0);
        assert_eq!(
            create_menu_panel_height(12, 3),
            12.0 * 31.0 + 3.0 * 9.0 + 10.0
        );
    }

    #[test]
    fn row_and_separator_keep_compact_square_geometry_in_every_theme() {
        assert_eq!(METRO_MENU_ROW_HEIGHT, 31.0);
        assert_eq!(METRO_MENU_SEPARATOR_HEIGHT, 9.0);
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            let row = MenuRow::new("test-row", to_hsla(ui.menu_bg));
            assert!(row.style.corner_radii.top_left.is_none());
            let panel = MenuPanel::new("test-panel", &ui);
            assert_eq!(panel.bg, to_hsla(ui.menu_bg));
            let divider = MenuSeparator::new(&ui);
            assert_eq!(divider.line, to_hsla(ui.menu_line));
        }
    }
}

#[cfg(test)]
mod panel_chrome_tests {
    use super::*;
    use term_theme::{MetroTheme, MetroThemeMode};

    #[test]
    fn floating_menu_shadows_and_positioned_panel_keep_shared_geometry() {
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            assert_eq!(create_floating_menu_shadows(&ui).len(), 2);

            let panel = MenuPanel::positioned("positioned-test", &ui, 12.0, 34.0, 196.0);
            assert_eq!(panel.positioned, Some((12.0, 34.0, 196.0)));
            assert_eq!(panel.shadows.len(), 2);
        }
    }

    #[test]
    fn native_menu_panel_fills_the_popup_window() {
        let ui = MetroTheme::for_mode(MetroThemeMode::Dark).ui;
        let panel = MenuPanel::native("native-test", &ui, SharedString::from("Test Sans"));
        assert_eq!(panel.native_font.as_deref(), Some("Test Sans"));
    }
}
