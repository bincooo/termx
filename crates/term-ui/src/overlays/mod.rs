//! Reusable, empty dialog layout primitives. Callers own content and actions.
use crate::layout::{h_stack, v_stack};
use crate::layout::LayoutExt as _;
use crate::primitives::{IconName, tinted_icon};
use crate::theme::to_hsla;
use gpui::{
    AnyElement, App, Bounds, ElementId, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Pixels, RenderOnce, SharedString,
    StatefulInteractiveElement, Styled, Window, WindowControlArea, div, point, px, size,
};
use std::rc::Rc;

/// Bordered session summary row: icon + name on the left, detail on the right.
pub fn info_row(cx: &gpui::App, icon: IconName, name: &str, detail: &str) -> gpui::Div {
        let ui = crate::theme::Theme::get(cx).ui;
    h_stack()
        .w_full()
        .h(px(28.0))
        .px(px(10.0))
        .border_1()
        .border_color(to_hsla(ui.control_line))
        .gap(px(8.0))
        .child(tinted_icon(icon, 14.0, to_hsla(ui.muted)))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .ui_text(12.0, ui.ink)
                .child(name.to_owned()),
        )
        .child(div().flex_1())
        .child(
            div()
                .flex_shrink_0()
                .ui_text(11.0, ui.muted)
                .child(detail.to_owned()),
        )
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
        .child(category.into().to_uppercase())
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
                        .child(title.into().to_uppercase()),
                ),
        )
        .child(close)
}

/// An empty flexible body that can contain a scrolling region and a footer.
pub fn dialog_body() -> gpui::Div {
    div().flex_1().min_h_0().column_stack()
}
/// Empty content viewport; add scrolling content and, optionally, a scrollbar overlay.
pub fn dialog_content() -> gpui::Div {
    div().relative().flex_1().min_h_0()
}
/// Empty scrollable form area. The caller attaches scroll state and form elements.
pub fn dialog_scroll_content(id: impl Into<ElementId>) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .size_full()
        .overflow_y_scroll()
        .restrict_scroll_to_axis()
        .px(px(crate::theme::DIALOG_HORIZONTAL_INSET))
        .pt(px(16.0))
        .pb(px(16.0))
        .column_stack()
        .gap(px(crate::theme::SPACE_GROUP))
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
                        .child(title.into().to_uppercase()),
                ),
        )
        .child(close)
}
/// Insets used by non-scrolling dialog bodies.
pub fn dialog_padded_content() -> gpui::Div {
    v_stack()
        .w_full()
        .px(px(crate::theme::DIALOG_HORIZONTAL_INSET))
        .py(px(16.0))
        .gap(px(crate::theme::SPACE_GROUP))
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
                self.close_control(cx),
            ))
            .children(self.body);
        if !self.actions.is_empty() {
            card = card.child(dialog_footer(cx).children(self.actions));
        }
        if !self.backdrop {
            return card.into_any_element();
        }
        let on_close = self.on_close.clone();
        let scrim_closes = self.scrim_closes;
        let mut backdrop = h_stack()
            .id(self.id)
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .bg(gpui::black().opacity(0.45))
            .justify_center()
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if scrim_closes {
                    if let Some(handler) = &on_close {
                        handler(window, cx);
                    }
                }
                cx.stop_propagation();
            })
            .child(card);
        if self.escape_closes {
            if let Some(handler) = self.on_close.clone() {
                backdrop = backdrop.on_key_down(move |ev: &KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" {
                        handler(window, cx);
                        cx.stop_propagation();
                    }
                });
            }
        }
        backdrop.into_any_element()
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
        root = if self.custom_chrome {
            root.child(dialog_titlebar(
                cx,
                to_hsla(ui.ink),
                self.category.clone(),
                self.title.clone(),
                close,
            ))
            .children(self.body)
        } else {
            root.child(dialog_embedded_titlebar(
                cx,
                self.category.clone(),
                self.title.clone(),
                close,
            ))
            .children(self.body)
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

/// Centered bounds for a dialog window of `dialog_w × dialog_h` (already
/// including any shadow inset), centered on `parent_bounds` when available.
pub fn resolve_dialog_window_bounds(
    parent_bounds: Option<Bounds<Pixels>>,
    dialog_w: f32,
    dialog_h: f32,
    cx: &App,
) -> Bounds<Pixels> {
    let dialog_size = size(px(dialog_w), px(dialog_h));
    if let Some(pb) = parent_bounds
        && pb.size.width > px(0.0)
        && pb.size.height > px(0.0)
    {
        let cx_pt = pb.center();
        let ox = (cx_pt.x - dialog_size.width * 0.5).max(px(0.0));
        let oy = (cx_pt.y - dialog_size.height * 0.5).max(px(0.0));
        Bounds::new(point(ox, oy), dialog_size)
    } else {
        Bounds::centered(None, dialog_size, cx)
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
