//! Generic GPUI event plumbing shared by the workbench surfaces.
//!
//! Boundary: this directory owns *generic event plumbing* — the
//! control-agnostic core (`core`: [`Outcome`]) and the
//! [`EventRegistrar`], through which both native events (registered
//! entity-locally) and application-defined custom events (registered
//! app-level) are routed — plus keyboard classification and propagation
//! guards (`keyboard`), mouse guards (`mouse`), the [`TextFieldHost`]
//! text-key pipeline (`input`), select-popup key semantics (`select`),
//! the platform IME/`EntityInputHandler` bridge (`ime`). Scrollbar and
//! select-scroll viewport *controls* live at the crate root
//! (`crate::scrollbar`, `crate::select`), not here.
//!
//! Nothing here is coupled to a specific control or panel: the core works
//! for any event type. Entities hosting text fields implement the small
//! [`TextFieldHost`] interface (their registrar, editor mapping, focus
//! predicate, caret restart, and a business hook); the shared key
//! pipeline — guard, business interception, editing tail, IME commit —
//! is provided by the trait, so panels contain no event plumbing of
//! their own. Business crates keep *decisions* — which field is active,
//! what Escape or Enter do, validation, host callbacks and all business
//! state. No event flow uses direct component-to-component calls:
//! emitters dispatch through an [`EventRegistrar`], and registration is
//! the only wiring (`registrar`).

pub mod core;
pub mod ime;
pub mod keyboard;
pub mod mouse;
pub mod registrar;
pub mod input;
pub mod select;

pub use ime::{ImeTextField, clamped_caret_bounds, ImeAnchor, estimated_text_width};
pub use keyboard::{
    guard_plain_text, is_activation_key, is_delete_key, is_down_key, is_end_key, is_enter_key,
    is_escape_key, is_home_key, is_plain_text_key, is_redo_key, is_tab_key, is_undo_key,
    is_up_key,
};
pub use mouse::{prevent_default_down, start_window_move, stop_click, stop_mouse_down};
pub use registrar::{CustomEventHandler, EventRegistrar, HandlerId};
pub use core::Outcome;
pub use crate::input::clamped_selection;
pub use input::TextFieldHost;
pub use select::{SelectKey, SelectMove, select_key};
