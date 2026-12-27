//! Explorer filter input and inline dialog name.
//!
//! The generic key pipeline lives in `term_ui::event` ([`TextFieldHost`]):
//! the guard, the editing tail and the IME commit are provided there. This
//! module only maps the active field onto the editor and intercepts the
//! business keys (dialog cancel/submit, filter escape).
use crate::{ActiveField, Panel};
use gpui::{Context, Keystroke, Window};
use std::ops::Range;
use term_ui::ImeTextField;
use term_ui::TextField;
use term_ui::event::{Outcome, TextFieldHost};

impl Panel {
    pub(crate) fn field_text(&self) -> Option<&str> {
        match self.active_field {
            ActiveField::Filter => Some(self.state.filter.as_str()),
            ActiveField::DialogName => Some(self.state.name_draft.as_str()),
            ActiveField::None => None,
        }
    }

    #[must_use]
    pub fn edit_selection(&self, field: ActiveField, text: &str) -> (usize, usize) {
        match field {
            ActiveField::Filter => self.state.filter.selection_for(text),
            ActiveField::DialogName => self.state.name_draft.selection_for(text),
            ActiveField::None => (text.len(), text.len()),
        }
    }

    pub(crate) fn active_selection(&self, text: &str) -> (usize, usize) {
        self.edit_selection(self.active_field, text)
    }
}

impl TextFieldHost for Panel {
    fn registrar_mut(&mut self) -> &mut term_ui::event::EventRegistrar {
        &mut self.events
    }

    fn active_text_field(&mut self) -> Option<TextField<'_>> {
        match self.active_field {
            ActiveField::Filter => Some(self.state.filter.engine()),
            ActiveField::DialogName => Some(self.state.name_draft.engine()),
            ActiveField::None => None,
        }
    }

    fn text_field_focused(&self) -> bool {
        self.active_field != ActiveField::None
    }

    fn restart_caret(&mut self) {
        self.reset_caret();
    }

    fn business_text_key(
        &mut self,
        ks: &Keystroke,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Outcome> {
        if self.state.dialog.is_some() {
            if term_ui::event::is_escape_key(ks) {
                self.cancel_dialog(window, cx);
                cx.stop_propagation();
            } else if term_ui::event::is_enter_key(ks) {
                self.submit_dialog(window, cx);
                cx.stop_propagation();
            } else if self.active_field == ActiveField::DialogName {
                return None;
            }
            return Some(Outcome::Handled);
        }
        if self.active_field == ActiveField::Filter && term_ui::event::is_escape_key(ks) {
            self.active_field = ActiveField::None;
            self.state.filter.clear_marked();
            self.host.focus_terminal(window, &mut *cx);
            cx.notify();
            return Some(Outcome::Handled);
        }
        None
    }
}

impl ImeTextField for Panel {
    fn ime_text(&self) -> Option<&str> {
        self.field_text()
    }

    fn ime_selection(&self, text: &str) -> (usize, usize) {
        self.active_selection(text)
    }

    fn ime_marked_range(&self) -> Option<Range<usize>> {
        match self.active_field {
            ActiveField::Filter => self.state.filter.marked().clone(),
            ActiveField::DialogName => self.state.name_draft.marked().clone(),
            ActiveField::None => None,
        }
    }

    fn ime_unmark(&mut self) {
        match self.active_field {
            ActiveField::Filter => self.state.filter.clear_marked(),
            ActiveField::DialogName => self.state.name_draft.clear_marked(),
            ActiveField::None => {}
        }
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
}

term_ui::impl_ime_text_input!(Panel);
