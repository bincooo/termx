//! Sender editor and number fields.
//!
//! The generic key pipeline lives in `term_ui::event` ([`TextFieldHost`]):
//! the guard, the (multi-line) editing tail and the IME commit are
//! provided there. This module only maps the editor buffer onto the
//! generic editor and intercepts the business keys (run stop, dispatch,
//! number stepping).
use crate::{ActiveField, NumberField, Panel};
use gpui::{Bounds, Context, Keystroke, Pixels, Window, point, px};
use std::ops::Range;
use term_i18n::i18n;
use term_ui::ImeTextField;
use term_ui::TextField;
use term_ui::event::{Outcome, TextFieldHost};

impl Panel {
    pub(crate) fn editor_selection(&self, text: &str) -> (usize, usize) {
        if self.active_field != ActiveField::Editor {
            return (text.len(), text.len());
        }
        self.edit_selection(text)
    }

    pub(crate) fn handle_number_key(
        &mut self,
        field: NumberField,
        key: &gpui::Keystroke,
        pasted: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.start_number_edit(field, cx);
        let decimal = field == NumberField::Interval
            && self.state.granularity == crate::SendGranularity::Line;
        let action = {
            let Some(draft) = self.number_fields.get_mut(&field) else {
                return;
            };
            draft.apply_key(key, pasted.as_deref(), decimal, &mut *cx)
        };
        match action {
            term_ui::NumberKeyAction::Commit => {
                self.commit_number_edit(cx);
                self.active_field = ActiveField::None;
                cx.notify();
                return;
            }
            term_ui::NumberKeyAction::Step(delta) => {
                self.commit_number_edit(cx);
                match field {
                    NumberField::Count => self.state.step_repeat(delta),
                    NumberField::Interval => self.state.step_interval(delta),
                }
                self.start_number_edit(field, cx);
            }
            term_ui::NumberKeyAction::Edited => {}
        }
        self.reset_caret();
        cx.notify();
    }
}

impl TextFieldHost for Panel {
    fn registrar_mut(&mut self) -> &mut term_ui::event::EventRegistrar {
        &mut self.events
    }

    /// Maps the editor buffer onto the generic text editor (only while the
    /// editor field is active; number fields are business-handled).
    fn active_text_field(&mut self) -> Option<TextField<'_>> {
        match self.active_field {
            ActiveField::Editor => {
                // `state.buffer` resolves through `DerefMut`, borrowing all
                // of `state` and conflicting with `state.cursor`; destructure
                // and borrow the real fields (`panel.buffer`, `cursor`)
                // disjointly instead.
                let Self {
                    state,
                    editor_field,
                    ..
                } = self;
                Some(
                    editor_field
                        .engine_with_text_and_cursor(&mut state.panel.buffer, &mut state.cursor),
                )
            }
            _ => None,
        }
    }

    fn text_field_focused(&self) -> bool {
        self.active_field != ActiveField::None
    }

    fn restart_caret(&mut self) {
        self.reset_caret();
    }

    fn multiline_text_editor(&self) -> bool {
        true
    }

    fn business_text_key(
        &mut self,
        ks: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Outcome> {
        if term_ui::event::is_escape_key(ks) {
            if self.active_field == ActiveField::Editor && self.state.is_running {
                self.state.stop_run();
                self.state.run_id = None;
                self.host.set_status(
                    cx,
                    i18n("Sender stopped; remaining input was cancelled.").to_string(),
                );
                cx.stop_propagation();
                cx.notify();
                return Some(Outcome::Handled);
            }
            if self.active_field != ActiveField::None {
                self.commit_number_edit(cx);
                self.active_field = ActiveField::None;
                self.active_value = None;
                self.editor_field.clear_marked();
                self.host.close_popovers(cx);
                self.host.focus_terminal(window, cx);
                cx.notify();
            }
            return Some(Outcome::Handled);
        }
        // Value-control redo/undo (focused value field, no text activity).
        if term_ui::event::is_redo_key(ks)
            && self.active_field == ActiveField::None
            && self.redo_active_value(cx)
        {
            cx.stop_propagation();
            return Some(Outcome::Handled);
        }
        if term_ui::event::is_undo_key(ks)
            && self.active_field == ActiveField::None
            && self.undo_active_value(cx)
        {
            cx.stop_propagation();
            return Some(Outcome::Handled);
        }
        match self.active_field {
            ActiveField::Editor => {
                // Ctrl+Enter only (not Return): this is the editor's send
                // shortcut, a deliberate difference from is_enter_key.
                if ks.modifiers.control && ks.key == "enter" {
                    self.reset_caret();
                    self.dispatch(cx);
                    Some(Outcome::Handled)
                } else {
                    None
                }
            }
            ActiveField::Number(field) => {
                let clip_paste = if (ks.modifiers.control || ks.modifiers.platform)
                    && ks.key.eq_ignore_ascii_case("v")
                {
                    cx.read_from_clipboard().and_then(|it| it.text())
                } else {
                    None
                };
                self.handle_number_key(field, ks, clip_paste, cx);
                cx.stop_propagation();
                Some(Outcome::Handled)
            }
            ActiveField::None => None,
        }
    }
}

impl ImeTextField for Panel {
    fn ime_text(&self) -> Option<&str> {
        match self.active_field {
            ActiveField::Editor => Some(self.state.buffer.as_str()),
            _ => None,
        }
    }

    fn ime_selection(&self, text: &str) -> (usize, usize) {
        // Gated variant of the generic selection: outside the editor the
        // IME reports the end of the buffer (see `editor_selection`).
        self.editor_selection(text)
    }

    fn ime_marked_range(&self) -> Option<Range<usize>> {
        (self.active_field == ActiveField::Editor)
            .then(|| self.editor_field.marked().clone())
            .flatten()
    }

    fn ime_unmark(&mut self) {
        self.editor_field.clear_marked();
    }

    fn ime_replace(
        &mut self,
        range: Option<Range<usize>>,
        replacement: &str,
        mark: bool,
        new_selection: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let marked = self.ime_marked_range();
        self.ime_replace_ungated(marked, range, replacement, mark, new_selection, cx);
    }

    fn ime_caret_bounds(&self, before: &str, element: Bounds<Pixels>) -> Bounds<Pixels> {
        let line = before.rsplit('\n').next().unwrap_or("");
        let row = before.bytes().filter(|b| *b == b'\n').count() as f32;
        let scroll = self.scroll_handle.offset();
        term_ui::clamped_caret_bounds(
            element,
            point(
                px(44.0 + term_ui::estimated_text_width(line)) + scroll.x,
                px(4.0 + row * 20.0) + scroll.y,
            ),
            px(20.0),
        )
    }
}

term_ui::impl_ime_text_input!(Panel);
