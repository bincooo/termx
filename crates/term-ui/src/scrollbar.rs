//! Shared scrollbar geometry and the panel list scrollbar. Never makes a thumb
//! larger than its actual track.
use gpui::{
    AnyElement, App, Bounds, ElementId, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, ScrollHandle, Styled, WeakEntity, Window, canvas, div, fill, point, px,
    size,
};
use std::{cell::Cell, rc::Rc};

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
pub fn create_scrollbar_geometry(viewport: f32, maximum: f32, offset: f32) -> ScrollbarGeometry {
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

/// Vertical scrollbar laid over the right edge of the list scrolled by
/// `handle`; pressing the track jumps there. Re-renders the owning view when the
/// content starts or stops overflowing. The view is notified through the weak
/// entity captured at construction (same wiring the old factory took from
/// `Context`), so business panels pass `cx.entity().downgrade()`.
pub struct PanelScrollbar<V: 'static> {
    handle: ScrollHandle,
    thumb: Hsla,
    view: WeakEntity<V>,
}

/// Element wrapper for the generic [`PanelScrollbar`] (same pattern as
/// `SelectElement` / `NumberFieldElement`).
pub struct PanelScrollbarElement<V: 'static> {
    scrollbar: Option<PanelScrollbar<V>>,
    element: Option<AnyElement>,
}

impl<V: 'static> PanelScrollbarElement<V> {
    fn element(&mut self, window: &mut Window, cx: &mut App) -> &mut AnyElement {
        if self.element.is_none() {
            let scrollbar = self
                .scrollbar
                .take()
                .expect("PanelScrollbar must not render twice");
            self.element =
                Some(gpui::RenderOnce::render(scrollbar, window, cx).into_any_element());
        }
        self.element.as_mut().expect("element just rendered")
    }
}

impl<V: 'static> gpui::Element for PanelScrollbarElement<V> {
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
    ) -> (gpui::LayoutId, <AnyElement as gpui::Element>::RequestLayoutState) {
        <AnyElement as gpui::Element>::request_layout(
            self.element(window, cx),
            id,
            inspector_id,
            window,
            cx,
        )
    }

    fn prepaint(
        &mut self,
        id: Option<&gpui::GlobalElementId>,
        inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        request_layout: &mut <AnyElement as gpui::Element>::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> <AnyElement as gpui::Element>::PrepaintState {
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
        bounds: Bounds<Pixels>,
        request_layout: &mut <AnyElement as gpui::Element>::RequestLayoutState,
        prepaint: &mut <AnyElement as gpui::Element>::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        <AnyElement as gpui::Element>::paint(
            self.element(window, cx),
            id,
            inspector_id,
            bounds,
            request_layout,
            prepaint,
            window,
            cx,
        );
    }
}

impl<V: 'static> PanelScrollbar<V> {
    pub fn new(handle: &ScrollHandle, thumb: Hsla, view: WeakEntity<V>) -> Self {
        Self {
            handle: handle.clone(),
            thumb,
            view,
        }
    }
}

impl<V: 'static> gpui::IntoElement for PanelScrollbar<V> {
    type Element = PanelScrollbarElement<V>;

    fn into_element(self) -> Self::Element {
        PanelScrollbarElement {
            scrollbar: Some(self),
            element: None,
        }
    }
}

impl<V: 'static> gpui::RenderOnce for PanelScrollbar<V> {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let handle_paint = self.handle.clone();
        let handle_click = self.handle.clone();
        let has_overflow = self.handle.max_offset().y > px(1.0);
        let weak_view = self.view;
        let thumb = self.thumb;
        let track_bounds = Rc::new(Cell::new(None::<Bounds<Pixels>>));
        let track_prepaint = track_bounds.clone();
        let track_click = track_bounds.clone();
        div()
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(10.0))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev, _, _| {
                if let Some(bounds) = track_click.get() {
                    let max = handle_click.max_offset().y / px(1.0);
                    if max > 1.0 {
                        let rel =
                            ((ev.position.y - bounds.origin.y) / bounds.size.height).clamp(0.0, 1.0);
                        let cur = handle_click.offset();
                        handle_click.set_offset(point(cur.x, px(-rel * max)));
                    }
                }
            })
            .child(
                canvas(
                    move |bounds, window, _cx| {
                        track_prepaint.set(Some(bounds));
                        let now_overflow = handle_paint.max_offset().y > px(1.0);
                        if now_overflow != has_overflow {
                            let weak = weak_view.clone();
                            window.on_next_frame(move |_, app| {
                                let _ = weak.update(app, |_, cx| cx.notify());
                            });
                        }
                        (
                            handle_paint.offset().y / px(1.0),
                            handle_paint.max_offset().y / px(1.0),
                        )
                    },
                    move |bounds: Bounds<Pixels>,
                          (off_y, max_y): (f32, f32),
                          window: &mut Window,
                          _cx| {
                        if max_y <= 1.0 {
                            return;
                        }
                        let geometry =
                            create_scrollbar_geometry(bounds.size.height / px(1.0), max_y, off_y);
                        window.paint_quad(fill(
                            Bounds::new(
                                point(
                                    bounds.origin.x + px(2.0),
                                    bounds.origin.y + px(geometry.thumb_start),
                                ),
                                size(px(6.0), px(geometry.thumb_size)),
                            ),
                            thumb,
                        ));
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tiny_tracks_never_panic_or_exceed_the_viewport() {
        for viewport in [0.0, 1.0, 4.0, 16.0, 20.0, 24.0, 27.0, 28.0, 100.0] {
            for offset in [0.0, -50.0, -100.0] {
                let g = create_scrollbar_geometry(viewport, 100.0, offset);
                assert!(g.thumb_size >= 0.0 && g.thumb_size <= g.track_size);
                assert!(g.thumb_start >= 0.0 && g.thumb_start + g.thumb_size <= viewport + 0.001);
            }
        }
    }
    #[test]
    fn normal_track_uses_the_same_geometry_for_paint_and_drag() {
        let top = create_scrollbar_geometry(100.0, 100.0, 0.0);
        let bottom = create_scrollbar_geometry(100.0, 100.0, -100.0);
        assert_eq!(top.track_size, 96.0);
        assert_eq!(top.thumb_size, 48.0);
        assert_eq!(top.thumb_start, 2.0);
        assert_eq!(bottom.thumb_start, 50.0);
        assert_eq!(bottom.travel, 48.0);
    }
    #[test]
    fn non_finite_inputs_are_safe() {
        let g = create_scrollbar_geometry(f32::NAN, f32::INFINITY, f32::NAN);
        assert_eq!(g.track_size, 0.0);
        assert_eq!(g.thumb_size, 0.0);
    }
}
