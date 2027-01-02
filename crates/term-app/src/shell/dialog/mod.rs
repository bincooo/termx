//! Dialog windows opened by the shell. Each dialog owns a `*_v` view file.

mod about_v;
mod explorer_props_v;

pub(in crate::shell) use about_v::{AboutView, with_about_options};
pub(in crate::shell) use explorer_props_v::{ExplorerPropsView, with_explorer_props_options};
