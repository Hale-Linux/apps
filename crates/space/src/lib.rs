//! Yer Aç: what fills the disk, in plain words, and a way to free it that hurts nobody.
//!
//! Everything goes to the trash first. Only the trash is ever deleted for good, and only after the
//! person has held the button.

pub mod app;
pub mod copies;
mod pages;
mod parts;
pub mod scan;
pub mod start;
pub mod trash;
pub mod work;

/// The name of the desktop file.
pub const ID: &str = "org.halelinux.space";

pub use start::main;
