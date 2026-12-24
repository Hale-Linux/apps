//! Opens the window of a program.

use crate::{
    follow::Following,
    looks::{self, Looks},
};
use hale_ui::{App, Lang, Options, Words, wayland};
use std::process::ExitCode;

/// What the desktop has to know about a window.
pub struct Window {
    /// The title in the frame.
    pub title: Words,
    /// The name of the desktop file without `.desktop`.
    pub id: &'static str,
    /// The size it asks for.
    pub size: (u32, u32),
}

/// Shows a program until it ends. The toolkit gives it the design of the person, `say` tells it when the
/// desktop turns to night or day.
pub fn show<A: App<Msg: Send>>(app: A, say: fn(Looks) -> A::Msg, window: Window) -> ExitCode {
    let app = Following::new(app, say, looks::here());
    let Looks { mood, still } = app.looks();
    let options = Options { lang: Lang::detect(), mood, still };
    let surface = wayland::Surface::Window {
        title: window.title.get(options.lang).to_owned(),
        app_id: window.id.to_owned(),
        size: window.size,
        smallest: (600, 460),
    };
    match wayland::run(app, options, surface) {
        Ok(code) => ExitCode::from(u8::try_from(code).unwrap_or(1)),
        Err(e) => {
            eprintln!("{}: {e}", window.id);
            ExitCode::FAILURE
        }
    }
}

/// Answers `--help` and `--version`. The arguments that are left belong to the program.
pub fn arguments(help: &str) -> Result<Vec<std::ffi::OsString>, ExitCode> {
    let all: Vec<_> = std::env::args_os().skip(1).collect();
    if all.iter().any(|a| a == "--help" || a == "-h") {
        println!("{help}");
        return Err(ExitCode::SUCCESS);
    }
    if all.iter().any(|a| a == "--version") {
        println!("{} {}", help.split([' ', '\n']).next().unwrap_or_default(), env!("CARGO_PKG_VERSION"));
        return Err(ExitCode::SUCCESS);
    }
    Ok(all)
}

/// What is wrong with the arguments, for whoever typed them.
pub fn unknown(argument: &std::ffi::OsStr, help: &str) -> ExitCode {
    eprintln!("unknown: {argument:?}\n{help}");
    ExitCode::from(64)
}
