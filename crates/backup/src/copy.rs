//! Copies one file and makes sure that it arrived.

use hale_apps_common::{
    files::{Found, found, rename_new},
    stop::Stop,
};
use rustix::{
    fs::{Advice, AtFlags, Mode, OFlags, Timespec, Timestamps, fadvise, fchmod, futimens, openat, unlinkat},
    io::Errno,
};
use std::{
    ffi::OsStr,
    fs::File,
    io::{self, Read, Write},
    os::fd::OwnedFd,
};

/// Why a file was not copied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fault {
    /// It could not be read.
    Source(Errno),
    /// It changed while it was copied.
    Changed,
    /// It could not be written.
    Target(Errno),
    /// What was read back is not what was written.
    Wrong,
    /// Somebody stopped it.
    Stopped,
}

const PIECE: usize = 1 << 20;

fn errno(e: &io::Error) -> Errno {
    Errno::from_io_error(e).unwrap_or(Errno::IO)
}

/// The sum of a file's content.
pub fn sum(mut file: &File, stop: &Stop, tell: &mut dyn FnMut(u64)) -> Result<String, Fault> {
    let mut sum = blake3::Hasher::new();
    let mut piece = vec![0; PIECE];
    loop {
        if stop.is_set() {
            return Err(Fault::Stopped);
        }
        match file.read(&mut piece) {
            Ok(0) => return Ok(sum.finalize().to_hex().to_string()),
            Ok(n) => {
                sum.update(&piece[..n]);
                tell(n as u64);
            }
            Err(e) if e.kind() == io::ErrorKind::Interrupted => {}
            Err(e) => return Err(Fault::Source(errno(&e))),
        }
    }
}

/// A new file in a folder that disappears again unless it is given its place.
pub struct Fresh<'a> {
    folder: &'a OwnedFd,
    name: String,
    file: File,
    placed: bool,
}

impl<'a> Fresh<'a> {
    /// Makes it.
    pub fn new(folder: &'a OwnedFd, name: &str) -> Result<Self, Fault> {
        let flags = OFlags::RDWR | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let file = openat(folder, name, flags, Mode::from_raw_mode(0o600)).map_err(Fault::Target)?;
        Ok(Self { folder, name: name.into(), file: file.into(), placed: false })
    }

    /// Fills it from a file, and reads it back from the disk. Tells the sum, and what the file was.
    pub fn fill(&mut self, from: &File, stop: &Stop, tell: &mut dyn FnMut(u64)) -> Result<(String, Found), Fault> {
        let before = found(from).map_err(Fault::Source)?;
        let mut sum_of = blake3::Hasher::new();
        let mut piece = vec![0; PIECE];
        let mut size = 0;
        loop {
            if stop.is_set() {
                return Err(Fault::Stopped);
            }
            let n = match (&mut &*from).read(&mut piece) {
                Ok(0) => break,
                Ok(n) => n,
                Err(e) if e.kind() == io::ErrorKind::Interrupted => continue,
                Err(e) => return Err(Fault::Source(errno(&e))),
            };
            sum_of.update(&piece[..n]);
            self.file.write_all(&piece[..n]).map_err(|e| Fault::Target(errno(&e)))?;
            size += n as u64;
            tell(n as u64);
        }
        let after = found(from).map_err(Fault::Source)?;
        if after.identity != before.identity || size != before.identity.size {
            return Err(Fault::Changed);
        }
        self.file.sync_all().map_err(|e| Fault::Target(errno(&e)))?;
        // Without this the check would read from the memory of the computer and not from the disk.
        let _ = fadvise(&self.file, 0, None, Advice::DontNeed);
        let mut back = &self.file;
        io::Seek::rewind(&mut back).map_err(|e| Fault::Target(errno(&e)))?;
        let sum_of = sum_of.finalize().to_hex().to_string();
        match sum(&self.file, stop, &mut |_| {}) {
            Ok(same) if same == sum_of => Ok((sum_of, before)),
            Ok(_) => Err(Fault::Wrong),
            Err(Fault::Source(e)) => Err(Fault::Target(e)),
            Err(other) => Err(other),
        }
    }

    /// Sets the time of the last change and the rights. Disks of other computers may not know them.
    pub fn dress(&self, modified: i64, mode: u32) {
        let time =
            Timespec { tv_sec: modified.div_euclid(1_000_000_000), tv_nsec: modified.rem_euclid(1_000_000_000) as _ };
        let _ = fchmod(&self.file, Mode::from_raw_mode(mode & 0o777));
        let _ = futimens(&self.file, &Timestamps { last_access: time, last_modification: time });
    }

    /// Gives it its place, if that is free.
    pub fn place(&mut self, to: &OwnedFd, name: &OsStr) -> Result<(), Errno> {
        rename_new(self.folder, OsStr::new(&self.name), to, name)?;
        self.placed = true;
        Ok(())
    }
}

impl Drop for Fresh<'_> {
    fn drop(&mut self) {
        if !self.placed {
            let _ = unlinkat(self.folder, &self.name, AtFlags::empty());
        }
    }
}
