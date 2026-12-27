//! Generic single-choice select: a trigger face plus an anchored popup menu.
//! Callers own the open/selection state (like [`crate::Switch`]); the
//! component owns chrome, trigger-bounds measurement, viewport fitting and
//! the popup scroll viewport. The `select_*` free functions below are the
//! sub-element building blocks retained for popover-hosted assemblies that
//! position their own menus (the app popover layer and native popup windows).
use crate::{Button, IconName, MetroDesignColors, create_icon, create_scrollbar_geometry, to_hsla, ui_text_size};
use gpui::{
    Anchor, Animation, AnimationExt, AnyElement, App, Bounds, ClickEvent, ElementId, Hsla,
    InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, ScrollDelta,
    ScrollEvent, ScrollHandle, SharedString, StatefulInteractiveElement, StyleRefinement,
    Styled, Window, anchored, canvas, deferred, div, fill, point, prelude::FluentBuilder, px,
    size,
};
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;
use term_theme::UiTokens;

/// Gap between a select trigger and its popup.
pub const METRO_SELECT_GAP: f32 = 6.0;
/// Height of one compact select option.
pub const METRO_SELECT_ROW_HEIGHT: f32 = 26.0;
/// Vertical inset surrounding a detached select menu.
pub const METRO_SELECT_MENU_PADDING: f32 = 4.0;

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
    if below < menu_height + METRO_SELECT_GAP && y > below {
        (
            x,
            width.max(1.0),
            (y - menu_height - METRO_SELECT_GAP).max(4.0),
            false,
        )
    } else {
        (x, width.max(1.0), y + height + METRO_SELECT_GAP, true)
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
    let above = (y - METRO_SELECT_GAP - 4.0).max(0.0);
    let below = (viewport_height - y - height - METRO_SELECT_GAP - 4.0).max(0.0);
    let opens_below = below >= desired_height || (above < desired_height && below >= above);
    let actual = desired_height
        .min(if opens_below { below } else { above })
        .max(1.0);
    let top = if opens_below {
        y + height + METRO_SELECT_GAP
    } else {
        y - METRO_SELECT_GAP - actual
    };
    (x, width.max(1.0), top, actual, opens_below)
}

/// Compute the height of a select popup including its border and insets.
#[must_use]
pub fn select_menu_height(option_count: usize) -> f32 {
    option_count as f32 * METRO_SELECT_ROW_HEIGHT + 2.0 * METRO_SELECT_MENU_PADDING + 2.0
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
    (option_count as f32 * device(METRO_SELECT_ROW_HEIGHT)
        + 2.0 * (device(METRO_SELECT_MENU_PADDING) + device(1.0).max(1.0)))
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
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(value.into())
}

/// A select's trailing icon keeps its size while the adjacent value truncates.
pub fn select_indicator(name: IconName, size_px: f32, color: Hsla) -> gpui::Svg {
    create_icon(name, size_px, color).flex_shrink_0()
}

/// Resolved select palette, taken from the theme at construction time.
#[derive(Clone, Copy)]
struct SelectPalette {
    control_bg: Hsla,
    control_hover: Hsla,
    border_control: Hsla,
    border_focus: Hsla,
    ink: Hsla,
    muted: Hsla,
    menu_hover: Hsla,
    active: Hsla,
    overlay_bg: Hsla,
    overlay_border: Hsla,
    overlay_shadow: Hsla,
    overlay_contact: Hsla,
    scrollbar_thumb: Hsla,
}

impl SelectPalette {
    fn from_ui(ui: &UiTokens) -> Self {
        let colors = MetroDesignColors::from_ui(ui);
        let primary = colors.overlay_shadow;
        Self {
            control_bg: to_hsla(colors.surface_control),
            control_hover: to_hsla(colors.control_hover),
            border_control: to_hsla(colors.border_control),
            border_focus: to_hsla(colors.border_focus),
            ink: to_hsla(ui.ink),
            muted: to_hsla(ui.muted),
            menu_hover: to_hsla(ui.menu_hover),
            active: to_hsla(ui.active),
            overlay_bg: to_hsla(colors.surface_overlay),
            overlay_border: to_hsla(colors.border_overlay),
            overlay_shadow: to_hsla(primary),
            overlay_contact: to_hsla(primary.with_alpha((primary.a / 2).max(16))),
            scrollbar_thumb: to_hsla(ui.sb_thumb),
        }
    }
}

fn trigger_shell(
    id: ElementId,
    palette: &SelectPalette,
    open: bool,
    focused: bool,
    editable: bool,
    style: StyleRefinement,
) -> gpui::Stateful<gpui::Div> {
    let focus = palette.border_focus;
    let hover = palette.control_hover;
    let mut el = div().id(id);
    *el.style() = style;
    el = el
        .h(px(crate::METRO_COMPACT_FORM_HEIGHT))
        .flex_shrink_0()
        .min_w_0()
        .overflow_hidden()
        .px(px(crate::METRO_INPUT_INSET))
        .relative()
        .bg(if open {
            hover
        } else {
            palette.control_bg
        })
        .border_1()
        .border_color(if open || focused {
            palette.border_focus
        } else {
            palette.border_control
        })
        .hover(move |s| s.border_color(focus).bg(hover))
        .when(!editable, |el| el.cursor_pointer())
        .flex()
        .items_center()
        .justify_between()
        .gap(px(crate::METRO_SPACE_RELATED));
    el
}

/// Themed select trigger shell with explicit open feedback.
pub fn select_trigger_shell(
    id: impl Into<ElementId>,
    ui: &UiTokens,
    open: bool,
) -> gpui::Stateful<gpui::Div> {
    trigger_shell(
        id.into(),
        &SelectPalette::from_ui(ui),
        open,
        false,
        false,
        StyleRefinement::default(),
    )
}


/// Scroll viewport content owned by a [`SelectMenu`] / [`SelectPopup`].
struct SelectMenuScroll {
    list_id: ElementId,
    rows: Vec<AnyElement>,
    state: SelectScrollState,
    overflow: bool,
}

/// Bordered, shadowed select menu surface. Callers supply rows (directly as
/// children, or through the built-in scroll viewport via `.scroll_rows`); the
/// component owns the overlay chrome (bg, border, shadow, padding).
#[derive(gpui::IntoElement)]
pub struct SelectMenu {
    id: ElementId,
    palette: SelectPalette,
    positioned: Option<(f32, f32, f32, f32)>,
    stop_on_mouse_down: bool,
    scroll: Option<SelectMenuScroll>,
    on_scroll: Option<Rc<dyn Fn(&ScrollEvent, &mut Window, &mut App)>>,
    slide_animation: Option<(ElementId, f32, f32)>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl SelectMenu {
    /// Plain (unpositioned) menu surface; size comes from layout / `.size_full()`.
    pub fn new(id: impl Into<ElementId>, ui: &UiTokens) -> Self {
        Self::from_palette(id.into(), SelectPalette::from_ui(ui))
    }

    /// Absolutely positioned menu surface for popover-hosted assemblies.
    /// Clicks on the menu do not fall through to the host window.
    pub fn positioned(
        id: impl Into<ElementId>,
        ui: &UiTokens,
        left: f32,
        top: f32,
        width: f32,
        height: f32,
    ) -> Self {
        let mut menu = Self::new(id, ui);
        menu.positioned = Some((left, top, width, height));
        menu.stop_on_mouse_down = true;
        menu
    }

    fn from_palette(id: ElementId, palette: SelectPalette) -> Self {
        Self {
            id,
            palette,
            positioned: None,
            stop_on_mouse_down: false,
            scroll: None,
            on_scroll: None,
            slide_animation: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    /// Fill the menu with a scroll viewport of `rows` instead of direct children.
    pub fn scroll_rows(
        mut self,
        list_id: impl Into<ElementId>,
        rows: Vec<AnyElement>,
        state: &SelectScrollState,
        overflow: bool,
    ) -> Self {
        self.scroll = Some(SelectMenuScroll {
            list_id: list_id.into(),
            rows,
            state: state.clone(),
            overflow,
        });
        self
    }

    /// Scroll handler attached to the menu surface (e.g. stop propagation so
    /// the host popover layer does not also scroll).
    pub fn on_scroll(
        mut self,
        handler: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_scroll = Some(Rc::new(handler));
        self
    }

    /// The 135ms fade/slide entrance used by popover-hosted select menus.
    pub fn slide_animation(
        mut self,
        id: impl Into<ElementId>,
        slide_dir: f32,
        top: f32,
    ) -> Self {
        self.slide_animation = Some((id.into(), slide_dir, top));
        self
    }
}

impl Styled for SelectMenu {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for SelectMenu {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for SelectMenu {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let palette = self.palette;
        let mut el = div().id(self.id);
        *el.style() = self.style;
        el = el
            .occlude()
            .bg(palette.overlay_bg)
            .border_1()
            .border_color(palette.overlay_border)
            .shadow(vec![
                gpui::BoxShadow {
                    color: palette.overlay_shadow,
                    offset: point(px(0.0), px(6.0)),
                    blur_radius: px(18.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
                gpui::BoxShadow {
                    color: palette.overlay_contact,
                    offset: point(px(0.0), px(2.0)),
                    blur_radius: px(6.0),
                    spread_radius: px(0.0),
                    inset: false,
                },
            ])
            .py(px(METRO_SELECT_MENU_PADDING))
            .flex()
            .flex_col();
        if let Some((left, top, width, height)) = self.positioned {
            el = el
                .absolute()
                .top(px(top))
                .left(px(left))
                .w(px(width))
                .h(px(height));
        }
        if self.stop_on_mouse_down {
            el = el.on_mouse_down(MouseButton::Left, crate::event::mouse::stop_mouse_down);
        }
        if let Some(handler) = &self.on_scroll {
            let handler = Rc::clone(handler);
            el = el.on_scroll(move |ev, window, cx| handler(ev, window, cx));
        }
        if let Some(scroll) = self.scroll {
            el = el.child(scroll_area(
                scroll.list_id,
                scroll.rows,
                &scroll.state,
                palette.scrollbar_thumb,
                scroll.overflow,
            ));
        } else {
            for child in self.children {
                el = el.child(child);
            }
        }
        if let Some((anim_id, slide_dir, top)) = self.slide_animation {
            el.with_animation(
                anim_id,
                Animation::new(Duration::from_millis(135))
                    .with_easing(|t| 1.0 - (1.0 - t).powi(4)),
                move |el, delta| {
                    el.opacity(0.18 + 0.82 * delta)
                        .top(px(top + slide_dir * (1.0 - delta)))
                },
            )
            .into_any_element()
        } else {
            el.into_any_element()
        }
    }
}

/// Deferred, window-anchored placement of a [`SelectMenu`]: the menu's
/// top-left corner sits at window coordinates (`x`, `top`) regardless of
/// where the trigger sits in the tree. [`Select`] computes the fit rect and
/// builds its popup through this component.
#[derive(gpui::IntoElement)]
pub struct SelectPopup {
    menu: SelectMenu,
    x: f32,
    top: f32,
}

impl SelectPopup {
    /// Anchored popup at window coordinates with an explicit menu size.
    pub fn at(
        id: impl Into<ElementId>,
        ui: &UiTokens,
        x: f32,
        top: f32,
        width: f32,
        height: f32,
    ) -> Self {
        Self::at_palette(
            id.into(),
            SelectPalette::from_ui(ui),
            x,
            top,
            width,
            height,
        )
    }

    fn at_palette(
        id: ElementId,
        palette: SelectPalette,
        x: f32,
        top: f32,
        width: f32,
        height: f32,
    ) -> Self {
        let mut menu = SelectMenu::from_palette(id, palette);
        menu.stop_on_mouse_down = true;
        let menu = menu.w(px(width)).h(px(height));
        Self { menu, x, top }
    }

    /// Fill the popup menu with a scroll viewport of `rows`.
    pub fn scroll_rows(
        mut self,
        list_id: impl Into<ElementId>,
        rows: Vec<AnyElement>,
        state: &SelectScrollState,
        overflow: bool,
    ) -> Self {
        self.menu = self.menu.scroll_rows(list_id, rows, state, overflow);
        self
    }
}

impl ParentElement for SelectPopup {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.menu.extend(elements);
    }
}

impl gpui::RenderOnce for SelectPopup {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        deferred(
            anchored()
                .anchor(Anchor::TopLeft)
                .position(point(px(self.x), px(self.top)))
                .child(self.menu),
        )
    }
}

fn option_row(id: ElementId, palette: &SelectPalette, selected: bool) -> gpui::Stateful<gpui::Div> {
    let hover = palette.menu_hover;
    div()
        .id(id)
        .h(px(METRO_SELECT_ROW_HEIGHT))
        .min_w_0()
        .flex_shrink_0()
        .overflow_hidden()
        .px(px(10.0))
        .bg(if selected {
            palette.active
        } else {
            gpui::transparent_black()
        })
        .hover(move |s| s.bg(hover))
        .text_color(palette.ink)
        .text_size(ui_text_size(12.0))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_between()
        .gap(px(crate::METRO_SPACE_RELATED))
}

/// Compact select row with selected and hover feedback; caller attaches action.
pub fn select_option(
    id: impl Into<ElementId>,
    ui: &UiTokens,
    selected: bool,
) -> gpui::Stateful<gpui::Div> {
    option_row(id.into(), &SelectPalette::from_ui(ui), selected)
}

/// Persistent scroll and thumb-drag state, shared across render frames.
#[derive(Clone, Default)]
pub struct SelectScrollState {
    handle: ScrollHandle,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    drag: Rc<Cell<Option<(f32, f32, f32)>>>,
}

impl SelectScrollState {
    #[must_use]
    pub fn new(handle: ScrollHandle) -> Self {
        Self {
            handle,
            bounds: Rc::default(),
            drag: Rc::default(),
        }
    }
    #[must_use]
    pub fn handle(&self) -> ScrollHandle {
        self.handle.clone()
    }
    /// Most recently painted scrollbar track, in window coordinates.
    #[must_use]
    pub fn track_bounds(&self) -> Option<Bounds<Pixels>> {
        self.bounds.get()
    }
}

fn scroll_area(
    id: ElementId,
    rows: Vec<AnyElement>,
    state: &SelectScrollState,
    thumb_color: Hsla,
    overflow: bool,
) -> gpui::Stateful<gpui::Div> {
    let state_move = state.clone();
    let state_up = state.clone();
    let state_up_out = state.clone();
    let viewport = div()
        .id(id)
        .size_full()
        .min_w_0()
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .track_scroll(&state.handle)
        .flex()
        .flex_col()
        .children(rows);
    let mut root = div()
        .id("select-scroll-area")
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .on_mouse_move(move |event, window, cx| {
            if let Some((start, initial, travel)) = state_move.drag.get() {
                if event.pressed_button != Some(MouseButton::Left) {
                    state_move.drag.set(None);
                    return;
                }
                let max = f32::from(state_move.handle.max_offset().y).max(0.0);
                let y = (initial - (f32::from(event.position.y) - start) / travel.max(1.0) * max)
                    .clamp(-max, 0.0);
                state_move
                    .handle
                    .set_offset(point(state_move.handle.offset().x, px(y)));
                window.refresh();
                cx.stop_propagation();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, window, _| {
            if state_up.drag.take().is_some() {
                window.refresh();
            }
        })
        .on_mouse_up_out(MouseButton::Left, move |_, window, _| {
            if state_up_out.drag.take().is_some() {
                window.refresh();
            }
        })
        .child(
            div()
                .size_full()
                .when(overflow, |el| el.pr(px(10.0)))
                .child(viewport),
        );
    if overflow {
        let paint = state.clone();
        let click = state.clone();
        let wheel = state.clone();
        let color = thumb_color;
        root = root.child(
            div()
                .id("select-scrollbar")
                .absolute()
                .right_0()
                .top_0()
                .bottom_0()
                .w(px(10.0))
                .on_scroll(move |ev, window, cx| {
                    let delta = match ev.delta {
                        ScrollDelta::Pixels(p) => f32::from(p.y),
                        ScrollDelta::Lines(p) => p.y * 24.0,
                    };
                    let max = f32::from(wheel.handle.max_offset().y).max(0.0);
                    let next = (f32::from(wheel.handle.offset().y) + delta).clamp(-max, 0.0);
                    wheel
                        .handle
                        .set_offset(point(wheel.handle.offset().x, px(next)));
                    window.refresh();
                    cx.stop_propagation();
                })
                .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                    let Some(bounds) = click.bounds.get() else {
                        return;
                    };
                    let max = f32::from(click.handle.max_offset().y).max(0.0);
                    if max <= 0.0 {
                        return;
                    }
                    let current = f32::from(click.handle.offset().y);
                    let g = create_scrollbar_geometry(f32::from(bounds.size.height), max, current);
                    let y = f32::from(ev.position.y - bounds.origin.y);
                    let initial = if (g.thumb_start..=g.thumb_start + g.thumb_size).contains(&y) {
                        current
                    } else {
                        -((y - g.thumb_size * 0.5 - g.inset) / g.travel.max(1.0)).clamp(0.0, 1.0)
                            * max
                    };
                    click
                        .handle
                        .set_offset(point(click.handle.offset().x, px(initial)));
                    click
                        .drag
                        .set(Some((f32::from(ev.position.y), initial, g.travel)));
                    window.refresh();
                    cx.stop_propagation();
                })
                .child(
                    canvas(
                        move |bounds, _, _| {
                            paint.bounds.set(Some(bounds));
                            (paint.handle.offset().y, paint.handle.max_offset().y)
                        },
                        move |bounds, (offset, maximum), window, _| {
                            let max = f32::from(maximum);
                            if max > 0.0 {
                                let g = create_scrollbar_geometry(
                                    f32::from(bounds.size.height),
                                    max,
                                    f32::from(offset),
                                );
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(
                                            bounds.origin.x + px(2.0),
                                            bounds.origin.y + px(g.thumb_start),
                                        ),
                                        size(px(6.0), px(g.thumb_size)),
                                    ),
                                    color,
                                ));
                            }
                        },
                    )
                    .size_full(),
                ),
        );
    }
    root
}

/// One selectable entry of a [`Select`] popup.
pub struct SelectOption<V> {
    value: V,
    label: SharedString,
    detail: Option<SharedString>,
    trailing: Option<AnyElement>,
    highlighted: bool,
    row_gap: Option<f32>,
}

impl<V> SelectOption<V> {
    pub fn new(value: V, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            detail: None,
            trailing: None,
            highlighted: false,
            row_gap: None,
        }
    }

    /// Muted small text after the label (auth-method style rows).
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Custom trailing content (check mark, scheme preview, status note).
    pub fn trailing(mut self, trailing: impl IntoElement) -> Self {
        self.trailing = Some(trailing.into_any_element());
        self
    }

    /// Draw the row with the selected background even when not selected
    /// (keyboard/mouse highlight tracking owned by the caller).
    pub fn highlighted(mut self, highlighted: bool) -> Self {
        self.highlighted = highlighted;
        self
    }

    /// Row content gap override (default is the related-space gap).
    pub fn row_gap(mut self, gap: f32) -> Self {
        self.row_gap = Some(gap);
        self
    }
}

#[derive(Default)]
struct SelectState {
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    scroll: SelectScrollState,
}

/// A generic single-choice select control. The caller owns the open flag and
/// the selected value; `.on_trigger_click` toggles the former and
/// `.on_select` reports the latter (and usually closes the popup).
pub struct Select<V = String> {
    name: SharedString,
    value_label: SharedString,
    palette: SelectPalette,
    open: bool,
    focused: bool,
    editable: bool,
    value_muted: bool,
    detail: Option<SharedString>,
    fixed_indicator: Option<IconName>,
    indicator_open_color: Option<Hsla>,
    value_text_size: Option<f32>,
    options: Vec<SelectOption<V>>,
    custom_rows: Option<(Vec<AnyElement>, usize)>,
    selected: Option<V>,
    height_limit: Option<f32>,
    popup_width: Option<f32>,
    bounds_sink: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
    scroll_override: Option<SelectScrollState>,
    on_trigger_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    on_select: Option<Rc<dyn Fn(&V, &mut Window, &mut App)>>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl<V> Select<V> {
    /// A select showing `value_label`; theme colors resolve from `ui` here so
    /// callers pass no palette of their own.
    pub fn new(id: impl Into<SharedString>, value_label: impl Into<SharedString>, ui: &UiTokens) -> Self {
        Self {
            name: id.into(),
            value_label: value_label.into(),
            palette: SelectPalette::from_ui(ui),
            open: false,
            focused: false,
            editable: false,
            value_muted: false,
            detail: None,
            fixed_indicator: None,
            indicator_open_color: None,
            value_text_size: None,
            options: Vec::new(),
            custom_rows: None,
            selected: None,
            height_limit: None,
            popup_width: None,
            bounds_sink: None,
            scroll_override: None,
            on_trigger_click: None,
            on_select: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    /// Whether the popup is shown; the caller owns and flips this flag.
    pub fn open(mut self, open: bool) -> Self {
        self.open = open;
        self
    }

    /// Focused-trigger border treatment (editable selects).
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Editable combo mode: trigger children (a text hitbox) replace the
    /// value label, the root no longer toggles on click, and only the
    /// trailing arrow button invokes `.on_trigger_click`.
    pub fn editable(mut self, editable: bool) -> Self {
        self.editable = editable;
        self
    }

    /// Render the current value in the muted color (placeholder-like values).
    pub fn value_muted(mut self, muted: bool) -> Self {
        self.value_muted = muted;
        self
    }

    /// Short muted detail text between the value and the indicator.
    pub fn detail(mut self, detail: impl Into<SharedString>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// Font size for the value label.
    pub fn value_text_size(mut self, size: f32) -> Self {
        self.value_text_size = Some(size);
        self
    }

    /// Pin the indicator icon instead of following the open state
    /// (some triggers always show the same chevron).
    pub fn fixed_indicator(mut self, icon: IconName) -> Self {
        self.fixed_indicator = Some(icon);
        self
    }

    /// Indicator color while open (defaults to the muted color).
    pub fn indicator_open_color(mut self, color: Hsla) -> Self {
        self.indicator_open_color = Some(color);
        self
    }

    /// Popup entries; replaces any previously set options.
    pub fn options(mut self, options: Vec<SelectOption<V>>) -> Self {
        self.options = options;
        self
    }

    /// Append one popup entry.
    pub fn option(mut self, option: SelectOption<V>) -> Self {
        self.options.push(option);
        self
    }

    /// Fully custom popup rows (e.g. folder-tree rows) with their count for
    /// natural-height computation; replaces the option list.
    pub fn custom_rows(mut self, rows: Vec<AnyElement>, count: usize) -> Self {
        self.custom_rows = Some((rows, count));
        self
    }

    /// The value considered selected (highlighted) in the popup.
    pub fn selected_value(mut self, value: V) -> Self {
        self.selected = Some(value);
        self
    }

    /// The value considered selected, if any.
    pub fn selected_opt(mut self, value: Option<V>) -> Self {
        self.selected = value;
        self
    }

    /// Cap the popup height in logical pixels (font/color lists scroll).
    pub fn height_limit(mut self, limit: f32) -> Self {
        self.height_limit = Some(limit);
        self
    }

    /// Popup width override; when wider than the trigger the popup's right
    /// edge aligns with the trigger's right edge.
    pub fn popup_width(mut self, width: f32) -> Self {
        self.popup_width = Some(width);
        self
    }

    /// Also publish the measured trigger bounds to a caller-owned cell. Hosts
    /// with an outside-click handler (the dialog window root) keep working
    /// without their own canvas probes.
    pub fn bounds_sink(mut self, sink: Rc<Cell<Option<Bounds<Pixels>>>>) -> Self {
        self.bounds_sink = Some(sink);
        self
    }

    /// Borrow a caller-owned scroll state (e.g. a persistent folder-tree
    /// scroll handle) instead of the component's keyed default.
    pub fn scroll_state(mut self, state: SelectScrollState) -> Self {
        self.scroll_override = Some(state);
        self
    }

    /// Invoked when the trigger (or, in editable mode, its arrow) is clicked.
    pub fn on_trigger_click(
        mut self,
        handler: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_trigger_click = Some(Rc::new(handler));
        self
    }

    /// Invoked with the chosen value when a popup row is clicked. Closing
    /// the popup is the caller's job (clear its open flag here), except for
    /// multi-select popups which simply leave it open.
    pub fn on_select(mut self, handler: impl Fn(&V, &mut Window, &mut App) + 'static) -> Self {
        self.on_select = Some(Rc::new(handler));
        self
    }

}

impl<V: Clone + PartialEq + 'static> Select<V> {
    fn popup_rows(&mut self) -> (Vec<AnyElement>, usize) {
        if let Some((rows, count)) = self.custom_rows.take() {
            return (rows, count);
        }
        let palette = self.palette;
        let on_select = self.on_select.clone();
        let options = std::mem::take(&mut self.options);
        let mut rows = Vec::with_capacity(options.len());
        for (index, option) in options.into_iter().enumerate() {
            let selected = self.selected.as_ref() == Some(&option.value) || option.highlighted;
            let mut row = option_row(
                SharedString::from(format!("{}-option-{index}", self.name)).into(),
                &palette,
                selected,
            );
            if let Some(gap) = option.row_gap {
                row = row.gap(px(gap));
            }
            row = row.child(select_value(option.label.clone()));
            if let Some(detail) = &option.detail {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .text_size(ui_text_size(11.0))
                        .text_color(palette.muted)
                        .child(detail.clone()),
                );
            }
            if let Some(trailing) = option.trailing {
                row = row.child(trailing);
            }
            if let Some(handler) = &on_select {
                let handler = Rc::clone(handler);
                let value = option.value.clone();
                row = row.on_click(move |_, window, cx| {
                    handler(&value, window, cx);
                    cx.stop_propagation();
                });
            }
            rows.push(row.into_any_element());
        }
        let count = rows.len();
        (rows, count)
    }

    fn popup_element(&mut self, state: &SelectState, window: &mut Window) -> Option<AnyElement> {
        if !self.open {
            return None;
        }
        let anchor = state.bounds.get()?;
        let (rows, count) = self.popup_rows();
        let scale = window.scale_factor();
        let viewport = window.viewport_size();
        let viewport_w = f32::from(viewport.width);
        let viewport_h = f32::from(viewport.height);
        let natural = select_menu_height_at_scale(count, scale);
        let desired = self
            .height_limit
            .map_or(natural, |limit| natural.min(limit.max(1.0)));
        let trigger_w = f32::from(anchor.size.width);
        let popup_w = self
            .popup_width
            .map(|width| width.max(trigger_w).max(1.0))
            .unwrap_or(trigger_w)
            .min((viewport_w - 8.0).max(1.0));
        let mut x = f32::from(anchor.origin.x);
        if popup_w > trigger_w {
            x += trigger_w - popup_w;
        }
        x = x.clamp(4.0, (viewport_w - popup_w - 4.0).max(4.0));
        let (_, _, top, actual, _) = select_popup_rect_fit(
            x,
            f32::from(anchor.origin.y),
            popup_w,
            f32::from(anchor.size.height),
            desired,
            viewport_h,
        );
        let overflow = natural > actual + 0.5;
        let popup = SelectPopup::at_palette(
            SharedString::from(format!("{}-menu", self.name)).into(),
            self.palette,
            x,
            top,
            popup_w,
            actual,
        )
        .scroll_rows(
            SharedString::from(format!("{}-list", self.name)),
            rows,
            self.scroll_override.as_ref().unwrap_or(&state.scroll),
            overflow,
        );
        Some(popup.into_any_element())
    }
}

impl<V: Clone> Styled for Select<V> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl<V: Clone> ParentElement for Select<V> {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// Element wrapper for the generic [`Select`] (the derive macro cannot be
/// used on generic components; same pattern as `NumberFieldElement`).
pub struct SelectElement<V: 'static> {
    select: Option<Select<V>>,
    element: Option<AnyElement>,
}

impl<V: Clone + PartialEq + 'static> SelectElement<V> {
    fn element(&mut self, window: &mut Window, cx: &mut App) -> &mut AnyElement {
        if self.element.is_none() {
            let select = self.select.take().expect("Select must not render twice");
            self.element = Some(gpui::RenderOnce::render(select, window, cx).into_any_element());
        }
        self.element.as_mut().expect("element just rendered")
    }
}

impl<V: Clone + PartialEq + 'static> gpui::Element for SelectElement<V> {
    type RequestLayoutState = <AnyElement as gpui::Element>::RequestLayoutState;
    type PrepaintState = <AnyElement as gpui::Element>::PrepaintState;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (gpui::LayoutId, <AnyElement as gpui::Element>::RequestLayoutState) {
        <AnyElement as gpui::Element>::request_layout(
            self.element(window, cx),
            id,
            inspector_id,
            window,
            cx,
        )
    }

    fn prepaint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector_id: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        request_layout: &mut <AnyElement as gpui::Element>::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> <AnyElement as gpui::Element>::PrepaintState {
        <AnyElement as gpui::Element>::prepaint(
            self.element(window, cx),
            id,
            inspector_id,
            bounds,
            request_layout,
            window,
            cx,
        )
    }

    fn paint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector_id: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        request_layout: &mut <AnyElement as gpui::Element>::RequestLayoutState,
        prepaint: &mut <AnyElement as gpui::Element>::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        <AnyElement as gpui::Element>::paint(
            self.element(window, cx),
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        );
    }
}

impl<V: Clone + PartialEq + 'static> gpui::IntoElement for Select<V> {
    type Element = SelectElement<V>;

    fn into_element(self) -> Self::Element {
        SelectElement {
            select: Some(self),
            element: None,
        }
    }
}

impl<V: Clone + PartialEq + 'static> gpui::RenderOnce for Select<V> {
    fn render(mut self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let state_key: ElementId =
            SharedString::from(format!("{}-select-state", self.name)).into();
        let state: Rc<SelectState> = window
            .use_keyed_state(state_key, cx, |_, _| Rc::new(SelectState::default()))
            .read(cx)
            .clone();
        let palette = self.palette;
        // Build the popup before any field is moved out of `self`
        // (trigger_shell takes `self.style`): it consumes the
        // option/custom-row elements, while the trigger branches below
        // move `self.children` into `el`.
        let popup = self.popup_element(&state, window);
        let trigger_id: ElementId = self.name.clone().into();
        let mut el = trigger_shell(
            trigger_id,
            &palette,
            self.open,
            self.focused,
            self.editable,
            self.style,
        );
        // Bounds probe: the popup positions against the measured trigger rect.
        let probe = state.bounds.clone();
        let sink = self.bounds_sink.clone();
        el = el.child(
            canvas(
                move |bounds, _, _| {
                    if let Some(sink) = &sink {
                        sink.set(Some(bounds));
                    }
                    probe.set(Some(bounds));
                },
                |_, (), _, _| {},
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        );
        let indicator_icon = self
            .fixed_indicator
            .unwrap_or(if self.open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            });
        let indicator_color = if self.open {
            self.indicator_open_color.unwrap_or(palette.muted)
        } else {
            palette.muted
        };
        if self.editable {
            for child in self.children {
                el = el.child(child);
            }
            let arrow_id: ElementId = SharedString::from(format!("{}-arrow", self.name)).into();
            let mut arrow = Button::new(
                arrow_id,
                gpui::transparent_black(),
                gpui::transparent_black(),
                gpui::transparent_black(),
                gpui::transparent_black(),
            )
            .tab_stop(false)
            .px(px(0.0))
            .w(px(20.0))
            .h_full()
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer();
            if let Some(handler) = &self.on_trigger_click {
                let handler = Rc::clone(handler);
                arrow = arrow.on_click(move |ev, window, cx| handler(ev, window, cx));
            }
            el = el.child(arrow.child(select_indicator(
                indicator_icon,
                14.0,
                indicator_color,
            )));
        } else {
            if self.children.is_empty() {
                let mut value = select_value(self.value_label.clone());
                if self.value_muted {
                    value = value.text_color(palette.muted);
                }
                if let Some(size) = self.value_text_size {
                    value = value.text_size(px(size));
                }
                el = el.child(value);
                if let Some(detail) = &self.detail {
                    el = el.child(
                        div()
                            .flex_shrink_0()
                            .text_size(ui_text_size(11.0))
                            .text_color(palette.muted)
                            .child(detail.clone()),
                    );
                }
            } else {
                for child in self.children {
                    el = el.child(child);
                }
            }
            el = el.child(select_indicator(indicator_icon, 14.0, indicator_color));
            if let Some(handler) = &self.on_trigger_click {
                let handler = Rc::clone(handler);
                el = el.on_click(move |ev, window, cx| handler(ev, window, cx));
            }
        }
        if let Some(popup) = popup {
            el = el.child(popup);
        }
        el
    }
}

#[cfg(test)]
mod select_tests {
    use super::*;
    #[test]
    fn compact_select_shell_has_the_fixed_height() {
        use term_theme::{MetroTheme, MetroThemeMode};
        for theme in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(theme).ui;
            let mut select = crate::select_trigger_shell("select", &ui, false);
            assert_eq!(
                select.style().size.height,
                Some(px(crate::METRO_COMPACT_FORM_HEIGHT).into())
            );
        }
    }

    #[test]
    fn select_height_is_natural_without_an_explicit_limit() {
        assert_eq!(
            select_menu_height_at_scale(3, 1.0),
            select_menu_height(3)
        );
        assert_eq!(
            select_menu_height_at_scale(3, 1.1),
            (3.0 * 29.0 + 2.0 * 5.0) / 1.1
        );
        assert_eq!(
            select_requested_height(20, None),
            select_menu_height(20)
        );
        assert_eq!(select_requested_height(20, Some(320.0)), 320.0);
        assert_eq!(
            select_requested_height(2, Some(320.0)),
            select_menu_height(2)
        );
    }

    #[test]
    fn tall_popup_is_clipped_on_roomier_side_without_overlapping_trigger() {
        let (_, _, y, height, below) =
            select_popup_rect_fit(10.0, 250.0, 100.0, 26.0, 320.0, 450.0);
        assert!(!below);
        assert!(height < 320.0);
        assert!(y >= 4.0);
        assert_eq!(y + height + METRO_SELECT_GAP, 250.0);
        let (_, _, y, height, below) =
            select_popup_rect_fit(10.0, 50.0, 100.0, 26.0, 320.0, 450.0);
        assert!(below);
        assert_eq!((y, height), (82.0, 320.0));
    }

    #[test]
    fn popup_uses_shared_gap_alignment_and_flips() {
        let h = select_menu_height(6);
        assert_eq!(
            select_popup_rect(20.0, 40.0, 120.0, 26.0, h, 400.0),
            (20.0, 120.0, 72.0, true)
        );
        assert_eq!(
            select_popup_rect(20.0, 330.0, 120.0, 26.0, h, 400.0),
            (20.0, 120.0, 330.0 - h - METRO_SELECT_GAP, false)
        );
    }

}

#[cfg(test)]
mod positioned_select_tests {
    use super::*;
    use term_theme::{MetroTheme, MetroThemeMode};

    #[test]
    fn positioned_select_menu_constructs_with_absolute_geometry() {
        let ui = MetroTheme::for_mode(MetroThemeMode::Dark).ui;
        let menu = SelectMenu::positioned("select-test", &ui, 10.0, 20.0, 148.0, 88.0);
        assert_eq!(menu.positioned, Some((10.0, 20.0, 148.0, 88.0)));
        assert!(menu.stop_on_mouse_down);
        let popup = SelectPopup::at("popup-test", &ui, 10.0, 20.0, 148.0, 88.0);
        assert_eq!((popup.x, popup.top), (10.0, 20.0));
    }
}
