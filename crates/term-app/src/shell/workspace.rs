//! Workspace layout types live in the low-level persistence crate.
//!
//! Re-export them here so existing `term-app` callers keep their original API
//! while layout documents no longer depend on the desktop application.

pub use term_persist::{LayoutState, PaneZone};
