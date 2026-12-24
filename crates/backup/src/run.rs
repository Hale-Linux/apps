//! One run of the backup.

use crate::{
    copy::{Fault, Fresh, sum},
    names,
    store::{Entry, Kept, Store, day_name},
};
use hale_apps_common::{
    files::{Found, Kind, Root},
    stop::Stop,
};
use rustix::{fs::readlinkat, io::Errno};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsStr,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

/// So much stays free on the disk.
const SPARE: u64 = 64 << 20;
/// After so many bytes or files the notes are made safe.
const SAFE_BYTES: u64 = 64 << 20;
const SAFE_FILES: u32 = 256;
/// Old versions that are younger than this are never deleted to make room: 30 days.
const YOUNG: i64 = 30 * 86_400_000;

/// Why something is not in the backup.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// It kept changing.
    Changing,
    /// It could not be read.
    Unreadable,
    /// The disk only takes files up to 4 GB.
    TooLarge,
    /// The disk did not take it.
    Refused,
}

/// How a run ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    /// Everything is there, apart from what is listed as skipped.
    Done,
    /// Somebody stopped it. The next run goes on from there.
    Stopped,
    /// The disk is full; so much more is needed.
    Full(u64),
    /// The disk went away.
    Gone,
    /// The home folder could not be read.
    NoHome,
}

/// What came of a run.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Outcome {
    /// How it ended.
    pub end: End,
    /// How many files were copied.
    pub copied: usize,
    /// Their sizes.
    pub bytes: u64,
    /// How many files are in the backup now.
    pub files: usize,
    /// What is not in it, and why.
    pub skipped: Vec<(PathBuf, Why)>,
    /// How many files were kept as old versions.
    pub retired: usize,
    /// How many old days were deleted to make room.
    pub dropped: usize,
}

/// How far a run is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Progress {
    /// So many files were looked at.
    Looking(usize),
    /// So many bytes of so many are copied.
    Copying(u64, u64),
}

/// What is taken along.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Choice {
    /// The settings and data of apps, too.
    pub settings: bool,
}

/// Whether a folder is looked into.
pub fn is_taken(path: &Path, choice: Choice) -> bool {
    let name = path.file_name().unwrap_or_default().as_bytes();
    let first = path.components().next().map(|c| c.as_os_str().as_bytes()).unwrap_or_default();
    if !first.starts_with(b".") {
        return true;
    }
    if !choice.settings || [&b".cache"[..], b"cache", b"Cache", b"CacheStorage", b"Code Cache", b"GPUCache"].contains(&name) {
        return false;
    }
    let skipped = [".local/share/Trash", ".local/share/flatpak", ".local/state", ".local/share/baloo"];
    !skipped.iter().any(|s| path == Path::new(s))
}

struct Run<'a> {
    home: &'a Root,
    store: &'a mut Store,
    stop: &'a Stop,
    tell: &'a mut dyn FnMut(Progress),
    now: i64,
    day: String,
    out: Outcome,
    /// What lies in the folder with the files, by name, with the size.
    lying: HashMap<PathBuf, u64>,
    done: u64,
    total: u64,
    unsafe_bytes: u64,
    unsafe_files: u32,
    serial: u64,
    fat: bool,
}

/// Brings the backup up to date.
pub fn run(home: &Root, store: &mut Store, choice: Choice, now: i64, stop: &Stop, tell: &mut dyn FnMut(Progress)) -> Outcome {
    let out = Outcome { end: End::Done, copied: 0, bytes: 0, files: 0, skipped: vec![], retired: 0, dropped: 0 };
    let day = day_name(now);
    let fat = rustix::fs::fstatfs(store.disk.as_folder()).is_ok_and(|s| s.f_type as u32 == 0x4d44);
    let mut run = Run {
        home, store, stop, tell, now, day, out, lying: HashMap::new(), done: 0, total: 0, unsafe_bytes: 0, unsafe_files: 0, serial: 0, fat,
    };
    let end = run.go(choice);
    run.out.end = end;
    // What was copied stays noted even when the run did not come to its end.
    if end != End::Gone && run.store.settle().is_err() {
        run.out.end = End::Gone;
    }
    run.out.files = run.store.entries.len();
    run.out
}

impl Run<'_> {
    fn go(&mut self, choice: Choice) -> End {
        let (files, unread) = match self.look(choice) {
            Ok(all) => all,
            Err(end) => return end,
        };
        self.see_what_lies_there();
        if self.stop.is_set() {
            return End::Stopped;
        }
        let places = self.places(&files);
        let here: HashSet<&Path> = files.iter().map(|f| f.path.as_path()).collect();
        // Something under a folder that could not be read may well be there still.
        let missing = |p: &Path| !here.contains(p) && !unread.iter().any(|u| p.starts_with(u));
        let gone: Vec<PathBuf> = self.store.entries.keys().filter(|p| missing(p)).cloned().collect();
        let mut moved: HashMap<(u64, i64), Vec<PathBuf>> = HashMap::new();
        for p in &gone {
            let e = &self.store.entries[p];
            if matches!(e.kept, Kept::File(_)) && e.size > 0 {
                moved.entry((e.size, e.modified)).or_default().push(p.clone());
            }
        }
        let todo: Vec<(&Found, &PathBuf)> = files.iter().zip(&places).filter(|(f, at)| !self.is_kept(f, at)).collect();
        self.total = todo.iter().map(|(f, _)| f.identity.size).sum();
        (self.tell)(Progress::Copying(0, self.total));
        for (f, at) in todo {
            if self.stop.is_set() {
                return End::Stopped;
            }
            let from = moved.get_mut(&(f.identity.size, f.identity.modified)).and_then(Vec::pop);
            if let Some(from) = from
                && self.follow(f, at, &from)
            {
                continue;
            }
            if let Err(end) = self.take(f, at) {
                return end;
            }
        }
        for path in gone {
            if self.stop.is_set() {
                return End::Stopped;
            }
            // It may have followed its file to a new name.
            if self.store.entries.contains_key(&path) {
                match self.store.retire(&path, &self.day) {
                    Ok(()) => self.out.retired += 1,
                    Err(e) => {
                        if let Some(end) = self.trouble(e) {
                            return end;
                        }
                    }
                }
            }
        }
        match self.store.complete(self.now) {
            Ok(()) => End::Done,
            Err(Errno::NOSPC | Errno::DQUOT) => End::Full(SPARE),
            Err(_) => End::Gone,
        }
    }

    /// Finds everything that is to be kept.
    fn look(&mut self, choice: Choice) -> Result<(Vec<Found>, Vec<PathBuf>), End> {
        let (mut files, mut unread, mut seen) = (Vec::new(), Vec::new(), 0);
        let store = (self.store.disk.device(), self.store.disk.path().to_owned());
        let home = self.home.path().to_owned();
        self.home.walk(
            Path::new(""),
            self.stop,
            // A backup of the backup would never end.
            |f| is_taken(&f.path, choice) && !(f.identity.device == store.0 && home.join(&f.path) == store.1),
            |f| {
                let taken = is_taken(&f.path, choice);
                if taken && matches!(f.kind, Kind::File | Kind::Link) {
                    files.push(f.clone());
                    seen += 1;
                    if seen % 1000 == 0 {
                        (self.tell)(Progress::Looking(seen));
                    }
                }
            },
            |p, _| unread.push(p.to_owned()),
        );
        if self.stop.is_set() {
            return Err(End::Stopped);
        }
        if unread.iter().any(|p| p.as_os_str().is_empty()) {
            return Err(End::NoHome);
        }
        (self.tell)(Progress::Looking(seen));
        self.out.skipped.extend(unread.iter().map(|p| (p.clone(), Why::Unreadable)));
        Ok((files, unread))
    }

    fn see_what_lies_there(&mut self) {
        let files = self.store.files();
        let lying = &mut self.lying;
        self.store.disk.walk(
            &files,
            self.stop,
            |_| true,
            |f| {
                if f.kind != Kind::Folder && let Ok(p) = f.path.strip_prefix(&files) {
                    lying.insert(p.to_owned(), f.identity.size);
                }
            },
            |_, _| {},
        );
    }

    /// Decides under which name each file is kept. Two names that only differ in small and large letters
    /// are one name for many disks, so one of them gets a number.
    fn places(&self, files: &[Found]) -> Vec<PathBuf> {
        let mut taken: HashSet<String> = HashSet::new();
        for f in files {
            for above in f.path.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()) {
                if !taken.insert(names::key(&names::stored(above))) {
                    break;
                }
            }
        }
        // First those that have a place already, so that they keep it.
        let mut places: Vec<Option<PathBuf>> = files
            .iter()
            .map(|f| {
                let at = &self.store.entries.get(&f.path)?.stored;
                taken.insert(names::key(at)).then(|| at.clone())
            })
            .collect();
        for (f, at) in files.iter().zip(&mut places) {
            if at.is_none() {
                let plain = names::stored(&f.path);
                let free = (1..).map(|n| names::beside(&plain, n)).find(|p| taken.insert(names::key(p)));
                *at = free;
            }
        }
        places.into_iter().map(Option::unwrap_or_default).collect()
    }

    /// Whether the backup has this file just as it is.
    fn is_kept(&self, f: &Found, at: &Path) -> bool {
        let Some(e) = self.store.entries.get(&f.path) else { return false };
        match (&e.kept, f.kind) {
            (Kept::File(_), Kind::File) => {
                (e.size, e.modified, e.stored.as_path()) == (f.identity.size, f.identity.modified, at)
                    && self.lying.get(at) == Some(&e.size)
            }
            (Kept::Link(to), Kind::Link) => self.link(f).as_ref() == Some(to),
            _ => false,
        }
    }

    fn link(&self, f: &Found) -> Option<PathBuf> {
        let (folder, name) = self.home.parent(&f.path).ok()?;
        let to = readlinkat(&folder, name, Vec::new()).ok()?;
        Some(PathBuf::from(std::ffi::OsString::from_vec(to.into_bytes())))
    }

    /// What an error of the disk means for the whole run; `None` when only this file is concerned.
    fn trouble(&self, e: Errno) -> Option<End> {
        match e {
            Errno::NOSPC | Errno::DQUOT => Some(End::Full(SPARE)),
            Errno::FBIG | Errno::NAMETOOLONG | Errno::INVAL | Errno::ILSEQ | Errno::EXIST | Errno::NOTDIR
                if self.store.is_there() =>
            {
                None
            }
            _ if self.store.is_there() => None,
            _ => Some(End::Gone),
        }
    }

    /// A file that got another name only gets another name on the disk, too.
    fn follow(&mut self, f: &Found, at: &Path, from: &Path) -> bool {
        let Some(entry) = self.store.entries.get(from).cloned() else { return false };
        if self.lying.get(&entry.stored) != Some(&entry.size) || self.lying.contains_key(at) {
            return false;
        }
        let same = self.home.read(&f.path).ok().and_then(|file| sum(&file, self.stop, &mut |_| {}).ok());
        if same.map(Kept::File).as_ref() != Some(&entry.kept) {
            return false;
        }
        let files = self.store.files();
        let rename = || {
            let (old, name) = self.store.disk.parent(&files.join(&entry.stored)).map(|(f, n)| (f, n.to_owned()))?;
            let to = self.store.disk.make(&files.join(at.parent().unwrap_or(Path::new(""))), 0o755)?;
            hale_apps_common::files::rename_new(&old, &name, &to, at.file_name().unwrap_or_default())
        };
        if rename().is_err() {
            return false;
        }
        self.done += f.identity.size;
        let now = Entry { stored: at.to_owned(), mode: f.mode & 0o777, ..entry };
        self.store.put(f.path.clone(), now).is_ok() && self.store.forget(from).is_ok()
    }

    /// Copies one file; an error ends the run.
    fn take(&mut self, f: &Found, at: &Path) -> Result<(), End> {
        if f.kind == Kind::Link {
            let Some(to) = self.link(f) else { return Ok(()) };
            let entry = Entry { stored: at.to_owned(), size: 0, modified: f.identity.modified, mode: 0o777, kept: Kept::Link(to) };
            return self.replace(f, |run| run.store.put(f.path.clone(), entry)).map(drop);
        }
        if self.fat && f.identity.size >= 1 << 32 {
            self.skip(f, Why::TooLarge);
            return Ok(());
        }
        self.make_room(f.identity.size)?;
        let before = self.done;
        let mut last = Why::Refused;
        for _ in 0..3 {
            self.done = before;
            match self.copy(f, at) {
                Ok(()) => {
                    self.out.copied += 1;
                    self.out.bytes += f.identity.size;
                    self.unsafe_bytes += f.identity.size;
                    self.unsafe_files += 1;
                    if self.unsafe_bytes > SAFE_BYTES || self.unsafe_files > SAFE_FILES {
                        (self.unsafe_bytes, self.unsafe_files) = (0, 0);
                        self.store.settle().map_err(|e| self.trouble(e).unwrap_or(End::Gone))?;
                    }
                    return Ok(());
                }
                Err(Fault::Stopped) => return Err(End::Stopped),
                Err(Fault::Changed) => last = Why::Changing,
                // Deleted since the look: nothing to keep, and the next run sees that it is gone.
                Err(Fault::Source(Errno::NOENT)) => return Ok(()),
                Err(Fault::Source(_)) => {
                    last = Why::Unreadable;
                    break;
                }
                Err(Fault::Wrong) if self.store.is_there() => last = Why::Refused,
                Err(Fault::Wrong) => return Err(End::Gone),
                Err(Fault::Target(Errno::NOSPC | Errno::DQUOT)) => return Err(End::Full(f.identity.size + SPARE)),
                Err(Fault::Target(e)) => {
                    if let Some(end) = self.trouble(e) {
                        return Err(end);
                    }
                    last = if e == Errno::FBIG { Why::TooLarge } else { Why::Refused };
                    break;
                }
            }
        }
        self.done = before + f.identity.size;
        self.skip(f, last);
        Ok(())
    }

    fn skip(&mut self, f: &Found, why: Why) {
        self.out.skipped.push((f.path.clone(), why));
    }

    fn copy(&mut self, f: &Found, at: &Path) -> Result<(), Fault> {
        let file = self.home.read(&f.path).map_err(Fault::Source)?;
        let is = hale_apps_common::files::found(&file).map_err(Fault::Source)?;
        let whole = self.store.files().join(at);
        // Something that nobody noted lies there, perhaps because the notes were lost. If it is this very
        // file, a note is all it needs.
        let known = self.store.entries.get(&f.path).is_some_and(|e| e.stored == at);
        if !known && self.lying.get(at) == Some(&is.identity.size) && let Ok(there) = self.store.disk.read(&whole) {
            let (a, b) = (sum(&file, self.stop, &mut |_| {})?, sum(&there, self.stop, &mut |_| {})?);
            if a == b {
                let entry = Entry { stored: at.to_owned(), size: is.identity.size, modified: is.identity.modified, mode: is.mode & 0o777, kept: Kept::File(a) };
                return self.store.put(f.path.clone(), entry).map_err(Fault::Target);
            }
        }
        let file = self.home.read(&f.path).map_err(Fault::Source)?;
        self.serial += 1;
        let place = self.store.base.join(".hale/tmp");
        let tmp = self.store.disk.folder(&place).map_err(Fault::Target)?;
        let mut fresh = Fresh::new(&tmp, &format!("{}-{}", std::process::id(), self.serial))?;
        let (done, total, tell) = (&mut self.done, self.total, &mut *self.tell);
        let (content, was) = fresh.fill(&file, self.stop, &mut |n| {
            *done += n;
            tell(Progress::Copying(*done, total.max(*done)));
        })?;
        // Anybody who plugs the disk into another computer has to be able to read it there.
        fresh.dress(was.identity.modified, 0o644);
        self.replace(f, |_| Ok(())).map_err(|_| Fault::Target(Errno::IO))?;
        if self.lying.contains_key(at) && self.store.disk.look(&whole).is_ok() {
            self.store.set_aside(at, &self.day).map_err(Fault::Target)?;
        }
        let above = whole.parent().unwrap_or(Path::new(""));
        let to = self.store.disk.make(above, 0o755).map_err(Fault::Target)?;
        fresh.place(&to, whole.file_name().unwrap_or(OsStr::new(""))).map_err(Fault::Target)?;
        let entry = Entry {
            stored: at.to_owned(),
            size: was.identity.size,
            modified: was.identity.modified,
            mode: was.mode & 0o777,
            kept: Kept::File(content),
        };
        self.lying.insert(at.to_owned(), entry.size);
        self.store.put(f.path.clone(), entry).map_err(Fault::Target)
    }

    /// Keeps the version that was there before, then does `then`.
    fn replace(&mut self, f: &Found, then: impl FnOnce(&mut Self) -> Result<(), Errno>) -> Result<(), End> {
        let done = if let Some(old) = self.store.entries.get(&f.path) {
            self.lying.remove(&old.stored);
            self.store.retire(&f.path, &self.day).map(|()| self.out.retired += 1)
        } else {
            Ok(())
        };
        done.and_then(|()| then(self)).map_err(|e| self.trouble(e).unwrap_or(End::Gone))
    }

    /// Makes sure that a file fits. The oldest versions go first when it does not, but none that is young.
    fn make_room(&mut self, size: u64) -> Result<(), End> {
        loop {
            let free = self.store.room().map_err(|_| End::Gone)?.1;
            if free >= size + SPARE.min(size / 8 + (4 << 20)) {
                return Ok(());
            }
            let young = day_name(self.now - YOUNG);
            let Some(day) = self.store.days().pop().filter(|d| *d < young) else {
                return Err(End::Full((size + SPARE).saturating_sub(free)));
            };
            self.store.drop_day(&day).map_err(|_| End::Gone)?;
            self.out.dropped += 1;
        }
    }
}

/// Reads everything on the disk again. Tells what is damaged, and forgets it, so that the next run copies
/// it once more.
pub fn check(store: &mut Store, stop: &Stop, tell: &mut dyn FnMut(Progress)) -> Result<Vec<PathBuf>, End> {
    let total = store.entries.values().map(|e| e.size).sum();
    let (mut done, mut bad) = (0, Vec::new());
    for (path, e) in store.entries.clone() {
        let Kept::File(right) = &e.kept else { continue };
        let is = store.disk.read(&store.files().join(&e.stored)).map_err(Fault::Source).and_then(|f| {
            sum(&f, stop, &mut |n| {
                done += n;
                tell(Progress::Copying(done, total));
            })
        });
        match is {
            Ok(is) if is == *right => {}
            Err(Fault::Stopped) => return Err(End::Stopped),
            _ if !store.is_there() => return Err(End::Gone),
            _ => {
                let day = day_name(hale_apps_common::time::now());
                let _ = store.set_aside(&e.stored, &day);
                store.forget(&path).map_err(|_| End::Gone)?;
                bad.push(path);
            }
        }
    }
    store.save().map_err(|_| End::Gone)?;
    Ok(bad)
}
