//! Scrollable select-option viewport with a visible TermX scrollbar on overflow.
use crate::layout::LayoutExt as _;
use crate::layout::{SCROLLBAR_TRACK_WIDTH, Scrollbar, ScrollbarDrag, scrollbar_geometry};
use crate::theme::to_hsla;
use gpui::{
    AnyElement, Axis, Bounds, DispatchPhase, ElementId, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, ScrollDelta, ScrollHandle,
    StatefulInteractiveElement, Styled, canvas, div, fill, point, prelude::FluentBuilder, px,
};
use std::cell::Cell;
use std::rc::Rc;

/// Persistent scroll and thumb-drag state, shared across render frames.
#[derive(Clone, Default)]
pub struct SelectScrollState {
    handle: ScrollHandle,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
    drag: Rc<Cell<Option<(f32, f32, f32)>>>,
    scrollbar_drag: ScrollbarDrag,
}

impl SelectScrollState {
    #[must_use]
    pub fn new(handle: ScrollHandle) -> Self {
        Self {
            handle,
            bounds: Rc::default(),
            drag: Rc::default(),
            scrollbar_drag: ScrollbarDrag::default(),
        }
    }
    #[must_use]
    pub fn handle(&self) -> ScrollHandle {
        self.handle.clone()
    }

    fn finish_drag(&self) -> bool {
        let ended = self.drag.take().is_some();
        let was_active = self.scrollbar_drag.finish();
        ended || was_active
    }

    fn move_drag(&self, y: f32) -> bool {
        let Some((start, initial, travel)) = self.drag.get() else {
            return false;
        };
        let max = f32::from(self.handle.max_offset().y).max(0.0);
        let next = (initial - (y - start) / travel.max(1.0) * max).clamp(-max, 0.0);
        self.handle
            .set_offset(point(self.handle.offset().x, px(next)));
        true
    }
}

/// Keep a select drag alive outside its popup. GPUI's ordinary mouse-move
/// handler only runs while the pointer is over the element, so a window-level
/// capture listener is required for drag-away and external mouse-up events.
fn select_drag_listener(state: SelectScrollState) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let move_state = state.clone();
            window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || move_state.drag.get().is_none() {
                    return;
                }
                if event.pressed_button != Some(MouseButton::Left) {
                    if move_state.finish_drag() {
                        window.refresh();
                    }
                    cx.stop_propagation();
                    return;
                }
                if move_state.move_drag(f32::from(event.position.y)) {
                    window.refresh();
                    cx.stop_propagation();
                }
            });

            let up_state = state.clone();
            window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                if phase != DispatchPhase::Capture || event.button != MouseButton::Left {
                    return;
                }
                if up_state.finish_drag() {
                    window.refresh();
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

/// Fill a menu's inner area with options. Reserve a 10px track only when its
/// natural height exceeds the actual popup height. Rows remain direct children
/// of the tracked viewport so `ScrollHandle::scroll_to_item` works for trees.
pub fn select_scroll_area(
    id: impl Into<ElementId>,
    rows: Vec<AnyElement>,
    state: &SelectScrollState,
    cx: &gpui::App,
    overflow: bool,
) -> gpui::Stateful<gpui::Div> {
    let ui = crate::theme::Theme::get(cx).ui;
    let id = id.into();
    let state_move = state.clone();
    let state_up = state.clone();
    let state_up_out = state.clone();
    let root_id: ElementId = (id.clone(), "select-scroll-area").into();
    let viewport = div()
        .id(id.clone())
        .size_full()
        .min_w_0()
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .track_scroll(&state.handle)
        .column_stack()
        .children(rows);
    let mut root = div()
        .id(root_id)
        .relative()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .w_full()
        .on_mouse_move(move |event, window, cx| {
            if state_move.drag.get().is_none() {
                return;
            }
            if event.pressed_button != Some(MouseButton::Left) {
                if state_move.finish_drag() {
                    window.refresh();
                }
                cx.stop_propagation();
                return;
            }
            if state_move.move_drag(f32::from(event.position.y)) {
                window.refresh();
                cx.stop_propagation();
            }
        })
        .on_mouse_up(MouseButton::Left, move |_, window, _| {
            if state_up.finish_drag() {
                window.refresh();
            }
        })
        .on_mouse_up_out(MouseButton::Left, move |_, window, _| {
            if state_up_out.finish_drag() {
                window.refresh();
            }
        })
        .child(
            div()
                .size_full()
                .when(overflow, |el| el.pr(px(SCROLLBAR_TRACK_WIDTH)))
                .child(viewport),
        );
    if overflow {
        let paint = state.clone();
        let click = state.clone();
        let wheel = state.clone();
        let color = to_hsla(ui.sb_thumb);
        let scrollbar_drag = state.scrollbar_drag.clone();
        let scrollbar_id: ElementId = (id, "scrollbar").into();
        let track = div()
            .absolute()
            .right_0()
            .top_0()
            .bottom_0()
            .w(px(SCROLLBAR_TRACK_WIDTH))
            .on_scroll(move |ev, window, cx| {
                let delta = match ev.delta {
                    ScrollDelta::Pixels(p) => f32::from(p.y),
                    ScrollDelta::Lines(p) => p.y * 24.0,
                };
                let max = f32::from(wheel.handle.max_offset().y).max(0.0);
                let next = (f32::from(wheel.handle.offset().y) + delta).clamp(-max, 0.0);
                wheel
                    .handle
                    .set_offset(point(wheel.handle.offset().x, px(next)));
                window.refresh();
                cx.stop_propagation();
            })
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                let Some(bounds) = click.bounds.get() else {
                    return;
                };
                let max = f32::from(click.handle.max_offset().y).max(0.0);
                if max <= 0.0 {
                    return;
                }
                let current = f32::from(click.handle.offset().y);
                let g = scrollbar_geometry(f32::from(bounds.size.height), max, current);
                let y = f32::from(ev.position.y - bounds.origin.y);
                let initial = if (g.thumb_start..=g.thumb_start + g.thumb_size).contains(&y) {
                    current
                } else {
                    -((y - g.thumb_size * 0.5 - g.inset) / g.travel.max(1.0)).clamp(0.0, 1.0)
                        * max
                };
                click
                    .handle
                    .set_offset(point(click.handle.offset().x, px(initial)));
                click.scrollbar_drag.start();
                click
                    .drag
                    .set(Some((f32::from(ev.position.y), initial, g.travel)));
                window.refresh();
                cx.stop_propagation();
            });
        root = root.child(
            Scrollbar::new(
                scrollbar_id,
                track,
                move |motion| {
                    canvas(
                        move |bounds, _, _| {
                            paint.bounds.set(Some(bounds));
                            (paint.handle.offset().y, paint.handle.max_offset().y)
                        },
                        move |bounds, (offset, maximum), window, _| {
                            let max = f32::from(maximum);
                            if max > 0.0 {
                                let g = scrollbar_geometry(
                                    f32::from(bounds.size.height),
                                    max,
                                    f32::from(offset),
                                );
                                let thumb = motion.thumb(color);
                                let thumb_bounds = thumb.bounds(
                                    bounds,
                                    Axis::Vertical,
                                    g.thumb_start,
                                    g.thumb_size,
                                );
                                window.paint_quad(fill(thumb_bounds, thumb.color));
                            }
                        },
                    )
                    .size_full()
                    .into_any_element()
                },
            )
            .set_drag(scrollbar_drag),
        );
    }
    root = root.child(select_drag_listener(state.clone()));
    root
}
