use std::rc::Rc;

use gpui::{
    App, Context, DispatchPhase, Entity, EventEmitter, IntoElement, MouseButton, MouseMoveEvent,
    MouseUpEvent, Render, Styled, Window, canvas, px,
};
use term_ui::shell::{DragTarget, HorizontalSplitter, VerticalSplitter};

use super::workspace::PaneZone;

/// Identifies the resize operation owned by one drag handle. Edge and internal
/// split handles have distinct variants even when they resize the same zone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragHandleKind {
    LeftEdge,
    Left,
    LeftSplit,
    RightEdge,
    Right,
    RightSplit,
    FooterEdge,
    Footer,
    FooterSplit,
}

impl DragHandleKind {
    pub fn zone(self) -> PaneZone {
        match self {
            Self::LeftEdge | Self::Left | Self::LeftSplit => PaneZone::Left,
            Self::RightEdge | Self::Right | Self::RightSplit => PaneZone::Right,
            Self::FooterEdge | Self::Footer | Self::FooterSplit => PaneZone::Footer,
        }
    }

    pub fn is_split(self) -> bool {
        matches!(self, Self::LeftSplit | Self::RightSplit | Self::FooterSplit)
    }

    fn is_vertical(self) -> bool {
        matches!(
            self,
            Self::LeftEdge
                | Self::Left
                | Self::RightEdge
                | Self::Right
                | Self::FooterSplit
        )
    }

    fn target(self) -> DragTarget {
        match self {
            Self::LeftEdge | Self::Left => DragTarget::LeftWidth,
            Self::LeftSplit => DragTarget::LeftSplitHeight,
            Self::RightEdge | Self::Right => DragTarget::RightWidth,
            Self::RightSplit => DragTarget::RightSplitHeight,
            Self::FooterEdge | Self::Footer => DragTarget::FooterHeight,
            Self::FooterSplit => DragTarget::FooterSplitWidth,
        }
    }
}

/// A pointer update emitted by one independent drag handle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HandleResize {
    pub kind: DragHandleKind,
    pub position_x: f32,
    pub position_y: f32,
}

/// Events emitted by an independent drag handle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum HandleEvent {
    Resize(HandleResize),
    DragEnded(DragHandleKind),
}

/// A drag handle with UI and drag state owned by this entity, not by a panel.
pub struct DragHandleView {
    id: &'static str,
    kind: DragHandleKind,
    dragging: bool,
}

impl EventEmitter<HandleEvent> for DragHandleView {}

impl DragHandleView {
    pub fn new(id: &'static str, kind: DragHandleKind) -> Self {
        Self {
            id,
            kind,
            dragging: false,
        }
    }

    fn start_drag(&mut self, cx: &mut Context<Self>) {
        self.dragging = true;
        cx.notify();
    }

    fn handle_mouse_move(entity: &Entity<Self>, event: &MouseMoveEvent, cx: &mut App) {
        if !entity.read(cx).dragging {
            return;
        }
        if !event.dragging() {
            entity.update(cx, |this, cx| {
                if this.dragging {
                    this.dragging = false;
                    cx.emit(HandleEvent::DragEnded(this.kind));
                    cx.notify();
                }
            });
            return;
        }

        let (kind, position_x, position_y) = {
            let this = entity.read(cx);
            (
                this.kind,
                event.position.x / px(1.0),
                event.position.y / px(1.0),
            )
        };
        entity.update(cx, |this, cx| {
            if this.dragging {
                cx.emit(HandleEvent::Resize(HandleResize {
                    kind,
                    position_x,
                    position_y,
                }));
            }
        });
    }

    fn handle_mouse_up(entity: &Entity<Self>, event: &MouseUpEvent, cx: &mut App) {
        if event.button != MouseButton::Left {
            return;
        }
        entity.update(cx, |this, cx| {
            if this.dragging {
                this.dragging = false;
                cx.emit(HandleEvent::DragEnded(this.kind));
                cx.notify();
            }
        });
    }

    /// Mount capture-phase listeners for this handle. Every handle gets its own
    /// listener and state, so starting one drag cannot activate another handle.
    pub fn drag_listener(entity: Entity<Self>) -> impl IntoElement {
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

impl Render for DragHandleView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mode = term_ui::theme::Theme::get(cx).mode;
        let thickness = term_theme::Theme::for_mode(mode).metrics.splitter_hairline;
        let host = cx.weak_entity();
        let on_start: Rc<dyn Fn(&mut Window, &mut App)> = Rc::new(move |_window, cx| {
            let _ = host.update(cx, |this, cx| this.start_drag(cx));
        });

        if self.kind.is_vertical() {
            VerticalSplitter {
                id: self.id,
                target: self.kind.target(),
                active: self.dragging,
                thickness,
                on_start,
            }
            .into_any_element()
        } else {
            HorizontalSplitter {
                id: self.id,
                target: self.kind.target(),
                active: self.dragging,
                thickness,
                on_start,
            }
            .into_any_element()
        }
    }
}
