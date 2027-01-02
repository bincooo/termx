//! Select controls: trigger, popup geometry, popup surfaces and option rows.
use std::rc::Rc;

use super::group::COMPACT_FORM_HEIGHT;
use crate::layout::LayoutExt as _;
use crate::primitives::{IconName, tinted_icon};
use crate::theme::{DesignColors, Theme, to_hsla};
use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, AnyElement, App, Bounds, ElementId, Entity, FocusHandle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, RenderOnce, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, anchored, canvas, deferred, div, px,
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
    let ui = Theme::get(cx).ui;
    let focus = colors.border_focus;
    let hover = colors.control_hover;
    let open = config.open;
    div()
        .id(id)
        .h(px(COMPACT_FORM_HEIGHT))
        .flex_shrink_0()
        .min_w_0()
        .overflow_hidden()
        .text_color(to_hsla(ui.ink))
        .text_size(crate::typography::ui_text_size(12.0))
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

// ---------------------------------------------------------------------------
// Migrated from `ely-core` (`forms/options.rs`, `forms/select.rs`,
// `forms/multi.rs`, `forms/listbox.rs`): the `Choice` model, the keyed
// `Picker` popup state with anchor measurement and keyboard navigation,
// and the floating popup surface — adapted to term-ui tokens (the
// primitives above) instead of Ely's theme. Ely's icon/avatar/keycap
// choice extras and popup animation are dropped; a popup row's `note`
// also shows at the trigger's right edge, as compact forms expect.
// ---------------------------------------------------------------------------

/// One choice in a [`Select`], [`MultiSelect`] or
/// [`Combobox`](super::Combobox): the value a pick reports, the label the
/// row (and trigger) shows, and an optional quiet note shown at the right
/// edge of both.
#[derive(Clone, Debug, PartialEq)]
pub struct Choice {
    /// What a pick reports.
    pub value: SharedString,
    /// What the row shows.
    pub label: SharedString,
    /// Quiet text at the row's end (and in the trigger).
    pub note: Option<SharedString>,
    /// Shown but not pickable.
    pub disabled: bool,
}

impl Choice {
    /// A choice reporting `value` and showing `label`.
    pub fn new(value: impl Into<SharedString>, label: impl Into<SharedString>) -> Self {
        Self {
            value: value.into(),
            label: label.into(),
            note: None,
            disabled: false,
        }
    }

    /// Quiet text at the row's (and trigger's) right edge.
    pub fn note(mut self, note: impl Into<SharedString>) -> Self {
        self.note = Some(note.into());
        self
    }

    /// Shows it but takes no pick.
    pub fn disabled(mut self) -> Self {
        self.disabled = true;
        self
    }
}

/// Runs with a window and app context (popup dismissal, scroll reveal).
pub(crate) type SelectRun = Rc<dyn Fn(&mut Window, &mut App)>;
/// Picks the row at an index in a popup list.
pub(crate) type SelectPick = Rc<dyn Fn(usize, &mut Window, &mut App)>;

/// Tallest a select popup grows before its rows scroll.
const SELECT_POPUP_MAX_HEIGHT: f32 = 300.0;

/// An open list's place and cursor, kept between frames in keyed window
/// state (Ely's `Picker`). `dismissed`/`last` serve `Combobox`, which
/// derives openness from its editor's focus and text instead of a toggle.
#[derive(Default)]
pub(crate) struct Picker {
    pub open: bool,
    pub highlighted: usize,
    pub anchor: Bounds<Pixels>,
    pub scroll: ScrollHandle,
    pub revealed: Option<usize>,
    pub dismissed: bool,
    pub last: String,
}

impl Picker {
    pub(crate) fn show(state: &Entity<Picker>, open: bool, highlighted: usize, cx: &mut App) {
        state.update(cx, |picker, cx| {
            picker.open = open;
            picker.highlighted = highlighted;
            cx.notify();
        });
    }

    /// The row to scroll into view while the list shows `highlighted`.
    pub(crate) fn reveal(
        state: &Entity<Picker>,
        shown: bool,
        at: usize,
        cx: &mut App,
    ) -> Option<(usize, SelectRun)> {
        let last = state.update(cx, |picker, _| {
            let last = picker.revealed;
            if !shown {
                picker.revealed = None;
            }
            last
        });
        (shown && last != Some(at)).then(|| {
            let state = state.clone();
            let done: SelectRun =
                Rc::new(move |_, cx| state.update(cx, |picker, _| picker.revealed = Some(at)));
            (at, done)
        })
    }
}

/// Sizes an invisible layer to its parent and records the bounds in
/// `state`, so a popup can be placed under its trigger in window
/// coordinates even inside a scrolling ancestor (the layer is deferred
/// to the window, escaping the ancestor's clip).
pub(crate) fn measure_anchor(state: Entity<Picker>) -> impl IntoElement {
    canvas(
        move |bounds, _, cx| {
            if state.read(cx).anchor != bounds {
                state.update(cx, |picker, _| picker.anchor = bounds);
            }
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// The next enabled row from `from`, stepping `by` and wrapping.
pub(crate) fn step_choice(rows: &[Choice], from: usize, by: isize) -> usize {
    if rows.is_empty() {
        return 0;
    }
    let len = rows.len() as isize;
    let mut ix = from as isize;
    for _ in 0..len {
        ix = (ix + by).rem_euclid(len);
        if !rows[ix as usize].disabled {
            return ix as usize;
        }
    }
    from.min(rows.len() - 1)
}

/// Up, Down, Home and End over `rows` from `at`; `None` for other keys.
pub(crate) fn moved_choice(event: &KeyDownEvent, rows: &[Choice], at: usize) -> Option<usize> {
    if rows.is_empty() {
        return None;
    }
    let last = rows.len() - 1;
    match event.keystroke.key.as_str() {
        "down" | "arrowdown" => Some(step_choice(rows, at, 1)),
        "up" | "arrowup" => Some(step_choice(rows, at, -1)),
        "home" => Some(step_choice(rows, last, 1)),
        "end" => Some(step_choice(rows, 0, -1)),
        _ => None,
    }
}

/// Keyed focus handle for a popup trigger, tabbable unless disabled by
/// the caller (same pattern as [`Button`](crate::buttons::Button)).
fn popup_focus(id: &ElementId, window: &mut Window, cx: &mut App) -> FocusHandle {
    window
        .use_keyed_state((id.clone(), "focus"), cx, |_, cx| cx.focus_handle())
        .read(cx)
        .clone()
        .tab_index(0)
        .tab_stop(true)
}

/// The row a list scrolls into view: scrolls `handle` to `ix` during
/// prepaint, asks one more frame, then marks the row revealed.
fn popup_revealer(handle: ScrollHandle, ix: usize, done: SelectRun) -> AnyElement {
    canvas(
        move |_, window, cx| {
            handle.scroll_to_item(ix);
            window.request_animation_frame();
            done(window, cx);
        },
        |_, _, _, _| {},
    )
    .absolute()
    .into_any_element()
}

/// Whether `height` goes over `anchor`: it does not fit below, and above
/// has more room (Ely's `opens_up`).
fn popup_opens_up(anchor: Bounds<Pixels>, height: Pixels, viewport: Pixels) -> bool {
    let below = viewport - anchor.bottom();
    height > below && anchor.top() > below
}

/// Floats `content` under `anchor`, or over it when only above has room,
/// deferred to the window so no scroll ancestor clips it (Ely's `float`
/// without the entrance animation).
fn popup_float(
    anchor: Bounds<Pixels>,
    height: f32,
    content: impl IntoElement,
    window: &Window,
) -> AnyElement {
    let up = popup_opens_up(anchor, px(height), window.viewport_size().height);
    let placed = if up {
        anchored()
            .position(anchor.origin)
            .anchor(Anchor::BottomLeft)
            .child(content)
    } else {
        anchored().position(anchor.bottom_left()).child(content)
    };
    deferred(placed.snap_to_window())
        .with_priority(1)
        .into_any_element()
}

/// The floating list a trigger opens: its rows under `anchor`, the
/// highlighted row lit and checked values marked. Rows leave focus
/// where it was (picked on mouse-down, like Ely's `Popup`).
#[allow(clippy::too_many_arguments)]
pub(crate) fn select_popup(
    id: &ElementId,
    anchor: Bounds<Pixels>,
    rows: &[Choice],
    highlighted: usize,
    checked: &[SharedString],
    pick: SelectPick,
    dismiss: Option<SelectRun>,
    scroll: &ScrollHandle,
    reveal: Option<(usize, SelectRun)>,
    window: &Window,
    cx: &App,
) -> AnyElement {
    let ui = Theme::get(cx).ui;
    let elements: Vec<AnyElement> = rows
        .iter()
        .enumerate()
        .map(|(ix, choice)| {
            let pick = pick.clone();
            let is_checked = checked.iter().any(|value| value == &choice.value);
            let mut row = select_option((id.clone(), ix.to_string()), cx, ix == highlighted)
                .when(choice.disabled, |row| row.opacity(0.45).cursor_default())
                .child(select_value(choice.label.clone()));
            if let Some(note) = &choice.note {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .ui_text(11.0, ui.muted)
                        .child(note.clone()),
                );
            }
            if is_checked {
                row = row.child(select_indicator(
                    IconName::Check,
                    13.0,
                    to_hsla(ui.ink),
                ));
            }
            row.when(!choice.disabled, |row| {
                row.on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    window.prevent_default();
                    cx.stop_propagation();
                    pick(ix, window, cx);
                })
            })
            .into_any_element()
        })
        .collect();
    let height = select_requested_height(rows.len(), Some(SELECT_POPUP_MAX_HEIGHT));
    let list = select_menu((id.clone(), "list"), cx)
        .when(anchor.size.width > px(0.0), |list| {
            list.min_w(anchor.size.width)
        })
        .max_w((window.viewport_size().width - px(16.0)).max(px(1.0)))
        .h(px(height))
        .overflow_y_scroll()
        .track_scroll(scroll)
        .when_some(dismiss, |list, dismiss| {
            list.on_mouse_down_out(move |_, window, cx| dismiss(window, cx))
        })
        .children(elements)
        .when_some(reveal, |list, (ix, done)| {
            list.child(popup_revealer(scroll.clone(), ix, done))
        });
    popup_float(anchor, height, list, window)
}

/// `selected` after choosing row `ix` of a multi-choice list, in choice
/// order (Ely's `toggled`).
fn toggled_choice(
    choices: &[Choice],
    selected: &[SharedString],
    value: &SharedString,
    on: bool,
) -> Vec<SharedString> {
    choices
        .iter()
        .map(|choice| &choice.value)
        .filter(|candidate| {
            if *candidate == value {
                on
            } else {
                selected.contains(candidate)
            }
        })
        .cloned()
        .collect()
}

/// A button that opens a list and shows the one chosen: keyboard
/// navigation (arrows/Home/End/Enter/Space/Escape), blur dismissal and
/// a floating popup, adapted from Ely's `Select`.
#[derive(gpui::IntoElement)]
pub struct Select {
    id: ElementId,
    choices: Vec<Choice>,
    selected: Option<SharedString>,
    placeholder: Option<SharedString>,
    disabled: bool,
    on_change: Option<Rc<dyn Fn(&SharedString, &mut Window, &mut App)>>,
}

impl Select {
    /// A select under `id` over `choices`, nothing chosen.
    pub fn new(id: impl Into<ElementId>, choices: impl IntoIterator<Item = Choice>) -> Self {
        Self {
            id: id.into(),
            choices: choices.into_iter().collect(),
            selected: None,
            placeholder: None,
            disabled: false,
            on_change: None,
        }
    }

    /// The value chosen; its label and note show in the trigger.
    pub fn selected(mut self, value: impl Into<SharedString>) -> Self {
        self.selected = Some(value.into());
        self
    }

    /// What it shows with nothing chosen.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    /// Dims it and takes no press.
    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Runs with the value picked.
    pub fn on_change(
        mut self,
        handler: impl Fn(&SharedString, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for Select {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            choices,
            selected,
            placeholder,
            disabled,
            on_change,
        } = self;
        let ui = Theme::get(cx).ui;
        let rows = Rc::new(choices);
        let picker =
            window.use_keyed_state((id.clone(), "picker"), cx, |_, _| Picker::default());
        let focus = (!disabled).then(|| popup_focus(&id, window, cx));
        let focused = focus.as_ref().is_some_and(|handle| handle.is_focused(window));
        if picker.read(cx).open && !focused {
            picker.update(cx, |picker, _| picker.open = false);
        }
        let current = selected
            .as_ref()
            .and_then(|value| rows.iter().position(|choice| &choice.value == value));
        let start =
            current.unwrap_or_else(|| step_choice(&rows, rows.len().saturating_sub(1), 1));
        let mut highlighted = picker.read(cx).highlighted;
        if !rows.is_empty() && highlighted >= rows.len() {
            highlighted = start;
            picker.update(cx, |picker, _| picker.highlighted = start);
        }
        let (open, anchor, scroll) = {
            let picker = picker.read(cx);
            (picker.open && !disabled, picker.anchor, picker.scroll.clone())
        };
        let reveal = Picker::reveal(&picker, open, highlighted, cx);
        let pick: SelectPick = {
            let (picker, rows, on_change) = (picker.clone(), rows.clone(), on_change);
            Rc::new(move |ix, window, cx| {
                let choice = &rows[ix];
                if choice.disabled {
                    return;
                }
                Picker::show(&picker, false, ix, cx);
                if let Some(handler) = &on_change {
                    handler(&choice.value, window, cx);
                }
            })
        };
        let checked: Vec<SharedString> = selected.iter().cloned().collect();
        let shown = current.map(|ix| &rows[ix]);
        let mut trigger = select_trigger_configured(
            (id.clone(), "trigger"),
            cx,
            SelectTriggerConfig {
                open,
                editable: false,
                focused,
            },
        )
        .w_full()
        .relative()
        .when(disabled, |trigger| trigger.opacity(0.5));
        trigger = match shown {
            Some(choice) => trigger
                .child(select_value(choice.label.clone()))
                .when_some(choice.note.clone(), |trigger, note| {
                    trigger.child(
                        div()
                            .flex_shrink_0()
                            .ui_text(11.0, ui.muted)
                            .child(note),
                    )
                }),
            None => trigger.child(
                select_value(placeholder.unwrap_or_default()).text_color(to_hsla(ui.muted)),
            ),
        };
        trigger = trigger.child(select_indicator(
            if open {
                IconName::ChevronUp
            } else {
                IconName::ChevronDown
            },
            13.0,
            to_hsla(ui.muted),
        ));
        let Some(focus) = focus else {
            return trigger;
        };
        let (toggle, keys, close_picker, keyed_rows, enter) = (
            picker.clone(),
            picker.clone(),
            picker.clone(),
            rows.clone(),
            pick.clone(),
        );
        trigger
            .track_focus(&focus)
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                Picker::show(&toggle, !open, start, cx);
            })
            .on_key_down(move |event, window, cx| {
                let at = keys.read(cx).highlighted;
                let key = event.keystroke.key.as_str();
                if !open {
                    if matches!(
                        key,
                        "down" | "up" | "arrowdown" | "arrowup" | "enter" | "space"
                    ) {
                        cx.stop_propagation();
                        Picker::show(&keys, true, start, cx);
                    }
                    return;
                }
                if let Some(to) = moved_choice(event, &keyed_rows, at) {
                    cx.stop_propagation();
                    Picker::show(&keys, true, to, cx);
                } else if matches!(key, "enter" | "space") {
                    cx.stop_propagation();
                    enter(at, window, cx);
                } else if key == "escape" {
                    cx.stop_propagation();
                    Picker::show(&keys, false, at, cx);
                }
            })
            .child(measure_anchor(picker.clone()))
            .when(open, |trigger| {
                let dismiss: SelectRun = Rc::new(move |_, cx| {
                    let at = close_picker.read(cx).highlighted;
                    Picker::show(&close_picker, false, at, cx);
                });
                trigger.child(select_popup(
                    &id,
                    anchor,
                    &rows,
                    highlighted,
                    &checked,
                    pick.clone(),
                    Some(dismiss),
                    &scroll,
                    reveal,
                    window,
                    cx,
                ))
            })
    }
}

/// A select for several values: chosen ones sit in the field as
/// removable chips and the list stays open while toggling, adapted
/// from Ely's `MultiSelect`.
#[derive(gpui::IntoElement)]
pub struct MultiSelect {
    id: ElementId,
    choices: Vec<Choice>,
    selected: Vec<SharedString>,
    placeholder: Option<SharedString>,
    on_change: Option<Rc<dyn Fn(&[SharedString], &mut Window, &mut App)>>,
}

impl MultiSelect {
    /// A multi-select under `id` over `choices`, nothing chosen.
    pub fn new(id: impl Into<ElementId>, choices: impl IntoIterator<Item = Choice>) -> Self {
        Self {
            id: id.into(),
            choices: choices.into_iter().collect(),
            selected: Vec::new(),
            placeholder: None,
            on_change: None,
        }
    }

    /// The values chosen; each shows as a chip.
    pub fn selected(mut self, values: impl IntoIterator<Item = impl Into<SharedString>>) -> Self {
        self.selected = values.into_iter().map(Into::into).collect();
        self
    }

    /// What it shows with nothing chosen; `Choose…` unless set.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
        self
    }

    /// Runs with the values chosen after each change, in choice order.
    pub fn on_change(
        mut self,
        handler: impl Fn(&[SharedString], &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_change = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for MultiSelect {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            choices,
            selected,
            placeholder,
            on_change,
        } = self;
        let ui = Theme::get(cx).ui;
        let colors = DesignColors::from_ui(cx);
        let placeholder = placeholder.unwrap_or_else(|| "Choose…".into());
        let rows = Rc::new(choices);
        let chosen_values = Rc::new(selected);
        let picker =
            window.use_keyed_state((id.clone(), "picker"), cx, |_, _| Picker::default());
        let focus = popup_focus(&id, window, cx);
        let focused = focus.is_focused(window);
        if picker.read(cx).open && !focused {
            picker.update(cx, |picker, _| picker.open = false);
        }
        let start = rows
            .iter()
            .position(|choice| {
                !choice.disabled && chosen_values.contains(&choice.value)
            })
            .unwrap_or_else(|| step_choice(&rows, rows.len().saturating_sub(1), 1));
        let mut highlighted = picker.read(cx).highlighted;
        if !rows.is_empty() && highlighted >= rows.len() {
            highlighted = start;
            picker.update(cx, |picker, _| picker.highlighted = start);
        }
        let (open, anchor, scroll) = {
            let picker = picker.read(cx);
            (picker.open, picker.anchor, picker.scroll.clone())
        };
        let reveal = Picker::reveal(&picker, open, highlighted, cx);
        let commit: Rc<dyn Fn(&[SharedString], &mut Window, &mut App)> = {
            let on_change = on_change;
            Rc::new(move |values, window, cx| {
                if let Some(handler) = &on_change {
                    handler(values, window, cx);
                }
            })
        };
        let toggle: SelectPick = {
            let (picker, rows, selected, commit) = (
                picker.clone(),
                rows.clone(),
                chosen_values.clone(),
                commit.clone(),
            );
            Rc::new(move |ix, window, cx| {
                let choice = &rows[ix];
                if choice.disabled {
                    return;
                }
                Picker::show(&picker, true, ix, cx);
                let next = toggled_choice(
                    &rows,
                    &selected,
                    &choice.value,
                    !selected.contains(&choice.value),
                );
                commit(&next, window, cx);
            })
        };
        let chips: Vec<AnyElement> = rows
            .iter()
            .enumerate()
            .filter(|(_, choice)| chosen_values.contains(&choice.value))
            .map(|(ix, choice)| {
                let (rows, selected, commit) = (
                    rows.clone(),
                    chosen_values.clone(),
                    commit.clone(),
                );
                let value = choice.value.clone();
                let remove_click: Rc<dyn Fn(&mut Window, &mut App)> =
                    Rc::new(move |window, cx| {
                        let next = toggled_choice(&rows, &selected, &value, false);
                        commit(&next, window, cx);
                    });
                div()
                    .id((id.clone(), format!("chip-{ix}")))
                    .h(px(18.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(4.0))
                    .px(px(6.0))
                    .border_1()
                    .border_color(to_hsla(colors.border_control))
                    .bg(to_hsla(ui.control_bg))
                    .child(
                        div()
                            .flex_shrink_0()
                            .ui_text(11.0, ui.ink)
                            .child(choice.label.clone()),
                    )
                    .child(
                        div()
                            .id((id.clone(), format!("chip-x-{ix}")))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation()
                            })
                            .on_click(move |_, window, cx| {
                                cx.stop_propagation();
                                remove_click(window, cx);
                            })
                            .child(tinted_icon(IconName::Close, 10.0, to_hsla(ui.muted))),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .into_any_element()
            })
            .collect();
        let (click_picker, keys_picker, keyed_rows, close_picker) = (
            picker.clone(),
            picker.clone(),
            rows.clone(),
            picker.clone(),
        );
        let (enter_toggle, last_selected, erase) = (
            toggle.clone(),
            chosen_values.clone(),
            commit.clone(),
        );
        div()
            .id(id.clone())
            .track_focus(&focus)
            .relative()
            .flex()
            .flex_wrap()
            .items_center()
            .gap(px(4.0))
            .w_full()
            .min_h(px(COMPACT_FORM_HEIGHT))
            .px(px(crate::theme::INPUT_INSET))
            .py(px(2.0))
            .border_1()
            .border_color(to_hsla(if open || focused {
                colors.border_focus
            } else {
                colors.border_control
            }))
            .bg(to_hsla(if open {
                colors.control_hover
            } else {
                colors.surface_control
            }))
            .text_size(crate::typography::ui_text_size(12.0))
            .text_color(to_hsla(ui.ink))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                Picker::show(&click_picker, !open, start, cx);
            })
            .on_key_down(move |event, window, cx| {
                let at = keys_picker.read(cx).highlighted;
                let key = event.keystroke.key.as_str();
                if key == "backspace" && !last_selected.is_empty() {
                    cx.stop_propagation();
                    erase(&last_selected[..last_selected.len() - 1], window, cx);
                } else if !open {
                    if matches!(
                        key,
                        "down" | "up" | "arrowdown" | "arrowup" | "enter" | "space"
                    ) {
                        cx.stop_propagation();
                        Picker::show(&keys_picker, true, start, cx);
                    }
                } else if let Some(to) = moved_choice(event, &keyed_rows, at) {
                    cx.stop_propagation();
                    Picker::show(&keys_picker, true, to, cx);
                } else if matches!(key, "enter" | "space") {
                    cx.stop_propagation();
                    enter_toggle(at, window, cx);
                } else if key == "escape" {
                    cx.stop_propagation();
                    Picker::show(&keys_picker, false, at, cx);
                }
            })
            .children(chips)
            .when(chosen_values.is_empty(), |field| {
                field.child(
                    div()
                        .flex_shrink_0()
                        .text_color(to_hsla(ui.muted))
                        .child(placeholder),
                )
            })
            .child(
                div()
                    .ml_auto()
                    .flex_shrink_0()
                    .child(select_indicator(
                        if open {
                            IconName::ChevronUp
                        } else {
                            IconName::ChevronDown
                        },
                        13.0,
                        to_hsla(ui.muted),
                    )),
            )
            .child(measure_anchor(picker.clone()))
            .when(open, |field| {
                let dismiss: SelectRun = Rc::new(move |_, cx| {
                    let at = close_picker.read(cx).highlighted;
                    Picker::show(&close_picker, false, at, cx);
                });
                field.child(select_popup(
                    &id,
                    anchor,
                    &rows,
                    highlighted,
                    &chosen_values,
                    toggle.clone(),
                    Some(dismiss),
                    &scroll,
                    reveal,
                    window,
                    cx,
                ))
            })
    }
}
