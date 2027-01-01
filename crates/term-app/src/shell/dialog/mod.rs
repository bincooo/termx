//! Dialog windows opened by the shell. Each dialog owns a `*_v` view file.

mod about_v;

pub(in crate::shell) use about_v::{AboutView, with_about_options};
