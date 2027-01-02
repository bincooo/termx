//! Editable single-line text rendering: caret and selection painting plus the scrolling hitbox viewport.
use crate::layout::h_stack;
use crate::theme::to_hsla;
use gpui::prelude::FluentBuilder;
use gpui::{
    App, Bounds, ElementId, Hsla, InteractiveElement, MouseButton, MouseDownEvent, MouseMoveEvent,
    ParentElement, Pixels, SharedString, StatefulInteractiveElement, Styled,
    TextRun, Window, canvas, div, fill, point, px, size,
};
use std::cell::RefCell;
use std::rc::Rc;

/// Width of the insertion caret in application form fields.
pub const FORM_CARET_WIDTH: f32 = 2.0;
/// Height of the insertion caret in application form fields.
pub const FORM_CARET_HEIGHT: f32 = 14.0;

pub fn render_editable_text(text: &str, display: &str, focused: bool, cursor: usize,
    selection: Option<(usize,usize)>, caret: bool, cx: &App) -> gpui::Div {
    let ui = crate::theme::Theme::get(cx).ui;
    if focused && text == display {
        render_form_text(text.to_owned(),cursor,selection,caret,to_hsla(ui.ink),to_hsla(ui.caret),to_hsla(ui.control_focus))
    } else {
        // Unfocused or masked text paints here: the placeholder only
        // while empty, otherwise the same ink as the focused branch —
        // never the inherited default colour.
        div()
            .text_color(to_hsla(if text.is_empty() {
                ui.placeholder
            } else {
                ui.ink
            }))
            .child(display.to_owned())
    }
}

/// Draw caret and selection without changing the layout of the shaped text.
pub fn render_form_text(
    text: String,
    cursor: usize,
    selection: Option<(usize, usize)>,
    caret_visible: bool,
    text_color: Hsla,
    caret_color: Hsla,
    selection_color: Hsla,
) -> gpui::Div {
    let paint_text = text.clone();
    div()
        .relative()
        .flex_shrink_0()
        .min_w(px(FORM_CARET_WIDTH))
        .min_h(px(FORM_CARET_HEIGHT))
        .text_color(text_color)
        .when(selection.is_some() || caret_visible, |el| {
            el.child(
                canvas(
                    move |_, window, _| {
                        let style = window.text_style();
                        let run = TextRun {
                            len: paint_text.len(),
                            font: style.font(),
                            color: text_color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        };
                        let line = window.text_system().shape_line(
                            SharedString::from(paint_text.clone()),
                            style.font_size.to_pixels(window.rem_size()),
                            &[run],
                            None,
                        );
                        (
                            line.x_for_index(cursor),
                            selection.map(|(a, b)| (line.x_for_index(a), line.x_for_index(b))),
                        )
                    },
                    move |bounds, (x, selected), window, _| {
                        if let Some((a, b)) = selected {
                            window.paint_quad(fill(
                                window.pixel_snap_bounds(Bounds::new(
                                    point(bounds.origin.x + a, bounds.origin.y),
                                    size(b - a, bounds.size.height),
                                )),
                                selection_color,
                            ));
                        } else if caret_visible {
                            let y = bounds.origin.y
                                + (bounds.size.height - px(FORM_CARET_HEIGHT)) / 2.0;
                            window.paint_quad(fill(
                                window.pixel_snap_bounds(Bounds::new(
                                    point(bounds.origin.x + x, y),
                                    size(px(FORM_CARET_WIDTH), px(FORM_CARET_HEIGHT)),
                                )),
                                caret_color,
                            ));
                        }
                    },
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            )
        })
        .child(text)
}

type TextHitProbe = Option<(Bounds<Pixels>, gpui::ShapedLine, Pixels)>;

/// Persistent geometry for an editable single-line viewport. It contains no source text.
#[derive(Clone, Default)]
pub struct TextViewport(Rc<RefCell<TextViewportData>>);

#[derive(Default)]
struct TextViewportData {
    offset: Pixels,
    probe: TextHitProbe,
}

impl TextViewport {
    /// Position of a shaped UTF-8 byte index in the most recent viewport, for IME placement.
    pub fn bounds_for_index(&self, index: usize) -> Option<Bounds<Pixels>> {
        let data = self.0.borrow();
        let (bounds, line, origin) = data.probe.as_ref()?;
        let x = (*origin + line.x_for_index(index.min(line.len)))
            .max(bounds.left())
            .min(bounds.right() - px(1.0));
        Some(Bounds::new(
            point(x, bounds.top()),
            size(px(1.0), bounds.size.height),
        ))
    }
    /// Current horizontal scroll in logical pixels.
    pub fn offset(&self) -> Pixels {
        self.0.borrow().offset
    }
}

pub(crate) fn follow_caret(offset: Pixels, width: Pixels, text_width: Pixels, caret: Pixels) -> Pixels {
    let width = width.max(px(0.0));
    let max_offset = (text_width + px(FORM_CARET_WIDTH) - width).max(px(0.0));
    let mut next = offset.max(px(0.0)).min(max_offset);
    if caret < next {
        next = caret;
    }
    if caret + px(FORM_CARET_WIDTH) > next + width {
        next = caret + px(FORM_CARET_WIDTH) - width;
    }
    next.max(px(0.0)).min(max_offset)
}

/// An editable viewport that clips its content and follows the caret horizontally.
/// Cursor and pointer indexes are UTF-8 byte offsets in `text`. A `None` cursor
/// leaves the viewport at its previous position. State is reusable across frames.
#[allow(clippy::too_many_arguments)]
pub fn scrolling_text_hitbox(
    id: impl Into<ElementId>,
    text: String,
    content: gpui::Div,
    align_right: bool,
    viewport: TextViewport,
    cursor: Option<usize>,
    on_down: impl Fn(usize, &MouseDownEvent, &mut Window, &mut App) + 'static,
    on_drag: impl Fn(usize, &mut App) + 'static,
    on_up: impl Fn(&mut App) + 'static,
) -> gpui::Stateful<gpui::Div> {
    let down_probe = viewport.clone();
    let move_probe = viewport.clone();
    let paint_probe = viewport.clone();
    let paint_text = text.clone();
    let offset = viewport.offset();
    let index_for = |state: &TextViewportData, x: Pixels| {
        state
            .probe
            .as_ref()
            .map(|(_, line, origin)| line.closest_index_for_x(x - *origin))
    };
    h_stack()
        .id(id)
        .relative()
        .flex_1()
        .h_full()
        .min_w(px(0.0))
        .overflow_hidden()
        .when(align_right, |el| el.justify_end())
        .cursor_text()
        .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
            let pos = index_for(&down_probe.0.borrow(), ev.position.x).unwrap_or(text.len());
            on_down(pos, ev, window, cx);
            cx.stop_propagation();
        })
        .on_mouse_move(move |ev: &MouseMoveEvent, _, cx| {
            if !cx.has_active_drag() && ev.pressed_button == Some(MouseButton::Left) {
                if let Some(pos) = index_for(&move_probe.0.borrow(), ev.position.x) {
                    on_drag(pos, cx);
                    cx.stop_propagation();
                }
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, _, cx| {
            if !cx.has_active_drag() {
                on_up(cx);
                cx.stop_propagation();
            }
        })
        .on_click(|_, _, cx| cx.stop_propagation())
        .child(
            div()
                .relative()
                .left(-offset)
                .flex_shrink_0()
                .child(content),
        )
        .child(
            canvas(
                move |bounds, window, _| {
                    let style = window.text_style();
                    let run = TextRun {
                        len: paint_text.len(),
                        font: style.font(),
                        color: style.color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let line = window.text_system().shape_line(
                        SharedString::from(paint_text.clone()),
                        style.font_size.to_pixels(window.rem_size()),
                        &[run],
                        None,
                    );
                    (bounds, line)
                },
                move |_, (bounds, line), window, cx| {
                    let mut data = paint_probe.0.borrow_mut();
                    let aligned = if align_right {
                        (bounds.size.width - line.width - px(FORM_CARET_WIDTH)).max(px(0.0))
                    } else {
                        px(0.0)
                    };
                    // The current child is positioned with the offset from render; use that
                    // exact offset for hit-testing until the next refreshed frame.
                    data.probe = Some((bounds, line.clone(), bounds.left() + aligned - offset));
                    let next = if let Some(index) = cursor {
                        follow_caret(
                            data.offset,
                            bounds.size.width,
                            line.width,
                            line.x_for_index(index.min(line.len)),
                        )
                    } else {
                        data.offset.min(
                            (line.width + px(FORM_CARET_WIDTH) - bounds.size.width).max(px(0.0)),
                        )
                    };
                    if (next - data.offset).abs() > px(0.1) {
                        data.offset = next;
                        let handle = window.window_handle();
                        cx.defer(move |app| {
                            let _ = handle.update(app, |_, window, _| window.refresh());
                        });
                    }
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_full(),
        )
}
