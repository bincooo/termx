//! TermX GPUI components by domain. Hosts own application state and actions.
//!
//! Design follows Ely's component rules, adapted to `gpui-pre`: one palette
//! (`theme`, resolved from `term-theme`'s `UiTokens` — no second naming
//! layer), one home per component (duplicates point to it), builder-style
//! `RenderOnce` components, and shared panel boilerplate generated once by
//! `panel_impl` instead of copy-pasted per panel crate.
/// Buttons and actions with TermX styling.
pub mod buttons;
/// Text fields, choices, pickers and the form primitives hosts assemble.
pub mod forms;
/// Stacks, scrolling and the layout extension traits.
pub mod layout;
/// Menu bars, dropdowns and compact menu rows.
pub mod menus;
/// Animation curves and effects.
pub mod motion;
/// Tabs, breadcrumbs and navigation chrome.
pub mod navigation;
/// Dialogs, popovers and floating surfaces.
pub mod overlays;
/// Icons, tooltips and the parts every component shares.
pub mod primitives;
/// The window: frame, title bars, status bars and splitters.
pub mod shell;
/// Data tables and their cells.
pub mod tables;
/// The palette and semantic design variables components read.
pub mod theme;
/// Fonts and text sizing.
pub mod typography;

/// Register the library's key bindings (text editing under the `TermxInput`
/// key context). Hosts call once at startup, beside their own bindings.
pub fn init(cx: &mut gpui::App) {
    forms::actions::bind_keys(cx);
}
