//! Reusable, empty dialog layout primitives. Callers own content and actions.
mod win_handle_regist;

pub use win_handle_regist::WindowHandleRegistry;

use crate::layout::h_stack;
use crate::layout::{SCROLLBAR_TRACK_WIDTH, ScrollTrack, Scrollbar, drag_thumb};
use crate::layout::LayoutExt as _;
use crate::primitives::{IconName, tinted_icon};
use crate::theme::to_hsla;
use gpui::{
    AnyElement, App, Axis, Bounds, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, RenderOnce, ScrollHandle, SharedString, Size,
    StatefulInteractiveElement, Styled, TitlebarOptions, Window, WindowBackgroundAppearance,
    WindowBounds, WindowControlArea, WindowDecorations, WindowKind, WindowOptions, div, point, px,
    prelude::FluentBuilder, size,
};
use std::rc::Rc;

/// Bounds for a dialog window of `dialog_w × dialog_h` centered on the
/// parent window bounds, falling back to the display center when the
/// parent bounds are unknown or empty.
pub fn dialog_window_bounds(
    parent_bounds: Option<Bounds<Pixels>>,
    dialog_w: f32,
    dialog_h: f32,
    cx: &gpui::App,
) -> Bounds<Pixels> {
    let dialog_size = size(px(dialog_w), px(dialog_h));
    if let Some(pb) = parent_bounds
        && pb.size.width > px(0.0)
        && pb.size.height > px(0.0)
    {
        let center = pb.center();
        Bounds::new(
            point(
                (center.x - dialog_size.width * 0.5).max(px(0.0)),
                (center.y - dialog_size.height * 0.5).max(px(0.0)),
            ),
            dialog_size,
        )
    } else {
        Bounds::centered(None, dialog_size, cx)
    }
}

/// Native options shared by the app's dialog windows: a modal
/// [`WindowKind::Dialog`] bound to the focused parent window — X11 sets
/// `WM_TRANSIENT_FOR` + `_NET_WM_WINDOW_TYPE_DIALOG` and Wayland creates an
/// `xdg_dialog` with `set_modal`, so the desktop keeps one grouped
/// top-level window instead of two — plus client decorations over a
/// transparent background and a transparent title bar without traffic
/// lights.
pub fn dialog_window_options(
    title: impl Into<SharedString>,
    bounds: Bounds<Pixels>,
    min_size: Size<Pixels>,
    app_id: &str,
) -> WindowOptions {
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(min_size),
        window_decorations: Some(WindowDecorations::Client),
        window_background: WindowBackgroundAppearance::Transparent,
        kind: WindowKind::Dialog,
        app_id: Some(app_id.to_owned()),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        focus: true,
        show: true,
        is_movable: true,
        is_resizable: true,
        is_minimizable: true,
        ..Default::default()
    }
}

// Shared styling only: embedded and native headers retain different hit targets.
fn dialog_titlebar_style<E: Styled>(el: E, cx: &gpui::App) -> E {
        let ui = crate::theme::Theme::get(cx).ui;
    el.h(px(crate::theme::DIALOG_TITLE_HEIGHT))
        .w_full()
        .flex_shrink_0()
        // Keep the category/title close to the left edge; only a small inset.
        .pl(px(8.0))
        .bg(to_hsla(ui.dialog_title_bg))
        .border_b_1()
        .border_color(to_hsla(ui.line))
        .row_center()
        .justify_between()
}

fn dialog_category(cx: &gpui::App, category: impl Into<SharedString>) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    div()
        .px(px(4.0))
        .py(px(2.0))
        .bg(to_hsla(ui.dialog_category_bg))
        .ui_text(11.0, ui.dialog_category_ink)
        .child(category.into())
}

/// A title area with native window dragging and a caller-supplied close control.
pub fn dialog_titlebar(
    cx: &gpui::App,
    _accent: Hsla,
    category: impl Into<SharedString>,
    title: impl Into<SharedString>,
    close: impl IntoElement,
) -> gpui::Stateful<gpui::Div> {
        let ui = crate::theme::Theme::get(cx).ui;
    dialog_titlebar_style(div().id("dialog-window-titlebar"), cx)
        .child(
            div()
                .id("dialog-window-drag-region")
                .window_control_area(WindowControlArea::Drag)
                .flex_1()
                .h_full()
                .row_center()
                .ui_text(12.0, ui.dialog_title_ink)
                .on_mouse_down(gpui::MouseButton::Left, |_, window, _| {
                    window.start_window_move()
                })
                .gap(px(crate::theme::SPACE_RELATED))
                .child(dialog_category(cx, category))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(title.into()),
                ),
        )
        .child(close)
}

/// The body region between a dialog's fixed title bar and footer. Ported
/// from Ely's dialog body contract: the region mounts `overflow_y_scroll`
/// unconditionally — GPUI keeps it inert while the content fits, so no
/// "should it scroll" decision is ever made — and an overlay scrollbar
/// strip stays mounted with the thumb drawn during paint only when the
/// content actually overflows. Paint-time drawing means thumb position and
/// visibility are always current, with no one-frame lag to chase. The
/// scroll handle lives in keyed window state, so callers neither own state
/// nor wire wheel or drag events. The viewport owns the dialog insets and
/// the shared content gap, as Ely's dialog body owns its `p_6` padding —
/// callers supply bare content blocks. The strip hosts the shared animated
/// [`Scrollbar`] thumb (hover spring), as panels and menus render theirs.
#[derive(gpui::IntoElement)]
pub struct DialogScroll {
    id: ElementId,
    /// Grow to fill the dialog between its fixed title bar and footer
    /// (`Dialog::window`). Off for the auto-height embedded card, where a
    /// growing flex child would fight the content-sized height, as in
    /// Ely's dialog body, which only grows under a fixed height.
    fill: bool,
    body: Vec<AnyElement>,
}

/// A thumb drag captured on the track: the offset where the drag began, the
/// thumb travel, and the pointer's start position.
#[derive(Clone, Copy)]
struct DialogScrollDrag {
    initial: f32,
    travel: f32,
    start_y: f32,
}

impl DialogScroll {
    /// A scrollable body region under `id`.
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            fill: false,
            body: Vec::new(),
        }
    }

    /// Grow between the fixed title bar and footer instead of sizing to the
    /// content; the window variant sets this.
    pub fn fill(mut self, fill: bool) -> Self {
        self.fill = fill;
        self
    }
}

impl ParentElement for DialogScroll {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for DialogScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let id = self.id;
        let handle = window
            .use_keyed_state((id.clone(), "handle"), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let drag = window.use_keyed_state((id.clone(), "drag"), cx, |_, _| {
            None::<DialogScrollDrag>
        });
        let ui = crate::theme::Theme::get(cx).ui;
        // The thumb floats over body text, so it needs real contrast to be
        // found at a glance. The rest token (`sb_thumb`, tuned for rails
        // over bare panels) washes out over content; the hover token holds
        // roughly 4:1 in every theme, as Ely's `Scrollbar::over` promises.
        let thumb_color = to_hsla(ui.sb_thumb_hover);

        let viewport = div()
            .id((id.clone(), "viewport"))
            .size_full()
            .min_w_0()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .track_scroll(&handle)
            .px(px(crate::theme::DIALOG_HORIZONTAL_INSET))
            .pt(px(16.0))
            .pb(px(16.0))
            .column_stack()
            .gap(px(crate::theme::SPACE_GROUP))
            .children(
                self.body
                    .into_iter()
                    .map(|child| div().w_full().min_w_0().child(child)),
            );

        // The shared custom scrollbar: a `ScrollTrack` supplies the animated
        // thumb canvas and the press geometry (jump-on-miss, drag anchor),
        // and `Scrollbar` adds the hover spring. The canvas repaints on every
        // frame, so overflow flips show up on the next streamed frame; the
        // keyed drag entity stands in as the canvas' notify target.
        let track = ScrollTrack::new(&handle, Axis::Vertical);
        let paint_track = track.clone();
        let press_track = track.clone();
        let press_drag = drag.clone();
        let track_element = div()
            .size_full()
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, move |ev, window, cx| {
                // Jumps when the press misses the thumb, then drags from there.
                let Some((initial, travel)) = press_track.grab(ev.position) else {
                    return;
                };
                press_drag.update(cx, |drag, _| {
                    *drag = Some(DialogScrollDrag {
                        initial,
                        travel,
                        start_y: f32::from(ev.position.y),
                    });
                });
                window.refresh();
                cx.stop_propagation();
            });
        let paint_owner = drag.clone();
        let strip = div()
            .id((id.clone(), "track"))
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(SCROLLBAR_TRACK_WIDTH))
            .child(Scrollbar::new(
                (id.clone(), "thumb"),
                track_element,
                move |motion| {
                    paint_track
                        .paint_with_motion(thumb_color, &paint_owner, &motion)
                        .into_any_element()
                },
            ));

        let move_drag = drag.clone();
        let move_handle = handle.clone();
        let up_drag = drag.clone();
        let up_out_drag = drag.clone();
        div()
            .id((id.clone(), "scroll-root"))
            .relative()
            .min_h_0()
            .min_w_0()
            .when(self.fill, |root| root.flex_1())
            .on_mouse_move(move |event, window, cx| {
                let Some(drag) = *move_drag.read(cx) else {
                    return;
                };
                if event.pressed_button != Some(MouseButton::Left) {
                    move_drag.update(cx, |drag, _| *drag = None);
                    window.refresh();
                    cx.stop_propagation();
                    return;
                }
                let delta = f32::from(event.position.y) - drag.start_y;
                drag_thumb(&move_handle, Axis::Vertical, delta, drag.initial, drag.travel);
                window.refresh();
                cx.stop_propagation();
            })
            .on_mouse_up(MouseButton::Left, move |_, window, cx| {
                if up_drag.read(cx).is_some() {
                    up_drag.update(cx, |drag, _| *drag = None);
                    window.refresh();
                }
            })
            .on_mouse_up_out(MouseButton::Left, move |_, window, cx| {
                if up_out_drag.read(cx).is_some() {
                    up_out_drag.update(cx, |drag, _| *drag = None);
                    window.refresh();
                }
            })
            .child(viewport)
            .child(strip)
    }
}
/// Empty fixed footer; callers supply their own buttons and handlers.
pub fn dialog_footer(cx: &gpui::App) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    div()
        .h(px(crate::theme::DIALOG_FOOTER_HEIGHT))
        .flex_shrink_0()
        .px(px(crate::theme::DIALOG_HORIZONTAL_INSET))
        .border_t_1()
        .border_color(to_hsla(ui.line))
        .bg(to_hsla(ui.pane_title_bg))
        .row_center()
        .justify_end()
        .gap(px(crate::theme::SPACE_RELATED))
}

/// Header for an in-window dialog; deliberately does not drag the OS window.
pub fn dialog_embedded_titlebar(
    cx: &gpui::App,
    category: impl Into<SharedString>,
    title: impl Into<SharedString>,
    close: impl IntoElement,
) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    dialog_titlebar_style(div(), cx)
        .child(
            h_stack()
                .flex_1()
                .h_full()
                .gap(px(crate::theme::SPACE_RELATED))
                .ui_text(12.0, ui.dialog_title_ink)
                .child(dialog_category(cx, category))
                .child(
                    div()
                        .font_weight(gpui::FontWeight::BOLD)
                        .child(title.into()),
                ),
        )
        .child(close)
}

/// Shared dialog surface; interaction and contents are supplied by the caller.
pub fn dialog_surface<E: Styled>(el: E, cx: &gpui::App) -> E {
    let colors = crate::theme::DesignColors::from_ui(cx);
    el.relative()
        .size_full()
        .bg(to_hsla(colors.surface_overlay))
        .column_stack()
        .overflow_hidden()
}

/// Border overlay used by desktop dialog windows.
pub fn dialog_border(cx: &gpui::App) -> gpui::Div {
    let colors = crate::theme::DesignColors::from_ui(cx);
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .bottom_0()
        .border_1()
        .border_color(to_hsla(colors.border_window))
}

/// Host close callback for a [`Dialog`]. Receives plain window/app context;
/// hosts service it through their own entity handle.
pub type DialogCloseHandler = Rc<dyn Fn(&mut Window, &mut App)>;

#[derive(Clone, Copy, PartialEq, Eq)]
enum DialogKind {
    Embedded,
    Window,
}

/// Ely-style dialog shell: category + title bar, body content supplied via
/// `ParentElement`, and a footer action row. Two variants share the
/// structure:
///
/// - [`Dialog::embedded`] — in-window modal: dimmed scrim plus a centered,
///   shadowed card at a fixed width.
/// - [`Dialog::window`] — full-window surface for native dialog windows:
///   a draggable title bar plus a border overlay when custom chrome is on.
///   The body sits in a [`DialogScroll`] region between the title bar and
///   the footer, so it scrolls when the window shrinks below its content.
///
/// Dismissal triggers are opt-in. Hosts that own their key routing (Escape
/// handling, per-dialog guards) leave them off and close from their own
/// handlers, as before; `on_close` then only powers the optional close
/// button, scrim click (`scrim_closes`) and Escape (`escape_closes`).
#[derive(gpui::IntoElement)]
pub struct Dialog {
    kind: DialogKind,
    id: ElementId,
    category: SharedString,
    title: SharedString,
    width_px: Option<f32>,
    backdrop: bool,
    custom_chrome: bool,
    close_button: bool,
    on_close: Option<DialogCloseHandler>,
    scrim_closes: bool,
    escape_closes: bool,
    focus: Option<FocusHandle>,
    key_context: Option<&'static str>,
    body: Vec<AnyElement>,
    actions: Vec<AnyElement>,
}

impl Dialog {
    /// In-window modal card over a dimmed scrim (see [`Dialog::backdrop`]).
    pub fn embedded(
        id: impl Into<ElementId>,
        category: impl Into<SharedString>,
        title: impl Into<SharedString>,
    ) -> Self {
        Self::new(DialogKind::Embedded, id, category, title)
    }

    /// Full-window dialog surface for a native dialog window.
    pub fn window(
        id: impl Into<ElementId>,
        category: impl Into<SharedString>,
        title: impl Into<SharedString>,
    ) -> Self {
        Self::new(DialogKind::Window, id, category, title)
    }

    fn new(
        kind: DialogKind,
        id: impl Into<ElementId>,
        category: impl Into<SharedString>,
        title: impl Into<SharedString>,
    ) -> Self {
        Self {
            kind,
            id: id.into(),
            category: category.into(),
            title: title.into(),
            width_px: None,
            backdrop: true,
            custom_chrome: matches!(kind, DialogKind::Window),
            close_button: false,
            on_close: None,
            scrim_closes: false,
            escape_closes: false,
            focus: None,
            key_context: None,
            body: Vec::new(),
            actions: Vec::new(),
        }
    }

    /// Card width in pixels (embedded variant; defaults to 480).
    pub fn width(mut self, width_px: f32) -> Self {
        self.width_px = Some(width_px);
        self
    }

    /// Render the dimmed scrim behind the card (embedded; default true).
    /// Full-window hosts such as the lock screen pass false.
    pub fn backdrop(mut self, show: bool) -> Self {
        self.backdrop = show;
        self
    }

    /// Window variant: draggable title bar plus border overlay (custom
    /// chrome); when off, an embedded-style heading sits under the
    /// OS-decorated frame instead.
    pub fn custom_chrome(mut self, custom: bool) -> Self {
        self.custom_chrome = custom;
        self
    }

    /// Show a close (X) button in the title bar; requires `on_close`.
    pub fn close_button(mut self, show: bool) -> Self {
        self.close_button = show;
        self
    }

    /// Host close action backing the close button and enabled triggers.
    pub fn on_close(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_close = Some(Rc::new(handler));
        self
    }

    /// Close when the scrim is clicked (embedded; default false).
    pub fn scrim_closes(mut self, closes: bool) -> Self {
        self.scrim_closes = closes;
        self
    }

    /// Close on Escape (default false). Enable only when this dialog's
    /// subtree should own Escape; hosts with a central key router keep it
    /// off to avoid double handling.
    pub fn escape_closes(mut self, closes: bool) -> Self {
        self.escape_closes = closes;
        self
    }

    /// Focus handle tracked on the window-variant root.
    pub fn focus(mut self, focus: FocusHandle) -> Self {
        self.focus = Some(focus);
        self
    }

    /// Key context stamped on the window-variant root.
    pub fn key_context(mut self, context: &'static str) -> Self {
        self.key_context = Some(context);
        self
    }

    /// Append one footer action element. Actions render right-aligned in
    /// the shared footer row, which appears only when non-empty.
    pub fn action(mut self, element: impl IntoElement + 'static) -> Self {
        self.actions.push(element.into_any_element());
        self
    }

    fn close_control(&self, cx: &App) -> AnyElement {
        let Some(handler) = self.on_close.clone().filter(|_| self.close_button) else {
            return div().into_any_element();
        };
        let ui = crate::theme::Theme::get(cx).ui;
        h_stack()
            .flex_shrink_0()
            .h_full()
            .px(px(10.0))
            .items_center()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                handler(window, cx);
                cx.stop_propagation();
            })
            .child(tinted_icon(IconName::Close, 14.0, to_hsla(ui.muted)))
            .into_any_element()
    }

    fn render_embedded(self, cx: &mut App) -> AnyElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let close = self.close_control(cx);
        let body = DialogScroll::new((self.id.clone(), "body")).children(self.body);
        let mut card = div()
            .w(px(self.width_px.unwrap_or(480.0)))
            .max_w_full()
            .bg(to_hsla(ui.menu_bg))
            .border_1()
            .border_color(to_hsla(ui.window_border))
            .shadow(crate::menus::floating_menu_shadows(cx))
            .column_stack()
            .child(dialog_embedded_titlebar(
                cx,
                self.category.clone(),
                self.title.clone(),
                close,
            ))
            .child(body);
        if !self.actions.is_empty() {
            card = card.child(dialog_footer(cx).children(self.actions));
        }
        if !self.backdrop {
            return card.into_any_element();
        }
        let on_close = self.on_close.clone();
        let scrim_closes = self.scrim_closes;
        // Ely-style layering (`ely_core::primitives::Backdrop`): the scrim
        // and the card are siblings, not parent and child, and both
        // occlude. The scrim blocks everything painted before it, and the
        // card wrapper blocks the scrim beneath the card — GPUI mouse
        // dispatch follows paint order, so a press on the card is occluded
        // from the scrim while a press outside it reaches only the scrim.
        // No stop_propagation anywhere: when the card was a child of the
        // backdrop, its presses bubbled into the backdrop handler, and
        // capture-phase listeners painted below (e.g. a terminal grid)
        // could stop the press before card buttons armed their clicks.
        let scrim = div()
            .id((self.id.clone(), "scrim"))
            .occlude()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(gpui::black().opacity(0.45))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if scrim_closes {
                    if let Some(handler) = &on_close {
                        handler(window, cx);
                    }
                }
            });
        let mut layer = h_stack()
            .id(self.id.clone())
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .justify_center()
            .child(scrim)
            .child(
                div()
                    .id((self.id.clone(), "card"))
                    .relative()
                    .occlude()
                    .child(card),
            );
        if self.escape_closes {
            if let Some(handler) = self.on_close.clone() {
                layer = layer.on_key_down(move |ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" {
                        handler(window, cx);
                        cx.stop_propagation();
                    }
                });
            }
        }
        layer.into_any_element()
    }

    fn render_window(self, cx: &mut App) -> AnyElement {
        let ui = crate::theme::Theme::get(cx).ui;
        let mut root = dialog_surface(div().id(self.id.clone()), cx);
        if let Some(context) = self.key_context {
            root = root.key_context(context);
        }
        if let Some(focus) = &self.focus {
            root = root.track_focus(focus);
        }
        if self.escape_closes {
            if let Some(handler) = self.on_close.clone() {
                root = root.on_key_down(move |ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" {
                        handler(window, cx);
                        cx.stop_propagation();
                    }
                });
            }
        }
        let close = self.close_control(cx);
        let body = DialogScroll::new((self.id.clone(), "body"))
            .fill(true)
            .children(self.body);
        root = if self.custom_chrome {
            root.child(dialog_titlebar(
                cx,
                to_hsla(ui.ink),
                self.category.clone(),
                self.title.clone(),
                close,
            ))
            .child(body)
        } else {
            root.child(dialog_embedded_titlebar(
                cx,
                self.category.clone(),
                self.title.clone(),
                close,
            ))
            .child(body)
        };
        if !self.actions.is_empty() {
            root = root.child(dialog_footer(cx).children(self.actions));
        }
        if self.custom_chrome {
            root = root.child(dialog_border(cx));
        }
        root.into_any_element()
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.body.extend(elements);
    }
}

impl RenderOnce for Dialog {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        match self.kind {
            DialogKind::Embedded => self.render_embedded(cx),
            DialogKind::Window => self.render_window(cx),
        }
    }
}

/// Inert shield layered over a suspended dialog window: swallows pointer
/// and scroll input, reporting scroll activity so the host can raise the
/// top-most dialog.
pub fn dialog_shield(on_activate: impl Fn(&mut Window, &mut App) + 'static) -> gpui::Stateful<gpui::Div> {
    div()
        .id("suspended-dialog-shield")
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .on_scroll(move |_, window, cx| {
            on_activate(window, cx);
            cx.stop_propagation();
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
}
