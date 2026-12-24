//! İlk Adımlar: what one used before and what does it here, and three more short ways into Hale.

pub mod app;
mod pages;
pub mod start;
pub mod table;
pub mod work;

/// The name of the desktop file.
pub const ID: &str = "org.halelinux.firststeps";

pub use start::main;
