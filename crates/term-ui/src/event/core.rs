//! Control-agnostic event core: the shared vocabulary every event flow
//! uses, independent of any widget, panel or event source.
//!
//! Routing itself lives in [`registrar`](super::registrar::EventRegistrar):
//! native GPUI events are registered entity-locally
//! (`register_for`/`dispatch_for`), application-defined custom events are
//! registered app-level (`register`/`dispatch`). This module only defines
//! the outcome a handler answers with.

/// The result of handling an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The event was consumed; do not deliver it further.
    Handled,
    /// The event was not consumed; fall through to the next handler.
    Ignored,
}
