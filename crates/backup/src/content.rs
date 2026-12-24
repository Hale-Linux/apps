//! What is in a backup, as folders one can walk through, with everything that was there once.

use crate::{
    restore::From,
    store::{About, Entries, Entry, Kept, Store},
};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// A backup that is being looked at.
#[derive(Clone, Debug)]
pub struct Content {
    /// The place of the disk.
    pub mount: PathBuf,
    /// The folder of the backup on it.
    pub base: PathBuf,
    /// What it says about itself.
    pub about: About,
    /// The files as they are now.
    pub now: Entries,
    /// The old versions, the newest day first.
    pub days: Vec<(String, Entries)>,
}

/// A line of a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Line {
    /// The way from the home folder.
    pub path: PathBuf,
    /// It is a folder with so many files.
    pub folder: Option<usize>,
    /// The size of everything in it.
    pub size: u64,
    /// It is no longer among the files, only among the old versions.
    pub gone: bool,
}

/// One version of a file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Version {
    /// Where it is.
    pub from: From,
    /// What it is.
    pub entry: Entry,
}

impl Content {
    /// Reads everything that a backup says about its files.
    pub fn read(store: Store) -> Self {
        let days = store.days().into_iter().map(|d| (d.clone(), store.versions(&d))).collect();
        let mount = store.disk.path().to_owned();
        Self { mount, base: store.base, about: store.about, now: store.entries, days }
    }

    /// What is in a folder: folders first, then files.
    pub fn list(&self, folder: &Path) -> Vec<Line> {
        let mut all: BTreeMap<PathBuf, Line> = BTreeMap::new();
        let old = self.days.iter().flat_map(|(_, e)| e.iter().map(|e| (e, true)));
        for ((path, entry), gone) in self.now.iter().map(|e| (e, false)).chain(old) {
            let Ok(rest) = path.strip_prefix(folder) else { continue };
            let mut parts = rest.components();
            let Some(first) = parts.next() else { continue };
            let is_folder = parts.next().is_some();
            // Old versions of what is still there are shown on the page of the file.
            if gone && self.now.contains_key(path) {
                continue;
            }
            let at = folder.join(first);
            let new = Line { path: at.clone(), folder: is_folder.then_some(0), size: 0, gone: true };
            let line = all.entry(at).or_insert(new);
            if !gone {
                line.gone = false;
                line.size += entry.size;
                line.folder = line.folder.map(|n| n + 1);
            } else if line.gone && line.folder.is_none() {
                line.size = entry.size;
            }
        }
        let mut all: Vec<Line> = all.into_values().collect();
        all.sort_by_cached_key(|l| (l.folder.is_none(), l.gone, l.path.to_string_lossy().to_lowercase()));
        all
    }

    /// Every version of a file, the newest first.
    pub fn versions(&self, path: &Path) -> Vec<Version> {
        let now = self.now.get(path).map(|e| Version { from: From::Now, entry: e.clone() });
        let old = self
            .days
            .iter()
            .filter_map(|(d, all)| Some(Version { from: From::Day(d.clone()), entry: all.get(path)?.clone() }));
        now.into_iter().chain(old).filter(|v| matches!(v.entry.kept, Kept::File(_))).collect()
    }

    /// Everything that is in a folder now.
    pub fn inside(&self, folder: &Path) -> Vec<(PathBuf, Entry, From)> {
        let all = self.now.iter().filter(|(p, _)| p.starts_with(folder));
        all.map(|(p, e)| (p.clone(), e.clone(), From::Now)).collect()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn entry(size: u64) -> Entry {
        let kept = Kept::File("0".repeat(64));
        Entry { stored: "x".into(), size, modified: 1_780_000_000_000_000_000, mode: 0o644, kept }
    }

    #[test]
    fn folders_show_what_is_there_and_what_was() {
        let all = |v: &[(&str, u64)]| v.iter().map(|(p, s)| (PathBuf::from(p), entry(*s))).collect::<Entries>();
        let about =
            About { format: 1, id: "1".into(), name: "Ada".into(), files: "F".into(), older: "O".into(), done: 0 };
        let c = Content {
            mount: "/m".into(),
            base: "b".into(),
            about,
            now: all(&[("a/x", 1), ("a/y/z", 2), ("tez", 5)]),
            days: vec![
                ("2026-02-02 10.00.00".into(), all(&[("tez", 4), ("a/silinen", 3)])),
                ("2026-01-01 10.00.00".into(), all(&[("tez", 3)])),
            ],
        };
        let names = |p: &str| {
            c.list(Path::new(p))
                .into_iter()
                .map(|l| (l.path.display().to_string(), l.folder, l.size, l.gone))
                .collect::<Vec<_>>()
        };
        assert_eq!(names(""), [("a".into(), Some(2), 3, false), ("tez".into(), None, 5, false)]);
        assert_eq!(
            names("a"),
            [("a/y".into(), Some(1), 2, false), ("a/x".into(), None, 1, false), ("a/silinen".into(), None, 3, true)]
        );
        assert_eq!(c.versions(Path::new("tez")).iter().map(|v| v.entry.size).collect::<Vec<_>>(), [5, 4, 3]);
        assert_eq!(c.inside(Path::new("a")).len(), 2);
    }
}
