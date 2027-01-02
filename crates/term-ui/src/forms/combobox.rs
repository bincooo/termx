//! Editable combo box: a text field that filters a choice list as you
//! type and picks on Enter or click. Adapted from Ely's `Combobox`
//! (`ely-core` `forms/combobox.rs`) to term-ui: picking writes the
//! choice's *value* into the host's [`TextInput`] (term-ui editors hold
//! values, e.g. an empty TERM means the default), text is always free
//! (any typed text is kept on blur — Ely's restoring non-free mode is
//! dropped), and the list opens while the editor is focused, filters
//! by the current text, and closes on pick or Escape.
use std::rc::Rc;

use super::select::{Choice, Picker, SelectPick, measure_anchor, select_popup, step_choice};
use super::{Input, TextInput};
use crate::primitives::{IconName, tinted_icon};
use crate::theme::{Theme, to_hsla};
use gpui::prelude::FluentBuilder;
use gpui::{
    App, ElementId, Entity, Focusable, InteractiveElement, IntoElement, ParentElement, RenderOnce,
    SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

/// Rows whose label or value holds `query` (case-insensitive); all rows
/// for an empty query (Ely's `matching`).
fn matching_choices(choices: &[Choice], query: &str) -> Vec<Choice> {
    let query = query.trim().to_lowercase();
    if query.is_empty() {
        return choices.to_vec();
    }
    choices
        .iter()
        .filter(|choice| {
            choice.label.to_lowercase().contains(&query)
                || choice.value.to_lowercase().contains(&query)
        })
        .cloned()
        .collect()
}

/// The enabled row `text` names exactly (value or label), else the
/// first enabled row.
fn best_index(rows: &[Choice], text: &str) -> usize {
    rows.iter()
        .position(|choice| {
            !choice.disabled && (&*choice.value == text || &*choice.label == text)
        })
        .or_else(|| rows.iter().position(|choice| !choice.disabled))
        .unwrap_or(0)
}

/// A text field over `choices` that suggests matches as you type.
/// Picking a row writes its value into the editor and runs `on_change`
/// with it; typed free text is kept as-is.
#[derive(gpui::IntoElement)]
pub struct Combobox {
    id: ElementId,
    editor: Entity<TextInput>,
    choices: Vec<Choice>,
    placeholder: Option<SharedString>,
    on_change: Option<Rc<dyn Fn(&SharedString, &mut Window, &mut App)>>,
}

impl Combobox {
    /// A combo under `id` typing into `editor` and suggesting `choices`.
    pub fn new(
        id: impl Into<ElementId>,
        editor: &Entity<TextInput>,
        choices: impl IntoIterator<Item = Choice>,
    ) -> Self {
        Self {
            id: id.into(),
            editor: editor.clone(),
            choices: choices.into_iter().collect(),
            placeholder: None,
            on_change: None,
        }
    }

    /// What the editor shows while empty and unfocused.
    pub fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = Some(text.into());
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

impl RenderOnce for Combobox {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            editor,
            choices,
            placeholder,
            on_change,
        } = self;
        let ui = Theme::get(cx).ui;
        let picker =
            window.use_keyed_state((id.clone(), "picker"), cx, |_, _| Picker::default());
        let focused = editor.read(cx).focus_handle(cx).is_focused(window);
        let text = editor.read(cx).text().to_owned();
        // An exact value shows every row again, so another pick is one
        // click away (Ely's given/selected rule).
        let query_empty = text.is_empty() || choices.iter().any(|c| &*c.value == text.as_str());
        let rows = Rc::new(if query_empty {
            choices.clone()
        } else {
            matching_choices(&choices, &text)
        });
        let best = best_index(&rows, &text);
        let (mut dismissed, last, mut highlighted, anchor, scroll) = {
            let picker = picker.read(cx);
            (
                picker.dismissed,
                picker.last.clone(),
                picker.highlighted,
                picker.anchor,
                picker.scroll.clone(),
            )
        };
        if text != last {
            dismissed = false;
            highlighted = best;
        }
        if !focused {
            dismissed = false;
        }
        if !rows.is_empty() && highlighted >= rows.len() {
            highlighted = best;
        }
        let open = focused && !dismissed && !rows.is_empty();
        picker.update(cx, |picker, _| {
            picker.dismissed = dismissed;
            picker.last = text.clone();
            picker.highlighted = highlighted;
            picker.open = open;
        });
        let reveal = Picker::reveal(&picker, open, highlighted, cx);
        let pick: SelectPick = {
            let (picker, rows, editor, on_change) = (
                picker.clone(),
                rows.clone(),
                editor.clone(),
                on_change,
            );
            Rc::new(move |ix, window, cx| {
                let choice = &rows[ix];
                if choice.disabled {
                    return;
                }
                editor.update(cx, |editor, cx| editor.set_text(&choice.value, cx));
                picker.update(cx, |picker, cx| {
                    picker.dismissed = true;
                    picker.last = choice.value.to_string();
                    picker.highlighted = ix;
                    cx.notify();
                });
                if let Some(handler) = &on_change {
                    handler(&choice.value, window, cx);
                }
            })
        };
        let checked: Vec<SharedString> = choices
            .iter()
            .any(|c| &*c.value == text.as_str())
            .then(|| vec![SharedString::from(text.clone())])
            .unwrap_or_default();
        let chevron = {
            let (picker, editor) = (picker.clone(), editor.clone());
            let (is_open, id_for_chevron) = (open, id.clone());
            div()
                .id((id_for_chevron, "chevron"))
                .w(px(24.0))
                .h_full()
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|style| style.bg(to_hsla(ui.control_hover)))
                .on_click(move |_, window, cx| {
                    if picker.read(cx).open {
                        picker.update(cx, |picker, cx| {
                            picker.dismissed = true;
                            cx.notify();
                        });
                    } else {
                        window.focus(&editor.read(cx).focus_handle(cx), cx);
                        picker.update(cx, |picker, cx| {
                            picker.dismissed = false;
                            cx.notify();
                        });
                    }
                })
                .child(tinted_icon(
                    if is_open {
                        IconName::ChevronUp
                    } else {
                        IconName::ChevronDown
                    },
                    13.0,
                    to_hsla(ui.muted),
                ))
        };
        let input = Input::new(id.clone(), &editor).suffix(chevron).w_full();
        let input = match placeholder {
            Some(text) => input.placeholder(text),
            None => input,
        };
        let (keys_picker, keyed_rows, keyed_pick) = (picker.clone(), rows.clone(), pick.clone());
        div()
            .id(id.clone())
            .relative()
            .w_full()
            .on_key_down(move |event, window, cx| {
                let key = event.keystroke.key.as_str();
                let at = keys_picker.read(cx).highlighted;
                let is_open = keys_picker.read(cx).open;
                match key {
                    "down" | "arrowdown" | "up" | "arrowup" => {
                        cx.stop_propagation();
                        if is_open {
                            let by = if key == "down" || key == "arrowdown" {
                                1
                            } else {
                                -1
                            };
                            Picker::show(
                                &keys_picker,
                                true,
                                step_choice(&keyed_rows, at, by),
                                cx,
                            );
                        } else {
                            keys_picker.update(cx, |picker, cx| {
                                picker.dismissed = false;
                                cx.notify();
                            });
                        }
                    }
                    "enter" if is_open => {
                        cx.stop_propagation();
                        keyed_pick(at, window, cx);
                    }
                    "escape" if is_open => {
                        cx.stop_propagation();
                        keys_picker.update(cx, |picker, cx| {
                            picker.dismissed = true;
                            cx.notify();
                        });
                    }
                    _ => {}
                }
            })
            .child(input)
            .child(measure_anchor(picker.clone()))
            .when(open, |root| {
                root.child(select_popup(
                    &id,
                    anchor,
                    &rows,
                    highlighted,
                    &checked,
                    pick.clone(),
                    None,
                    &scroll,
                    reveal,
                    window,
                    cx,
                ))
            })
    }
}
