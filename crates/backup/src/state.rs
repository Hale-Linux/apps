//! What this computer remembers about its backups.

use rustix::fs::{Mode, OFlags};
use serde::{Deserialize, Serialize};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::{Path, PathBuf},
};

const DAY: i64 = 86_400_000;

/// The last backup.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Last {
    /// The disk it is on.
    pub uuid: String,
    /// What the disk is called.
    pub disk: String,
    /// When it was completed, in milliseconds since 1970.
    pub done: i64,
    /// How many files are in it.
    pub files: usize,
}

/// Everything that is remembered.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// The backups that belong to this person on this computer.
    pub stores: Vec<String>,
    /// The last one.
    pub last: Option<Last>,
    /// The settings and data of apps are taken along.
    pub settings: bool,
    /// A quiet word when the last backup is old.
    pub remind: bool,
    /// When that was said last.
    pub reminded: i64,
}

impl Default for State {
    fn default() -> Self {
        Self { stores: Vec::new(), last: None, settings: false, remind: true, reminded: 0 }
    }
}

/// Where it is kept.
pub fn place() -> Option<PathBuf> {
    let own = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    Some(own.or_else(|| Some(std::env::home_dir()?.join(".local/state")))?.join("hale/backup.json"))
}

impl State {
    /// Reads it. What cannot be read counts as nothing.
    pub fn read(at: &Path) -> Self {
        let mut text = String::new();
        let file = File::open(at).and_then(|f| f.take(1 << 20).read_to_string(&mut text));
        file.ok().and_then(|_| serde_json::from_str(&text).ok()).unwrap_or_default()
    }

    /// Writes it in one step.
    pub fn write(&self, at: &Path) -> io::Result<()> {
        let folder = at.parent().unwrap_or(Path::new("/"));
        fs::create_dir_all(folder)?;
        let new = folder.join(format!(".backup-{}", std::process::id()));
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::TRUNC | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        let mut file = File::from(rustix::fs::open(&new, flags, Mode::from_raw_mode(0o600))?);
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.sync_all()?;
        fs::rename(new, at)
    }

    /// Whether it is time for a quiet word: the last backup is more than a week old, and nothing was said
    /// for three days. Who never made one is left in peace.
    pub fn is_time(&self, now: i64) -> bool {
        let old = self.last.as_ref().is_some_and(|l| now - l.done > 7 * DAY);
        self.remind && old && !(0..3 * DAY).contains(&(now - self.reminded))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hale_apps_common::testing::Place;

    #[test]
    fn it_reminds_seldom_and_only_who_wants_it() {
        let now = 1_790_000_000_000;
        let mut s = State::default();
        assert!(!s.is_time(now), "never without a first backup");
        s.last = Some(Last { done: now - 6 * DAY, ..Last::default() });
        assert!(!s.is_time(now));
        s.last = Some(Last { done: now - 8 * DAY, ..Last::default() });
        assert!(s.is_time(now));
        s.reminded = now - DAY;
        assert!(!s.is_time(now));
        s.reminded = now + 90 * DAY;
        assert!(s.is_time(now), "a clock that was wrong once does not silence it for ever");
        s.remind = false;
        assert!(!s.is_time(now));
    }

    #[test]
    fn it_survives_nonsense() {
        let p = Place::new("backup-state");
        let at = p.at("a/state.json");
        assert_eq!(State::read(&at), State::default());
        let s = State { stores: vec!["x".into()], ..State::default() };
        s.write(&at).unwrap();
        assert_eq!(State::read(&at), s);
        fs::write(&at, "{").unwrap();
        assert_eq!(State::read(&at), State::default());
    }
}
