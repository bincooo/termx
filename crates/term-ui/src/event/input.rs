//! Generic text-input key pipeline: the `TextFieldHost` interface panels
//! implement to receive key events through their registrar.
//!
//! This module is event plumbing only — propagation guard, business hook,
//! editing tail, IME commit tail. It knows no concrete control: the
//! editing engine (`TextField` / `TextEdit`) lives in
//! `crate::input`, and each panel maps its own fields onto it at the
//! composition point (`active_text_field`).
use super::core::Outcome;
use super::keyboard::guard_plain_text;
use super::registrar::EventRegistrar;
use crate::input::TextField;
use gpui::{Context, KeyDownEvent, Keystroke, Window};
use std::ops::Range;

/// Interface a GPUI entity implements to receive text-field key events
/// through its [`EventRegistrar`].
///
/// The entity supplies only what is genuinely its own: the registrar it
/// owns, the editor mapped onto its active field, whether a text field is
/// focused, how its caret blink restarts, and a business hook for keys it
/// intercepts itself (Escape/Enter actions, shortcuts, validation). The
/// shared event plumbing lives here as provided methods, so panels write
/// none of it:
///
/// - [`on_text_key_down`](TextFieldHost::on_text_key_down) is the GPUI
///   wiring point views attach; it publishes the event through the
///   entity's registrar.
/// - [`dispatch_text_key`](TextFieldHost::dispatch_text_key) is the
///   registered handler: plain-text guard, business hook, then the generic
///   editing tail (apply key, clear marked range, restart caret, stop
///   propagation, notify) — or [`Outcome::Ignored`] when no editor is
///   active and the business hook did not consume the key.
/// - [`commit_text_ime`](TextFieldHost::commit_text_ime) is the IME commit
///   tail behind `ImeTextField::ime_replace` implementations.
///
/// [`EventRegistrar`]: super::registrar::EventRegistrar
pub trait TextFieldHost: Sized + 'static {
    /// The registrar this entity publishes its key events through. The
    /// entity registers its key handler on it (typically in `new`) with
    /// [`dispatch_text_key`](TextFieldHost::dispatch_text_key) as the handler.
    fn registrar_mut(&mut self) -> &mut EventRegistrar;

    /// The generic editor over the currently active field, or `None` when
    /// no editable field is active (which is also the focus gate for
    /// single-field hosts).
    fn active_text_field(&mut self) -> Option<TextField<'_>>;

    /// Whether a text field of this entity currently has keyboard focus
    /// (drives the plain-text propagation guard).
    fn text_field_focused(&self) -> bool;

    /// Restarts the caret blink phase after an edit.
    fn restart_caret(&mut self);

    /// Whether the active editor is multi-line (Enter inserts a newline,
    /// IME replacements keep line breaks).
    fn multiline_text_editor(&self) -> bool {
        false
    }

    /// Business interception point, run after the plain-text guard and
    /// before the generic editing tail. Return `Some(handled)` when the
    /// key is consumed here (Escape/Enter actions, shortcuts, modal
    /// swallowing); return `None` to let the generic editor apply the key,
    /// or `Outcome::Ignored` propagation when no editor is active.
    fn business_text_key(
        &mut self,
        _ks: &Keystroke,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) -> Option<Outcome> {
        None
    }

    /// GPUI wiring point for views: publishes the key event through this
    /// entity's registrar (taken out so the registrar borrow and `&mut
    /// self` do not overlap during dispatch).
    fn on_text_key_down(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let events = std::mem::take(self.registrar_mut());
        events.dispatch_for(self, event, window, cx);
        *self.registrar_mut() = events;
    }

    /// The registered key handler: plain-text guard, business hook, then
    /// the generic editing tail over [`active_text_field`](TextFieldHost::active_text_field).
    fn dispatch_text_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Outcome {
        let ks = &event.keystroke;
        guard_plain_text(self.text_field_focused(), ks, cx);
        if let Some(outcome) = self.business_text_key(ks, window, cx) {
            return outcome;
        }
        let multiline = self.multiline_text_editor();
        let Some(mut editor) = self.active_text_field() else {
            return Outcome::Ignored;
        };
        editor.apply_key(ks, cx, multiline);
        if multiline {
            let len = editor.text().len();
            editor.set_cursor(editor.cursor().min(len));
            editor.set_anchor(editor.anchor().min(len));
        }
        editor.clear_marked();
        self.restart_caret();
        cx.stop_propagation();
        cx.notify();
        Outcome::Handled
    }

    /// IME commit tail: resolves `marked` (already gated by the caller)
    /// against the active editor, and on success runs `after` (e.g.
    /// recording which field the composition belongs to), restarts the
    /// caret and notifies.
    #[allow(clippy::too_many_arguments)]
    fn commit_text_ime(
        &mut self,
        marked: Option<Range<usize>>,
        range: Option<Range<usize>>,
        replacement: &str,
        mark: bool,
        new_selection: Option<Range<usize>>,
        cx: &mut Context<Self>,
        after: impl FnOnce(&mut Self),
    ) {
        let multiline = self.multiline_text_editor();
        let committed = {
            let Some(mut editor) = self.active_text_field() else {
                return;
            };
            let edit = if multiline {
                editor.ime_replace_multiline(marked, range, replacement, mark, new_selection)
            } else {
                editor.ime_replace(marked, range, replacement, mark, new_selection)
            };
            edit.is_some()
        };
        if committed {
            after(self);
            self.restart_caret();
            cx.notify();
        }
    }

    /// IME commit for hosts that do not gate the marked range by field and
    /// keep no post-commit bookkeeping: the
    /// [`commit_text_ime`](TextFieldHost::commit_text_ime) tail with an
    /// empty `after`.
    fn ime_replace_ungated(
        &mut self,
        marked: Option<Range<usize>>,
        range: Option<Range<usize>>,
        replacement: &str,
        mark: bool,
        new_selection: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        self.commit_text_ime(marked, range, replacement, mark, new_selection, cx, |_| {});
    }
}

