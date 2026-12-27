//! Reusable dialog layout components. Callers own content and actions; the
//! components own chrome (titlebar, body/content viewports, footer, border).
//! [`Dialog`] is the preferred assembly point: it composes the parts below
//! (titlebar + body modes + footer + optional border) behind one builder, so
//! callers stop hand-nesting `DialogBody`/`DialogContent`/`DialogPaddedContent`/
//! `DialogScrollContent`/`DialogFooter`. The individual parts remain public
//! for hosts that build their own root element, and `dialog_surface` remains
//! an element-styling helper for those hosts.
use crate::{IconName, create_icon, to_hsla, ui_text_size};
use gpui::{
    AnyElement, App, ElementId, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, ScrollEvent,
    ScrollHandle, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Window, div,
    prelude::Refineable, px,
};
use std::rc::Rc;
use term_theme::UiTokens;

/// Dialog header: category badge + bold title on the left, caller-supplied
/// trailing control (usually none, the window owns closing) on the right.
/// The native variant carries the OS-window drag region; the embedded
/// variant is for in-window dialogs that must not drag the host window.
#[derive(gpui::IntoElement)]
pub struct DialogTitlebar {
    ui: UiTokens,
    category: SharedString,
    title: SharedString,
    close: Option<AnyElement>,
    embedded: bool,
}

impl DialogTitlebar {
    // Shared styling only: embedded and native headers retain different hit
    // targets, so the drag-region wiring stays in `render`, not here.
    fn titlebar_style<E: Styled>(el: E, ui: &UiTokens) -> E {
        el.h(px(crate::METRO_DIALOG_TITLE_HEIGHT))
            .w_full()
            .flex_shrink_0()
            // Keep the category/title close to the left edge; only a small inset.
            .pl(px(8.0))
            .bg(to_hsla(ui.dialog_title_bg))
            .border_b_1()
            .border_color(to_hsla(ui.line))
            .flex()
            .items_center()
            .justify_between()
    }

    /// Category badge shown at the left of the title.
    fn category_badge(ui: &UiTokens, category: impl Into<SharedString>) -> gpui::Div {
        div()
            .px(px(4.0))
            .py(px(2.0))
            .bg(to_hsla(ui.dialog_category_bg))
            .text_size(crate::ui_text_size(11.0))
            .text_color(to_hsla(ui.dialog_category_ink))
            .child(category.into().to_uppercase())
    }

    /// Native-chrome header with window-drag region.
    pub fn new(
        ui: &UiTokens,
        category: impl Into<SharedString>,
        title: impl Into<SharedString>,
        close: impl IntoElement,
    ) -> Self {
        Self {
            ui: *ui,
            category: category.into(),
            title: title.into(),
            close: Some(close.into_any_element()),
            embedded: false,
        }
    }

    /// In-window header; deliberately does not drag the OS window.
    pub fn embedded(
        ui: &UiTokens,
        category: impl Into<SharedString>,
        title: impl Into<SharedString>,
        close: impl IntoElement,
    ) -> Self {
        let mut bar = Self::new(ui, category, title, close);
        bar.embedded = true;
        bar
    }
}

impl gpui::RenderOnce for DialogTitlebar {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let ui = &self.ui;
        // `AnyElement` does not implement `ParentElement`, so the trailing
        // close control is attached to each concrete root element before the
        // branches erase their (different) root types into `AnyElement`.
        if self.embedded {
            let mut root = Self::titlebar_style(div(), ui).child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(crate::METRO_SPACE_RELATED))
                    .text_size(crate::ui_text_size(12.0))
                    .text_color(to_hsla(ui.dialog_title_ink))
                    .child(Self::category_badge(ui, self.category.clone()))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(self.title.clone().to_uppercase()),
                    ),
            );
            if let Some(close) = self.close {
                root = root.child(close);
            }
            root.into_any_element()
        } else {
            let mut root = Self::titlebar_style(div().id("dialog-window-titlebar"), ui).child(
                div()
                    .id("dialog-window-drag-region")
                    .window_control_area(gpui::WindowControlArea::Drag)
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .text_size(crate::ui_text_size(12.0))
                    .text_color(to_hsla(ui.dialog_title_ink))
                    .on_mouse_down(
                        MouseButton::Left,
                        crate::event::mouse::start_window_move,
                    )
                    .gap(px(crate::METRO_SPACE_RELATED))
                    .child(Self::category_badge(ui, self.category.clone()))
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::BOLD)
                            .child(self.title.clone().to_uppercase()),
                    ),
            );
            if let Some(close) = self.close {
                root = root.child(close);
            }
            root.into_any_element()
        }
    }
}

/// Flexible dialog body column: scrolling content plus a fixed footer.
#[derive(gpui::IntoElement)]
pub struct DialogBody {
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl DialogBody {
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Default for DialogBody {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for DialogBody {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for DialogBody {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for DialogBody {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div();
        *el.style() = self.style;
        el = el.flex_1().min_h_0().flex().flex_col();
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

/// Content viewport inside a dialog body; host a [`DialogScrollContent`] (or
/// padded content) plus an optional scrollbar overlay.
#[derive(gpui::IntoElement)]
pub struct DialogContent {
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl DialogContent {
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Default for DialogContent {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for DialogContent {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for DialogContent {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for DialogContent {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div();
        *el.style() = self.style;
        el = el.relative().flex_1().min_h_0();
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

/// Scrollable dialog form area. Attach scroll state with `.track_scroll`
/// and dismissal/notify handlers with `.on_scroll`; form elements are
/// children.
#[derive(gpui::IntoElement)]
pub struct DialogScrollContent {
    id: ElementId,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    scroll_handle: Option<ScrollHandle>,
    on_scroll: Option<Rc<dyn Fn(&ScrollEvent, &mut Window, &mut App)>>,
}

impl DialogScrollContent {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            style: StyleRefinement::default(),
            children: Vec::new(),
            scroll_handle: None,
            on_scroll: None,
        }
    }

    /// Track an external scroll handle so the host scrollbar / dismiss
    /// wiring keeps working across frames.
    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        self.scroll_handle = Some(handle.clone());
        self
    }

    /// Scroll-event handler (e.g. dismiss dialog select popups on scroll).
    pub fn on_scroll(
        mut self,
        handler: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_scroll = Some(Rc::new(handler));
        self
    }
}

impl Styled for DialogScrollContent {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for DialogScrollContent {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for DialogScrollContent {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div().id(self.id);
        *el.style() = self.style;
        el = el
            .size_full()
            .overflow_y_scroll()
            .restrict_scroll_to_axis()
            .px(px(crate::METRO_DIALOG_HORIZONTAL_INSET))
            .pt(px(16.0))
            .pb(px(16.0))
            .flex()
            .flex_col()
            .gap(px(crate::METRO_SPACE_GROUP));
        if let Some(handle) = &self.scroll_handle {
            el = el.track_scroll(handle);
        }
        if let Some(handler) = &self.on_scroll {
            let handler = Rc::clone(handler);
            el = el.on_scroll(move |ev, window, cx| handler(ev, window, cx));
        }
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

/// Fixed dialog footer; callers supply their own buttons and handlers.
#[derive(gpui::IntoElement)]
pub struct DialogFooter {
    ui: UiTokens,
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl DialogFooter {
    pub fn new(ui: &UiTokens) -> Self {
        Self {
            ui: *ui,
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Styled for DialogFooter {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for DialogFooter {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for DialogFooter {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let ui = &self.ui;
        let mut el = div();
        *el.style() = self.style;
        el = el
            .h(px(crate::METRO_DIALOG_FOOTER_HEIGHT))
            .flex_shrink_0()
            .px(px(crate::METRO_DIALOG_HORIZONTAL_INSET))
            .border_t_1()
            .border_color(to_hsla(ui.line))
            .bg(to_hsla(ui.pane_title_bg))
            .flex()
            .items_center()
            .justify_end()
            .gap(px(crate::METRO_SPACE_RELATED));
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

/// Insets used by non-scrolling dialog bodies.
#[derive(gpui::IntoElement)]
pub struct DialogPaddedContent {
    style: StyleRefinement,
    children: Vec<AnyElement>,
}

impl DialogPaddedContent {
    pub fn new() -> Self {
        Self {
            style: StyleRefinement::default(),
            children: Vec::new(),
        }
    }
}

impl Default for DialogPaddedContent {
    fn default() -> Self {
        Self::new()
    }
}

impl Styled for DialogPaddedContent {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for DialogPaddedContent {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

impl gpui::RenderOnce for DialogPaddedContent {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let mut el = div();
        *el.style() = self.style;
        el = el
            .w_full()
            .px(px(crate::METRO_DIALOG_HORIZONTAL_INSET))
            .py(px(16.0))
            .flex()
            .flex_col()
            .gap(px(crate::METRO_SPACE_GROUP));
        for child in self.children {
            el = el.child(child);
        }
        el
    }
}

/// Border overlay used by desktop dialog windows.
#[derive(gpui::IntoElement)]
pub struct DialogBorder {
    ui: UiTokens,
}

impl DialogBorder {
    pub fn new(ui: &UiTokens) -> Self {
        Self { ui: *ui }
    }
}

impl gpui::RenderOnce for DialogBorder {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let colors = crate::MetroDesignColors::from_ui(&self.ui);
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .border_1()
            .border_color(to_hsla(colors.border_window))
    }
}

/// Bordered session summary row: icon + name on the left, detail on the right.
#[derive(gpui::IntoElement)]
pub struct InfoRow {
    ui: UiTokens,
    icon: IconName,
    name: SharedString,
    detail: SharedString,
}

impl InfoRow {
    pub fn new(ui: &UiTokens, icon: IconName, name: &str, detail: &str) -> Self {
        Self {
            ui: *ui,
            icon,
            name: name.to_owned().into(),
            detail: detail.to_owned().into(),
        }
    }
}

impl gpui::RenderOnce for InfoRow {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let ui = &self.ui;
        div()
            .w_full()
            .h(px(28.0))
            .px(px(10.0))
            .border_1()
            .border_color(to_hsla(ui.control_line))
            .flex()
            .items_center()
            .gap(px(8.0))
            .child(create_icon(self.icon, 14.0, to_hsla(ui.muted)))
            .child(
                div()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_size(ui_text_size(12.0))
                    .text_color(to_hsla(ui.ink))
                    .child(self.name),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(ui_text_size(11.0))
                    .text_color(to_hsla(ui.muted))
                    .child(self.detail),
            )
    }
}

/// Titlebar variant rendered by a [`Dialog`].
#[derive(Clone)]
enum DialogTitleKind {
    Bare,
    Embedded {
        category: SharedString,
        title: SharedString,
    },
    Native {
        category: SharedString,
        title: SharedString,
    },
}

/// Body layout mode of a [`Dialog`]: raw children, padded content, or a
/// scrolling viewport (see [`Dialog::padded`] / [`Dialog::scroll`]).
enum DialogBodyMode {
    Bare,
    Padded,
    Scroll {
        id: ElementId,
        handle: Option<ScrollHandle>,
        on_scroll: Option<Rc<dyn Fn(&ScrollEvent, &mut Window, &mut App)>>,
    },
}

/// Root interaction handlers stored by the `Dialog` builder methods and
/// attached to the root element at render time.
#[derive(Default)]
struct DialogHandlers {
    on_mouse_down: Vec<(MouseButton, Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>)>,
    on_mouse_move: Option<Rc<dyn Fn(&MouseMoveEvent, &mut Window, &mut App)>>,
    on_mouse_up: Vec<(MouseButton, Rc<dyn Fn(&MouseUpEvent, &mut Window, &mut App)>)>,
    on_mouse_up_out: Vec<(MouseButton, Rc<dyn Fn(&MouseUpEvent, &mut Window, &mut App)>)>,
    on_key_down: Option<Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>>,
    capture_any_mouse_down: Option<Rc<dyn Fn(&MouseDownEvent, &mut Window, &mut App)>>,
    capture_key_down: Option<Rc<dyn Fn(&KeyDownEvent, &mut Window, &mut App)>>,
}

/// Complete dialog assembly in one builder: themed surface root, optional
/// titlebar, one of the body modes, optional footer, and an optional border
/// overlay. Children added through `ParentElement` become the body content
/// (inside the padded/scroll viewport when those modes are selected).
///
/// ```text
/// Dialog::embedded(&ui, "Settings", "Preferences")
///     .scroll("settings-scroll")
///     .track_scroll(&scroll_handle)
///     .on_scroll(|ev, window, cx| { /* dismiss popups */ })
///     .scrollbar(scrollbar_element)
///     .child(/* form rows */)
///     .footer(DialogFooter::new(&ui).child(/* buttons */))
/// ```
///
/// Bare dialogs (`Dialog::new`) are for window bodies hosted by a caller-owned
/// root; `padded` mirrors the former `DialogBody > DialogContent >
/// DialogPaddedContent` nesting and `scroll` mirrors
/// `DialogBody > DialogContent > DialogScrollContent` plus its scrollbar
/// sibling. Root wiring (id, focus tracking, key context, mouse/key handlers)
/// is available through the matching builders; the caller's `Styled` style is
/// refined over the shared dialog surface so fonts and borders can be set
/// directly on the `Dialog`.
#[derive(gpui::IntoElement)]
pub struct Dialog {
    ui: UiTokens,
    style: StyleRefinement,
    title: DialogTitleKind,
    close: Option<AnyElement>,
    body: DialogBodyMode,
    scrollbar: Option<AnyElement>,
    footer: Option<AnyElement>,
    bordered: bool,
    id: Option<ElementId>,
    focus_handle: Option<FocusHandle>,
    key_context: Option<SharedString>,
    handlers: DialogHandlers,
    children: Vec<AnyElement>,
}

impl Dialog {
    fn blank(ui: &UiTokens, title: DialogTitleKind) -> Self {
        Self {
            ui: *ui,
            style: StyleRefinement::default(),
            title,
            close: None,
            body: DialogBodyMode::Bare,
            scrollbar: None,
            footer: None,
            bordered: false,
            id: None,
            focus_handle: None,
            key_context: None,
            handlers: DialogHandlers::default(),
            children: Vec::new(),
        }
    }

    /// Bare dialog surface with no titlebar; children form the body directly.
    pub fn new(ui: &UiTokens) -> Self {
        Self::blank(ui, DialogTitleKind::Bare)
    }

    /// In-window dialog with the embedded (non-dragging) titlebar.
    pub fn embedded(
        ui: &UiTokens,
        category: impl Into<SharedString>,
        title: impl Into<SharedString>,
    ) -> Self {
        Self::blank(
            ui,
            DialogTitleKind::Embedded {
                category: category.into(),
                title: title.into(),
            },
        )
    }

    /// Desktop dialog with the native window-drag titlebar.
    pub fn native(
        ui: &UiTokens,
        category: impl Into<SharedString>,
        title: impl Into<SharedString>,
    ) -> Self {
        Self::blank(
            ui,
            DialogTitleKind::Native {
                category: category.into(),
                title: title.into(),
            },
        )
    }

    /// Titlebar variant chosen at runtime (e.g. custom vs server decorations
    /// in desktop dialog windows): native chrome when `native_chrome` is set.
    pub fn titled(
        ui: &UiTokens,
        category: impl Into<SharedString>,
        title: impl Into<SharedString>,
        native_chrome: bool,
    ) -> Self {
        if native_chrome {
            Self::native(ui, category, title)
        } else {
            Self::embedded(ui, category, title)
        }
    }

    /// Trailing titlebar control (usually the host window owns closing and
    /// passes nothing; defaults to an empty slot).
    pub fn close(mut self, close: impl IntoElement) -> Self {
        self.close = Some(close.into_any_element());
        self
    }

    /// Render children inside padded, non-scrolling content.
    pub fn padded(mut self) -> Self {
        self.body = DialogBodyMode::Padded;
        self
    }

    /// Render children inside a scrolling viewport with the given element id.
    /// Combine with [`Self::track_scroll`], [`Self::on_scroll`] and
    /// [`Self::scrollbar`] as needed.
    pub fn scroll(mut self, id: impl Into<ElementId>) -> Self {
        self.body = DialogBodyMode::Scroll {
            id: id.into(),
            handle: None,
            on_scroll: None,
        };
        self
    }

    /// Track an external scroll handle in scroll mode.
    pub fn track_scroll(mut self, handle: &ScrollHandle) -> Self {
        if let DialogBodyMode::Scroll { handle: slot, .. } = &mut self.body {
            *slot = Some(handle.clone());
        }
        self
    }

    /// Scroll-event handler for the scroll viewport (scroll mode only).
    pub fn on_scroll(
        mut self,
        handler: impl Fn(&ScrollEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        if let DialogBodyMode::Scroll { on_scroll: slot, .. } = &mut self.body {
            *slot = Some(Rc::new(handler));
        }
        self
    }

    /// Scrollbar overlay rendered beside the scroll viewport (scroll mode only).
    pub fn scrollbar(mut self, scrollbar: impl IntoElement) -> Self {
        self.scrollbar = Some(scrollbar.into_any_element());
        self
    }

    /// Footer element rendered below the body (usually a [`DialogFooter`]
    /// with the dialog's buttons).
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    /// Draw the desktop window border overlay below the footer.
    pub fn bordered(mut self, bordered: bool) -> Self {
        self.bordered = bordered;
        self
    }

    /// Root element id; makes the root stateful (focus/scroll state anchor).
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = Some(id.into());
        self
    }

    /// Track a focus handle on the root element.
    pub fn track_focus(mut self, handle: &FocusHandle) -> Self {
        self.focus_handle = Some(handle.clone());
        self
    }

    /// Key context of the root element.
    pub fn key_context(mut self, context: impl Into<SharedString>) -> Self {
        self.key_context = Some(context.into());
        self
    }

    /// Root mouse-down handler for the given button.
    pub fn on_mouse_down(
        mut self,
        button: MouseButton,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handlers.on_mouse_down.push((button, Rc::new(handler)));
        self
    }

    /// Root mouse-move handler.
    pub fn on_mouse_move(
        mut self,
        handler: impl Fn(&MouseMoveEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handlers.on_mouse_move = Some(Rc::new(handler));
        self
    }

    /// Root mouse-up handler for the given button.
    pub fn on_mouse_up(
        mut self,
        button: MouseButton,
        handler: impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handlers.on_mouse_up.push((button, Rc::new(handler)));
        self
    }

    /// Root mouse-up-outside handler for the given button.
    pub fn on_mouse_up_out(
        mut self,
        button: MouseButton,
        handler: impl Fn(&MouseUpEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handlers
            .on_mouse_up_out
            .push((button, Rc::new(handler)));
        self
    }

    /// Root key-down handler.
    pub fn on_key_down(
        mut self,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handlers.on_key_down = Some(Rc::new(handler));
        self
    }

    /// Capture-phase handler seeing every mouse-down before descendants.
    pub fn capture_any_mouse_down(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handlers.capture_any_mouse_down = Some(Rc::new(handler));
        self
    }

    /// Capture-phase handler seeing every key-down before descendants.
    pub fn capture_key_down(
        mut self,
        handler: impl Fn(&KeyDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.handlers.capture_key_down = Some(Rc::new(handler));
        self
    }
}

impl Styled for Dialog {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl ParentElement for Dialog {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}

/// Attaches the stored root handlers/focus wiring to a dialog root element.
/// Works for both plain and stateful roots through `InteractiveElement`.
fn attach_dialog_root_handlers<E: InteractiveElement>(
    mut el: E,
    focus_handle: Option<&FocusHandle>,
    key_context: Option<&SharedString>,
    handlers: &DialogHandlers,
) -> E {
    if let Some(handle) = focus_handle {
        el = el.track_focus(handle);
    }
    if let Some(context) = key_context {
        el = el.key_context(&**context);
    }
    if let Some(handler) = &handlers.capture_any_mouse_down {
        let handler = Rc::clone(handler);
        el = el.capture_any_mouse_down(move |ev, window, cx| handler(ev, window, cx));
    }
    if let Some(handler) = &handlers.capture_key_down {
        let handler = Rc::clone(handler);
        el = el.capture_key_down(move |ev, window, cx| handler(ev, window, cx));
    }
    for (button, handler) in &handlers.on_mouse_down {
        let handler = Rc::clone(handler);
        let button = *button;
        el = el.on_mouse_down(button, move |ev, window, cx| {
            handler(ev, window, cx)
        });
    }
    if let Some(handler) = &handlers.on_mouse_move {
        let handler = Rc::clone(handler);
        el = el.on_mouse_move(move |ev, window, cx| handler(ev, window, cx));
    }
    for (button, handler) in &handlers.on_mouse_up {
        let handler = Rc::clone(handler);
        let button = *button;
        el = el.on_mouse_up(button, move |ev, window, cx| handler(ev, window, cx));
    }
    for (button, handler) in &handlers.on_mouse_up_out {
        let handler = Rc::clone(handler);
        let button = *button;
        el = el.on_mouse_up_out(button, move |ev, window, cx| handler(ev, window, cx));
    }
    if let Some(handler) = &handlers.on_key_down {
        let handler = Rc::clone(handler);
        el = el.on_key_down(move |ev, window, cx| handler(ev, window, cx));
    }
    el
}

impl gpui::RenderOnce for Dialog {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl gpui::IntoElement {
        let Dialog {
            ui,
            style,
            title,
            close,
            body,
            scrollbar,
            footer,
            bordered,
            id,
            focus_handle,
            key_context,
            handlers,
            children,
        } = self;

        let mut slots: Vec<AnyElement> = Vec::new();
        match title {
            DialogTitleKind::Bare => {}
            DialogTitleKind::Embedded { category, title } => {
                slots.push(
                    DialogTitlebar::embedded(&ui, category, title, close.unwrap_or_else(|| div().into_any_element()))
                        .into_any_element(),
                );
            }
            DialogTitleKind::Native { category, title } => {
                slots.push(
                    DialogTitlebar::new(&ui, category, title, close.unwrap_or_else(|| div().into_any_element()))
                        .into_any_element(),
                );
            }
        }

        match body {
            DialogBodyMode::Bare => slots.extend(children),
            DialogBodyMode::Padded => {
                slots.push(
                    DialogContent::new()
                        .child(DialogPaddedContent::new().children(children))
                        .into_any_element(),
                );
            }
            DialogBodyMode::Scroll {
                id: scroll_id,
                handle,
                on_scroll,
            } => {
                let mut scroll = DialogScrollContent::new(scroll_id);
                if let Some(handle) = &handle {
                    scroll = scroll.track_scroll(handle);
                }
                if let Some(handler) = &on_scroll {
                    let handler = Rc::clone(handler);
                    scroll = scroll.on_scroll(move |ev, window, cx| {
                        handler(ev, window, cx)
                    });
                }
                let mut content = DialogContent::new().child(scroll.children(children));
                if let Some(scrollbar) = scrollbar {
                    content = content.child(scrollbar);
                }
                slots.push(content.into_any_element());
            }
        }

        if let Some(footer) = footer {
            slots.push(footer);
        }
        if bordered {
            slots.push(DialogBorder::new(&ui).into_any_element());
        }

        if let Some(id) = id {
            let mut el = dialog_surface(div().id(id), &ui);
            el.style().refine(&style);
            let mut el = attach_dialog_root_handlers(el, focus_handle.as_ref(), key_context.as_ref(), &handlers);
            for slot in slots {
                el = el.child(slot);
            }
            el.into_any_element()
        } else {
            let mut el = dialog_surface(div(), &ui);
            el.style().refine(&style);
            let mut el = attach_dialog_root_handlers(el, focus_handle.as_ref(), key_context.as_ref(), &handlers);
            for slot in slots {
                el = el.child(slot);
            }
            el.into_any_element()
        }
    }
}


/// Shared dialog surface; interaction and contents are supplied by the caller.
pub fn dialog_surface<E: Styled>(el: E, ui: &UiTokens) -> E {
    let colors = crate::MetroDesignColors::from_ui(ui);
    el.relative()
        .size_full()
        .bg(to_hsla(colors.surface_overlay))
        .flex()
        .flex_col()
        .overflow_hidden()
}

#[cfg(test)]
mod tests {
    use super::*;
    use term_theme::{ColorRgba, MetroTheme, MetroThemeMode};

    #[test]
    fn dialog_headers_use_reference_palette_for_all_themes() {
        let expected = [
            (
                MetroThemeMode::Light,
                0xf0f0f0,
                0x3a3a3a,
                0xffffff,
                0x1e1e1e,
            ),
            (MetroThemeMode::Dark, 0x292929, 0xd0d0d0, 0x111111, 0xdedede),
            (MetroThemeMode::Gold, 0x221f25, 0xb39557, 0x1a1516, 0xc5af7e),
        ];
        for (mode, surface, badge, badge_text, title_text) in expected {
            let ui = MetroTheme::for_mode(mode).ui;
            assert_eq!(ui.dialog_title_bg, ColorRgba::rgb(surface));
            assert_eq!(ui.dialog_category_bg, ColorRgba::rgb(badge));
            assert_eq!(ui.dialog_category_ink, ColorRgba::rgb(badge_text));
            assert_eq!(ui.dialog_title_ink, ColorRgba::rgb(title_text));
            let mut header = DialogTitlebar::titlebar_style(div(), &ui);
            assert_eq!(header.style().size.height, Some(px(30.0).into()));
            assert_eq!(
                header.style().background,
                Some(to_hsla(ui.dialog_title_bg).into())
            );
            let mut category = DialogTitlebar::category_badge(&ui, "Session");
            assert_eq!(category.style().padding.left, Some(px(4.0).into()));
            assert_eq!(category.style().padding.right, Some(px(4.0).into()));
            assert_eq!(category.style().padding.top, Some(px(2.0).into()));
            assert_eq!(category.style().padding.bottom, Some(px(2.0).into()));
            assert_eq!(
                category.style().background,
                Some(to_hsla(ui.dialog_category_bg).into())
            );
            assert_eq!(
                category.style().text.color,
                Some(to_hsla(ui.dialog_category_ink))
            );
        }
    }

    #[test]
    fn dialog_composes_title_body_and_footer_modes() {
        let ui = MetroTheme::for_mode(MetroThemeMode::Dark).ui;
        let bare = Dialog::new(&ui);
        assert!(matches!(bare.title, DialogTitleKind::Bare));
        assert!(matches!(bare.body, DialogBodyMode::Bare));
        assert!(!bare.bordered);

        let embedded = Dialog::embedded(&ui, "Settings", "Preferences")
            .padded()
            .footer(DialogFooter::new(&ui).child("OK"))
            .bordered(true);
        assert!(matches!(
            embedded.title,
            DialogTitleKind::Embedded { .. }
        ));
        assert!(matches!(embedded.body, DialogBodyMode::Padded));
        assert!(embedded.footer.is_some());
        assert!(embedded.bordered);

        let native = Dialog::native(&ui, "Window", "Close?")
            .scroll("confirm-scroll")
            .track_scroll(&ScrollHandle::new())
            .on_scroll(|_, _, _| {})
            .bordered(true);
        assert!(matches!(native.title, DialogTitleKind::Native { .. }));
        assert!(matches!(
            native.body,
            DialogBodyMode::Scroll {
                handle: Some(_),
                on_scroll: Some(_),
                ..
            }
        ));
        assert!(native.bordered);

        let runtime = Dialog::titled(&ui, "Window", "Title", true);
        assert!(matches!(runtime.title, DialogTitleKind::Native { .. }));
        let runtime = Dialog::titled(&ui, "Window", "Title", false);
        assert!(matches!(
            runtime.title,
            DialogTitleKind::Embedded { .. }
        ));
    }

    #[test]
    fn info_row_constructs() {
        let ui = term_theme::MetroTheme::for_mode(term_theme::MetroThemeMode::Dark).ui;
        let _row = InfoRow::new(&ui, IconName::Server, "Host", "user@example");
        let _bar = DialogTitlebar::new(&ui, "Session", "Title", div());
        let _embedded = DialogTitlebar::embedded(&ui, "Session", "Title", div());
    }
}
