//! Opens the window of a program.

use crate::{
    follow::Following,
    looks::{self, Looks},
};
use hale_ui::{App, Lang, Options, Words, wayland};
use std::{env, fs, path::PathBuf, process::ExitCode};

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
        size: grown(window.size, scale(&design())),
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

/// What `hale-design` wrote for this person, or nothing.
fn design() -> String {
    let own = env::var_os("XDG_CONFIG_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    let folder = own.or_else(|| Some(env::home_dir()?.join(".config")));
    folder.and_then(|f| fs::read_to_string(f.join("hale/look.json")).ok()).unwrap_or_default()
}

/// How large the person wants the letters.
fn scale(design: &str) -> f32 {
    let look: serde_json::Value = serde_json::from_str(design).unwrap_or_default();
    look["scale"].as_f64().map_or(1.0, |s| s.clamp(1.0, 2.0) as f32)
}

/// Large letters need a larger window. It still has to fit a small laptop.
fn grown((w, h): (u32, u32), scale: f32) -> (u32, u32) {
    let by = |side: u32, most: u32| ((side as f32 * scale) as u32).min(most.max(side));
    (by(w, 1200), by(h, 740))
}

/// Answers `--help` and `--version`. The arguments that are left belong to the program.
pub fn arguments(help: &str) -> Result<Vec<std::ffi::OsString>, ExitCode> {
    let all: Vec<_> = std::env::args_os().skip(1).collect();
    if all.iter().any(|a| a == "--help" || a == "-h") {
        println!("{help}");
        return Err(ExitCode::SUCCESS);
    }
    if all.iter().any(|a| a == "--version") {
        let version = option_env!("HALE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
        println!("{} {version}", help.split([' ', '\n']).next().unwrap_or_default());
        return Err(ExitCode::SUCCESS);
    }
    Ok(all)
}

/// What is wrong with the arguments, for whoever typed them.
pub fn unknown(argument: &std::ffi::OsStr, help: &str) -> ExitCode {
    eprintln!("unknown: {argument:?}\n{help}");
    ExitCode::from(64)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_letters_get_a_larger_window_that_still_fits() {
        assert_eq!(scale(""), 1.0);
        assert_eq!(scale("{ broken"), 1.0);
        assert_eq!(scale(r#"{"scale": 0.5}"#), 1.0);
        assert_eq!(scale(r#"{"scale": 1e9}"#), 2.0);
        assert_eq!(grown((940, 560), scale(r#"{"scale": 1.25}"#)), (1175, 700));
        assert_eq!(grown((940, 560), 2.0), (1200, 740));
        assert_eq!(grown((940, 740), 1.0), (940, 740));
    }
}
