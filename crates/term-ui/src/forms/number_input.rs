//! Numeric field chrome and pointer interaction. The host owns the form_values and commits.
use crate::layout::h_stack;
use super::{FORM_CARET_WIDTH, TextInput, render_form_text};
use crate::layout::LayoutExt as _;
use crate::primitives::{IconName, tinted_icon, with_tooltip};
use crate::theme::to_hsla;
use gpui::{App, Context, Div, ElementId, Entity, Focusable, FocusHandle, Hsla, IntoElement, MouseButton, ParentElement, ScrollDelta,
    ScrollEvent, SharedString, Stateful, StatefulInteractiveElement, InteractiveElement, Styled,
    Window, div, px, prelude::FluentBuilder};
use std::rc::Rc;
use term_theme::{ColorRgba, UiTokens};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberPart { Box, Up, Down }
pub type NumberHover = Option<(&'static str, NumberPart)>;

#[derive(Clone, Copy)]
pub enum NumberActivation {
    /// Step immediately on mouse-down; focus the value area on click.
    Press,
    /// Step on click; focus the value area on mouse-down.
    Click { increase_tip: &'static str, decrease_tip: &'static str },
}

pub struct NumberInput {
    pub id: &'static str,
    pub width: f32,
    pub height: f32,
    pub unit: Option<&'static str>,
    pub at_min: bool,
    pub at_max: bool,
    pub focused: bool,
    pub dark: bool,
    pub activation: NumberActivation,
}

#[derive(Clone, Copy)]
pub enum NumberEdit { Focus, Step(i32) }

impl NumberInput {
    /// `editor` wraps the painted value with the host's text selection and IME handling.
    #[allow(clippy::too_many_arguments)]
    pub fn render<V: 'static, E: IntoElement>(
        self,  parts: (String, String, Option<(usize, usize)>), caret: bool,
        focus: FocusHandle, hovered: NumberHover, hover_state: fn(&mut V) -> &mut NumberHover,
        is_editing: impl Fn(&V, &App) -> bool + 'static,
        editor: impl FnOnce(String, Div) -> E,
        action: impl Fn(&mut V, NumberEdit, &mut Context<V>) + 'static,
        host: &Entity<V>, window: &mut Window, cx: &mut App,
    ) -> Stateful<Div> {
        let ui = crate::theme::Theme::get(cx).ui;
        let Self { id, width, height, unit, at_min, at_max, focused, dark, activation } = self;
        let press = matches!(activation, NumberActivation::Press);
        let prefix = if press { format!("dlg-{id}") } else { id.to_owned() };
        let hover = hovered.filter(|(key, _)| *key == id).map(|(_, part)| part);
        let colors = number_stepper_colors(ui, dark, focused, hover.is_some());
        let (before, after, selected) = parts;
        let text = format!("{before}{after}");
        let value = render_number_value(before, after, selected, focused && caret, colors.text,
            to_hsla(ui.caret), to_hsla(ui.control_focus));
        let value = editor(text, value);
        let action = Rc::new(action);
        // The rail brightens while the field is focused or hovered;
        // at a limit (min/max) — and whenever neither — it keeps the
        // plain hover shade.
        let rail_bg = if dark {
            gpui::transparent_black()
        } else if (focused || hover.is_some()) && !at_min && !at_max {
            to_hsla(ui.control_bg)
        } else {
            to_hsla(ui.control_hover)
        };
        let mut rail = number_stepper(if dark { 16.0 } else if press { 17.0 } else { 18.0 },
            colors.line, rail_bg);
        for (part, suffix, icon, limit, sign) in [
            (NumberPart::Up, "up", IconName::StepperUp, at_max, 1),
            (NumberPart::Down, "dn", IconName::StepperDown, at_min, -1),
        ] {
            if part == NumberPart::Down { rail = rail.child(div().w_full().h(px(1.0)).bg(colors.line)); }
            let hot = hover == Some(part) && !limit;
            let ink = number_stepper_arrow_color(ui, dark, limit, focused, hover.is_some(), hot);
            let cb = action.clone();
            let focus = focus.clone();
            let button = number_step(SharedString::from(format!("{prefix}-{suffix}")))
                .when(!press && hot, |b| b.bg(colors.button_hover_background))
                .when(!press && limit, |b| b.cursor_default())
                .when(!limit, |b| {
                    let b = b.cursor_pointer().hover(move |s| s.bg(colors.button_hover_background))
                        .on_hover(window.listener_for(host, move |v, inside: &bool, _, cx| {
                            let state = hover_state(v);
                            if *inside || press || *state == Some((id, part)) {
                                *state = Some((id, if *inside { part } else { NumberPart::Box }));
                                cx.notify();
                            }
                        }));
                    if press {
                        b.on_mouse_down(MouseButton::Left, window.listener_for(host, move |v, ev: &gpui::MouseDownEvent, w, cx| {
                            w.focus(&focus, cx);
                            cb(v, NumberEdit::Step(sign * if ev.modifiers.shift { 10 } else { 1 }), cx);
                            cx.stop_propagation();
                        }))
                    } else {
                        b.on_click(window.listener_for(host, move |v, ev: &gpui::ClickEvent, w, cx| {
                            w.focus(&focus, cx);
                            cb(v, NumberEdit::Step(sign * if ev.modifiers().shift { 10 } else { 1 }), cx);
                        }))
                    }
                }).child(tinted_icon(icon, 9.0, to_hsla(ink)));
            rail = rail.child(match activation {
                NumberActivation::Press => button,
                NumberActivation::Click { increase_tip, decrease_tip } => with_tooltip(button,
                    if sign > 0 { increase_tip } else { decrease_tip }),
            });
        }
        let cb = action.clone();
        let field_focus = focus.clone();
        let field = div()
            .id(SharedString::from(format!("{prefix}-box")))
            .w(px(width))
            .h(px(height))
            .bg(colors.background)
            .text_color(colors.text)
            .border_1()
            .border_color(if focused || hover.is_some() { colors.focus } else { colors.line })
            .hover(move |s| s.border_color(colors.focus).bg(colors.hover_background))
            .flex()
            .items_stretch()
            .relative()
            .when(!press, |el| el.row_center())
            .on_hover(window.listener_for(host, move |v, inside: &bool, _, cx| {
                let state = hover_state(v);
                if *inside != state.is_some_and(|(key, _)| key == id) {
                    *state = inside.then_some((id, NumberPart::Box));
                    cx.notify();
                }
            }));
        let field = if press {
            field.on_click(window.listener_for(host, move |v, _, w, cx| { w.focus(&field_focus, cx); cb(v, NumberEdit::Focus, cx); }))
        } else {
            field.on_mouse_down(MouseButton::Left, window.listener_for(host, move |v, _, w, cx| {
                w.focus(&field_focus, cx); cb(v, NumberEdit::Focus, cx); cx.stop_propagation();
            }))
        };
        field.on_scroll(window.listener_for(host, move |v, ev: &ScrollEvent, w: &mut Window, cx| {
            if !is_editing(v, cx) || !focus.is_focused(w) || !w.is_window_active() { return; }
            let raw = match ev.delta {
                ScrollDelta::Lines(p) => p.y,
                ScrollDelta::Pixels(p) => p.y / px(if press { 18.0 } else { 16.0 }),
            };
            if raw.abs() >= 0.05 {
                let delta = if !press && ((raw > 0.0 && at_max) || (raw < 0.0 && at_min)) { 0 }
                    else { (if raw > 0.0 { 1 } else { -1 }) * if ev.modifiers.shift { 10 } else { 1 } };
                action(v, NumberEdit::Step(delta), cx);
            } else if !press { return; }
            cx.stop_propagation();
        })).child(number_value_area()
            .child(h_stack().flex_1().h_full().overflow_hidden().justify_end().child(value))
            .when_some(unit, |el, unit| el.child(div().ui_text(11.0, ui.muted).child(unit))))
            .child(rail)
    }

    /// Convenience for hosts whose text lives in a [`TextInput`]
    /// entity (the usual form pattern): the entity paints its own
    /// text, caret and IME handling — right-aligned when the editor
    /// is built with `TextInput::align_right` — while this method
    /// supplies the frame, stepper rail and pointer stepping around
    /// it. `action` receives the same `NumberEdit` events as
    /// [`Self::render`]; scroll stepping is gated on the editor's
    /// focus handle.
    #[allow(clippy::too_many_arguments)]
    pub fn render_entity<V: 'static>(
        self,
        editor: &Entity<TextInput>,
        hovered: NumberHover,
        hover_state: fn(&mut V) -> &mut NumberHover,
        action: impl Fn(&mut V, NumberEdit, &mut Context<V>) + 'static,
        host: &Entity<V>,
        window: &mut Window,
        cx: &mut App,
    ) -> Stateful<Div> {
        let focus = editor.read(cx).focus_handle(cx);
        let text = editor.read(cx).text().to_owned();
        let painted = editor.clone();
        self.render(
            (String::new(), text, None),
            false,
            focus,
            hovered,
            hover_state,
            |_, _| true,
            move |_, _| painted,
            action,
            host,
            window,
            cx,
        )
    }
}

/// Flexible numeric value area inside a number field.
fn number_value_area() -> gpui::Div {
    h_stack()
        .flex_1()
        .h_full()
        .px(px(crate::theme::INPUT_INSET))
        .justify_between()
        .text_size(crate::typography::ui_text_size(12.0))
}
/// Bordered vertical rail for increment and decrement controls.
fn number_stepper(width: f32, line: Hsla, bg: Hsla) -> gpui::Div {
    div()
        .w(px(width))
        .flex_shrink_0()
        .h_full()
        .border_l_1()
        .border_color(line)
        .bg(bg)
        .column_stack()
}
/// Palette for a TermX number stepper box, shared by main view and dialog inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
struct NumberStepperColors {
    line: Hsla,
    focus: Hsla,
    background: Hsla,
    hover_background: Hsla,
    button_hover_background: Hsla,
    text: Hsla,
}

/// Resolve the stepper palette for the active theme and interaction state.
#[must_use]
fn number_stepper_colors(
    ui: UiTokens,
    dark: bool,
    focused: bool,
    box_hovered: bool,
) -> NumberStepperColors {
    NumberStepperColors {
        line: to_hsla(if dark {
            ui.control_line
        } else {
            ui.footer_panel_field_line
        }),
        focus: to_hsla(ui.control_focus),
        background: to_hsla(if focused || box_hovered {
            ui.control_hover
        } else {
            ui.control_bg
        }),
        hover_background: to_hsla(ui.control_hover),
        button_hover_background: to_hsla(if dark {
            ui.menu_hover
        } else {
            ui.stepper_hover_bg
        }),
        text: to_hsla(if dark { ui.control_text } else { ui.ink }),
    }
}

/// Resolve the stepper arrow color for the active theme and interaction state.
#[must_use]
fn number_stepper_arrow_color(
    ui: UiTokens,
    dark: bool,
    at_limit: bool,
    focused: bool,
    box_hovered: bool,
    button_hovered: bool,
) -> ColorRgba {
    // Unhovered, unfocused arrows keep the normal colours and
    // at-limit arrows the faint disabled ones; the focused or
    // hovered (not at-limit) state brightens to the strong stepper
    // ink so the arrows stand out against the field.
    if dark {
        if at_limit {
            ui.muted.with_alpha(89)
        } else if button_hovered || focused || box_hovered {
            ui.ink
        } else {
            ui.muted
        }
    } else if at_limit {
        ui.stepper_disabled
    } else if button_hovered {
        ui.ink
    } else if focused || box_hovered {
        ui.stepper_focus
    } else {
        ui.stepper_normal
    }
}

/// Paint a numeric value with its caret at the boundary between `before` and
/// `after`, keeping fractional glyph rounding stable.
fn render_number_value(
    before: String,
    after: String,
    selection: Option<(usize, usize)>,
    caret_visible: bool,
    text_color: Hsla,
    caret_color: Hsla,
    selection_color: Hsla,
) -> gpui::Div {
    let cursor = before.len();
    render_form_text(
        format!("{before}{after}"),
        cursor,
        selection,
        caret_visible,
        text_color,
        caret_color,
        selection_color,
    )
    .pr(px(FORM_CARET_WIDTH))
}

/// A single flexible stepper action slot; the caller supplies icon and action.
fn number_step(id: impl Into<ElementId>) -> gpui::Stateful<gpui::Div> {
    h_stack()
        .id(id)
        .flex_1()
        .w_full()
        .justify_center()
}

#[cfg(test)]
mod number_stepper_tests {
    use super::*;
    use term_theme::{Theme, ThemeMode};

    #[test]
    fn stepper_palette_and_arrow_colors_follow_theme_tokens() {
        for mode in ThemeMode::ALL {
            let ui = Theme::for_mode(mode).ui;
            let colors = number_stepper_colors(ui, false, false, false);
            assert_eq!(colors.line, to_hsla(ui.footer_panel_field_line));
            assert_eq!(colors.focus, to_hsla(ui.control_focus));
            assert_eq!(colors.background, to_hsla(ui.control_bg));
            assert_eq!(colors.hover_background, to_hsla(ui.control_hover));
            assert_eq!(colors.button_hover_background, to_hsla(ui.stepper_hover_bg));
            assert_eq!(colors.text, to_hsla(ui.ink));

            let dark = number_stepper_colors(ui, true, true, false);
            assert_eq!(dark.line, to_hsla(ui.control_line));
            assert_eq!(dark.background, to_hsla(ui.control_hover));
            assert_eq!(dark.button_hover_background, to_hsla(ui.menu_hover));
            assert_eq!(dark.text, to_hsla(ui.control_text));
        }
    }

    #[test]
    fn stepper_arrows_distinguish_disabled_normal_focus_and_hover() {
        let ui = Theme::for_mode(ThemeMode::Dark).ui;
        let disabled = number_stepper_arrow_color(ui, false, true, true, true, true);
        let normal = number_stepper_arrow_color(ui, false, false, false, false, false);
        let focused = number_stepper_arrow_color(ui, false, false, true, false, false);
        let box_hov = number_stepper_arrow_color(ui, false, false, false, true, false);
        let btn_hov = number_stepper_arrow_color(ui, false, false, true, true, true);
        assert_eq!(disabled, ui.stepper_disabled);
        assert_eq!(normal, ui.stepper_normal);
        assert_eq!(focused, ui.stepper_focus);
        assert_eq!(box_hov, ui.stepper_focus);
        assert_eq!(btn_hov, ui.ink);

        assert_eq!(
            number_stepper_arrow_color(ui, true, true, false, false, false),
            ui.muted.with_alpha(89)
        );
        assert_eq!(
            number_stepper_arrow_color(ui, true, false, false, false, true),
            ui.ink
        );
        assert_eq!(
            number_stepper_arrow_color(ui, true, false, false, false, false),
            ui.muted
        );
        assert_eq!(
            number_stepper_arrow_color(ui, true, false, true, false, false),
            ui.ink
        );
        assert_eq!(
            number_stepper_arrow_color(ui, true, false, false, true, false),
            ui.ink
        );
    }

}
