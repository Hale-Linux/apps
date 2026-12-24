//! Brings files back from a backup. Nothing that is there already is ever replaced.

use crate::{
    copy::{Fault, Fresh, sum},
    store::{Entry, Kept, Store},
};
use hale_apps_common::{
    files::{Kind, Root, numbered, room},
    stop::Stop,
};
use rustix::{fs::symlinkat, io::Errno};
use std::{
    ffi::{OsStr, OsString},
    path::{Path, PathBuf},
};

/// Where a version comes from.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum From {
    /// The files as they are now.
    Now,
    /// The old versions of a day.
    Day(String),
}

/// How it ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Everything that could be brought back is there.
    Done,
    /// Somebody stopped it.
    Stopped,
    /// The files do not fit; so much more is needed.
    Full(u64),
    /// The disk with the backup went away.
    Gone,
}

/// What came of it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// How it ended.
    pub end: End,
    /// The files that are back, by the way from the folder they went to.
    pub back: Vec<PathBuf>,
    /// How many were there already, just the same.
    pub same: usize,
    /// How many got another name, because another file has theirs.
    pub beside: usize,
    /// What is damaged on the disk or could not be written.
    pub failed: Vec<PathBuf>,
}

/// Brings files back into a folder. `mark` is what goes into the name of a file whose place is taken.
pub fn restore(
    store: &Store,
    to: &Root,
    all: &[(PathBuf, Entry, From)],
    mark: &str,
    stop: &Stop,
    tell: &mut dyn FnMut(u64, u64),
) -> Outcome {
    let mut out = Outcome { end: End::Done, back: vec![], same: 0, beside: 0, failed: vec![] };
    let total: u64 = all.iter().map(|(_, e, _)| e.size).sum();
    let mut done = 0;
    for (path, entry, from) in all {
        let before = done;
        let mut count = |n| {
            done += n;
            tell(done.min(total), total);
        };
        match one(store, to, path, entry, from, mark, stop, &mut count) {
            Ok(Done::Same) => out.same += 1,
            Ok(Done::Back(at, beside)) => {
                out.beside += usize::from(beside);
                out.back.push(at);
            }
            Err(Fault::Stopped) => out.end = End::Stopped,
            Err(Fault::Target(Errno::NOSPC | Errno::DQUOT)) => {
                let free = room(to.as_folder()).map_or(0, |r| r.1);
                out.end = End::Full((total - before.min(total)).saturating_sub(free).max(1));
            }
            Err(e) if store.disk.look(&store.base.join(".hale/store.json")).is_err() => {
                eprintln!("hale-backup: the disk went away: {e:?}");
                out.end = End::Gone;
            }
            Err(e) => {
                eprintln!("hale-backup: a file did not come back: {e:?}");
                out.failed.push(path.clone());
            }
        }
        if out.end != End::Done {
            return out;
        }
        done = before + entry.size;
    }
    let _ = rustix::fs::syncfs(to.as_folder());
    out
}

enum Done {
    Same,
    Back(PathBuf, bool),
}

#[allow(clippy::too_many_arguments)]
fn one(
    store: &Store,
    to: &Root,
    path: &Path,
    entry: &Entry,
    from: &From,
    mark: &str,
    stop: &Stop,
    tell: &mut dyn FnMut(u64),
) -> Result<Done, Fault> {
    let above = path.parent().unwrap_or(Path::new(""));
    let name = path.file_name().ok_or(Fault::Source(Errno::INVAL))?;
    let folder = to.make(above, 0o755).map_err(Fault::Target)?;
    let right = match &entry.kept {
        Kept::File(right) => right,
        Kept::Link(target) => {
            return match symlinkat(target, &folder, name) {
                Ok(()) => Ok(Done::Back(path.into(), false)),
                Err(Errno::EXIST) => Ok(Done::Same),
                Err(e) => Err(Fault::Target(e)),
            };
        }
    };
    let place = match from {
        From::Now => store.files(),
        From::Day(day) => store.older(day),
    };
    let there = to.look(path);
    if there.as_ref().is_ok_and(|f| f.kind == Kind::File && f.identity.size == entry.size)
        && let Ok(file) = to.read(path)
        && sum(&file, stop, &mut |_| {})? == *right
    {
        return Ok(Done::Same);
    }
    let file = store.disk.read(&place.join(&entry.stored)).map_err(Fault::Source)?;
    let mut fresh = Fresh::new(&folder, &format!(".hale-{}-{:08x}", std::process::id(), entry.modified as u32))?;
    let (is, _) = fresh.fill(&file, stop, tell)?;
    if is != *right {
        return Err(Fault::Wrong);
    }
    fresh.dress(entry.modified, entry.mode | 0o600);
    for n in 0..1000 {
        let new = if n == 0 { name.to_owned() } else { marked(name, mark, n) };
        match fresh.place(&folder, &new) {
            Ok(()) => return Ok(Done::Back(above.join(new), n > 0)),
            Err(Errno::EXIST) => {}
            Err(e) => return Err(Fault::Target(e)),
        }
    }
    Err(Fault::Target(Errno::EXIST))
}

/// `Tez.pdf` becomes `Tez (yedekten 2026-12-24).pdf`.
fn marked(name: &OsStr, mark: &str, n: u32) -> OsString {
    let path = Path::new(name);
    let end = path.extension().filter(|e| e.len() <= 12);
    let stem = if end.is_some() { path.file_stem().unwrap_or(name) } else { name };
    let mut all = hale_apps_common::files::cut(stem, 180).to_owned();
    all.push(format!(" ({mark})"));
    if let Some(end) = end {
        all.push(".");
        all.push(end);
    }
    numbered(&all, n)
}
