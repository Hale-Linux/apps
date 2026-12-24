//! Yedek: a copy of everything on a disk that is plugged in.
//!
//! The copy is made of plain files, so it opens on any computer without this program. Each file is read
//! back after it was written, and what is replaced or deleted stays as an old version.

pub mod copy;
pub mod names;
pub mod restore;
pub mod run;
pub mod store;

/// The name of the desktop file.
pub const ID: &str = "org.halelinux.backup";
