//! `hale-backup` opens the window; `hale-backup --remind` says a quiet word when it is time.

use crate::{
    ID,
    app::{Backup, Msg},
    work::{Computer, Places, remind},
};
use hale_apps_common::{bus::Buses, run};
use hale_ui::{Lang, t};
use std::process::ExitCode;

/// The window as it opens: as high as its first pages need.
pub const SIZE: (u32, u32) = (940, 580);

const HELP: &str = "\
hale-backup
Yedek / Backup: copies your files to a disk, and brings them back.
    --remind    says a quiet word if the last backup is old, and ends
    --help      this text
    --version   the version of this program";

/// Starts the program.
pub fn main() -> ExitCode {
    let all = match run::arguments(HELP) {
        Err(code) => return code,
        Ok(all) => all,
    };
    let (places, buses) = (Places::here(), Buses::default());
    match all.first() {
        Some(a) if a == "--remind" => {
            if let Some(places) = places {
                remind(&places, &buses, Lang::detect(), hale_apps_common::time::now());
            }
            return ExitCode::SUCCESS;
        }
        Some(a) => return run::unknown(a, HELP),
        None => {}
    }
    let window = run::Window { title: t("Yedek", "Backup"), id: ID, size: SIZE };
    run::show(Backup::new(Box::new(Computer::new(places, buses))), Msg::Looks, window)
}
