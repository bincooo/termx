//! Persistent application data for TermX.
//!
//! This crate deliberately depends only on serialization, the filesystem and
//! `term-theme`; it does not depend on GPUI, `term-app` or `term-log`. The
//! [`Store`] facade owns the two on-disk documents, while the individual modules
//! own the serializable data models.

pub mod config;
pub mod form;
pub mod layout;
pub mod recent;
mod store;

pub use config::{AppConfig, Config};
pub use form::{FormCollection, FormData};
pub use layout::{LayoutState, PaneZone, WorkspaceState};
pub use recent::{RECENT_LIMIT, RecentSession, RecentSessions};
pub use store::{
    Store, default_config_dir, read_json, read_json_or_default, write_json_atomic,
};
