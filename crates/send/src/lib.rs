//! Aktar: photos, files and text between a phone and this computer.
//!
//! The phone needs no app: its browser opens a page that this program serves in the home network while
//! its window is open. The address in the QR code carries a secret that never goes over the network, and
//! everything that does is locked with keys made from it.

pub mod app;
pub mod http;
pub mod hub;
pub mod inbox;
pub mod net;
mod pages;
pub mod qr;
pub mod seal;
pub mod server;
pub mod start;
pub mod work;

/// The name of the desktop file.
pub const ID: &str = "org.halelinux.send";
/// The port the phone connects to.
pub const PORT: u16 = 4253;

pub use start::main;
