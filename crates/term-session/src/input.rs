//! Session list filter.
//!
//! The generic key pipeline lives in `term_ui::event` ([`TextFieldHost`]):
//! the guard, the editing tail and the IME commit are provided there. This
//! module only maps the filter field onto the editor and intercepts Escape
//! as a business action.
use crate::Panel;
use gpui::{Context, Keystroke, Window};
use std::ops::Range;
use term_ui::ImeTextField;
use term_ui::TextField;
use term_ui::event::{Outcome, TextFieldHost};

impl Panel {
    #[must_use]
    pub fn edit_selection(&self, text: &str) -> (usize, usize) {
        self.state.filter.selection_for(text)
    }
}

impl TextFieldHost for Panel {
    fn registrar_mut(&mut self) -> &mut term_ui::event::EventRegistrar {
        &mut self.events
    }

    fn active_text_field(&mut self) -> Option<TextField<'_>> {
        if !self.filter_focused {
            return None;
        }
        Some(self.state.filter.engine())
    }

    fn text_field_focused(&self) -> bool {
        self.filter_focused
    }

    fn restart_caret(&mut self) {
        self.reset_caret();
    }

    fn business_text_key(
        &mut self,
        ks: &Keystroke,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Outcome> {
        if !self.filter_focused || !term_ui::event::is_escape_key(ks) {
            return None;
        }
        self.filter_focused = false;
        self.state.filter.clear_marked();
        self.host.close_popovers(&mut *cx);
        cx.notify();
        Some(Outcome::Handled)
    }
}

impl ImeTextField for Panel {
    fn ime_text(&self) -> Option<&str> {
        Some(self.state.filter.text())
    }

    fn ime_selection(&self, text: &str) -> (usize, usize) {
        self.state.filter.selection_for(text)
    }

    fn ime_marked_range(&self) -> Option<Range<usize>> {
        self.state.filter.marked().clone()
    }

    fn ime_unmark(&mut self) {
        self.state.filter.clear_marked();
    }

    fn ime_replace(
        &mut self,
        range: Option<Range<usize>>,
        replacement: &str,
        mark: bool,
        new_selection: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        self.ime_replace_ungated(
            self.state.filter.marked().clone(),
            range,
            replacement,
            mark,
            new_selection,
            cx,
        );
    }
}

term_ui::impl_ime_text_input!(Panel);
