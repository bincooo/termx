//! Native text-input / IME anchor overlay shared by the main view surfaces
//! and the terminal view.
use gpui::{
    ElementInputHandler, Entity, EntityInputHandler, FocusHandle, IntoElement, Styled, canvas,
};

/// Full-size transparent canvas that routes platform text input to `view`
/// and keeps IME character coordinates valid while `focus` is focused.
#[must_use]
pub fn ime_anchor<V: EntityInputHandler>(
    view: Entity<V>,
    focus: FocusHandle,
) -> impl IntoElement {
    canvas(
        |bounds, _, _| bounds,
        move |_, bounds, window, cx| {
            window.handle_input(&focus, ElementInputHandler::new(bounds, view.clone()), cx);
            if focus.is_focused(window) {
                window.invalidate_character_coordinates();
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

use std::ops::Range;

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
fn byte_to_utf16(text: &str, offset: usize) -> usize {
    text[..text.floor_char_boundary(offset)].encode_utf16().count()
}
fn utf16_range(text: &str, range: Range<usize>) -> Range<usize> {
    let start = utf16_to_byte(text, range.start);
    let end = utf16_to_byte(text, range.end).max(start);
    start..end
}

/// Convert an ordered UTF-8 byte range back to platform offsets.
pub fn platform_range(text: &str, bytes: Range<usize>) -> Range<usize> {
    byte_to_utf16(text, bytes.start)..byte_to_utf16(text, bytes.end)
}

pub fn platform_selection(text: &str, (anchor, cursor): (usize, usize)) -> gpui::UTF16Selection {
    let a = byte_to_utf16(text, anchor);
    let b = byte_to_utf16(text, cursor);
    gpui::UTF16Selection { range: a.min(b)..a.max(b), reversed: b < a }
}

/// Return the actual slice and report any adjustment at a surrogate boundary.
pub fn platform_slice<'a>(text: &'a str, range: Range<usize>, adjusted: &mut Option<Range<usize>>) -> &'a str {
    let bytes = utf16_range(text, range);
    *adjusted = Some(platform_range(text, bytes.clone()));
    &text[bytes]
}

/// Fallback caret rectangle for single-line platform input handlers.
pub fn caret_bounds(text: &str, offset: usize, bounds: gpui::Bounds<gpui::Pixels>) -> gpui::Bounds<gpui::Pixels> {
    use gpui::{Bounds, point, px, size};
    let byte = utf16_to_byte(text, offset);
    let x = text[..byte]
        .chars()
        .map(|c| if c.is_ascii() { 7.0 } else { 12.0 })
        .sum::<f32>();
    let x = (bounds.origin.x + px(8.0 + x))
        .min(bounds.right() - px(1.0))
        .max(bounds.left());
    let y = (bounds.origin.y + px(4.0))
        .min(bounds.bottom() - px(1.0))
        .max(bounds.top());
    Bounds::new(point(x, y), size(px(1.0), px(18.0)))
}

/// Selection and composition ranges after an IME replacement, in UTF-8 bytes.
pub struct ImeEdit {
    pub anchor: usize,
    pub cursor: usize,
    pub marked: Option<Range<usize>>,
}

/// Platform ranges use UTF-16; existing composition and fallback selection use bytes.
pub fn composition_span(text: &str, range: Option<Range<usize>>, previous: Option<Range<usize>>, selection: (usize, usize)) -> Range<usize> {
    range.map(|r| utf16_range(text, r)).or(previous).unwrap_or_else(|| {
        let (a, b) = crate::forms::clamp_selection(text, selection.0, selection.1);
        a.min(b)..a.max(b)
    })
}

pub fn replace_composition(text: &mut String, span: Range<usize>, insert: &str, marked: bool, next: Option<Range<usize>>, max_bytes: usize) -> Option<ImeEdit> {
    text.get(span.clone())?;
    if (text.len() - span.len()).checked_add(insert.len())? > max_bytes { return None; }
    let start = span.start;
    text.replace_range(span, insert);
    let offset = |index| start + utf16_to_byte(insert, index);
    Some(ImeEdit {
        anchor: next.as_ref().map_or(start + insert.len(), |r| offset(r.start)),
        cursor: next.as_ref().map_or(start + insert.len(), |r| offset(r.end)),
        marked: (marked && !insert.is_empty()).then_some(start..start + insert.len()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_offsets_do_not_split_multibyte_characters() {
        let s = "a中😀b";
        assert_eq!(utf16_to_byte(s, 1), 1);
        assert_eq!(utf16_to_byte(s, 2), 4);
        assert_eq!(utf16_to_byte(s, 3), 4);
        assert_eq!(utf16_to_byte(s, 4), 8);
        assert_eq!(&s[utf16_range(s, 1..4)], "中😀");
    }

    #[test]
    fn platform_ranges_preserve_direction_and_adjust_split_surrogates() {
        let s = "a😀b";
        let selection = platform_selection(s, (5, 1));
        assert!(selection.reversed);
        assert_eq!(selection.range, 1..3);
        let mut adjusted = None;
        assert_eq!(platform_slice(s, 2..99, &mut adjusted), "😀b");
        assert_eq!(adjusted, Some(1..4));
    }

    #[test]
    fn composition_respects_surrogates_and_rejects_stale_spans() {
        let mut text = String::from("a猫b");
        let span = composition_span(&text, Some(1..2), Some(0..1), (0, 0));
        assert!(replace_composition(&mut text, span.clone(), "😀", true, None, 5).is_none());
        assert_eq!(text, "a猫b");
        let result = replace_composition(&mut text, span, "😀", true, Some(0..2), 6).unwrap();
        assert_eq!((text.as_str(), result.anchor, result.cursor, result.marked), ("a😀b", 1, 5, Some(1..5)));
        assert!(replace_composition(&mut text, 2..4, "x", false, None, usize::MAX).is_none());
        assert_eq!(text, "a😀b");
    }
}
