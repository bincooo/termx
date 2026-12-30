//! Splitter drag state and drag handles. The state machine (targets and
//! position-to-ratio transitions) lives here; hosts apply the resulting
//! geometry to their own layout state from their mouse-move handlers.
//!
//! A drag session starts from a splitter's `on_start` callback (or a host's
//! own resize handle), advances through [`DragTarget::ratio_at`] for split
//! panes, and ends when the host clears its target on mouse-up.
use std::rc::Rc;

use gpui::{
    App, InteractiveElement, MouseButton, RenderOnce, Styled, Window, div, px,
};

use crate::theme::to_hsla;

/// What a splitter drag is resizing. `start_pos`/`span`/`ratio` capture the
/// pointer position and pane geometry at drag start so moves convert to a
/// new ratio without re-measuring.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum DragTarget {
    LeftWidth,
    RightWidth,
    FooterHeight,
    TerminalSplitResize {
        path: usize,
        vertical: bool,
        start_pos: f32,
        span: f32,
        ratio: f32,
    },
    ScrollbarThumb {
        start_mouse: f32,
        start_offset: f32,
        travel: f32,
    },
}

impl DragTarget {
    /// New split ratio for a pointer at `current` on the drag axis (the
    /// host supplies the axis-appropriate coordinate). `None` for targets
    /// that do not resize a ratio-based split.
    pub fn ratio_at(&self, current: f32) -> Option<f32> {
        match self {
            DragTarget::TerminalSplitResize {
                start_pos, span, ratio, ..
            } => Some(ratio + (current - start_pos) / span),
            _ => None,
        }
    }
}

/// Vertical (left/right edge) splitter drag handle.
#[derive(gpui::IntoElement)]
pub struct VerticalSplitter {
    pub id: &'static str,
    pub target: DragTarget,
    pub active: bool,
    pub thickness: f32,
    pub on_start: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl RenderOnce for VerticalSplitter {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let rest_bg = to_hsla(ui.split_handle_bg);
        let hover_bg = to_hsla(ui.split_handle_hover_bg);
        let on_start = self.on_start.clone();
        div()
            .id(self.id)
            .w(px(self.thickness))
            .h_full()
            .flex_shrink_0()
            .bg(if self.active { hover_bg } else { rest_bg })
            .hover(move |s| s.bg(hover_bg))
            .cursor_ew_resize()
            .on_mouse_down(
                MouseButton::Left,
                move |_ev, window, cx| on_start(window, cx),
            )
    }
}

/// Horizontal (top/bottom edge) splitter drag handle.
#[derive(gpui::IntoElement)]
pub struct HorizontalSplitter {
    pub id: &'static str,
    pub target: DragTarget,
    pub active: bool,
    pub thickness: f32,
    pub on_start: Rc<dyn Fn(&mut Window, &mut App)>,
}

impl RenderOnce for HorizontalSplitter {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl gpui::IntoElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let rest_bg = to_hsla(ui.split_handle_bg);
        let hover_bg = to_hsla(ui.split_handle_hover_bg);
        let on_start = self.on_start.clone();
        div()
            .id(self.id)
            .w_full()
            .h(px(self.thickness))
            .flex_shrink_0()
            .bg(if self.active { hover_bg } else { rest_bg })
            .hover(move |s| s.bg(hover_bg))
            .cursor_ns_resize()
            .on_mouse_down(
                MouseButton::Left,
                move |_ev, window, cx| on_start(window, cx),
            )
    }
}
