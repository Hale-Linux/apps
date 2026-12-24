//! The trash of the desktop, as every file manager knows it (the trash specification of freedesktop.org).
//!
//! A file is moved, never copied and deleted. Before that it is compared with what the person saw, and
//! afterwards with what arrived. Only the trash itself is ever deleted for good.

use crate::scan::{TRASH, Thing, inside};
use hale_apps_common::{
    files::{Kind, Root, delete, numbered, rename_new, room},
    portal::escaped,
    stop::Stop,
    time::Moment,
};
use rustix::{
    fs::{AtFlags, Mode, OFlags, openat, statat, unlinkat},
    io::Errno,
};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    io::Write,
    os::fd::OwnedFd,
    path::{Path, PathBuf},
};

/// Why something was left where it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    /// It is not what it was when the person looked at it.
    Changed,
    /// It is no longer there.
    Gone,
    /// Not even the note about where it was fits on the disk.
    Full,
    /// The system did not allow it.
    NotAllowed,
    /// Where it was, there is something else now.
    Taken,
    /// Anything else.
    Failed(i32),
}

impl From<Errno> for Why {
    fn from(e: Errno) -> Self {
        match e {
            Errno::NOENT => Why::Gone,
            Errno::NOSPC | Errno::DQUOT => Why::Full,
            Errno::ACCESS | Errno::PERM | Errno::ROFS => Why::NotAllowed,
            Errno::EXIST => Why::Taken,
            other => Why::Failed(other.raw_os_error()),
        }
    }
}

/// Something in the trash, with the way back.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thrown {
    /// Its name in the trash.
    pub name: OsString,
    /// Where it was, from the home folder.
    pub path: PathBuf,
    /// The room it takes.
    pub room: u64,
}

struct Trash {
    files: OwnedFd,
    notes: OwnedFd,
}

fn open(home: &Root) -> Result<Trash, Errno> {
    let place = Path::new(TRASH);
    Ok(Trash { files: home.make(&place.join("files"), 0o700)?, notes: home.make(&place.join("info"), 0o700)? })
}

fn note_of(name: &OsStr) -> OsString {
    let mut note = name.to_owned();
    note.push(".trashinfo");
    note
}

/// Moves something to the trash.
pub fn throw(home: &Root, thing: &Thing, now: i64) -> Result<Thrown, Why> {
    match try_throw(home, thing, now) {
        // Small pictures of files are made again when somebody needs them. On a disk without a single
        // free block they make room for the note.
        Err(Why::Full) if forget_thumbnails(home) => try_throw(home, thing, now),
        other => other,
    }
}

fn try_throw(home: &Root, thing: &Thing, now: i64) -> Result<Thrown, Why> {
    let is = home.look(&thing.path)?;
    if is.identity != thing.identity || is.identity.device != home.device() {
        return Err(Why::Changed);
    }
    match (is.kind, thing.inside) {
        (Kind::File, None) => {}
        (Kind::Folder, Some(was)) if inside(home, &thing.path, &Stop::default())?.0 == was => {}
        _ => return Err(Why::Changed),
    }
    let (from, old) = home.parent(&thing.path)?;
    let trash = open(home)?;
    let at = Moment::of(now);
    let text = format!(
        "[Trash Info]\nPath={}\nDeletionDate={:04}-{:02}-{:02}T{:02}:{:02}:{:02}\n",
        escaped(&home.path().join(&thing.path)),
        at.year,
        at.month,
        at.day,
        at.hour,
        at.minute,
        at.second
    );
    for n in 1..10_000 {
        let name = short(&numbered(old, n));
        let note = note_of(&name);
        let new = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let mut file = match openat(&trash.notes, &note, new, Mode::from_raw_mode(0o600)) {
            Ok(file) => File::from(file),
            Err(Errno::EXIST) => continue,
            Err(e) => return Err(e.into()),
        };
        let forget = || {
            let _ = unlinkat(&trash.notes, &note, AtFlags::empty());
        };
        let written = file.write_all(text.as_bytes()).and_then(|()| file.sync_all());
        if let Err(e) = written {
            forget();
            return Err(Errno::from_io_error(&e).unwrap_or(Errno::IO).into());
        }
        match rename_new(&from, old, &trash.files, &name) {
            Ok(()) => {}
            Err(Errno::EXIST) => {
                forget();
                continue;
            }
            Err(e) => {
                forget();
                return Err(e.into());
            }
        }
        // Between the look and the move somebody may have put something else there.
        #[allow(clippy::unnecessary_cast)]
        let arrived = statat(&trash.files, &name, AtFlags::SYMLINK_NOFOLLOW)
            .is_ok_and(|s| (s.st_dev as u64, s.st_ino as u64) == (is.identity.device, is.identity.number));
        if !arrived && rename_new(&trash.files, &name, &from, old).is_ok() {
            forget();
            return Err(Why::Changed);
        }
        return Ok(Thrown { name, path: thing.path.clone(), room: thing.room });
    }
    Err(Why::Taken)
}

/// Leaves room for the end of the name of the note.
fn short(name: &OsStr) -> OsString {
    const MOST: usize = 255 - ".trashinfo".len();
    if name.len() <= MOST {
        return name.to_owned();
    }
    let path = Path::new(name);
    match path.extension().filter(|e| e.len() <= 12) {
        Some(end) => {
            let stem = path.file_stem().unwrap_or(name);
            let mut all = hale_apps_common::files::cut(stem, MOST - end.len() - 1).to_owned();
            all.push(".");
            all.push(end);
            all
        }
        None => hale_apps_common::files::cut(name, MOST).to_owned(),
    }
}

/// Brings something back from the trash to where it was.
pub fn bring_back(home: &Root, thrown: &Thrown) -> Result<(), Why> {
    let trash = open(home)?;
    let above = thrown.path.parent().unwrap_or(Path::new(""));
    let to = home.make(above, 0o755)?;
    let name = thrown.path.file_name().ok_or(Why::Gone)?;
    rename_new(&trash.files, &thrown.name, &to, name)?;
    let _ = unlinkat(&trash.notes, note_of(&thrown.name), AtFlags::empty());
    Ok(())
}

/// What lies in the trash.
pub fn content(home: &Root) -> Vec<OsString> {
    home.list(&Path::new(TRASH).join("files"))
        .map(|all| all.into_iter().filter_map(|f| f.path.file_name().map(OsStr::to_owned)).collect())
        .unwrap_or_default()
}

/// What came of emptying the trash.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Emptied {
    /// How many things are gone.
    pub gone: usize,
    /// How many could not be deleted, or not completely.
    pub stayed: usize,
    /// How much more room there is.
    pub freed: u64,
}

/// Deletes these things in the trash for good, and nothing that came later.
pub fn empty(home: &Root, all: &[OsString], stop: &Stop, tell: &mut dyn FnMut(usize)) -> Result<Emptied, Why> {
    let trash = open(home)?;
    let before = room(home.as_folder())?.1;
    let mut done = Emptied::default();
    for (i, name) in all.iter().enumerate() {
        if stop.is_set() {
            break;
        }
        match delete(&trash.files, name, stop) {
            Ok(()) => {
                let _ = unlinkat(&trash.notes, note_of(name), AtFlags::empty());
                done.gone += 1;
            }
            Err(e) => {
                eprintln!("hale-space: something in the trash stays: {e}");
                done.stayed += 1;
            }
        }
        tell(i + 1);
    }
    // KDE keeps the sizes of folders in the trash here and makes it again.
    if let Ok(place) = home.folder(Path::new(TRASH)) {
        let _ = unlinkat(&place, "directorysizes", AtFlags::empty());
    }
    let _ = rustix::fs::syncfs(home.as_folder());
    done.freed = room(home.as_folder())?.1.saturating_sub(before);
    Ok(done)
}

/// Deletes the small pictures that file managers keep. Tells whether there were any.
fn forget_thumbnails(home: &Root) -> bool {
    let mut any = false;
    for size in ["normal", "large", "x-large", "xx-large"] {
        let place = Path::new(".cache/thumbnails").join(size);
        let Ok(folder) = home.folder(&place) else { continue };
        for f in home.list(&place).unwrap_or_default() {
            if f.kind == Kind::File && f.path.extension().is_some_and(|e| e == "png") {
                any |= f.path.file_name().is_some_and(|n| unlinkat(&folder, n, AtFlags::empty()).is_ok());
            }
        }
    }
    any
}
