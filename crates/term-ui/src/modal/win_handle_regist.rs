//! Registry of window handles in the app context (`cx`), keyed by
//! string.
//!
//! A window registers its handle when it is created
//! ([`WindowHandleRegistry::register_window`]) and unregisters it
//! when it closes ([`WindowHandleRegistry::unregister_window`]), so
//! the registry never holds handles to gone windows. Floating
//! layers look their host window's handle up by key
//! ([`WindowHandleRegistry::handle_for`]) instead of being wired
//! to a specific panel or view. This module only registers and
//! unregisters handles; what gets bound to a window lives with the
//! caller.

use std::collections::HashMap;

use gpui::{AnyWindowHandle, App, Global};

/// String-keyed registry of window handles stored in `cx` as a
/// `gpui` global. Floating layers look their host window up here by
/// key instead of being hard-wired to an owning panel.
#[derive(Default)]
pub struct WindowHandleRegistry {
    handles: HashMap<String, AnyWindowHandle>,
}

impl Global for WindowHandleRegistry {}

impl WindowHandleRegistry {
    /// Publish a window handle under `key`. Multiple windows are
    /// registered under different keys; looking a handle up is
    /// `handle_for`'s job, downcasting to the window's root view is
    /// the caller's.
    pub fn register_window(cx: &mut App, key: &str, handle: AnyWindowHandle) {
        cx.default_global::<Self>()
            .handles
            .insert(key.to_owned(), handle);
    }

    /// Any registered window handle, looked up by string key.
    pub fn handle_for(cx: &App, key: &str) -> Option<AnyWindowHandle> {
        cx.try_global::<Self>()?.handles.get(key).copied()
    }

    /// Remove the handle registered under `key` (e.g. when its
    /// window closes), returning whether an entry was present.
    pub fn unregister_window(cx: &mut App, key: &str) -> bool {
        cx.has_global::<Self>() && cx.global_mut::<Self>().handles.remove(key).is_some()
    }
}
