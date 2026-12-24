//! Work on the files of a person that cannot be led astray: every path is opened from a folder that is
//! held open, links are never followed, and nothing that is there already is ever replaced by accident.

use crate::stop::Stop;
use rustix::{
    fs::{
        AtFlags, Dir, FileType, Mode, OFlags, RenameFlags, ResolveFlags, Stat, chmodat, fstat, mkdirat, openat,
        openat2, renameat, renameat_with, statat, unlinkat,
    },
    io::Errno,
};
use std::{
    ffi::{OsStr, OsString},
    fs::File,
    os::{
        fd::{AsFd, OwnedFd},
        unix::ffi::OsStrExt,
    },
    path::{Component, Path, PathBuf},
};

/// What something in a folder is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// An ordinary file.
    File,
    /// A folder.
    Folder,
    /// A link to somewhere else.
    Link,
    /// A socket, a device: nothing that can be kept.
    Other,
}

/// What tells one file from another, and from itself after a change.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Identity {
    /// The device.
    pub device: u64,
    /// The number of the file there.
    pub number: u64,
    /// The size in bytes.
    pub size: u64,
    /// When the content changed, in nanoseconds since 1970.
    pub modified: i64,
    /// When anything about it changed. Nobody can set this one.
    pub changed: i64,
}

/// Something in a folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Found {
    /// The way from the root.
    pub path: PathBuf,
    /// What it is.
    pub kind: Kind,
    /// Which one it is.
    pub identity: Identity,
    /// The room it takes on the disk.
    pub room: u64,
    /// How many names it has.
    pub names: u64,
    /// The rights.
    pub mode: u32,
}

/// A folder that everything else is reached from.
#[derive(Debug)]
pub struct Root {
    folder: OwnedFd,
    path: PathBuf,
    device: u64,
}

const FOLDER: OFlags = OFlags::RDONLY.union(OFlags::DIRECTORY).union(OFlags::CLOEXEC);
const INSIDE: ResolveFlags = ResolveFlags::BENEATH.union(ResolveFlags::NO_SYMLINKS).union(ResolveFlags::NO_MAGICLINKS);

/// Whether a path from outside only leads further down.
pub fn is_plain(path: &Path) -> bool {
    !path.as_os_str().is_empty()
        && !path.as_os_str().as_bytes().contains(&0)
        && path.components().all(|c| matches!(c, Component::Normal(_)))
        && !path.is_absolute()
}

fn read(path: PathBuf, s: &Stat) -> Found {
    let nanos = |seconds: i64, rest: i64| seconds.saturating_mul(1_000_000_000).saturating_add(rest);
    let kind = match FileType::from_raw_mode(s.st_mode) {
        FileType::RegularFile => Kind::File,
        FileType::Directory => Kind::Folder,
        FileType::Symlink => Kind::Link,
        _ => Kind::Other,
    };
    #[allow(clippy::unnecessary_cast)] // the widths differ between processors
    let identity = Identity {
        device: s.st_dev as u64,
        number: s.st_ino as u64,
        size: u64::try_from(s.st_size).unwrap_or(0),
        modified: nanos(s.st_mtime as i64, s.st_mtime_nsec as i64),
        changed: nanos(s.st_ctime as i64, s.st_ctime_nsec as i64),
    };
    #[allow(clippy::unnecessary_cast)]
    Found {
        path,
        kind,
        identity,
        room: u64::try_from(s.st_blocks).unwrap_or(0) * 512,
        names: s.st_nlink as u64,
        mode: s.st_mode as u32 & 0o7777,
    }
}

/// What an open file is right now.
pub fn found(file: impl AsFd) -> Result<Found, Errno> {
    fstat(file).map(|s| read(PathBuf::new(), &s))
}

impl Root {
    /// Opens a folder. Links on the way to it are followed once, here, and never again.
    pub fn open(path: &Path) -> Result<Self, Errno> {
        let path = std::fs::canonicalize(path).map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::NOENT))?;
        let folder = rustix::fs::open(&path, FOLDER | OFlags::NOFOLLOW, Mode::empty())?;
        #[allow(clippy::unnecessary_cast)]
        let device = fstat(&folder)?.st_dev as u64;
        Ok(Self { folder, path, device })
    }

    /// Where it is.
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The device it is on.
    pub fn device(&self) -> u64 {
        self.device
    }

    /// The folder itself.
    pub fn as_folder(&self) -> &OwnedFd {
        &self.folder
    }

    /// Opens a folder below. The empty path is the root itself.
    pub fn folder(&self, path: &Path) -> Result<OwnedFd, Errno> {
        let path = if path.as_os_str().is_empty() { Path::new(".") } else { path };
        openat2(&self.folder, path, FOLDER | OFlags::NOFOLLOW, Mode::empty(), INSIDE)
    }

    /// Opens an ordinary file for reading.
    pub fn read(&self, path: &Path) -> Result<File, Errno> {
        // Without NONBLOCK, somebody's named pipe would hold everything up.
        let flags = OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::NOCTTY;
        let file = openat2(&self.folder, path, flags, Mode::empty(), INSIDE)?;
        if found(&file)?.kind != Kind::File {
            return Err(Errno::INVAL);
        }
        Ok(File::from(file))
    }

    /// The folder something is in, and its name there.
    pub fn parent<'p>(&self, path: &'p Path) -> Result<(OwnedFd, &'p OsStr), Errno> {
        if !is_plain(path) {
            return Err(Errno::INVAL);
        }
        let name = path.file_name().ok_or(Errno::INVAL)?;
        Ok((self.folder(path.parent().unwrap_or(Path::new("")))?, name))
    }

    /// What is there.
    pub fn look(&self, path: &Path) -> Result<Found, Errno> {
        let (folder, name) = self.parent(path)?;
        statat(&folder, name, AtFlags::SYMLINK_NOFOLLOW).map(|s| read(path.to_owned(), &s))
    }

    /// Makes a folder and those above it, and opens it.
    pub fn make(&self, path: &Path, mode: u32) -> Result<OwnedFd, Errno> {
        if path.as_os_str().is_empty() {
            return self.folder(path);
        }
        match self.folder(path) {
            Err(Errno::NOENT) => {}
            done => return done,
        }
        if !is_plain(path) {
            return Err(Errno::INVAL);
        }
        let mut at = self.folder(Path::new(""))?;
        for part in path.components() {
            match mkdirat(&at, part.as_os_str(), Mode::from_raw_mode(mode)) {
                Ok(()) | Err(Errno::EXIST) => {}
                Err(e) => return Err(e),
            }
            at = openat(&at, part.as_os_str(), FOLDER | OFlags::NOFOLLOW, Mode::empty())?;
        }
        Ok(at)
    }

    /// Everything in a folder, in the order of the names.
    pub fn list(&self, path: &Path) -> Result<Vec<Found>, Errno> {
        let folder = self.folder(path)?;
        let mut all = Vec::new();
        for name in names(&folder)? {
            match statat(&folder, &name, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(s) => all.push(read(path.join(&name), &s)),
                // It has just gone.
                Err(Errno::NOENT) => {}
                Err(e) => return Err(e),
            }
        }
        all.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(all)
    }

    /// Goes through everything below a folder, without following links and without leaving the device.
    /// `enter` decides about folders before they are opened, `visit` gets everything, and `fail` hears
    /// what could not be read.
    pub fn walk(
        &self,
        start: &Path,
        stop: &Stop,
        mut enter: impl FnMut(&Found) -> bool,
        mut visit: impl FnMut(&Found),
        mut fail: impl FnMut(&Path, Errno),
    ) {
        let mut waiting = vec![start.to_owned()];
        while let Some(path) = waiting.pop() {
            if stop.is_set() {
                return;
            }
            let all = match self.list(&path) {
                Ok(all) => all,
                // It went away while we were busy with something else.
                Err(Errno::NOENT) if path != start => continue,
                Err(e) => {
                    fail(&path, e);
                    continue;
                }
            };
            for one in all.into_iter().rev() {
                visit(&one);
                if one.kind == Kind::Folder && one.identity.device == self.device && enter(&one) {
                    waiting.push(one.path);
                }
            }
        }
    }
}

/// The names in an open folder.
pub fn names(folder: &OwnedFd) -> Result<Vec<OsString>, Errno> {
    let mut all = Vec::new();
    for entry in Dir::read_from(folder)? {
        let entry = entry?;
        let name = OsStr::from_bytes(entry.file_name().to_bytes());
        if name != "." && name != ".." {
            all.push(name.to_owned());
        }
    }
    Ok(all)
}

/// Deletes one thing. Folders inside are brought up to the first level one after the other: that way
/// no depth is too deep. Links are deleted, never followed, and other disks are left alone.
pub fn delete(files: &OwnedFd, name: &OsStr, stop: &Stop) -> Result<(), Errno> {
    #[allow(clippy::unnecessary_cast)]
    let device = fstat(files)?.st_dev as u64;
    let mut waiting = vec![name.to_owned()];
    let mut n = 0u64;
    let mut wrong = None;
    while let Some(top) = waiting.pop() {
        if stop.is_set() {
            return Err(Errno::INTR);
        }
        let s = match statat(files, &top, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(s) => s,
            Err(Errno::NOENT) => continue,
            Err(e) => return Err(e),
        };
        if FileType::from_raw_mode(s.st_mode) != FileType::Directory {
            unlinkat(files, &top, AtFlags::empty())?;
            continue;
        }
        #[allow(clippy::unnecessary_cast)]
        if s.st_dev as u64 != device {
            return Err(Errno::XDEV);
        }
        let folder = open_own(files, &top, s.st_mode)?;
        for child in names(&folder)? {
            let s = match statat(&folder, &child, AtFlags::SYMLINK_NOFOLLOW) {
                Ok(s) => s,
                Err(Errno::NOENT) => continue,
                Err(e) => return Err(e),
            };
            let done = if FileType::from_raw_mode(s.st_mode) == FileType::Directory {
                lift(&folder, &child, s.st_mode, files, &mut n).map(|to| waiting.extend(to))
            } else {
                unlinkat(&folder, &child, AtFlags::empty())
            };
            if let Err(e) = done {
                wrong = Some(e);
            }
        }
        if let Err(e) = unlinkat(files, &top, AtFlags::REMOVEDIR) {
            wrong = wrong.or(Some(e));
        }
    }
    wrong.map_or(Ok(()), Err)
}

/// Opens a folder; one that its owner may not change is made changeable first.
fn open_own(at: &OwnedFd, name: &OsStr, mode: u32) -> Result<OwnedFd, Errno> {
    if mode & 0o700 != 0o700 {
        chmodat(at, name, Mode::RWXU, AtFlags::empty())?;
    }
    let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
    openat(at, name, flags, Mode::empty())
}

/// Deletes a folder if it is empty, and otherwise brings it up. Tells its new name then.
fn lift(from: impl AsFd, child: &OsStr, mode: u32, to: &OwnedFd, n: &mut u64) -> Result<Option<OsString>, Errno> {
    if unlinkat(&from, child, AtFlags::REMOVEDIR).is_ok() {
        return Ok(None);
    }
    if mode & 0o700 != 0o700 {
        chmodat(&from, child, Mode::RWXU, AtFlags::empty())?;
    }
    loop {
        *n += 1;
        let name = OsString::from(format!(".hale-deleting-{}-{n}", std::process::id()));
        if matches!(statat(to, &name, AtFlags::SYMLINK_NOFOLLOW), Err(Errno::NOENT)) {
            renameat(&from, child, to, &name)?;
            return Ok(Some(name));
        }
    }
}

/// Gives something a new name and place, but never the one of something else: that is an error.
pub fn rename_new(from: impl AsFd, old: &OsStr, to: impl AsFd, new: &OsStr) -> Result<(), Errno> {
    match renameat_with(&from, old, &to, new, RenameFlags::NOREPLACE) {
        // Some file systems of other computers do not know how to look and rename in one go.
        Err(Errno::INVAL | Errno::NOSYS | Errno::OPNOTSUPP) => match statat(&to, new, AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => renameat(from, old, to, new),
            Ok(_) => Err(Errno::EXIST),
            Err(e) => Err(e),
        },
        other => other,
    }
}

/// A name that is free in a folder: `Tez.pdf`, then `Tez (2).pdf`.
pub fn numbered(name: &OsStr, n: u32) -> OsString {
    if n <= 1 {
        return name.to_owned();
    }
    let path = Path::new(name);
    let (stem, end) = match (path.file_stem(), path.extension()) {
        (Some(stem), Some(end)) if end.len() <= 12 => (stem, Some(end)),
        _ => (name, None),
    };
    let mark = format!(" ({n})");
    let room = 255usize.saturating_sub(mark.len() + end.map_or(0, |e| e.len() + 1));
    let mut all = OsString::from(cut(stem, room));
    all.push(mark);
    if let Some(end) = end {
        all.push(".");
        all.push(end);
    }
    all
}

/// The beginning of a name, at most so many bytes, and never half a letter.
pub fn cut(name: &OsStr, most: usize) -> &OsStr {
    let bytes = name.as_bytes();
    if bytes.len() <= most {
        return name;
    }
    let mut end = most;
    while end > 0 && bytes[end] & 0xC0 == 0x80 {
        end -= 1;
    }
    OsStr::from_bytes(&bytes[..end])
}

/// The size of a disk and what is free on it for this person.
pub fn room(folder: impl AsFd) -> Result<(u64, u64), Errno> {
    let s = rustix::fs::fstatvfs(folder)?;
    Ok((s.f_blocks.saturating_mul(s.f_frsize), s.f_bavail.saturating_mul(s.f_frsize)))
}

/// Takes a lock that ends with this program. `false` when another one has it.
pub fn lock(file: &File) -> Result<bool, Errno> {
    match rustix::fs::flock(file, rustix::fs::FlockOperation::NonBlockingLockExclusive) {
        Ok(()) => Ok(true),
        Err(Errno::WOULDBLOCK) => Ok(false),
        Err(e) => Err(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{fs, os::unix::fs::symlink};

    fn place(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("hale-files-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn links_never_lead_out() {
        let dir = place("links");
        fs::create_dir_all(dir.join("home/a")).unwrap();
        fs::write(dir.join("secret"), "x").unwrap();
        symlink("../secret", dir.join("home/file")).unwrap();
        symlink("..", dir.join("home/up")).unwrap();
        symlink("a", dir.join("home/inside")).unwrap();
        let root = Root::open(&dir.join("home")).unwrap();
        for bad in ["file", "up/secret", "../secret", "inside/x", "/etc/passwd", "a/../../secret"] {
            assert!(root.read(Path::new(bad)).is_err(), "{bad}");
        }
        assert!(root.folder(Path::new("up")).is_err());
        assert!(root.make(Path::new("up/new"), 0o755).is_err());
        assert!(!dir.join("new").exists());
        assert_eq!(root.look(Path::new("up")).unwrap().kind, Kind::Link);
        let mut seen = Vec::new();
        root.walk(Path::new(""), &Stop::default(), |_| true, |f| seen.push(f.path.clone()), |p, e| panic!("{p:?} {e}"));
        seen.sort();
        assert_eq!(seen, ["a", "file", "inside", "up"].map(PathBuf::from));
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_pipe_does_not_hold_anything_up() {
        let dir = place("pipe");
        rustix::fs::mkfifoat(rustix::fs::CWD, dir.join("pipe"), Mode::from_raw_mode(0o600)).unwrap();
        let root = Root::open(&dir).unwrap();
        assert_eq!(root.read(Path::new("pipe")).unwrap_err(), Errno::INVAL);
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn nothing_is_replaced() {
        let dir = place("rename");
        fs::write(dir.join("a"), "a").unwrap();
        fs::write(dir.join("b"), "b").unwrap();
        let root = Root::open(&dir).unwrap();
        let rename = |from: &str, to: &str| rename_new(&root.folder, OsStr::new(from), &root.folder, OsStr::new(to));
        assert_eq!(rename("a", "b"), Err(Errno::EXIST));
        assert_eq!(rename("a", "c"), Ok(()));
        assert_eq!(fs::read_to_string(dir.join("b")).unwrap(), "b");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn names_are_numbered_and_never_too_long() {
        let n = |s: &str, n| numbered(OsStr::new(s), n).into_string().unwrap();
        assert_eq!(n("Tez.pdf", 1), "Tez.pdf");
        assert_eq!(n("Tez.pdf", 2), "Tez (2).pdf");
        assert_eq!(n("klasör", 3), "klasör (3)");
        assert_eq!(n(".profil", 2), ".profil (2)");
        let long = n(&format!("{}.jpg", "ş".repeat(125)), 12);
        assert!(long.len() <= 255 && long.ends_with("ş (12).jpg"), "{long}");
        assert_eq!(cut(OsStr::new("aşk"), 2), "a");
    }

    #[test]
    fn deep_trees_are_walked_to_the_end() {
        let dir = place("deep");
        let root = Root::open(&dir).unwrap();
        // Longer than a path may be in one piece.
        let mut at = root.folder(Path::new("")).unwrap();
        for _ in 0..1200 {
            mkdirat(&at, "ddddd", Mode::from_raw_mode(0o700)).unwrap();
            at = openat(&at, "ddddd", FOLDER, Mode::empty()).unwrap();
        }
        let (mut seen, mut failed) = (0, 0);
        root.walk(Path::new(""), &Stop::default(), |_| true, |_| seen += 1, |_, _| failed += 1);
        assert!(seen > 600, "{seen}");
        assert_eq!(failed, 1, "what is too deep is told, once");
        // The standard library holds a file open for every level, and a person's programs may have 1024 of them.
        delete(&root.folder, OsStr::new("ddddd"), &Stop::default()).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
