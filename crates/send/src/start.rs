//! `hale-send [FILE…]` opens the window and offers the files to the phone that connects.

use crate::{
    ID,
    app::{Msg, Send},
    work::{Computer, Places, Window},
};
use hale_apps_common::{bus::Buses, run};
use hale_ui::t;
use std::{path::PathBuf, process::ExitCode};

/// The window as it opens: as high as its first pages need.
pub const SIZE: (u32, u32) = (940, 620);

const HELP: &str = "\
hale-send [FILE...]
Aktar / Send: photos, files and text between a phone and this computer.
    --help      this text
    --version   the version of this program";

/// Starts the program.
pub fn main() -> ExitCode {
    let files: Vec<PathBuf> = match run::arguments(HELP) {
        Err(code) => return code,
        Ok(all) => all.into_iter().map(PathBuf::from).collect(),
    };
    if let Some(bad) = files.iter().find(|f| f.as_os_str().as_encoded_bytes().starts_with(b"-")) {
        return run::unknown(bad.as_os_str(), HELP);
    }
    let window = Window(Computer::new(Places::here(), Buses::default()));
    let shape = run::Window { title: t("Aktar", "Send"), id: ID, size: SIZE };
    run::show(Send::new(Box::new(window), files), Msg::Looks, shape)
}
