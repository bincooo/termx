//! Compact horizontal slider: a 2px track with a 10×12 thumb, plus an
//! optional end label (the read-only display form). Callers own the value
//! and behavior; this component owns the chrome, the measured track bounds
//! (for external drag wiring, like [`crate::Select`]'s bounds sink) and
//! press forwarding.
use crate::to_hsla;
use gpui::{
    App, Bounds, ElementId, Hsla, InteractiveElement, MouseButton, MouseDownEvent, ParentElement,
    Pixels, SharedString, StyleRefinement, Styled, Window, canvas, div, px, relative,
};
use std::cell::Cell;
use std::rc::Rc;
use term_theme::UiTokens;

/// Thumb travel is inset 5px from each end of the track area, so the thumb's
/// center runs along the track line.
pub const SLIDER_THUMB_INSET: f32 = 5.0;
/// Thumb size in logical pixels.
pub const SLIDER_THUMB_WIDTH: f32 = 10.0;
pub const SLIDER_THUMB_HEIGHT: f32 = 12.0;

/// Map a pointer x-position over `bounds` to a slider fraction in `0.0..=1.0`,
/// accounting for the 5px thumb inset at both ends.
#[must_use]
pub fn slider_fraction_from_position(x: Pixels, bounds: Bounds<Pixels>) -> f32 {
    let width = f32::from(bounds.size.width).max(2.0 * SLIDER_THUMB_INSET) - 2.0 * SLIDER_THUMB_INSET;
    ((f32::from(x - bounds.origin.x) - SLIDER_THUMB_INSET) / width.max(1.0)).clamp(0.0, 1.0)
}

#[derive(Clone, Copy)]
struct SliderPalette {
    track: Hsla,
    thumb: Hsla,
    ink: Hsla,
}

/// A horizontal slider showing `fraction` (clamped to `0.0..=1.0`). Attach
/// `.on_mouse_down(...)` for presses (the handler receives the raw event and
/// typically combines it with a `.bounds_sink(...)` cell to start a drag);
/// drag continuation stays with the host window, which sees the full pointer
/// stream.
#[derive(gpui::IntoElement)]
pub struct Slider {
    id: ElementId,
    fraction: f32,
    label: Option<SharedString>,
    palette: SliderPalette,
    bounds_sink: Option<Rc<Cell<Option<Bounds<Pixels>>>>>,
    on_mouse_down: Option<Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>>,
    style: StyleRefinement,
    children: Vec<gpui::AnyElement>,
}

impl Slider {
    /// An interactive slider at `fraction`; theme colors resolve from `ui`.
    pub fn new(id: impl Into<ElementId>, fraction: f32, ui: &UiTokens) -> Self {
        Self {
            id: id.into(),
            fraction: fraction.clamp(0.0, 1.0),
            label: None,
            palette: SliderPalette {
                track: to_hsla(ui.control_line),
                thumb: to_hsla(ui.muted),
                ink: to_hsla(ui.muted),
            },
            bounds_sink: None,
            on_mouse_down: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }

    /// Read-only display pinned at the right end with an end label (the
    /// former `create_form_readonly_slider` form display).
    pub fn readonly(id: impl Into<ElementId>, label: impl Into<SharedString>, ui: &UiTokens) -> Self {
        Self::new(id, 1.0, ui).label(label)
    }

    /// End label rendered after the track (value readout).
    pub fn label(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    /// Replace the shown fraction.
    pub fn fraction(mut self, fraction: f32) -> Self {
        self.fraction = fraction.clamp(0.0, 1.0);
        self
    }

    /// Publish the measured track-area bounds to a caller-owned cell each
    /// frame (external drag handling reads them, like Select's bounds sink).
    pub fn bounds_sink(mut self, sink: Rc<Cell<Option<Bounds<Pixels>>>>) -> Self {
        self.bounds_sink = Some(sink);
        self
    }

    /// Invoked on left-button press anywhere on the slider. Also enables the
    /// pointer cursor.
    pub fn on_mouse_down(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mouse_down = Some(Rc::new(handler));
        self
    }
}

impl Styled for Slider {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Slider {
    fn extend(&mut self, elements: impl IntoIterator<Item = gpui::AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for Slider {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let palette = self.palette;
        let fraction = self.fraction;
        let mut el = div().id(self.id);
        *el.style() = self.style;
        el = el
            .h(px(crate::METRO_COMPACT_FORM_HEIGHT))
            .relative()
            .flex()
            .items_center()
            .gap(px(15.0));
        if self.on_mouse_down.is_some() {
            el = el.cursor_pointer();
        }
        let mut track = div()
            .relative()
            .flex_1()
            .h_full()
            .flex()
            .items_center();
        if let Some(sink) = &self.bounds_sink {
            let sink = sink.clone();
            track = track.child(
                canvas(move |bounds, _, _| sink.set(Some(bounds)), |_, (), _, _| {})
                    .absolute()
                    .size_full(),
            );
        }
        track = track
            .child(
                div()
                    .absolute()
                    .left(px(SLIDER_THUMB_INSET))
                    .right(px(SLIDER_THUMB_INSET))
                    .h(px(2.0))
                    .bg(palette.track),
            )
            .child(
                div()
                    .absolute()
                    .left(relative(fraction))
                    .ml(px(-SLIDER_THUMB_WIDTH * fraction))
                    .top(px(7.0))
                    .w(px(SLIDER_THUMB_WIDTH))
                    .h(px(SLIDER_THUMB_HEIGHT))
                    .bg(palette.thumb),
            );
        el = el.child(track);
        if let Some(label) = &self.label {
            el = el.child(
                div()
                    .text_size(crate::ui_text_size(12.0))
                    .text_color(palette.ink)
                    .child(label.clone()),
            );
        }
        for child in self.children {
            el = el.child(child);
        }
        if let Some(handler) = &self.on_mouse_down {
            let handler = Rc::clone(handler);
            el = el.on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                handler(ev, window, cx);
            });
        }
        el
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{point, size};

    #[test]
    fn fraction_from_position_clamps_and_accounts_for_thumb_inset() {
        let bounds = Bounds::new(point(px(10.0), px(0.0)), size(px(110.0), px(26.0)));
        assert_eq!(slider_fraction_from_position(px(0.0), bounds), 0.0);
        assert_eq!(slider_fraction_from_position(px(15.0), bounds), 0.0);
        assert_eq!(slider_fraction_from_position(px(65.0), bounds), 0.5);
        assert_eq!(slider_fraction_from_position(px(115.0), bounds), 1.0);
        assert_eq!(slider_fraction_from_position(px(200.0), bounds), 1.0);
    }

    #[test]
    fn readonly_slider_pins_thumb_at_right_end() {
        let ui = term_theme::MetroTheme::for_mode(term_theme::MetroThemeMode::Dark).ui;
        let slider = Slider::readonly("ro", "Value", &ui);
        assert_eq!(slider.fraction, 1.0);
    }
}
