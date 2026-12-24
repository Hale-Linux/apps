//! The program under each of its names.

use std::{fs, path::PathBuf, process::Command};

#[test]
fn each_name_is_its_own_program() {
    let own = PathBuf::from(env!("CARGO_BIN_EXE_hale-apps"));
    let folder = own.with_file_name(format!("names-{}", std::process::id()));
    fs::create_dir_all(&folder).unwrap();
    for name in ["hale-send", "hale-space", "hale-backup", "hale-first-steps"] {
        let path = folder.join(name);
        fs::hard_link(&own, &path).unwrap();
        let out = Command::new(&path).arg("--help").output().unwrap();
        assert!(out.status.success());
        assert!(String::from_utf8(out.stdout).unwrap().starts_with(name));
        // Whoever reports a fault has to be able to say which version it is.
        let built = option_env!("HALE_VERSION").unwrap_or(env!("CARGO_PKG_VERSION"));
        let out = Command::new(&path).arg("--version").output().unwrap();
        assert_eq!(String::from_utf8(out.stdout).unwrap(), format!("{name} {built}\n"));
        let out = Command::new(&path).arg("--nonsense").output().unwrap();
        assert!(!out.status.success(), "{name}");
    }
    assert_eq!(Command::new(&own).status().unwrap().code(), Some(2));
    fs::remove_dir_all(&folder).unwrap();
}
