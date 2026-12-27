//! Unicode-safe text navigation and editing shared by native input controls.
use crate::form::{EditableTextColors, ScrollingTextHitbox, TextViewport};
use crate::{IconName, create_icon, to_hsla, with_tooltip};
use gpui::prelude::{FluentBuilder, Refineable};
use gpui::{
    AnyElement, App, ClipboardItem, Context, ElementId, Hsla, InteractiveElement, IntoElement,
    Keystroke, MouseButton, MouseDownEvent, ParentElement, ScrollDelta, ScrollEvent, SharedString,
    StatefulInteractiveElement, Styled, StyleRefinement, Window, div, px, transparent_black,
};
use std::cell::{Cell, RefCell};
use std::ops::Range;
use std::rc::Rc;
use term_theme::{ColorRgba, UiTokens};
use unicode_segmentation::UnicodeSegmentation;

/// Previous extended grapheme boundary (indices are UTF-8 byte offsets).
pub fn previous_grapheme(text: &str, cursor: usize) -> usize {
    let cursor = floor_boundary(text, cursor);
    text[..cursor]
        .grapheme_indices(true)
        .next_back()
        .map_or(0, |(i, _)| i)
}

/// Next extended grapheme boundary.
pub fn next_grapheme(text: &str, cursor: usize) -> usize {
    let cursor = floor_boundary(text, cursor);
    cursor + text[cursor..].graphemes(true).next().map_or(0, str::len)
}

fn floor_boundary(text: &str, cursor: usize) -> usize {
    let mut cursor = cursor.min(text.len());
    while !text.is_char_boundary(cursor) {
        cursor -= 1;
    }
    cursor
}

/// Previous Unicode word/punctuation segment, skipping intervening whitespace.
pub fn previous_word(text: &str, cursor: usize) -> usize {
    let cursor = floor_boundary(text, cursor);
    let trimmed = text[..cursor].trim_end_matches(char::is_whitespace);
    trimmed
        .split_word_bound_indices()
        .next_back()
        .map_or(0, |(i, _)| i)
}

/// End of the next Unicode word/punctuation segment, skipping following whitespace.
pub fn next_word(text: &str, cursor: usize) -> usize {
    let cursor = floor_boundary(text, cursor);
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

/// `anchor` and `cursor` snapped back onto character boundaries of `text`.
pub fn clamped_selection(text: &str, anchor: usize, cursor: usize) -> (usize, usize) {
    (floor_boundary(text, anchor), floor_boundary(text, cursor))
}

/// Start of the line holding `cursor`.
pub fn line_start(text: &str, cursor: usize) -> usize {
    text[..floor_boundary(text, cursor)]
        .rfind('\n')
        .map_or(0, |i| i + 1)
}

/// End of the line holding `cursor`, before its line break.
pub fn line_end(text: &str, cursor: usize) -> usize {
    let cursor = floor_boundary(text, cursor);
    text[cursor..].find('\n').map_or(text.len(), |i| cursor + i)
}

/// Byte offset of the UTF-16 offset reported by platform text input.
pub fn utf16_to_byte(text: &str, offset: usize) -> usize {
    let mut units = 0;
    for (byte, ch) in text.char_indices() {
        if units + ch.len_utf16() > offset {
            return byte;
        }
        units += ch.len_utf16();
    }
    text.len()
}

/// UTF-16 offset of the byte offset `offset`, as platform text input expects.
pub fn byte_to_utf16(text: &str, offset: usize) -> usize {
    text[..floor_boundary(text, offset)].encode_utf16().count()
}

/// Byte range of a UTF-16 range reported by platform text input.
pub fn utf16_range(text: &str, range: Range<usize>) -> Range<usize> {
    let start = utf16_to_byte(text, range.start);
    let end = utf16_to_byte(text, range.end).max(start);
    start..end
}

/// Keyboard edits on a text field's value and selection. Offsets are UTF-8
/// bytes; the selection runs between `anchor` and `cursor` in either order.
pub struct TextEdit<'a> {
    pub text: &'a mut String,
    pub anchor: &'a mut usize,
    pub cursor: &'a mut usize,
}

impl<'a> TextEdit<'a> {
    /// Snaps both offsets back onto character boundaries of `text`.
    pub fn new(text: &'a mut String, anchor: &'a mut usize, cursor: &'a mut usize) -> Self {
        *anchor = floor_boundary(text, *anchor);
        *cursor = floor_boundary(text, *cursor);
        Self {
            text,
            anchor,
            cursor,
        }
    }

    pub fn selection(&self) -> Range<usize> {
        (*self.anchor).min(*self.cursor)..(*self.anchor).max(*self.cursor)
    }

    pub fn select_all(&mut self) {
        *self.anchor = 0;
        *self.cursor = self.text.len();
    }

    /// Moves the caret to `offset`, keeping the anchor when `extend` (Shift) is held.
    pub fn move_to(&mut self, offset: usize, extend: bool) {
        if !extend {
            *self.anchor = offset;
        }
        *self.cursor = offset;
    }

    /// Left arrow: by grapheme or `by_word`; an unextended selection collapses to its start.
    pub fn move_left(&mut self, extend: bool, by_word: bool) {
        let selection = self.selection();
        let next = if !selection.is_empty() && !extend {
            selection.start
        } else if by_word {
            previous_word(self.text, *self.cursor)
        } else {
            previous_grapheme(self.text, *self.cursor)
        };
        self.move_to(next, extend);
    }

    /// Right arrow: by grapheme or `by_word`; an unextended selection collapses to its end.
    pub fn move_right(&mut self, extend: bool, by_word: bool) {
        let selection = self.selection();
        let next = if !selection.is_empty() && !extend {
            selection.end
        } else if by_word {
            next_word(self.text, *self.cursor)
        } else {
            next_grapheme(self.text, *self.cursor)
        };
        self.move_to(next, extend);
    }

    /// Copies the selection to the clipboard, removing it when `cut`.
    pub fn copy(&mut self, cut: bool, cx: &mut App) {
        let selection = self.selection();
        if selection.is_empty() {
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(self.text[selection].to_string()));
        if cut {
            self.insert("");
        }
    }

    /// Replaces the selection with `value` and places the caret after it.
    pub fn insert(&mut self, value: &str) {
        let selection = self.selection();
        let caret = selection.start + value.len();
        self.text.replace_range(selection, value);
        self.move_to(caret, false);
    }

    /// Backspace, or Delete when `forward`; removes the selection if there is one.
    pub fn delete(&mut self, forward: bool, by_word: bool) {
        let selection = self.selection();
        let cursor = *self.cursor;
        let range = if !selection.is_empty() {
            selection
        } else if forward {
            let end = if by_word {
                next_word(self.text, cursor)
            } else {
                next_grapheme(self.text, cursor)
            };
            cursor..end
        } else {
            let start = if by_word {
                previous_word(self.text, cursor)
            } else {
                previous_grapheme(self.text, cursor)
            };
            start..cursor
        };
        self.move_to(range.start, false);
        self.text.replace_range(range, "");
    }

    /// Editing keys of a single-line field: select all, copy, cut, caret
    /// movement, typing, paste (up to the first line break) and deletion.
    pub fn apply_single_line(&mut self, ks: &Keystroke, cx: &mut App) {
        let command = ks.modifiers.control || ks.modifiers.platform;
        let shift = ks.modifiers.shift;
        match ks.key.to_ascii_lowercase().as_str() {
            "a" if command => self.select_all(),
            name @ ("c" | "x") if command => self.copy(name == "x", cx),
            "left" | "arrowleft" => self.move_left(shift, command),
            "right" | "arrowright" => self.move_right(shift, command),
            "home" => self.move_to(0, shift),
            "end" => self.move_to(self.text.len(), shift),
            name => {
                let replacement = if command && name == "v" {
                    cx.read_from_clipboard().and_then(|item| item.text())
                } else if !command && !ks.modifiers.alt {
                    ks.key_char.clone()
                } else {
                    None
                };
                if let Some(value) = replacement {
                    self.insert(value.lines().next().unwrap_or(""));
                } else if name == "backspace" || name == "delete" {
                    self.delete(name == "delete", command);
                }
            }
        }
    }
}

/// Selection of a field after [`commit_ime_edit`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImeEdit {
    pub anchor: usize,
    pub cursor: usize,
    /// Text still being composed.
    pub marked: Option<Range<usize>>,
}

/// Byte range a platform edit replaces: the range it names, else the text
/// being composed, else the selection.
pub fn ime_replacement_range(
    text: &str,
    range_utf16: Option<Range<usize>>,
    marked: Option<Range<usize>>,
    (anchor, cursor): (usize, usize),
) -> Range<usize> {
    range_utf16
        .map(|range| utf16_range(text, range))
        .or(marked)
        .unwrap_or(anchor.min(cursor)..anchor.max(cursor))
}

/// Replaces `replace` with `insert` and returns the resulting selection, or
/// `None` (leaving `text` unchanged) when `replace` does not fit `text`.
/// `new_selection` is relative to `insert`, in UTF-16; `mark` keeps `insert`
/// marked as being composed.
pub fn commit_ime_edit(
    text: &mut String,
    replace: Range<usize>,
    insert: &str,
    mark: bool,
    new_selection: Option<Range<usize>>,
) -> Option<ImeEdit> {
    let start = replace.start;
    if replace.end > text.len()
        || !text.is_char_boundary(replace.start)
        || !text.is_char_boundary(replace.end)
    {
        return None;
    }
    text.replace_range(replace, insert);
    let offset = |utf16: Option<usize>| {
        start + utf16.map_or(insert.len(), |offset| utf16_to_byte(insert, offset))
    };
    Some(ImeEdit {
        anchor: offset(new_selection.as_ref().map(|range| range.start)),
        cursor: offset(new_selection.as_ref().map(|range| range.end)),
        marked: (mark && !insert.is_empty()).then(|| start..start + insert.len()),
    })
}

/// Normalizes CRLF / CR line breaks to LF, as multi-line editors accept.
#[must_use]
fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Commits a platform IME edit into `text` and returns the resulting
/// selection/marked range for the caller to store, or `None` when the named
/// range does not fit `text`. `selection` is the field's current
/// `(anchor, cursor)`; `marked` is the range still being composed, if any.
#[allow(clippy::too_many_arguments)]
fn commit_ime(
    text: &mut String,
    range: Option<Range<usize>>,
    marked: Option<Range<usize>>,
    selection: (usize, usize),
    replacement: &str,
    mark: bool,
    new_selection: Option<Range<usize>>,
) -> Option<ImeEdit> {
    let replace = ime_replacement_range(text, range, marked, selection);
    commit_ime_edit(text, replace, replacement, mark, new_selection)
}

/// [`commit_ime`] for single-line fields: only the first line of the
/// replacement text is inserted.
#[allow(clippy::too_many_arguments)]
fn commit_ime_single_line(
    text: &mut String,
    range: Option<Range<usize>>,
    marked: Option<Range<usize>>,
    selection: (usize, usize),
    replacement: &str,
    mark: bool,
    new_selection: Option<Range<usize>>,
) -> Option<ImeEdit> {
    let line = replacement.lines().next().unwrap_or("");
    commit_ime(text, range, marked, selection, line, mark, new_selection)
}

/// Applies one editing keystroke of a multi-line editor to `text`: select
/// all, copy/cut/paste (newlines normalized), caret movement by line,
/// Enter/Tab insertion, typing and deletion.
fn apply_multiline_key(
    text: &mut String,
    anchor: &mut usize,
    cursor: &mut usize,
    ks: &Keystroke,
    cx: &mut App,
) {
    let mut edit = TextEdit::new(text, anchor, cursor);
    let cmd = ks.modifiers.control || ks.modifiers.platform;
    let shift = ks.modifiers.shift;
    match ks.key.to_ascii_lowercase().as_str() {
        "a" if cmd => edit.select_all(),
        name @ ("c" | "x") if cmd => edit.copy(name == "x", cx),
        "left" | "arrowleft" => edit.move_left(shift, cmd),
        "right" | "arrowright" => edit.move_right(shift, cmd),
        "home" => edit.move_to(line_start(edit.text, *edit.cursor), shift),
        "end" => edit.move_to(line_end(edit.text, *edit.cursor), shift),
        "up" | "arrowup" => edit.move_to(line_above(edit.text, *edit.cursor), shift),
        "down" | "arrowdown" => edit.move_to(line_below(edit.text, *edit.cursor), shift),
        name => {
            let plain = !cmd && !ks.modifiers.alt;
            let replacement = if cmd && name == "v" {
                cx.read_from_clipboard().and_then(|v| v.text())
            } else if plain && name == "enter" {
                Some("\n".to_string())
            } else if plain && name == "tab" {
                Some("  ".to_string())
            } else if plain {
                ks.key_char.clone()
            } else {
                None
            };
            if let Some(value) = replacement {
                edit.insert(&normalize_newlines(&value));
            } else if name == "backspace" || name == "delete" {
                edit.delete(name == "delete", cmd);
            }
        }
    }
}

/// Caret position one line up at the same character column, or `cursor` on the first line.
fn line_above(text: &str, cursor: usize) -> usize {
    let start = line_start(text, cursor);
    if start == 0 {
        return cursor;
    }
    let column = text[start..cursor].chars().count();
    column_offset(text, line_start(text, start - 1), start - 1, column)
}

/// Caret position one line down at the same character column, or `cursor` on the last line.
fn line_below(text: &str, cursor: usize) -> usize {
    let end = line_end(text, cursor);
    if end == text.len() {
        return cursor;
    }
    let column = text[line_start(text, cursor)..cursor].chars().count();
    column_offset(text, end + 1, line_end(text, end + 1), column)
}

/// Byte offset of character `column` within `start..end`, or `end` when the line is shorter.
fn column_offset(text: &str, start: usize, end: usize, column: usize) -> usize {
    start + text[start..end]
        .char_indices()
        .nth(column)
        .map_or(end - start, |(i, _)| i)
}

/// Coalescing kind of a run of consecutive edits: edits of the same run
/// merge into a single undo step (typing a word, holding Backspace, one
/// IME composition). Movement, paste and other keys record standalone
/// steps (`None`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditRun {
    /// Consecutive single-character insertions.
    Insert,
    /// Consecutive Backspace deletes.
    Backspace,
    /// Consecutive forward deletes.
    Delete,
    /// One IME composition (marked updates plus the final commit).
    Ime,
}

/// Classifies a keystroke into the coalescing edit run it belongs to, for
/// undo bookkeeping: plain character insertion, Backspace and Delete
/// coalesce; everything with a modifier (paste, word delete, shortcuts)
/// and special keys (Enter, Tab, arrows) are standalone steps.
pub fn edit_run_for_key(ks: &Keystroke) -> Option<EditRun> {
    if ks.modifiers.control || ks.modifiers.platform || ks.modifiers.alt {
        return None;
    }
    match ks.key.to_ascii_lowercase().as_str() {
        "backspace" => Some(EditRun::Backspace),
        "delete" => Some(EditRun::Delete),
        "enter" | "return" | "tab" | "escape" => None,
        _ if ks
            .key_char
            .as_deref()
            .is_some_and(|c| c.chars().count() == 1) =>
        {
            Some(EditRun::Insert)
        }
        _ => None,
    }
}

/// One undoable text state: the full text plus selection/IME state, so
/// undo restores the caret exactly where the edit started.
#[derive(Clone)]
struct TextUndoSnapshot {
    text: String,
    anchor: usize,
    cursor: usize,
    marked: Option<Range<usize>>,
}

/// Per-field text undo/redo stacks plus the coalescing run in progress.
#[derive(Default)]
struct TextHistoryData {
    past: Vec<TextUndoSnapshot>,
    future: Vec<TextUndoSnapshot>,
    run: Option<EditRun>,
}

/// Maximum remembered steps per direction; older ones drop off the front.
const TEXT_HISTORY_CAP: usize = 100;

fn text_history_push(stack: &mut Vec<TextUndoSnapshot>, snapshot: TextUndoSnapshot) {
    stack.push(snapshot);
    if stack.len() > TEXT_HISTORY_CAP {
        stack.remove(0);
    }
}

impl TextHistoryData {
    /// Records the pre-edit `snapshot`; returns whether it was pushed
    /// (false when the edit coalesces into the run already recorded).
    /// Recording clears the redo stack.
    fn record(&mut self, snapshot: TextUndoSnapshot, run: Option<EditRun>) -> bool {
        if run.is_some() && self.run == run {
            return false;
        }
        text_history_push(&mut self.past, snapshot);
        self.future.clear();
        self.run = run;
        true
    }

    /// Undoes a just-recorded step whose edit turned out to be a no-op.
    fn rollback(&mut self, pushed: bool) {
        if pushed {
            self.past.pop();
        }
    }

    fn undo(&mut self, current: TextUndoSnapshot) -> Option<TextUndoSnapshot> {
        let snapshot = self.past.pop()?;
        text_history_push(&mut self.future, current);
        self.run = None;
        Some(snapshot)
    }

    fn redo(&mut self, current: TextUndoSnapshot) -> Option<TextUndoSnapshot> {
        let snapshot = self.future.pop()?;
        text_history_push(&mut self.past, current);
        self.run = None;
        Some(snapshot)
    }
}

/// Clone-shared undo history (the same resident-state pattern as
/// `TextViewport`): [`TextField::engine`] views share their resident
/// field's history, so edits made through a temporary engine still
/// record into the field the host keeps.
type TextHistory = Rc<RefCell<TextHistoryData>>;

fn new_text_history() -> TextHistory {
    Rc::new(RefCell::new(TextHistoryData::default()))
}

/// A single-line text field: value-level editing engine over a plain
/// `String` plus its selection anchor/caret and IME marked range, and —
/// on an owned snapshot ([`owned`](TextField::owned)) — the complete
/// input control: the editable-text painter (placeholder/caret/selection)
/// inside a scrolling text hitbox. Like `NumberField`, rendering clones
/// the live values into the owned form; the borrowed form is the editing
/// engine hosts drive from their key/IME pipeline.
///
/// A resident field (`TextField<'static>`, via [`default`](TextField::default)
/// / [`with_text`](TextField::with_text)) owns its text and selection for
/// as long as the host struct lives: hosts store one instance per field
/// and read the value with [`text`](TextField::text), write it with
/// [`set_text`](TextField::set_text), render a
/// [`snapshot`](TextField::snapshot), and run the engine over it with
/// [`engine`](TextField::engine). Fields whose text must stay in host
/// storage (persisted settings, `Zeroizing` credentials, document
/// buffers) instead keep a resident instance for selection/IME state
/// only and drive it with [`engine_with_text`](TextField::engine_with_text)
/// / [`snapshot_with_text`](TextField::snapshot_with_text). Deliberately
/// tied to no host widget: it knows no fields, focus handles, caret blink
/// or views; the editor applies editing keys
/// ([`apply_key`](TextField::apply_key)) and IME replacements, keeping
/// anchor/cursor/marked consistent.
pub struct TextField<'a> {
    store: TextFieldStore<'a>,
    id: ElementId,
    display: String,
    focused: bool,
    paint_selection: Option<(usize, usize)>,
    caret_visible: bool,
    colors: EditableTextColors,
    align_right: bool,
    viewport: TextViewport,
    history: TextHistory,
    hitbox_cursor: Option<usize>,
    style: StyleRefinement,
    on_down: Rc<dyn Fn(usize, &MouseDownEvent, &mut Window, &mut App)>,
    on_drag: Rc<dyn Fn(usize, &mut App)>,
    on_up: Rc<dyn Fn(&mut App)>,
}

enum TextFieldStore<'a> {
    Borrowed {
        text: &'a mut String,
        anchor: &'a mut usize,
        cursor: &'a mut usize,
        marked: &'a mut Option<Range<usize>>,
    },
    Owned {
        text: String,
        anchor: usize,
        cursor: usize,
        marked: Option<Range<usize>>,
    },
}

impl<'a> TextField<'a> {
    /// Editing-engine view over borrowed host state.
    pub fn new(
        text: &'a mut String,
        anchor: &'a mut usize,
        cursor: &'a mut usize,
        marked: &'a mut Option<Range<usize>>,
    ) -> Self {
        Self::bare(TextFieldStore::Borrowed {
            text,
            anchor,
            cursor,
            marked,
        })
    }

    /// Owned snapshot for rendering; clone the live values in.
    pub fn owned(
        text: String,
        anchor: usize,
        cursor: usize,
        marked: Option<Range<usize>>,
    ) -> Self {
        Self::bare(TextFieldStore::Owned {
            text,
            anchor,
            cursor,
            marked,
        })
    }

    fn bare(store: TextFieldStore<'a>) -> Self {
        Self {
            store,
            id: "".into(),
            display: String::new(),
            focused: false,
            paint_selection: None,
            caret_visible: false,
            colors: EditableTextColors {
                text: Hsla::default(),
                caret: Hsla::default(),
                selection: Hsla::default(),
                selection_text: Hsla::default(),
                placeholder: Hsla::default(),
            },
            align_right: false,
            viewport: TextViewport::default(),
            history: new_text_history(),
            hitbox_cursor: None,
            style: StyleRefinement::default(),
            on_down: Rc::new(|_, _, _, _| {}),
            on_drag: Rc::new(|_, _| {}),
            on_up: Rc::new(|_| {}),
        }
    }

    /// The edited text (borrowed host state or owned snapshot).
    pub fn text(&self) -> &String {
        match &self.store {
            TextFieldStore::Borrowed { text, .. } => text,
            TextFieldStore::Owned { text, .. } => text,
        }
    }

    fn text_mut(&mut self) -> &mut String {
        match &mut self.store {
            TextFieldStore::Borrowed { text, .. } => text,
            TextFieldStore::Owned { text, .. } => text,
        }
    }

    /// Selection anchor byte offset.
    pub fn anchor(&self) -> usize {
        match &self.store {
            TextFieldStore::Borrowed { anchor, .. } => **anchor,
            TextFieldStore::Owned { anchor, .. } => *anchor,
        }
    }

    /// Caret byte offset.
    pub fn cursor(&self) -> usize {
        match &self.store {
            TextFieldStore::Borrowed { cursor, .. } => **cursor,
            TextFieldStore::Owned { cursor, .. } => *cursor,
        }
    }

    /// IME marked (composing) range, if any.
    pub fn marked(&self) -> &Option<Range<usize>> {
        match &self.store {
            TextFieldStore::Borrowed { marked, .. } => marked,
            TextFieldStore::Owned { marked, .. } => marked,
        }
    }

    pub fn set_anchor(&mut self, anchor: usize) {
        match &mut self.store {
            TextFieldStore::Borrowed { anchor: a, .. } => **a = anchor,
            TextFieldStore::Owned { anchor: a, .. } => *a = anchor,
        }
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        match &mut self.store {
            TextFieldStore::Borrowed { cursor: c, .. } => **c = cursor,
            TextFieldStore::Owned { cursor: c, .. } => *c = cursor,
        }
    }

    pub fn clear_marked(&mut self) {
        *self.marked_mut() = None;
    }

    /// Replaces the IME marked (composing) range.
    pub fn set_marked(&mut self, marked: Option<Range<usize>>) {
        *self.marked_mut() = marked;
    }

    /// Stores a selection without clamping: offsets are interpreted
    /// against the field's text when read ([`selection_for`]), so this is
    /// also correct for resident instances whose text lives elsewhere.
    pub fn set_selection(&mut self, anchor: usize, cursor: usize) {
        self.set_anchor(anchor);
        self.set_cursor(cursor);
    }

    /// Selects the whole field text.
    pub fn select_all(&mut self) {
        let len = self.text().len();
        self.set_selection(0, len);
    }

    /// Collapses the selection to the end of the field text.
    pub fn move_to_end(&mut self) {
        let len = self.text().len();
        self.set_selection(len, len);
    }

    /// `(anchor, cursor)` snapped to character boundaries of `text`,
    /// which may be the field's own text or an externally stored value.
    #[must_use]
    pub fn selection_for(&self, text: &str) -> (usize, usize) {
        clamped_selection(text, self.anchor(), self.cursor())
    }

    /// Replaces the text wholesale: caret collapses to the end of the new
    /// value and any IME marked range is dropped.
    pub fn set_text(&mut self, text: impl Into<String>) {
        let text = text.into();
        let end = text.len();
        *self.text_mut() = text;
        self.set_anchor(end);
        self.set_cursor(end);
        self.clear_marked();
        self.clear_history();
    }

    /// Empties the field and resets selection and marked range.
    pub fn clear(&mut self) {
        self.text_mut().clear();
        self.set_anchor(0);
        self.set_cursor(0);
        self.clear_marked();
        self.clear_history();
    }

    /// Editing engine over this resident field's own stored text and
    /// selection: the borrowed form of an owned instance, for hosts that
    /// keep the field itself as long-lived state.
    pub fn engine(&mut self) -> TextField<'_> {
        let history = self.history.clone();
        let mut view = match &mut self.store {
            TextFieldStore::Owned {
                text,
                anchor,
                cursor,
                marked,
            } => TextField::new(text, anchor, cursor, marked),
            TextFieldStore::Borrowed {
                text,
                anchor,
                cursor,
                marked,
            } => TextField::new(&mut **text, &mut **anchor, &mut **cursor, &mut **marked),
        };
        view.history = history;
        view
    }

    /// Editing engine over externally stored text with this instance's
    /// selection and IME marked range. The instance's own text slot is
    /// unused; hosts keep the value in their domain storage (persisted
    /// settings, credential buffers, document buffers) and let the field
    /// own the selection state only.
    pub fn engine_with_text<'b>(&'b mut self, text: &'b mut String) -> TextField<'b> {
        let history = self.history.clone();
        let mut view = match &mut self.store {
            TextFieldStore::Owned {
                anchor,
                cursor,
                marked,
                ..
            } => TextField::new(text, anchor, cursor, marked),
            TextFieldStore::Borrowed {
                anchor,
                cursor,
                marked,
                ..
            } => TextField::new(text, &mut **anchor, &mut **cursor, &mut **marked),
        };
        view.history = history;
        view
    }

    /// [`engine_with_text`](TextField::engine_with_text) with the caret
    /// also stored externally (a document cursor the host persists),
    /// while anchor and marked range stay with this instance.
    pub fn engine_with_text_and_cursor<'b>(
        &'b mut self,
        text: &'b mut String,
        cursor: &'b mut usize,
    ) -> TextField<'b> {
        let history = self.history.clone();
        let mut view = match &mut self.store {
            TextFieldStore::Owned {
                anchor, marked, ..
            } => TextField::new(text, anchor, cursor, marked),
            TextFieldStore::Borrowed {
                anchor, marked, ..
            } => TextField::new(text, &mut **anchor, cursor, &mut **marked),
        };
        view.history = history;
        view
    }

    /// Runs host-specific editing logic over a [`TextEdit`] view of this
    /// field (e.g. password no-copy rules or length caps the generic
    /// [`apply_key`](TextField::apply_key) does not know). The edit is
    /// recorded for undo under `run` (see [`edit_run_for_key`]); a run
    /// that leaves the text unchanged records nothing.
    pub fn with_edit<R>(
        &mut self,
        run: Option<EditRun>,
        f: impl FnOnce(&mut TextEdit<'_>) -> R,
    ) -> R {
        let before = self.text().clone();
        let pushed = self.record_edit_inner(run);
        let (text, anchor, cursor) = self.refs_mut();
        let mut edit = TextEdit::new(text, anchor, cursor);
        let result = f(&mut edit);
        if pushed && *self.text() == before {
            self.history.borrow_mut().rollback(pushed);
        }
        result
    }

    /// Owned snapshot of this field's current text and selection, ready
    /// for the rendering builders. The resident instance stays in place.
    #[must_use]
    pub fn snapshot(&self) -> TextField<'static> {
        TextField {
            store: TextFieldStore::Owned {
                text: self.text().clone(),
                anchor: self.anchor(),
                cursor: self.cursor(),
                marked: self.marked().clone(),
            },
            id: self.id.clone(),
            display: self.display.clone(),
            focused: self.focused,
            paint_selection: self.paint_selection,
            caret_visible: self.caret_visible,
            colors: self.colors,
            align_right: self.align_right,
            viewport: self.viewport.clone(),
            history: self.history.clone(),
            hitbox_cursor: self.hitbox_cursor,
            style: self.style.clone(),
            on_down: self.on_down.clone(),
            on_drag: self.on_drag.clone(),
            on_up: self.on_up.clone(),
        }
    }

    /// [`snapshot`](TextField::snapshot) with the text replaced by an
    /// externally stored value; selection and marked range are clamped
    /// to it. For resident instances whose text lives in host storage.
    #[must_use]
    pub fn snapshot_with_text(&self, text: String) -> TextField<'static> {
        let (anchor, cursor) = self.selection_for(&text);
        let marked = self.marked().as_ref().and_then(|range| {
            let start = floor_boundary(&text, range.start);
            let end = floor_boundary(&text, range.end);
            (start <= end).then_some(start..end)
        });
        let mut snap = self.snapshot();
        if let TextFieldStore::Owned {
            text: slot_text,
            anchor: slot_anchor,
            cursor: slot_cursor,
            marked: slot_marked,
        } = &mut snap.store
        {
            *slot_text = text;
            *slot_anchor = anchor;
            *slot_cursor = cursor;
            *slot_marked = marked;
        }
        snap
    }

    fn refs_mut(&mut self) -> (&mut String, &mut usize, &mut usize) {
        match &mut self.store {
            TextFieldStore::Borrowed {
                text,
                anchor,
                cursor,
                ..
            } => (text, anchor, cursor),
            TextFieldStore::Owned {
                text,
                anchor,
                cursor,
                ..
            } => (text, anchor, cursor),
        }
    }

    fn marked_mut(&mut self) -> &mut Option<Range<usize>> {
        match &mut self.store {
            TextFieldStore::Borrowed { marked, .. } => marked,
            TextFieldStore::Owned { marked, .. } => marked,
        }
    }

    fn undo_snapshot(&self) -> TextUndoSnapshot {
        TextUndoSnapshot {
            text: self.text().clone(),
            anchor: self.anchor(),
            cursor: self.cursor(),
            marked: self.marked().clone(),
        }
    }

    fn record_edit_inner(&mut self, run: Option<EditRun>) -> bool {
        let snapshot = self.undo_snapshot();
        self.history.borrow_mut().record(snapshot, run)
    }

    fn restore_undo_snapshot(&mut self, snapshot: TextUndoSnapshot) {
        let (anchor, cursor) = clamped_selection(&snapshot.text, snapshot.anchor, snapshot.cursor);
        *self.text_mut() = snapshot.text;
        self.set_anchor(anchor);
        self.set_cursor(cursor);
        *self.marked_mut() = snapshot.marked;
    }

    /// Records the pre-edit state for undo, for hosts whose text lives
    /// outside the field (the [`engine_with_text`](TextField::engine_with_text)
    /// pattern driving edits on a working clone): `current_text` is the
    /// text about to be replaced; selection/marked come from this
    /// instance. Routed edits through this field's engine views record
    /// automatically and need no explicit call.
    pub fn record_edit(&mut self, current_text: &str, run: Option<EditRun>) {
        let snapshot = TextUndoSnapshot {
            text: current_text.to_owned(),
            anchor: self.anchor(),
            // UFCS: `Styled::cursor(self, …)` shadows the inherent
            // `cursor(&self)` for by-value method probes on `&mut self`.
            cursor: TextField::cursor(self),
            marked: self.marked().clone(),
        };
        self.history.borrow_mut().record(snapshot, run);
    }

    /// Records one IME edit for undo: consecutive marked (composing)
    /// updates and the final commit coalesce into a single step.
    pub fn record_ime_edit(&mut self, current_text: &str, marked: bool) {
        self.record_edit(current_text, Some(EditRun::Ime));
        if !marked {
            self.history.borrow_mut().run = None;
        }
    }

    /// Ctrl+Z: restores the state before the last recorded edit and
    /// remembers the current state for redo. Returns whether a step ran.
    /// Operates on this view's text storage — resident fields with
    /// externally stored text undo through their
    /// [`engine_with_text`](TextField::engine_with_text) view.
    pub fn undo(&mut self) -> bool {
        let current = self.undo_snapshot();
        let Some(snapshot) = self.history.borrow_mut().undo(current) else {
            return false;
        };
        self.restore_undo_snapshot(snapshot);
        true
    }

    /// Ctrl+Shift+Z counterpart of [`undo`](TextField::undo).
    pub fn redo(&mut self) -> bool {
        let current = self.undo_snapshot();
        let Some(snapshot) = self.history.borrow_mut().redo(current) else {
            return false;
        };
        self.restore_undo_snapshot(snapshot);
        true
    }

    /// Whether an undo step is available.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.history.borrow().past.is_empty()
    }

    /// Whether a redo step is available.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.history.borrow().future.is_empty()
    }

    /// Drops all recorded steps (programmatic text replacement through
    /// [`set_text`](TextField::set_text) / [`clear`](TextField::clear)
    /// calls this; hosts loading a new value into the field may too).
    pub fn clear_history(&mut self) {
        *self.history.borrow_mut() = TextHistoryData::default();
    }

    /// `(anchor, cursor)` snapped to character boundaries of `text`.
    #[must_use]
    pub fn selection(&self) -> (usize, usize) {
        clamped_selection(self.text(), self.anchor(), self.cursor())
    }

    /// Applies one editing keystroke: single-line semantics, or multi-line
    /// when `multiline` holds. Clearing the marked range and any
    /// caret/notification reaction is the caller's tail.
    pub fn apply_key<V>(&mut self, ks: &Keystroke, cx: &mut Context<V>, multiline: bool)
    where
        V: 'static,
    {
        if crate::event::is_undo_key(ks) {
            self.undo();
            return;
        }
        if crate::event::is_redo_key(ks) {
            self.redo();
            return;
        }
        let before = self.text().clone();
        let pushed = self.record_edit_inner(edit_run_for_key(ks));
        let (text, anchor, cursor) = self.refs_mut();
        if multiline {
            apply_multiline_key(text, anchor, cursor, ks, cx);
        } else {
            TextEdit::new(text, anchor, cursor).apply_single_line(ks, cx);
        }
        if pushed && *self.text() == before {
            self.history.borrow_mut().rollback(pushed);
        }
    }

    fn store_ime_edit(&mut self, edit: ImeEdit) -> ImeEdit {
        self.set_anchor(edit.anchor);
        self.set_cursor(edit.cursor);
        *self.marked_mut() = edit.marked.clone();
        edit
    }

    /// Commits a single-line IME replacement; `marked` is the effective
    /// composing range to resolve against (the caller applies any gating
    /// of its own marked range). Stores the resulting selection/marked
    /// range on success.
    #[allow(clippy::too_many_arguments)]
    pub fn ime_replace(
        &mut self,
        marked: Option<Range<usize>>,
        range: Option<Range<usize>>,
        replacement: &str,
        mark: bool,
        new_selection: Option<Range<usize>>,
    ) -> Option<ImeEdit> {
        let before = self.text().clone();
        let pushed = self.record_edit_inner(Some(EditRun::Ime));
        let selection = self.selection();
        let edit = commit_ime_single_line(
            self.text_mut(),
            range,
            marked,
            selection,
            replacement,
            mark,
            new_selection,
        );
        match edit {
            Some(edit) => {
                let stored = self.store_ime_edit(edit);
                if !mark {
                    self.history.borrow_mut().run = None;
                    if pushed && *self.text() == before {
                        self.history.borrow_mut().rollback(pushed);
                    }
                }
                Some(stored)
            }
            None => {
                self.history.borrow_mut().rollback(pushed);
                self.history.borrow_mut().run = None;
                None
            }
        }
    }

    /// Multi-line variant of [`ime_replace`](TextField::ime_replace):
    /// the replacement keeps its line breaks (normalized).
    #[allow(clippy::too_many_arguments)]
    pub fn ime_replace_multiline(
        &mut self,
        marked: Option<Range<usize>>,
        range: Option<Range<usize>>,
        replacement: &str,
        mark: bool,
        new_selection: Option<Range<usize>>,
    ) -> Option<ImeEdit> {
        let clean = normalize_newlines(replacement);
        let before = self.text().clone();
        let pushed = self.record_edit_inner(Some(EditRun::Ime));
        let selection = self.selection();
        let edit = commit_ime(
            self.text_mut(),
            range,
            marked,
            selection,
            &clean,
            mark,
            new_selection,
        );
        match edit {
            Some(edit) => {
                let stored = self.store_ime_edit(edit);
                if !mark {
                    self.history.borrow_mut().run = None;
                    if pushed && *self.text() == before {
                        self.history.borrow_mut().rollback(pushed);
                    }
                }
                Some(stored)
            }
            None => {
                self.history.borrow_mut().rollback(pushed);
                self.history.borrow_mut().run = None;
                None
            }
        }
    }

    /// Hitbox element id (rendering).
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    /// Text shown while not live-editing (placeholder or translated value).
    pub fn display(mut self, display: String) -> Self {
        self.display = display;
        self
    }

    /// Whether the live text is shown with caret/selection painting.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Already-resolved painted selection range, if any.
    pub fn paint_selection(mut self, selection: Option<(usize, usize)>) -> Self {
        self.paint_selection = selection;
        self
    }

    /// Whether the caret quad is painted while live-editing.
    pub fn caret_visible(mut self, caret_visible: bool) -> Self {
        self.caret_visible = caret_visible;
        self
    }

    /// Painter colors (see `EditableTextColors::from_ui`).
    pub fn colors(mut self, colors: EditableTextColors) -> Self {
        self.colors = colors;
        self
    }

    /// Right-align the scrolled text (numeric fields).
    pub fn align_right(mut self, align_right: bool) -> Self {
        self.align_right = align_right;
        self
    }

    /// Persistent text viewport shared across frames.
    pub fn viewport(mut self, viewport: TextViewport) -> Self {
        self.viewport = viewport;
        self
    }

    /// Byte cursor the hitbox keeps visible while scrolling.
    pub fn hitbox_cursor(mut self, cursor: Option<usize>) -> Self {
        self.hitbox_cursor = cursor;
        self
    }

    pub fn on_down(
        mut self,
        handler: impl Fn(usize, &MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_down = Rc::new(handler);
        self
    }

    pub fn on_drag(mut self, handler: impl Fn(usize, &mut App) + 'static) -> Self {
        self.on_drag = Rc::new(handler);
        self
    }

    pub fn on_up(mut self, handler: impl Fn(&mut App) + 'static) -> Self {
        self.on_up = Rc::new(handler);
        self
    }
}

impl Styled for TextField<'_> {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl TextField<'static> {
    /// Resident field holding `text`, caret collapsed at its end.
    #[must_use]
    pub fn with_text(text: impl Into<String>) -> Self {
        let text = text.into();
        let end = text.len();
        Self::owned(text, end, end, None)
    }
}

impl Default for TextField<'static> {
    fn default() -> Self {
        Self::owned(String::new(), 0, 0, None)
    }
}

impl From<String> for TextField<'static> {
    fn from(text: String) -> Self {
        Self::with_text(text)
    }
}

impl From<&str> for TextField<'static> {
    fn from(text: &str) -> Self {
        Self::with_text(text.to_string())
    }
}

impl From<&String> for TextField<'static> {
    fn from(text: &String) -> Self {
        Self::with_text(text.clone())
    }
}

/// A resident `TextField` reads like its text for host logic (length,
/// trimming, cloning the value out as a `String`); editing still goes
/// through the field's own methods so selection state stays consistent.
impl std::ops::Deref for TextField<'_> {
    type Target = String;

    fn deref(&self) -> &String {
        self.text()
    }
}

impl std::ops::DerefMut for TextField<'_> {
    fn deref_mut(&mut self) -> &mut String {
        self.text_mut()
    }
}

impl std::fmt::Display for TextField<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.text())
    }
}

impl std::fmt::Debug for TextField<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TextField")
            .field("text", self.text())
            .field("anchor", &self.anchor())
            .field("cursor", &self.cursor())
            .field("marked", self.marked())
            .finish()
    }
}

impl PartialEq for TextField<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.text() == other.text()
    }
}

impl Eq for TextField<'_> {}

impl PartialEq<str> for TextField<'_> {
    fn eq(&self, other: &str) -> bool {
        self.text().as_str() == other
    }
}

impl PartialEq<&str> for TextField<'_> {
    fn eq(&self, other: &&str) -> bool {
        self.text().as_str() == *other
    }
}

impl PartialEq<String> for TextField<'_> {
    fn eq(&self, other: &String) -> bool {
        self.text() == other
    }
}

impl PartialEq<&String> for TextField<'_> {
    fn eq(&self, other: &&String) -> bool {
        self.text() == *other
    }
}

/// Element wrapper for `TextField`, manually delegating
/// layout/prepaint/paint to the rendered hitbox — the same pattern as
/// `NumberFieldElement`.
///
/// Rendering is restricted to the owned `'static` form: `gpui::Element`
/// requires `'static`, and the borrowed form is an editing engine hosts
/// drive directly, never a renderable — hosts render
/// [`snapshot`](TextField::snapshot) / [`owned`](TextField::owned).
pub struct TextFieldElement {
    field: Option<TextField<'static>>,
    element: Option<AnyElement>,
}

impl TextFieldElement {
    fn element(&mut self, window: &mut Window, cx: &mut App) -> &mut AnyElement {
        if self.element.is_none() {
            let field = self.field.take().expect("TextField must not render twice");
            self.element = Some(gpui::RenderOnce::render(field, window, cx).into_any_element());
        }
        self.element.as_mut().expect("element just rendered")
    }
}

impl gpui::Element for TextFieldElement {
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
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        <AnyElement as gpui::Element>::request_layout(self.element(window, cx), id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector_id: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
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
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        <AnyElement as gpui::Element>::paint(self.element(window, cx), id, inspector_id, bounds, request_layout, prepaint, window, cx);
    }
}

impl gpui::IntoElement for TextField<'static> {
    type Element = TextFieldElement;

    fn into_element(self) -> Self::Element {
        TextFieldElement {
            field: Some(self),
            element: None,
        }
    }
}

impl gpui::RenderOnce for TextField<'static> {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let Self {
            store,
            id,
            display,
            focused,
            paint_selection,
            caret_visible,
            colors,
            align_right,
            viewport,
            history: _,
            hitbox_cursor,
            style,
            on_down,
            on_drag,
            on_up,
        } = self;
        let (text, cursor) = match store {
            TextFieldStore::Borrowed { text, cursor, .. } => ((*text).clone(), *cursor),
            TextFieldStore::Owned { text, cursor, .. } => (text, cursor),
        };
        let content = crate::form::editable_text_content(
            &text,
            &display,
            focused,
            cursor,
            paint_selection,
            caret_visible,
            colors,
        );
        let mut el = ScrollingTextHitbox::new(id, text, content, align_right, viewport, hitbox_cursor)
            .on_down(move |pos, ev, window, cx| on_down(pos, ev, window, cx))
            .on_drag(move |pos, cx| on_drag(pos, cx))
            .on_up(move |cx| on_up(cx));
        el.style().refine(&style);
        el
    }
}

/// A numeric text field: the in-progress text plus its selection
/// anchor/caret, and — on a clone prepared for rendering — the complete
/// input control (value hitbox, stepper rail, hover tracking; see the
/// builder methods and the `RenderOnce` impl). Parsing, committing and
/// stepping policy stay with the owning control.
///
/// Like [`TextField`], a host keeps one resident instance per numeric
/// field for as long as it lives: beginning an edit session calls
/// [`set_text`](NumberField::set_text) with the bound value's text,
/// editing runs over the instance itself ([`apply_key`](NumberField::apply_key)),
/// committing reads [`text`](NumberField::text) back and writes the
/// validated value, and rendering paints a
/// [`snapshot`](NumberField::snapshot) (or a fresh instance built from
/// the bound value while the field is not being edited). `F` is the
/// caller's field identity (`&'static str`, an enum, …), stored verbatim.
pub struct NumberField<F> {
    pub field: F,
    text: String,
    cursor: usize,
    anchor: usize,
    // Rendered-control state, set through the builder methods below on the
    // clone being painted; the stored draft itself stays value-level.
    ui: Option<UiTokens>,
    dark: bool,
    id_base: String,
    value_id: Option<String>,
    viewport: crate::TextViewport,
    history: TextHistory,
    width: f32,
    height: f32,
    focused: bool,
    window_active: bool,
    caret_visible: bool,
    at_min: bool,
    at_max: bool,
    unit_suffix: Option<&'static str>,
    step_tooltips: Option<(&'static str, &'static str)>,
    overlay: Option<AnyElement>,
    on_down: Rc<dyn Fn(usize, &MouseDownEvent, &mut Window, &mut App)>,
    on_drag: Rc<dyn Fn(usize, &mut App)>,
    on_up: Rc<dyn Fn(&mut App)>,
    on_press: Rc<dyn Fn(&mut Window, &mut App)>,
    on_step: Rc<dyn Fn(bool, bool, &mut Window, &mut App)>,
    on_wheel: Rc<dyn Fn(f32, bool, &Window, &mut App) -> bool>,
}

impl<F: Clone> Clone for NumberField<F> {
    fn clone(&self) -> Self {
        Self {
            field: self.field.clone(),
            text: self.text.clone(),
            cursor: self.cursor,
            anchor: self.anchor,
            ui: self.ui,
            dark: self.dark,
            id_base: self.id_base.clone(),
            value_id: self.value_id.clone(),
            viewport: self.viewport.clone(),
            history: self.history.clone(),
            width: self.width,
            height: self.height,
            focused: self.focused,
            window_active: self.window_active,
            caret_visible: self.caret_visible,
            at_min: self.at_min,
            at_max: self.at_max,
            unit_suffix: self.unit_suffix,
            step_tooltips: self.step_tooltips,
            // `AnyElement` is not `Clone`; the overlay is render-only and
            // is set through `.overlay(...)` on the clone being painted,
            // so a cloned draft never carries one.
            overlay: None,
            on_down: self.on_down.clone(),
            on_drag: self.on_drag.clone(),
            on_up: self.on_up.clone(),
            on_press: self.on_press.clone(),
            on_step: self.on_step.clone(),
            on_wheel: self.on_wheel.clone(),
        }
    }
}

/// Outcome of feeding one key to [`NumberField::apply_key`]: the draft
/// edited in place, or a key the owning control must commit/step itself
/// (stepping policy — ranges, live value writes — stays with the caller).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NumberKeyAction {
    /// The key edited the draft (or was a no-op command); text, selection
    /// and clipboard side effects are already applied.
    Edited,
    /// Enter: the caller commits the draft and clears the active field.
    Commit,
    /// Arrow up/down: the caller commits, steps by this delta (multiplied
    /// by 10 with Shift) and rebuilds the draft.
    Step(i32),
}

impl<F> NumberField<F> {
    pub fn new(field: F, text: String) -> Self {
        let cursor = text.len();
        Self {
            field,
            text,
            cursor,
            anchor: cursor,
            ui: None,
            dark: false,
            id_base: String::new(),
            value_id: None,
            viewport: crate::TextViewport::default(),
            history: new_text_history(),
            width: 0.0,
            height: 0.0,
            focused: false,
            window_active: false,
            caret_visible: false,
            at_min: false,
            at_max: false,
            unit_suffix: None,
            step_tooltips: None,
            overlay: None,
            on_down: Rc::new(|_, _, _, _| {}),
            on_drag: Rc::new(|_, _| {}),
            on_up: Rc::new(|_| {}),
            on_press: Rc::new(|_, _| {}),
            on_step: Rc::new(|_, _, _, _| {}),
            on_wheel: Rc::new(|_, _, _, _| false),
        }
    }

    /// The in-progress draft text.
    pub fn text(&self) -> &String {
        &self.text
    }

    /// Caret byte offset within the draft text.
    pub fn cursor(&self) -> usize {
        self.cursor
    }

    /// Selection anchor byte offset within the draft text.
    pub fn anchor(&self) -> usize {
        self.anchor
    }

    pub fn set_cursor(&mut self, cursor: usize) {
        self.cursor = cursor;
    }

    pub fn set_anchor(&mut self, anchor: usize) {
        self.anchor = anchor;
    }

    /// Stores a selection without clamping; reads clamp to the draft text.
    pub fn set_selection(&mut self, anchor: usize, cursor: usize) {
        self.anchor = anchor;
        self.cursor = cursor;
    }

    /// Selects the whole draft text.
    pub fn select_all(&mut self) {
        self.anchor = 0;
        self.cursor = self.text.len();
    }

    /// Collapses the selection to the end of the draft text.
    pub fn move_to_end(&mut self) {
        self.anchor = self.text.len();
        self.cursor = self.anchor;
    }

    /// Replaces the draft text wholesale (the edit-session begin: the
    /// host feeds the bound value's text in) with the caret collapsed
    /// to the end.
    pub fn set_text(&mut self, text: impl Into<String>) {
        self.text = text.into();
        self.move_to_end();
        self.clear_history();
    }

    fn undo_snapshot(&self) -> TextUndoSnapshot {
        TextUndoSnapshot {
            text: self.text.clone(),
            anchor: self.anchor,
            cursor: self.cursor,
            marked: None,
        }
    }

    fn record_number_edit(&mut self, run: Option<EditRun>) -> bool {
        let snapshot = self.undo_snapshot();
        self.history.borrow_mut().record(snapshot, run)
    }

    /// Ctrl+Z: restores the draft state before the last recorded edit.
    /// Returns whether a step ran.
    pub fn undo(&mut self) -> bool {
        let current = self.undo_snapshot();
        let Some(snapshot) = self.history.borrow_mut().undo(current) else {
            return false;
        };
        let (anchor, cursor) = clamped_selection(&snapshot.text, snapshot.anchor, snapshot.cursor);
        self.text = snapshot.text;
        self.anchor = anchor;
        self.cursor = cursor;
        true
    }

    /// Ctrl+Shift+Z counterpart of [`undo`](NumberField::undo).
    pub fn redo(&mut self) -> bool {
        let current = self.undo_snapshot();
        let Some(snapshot) = self.history.borrow_mut().redo(current) else {
            return false;
        };
        let (anchor, cursor) = clamped_selection(&snapshot.text, snapshot.anchor, snapshot.cursor);
        self.text = snapshot.text;
        self.anchor = anchor;
        self.cursor = cursor;
        true
    }

    /// Whether an undo step is available.
    #[must_use]
    pub fn can_undo(&self) -> bool {
        !self.history.borrow().past.is_empty()
    }

    /// Whether a redo step is available.
    #[must_use]
    pub fn can_redo(&self) -> bool {
        !self.history.borrow().future.is_empty()
    }

    /// Drops all recorded steps (called by
    /// [`set_text`](NumberField::set_text): a new edit session's draft
    /// starts with a clean history).
    pub fn clear_history(&mut self) {
        *self.history.borrow_mut() = TextHistoryData::default();
    }

    /// Render-ready copy of this resident instance: the live draft text
    /// and selection plus render-only state defaults. The resident
    /// instance itself stays in place; per-frame builder calls
    /// (theme, callbacks, …) apply to the snapshot.
    #[must_use]
    pub fn snapshot(&self) -> Self
    where
        F: Clone,
    {
        self.clone()
    }

    /// Selection range, clamped onto `text` boundaries.
    pub fn selection(&self) -> Range<usize> {
        let lo = self.anchor.min(self.cursor).min(self.text.len());
        let hi = self.anchor.max(self.cursor).min(self.text.len());
        lo..hi
    }

    /// Moves the caret by grapheme (or to the selection edge when a
    /// selection is collapsed by an unextended left/right), Home or End.
    pub fn move_cursor(&mut self, key: &str, extend: bool) {
        let selected = self.selection();
        let next = match key {
            "left" | "arrowleft" => {
                if !extend && !selected.is_empty() {
                    selected.start
                } else {
                    previous_grapheme(&self.text, self.cursor)
                }
            }
            "right" | "arrowright" => {
                if !extend && !selected.is_empty() {
                    selected.end
                } else {
                    next_grapheme(&self.text, self.cursor)
                }
            }
            "home" => 0,
            "end" => self.text.len(),
            _ => self.cursor,
        };
        self.cursor = next;
        if !extend {
            self.anchor = next;
        }
    }

    /// Applies one draft action: `select-all`, a movement key, `backspace`,
    /// `delete`, or `insert` of `insert` filtered to digits (plus a single
    /// `.` when `allow_decimal`), capped at 32 inserted characters.
    pub fn edit(&mut self, action: &str, insert: Option<&str>, allow_decimal: bool) {
        match action {
            "select-all" => {
                self.anchor = 0;
                self.cursor = self.text.len();
            }
            "left" | "arrowleft" | "right" | "arrowright" | "home" | "end" => {
                self.move_cursor(action, false);
            }
            "backspace" | "delete" => {
                let selected = self.selection();
                let range = if !selected.is_empty() {
                    selected
                } else if action == "backspace" {
                    previous_grapheme(&self.text, self.cursor)..self.cursor
                } else {
                    self.cursor..next_grapheme(&self.text, self.cursor)
                };
                self.text.replace_range(range.clone(), "");
                self.cursor = range.start;
                self.anchor = range.start;
            }
            "insert" => {
                let Some(input) = insert else { return };
                let selected = self.selection();
                let unselected = format!(
                    "{}{}",
                    &self.text[..selected.start],
                    &self.text[selected.end..]
                );
                let mut seen_dot = unselected.contains('.');
                let clean: String = input
                    .chars()
                    .filter(|c| {
                        if c.is_ascii_digit() {
                            true
                        } else if *c == '.' && allow_decimal && !seen_dot {
                            seen_dot = true;
                            true
                        } else {
                            false
                        }
                    })
                    .take(32)
                    .collect();
                if !clean.is_empty() {
                    self.text.replace_range(selected.clone(), &clean);
                    self.cursor = selected.start + clean.len();
                    self.anchor = self.cursor;
                }
            }
            _ => {}
        }
    }

    /// Feeds one key event to the draft: Enter and arrow-up/down are
    /// reported back ([`NumberKeyAction::Commit`] / [`NumberKeyAction::Step`])
    /// for the caller to commit and step; every other key edits the draft
    /// directly (select-all, copy/cut, paste of `pasted`, caret movement,
    /// backspace/delete, digit insertion filtered by `edit`). This is the
    /// one number-key pipeline shared by every number-field host.
    pub fn apply_key(
        &mut self,
        key: &Keystroke,
        pasted: Option<&str>,
        decimal: bool,
        cx: &mut App,
    ) -> NumberKeyAction {
        let name = key.key.to_ascii_lowercase();
        if crate::event::is_enter_key(key) {
            return NumberKeyAction::Commit;
        }
        if crate::event::is_up_key(key) || crate::event::is_down_key(key) {
            let mult = if key.modifiers.shift { 10 } else { 1 };
            let delta = if crate::event::is_up_key(key) {
                mult
            } else {
                -mult
            };
            return NumberKeyAction::Step(delta);
        }
        if crate::event::is_undo_key(key) {
            self.undo();
            return NumberKeyAction::Edited;
        }
        if crate::event::is_redo_key(key) {
            self.redo();
            return NumberKeyAction::Edited;
        }
        let before = self.text.clone();
        let pushed = self.record_number_edit(edit_run_for_key(key));
        let command = key.modifiers.control || key.modifiers.platform;
        if command && name == "a" {
            self.edit("select-all", None, decimal);
        } else if command && matches!(name.as_str(), "c" | "x") {
            let range = self.selection();
            if !range.is_empty() {
                let copied = self.text[range.clone()].to_string();
                cx.write_to_clipboard(ClipboardItem::new_string(copied));
                if name == "x" {
                    self.edit("delete", None, decimal);
                }
            }
        } else if let Some(text) = pasted {
            self.edit("insert", Some(text), decimal);
        } else if matches!(
            name.as_str(),
            "left" | "arrowleft" | "right" | "arrowright" | "home" | "end" | "backspace" | "delete"
        ) {
            if matches!(
                name.as_str(),
                "left" | "arrowleft" | "right" | "arrowright" | "home" | "end"
            ) {
                self.move_cursor(&name, key.modifiers.shift);
            } else {
                self.edit(&name, None, decimal);
            }
        } else if !command && !key.modifiers.alt {
            self.edit("insert", key.key_char.as_deref(), decimal);
        }
        if pushed && self.text == before {
            self.history.borrow_mut().rollback(pushed);
        }
        NumberKeyAction::Edited
    }
}

/// Numeric field shells and steppers. Editing, validation and callbacks stay with the caller.
fn number_field_shell(
    id: impl Into<ElementId>,
    width: f32,
    height: f32,
    bg: Hsla,
    line: Hsla,
    focus: Hsla,
    hover: Hsla,
) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .w(px(width))
        .h(px(height))
        .bg(bg)
        .border_1()
        .border_color(line)
        .hover(move |s| s.border_color(focus).bg(hover))
        .flex()
        .items_stretch()
}
/// Flexible numeric value area inside a number field.
fn number_value_area() -> gpui::Div {
    div()
        .flex_1()
        .h_full()
        .px(px(crate::METRO_INPUT_INSET))
        .flex()
        .items_center()
        .justify_between()
        .text_size(crate::ui_text_size(12.0))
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
        .flex()
        .flex_col()
}
/// Palette for a Metro number stepper box, shared by workbench and dialog inputs.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NumberStepperColors {
    pub line: Hsla,
    pub focus: Hsla,
    pub background: Hsla,
    pub hover_background: Hsla,
    pub button_hover_background: Hsla,
    pub text: Hsla,
}

/// Resolve the stepper palette for the active theme and interaction state.
#[must_use]
pub fn number_stepper_colors(
    ui: &UiTokens,
    dark: bool,
    focused: bool,
    box_hovered: bool,
) -> NumberStepperColors {
    NumberStepperColors {
        line: to_hsla(if dark {
            ui.control_line
        } else {
            ui.sender_field_line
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
pub fn number_stepper_arrow_color(
    ui: &UiTokens,
    dark: bool,
    at_limit: bool,
    focused: bool,
    box_hovered: bool,
    button_hovered: bool,
) -> ColorRgba {
    if dark {
        if at_limit {
            ui.muted.with_alpha(89)
        } else if button_hovered {
            ui.ink
        } else {
            ui.muted
        }
    } else if at_limit {
        ui.stepper_disabled
    } else if button_hovered {
        ui.ink
    } else if focused || box_hovered {
        ui.control_focus
    } else {
        ui.stepper_normal
    }
}

/// Paint a numeric value with its caret at the boundary between `before` and
/// `after`, keeping fractional glyph rounding stable.
pub fn render_number_value(
    before: String,
    after: String,
    selection: Option<(usize, usize)>,
    caret_visible: bool,
    colors: crate::form::FormTextColors,
) -> gpui::Div {
    let cursor = before.len();
    crate::form::render_form_text(
        format!("{before}{after}"),
        cursor,
        selection,
        caret_visible,
        colors,
    )
    .pr(px(crate::form::FORM_CARET_WIDTH))
}

/// A single flexible stepper action slot; the caller supplies icon and action.
fn number_step(id: impl Into<ElementId>) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_1()
        .w_full()
        .flex()
        .items_center()
        .justify_center()
}


/// Which part of a number input the pointer is over, driving its hover
/// highlighting. Tracked inside [`NumberField`] itself (keyed window
/// state), so callers never mirror the stepper's hover internally.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum StepperHoverPart {
    Box,
    Up,
    Down,
}

fn create_number_step_button(
    id: String,
    up: bool,
    at_limit: bool,
    hovered: bool,
    button_hover_bg: Hsla,
    arrow: Hsla,
    tooltip: Option<&'static str>,
    ui: &UiTokens,
    hover_state: &Rc<Cell<Option<StepperHoverPart>>>,
    on_step: &Rc<dyn Fn(bool, bool, &mut Window, &mut App)>,
) -> AnyElement {
    let part = if up {
        StepperHoverPart::Up
    } else {
        StepperHoverPart::Down
    };
    let hover_cell = hover_state.clone();
    let el = number_step(SharedString::from(id))
        .bg(if hovered {
            button_hover_bg
        } else {
            transparent_black()
        })
        .when(!at_limit, |el| {
            let hover_cell = hover_cell.clone();
            let step_cb = on_step.clone();
            el.cursor_pointer()
                .hover(move |s| s.bg(button_hover_bg))
                .on_hover(move |hovered: &bool, window, _cx| {
                    let next = if *hovered {
                        part
                    } else {
                        StepperHoverPart::Box
                    };
                    if hover_cell.get() != Some(next) {
                        hover_cell.set(Some(next));
                        window.refresh();
                    }
                })
                .on_mouse_down(MouseButton::Left, move |ev: &MouseDownEvent, window, cx| {
                    step_cb(up, ev.modifiers.shift, window, cx);
                    cx.stop_propagation();
                })
        })
        .when(at_limit, |el| el.cursor_default())
        .child(create_icon(
            if up {
                IconName::StepperUp
            } else {
                IconName::StepperDown
            },
            9.0,
            arrow,
        ));
    match tooltip {
        Some(text) => with_tooltip(el, text, ui).into_any_element(),
        None => el.into_any_element(),
    }
}

impl<F> NumberField<F> {
    /// Theme for the rendered control; generic UI (palette, stepper width)
    /// resolves from it internally. Required before rendering.
    pub fn theme(mut self, ui: &UiTokens, dark: bool) -> Self {
        self.ui = Some(*ui);
        self.dark = dark;
        self
    }

    /// Element-id base: box/stepper ids derive from it (`{id}-box`, …) and
    /// it keys the internal hover state, so it must be stable and unique
    /// per field.
    pub fn id_base(mut self, id_base: impl Into<String>) -> Self {
        self.id_base = id_base.into();
        self
    }

    /// Hitbox element id; defaults to `{id_base}-value`.
    pub fn value_id(mut self, id: impl Into<String>) -> Self {
        self.value_id = Some(id.into());
        self
    }

    /// Persistent text-viewport geometry (scroll offset / hit probe),
    /// owned by the caller per field and passed cloneably each frame.
    pub fn viewport(mut self, viewport: crate::TextViewport) -> Self {
        self.viewport = viewport;
        self
    }

    pub fn size(mut self, width: f32, height: f32) -> Self {
        self.width = width;
        self.height = height;
        self
    }

    /// Whether this field currently holds keyboard focus.
    pub fn focused(mut self, focused: bool) -> Self {
        self.focused = focused;
        self
    }

    /// Whether the window is OS-active (gates selection highlighting).
    pub fn window_active(mut self, window_active: bool) -> Self {
        self.window_active = window_active;
        self
    }

    /// Whether the caret may be painted (focus, active window, collapsed
    /// selection and blink phase — callers compute via `caret_paintable`).
    pub fn caret_visible(mut self, caret_visible: bool) -> Self {
        self.caret_visible = caret_visible;
        self
    }

    /// Whether the value sits at the stepper's lower/upper limit (the
    /// matching step button renders disabled and does not fire).
    pub fn limits(mut self, at_min: bool, at_max: bool) -> Self {
        self.at_min = at_min;
        self.at_max = at_max;
        self
    }

    pub fn unit_suffix(mut self, unit_suffix: Option<&'static str>) -> Self {
        self.unit_suffix = unit_suffix;
        self
    }

    pub fn step_tooltips(mut self, tooltips: Option<(&'static str, &'static str)>) -> Self {
        self.step_tooltips = tooltips;
        self
    }

    /// Extra absolute-positioned child painted behind the value (bounds
    /// probes in tests), if any.
    pub fn overlay(mut self, overlay: Option<AnyElement>) -> Self {
        self.overlay = overlay;
        self
    }

    /// Value hitbox press: byte index under the pointer plus the raw
    /// event (Shift anchor, double-click) — the caller owns activation.
    pub fn on_down(
        mut self,
        handler: impl Fn(usize, &MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_down = Rc::new(handler);
        self
    }

    /// Value hitbox drag: byte index under the pointer (already
    /// edge-scroll-adjusted by the hitbox).
    pub fn on_drag(mut self, handler: impl Fn(usize, &mut App) + 'static) -> Self {
        self.on_drag = Rc::new(handler);
        self
    }

    /// Value hitbox release.
    pub fn on_up(mut self, handler: impl Fn(&mut App) + 'static) -> Self {
        self.on_up = Rc::new(handler);
        self
    }

    /// Box press (focus and start editing) — the callback owns the state.
    pub fn on_press(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_press = Rc::new(handler);
        self
    }

    /// A step button press: direction (`true` = up) plus Shift (×10).
    pub fn on_step(
        mut self,
        handler: impl Fn(bool, bool, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_step = Rc::new(handler);
        self
    }

    /// Wheel over the box: normalized delta plus Shift; return whether
    /// the event was handled so propagation stops.
    pub fn on_wheel(
        mut self,
        handler: impl Fn(f32, bool, &Window, &mut App) -> bool + 'static,
    ) -> Self {
        self.on_wheel = Rc::new(handler);
        self
    }
}

// `#[derive(gpui::IntoElement)]` does not apply to this generic struct
// (the generated impl carries bounds on `F`), so the conversion is done
// manually through an `Element` wrapper that renders the field on first
// layout and delegates layout/prepaint/paint to the rendered element.
pub struct NumberFieldElement<F: 'static> {
    field: Option<NumberField<F>>,
    element: Option<AnyElement>,
}

impl<F: 'static> NumberFieldElement<F> {
    fn element(&mut self, window: &mut Window, cx: &mut App) -> &mut AnyElement {
        if self.element.is_none() {
            let field = self.field.take().expect("NumberField must not render twice");
            self.element = Some(gpui::RenderOnce::render(field, window, cx).into_any_element());
        }
        self.element.as_mut().expect("element just rendered")
    }
}

impl<F: 'static> gpui::Element for NumberFieldElement<F> {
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
    ) -> (gpui::LayoutId, Self::RequestLayoutState) {
        <AnyElement as gpui::Element>::request_layout(self.element(window, cx), id, inspector_id, window, cx)
    }

    fn prepaint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector_id: Option<&gpui::InspectorElementId>,
        bounds: gpui::Bounds<gpui::Pixels>,
        request_layout: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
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
        request_layout: &mut Self::RequestLayoutState,
        prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        <AnyElement as gpui::Element>::paint(self.element(window, cx), id, inspector_id, bounds, request_layout, prepaint, window, cx);
    }
}

impl<F: 'static> gpui::IntoElement for NumberField<F> {
    type Element = NumberFieldElement<F>;

    fn into_element(self) -> Self::Element {
        NumberFieldElement {
            field: Some(self),
            element: None,
        }
    }
}

impl<F: 'static> gpui::RenderOnce for NumberField<F> {
    fn render(self, window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let ui = self
            .ui
            .expect("NumberField::theme(ui, dark) must be set before rendering");
        let box_id: gpui::ElementId = SharedString::from(format!("{}-box", self.id_base)).into();
        let hover_state: Rc<Cell<Option<StepperHoverPart>>> = window
            .use_keyed_state(box_id.clone(), cx, |_, _| Rc::new(Cell::new(None)))
            .read(cx)
            .clone();
        let hover = hover_state.get();
        let box_hovered = hover.is_some();
        let up_hovered = hover == Some(StepperHoverPart::Up) && !self.at_max;
        let dn_hovered = hover == Some(StepperHoverPart::Down) && !self.at_min;
        let colors = number_stepper_colors(&ui, self.dark, self.focused, box_hovered);
        let up_col = to_hsla(number_stepper_arrow_color(
            &ui,
            self.dark,
            self.at_max,
            self.focused,
            box_hovered,
            up_hovered,
        ));
        let dn_col = to_hsla(number_stepper_arrow_color(
            &ui,
            self.dark,
            self.at_min,
            self.focused,
            box_hovered,
            dn_hovered,
        ));
        let (anchor, cursor) = clamped_selection(&self.text, self.anchor, self.cursor);
        let selected = (anchor.min(cursor) != anchor.max(cursor))
            .then_some((anchor.min(cursor), anchor.max(cursor)));
        let value = crate::ScrollingTextHitbox::new(
            SharedString::from(
                self.value_id
                    .clone()
                    .unwrap_or_else(|| format!("{}-value", self.id_base)),
            ),
            self.text.clone(),
            render_number_value(
                self.text[..cursor].to_owned(),
                self.text[cursor..].to_owned(),
                crate::visible_selection(self.focused, self.window_active, selected),
                self.caret_visible,
                crate::form::FormTextColors {
                    text: colors.text,
                    caret: to_hsla(ui.caret),
                    selection: to_hsla(ui.control_focus),
                    selection_text: to_hsla(ui.ink),
                },
            ),
            true,
            self.viewport.clone(),
            self.focused.then_some(cursor))
            .on_down({
                let on_down = self.on_down.clone();
                move |pos, ev, window, cx| on_down(pos, ev, window, cx)
            })
            .on_drag({
                let on_drag = self.on_drag.clone();
                move |pos, cx| on_drag(pos, cx)
            })
            .on_up({
                let on_up = self.on_up.clone();
                move |cx| on_up(cx)
            }
        );
        let box_hover = hover_state.clone();
        let on_press = self.on_press.clone();
        let on_wheel = self.on_wheel.clone();
        number_field_shell(
            box_id,
            self.width,
            self.height,
            colors.background,
            if self.focused || box_hovered {
                colors.focus
            } else {
                colors.line
            },
            colors.focus,
            colors.hover_background,
        )
        .relative()
        .when_some(self.overlay, |el, overlay| el.child(overlay))
        .on_hover(move |hovered: &bool, window, _cx| {
            let next = if *hovered {
                Some(StepperHoverPart::Box)
            } else {
                None
            };
            if box_hover.get() != next {
                box_hover.set(next);
                window.refresh();
            }
        })
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            on_press(window, cx);
            cx.stop_propagation();
        })
        .on_scroll(move |ev: &ScrollEvent, window, cx| {
            let raw_y = match ev.delta {
                ScrollDelta::Lines(pt) => pt.y,
                ScrollDelta::Pixels(pt) => pt.y / px(18.0),
            };
            if on_wheel(raw_y, ev.modifiers.shift, window, cx) {
                cx.stop_propagation();
            }
        })
        .child(
            number_value_area()
                .child(
                    div()
                        .flex_1()
                        .h_full()
                        .flex()
                        .items_center()
                        .overflow_hidden()
                        .child(value),
                )
                .when_some(self.unit_suffix, |el, unit| {
                    el.child(
                        div()
                            .text_size(crate::ui_text_size(11.0))
                            .text_color(to_hsla(ui.muted))
                            .child(unit),
                    )
                }),
        )
        .child(
            number_stepper(
                if self.dark { 16.0 } else { 17.0 },
                colors.line,
                if self.dark {
                    transparent_black()
                } else {
                    to_hsla(ui.control_hover)
                },
            )
            .child(create_number_step_button(
                format!("{}-up", self.id_base),
                true,
                self.at_max,
                up_hovered,
                colors.button_hover_background,
                up_col,
                self.step_tooltips.map(|(up, _)| up),
                &ui,
                &hover_state,
                &self.on_step,
            ))
            .child(div().w_full().h(px(1.0)).bg(colors.line))
            .child(create_number_step_button(
                format!("{}-dn", self.id_base),
                false,
                self.at_min,
                dn_hovered,
                colors.button_hover_background,
                dn_col,
                self.step_tooltips.map(|(_, dn)| dn),
                &ui,
                &hover_state,
                &self.on_step,
            )),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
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
    #[test]
    fn utf16_offsets_do_not_split_multibyte_characters() {
        let s = "a中😀b";
        assert_eq!(utf16_to_byte(s, 1), 1);
        assert_eq!(utf16_to_byte(s, 2), 4);
        assert_eq!(utf16_to_byte(s, 3), 4);
        assert_eq!(utf16_to_byte(s, 4), 8);
        assert_eq!(byte_to_utf16(s, 3), 1);
        assert_eq!(&s[utf16_range(s, 1..4)], "中😀");
    }
    #[test]
    fn edits_replace_and_delete_around_the_selection() {
        let (mut text, mut anchor, mut cursor) = ("héllo".to_owned(), 2, 2);
        let mut edit = TextEdit::new(&mut text, &mut anchor, &mut cursor);
        assert_eq!(edit.selection(), 1..1);
        edit.move_right(true, false);
        assert_eq!(edit.selection(), 1..3);
        edit.insert("e");
        assert_eq!((edit.text.as_str(), edit.selection()), ("hello", 2..2));
        edit.delete(false, false);
        edit.delete(true, false);
        assert_eq!((text.as_str(), anchor, cursor), ("hlo", 1, 1));
    }
    #[test]
    fn ime_edits_keep_the_marked_text_and_reject_stale_ranges() {
        let mut text = "ab".to_owned();
        let replace = ime_replacement_range(&text, None, None, (1, 1));
        let edit = commit_ime_edit(&mut text, replace, "猫x", true, Some(0..1));
        assert_eq!(text, "a猫xb");
        assert_eq!(
            edit,
            Some(ImeEdit {
                anchor: 1,
                cursor: 4,
                marked: Some(1..5),
            })
        );
        assert_eq!(commit_ime_edit(&mut text, 2..3, "", false, None), None);
        assert_eq!(text, "a猫xb");
    }
    #[test]
    fn text_undo_coalesces_typing_runs_and_redoes() {
        let mut field = TextField::with_text("");
        for ch in ["h", "i"] {
            field.with_edit(Some(EditRun::Insert), |e| e.insert(ch));
        }
        assert_eq!(field.text().as_str(), "hi");
        field.with_edit(Some(EditRun::Backspace), |e| e.delete(false, false));
        assert_eq!(field.text().as_str(), "h");
        assert!(field.undo());
        assert_eq!(field.text().as_str(), "hi");
        assert!(field.undo());
        assert_eq!(field.text().as_str(), "");
        assert!(!field.undo());
        assert!(field.redo());
        assert_eq!(field.text().as_str(), "hi");
        assert!(field.redo());
        assert_eq!(field.text().as_str(), "h");
        assert!(!field.redo());
    }

    #[test]
    fn text_undo_skips_noop_edits_and_new_edit_clears_redo() {
        let mut field = TextField::with_text("ab");
        field.set_selection(0, 0);
        field.with_edit(Some(EditRun::Backspace), |e| e.delete(false, false));
        assert!(!field.can_undo());
        field.with_edit(Some(EditRun::Insert), |e| e.insert("x"));
        assert_eq!(field.text().as_str(), "xab");
        assert!(field.undo());
        assert!(field.can_redo());
        field.with_edit(Some(EditRun::Insert), |e| e.insert("y"));
        assert!(!field.can_redo());
        assert_eq!(field.text().as_str(), "yab");
    }

    #[test]
    fn text_undo_restores_selection_with_ime_commit_step() {
        let mut field = TextField::with_text("ab");
        field.set_selection(1, 1);
        assert!(field.ime_replace(None, None, "猫", true, None).is_some());
        assert_eq!(field.text().as_str(), "a猫b");
        let marked = field.marked().clone();
        assert!(field.ime_replace(marked, None, "猫x", false, None).is_some());
        assert_eq!(field.text().as_str(), "a猫xb");
        assert!(field.undo());
        assert_eq!((field.text().as_str(), field.selection()), ("ab", (1, 1)));
        assert!(field.redo());
        assert_eq!(field.text().as_str(), "a猫xb");
    }

    #[test]
    fn number_field_undo_restores_the_draft() {
        let mut field = NumberField::new("n", "12".to_owned());
        assert!(field.record_number_edit(Some(EditRun::Insert)));
        field.edit("insert", Some("3"), false);
        assert_eq!(field.text().as_str(), "123");
        assert!(field.undo());
        assert_eq!(field.text().as_str(), "12");
        assert!(field.redo());
        assert_eq!(field.text().as_str(), "123");
    }

    use term_theme::{MetroTheme, MetroThemeMode};

    #[test]
    fn stepper_palette_and_arrow_colors_follow_theme_tokens() {
        for mode in MetroThemeMode::ALL {
            let ui = MetroTheme::for_mode(mode).ui;
            let colors = number_stepper_colors(&ui, false, false, false);
            assert_eq!(colors.line, to_hsla(ui.sender_field_line));
            assert_eq!(colors.focus, to_hsla(ui.control_focus));
            assert_eq!(colors.background, to_hsla(ui.control_bg));
            assert_eq!(colors.hover_background, to_hsla(ui.control_hover));
            assert_eq!(colors.button_hover_background, to_hsla(ui.stepper_hover_bg));
            assert_eq!(colors.text, to_hsla(ui.ink));

            let dark = number_stepper_colors(&ui, true, true, false);
            assert_eq!(dark.line, to_hsla(ui.control_line));
            assert_eq!(dark.background, to_hsla(ui.control_hover));
            assert_eq!(dark.button_hover_background, to_hsla(ui.menu_hover));
            assert_eq!(dark.text, to_hsla(ui.control_text));
        }
    }

    #[test]
    fn stepper_arrows_distinguish_disabled_normal_focus_and_hover() {
        let ui = MetroTheme::for_mode(MetroThemeMode::Dark).ui;
        let disabled = number_stepper_arrow_color(&ui, false, true, true, true, true);
        let normal = number_stepper_arrow_color(&ui, false, false, false, false, false);
        let focused = number_stepper_arrow_color(&ui, false, false, true, false, false);
        let box_hov = number_stepper_arrow_color(&ui, false, false, false, true, false);
        let btn_hov = number_stepper_arrow_color(&ui, false, false, true, true, true);
        assert_eq!(disabled, ui.stepper_disabled);
        assert_eq!(normal, ui.stepper_normal);
        assert_eq!(focused, ui.control_focus);
        assert_eq!(box_hov, ui.control_focus);
        assert_eq!(btn_hov, ui.ink);

        assert_eq!(
            number_stepper_arrow_color(&ui, true, true, false, false, false),
            ui.muted.with_alpha(89)
        );
        assert_eq!(
            number_stepper_arrow_color(&ui, true, false, false, false, true),
            ui.ink
        );
        assert_eq!(
            number_stepper_arrow_color(&ui, true, false, false, false, false),
            ui.muted
        );
    }

}
