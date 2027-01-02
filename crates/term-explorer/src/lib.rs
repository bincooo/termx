//! UI-independent saved-connection models for TermX.
//!
//! This crate owns connection draft validation, generated profile IDs,
//! selection and persistence. GPUI entities, form editors and rendering stay
//! in `term-app`.

mod model;

pub use model::{
    CONNECTIONS_FORM_ID, CONNECTIONS_KEY, FAVORITES_KEY, FOLDERS_KEY, ConnectionDraft,
    ExplorerError, ExplorerModel, JumpHostDraft, SessionFolder, blank_profile, default_port,
};
