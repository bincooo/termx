//! UI-independent local and SFTP filesystem browsing for TermX.
//!
//! The crate owns filesystem targets, directory listings, navigation history
//! and selection. GPUI entities, asynchronous result handling and rendering
//! stay in `term-app`.

mod model;

pub use model::{
    FileEntry, FilerModel, FilerTarget, LoadedDirectory, SftpConnection, load_directory,
    spawn_directory_load,
};
