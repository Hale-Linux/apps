//! Yedek: a copy of everything on a disk that is plugged in.
//!
//! The copy is made of plain files, so it opens on any computer without this program. Each file is read
//! back after it was written, and what is replaced or deleted stays as an old version.

pub mod app;
pub mod content;
pub mod copy;
pub mod disks;
mod look;
pub mod names;
pub mod pages;
pub mod restore;
pub mod run;
mod say;
pub mod start;
pub mod state;
pub mod store;
pub mod work;

/// The name of the desktop file.
pub const ID: &str = "org.halelinux.backup";

pub use start::main;
