//! `hale-space` opens the window.

use crate::{
    ID,
    app::{Msg, Space},
    scan::Places,
    work::Computer,
};
use hale_apps_common::{bus::Buses, run};
use hale_ui::t;
use std::process::ExitCode;

const HELP: &str = "\
hale-space
Yer Aç / Free Up Space: shows what fills the disk, and frees it after a look.
    --help      this text
    --version   the version of this program";

/// Starts the program.
pub fn main() -> ExitCode {
    match run::arguments(HELP) {
        Err(code) => return code,
        Ok(all) => {
            if let Some(a) = all.first() {
                return run::unknown(a, HELP);
            }
        }
    }
    let computer = Computer::new(Places::here(), Buses::default());
    let window = run::Window { title: t("Yer Aç", "Free Up Space"), id: ID, size: (940, 700) };
    run::show(Space::new(Box::new(computer)), Msg::Looks, window)
}
