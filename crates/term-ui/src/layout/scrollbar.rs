//! Shared scrollbar geometry. Never makes a thumb larger than its actual track.

use crate::theme::to_hsla;
use gpui::{Along, Axis, Bounds, Canvas, Context, Div, Entity, Hsla, InteractiveElement, MouseButton,
    ParentElement, Pixels, Point, ScrollDelta, ScrollEvent, ScrollHandle, Styled, canvas, div,
    fill, point, px, size};
use std::{cell::Cell, rc::Rc};

/// A measured track. The host owns the drag lifecycle and chooses its hit area.
#[derive(Clone)]
pub struct ScrollTrack {
    handle: ScrollHandle,
    axis: Axis,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl ScrollTrack {
    pub fn new(handle: &ScrollHandle, axis: Axis) -> Self {
        Self { handle: handle.clone(), axis, bounds: Rc::default() }
    }

    pub fn overflow(&self) -> bool { self.handle.max_offset().along(self.axis) > px(1.0) }

    pub fn paint<V: 'static>(&self, color: Hsla, owner: &Entity<V>) -> Canvas<(f32, f32)> {
        let track = self.clone();
        let axis = self.axis;
        let overflow = self.overflow();
        let owner = owner.downgrade();
        canvas(move |bounds, window, _| {
            track.bounds.set(Some(bounds));
            if track.overflow() != overflow {
                window.on_next_frame(move |_, app| { let _ = owner.update(app, |_, cx| cx.notify()); });
            }
            (track.handle.offset().along(axis) / px(1.0), track.handle.max_offset().along(axis) / px(1.0))
        }, move |b, (offset, max), window, _| {
            if max <= 1.0 { return; }
            let g = scrollbar_geometry(b.size.along(axis) / px(1.0), max, offset);
            let (origin, extent) = match axis {
                Axis::Vertical => (point(b.origin.x + px(2.0), b.origin.y + px(g.thumb_start)), size(px(6.0), px(g.thumb_size))),
                Axis::Horizontal => (point(b.origin.x + px(g.thumb_start), b.origin.y + px(2.0)), size(px(g.thumb_size), px(6.0))),
            };
            window.paint_quad(fill(Bounds::new(origin, extent), color));
        }).size_full()
    }

    /// Jump only when the press misses the thumb. Return the initial offset and drag travel.
    pub fn grab(&self, mouse: Point<Pixels>) -> Option<(f32, f32)> {
        let b = self.bounds.get()?;
        let axis = self.axis;
        let max = (self.handle.max_offset().along(axis) / px(1.0)).max(1.0);
        let current = self.handle.offset();
        let mut start = current.along(axis) / px(1.0);
        let g = scrollbar_geometry(b.size.along(axis) / px(1.0), max, start);
        let at = mouse.along(axis) / px(1.0) - b.origin.along(axis) / px(1.0);
        let travel = g.travel.max(1.0);
        if !(g.thumb_start..=g.thumb_start + g.thumb_size).contains(&at) {
            start = -max * ((at - g.thumb_size * 0.5 - g.inset) / travel).clamp(0.0, 1.0);
            self.handle.set_offset(current.apply_along(axis, |_| px(start)));
        }
        Some((start, travel))
    }
}

/// Apply a captured thumb drag without disturbing the other scroll axis.
pub fn drag_thumb(handle: &ScrollHandle, axis: Axis, delta: f32, initial: f32, travel: f32) {
    let max = handle.max_offset().along(axis) / px(1.0);
    let offset = (initial - delta / travel.max(1.0) * max).clamp(-max, 0.0);
    handle.set_offset(handle.offset().apply_along(axis, |_| px(offset)));
}

/// Wheel movement follows the vertical delta, including Shift-wheel on a horizontal rail.
pub fn scroll_wheel(handle: &ScrollHandle, axis: Axis, ev: &ScrollEvent) {
    let delta = match ev.delta {
        ScrollDelta::Lines(pt) => pt.y * 28.0,
        ScrollDelta::Pixels(pt) => pt.y / px(1.0),
    };
    if delta.abs() <= 0.1 { return; }
    let max = (handle.max_offset().along(axis) / px(1.0)).max(0.0);
    handle.set_offset(handle.offset().apply_along(axis, |at| px((at / px(1.0) + delta).clamp(-max, 0.0))));
}

/// Simple list rails seek proportionally rather than capturing a thumb drag.
pub fn panel_scrollbar<V: 'static>(handle: &ScrollHandle,  cx: &mut Context<V>) -> Div {
        let ui = crate::theme::Theme::get(cx).ui;
    let track = ScrollTrack::new(handle, Axis::Vertical);
    let owner = cx.entity();
    let paint = track.paint(to_hsla(ui.sb_thumb), &owner);
    div().absolute().top_0().right_0().bottom_0().w(px(10.0)).cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |ev, _, _| {
            if let Some(b) = track.bounds.get() && track.overflow() {
                let rel = ((ev.position.y - b.origin.y) / b.size.height).clamp(0.0, 1.0);
                let max = track.handle.max_offset().y / px(1.0);
                track.handle.set_offset(point(track.handle.offset().x, px(-rel * max)));
            }
        }).child(paint)
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ScrollbarGeometry {
    pub thumb_start: f32,
    pub thumb_size: f32,
    pub track_size: f32,
    pub travel: f32,
    pub inset: f32,
}

/// Calculate thumb geometry for a viewport and GPUI's non-positive scroll offset.
#[must_use]
pub fn scrollbar_geometry(viewport: f32, maximum: f32, offset: f32) -> ScrollbarGeometry {
    let viewport = if viewport.is_finite() {
        viewport.max(0.0)
    } else {
        0.0
    };
    let maximum = if maximum.is_finite() {
        maximum.max(0.0)
    } else {
        0.0
    };
    let offset = if offset.is_finite() { offset } else { 0.0 };
    let inset = 2.0_f32.min(viewport / 2.0);
    let track_size = (viewport - 2.0 * inset).max(0.0);
    let content = viewport + maximum;
    let ratio = if content > 0.0 {
        viewport / content
    } else {
        1.0
    };
    let thumb_size = (ratio * track_size).clamp(track_size.min(24.0), track_size);
    let travel = (track_size - thumb_size).max(0.0);
    let fraction = if maximum > 0.0 {
        (-offset / maximum).clamp(0.0, 1.0)
    } else {
        0.0
    };
    ScrollbarGeometry {
        thumb_start: inset + fraction * travel,
        thumb_size,
        track_size,
        travel,
        inset,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiny_tracks_never_panic_or_exceed_the_viewport() {
        for viewport in [0.0, 1.0, 4.0, 16.0, 20.0, 24.0, 27.0, 28.0, 100.0] {
            for offset in [0.0, -50.0, -100.0] {
                let g = scrollbar_geometry(viewport, 100.0, offset);
                assert!(g.thumb_size >= 0.0 && g.thumb_size <= g.track_size);
                assert!(g.thumb_start >= 0.0 && g.thumb_start + g.thumb_size <= viewport + 0.001);
            }
        }
    }
    #[test]
    fn normal_track_uses_the_same_geometry_for_paint_and_drag() {
        let top = scrollbar_geometry(100.0, 100.0, 0.0);
        let bottom = scrollbar_geometry(100.0, 100.0, -100.0);
        assert_eq!(top.track_size, 96.0);
        assert_eq!(top.thumb_size, 48.0);
        assert_eq!(top.thumb_start, 2.0);
        assert_eq!(bottom.thumb_start, 50.0);
        assert_eq!(bottom.travel, 48.0);
    }
    #[test]
    fn non_finite_inputs_are_safe() {
        let g = scrollbar_geometry(f32::NAN, f32::INFINITY, f32::NAN);
        assert_eq!(g.track_size, 0.0);
        assert_eq!(g.thumb_size, 0.0);
    }
}
