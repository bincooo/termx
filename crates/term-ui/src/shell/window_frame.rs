//! Main-window frame pieces: shadow margins, inset root, resize handles and
//! the perimeter border. Hosts own window geometry decisions; these pieces
//! only render and hit-test.
use gpui::prelude::FluentBuilder;
use gpui::{
    App, Bounds, BoxShadow, CursorStyle, Decorations, Div, InteractiveElement,
    IntoElement, MouseButton, ParentElement, RenderOnce, ResizeEdge,
    Styled, Tiling, Window, div, point, px, size,
};
use term_theme::UiTokens;

use crate::theme::to_hsla;

/// Transparent shadow margin per edge. Tiled edges have no margin; otherwise
/// each edge uses `shadow`. Also installs the matching input region and client
/// inset so the window frame and content agree.
pub fn apply_shadow_margins(window: &mut Window, shadow: f32) -> (f32, f32, f32, f32) {
    let tiling = match window.window_decorations() {
        Decorations::Client { tiling } if !window.is_maximized() && !window.is_fullscreen() => {
            tiling
        }
        _ => Tiling::tiled(),
    };
    let left = if tiling.left { 0.0 } else { shadow };
    let right = if tiling.right { 0.0 } else { shadow };
    let top = if tiling.top { 0.0 } else { shadow };
    let bottom = if tiling.bottom { 0.0 } else { shadow };
    set_shadow_input_region(window, left, right, top, bottom);
    window.set_client_inset(px(
        if matches!(window.window_decorations(), Decorations::Client { .. }) {
            shadow
        } else {
            0.0
        },
    ));
    (left, right, top, bottom)
}

// Native input regions exclude transparent shadows while retaining the entire
// visible frame, including resize handles on its inner edges.
pub fn set_shadow_input_region(
    window: &Window,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
) {
    // On Linux the transparent shadow margin doubles as the edge-resize hit
    // area, so a resizable window keeps the whole surface interactive. Other
    // windows (and other platforms) leave the margin click-through and only the
    // visible panel receives input.
    let resize_margin = cfg!(target_os = "linux") && window.is_resizable();
    if resize_margin || (left == 0.0 && right == 0.0 && top == 0.0 && bottom == 0.0) {
        window.set_input_region(None);
    } else {
        let viewport = window.viewport_size();
        window.set_input_region(Some(&[Bounds::new(
            point(px(left), px(top)),
            size(
                (viewport.width - px(left + right)).max(px(1.0)),
                (viewport.height - px(top + bottom)).max(px(1.0)),
            ),
        )]));
    }
}

pub fn window_shadows(ui: &UiTokens) -> Vec<BoxShadow> {
    vec![BoxShadow {
        color: to_hsla(ui.menu_shadow.with_alpha(118)),
        // No directional offset: the glow must be even on all four edges.
        offset: point(px(0.0), px(0.0)),
        blur_radius: px(3.0),
        spread_radius: px(0.0),
        inset: false,
    }]
}

/// Inset panel inside the window padding: transparent root carrying the
/// window-shadow margins with the shadowed content panel inside.
pub fn window_inset_panel(
    content: impl IntoElement,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    ui: &UiTokens,
) -> Div {
    div()
        .size_full()
        .bg(gpui::transparent_black())
        .pl(px(left))
        .pr(px(right))
        .pt(px(top))
        .pb(px(bottom))
        .child(
            div()
                .size_full()
                .when(left + right + top + bottom > 0.0, |el| {
                    el.shadow(window_shadows(ui))
                })
                .child(content),
        )
}

/// Unpadded window root: the inset panel sits inside the padding while
/// sibling layers (e.g. resize handles) measure from the real window edge
/// so their corners cover the transparent shadow margin too.
pub fn window_root_with_inset(
    content: impl IntoElement,
    left: f32,
    right: f32,
    top: f32,
    bottom: f32,
    ui: &UiTokens,
) -> Div {
    div()
        .relative()
        .size_full()
        .child(window_inset_panel(content, left, right, top, bottom, ui))
}

pub fn resize_edge_enabled(edge: ResizeEdge, tiling: Tiling) -> bool {
    match edge {
        ResizeEdge::Top => !tiling.top,
        ResizeEdge::TopRight => !tiling.top && !tiling.right,
        ResizeEdge::Right => !tiling.right,
        ResizeEdge::BottomRight => !tiling.bottom && !tiling.right,
        ResizeEdge::Bottom => !tiling.bottom,
        ResizeEdge::BottomLeft => !tiling.bottom && !tiling.left,
        ResizeEdge::Left => !tiling.left,
        ResizeEdge::TopLeft => !tiling.top && !tiling.left,
    }
}

pub fn resize_edge_cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top if cfg!(target_os = "linux") => CursorStyle::ResizeUp,
        ResizeEdge::Bottom if cfg!(target_os = "linux") => CursorStyle::ResizeDown,
        ResizeEdge::Left if cfg!(target_os = "linux") => CursorStyle::ResizeLeft,
        ResizeEdge::Right if cfg!(target_os = "linux") => CursorStyle::ResizeRight,
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// Edge/corner resize handles for client-decorated windows. The handle layer
/// is attached to the unpadded window root, so its absolute offsets are
/// measured from the real window edge (including the transparent shadow
/// margin). Each band is widened by the margin on its side so the whole
/// margin is draggable, and the corners use the diagonal resize cursor.
///
/// `thin_left`/`thin_right` shrink the side bands when the host's dock panel
/// on that side is collapsed (the band would otherwise sit over the terminal
/// edge and steal clicks); `shadow_inset` is the host's shadow margin width.
#[derive(gpui::IntoElement)]
pub struct WindowResizeHandles {
    pub thin_left: bool,
    pub thin_right: bool,
    pub shadow_inset: f32,
}

impl RenderOnce for WindowResizeHandles {
    fn render(self, window: &mut Window, _cx: &mut App) -> impl IntoElement {
        if window.is_maximized() || window.is_fullscreen() {
            return div().into_any_element();
        }
        let Decorations::Client { tiling } = window.window_decorations() else {
            return div().into_any_element();
        };

        let edge_px = 4.0_f32;
        // Keep the original 10px corner drag size. The corner handle is still
        // offset by the shadow margin so the transparent margin next to a
        // corner stays draggable, matching the edge bands.
        let corner_px = 10.0_f32;
        let margin = self.shadow_inset;
        let side = |tiled: bool| if tiled { 0.0 } else { margin };
        let left_i = side(tiling.left);
        let right_i = side(tiling.right);
        let top_i = side(tiling.top);
        let bottom_i = side(tiling.bottom);

        // Bands cover the transparent margin plus a few pixels of the panel edge.
        let left_w = px(left_i + if self.thin_left { 1.5 } else { edge_px });
        let right_w = px(right_i + if self.thin_right { 1.5 } else { edge_px });
        let top_h = px(top_i + edge_px);
        let bottom_h = px(bottom_i + edge_px);
        let corner_lw = px(left_i + corner_px);
        let corner_rw = px(right_i + corner_px);
        let corner_th = px(top_i + corner_px);
        let corner_bh = px(bottom_i + corner_px);

        let handle = |id: &'static str, edge: ResizeEdge| {
            div()
                .id(id)
                .absolute()
                .occlude()
                .cursor(resize_edge_cursor(edge))
                .on_mouse_down(MouseButton::Left, move |_ev, window, cx| {
                    window.start_window_resize(edge);
                    cx.stop_propagation();
                })
        };

        div()
            .id("client-window-resize-handles")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .when(resize_edge_enabled(ResizeEdge::Top, tiling), |h| {
                h.child(
                    handle("client-window-resize-top", ResizeEdge::Top)
                        .top_0()
                        .left(px(left_i + corner_px))
                        .right(px(right_i + corner_px))
                        .h(top_h),
                )
            })
            .when(resize_edge_enabled(ResizeEdge::Bottom, tiling), |h| {
                h.child(
                    handle("client-window-resize-bottom", ResizeEdge::Bottom)
                        .bottom_0()
                        .left(px(left_i + corner_px))
                        .right(px(right_i + corner_px))
                        .h(bottom_h),
                )
            })
            .when(resize_edge_enabled(ResizeEdge::Left, tiling), |h| {
                h.child(
                    handle("client-window-resize-left", ResizeEdge::Left)
                        .top(px(top_i + corner_px))
                        .bottom(px(bottom_i + corner_px))
                        .left_0()
                        .w(left_w),
                )
            })
            .when(resize_edge_enabled(ResizeEdge::Right, tiling), |h| {
                h.child(
                    handle("client-window-resize-right", ResizeEdge::Right)
                        .top(px(top_i + corner_px))
                        .bottom(px(bottom_i + corner_px))
                        .right_0()
                        .w(right_w),
                )
            })
            .when(resize_edge_enabled(ResizeEdge::TopLeft, tiling), |h| {
                h.child(
                    handle("client-window-resize-top-left", ResizeEdge::TopLeft)
                        .top_0()
                        .left_0()
                        .w(corner_lw)
                        .h(corner_th),
                )
            })
            .when(
                resize_edge_enabled(ResizeEdge::TopRight, tiling),
                |h| {
                    h.child(
                        handle("client-window-resize-top-right", ResizeEdge::TopRight)
                            .top_0()
                            .right_0()
                            .w(corner_rw)
                            .h(corner_th),
                    )
                },
            )
            .when(
                resize_edge_enabled(ResizeEdge::BottomRight, tiling),
                |h| {
                    h.child(
                        handle(
                            "client-window-resize-bottom-right",
                            ResizeEdge::BottomRight,
                        )
                        .bottom_0()
                        .right_0()
                        .w(corner_rw)
                        .h(corner_bh),
                    )
                },
            )
            .when(
                resize_edge_enabled(ResizeEdge::BottomLeft, tiling),
                |h| {
                    h.child(
                        handle("client-window-resize-bottom-left", ResizeEdge::BottomLeft)
                            .bottom_0()
                            .left_0()
                            .w(corner_lw)
                            .h(corner_bh),
                    )
                },
            )
            .into_any_element()
    }
}

/// macOS-style crisp 1px outer window perimeter border (adapts to the theme),
/// drawn only while custom decorations are active (`visible`) and the window
/// is neither maximized nor fullscreen.
#[derive(gpui::IntoElement)]
pub struct WindowBorderOverlay {
    pub visible: bool,
}

impl RenderOnce for WindowBorderOverlay {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let ui = crate::theme::Theme::get(cx).ui;
        div()
            .when(
                self.visible && !window.is_maximized() && !window.is_fullscreen(),
                |el| {
                    el.absolute()
                        .top_0()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .border_1()
                        .border_color(to_hsla(ui.window_border))
                },
            )
    }
}
