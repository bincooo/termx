use gpui::{
    App, Context, DispatchPhase, Entity, EventEmitter, InteractiveElement, IntoElement,
    MouseButton, MouseMoveEvent, MouseUpEvent, ParentElement, Render, Styled, Window, canvas,
    div, prelude::FluentBuilder, px,
};
use term_theme::ThemeMode;
use term_ui::primitives::{IconName, tinted_icon};
use term_ui::theme::to_hsla;

use super::workspace::PaneZone;

/// The pointer position and proposed size for a panel resize.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PanelResize {
    pub zone: PaneZone,
    pub size: f32,
    pub position_x: f32,
    pub position_y: f32,
}

/// Events emitted by a panel to its parent.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PanelEvent {
    Close(PaneZone),
    Resize(PanelResize),
    DragStarted(PaneZone),
    DragEnded(PaneZone),
}

impl EventEmitter<PanelEvent> for PanelView {}

/// A left, right, or footer panel frame and its header.
pub struct PanelView {
    zone: PaneZone,
    size: f32,
    drag: Option<DragState>,
}

#[derive(Clone, Copy, Debug)]
struct DragState {
    start_x: f32,
    start_y: f32,
    start_size: f32,
}

impl PanelView {
    pub fn new(zone: PaneZone, size: f32) -> Self {
        Self {
            zone,
            size,
            drag: None,
        }
    }

    pub(super) fn set_size(&mut self, size: f32, cx: &mut Context<Self>) {
        if self.size != size {
            self.size = size;
            cx.notify();
        }
    }

    pub(super) fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Start a drag session using the panel's current size as the origin.
    pub(super) fn start_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let position = window.mouse_position();
        self.drag = Some(DragState {
            start_x: position.x / px(1.0),
            start_y: position.y / px(1.0),
            start_size: self.size,
        });
        cx.emit(PanelEvent::DragStarted(self.zone));
        cx.notify();
    }

    /// Handle a window mouse move for this panel. Only the panel with an active
    /// drag session responds; the parent receives the resulting typed event.
    pub(super) fn handle_mouse_move(
        entity: &Entity<Self>,
        event: &MouseMoveEvent,
        cx: &mut App,
    ) {
        if !event.dragging() {
            entity.update(cx, |this, cx| {
                if this.drag.take().is_some() {
                    cx.emit(PanelEvent::DragEnded(this.zone));
                    cx.notify();
                }
            });
            return;
        }

        let (zone, size, position_x, position_y) = {
            let this = entity.read(cx);
            let Some(drag) = this.drag else {
                return;
            };
            let position_x = event.position.x / px(1.0);
            let position_y = event.position.y / px(1.0);
            let size = match this.zone {
                PaneZone::Left => drag.start_size + position_x - drag.start_x,
                PaneZone::Right => drag.start_size + drag.start_x - position_x,
                PaneZone::Footer => drag.start_size + drag.start_y - position_y,
            };
            (this.zone, size, position_x, position_y)
        };

        entity.update(cx, |this, cx| {
            // Keep the frame responsive while the parent applies the layout
            // constraints and persists the resulting size.
            this.size = size.max(0.0);
            cx.emit(PanelEvent::Resize(PanelResize {
                zone,
                size,
                position_x,
                position_y,
            }));
            cx.notify();
        });
    }

    /// End this panel's drag session. Repeated up/out events are harmless.
    pub(super) fn handle_mouse_up(entity: &Entity<Self>, event: &MouseUpEvent, cx: &mut App) {
        if event.button != MouseButton::Left {
            return;
        }
        entity.update(cx, |this, cx| {
            if this.drag.take().is_some() {
                cx.emit(PanelEvent::DragEnded(this.zone));
                cx.notify();
            }
        });
    }

    /// Register this panel's window-level drag listeners during GPUI's paint
    /// phase. Keep this element mounted even when the panel frame is collapsed,
    /// so an edge splitter can still start and finish a drag.
    pub(super) fn drag_listener(entity: Entity<Self>) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |_, _, window, _| {
                window.on_mouse_event({
                    let entity = entity.clone();
                    move |event: &MouseMoveEvent, phase, _window, cx| {
                        if phase == DispatchPhase::Capture {
                            Self::handle_mouse_move(&entity, event, cx);
                        }
                    }
                });
                window.on_mouse_event({
                    let entity = entity.clone();
                    move |event: &MouseUpEvent, phase, _window, cx| {
                        if phase == DispatchPhase::Capture {
                            Self::handle_mouse_up(&entity, event, cx);
                        }
                    }
                });
            },
        )
        .absolute()
        .inset_0()
    }
}

impl Render for PanelView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (theme_mode, ui) = {
            let theme = term_ui::theme::Theme::get(cx);
            (theme.mode, theme.ui)
        };
        let header_height = term_theme::Theme::for_mode(theme_mode).metrics.pane_title_height;
        let zone = self.zone;
        let size = self.size;
        let host = cx.weak_entity();
        let (panel_id, header_id, settings_id, close_id) = match zone {
            PaneZone::Left => (
                "left-panel",
                "left-panel-header",
                "left-pane-settings",
                "left-pane-close",
            ),
            PaneZone::Right => (
                "right-panel",
                "right-panel-header",
                "right-pane-settings",
                "right-pane-close",
            ),
            PaneZone::Footer => (
                "footer-panel",
                "footer-panel-header",
                "footer-pane-settings",
                "footer-pane-close",
            ),
        };
        let header_bg = if theme_mode == ThemeMode::Light {
            ui.panel_2
        } else {
            ui.panel
        };
        let header = div()
            .id(header_id)
            .h(px(header_height))
            .w_full()
            .flex_shrink_0()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(4.0))
            .pr(px(4.0))
            .bg(to_hsla(header_bg))
            .border_b_1()
            .border_color(to_hsla(ui.line))
            // Left side intentionally empty: reserved for future tab expansion.
            .child(div().flex_1())
            .child(
                div()
                    .id(settings_id)
                    .w(px(24.0))
                    .h(px(24.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(to_hsla(ui.hover)))
                    .child(tinted_icon(IconName::Settings, 14.0, to_hsla(ui.muted))),
            )
            .child(
                div()
                    .id(close_id)
                    .w(px(24.0))
                    .h(px(24.0))
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|s| s.bg(to_hsla(ui.hover)))
                    .on_mouse_down(
                        MouseButton::Left,
                        move |_event, _window, app| {
                            let _ = host.update(app, |_, cx| {
                                cx.emit(PanelEvent::Close(zone));
                            });
                        },
                    )
                    .child(tinted_icon(IconName::Close, 14.0, to_hsla(ui.muted))),
            );

        div()
            .id(panel_id)
            .flex_shrink_0()
            .overflow_hidden()
            .flex()
            .flex_col()
            .relative()
            .bg(to_hsla(ui.panel))
            .child(header)
            .child(div().flex_1().w_full().overflow_hidden())
            .when(zone == PaneZone::Footer, |el| {
                el.w_full().h(px(size))
            })
            .when(zone != PaneZone::Footer, |el| {
                el.w(px(size)).h_full()
            })
    }
}
