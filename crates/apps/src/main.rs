//! One program with four names. Nearly everything in the four is the same toolkit, so one file with four
//! names is a third of four files. They are hard links and not symbolic ones: haled tells the person
//! which app asks for something by the name of its file.

use std::{path::Path, process::ExitCode};

fn main() -> ExitCode {
    let name = std::env::args_os().next().unwrap_or_default();
    match Path::new(&name).file_name().and_then(|n| n.to_str()) {
        Some("hale-send") => hale_send::main(),
        Some("hale-space") => hale_space::main(),
        Some("hale-backup") => hale_backup::main(),
        Some("hale-first-steps") => hale_first_steps::main(),
        _ => {
            eprintln!("This program is called hale-send, hale-space, hale-backup or hale-first-steps.");
            ExitCode::from(2)
        }
    }
}
