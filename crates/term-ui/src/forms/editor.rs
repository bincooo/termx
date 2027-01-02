//! Entity-owned single-line editor. Hosts observe changes or read the value on commit.
use super::actions::{
    Backspace, CONTEXT as INPUT_CONTEXT, Copy, Cut, Delete, DeleteWordLeft, DeleteWordRight, End,
    Enter, Home, InputAction, Left, Paste, Right, SelectAll, SelectEnd, SelectHome, SelectLeft,
    SelectRight, SelectWordLeft, SelectWordRight, WordLeft, WordRight,
};
use super::ime::{self, ime_anchor};
use super::{TextViewport, render_editable_text, scrolling_text_hitbox};
use gpui::{
    App, Bounds, Context, EntityInputHandler, EventEmitter, FocusHandle, Focusable,
    InteractiveElement, IntoElement, ParentElement, Pixels, Render, SharedString, Styled,
    UTF16Selection, Window, div,
};
use std::{ops::Range, rc::Rc};
use unicode_segmentation::UnicodeSegmentation;
use zeroize::{Zeroize, Zeroizing};

/// Events emitted by [`TextInput`]; hosts subscribe with `cx.subscribe`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputEvent {
    /// The text changed.
    Changed,
    /// Enter in the field (one-line submit).
    Submit,
    /// The field took focus.
    Focus,
    /// The field lost focus.
    Blur,
}

impl EventEmitter<InputEvent> for TextInput {}

pub struct TextInput {
    text: Zeroizing<String>,
    placeholder: SharedString,
    focus: FocusHandle,
    anchor: usize,
    cursor: usize,
    dragging: bool,
    marked: Option<Range<usize>>,
    digits: bool,
    max_bytes: usize,
    secret: bool,
    revealed: bool,
    align_right: bool,
    viewport: TextViewport,
    focus_subscriptions: Vec<gpui::Subscription>,
}
impl TextInput {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            text: Zeroizing::new(String::new()),
            placeholder: "".into(),
            focus: cx.focus_handle(),
            anchor: 0,
            cursor: 0,
            dragging: false,
            marked: None,
            digits: false,
            max_bytes: usize::MAX,
            secret: false,
            revealed: false,
            align_right: false,
            viewport: TextViewport::default(),
            focus_subscriptions: Vec::new(),
        }
    }
    pub fn placeholder(mut self, label: impl Into<SharedString>) -> Self {
        self.placeholder = label.into();
        self
    }
    pub fn digits(mut self) -> Self {
        self.digits = true;
        self
    }
    /// Right-align the text within the editor (numeric fields).
    pub fn align_right(mut self) -> Self {
        self.align_right = true;
        self
    }
    pub fn limit(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes;
        self
    }
    pub fn masked(mut self) -> Self {
        self.secret = true;
        self.limit(4096)
    }
    pub fn composing(&self) -> bool {
        self.marked.is_some()
    }
    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.anchor = 0;
        self.cursor = self.text.len();
        cx.notify();
    }
    pub fn text(&self) -> &str {
        &self.text
    }
    pub fn set_text(&mut self, value: &str, cx: &mut Context<Self>) {
        let value = value.lines().next().unwrap_or("");
        let changed = self.text.as_str() != value;
        self.text.zeroize();
        self.text.push_str(value);
        self.cursor = self.text.len();
        self.anchor = self.cursor;
        self.marked = None;
        self.dragging = false;
        if changed {
            cx.emit(InputEvent::Changed);
        }
        cx.notify();
    }
    pub fn reset(&mut self, cx: &mut Context<Self>) {
        self.revealed = false;
        self.set_text("", cx);
    }
    pub fn take_secret(&mut self, cx: &mut Context<Self>) -> Zeroizing<String> {
        let value = std::mem::replace(&mut self.text, Zeroizing::new(String::new()));
        self.reset(cx);
        value
    }
    pub fn is_revealed(&self) -> bool {
        self.revealed
    }
    pub fn toggle_reveal(&mut self, cx: &mut Context<Self>) {
        self.revealed = !self.revealed;
        cx.notify();
    }
    fn ime_replace(
        &mut self,
        range: Option<Range<usize>>,
        replacement: &str,
        marked: bool,
        new_selection: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) {
        let selection = (self.anchor, self.cursor);
        let previous = self.marked.clone();
        let text = &mut self.text;
        let value = replacement.lines().next().unwrap_or("");
        let filtered;
        let value = if self.digits {
            filtered = value
                .chars()
                .filter(char::is_ascii_digit)
                .collect::<String>();
            filtered.as_str()
        } else {
            value
        };
        let span = ime::composition_span(text, range, previous, selection);
        let Some(edit) = ime::replace_composition(
            text, span, value, marked, new_selection, self.max_bytes,
        ) else {
            return;
        };
        self.anchor = edit.anchor;
        self.cursor = edit.cursor;
        self.marked = edit.marked;
        cx.emit(InputEvent::Changed);
        cx.notify();
    }

    /// Handles one bound editing action. Secret fields never copy/cut, and
    /// nothing runs mid-composition (the IME owns those keys), mirroring the
    /// guards the old keydown handler applied.
    fn handle_input_action(&mut self, action: InputAction, cx: &mut Context<Self>) {
        if self.secret && matches!(action, InputAction::Copy | InputAction::Cut) {
            cx.stop_propagation();
            return;
        }
        if self.marked.is_some() {
            return;
        }
        match action {
            InputAction::Enter => {
                cx.stop_propagation();
                cx.emit(InputEvent::Submit);
            }
            InputAction::Paste => {
                if let Some(value) = cx.read_from_clipboard().and_then(|v| v.text()) {
                    self.ime_replace(None, &value, false, None, cx);
                }
                cx.stop_propagation();
            }
            action => {
                let before = self.text.to_string();
                (self.anchor, self.cursor) = apply_input_action(
                    &mut self.text,
                    (self.anchor, self.cursor),
                    action,
                    TextMode::SingleLine(usize::MAX),
                    cx,
                );
                if self.text.as_str() != before {
                    cx.emit(InputEvent::Changed);
                }
                cx.stop_propagation();
                cx.notify();
            }
        }
    }
}
impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl Render for TextInput {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.focus_subscriptions.is_empty() {
            let on_focus = cx.on_focus_in(&self.focus, window, |_, _, cx| {
                cx.emit(InputEvent::Focus);
            });
            let on_blur = cx.on_blur(&self.focus, window, |_, _, cx| {
                cx.emit(InputEvent::Blur);
            });
            self.focus_subscriptions.push(on_focus);
            self.focus_subscriptions.push(on_blur);
        }
        let focused = self.focus.is_focused(window);
        let masked = self.secret && !self.revealed;
        let visible = if masked {
            super::masked_text(&self.text)
        } else {
            self.text.to_string()
        };
        let offset = |i| {
            if masked {
                super::masked_offset(&self.text, i)
            } else {
                i
            }
        };
        let cursor = offset(self.cursor);
        let anchor = offset(self.anchor);
        let display = if visible.is_empty() && !focused {
            self.placeholder.as_ref()
        } else {
            visible.as_str()
        };
        let content = render_editable_text(
            &visible,
            display,
            focused,
            cursor,
            (anchor != cursor).then(|| (anchor.min(cursor), anchor.max(cursor))),
            focused,
            cx,
        );
        let offsets: Option<Rc<Vec<usize>>> = masked.then(|| {
            Rc::new(
                self.text
                    .char_indices()
                    .map(|(i, _)| i)
                    .chain(std::iter::once(self.text.len()))
                    .collect(),
            )
        });
        let byte = move |pos: usize| offsets.as_ref().map_or(pos, |v| v[pos.min(v.len() - 1)]);
        let drag_byte = byte.clone();
        let down = cx.entity();
        let drag = down.clone();
        let up = down.clone();
        let hitbox = scrolling_text_hitbox(
            "editor-text",
            visible,
            content,
            self.align_right,
            self.viewport.clone(),
            focused.then_some(cursor),
            move |pos, ev, w, app| {
                down.update(app, |s, cx| {
                    w.focus(&s.focus, cx);
                    s.cursor = byte(pos).min(s.text.len());
                    if !ev.modifiers.shift {
                        s.anchor = s.cursor;
                    }
                    s.dragging = ev.click_count < 2;
                    if !s.dragging {
                        s.anchor = 0;
                        s.cursor = s.text.len();
                    }
                    s.marked = None;
                    cx.notify();
                })
            },
            move |pos, app| {
                drag.update(app, |s, cx| {
                    if s.dragging {
                        s.cursor = drag_byte(pos).min(s.text.len());
                        cx.notify();
                    }
                })
            },
            move |app| up.update(app, |s, _| s.dragging = false),
        );
        div()
            .relative()
            .flex()
            .size_full()
            .track_focus(&self.focus)
            .key_context(INPUT_CONTEXT)
            .on_action(cx.listener(|s, _: &Backspace, _, cx| s.handle_input_action(InputAction::Backspace, cx)))
            .on_action(cx.listener(|s, _: &DeleteWordLeft, _, cx| s.handle_input_action(InputAction::DeleteWordLeft, cx)))
            .on_action(cx.listener(|s, _: &DeleteWordRight, _, cx| s.handle_input_action(InputAction::DeleteWordRight, cx)))
            .on_action(cx.listener(|s, _: &Delete, _, cx| s.handle_input_action(InputAction::Delete, cx)))
            .on_action(cx.listener(|s, _: &Left, _, cx| s.handle_input_action(InputAction::Left, cx)))
            .on_action(cx.listener(|s, _: &Right, _, cx| s.handle_input_action(InputAction::Right, cx)))
            .on_action(cx.listener(|s, _: &WordLeft, _, cx| s.handle_input_action(InputAction::WordLeft, cx)))
            .on_action(cx.listener(|s, _: &WordRight, _, cx| s.handle_input_action(InputAction::WordRight, cx)))
            .on_action(cx.listener(|s, _: &SelectLeft, _, cx| s.handle_input_action(InputAction::SelectLeft, cx)))
            .on_action(cx.listener(|s, _: &SelectRight, _, cx| s.handle_input_action(InputAction::SelectRight, cx)))
            .on_action(cx.listener(|s, _: &SelectWordLeft, _, cx| s.handle_input_action(InputAction::SelectWordLeft, cx)))
            .on_action(cx.listener(|s, _: &SelectWordRight, _, cx| s.handle_input_action(InputAction::SelectWordRight, cx)))
            .on_action(cx.listener(|s, _: &Home, _, cx| s.handle_input_action(InputAction::Home, cx)))
            .on_action(cx.listener(|s, _: &End, _, cx| s.handle_input_action(InputAction::End, cx)))
            .on_action(cx.listener(|s, _: &SelectHome, _, cx| s.handle_input_action(InputAction::SelectHome, cx)))
            .on_action(cx.listener(|s, _: &SelectEnd, _, cx| s.handle_input_action(InputAction::SelectEnd, cx)))
            .on_action(cx.listener(|s, _: &SelectAll, _, cx| s.handle_input_action(InputAction::SelectAll, cx)))
            .on_action(cx.listener(|s, _: &Copy, _, cx| s.handle_input_action(InputAction::Copy, cx)))
            .on_action(cx.listener(|s, _: &Cut, _, cx| s.handle_input_action(InputAction::Cut, cx)))
            .on_action(cx.listener(|s, _: &Paste, _, cx| s.handle_input_action(InputAction::Paste, cx)))
            .on_action(cx.listener(|s, _: &Enter, _, cx| s.handle_input_action(InputAction::Enter, cx)))
            .on_key_down(cx.listener(|s, ev: &gpui::KeyDownEvent, _, cx| {
                let k = &ev.keystroke;
                let cmd = k.modifiers.control || k.modifiers.platform;
                if s.marked.is_none()
                    && !cmd
                    && !k.modifiers.alt
                    && let Some(value) = k
                        .key_char
                        .as_deref()
                        .filter(|v| !v.chars().any(char::is_control))
                {
                    s.ime_replace(None, value, false, None, cx);
                    cx.stop_propagation();
                }
            }))
            .child(ime_anchor(cx.entity(), self.focus.clone()))
            .child(hitbox)
    }
}
impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let text = self.text.as_str();
        let slice = ime::platform_slice(text, range, adjusted);
        Some(if self.secret { "*".repeat(slice.encode_utf16().count()) } else { slice.to_owned() })
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let text = self.text.as_str();
        Some(ime::platform_selection(text, (self.anchor, self.cursor)))
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        Some(ime::platform_range(&self.text, self.marked.clone()?))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime_replace(range, text, false, None, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selection: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ime_replace(range, text, true, selection, cx);
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let text = self.text.as_str();
        let byte = super::ime::utf16_to_byte(text, range.start);
        let index = if self.secret && !self.revealed {
            super::masked_offset(text, byte)
        } else {
            byte
        };
        self.viewport
            .bounds_for_index(index)
            .or_else(|| Some(super::ime::caret_bounds(text, range.start, bounds)))
    }
    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text.encode_utf16().count())
    }
}

/// Shared keyboard semantics for native fields and buffers. The single-line limit is in bytes.
#[derive(Clone, Copy)]
pub enum TextMode {
    SingleLine(usize),
    Multiline,
    Number { decimal: bool },
}

pub fn clamp_selection(text: &str, a: usize, b: usize) -> (usize, usize) {
    (text.floor_char_boundary(a), text.floor_char_boundary(b))
}

// A selected decimal point may be replaced; a point outside the selection is retained.
fn numeric_insert(value: &str, decimal: bool, before: &str, after: &str) -> String {
    let mut point = decimal && !before.contains('.') && !after.contains('.');
    value
        .chars()
        .filter(|&ch| ch.is_ascii_digit() || (ch == '.' && std::mem::take(&mut point)))
        .collect()
}

/// Applies one editing action: the single implementation behind both the
/// TextInput entity's `on_action` handlers and the `edit_text` keystroke
/// path. `Enter` never reaches here (the entity emits `Submit` instead).
fn apply_input_action(
    text: &mut String,
    selection: (usize, usize),
    action: InputAction,
    mode: TextMode,
    cx: &mut App,
) -> (usize, usize) {
    let (anchor, cursor) = clamp_selection(text, selection.0, selection.1);
    let range = anchor.min(cursor)..anchor.max(cursor);
    let line_start = || text[..cursor].rfind('\n').map_or(0, |i| i + 1);
    let line_end = || text[cursor..].find('\n').map_or(text.len(), |i| cursor + i);
    let multiline = matches!(mode, TextMode::Multiline);
    fn delete_range(text: &mut String, range: Range<usize>) -> (usize, usize) {
        let start = range.start;
        text.replace_range(range, "");
        (start, start)
    }
    match action {
        InputAction::Left | InputAction::WordLeft => {
            let next = if range.is_empty() {
                if action == InputAction::WordLeft {
                    previous_word(text, cursor)
                } else {
                    previous_grapheme(text, cursor)
                }
            } else {
                range.start
            };
            (next, next)
        }
        InputAction::Right | InputAction::WordRight => {
            let next = if range.is_empty() {
                if action == InputAction::WordRight {
                    next_word(text, cursor)
                } else {
                    next_grapheme(text, cursor)
                }
            } else {
                range.end
            };
            (next, next)
        }
        InputAction::SelectLeft => (anchor, previous_grapheme(text, cursor)),
        InputAction::SelectWordLeft => (anchor, previous_word(text, cursor)),
        InputAction::SelectRight => (anchor, next_grapheme(text, cursor)),
        InputAction::SelectWordRight => (anchor, next_word(text, cursor)),
        InputAction::Home => {
            let next = if multiline { line_start() } else { 0 };
            (next, next)
        }
        InputAction::SelectHome => {
            let next = if multiline { line_start() } else { 0 };
            (anchor, next)
        }
        InputAction::End => {
            let next = if multiline { line_end() } else { text.len() };
            (next, next)
        }
        InputAction::SelectEnd => {
            let next = if multiline { line_end() } else { text.len() };
            (anchor, next)
        }
        InputAction::Up | InputAction::Down | InputAction::SelectUp | InputAction::SelectDown => {
            if !multiline {
                return (anchor, cursor);
            }
            let up = matches!(action, InputAction::Up | InputAction::SelectUp);
            let start = line_start();
            let col = text[start..cursor].chars().count();
            let target = if up {
                start
                    .checked_sub(1)
                    .map(|end| (text[..end].rfind('\n').map_or(0, |i| i + 1), end))
            } else {
                let end = line_end();
                (end < text.len()).then(|| {
                    let first = end + 1;
                    (
                        first,
                        text[first..].find('\n').map_or(text.len(), |i| first + i),
                    )
                })
            };
            let next = target.map_or(cursor, |(a, b)| {
                text[a..b].char_indices().nth(col).map_or(b, |(i, _)| a + i)
            });
            if matches!(action, InputAction::SelectUp | InputAction::SelectDown) {
                (anchor, next)
            } else {
                (next, next)
            }
        }
        InputAction::SelectAll => (0, text.len()),
        InputAction::Copy => {
            if !range.is_empty() {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                    text[range.clone()].to_owned(),
                ));
            }
            (anchor, cursor)
        }
        InputAction::Cut => {
            if !range.is_empty() {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                    text[range.clone()].to_owned(),
                ));
            }
            delete_range(text, range)
        }
        InputAction::Backspace => {
            let delete = if range.is_empty() {
                previous_grapheme(text, cursor)..cursor
            } else {
                range
            };
            delete_range(text, delete)
        }
        InputAction::DeleteWordLeft => {
            let delete = if range.is_empty() {
                previous_word(text, cursor)..cursor
            } else {
                range
            };
            delete_range(text, delete)
        }
        InputAction::Delete => {
            let delete = if range.is_empty() {
                cursor..next_grapheme(text, cursor)
            } else {
                range
            };
            delete_range(text, delete)
        }
        InputAction::DeleteWordRight => {
            let delete = if range.is_empty() {
                cursor..next_word(text, cursor)
            } else {
                range
            };
            delete_range(text, delete)
        }
        InputAction::Paste => {
            let Some(value) = cx.read_from_clipboard().and_then(|item| item.text()) else {
                return (anchor, cursor);
            };
            insert_at_selection(text, (anchor, cursor), range, &value, mode)
        }
        InputAction::Enter => (anchor, cursor),
    }
}

/// Inserts `value` over `range` with the mode's normalization (multiline
/// line-ending folding, number filtering, one-line first-line + limit).
fn insert_at_selection(
    text: &mut String,
    selection: (usize, usize),
    range: Range<usize>,
    value: &str,
    mode: TextMode,
) -> (usize, usize) {
    let (anchor, cursor) = selection;
    let normalized;
    let insert = match mode {
        TextMode::Multiline => {
            normalized = value.replace("\r\n", "\n").replace('\r', "\n");
            &normalized[..]
        }
        TextMode::Number { decimal } => {
            normalized =
                numeric_insert(value, decimal, &text[..range.start], &text[range.end..]);
            if normalized.is_empty() {
                return (anchor, cursor);
            }
            &normalized[..]
        }
        TextMode::SingleLine(limit) => {
            let line = value.lines().next().unwrap_or("");
            &line[..line.floor_char_boundary(limit.saturating_sub(text.len() - range.len()))]
        }
    };
    let end = range.start + insert.len();
    text.replace_range(range, insert);
    (end, end)
}

/// Keystroke entry point kept for hosts that handle their own key events
/// (panels): editing keys route through [`apply_input_action`]; everything
/// else inserts text. The TextInput entity uses gpui actions instead.
pub fn edit_text(
    text: &mut String,
    selection: (usize, usize),
    key: &gpui::Keystroke,
    mode: TextMode,
    cx: &mut App,
) -> (usize, usize) {
    let (anchor, cursor) = clamp_selection(text, selection.0, selection.1);
    let range = anchor.min(cursor)..anchor.max(cursor);
    if let Some(action) = InputAction::from_keystroke(key) {
        return apply_input_action(text, (anchor, cursor), action, mode, cx);
    }
    let command = key.modifiers.control || key.modifiers.platform;
    let name = key.key.to_ascii_lowercase();
    let multiline = matches!(mode, TextMode::Multiline);
    let inserted = match name.as_str() {
        _ if command || key.modifiers.alt => None,
        "enter" if multiline => Some("\n".into()),
        "tab" if multiline => Some("  ".into()),
        _ => key.key_char.clone(),
    };
    let Some(value) = inserted else {
        return (anchor, cursor);
    };
    insert_at_selection(text, (anchor, cursor), range, &value, mode)
}
/// Previous extended grapheme boundary (indices are UTF-8 byte offsets).
fn previous_grapheme(text: &str, cursor: usize) -> usize {
    let cursor = text.floor_char_boundary(cursor);
    text[..cursor]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(i, _)| i)
}

/// Next extended grapheme boundary.
fn next_grapheme(text: &str, cursor: usize) -> usize {
    let cursor = text.floor_char_boundary(cursor);
    cursor + text[cursor..].graphemes(true).next().map_or(0, str::len)
}

/// Previous Unicode word/punctuation segment, skipping intervening whitespace.
fn previous_word(text: &str, cursor: usize) -> usize {
    let cursor = text.floor_char_boundary(cursor);
    let trimmed = text[..cursor].trim_end_matches(char::is_whitespace);
    trimmed
        .split_word_bound_indices()
        .next_back()
        .map_or(0, |(i, _)| i)
}

/// End of the next Unicode word/punctuation segment, skipping following whitespace.
fn next_word(text: &str, cursor: usize) -> usize {
    let cursor = text.floor_char_boundary(cursor);
    let suffix = &text[cursor..];
    let mut iter = suffix.split_word_bounds();
    let first = iter.next().unwrap_or("");
    let mut end = cursor + first.len();
    if first.chars().all(char::is_whitespace) {
        end += iter.next().map_or(0, str::len);
    }
    while let Some(ch) = text[end..].chars().next() {
        if !ch.is_whitespace() {
            break;
        }
        end += ch.len_utf8();
    }
    end
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_paste_respects_selection_and_precision_mode() {
        assert_eq!(numeric_insert("a2.3.4", true, "1", ""), "2.34");
        assert_eq!(numeric_insert(".5", true, "1.", ""), "5");
        assert_eq!(numeric_insert(".5", true, "", ".1"), "5");
        assert_eq!(numeric_insert("a.５", false, "", ""), "");
    }
    #[test]
    fn grapheme_navigation_does_not_split_combining_or_emoji_sequences() {
        let s = "a👩‍💻e\u{301}猫";
        let emoji_end = "a👩‍💻".len();
        assert_eq!(next_grapheme(s, 1), emoji_end);
        assert_eq!(previous_grapheme(s, emoji_end), 1);
        assert_eq!(next_grapheme(s, emoji_end), "a👩‍💻e\u{301}".len());
        assert_eq!(previous_grapheme(s, s.len()), s.len() - "猫".len());
    }
    #[test]
    fn word_navigation_skips_whitespace_and_keeps_utf8_boundaries() {
        let s = "one  猫 two";
        assert_eq!(next_word(s, 0), 5);
        assert_eq!(previous_word(s, s.len()), "one  猫 ".len());
        assert_eq!(previous_word(s, "one  猫 ".len()), 5);
    }
}
