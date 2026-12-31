//! Shared scrollbar geometry and animated thumb presentation.
//!
//! The track and its hit area stay fixed. Only the thumb's cross-axis width and
//! opacity are animated, so dragging and wheel scrolling retain their geometry.

use crate::theme::to_hsla;
use gpui::{
    Along, AnimationExt, App, AnyElement, Axis, Bounds, Canvas, Context, Div, ElementId, Entity,
    Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, Pixels, Point, RenderOnce,
    ScrollDelta, ScrollEvent, ScrollHandle, SpringAnimation, SpringAnimationElement, SpringConfig,
    StatefulInteractiveElement, Styled, Window, canvas, div, fill, point, px, size,
};
use std::{
    cell::Cell,
    rc::Rc,
    sync::atomic::{AtomicU64, Ordering},
};

pub const SCROLLBAR_TRACK_WIDTH: f32 = 10.0;
pub const SCROLLBAR_THUMB_WIDTH: f32 = 6.0;
pub const SCROLLBAR_HOVER_THUMB_WIDTH: f32 = 8.0;
pub const SCROLLBAR_IDLE_OPACITY: f32 = 0.35;

/// The animated presentation of a thumb. `bounds` keeps the thumb centered in
/// the fixed cross-axis track and clamps it to that track's actual size.
#[derive(Clone, Copy, Debug)]
pub struct ScrollbarThumb {
    width: f32,
    pub color: Hsla,
}

impl ScrollbarThumb {
    fn fixed(color: Hsla) -> Self {
        Self {
            width: SCROLLBAR_THUMB_WIDTH,
            color,
        }
    }

    /// Convert thumb geometry along the scroll axis into absolute paint bounds.
    pub fn bounds(
        self,
        track: Bounds<Pixels>,
        axis: Axis,
        start: f32,
        extent: f32,
    ) -> Bounds<Pixels> {
        let cross_size = match axis {
            Axis::Vertical => track.size.width,
            Axis::Horizontal => track.size.height,
        } / px(1.0);
        let cross_size = cross_size.max(0.0);
        let width = self.width.min(cross_size);
        let inset = ((cross_size - width) * 0.5).max(0.0);
        match axis {
            Axis::Vertical => Bounds::new(
                point(
                    track.origin.x + px(inset),
                    track.origin.y + px(start),
                ),
                size(px(width), px(extent)),
            ),
            Axis::Horizontal => Bounds::new(
                point(
                    track.origin.x + px(start),
                    track.origin.y + px(inset),
                ),
                size(px(extent), px(width)),
            ),
        }
    }
}

static NEXT_DRAG_ID: AtomicU64 = AtomicU64::new(1);

/// Shared drag lifecycle state for a scrollbar. The host sets this while a
/// thumb drag is active so leaving the track does not fade the thumb.
///
/// The identity is private implementation detail used to keep keyed GPUI state
/// separate when two hosts render the same scrollbar element ID.
#[derive(Clone)]
pub struct ScrollbarDrag {
    active: Rc<Cell<bool>>,
    id: u64,
}

impl Default for ScrollbarDrag {
    fn default() -> Self {
        Self {
            active: Rc::new(Cell::new(false)),
            id: NEXT_DRAG_ID.fetch_add(1, Ordering::Relaxed),
        }
    }
}

impl ScrollbarDrag {
    pub fn start(&self) {
        self.active.set(true);
    }

    /// Finish the drag and return whether it was active.
    pub fn finish(&self) -> bool {
        self.active.replace(false)
    }

    pub fn is_active(&self) -> bool {
        self.active.get()
    }
}

struct ScrollbarMotionState {
    hovered: bool,
    progress: Rc<Cell<f32>>,
}

/// Persistent hover and spring state shared by a scrollbar and its canvas painter.
#[derive(Clone)]
pub struct ScrollbarMotion {
    state: Entity<ScrollbarMotionState>,
    progress: Rc<Cell<f32>>,
    drag: Option<ScrollbarDrag>,
}

impl ScrollbarMotion {
    fn new(
        window: &mut Window,
        cx: &mut App,
        state_id: ElementId,
        drag: Option<ScrollbarDrag>,
    ) -> Self {
        let state = window.use_keyed_state(state_id, cx, |_, _| ScrollbarMotionState {
            hovered: false,
            progress: Rc::new(Cell::new(0.0)),
        });
        let progress = state.read(cx).progress.clone();
        Self {
            state,
            progress,
            drag,
        }
    }

    /// Return the current thumb width and color for a canvas paint callback.
    pub fn thumb(&self, color: Hsla) -> ScrollbarThumb {
        let raw = self.progress.get();
        let progress = if raw.is_finite() {
            raw.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let width = SCROLLBAR_THUMB_WIDTH
            + (SCROLLBAR_HOVER_THUMB_WIDTH - SCROLLBAR_THUMB_WIDTH) * progress;
        let opacity = SCROLLBAR_IDLE_OPACITY + (1.0 - SCROLLBAR_IDLE_OPACITY) * progress;
        ScrollbarThumb {
            width,
            color: color.opacity(opacity),
        }
    }

    fn animate<E>(
        &self,
        id: impl Into<ElementId>,
        element: E,
        cx: &App,
    ) -> SpringAnimationElement<E>
    where
        E: IntoElement + 'static,
    {
        let dragging = self
            .drag
            .as_ref()
            .is_some_and(ScrollbarDrag::is_active);
        let target: f32 = if self.state.read(cx).hovered || dragging {
            1.0
        } else {
            0.0
        };
        let progress = self.progress.clone();
        element.with_spring(
            id,
            SpringAnimation::new(SpringConfig::new(240.0, 31.0, 1.0))
                .to(target)
                .from(0.0)
                .with_epsilon(0.001),
            move |element, value| {
                progress.set(value);
                element
            },
        )
    }
}

fn named_child(id: &ElementId, name: &'static str) -> ElementId {
    (id.clone(), name).into()
}

/// A reusable scrollbar track with hover- and drag-driven thumb animation.
///
/// The caller supplies the fixed-size track and a canvas painter. The painter
/// receives [`ScrollbarMotion`] and can use [`ScrollbarMotion::thumb`] without
/// changing its scrolling or drag logic.
#[derive(gpui::IntoElement)]
pub struct Scrollbar {
    id: ElementId,
    track: Div,
    drag: Option<ScrollbarDrag>,
    paint: Box<dyn FnOnce(ScrollbarMotion) -> AnyElement>,
}

impl Scrollbar {
    /// Build a scrollbar. Use `set_drag` when the host owns drag state.
    pub fn new(
        id: impl Into<ElementId>,
        track: Div,
        paint: impl FnOnce(ScrollbarMotion) -> AnyElement + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            track,
            drag: None,
            paint: Box::new(paint),
        }
    }

    /// Set the host-owned drag state. The host must refresh or notify the view
    /// after changing that state.
    pub fn set_drag(mut self, drag: ScrollbarDrag) -> Self {
        self.drag = Some(drag);
        self
    }
}

impl RenderOnce for Scrollbar {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let Self {
            id,
            track,
            drag,
            paint,
        } = self;
        // Host-owned drag states have stable, per-instance identities. This
        // prevents two select instances with identical element IDs from
        // sharing hover/spring state. Stateless panel rails retain the normal
        // element-path keyed state and hold no drag state at all.
        let (state_id, animation_id) = if let Some(host_drag) = drag.as_ref() {
            (
                ElementId::NamedInteger("scrollbar-motion".into(), host_drag.id),
                ElementId::NamedInteger("scrollbar-spring".into(), host_drag.id),
            )
        } else {
            (named_child(&id, "motion"), named_child(&id, "spring"))
        };
        let motion = ScrollbarMotion::new(window, cx, state_id, drag);
        let paint = paint(motion.clone());
        let hover = motion.state.clone();
        let track = track.id(id.clone()).on_hover(move |entered, _, cx| {
            hover.update(cx, |state, cx| {
                if state.hovered != *entered {
                    state.hovered = *entered;
                    cx.notify();
                }
            });
        });
        motion.animate(animation_id, track, cx).child(paint)
    }
}

/// A measured track. The host chooses its hit area and scroll behavior.
#[derive(Clone)]
pub struct ScrollTrack {
    handle: ScrollHandle,
    axis: Axis,
    bounds: Rc<Cell<Option<Bounds<Pixels>>>>,
}

impl ScrollTrack {
    pub fn new(handle: &ScrollHandle, axis: Axis) -> Self {
        Self {
            handle: handle.clone(),
            axis,
            bounds: Rc::default(),
        }
    }

    pub fn overflow(&self) -> bool {
        self.handle.max_offset().along(self.axis) > px(1.0)
    }

    /// Paint a fixed thumb. Kept for callers that do not use [`Scrollbar`].
    pub fn paint<V: 'static>(&self, color: Hsla, owner: &Entity<V>) -> Canvas<(f32, f32)> {
        self.paint_inner(color, owner, None)
    }

    /// Paint a thumb whose width and opacity follow the shared hover spring.
    pub fn paint_with_motion<V: 'static>(
        &self,
        color: Hsla,
        owner: &Entity<V>,
        motion: &ScrollbarMotion,
    ) -> Canvas<(f32, f32)> {
        self.paint_inner(color, owner, Some(motion.clone()))
    }

    fn paint_inner<V: 'static>(
        &self,
        color: Hsla,
        owner: &Entity<V>,
        motion: Option<ScrollbarMotion>,
    ) -> Canvas<(f32, f32)> {
        let track = self.clone();
        let axis = self.axis;
        let overflow = self.overflow();
        let owner = owner.downgrade();
        canvas(
            move |bounds, window, _| {
                track.bounds.set(Some(bounds));
                if track.overflow() != overflow {
                    window.on_next_frame(move |_, app| {
                        let _ = owner.update(app, |_, cx| cx.notify());
                    });
                }
                (
                    track.handle.offset().along(axis) / px(1.0),
                    track.handle.max_offset().along(axis) / px(1.0),
                )
            },
            move |b, (offset, max), window, _| {
                if max <= 1.0 {
                    return;
                }
                let g = scrollbar_geometry(b.size.along(axis) / px(1.0), max, offset);
                let thumb = motion
                    .as_ref()
                    .map_or_else(|| ScrollbarThumb::fixed(color), |motion| {
                        motion.thumb(color)
                    });
                let thumb_bounds = thumb.bounds(b, axis, g.thumb_start, g.thumb_size);
                window.paint_quad(fill(thumb_bounds, thumb.color));
            },
        )
        .size_full()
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
            self.handle
                .set_offset(current.apply_along(axis, |_| px(start)));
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
    if delta.abs() <= 0.1 {
        return;
    }
    let max = (handle.max_offset().along(axis) / px(1.0)).max(0.0);
    handle.set_offset(handle.offset().apply_along(axis, |at| {
        px((at / px(1.0) + delta).clamp(-max, 0.0))
    }));
}

/// List rails seek proportionally; hover still animates the shared thumb.
pub fn panel_scrollbar<V: 'static>(handle: &ScrollHandle, cx: &mut Context<V>) -> Div {
    let ui = crate::theme::Theme::get(cx).ui;
    let track = ScrollTrack::new(handle, Axis::Vertical);
    let owner = cx.entity();
    let color = to_hsla(ui.sb_thumb);
    let paint_track = track.clone();
    let paint_owner = owner.clone();
    let scrollbar_id = named_child(&ElementId::View(owner.entity_id()), "panel-scrollbar");
    let mouse_track = track.clone();
    let track_element = div()
        .size_full()
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |ev, window, _| {
            if let Some(b) = mouse_track.bounds.get()
                && mouse_track.overflow()
            {
                let rel = ((ev.position.y - b.origin.y) / b.size.height).clamp(0.0, 1.0);
                let max = mouse_track.handle.max_offset().y / px(1.0);
                mouse_track.handle.set_offset(point(
                    mouse_track.handle.offset().x,
                    px(-rel * max),
                ));
                window.refresh();
            }
        });
    div()
        .absolute()
        .top_0()
        .right_0()
        .bottom_0()
        .w(px(SCROLLBAR_TRACK_WIDTH))
        .child(Scrollbar::new(
            scrollbar_id,
            track_element,
            move |motion| {
                paint_track
                    .paint_with_motion(color, &paint_owner, &motion)
                    .into_any_element()
            },
        ))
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
