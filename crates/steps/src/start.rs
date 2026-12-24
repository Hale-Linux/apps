//! `hale-first-steps` opens the window; `--once` only if it never opened by itself before.

use crate::{
    ID,
    app::{Msg, Steps},
    table::Shelves,
    work::{Computer, first_time, mark},
};
use hale_apps_common::{bus::Buses, run};
use hale_ui::t;
use std::process::ExitCode;

/// The window as it opens: as high as its first pages need.
pub const SIZE: (u32, u32) = (940, 560);

const HELP: &str = "\
hale-first-steps
İlk Adımlar / First Steps: what you used before, and what does it here.
    --once      opens only if it never opened this way before
    --help      this text
    --version   the version of this program";

/// Starts the program.
pub fn main() -> ExitCode {
    let all = match run::arguments(HELP) {
        Err(code) => return code,
        Ok(all) => all,
    };
    match all.first() {
        Some(a) if a == "--once" => {
            if !first_time(mark()) {
                return ExitCode::SUCCESS;
            }
        }
        Some(a) => return run::unknown(a, HELP),
        None => {}
    }
    let window = run::Window { title: t("İlk Adımlar", "First Steps"), id: ID, size: SIZE };
    run::show(Steps::new(Box::new(Computer::new(Shelves::here(), Buses::default()))), Msg::Looks, window)
}
