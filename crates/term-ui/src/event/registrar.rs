//! Registration-based routing for application-defined (custom) events.
//!
//! All events — native and application-defined — are routed by
//! registration instead of direct calls between components.
//!
//! Native GPUI events (key, mouse, scroll, …) are handled entity-locally:
//! the receiving view registers a handler for
//! `(&mut V, &E, &mut Window, &mut Context<V>)` with
//! [`register_for`](EventRegistrar::register_for) and publishes through
//! [`dispatch_for`](EventRegistrar::dispatch_for), so the handler runs
//! with the entity and its GPUI context at hand. Events invented by the
//! application itself — a panel asking for a status message, a theme
//! change notice, a session lifecycle tick — are app-level: components
//! register a handler for an event type once with
//! [`register`](EventRegistrar::register), and emitters only publish the
//! event; who handles it, and in which order, is the registrar's business.
//!
//! Handlers are plain closures (or [`CustomEventHandler`] objects) keyed by
//! the event's `TypeId`. Dispatch walks the handlers registered for that
//! exact event type in registration order and stops at the first
//! [`Outcome::Handled`](super::core::Outcome). The registrar is used
//! through `&self` (interior mutability, matching GPUI's single-threaded
//! UI model) so it can live behind `&self` host adapters; handlers must
//! not re-enter `dispatch` for the same event type on the same registrar
//! while handling it.
use super::core::Outcome;
use gpui::{App, Window};
use std::any::{Any, TypeId};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

/// Opaque handle of one registration, returned by
/// [`register`](EventRegistrar::register) and accepted by
/// [`remove`](EventRegistrar::remove). Ids are unique per registrar and
/// never reused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HandlerId(u64);

type HandlerList<E> =
    Vec<(HandlerId, Box<dyn FnMut(&E, Option<&mut Window>, &mut App) -> Outcome>)>;

type TargetHandlerList<V, E> = Vec<(
    HandlerId,
    Box<dyn FnMut(&mut V, &E, &mut Window, &mut gpui::Context<V>) -> Outcome>,
)>;

/// A handler object for custom events, for components that prefer a trait
/// object over a closure. Register it with
/// [`EventRegistrar::register_handler`].
pub trait CustomEventHandler<E>: 'static {
    /// `window` is `None` when the emitter dispatched without a window
    /// (app-level notifications); return `Outcome::Ignored` if the event
    /// cannot be handled without one.
    fn handle_custom_event(
        &mut self,
        event: &E,
        window: Option<&mut Window>,
        cx: &mut App,
    ) -> Outcome;
}

/// Registry of custom-event handlers, keyed by event type.
///
/// One registrar typically serves one receiver scope (e.g. one workbench
/// window): components register their handlers for the custom event types
/// they care about, emitters dispatch instances of those types.
#[derive(Default)]
pub struct EventRegistrar {
    next_id: Cell<u64>,
    handlers: RefCell<HashMap<TypeId, Box<dyn Any>>>,
    /// Entity-local handlers, keyed by `TypeId::of::<(V, E)>()`.
    handlers_for: RefCell<HashMap<TypeId, Box<dyn Any>>>,
}

impl EventRegistrar {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers `handler` for events of type `E` and returns its id.
    /// Handlers for one type run in registration order at dispatch time.
    pub fn register<E, F>(&self, handler: F) -> HandlerId
    where
        E: 'static,
        F: FnMut(&E, Option<&mut Window>, &mut App) -> Outcome + 'static,
    {
        let id = HandlerId(self.next_id.get().wrapping_add(1));
        self.next_id.set(id.0);
        let mut handlers = self.handlers.borrow_mut();
        let entry = handlers.entry(TypeId::of::<E>()).or_insert_with(|| {
            let list: HandlerList<E> = Vec::new();
            Box::new(list) as Box<dyn Any>
        });
        if let Some(list) = entry.downcast_mut::<HandlerList<E>>() {
            list.push((id, Box::new(handler)));
        }
        id
    }

    /// Registers a [`CustomEventHandler`] object for events of type `E`.
    pub fn register_handler<E, H>(&self, mut handler: H) -> HandlerId
    where
        E: 'static,
        H: CustomEventHandler<E>,
    {
        self.register::<E, _>(move |event, window, cx| {
            handler.handle_custom_event(event, window, cx)
        })
    }

    /// Removes the registration `id` for events of type `E`; returns
    /// whether it existed.
    pub fn remove<E: 'static>(&self, id: HandlerId) -> bool {
        let type_id = TypeId::of::<E>();
        let (removed, becomes_empty) = {
            let mut handlers = self.handlers.borrow_mut();
            let Some(list) = handlers
                .get_mut(&type_id)
                .and_then(|any| any.downcast_mut::<HandlerList<E>>())
            else {
                return false;
            };
            let before = list.len();
            list.retain(|(existing, _)| *existing != id);
            (list.len() != before, list.is_empty())
        };
        if removed && becomes_empty {
            self.handlers.borrow_mut().remove(&type_id);
        }
        removed
    }

    /// Drops every registration (both app-level and entity-local). Handler
    /// ids issued so far stay unique if new handlers are registered
    /// afterwards.
    pub fn clear(&self) {
        self.handlers.borrow_mut().clear();
        self.handlers_for.borrow_mut().clear();
    }

    /// Number of handlers currently registered for events of type `E`.
    pub fn handler_count<E: 'static>(&self) -> usize {
        let handlers = self.handlers.borrow();
        handlers
            .get(&TypeId::of::<E>())
            .and_then(|any| any.downcast_ref::<HandlerList<E>>())
            .map_or(0, Vec::len)
    }

    /// Whether no handler is registered for any event type, either kind.
    pub fn is_empty(&self) -> bool {
        self.handlers.borrow().is_empty() && self.handlers_for.borrow().is_empty()
    }

    /// Publishes `event` to the handlers registered for its type, in
    /// registration order, stopping at the first `Outcome::Handled`.
    /// `window` is `None` for emitters that have no window at hand
    /// (app-level notifications dispatched with only an `App` context).
    pub fn dispatch<E: 'static>(
        &self,
        event: &E,
        mut window: Option<&mut Window>,
        cx: &mut App,
    ) -> Outcome {
        let mut handlers = self.handlers.borrow_mut();
        let Some(list) = handlers
            .get_mut(&TypeId::of::<E>())
            .and_then(|any| any.downcast_mut::<HandlerList<E>>())
        else {
            return Outcome::Ignored;
        };
        for (_, handler) in list.iter_mut() {
            if handler(event, window.as_deref_mut(), cx) == Outcome::Handled {
                return Outcome::Handled;
            }
        }
        Outcome::Ignored
    }

    /// Registers an entity-local handler for events of type `E` addressed
    /// to entities of type `V`. The handler receives the target entity, so
    /// it runs in place of a trait-impl method without any nested entity
    /// update; typically registered once by the entity itself on its own
    /// registrar.
    pub fn register_for<V, E, F>(&self, handler: F) -> HandlerId
    where
        V: 'static,
        E: 'static,
        F: FnMut(&mut V, &E, &mut Window, &mut gpui::Context<V>) -> Outcome + 'static,
    {
        let id = HandlerId(self.next_id.get().wrapping_add(1));
        self.next_id.set(id.0);
        let mut handlers = self.handlers_for.borrow_mut();
        let entry = handlers
            .entry(TypeId::of::<(V, E)>())
            .or_insert_with(|| {
                let list: TargetHandlerList<V, E> = Vec::new();
                Box::new(list) as Box<dyn Any>
            });
        if let Some(list) = entry.downcast_mut::<TargetHandlerList<V, E>>() {
            list.push((id, Box::new(handler)));
        }
        id
    }

    /// Publishes `event` to the entity-local handlers registered for
    /// `(&mut V, &E)`, in registration order, stopping at the first
    /// `Outcome::Handled`.
    ///
    /// When the registrar lives inside the target itself, borrow it out
    /// for the call (`std::mem::take`) so the registrar borrow and the
    /// `&mut V` target do not overlap; handlers must not dispatch back
    /// into the same registrar while handling.
    pub fn dispatch_for<V, E>(
        &self,
        target: &mut V,
        event: &E,
        window: &mut Window,
        cx: &mut gpui::Context<V>,
    ) -> Outcome
    where
        V: 'static,
        E: 'static,
    {
        let mut handlers = self.handlers_for.borrow_mut();
        let Some(list) = handlers
            .get_mut(&TypeId::of::<(V, E)>())
            .and_then(|any| any.downcast_mut::<TargetHandlerList<V, E>>())
        else {
            return Outcome::Ignored;
        };
        for (_, handler) in list.iter_mut() {
            if handler(target, event, window, cx) == Outcome::Handled {
                return Outcome::Handled;
            }
        }
        Outcome::Ignored
    }

    /// Removes the entity-local registration `id` for `(&mut V, &E)`.
    pub fn remove_for<V: 'static, E: 'static>(&self, id: HandlerId) -> bool {
        let type_id = TypeId::of::<(V, E)>();
        let (removed, becomes_empty) = {
            let mut handlers = self.handlers_for.borrow_mut();
            let Some(list) = handlers
                .get_mut(&type_id)
                .and_then(|any| any.downcast_mut::<TargetHandlerList<V, E>>())
            else {
                return false;
            };
            let before = list.len();
            list.retain(|(existing, _)| *existing != id);
            (list.len() != before, list.is_empty())
        };
        if removed && becomes_empty {
            self.handlers_for.borrow_mut().remove(&type_id);
        }
        removed
    }

    /// Number of entity-local handlers registered for `(&mut V, &E)`.
    pub fn handler_count_for<V: 'static, E: 'static>(&self) -> usize {
        let handlers = self.handlers_for.borrow();
        handlers
            .get(&TypeId::of::<(V, E)>())
            .and_then(|any| any.downcast_ref::<TargetHandlerList<V, E>>())
            .map_or(0, Vec::len)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn registrations_are_tracked_per_event_type() {
        let registrar = EventRegistrar::new();
        assert!(registrar.is_empty());
        let first = registrar.register::<u32, _>(|_, _, _| Outcome::Handled);
        registrar.register::<u32, _>(|_, _, _| Outcome::Ignored);
        registrar.register::<String, _>(|_, _, _| Outcome::Handled);
        assert_eq!(registrar.handler_count::<u32>(), 2);
        assert_eq!(registrar.handler_count::<String>(), 1);
        assert!(!registrar.is_empty());
        assert!(registrar.remove::<u32>(first));
        assert!(!registrar.remove::<u32>(first));
        assert_eq!(registrar.handler_count::<u32>(), 1);
        registrar.clear();
        assert!(registrar.is_empty());
        assert_eq!(registrar.handler_count::<u32>(), 0);
    }

    #[test]
    fn entity_local_registrations_are_tracked_separately() {
        let registrar = EventRegistrar::new();
        let id = registrar.register_for::<u32, String, _>(|_, _, _, _| Outcome::Handled);
        registrar.register::<String, _>(|_, _, _| Outcome::Handled);
        assert_eq!(registrar.handler_count_for::<u32, String>(), 1);
        assert_eq!(registrar.handler_count::<String>(), 1);
        assert!(registrar.remove_for::<u32, String>(id));
        assert!(!registrar.remove_for::<u32, String>(id));
        assert_eq!(registrar.handler_count_for::<u32, String>(), 0);
        assert_eq!(registrar.handler_count::<String>(), 1);
    }

    #[test]
    fn handler_ids_are_unique() {
        let registrar = EventRegistrar::new();
        let a = registrar.register::<u32, _>(|_, _, _| Outcome::Handled);
        let b = registrar.register::<u32, _>(|_, _, _| Outcome::Handled);
        assert_ne!(a, b);
        registrar.remove::<u32>(a);
        let c = registrar.register::<u32, _>(|_, _, _| Outcome::Handled);
        assert_ne!(a, c);
        assert_ne!(b, c);
    }

    #[test]
    fn removing_the_last_handler_unregisters_the_type() {
        let registrar = EventRegistrar::new();
        let id = registrar.register::<u32, _>(|_, _, _| Outcome::Handled);
        assert!(registrar.remove::<u32>(id));
        assert!(registrar.is_empty());
    }
}
