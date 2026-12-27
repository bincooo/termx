//! Files panel inputs (path, search, operation).
//!
//! The generic key pipeline lives in `term_ui::event` ([`TextFieldHost`]):
//! the guard, the editing tail and the IME commit are provided there. This
//! module only maps the active field onto the editor and intercepts the
//! business keys (operation cancel/submit, path navigation, filer
//! shortcuts).
use crate::Panel;
use crate::state::{FilerOperation, FilesField};
use crate::view::FilerAction;
use gpui::{Context, Keystroke, Window};
use std::ops::Range;
use term_ui::ImeTextField;
use term_ui::TextField;
use term_ui::event::{Outcome, TextFieldHost};

impl Panel {
    pub(crate) fn field_text(&self) -> Option<&str> {
        match self.active_field {
            FilesField::Path => Some(self.state.path_draft.text()),
            FilesField::Search => Some(self.state.filer.search_query.as_str()),
            FilesField::Operation => Some(self.state.operation_text.text()),
            FilesField::None => None,
        }
    }

    /// The resident text field backing `field` (the search instance holds
    /// only selection state; its text is the domain search query).
    pub(crate) fn field_instance(&self, field: FilesField) -> &TextField<'static> {
        match field {
            FilesField::Path => &self.state.path_draft,
            FilesField::Search => &self.search_field,
            FilesField::Operation => &self.state.operation_text,
            FilesField::None => &self.search_field,
        }
    }

    pub(crate) fn field_instance_mut(
        &mut self,
        field: FilesField,
    ) -> &mut TextField<'static> {
        match field {
            FilesField::Path => &mut self.state.path_draft,
            FilesField::Search => &mut self.search_field,
            FilesField::Operation => &mut self.state.operation_text,
            FilesField::None => &mut self.search_field,
        }
    }

    pub(crate) fn clear_all_field_marks(&mut self) {
        self.state.path_draft.clear_marked();
        self.search_field.clear_marked();
        self.state.operation_text.clear_marked();
    }

    #[must_use]
    pub fn edit_selection(&self, field: FilesField, text: &str) -> (usize, usize) {
        match field {
            FilesField::None => (text.len(), text.len()),
            _ => self.field_instance(field).selection_for(text),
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
            FilesField::Path => Some(self.state.path_draft.engine()),
            FilesField::Search => Some(
                self.search_field
                    .engine_with_text(&mut self.state.filer.search_query),
            ),
            FilesField::Operation => Some(self.state.operation_text.engine()),
            FilesField::None => None,
        }
    }

    fn text_field_focused(&self) -> bool {
        self.active_field != FilesField::None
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
        if self.state.operation.is_some() {
            if term_ui::event::is_escape_key(ks) {
                self.state.cancel_operation();
                self.active_field = FilesField::None;
                self.state.operation_text.clear_marked();
                cx.stop_propagation();
                cx.notify();
            } else if term_ui::event::is_enter_key(ks) {
                self.submit_filer_operation(cx);
                cx.stop_propagation();
            } else if self.active_field == FilesField::Operation {
                return None;
            }
            return Some(Outcome::Handled);
        }
        if self.active_field == FilesField::Path {
            if term_ui::event::is_enter_key(ks) {
                let remote = self.filer_is_remote(&*cx);
                if self.host.source(&*cx).is_ssh || remote {
                    let path = self.state.path_draft.clone();
                    self.active_field = FilesField::None;
                    self.state.path_draft.clear_marked();
                    self.request_remote_filer(path, cx);
                    cx.stop_propagation();
                    cx.notify();
                    return Some(Outcome::Handled);
                }
                if !self.local_filer_allowed(&*cx) {
                    self.active_field = FilesField::None;
                    self.host.set_status(
                        &mut *cx,
                        term_i18n::i18n("Switch to a local terminal to access local files.")
                            .to_string(),
                    );
                    cx.stop_propagation();
                    cx.notify();
                    return Some(Outcome::Handled);
                }
                let path = self.state.path_draft.clone();
                self.local_navigate(path);
                self.active_field = FilesField::None;
                self.state.path_draft.clear_marked();
                cx.stop_propagation();
                cx.notify();
                return Some(Outcome::Handled);
            }
            if term_ui::event::is_escape_key(ks) {
                self.active_field = FilesField::None;
                self.state.path_draft.clear_marked();
                self.host.focus_active_terminal(window, &mut *cx);
                cx.stop_propagation();
                cx.notify();
                return Some(Outcome::Handled);
            }
            return None;
        }
        if self.active_field == FilesField::Search {
            if term_ui::event::is_escape_key(ks) {
                self.apply_filer_action(FilerAction::CloseSearch, cx);
                self.search_field.clear_marked();
                self.host.focus_active_terminal(window, &mut *cx);
                cx.stop_propagation();
                cx.notify();
                return Some(Outcome::Handled);
            }
            return None;
        }
        if self.active_field == FilesField::None
            && self.local_filer_allowed(&*cx)
            && !self.host.has_open_popover(&*cx)
        {
            if ks.key == "f5" {
                self.refresh_filer(cx);
                cx.stop_propagation();
                return Some(Outcome::Handled);
            }
            if term_ui::event::is_enter_key(ks) && self.state.filer.selected_path.is_some() {
                self.open_filer_selection(cx);
                cx.stop_propagation();
                return Some(Outcome::Handled);
            }
        }
        if self.active_field == FilesField::None
            && self.local_filer_allowed(&*cx)
            && self.state.filer.selected_path.is_some()
        {
            if term_ui::event::is_up_key(ks) || term_ui::event::is_down_key(ks) {
                let direction = if term_ui::event::is_up_key(ks) { -1 } else { 1 };
                self.state
                    .filer
                    .move_selection(direction, ks.modifiers.shift);
                if let Some(path) = &self.state.filer.selected_path {
                    if let Some(index) = self
                        .state
                        .filer
                        .visible_entries()
                        .iter()
                        .take(250)
                        .position(|entry| &entry.path == path)
                    {
                        self.scroll_v.scroll_to_item(index);
                    }
                }
                cx.stop_propagation();
                cx.notify();
                return Some(Outcome::Handled);
            }
            if ks.key == "f2" {
                self.begin_filer_operation(FilerOperation::Rename, window, cx);
                cx.stop_propagation();
                return Some(Outcome::Handled);
            }
            if term_ui::event::is_delete_key(ks) {
                self.begin_filer_operation(FilerOperation::Delete, window, cx);
                cx.stop_propagation();
                return Some(Outcome::Handled);
            }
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
            FilesField::None => None,
            field => self.field_instance(field).marked().clone(),
        }
    }

    fn ime_unmark(&mut self) {
        match self.active_field {
            FilesField::None => {}
            field => self.field_instance_mut(field).clear_marked(),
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
        self.ime_replace_ungated(
            self.ime_marked_range(),
            range,
            replacement,
            mark,
            new_selection,
            cx,
        );
    }
}

term_ui::impl_ime_text_input!(Panel);
