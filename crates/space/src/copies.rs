//! Files with the same content.
//!
//! One of them is always kept, and it is checked once more before the others go.

use crate::scan::{Seen, Thing};
use hale_apps_common::{
    files::{Found, Root, found},
    stop::Stop,
};
use std::{
    collections::HashMap,
    ffi::OsStr,
    fs::File,
    io::{self, Read, Seek, SeekFrom},
    os::unix::ffi::OsStrExt,
    path::Path,
};

/// Smaller ones are not worth a look.
const SMALLEST: u64 = 1_000_000;
/// What is read of a file before all of it is.
const TASTE: u64 = 64 * 1024;

/// A file that is there more than once.
#[derive(Clone, Debug, PartialEq)]
pub struct Copies {
    /// The one that stays.
    pub kept: Thing,
    /// The ones that can go.
    pub others: Vec<Thing>,
}

impl Copies {
    /// The room that the others take.
    pub fn room(&self) -> u64 {
        self.others.iter().map(|t| t.room).sum()
    }
}

/// Finds files with the same content among `all`.
pub fn find(home: &Root, all: Vec<Found>, stop: &Stop, tell: &mut dyn FnMut(Seen)) -> Vec<Copies> {
    let mut by_size: HashMap<u64, Vec<Found>> = HashMap::new();
    for f in all {
        // A file with holes takes less room than its size and frees next to nothing.
        if f.identity.size >= SMALLEST && f.room >= f.identity.size / 2 {
            by_size.entry(f.identity.size).or_default().push(f);
        }
    }
    let mut groups: Vec<Vec<Found>> = by_size.into_values().filter(|g| g.len() > 1).collect();
    // The largest first: if somebody gets impatient, the best has been found.
    groups.sort_by_key(|g| std::cmp::Reverse(g[0].identity.size));
    let mut alike = Vec::new();
    for group in groups {
        alike.extend(split(group, |f| if stop.is_set() { None } else { taste(home, f) }));
    }
    let total: u64 = alike.iter().flatten().map(|f| f.identity.size).sum();
    let mut done = 0;
    let mut found = Vec::new();
    for group in alike {
        let same = split(group, |f| {
            let sum = whole(home, f, stop).ok();
            done += f.identity.size;
            tell(Seen::Compared(done, total));
            sum
        });
        found.extend(same.into_iter().filter_map(|g| sorted(home, g)));
    }
    found.sort_by_key(|c| std::cmp::Reverse(c.room()));
    found
}

/// Splits a group by what `of` says; whatever is alone, or could not be read, is left out.
fn split<K: std::hash::Hash + Eq>(group: Vec<Found>, mut of: impl FnMut(&Found) -> Option<K>) -> Vec<Vec<Found>> {
    let mut parts: HashMap<K, Vec<Found>> = HashMap::new();
    for f in group {
        if let Some(key) = of(&f) {
            parts.entry(key).or_default().push(f);
        }
    }
    parts.into_values().filter(|g| g.len() > 1).collect()
}

/// Opens the file that was looked at, not another one that took its place.
fn open(home: &Root, f: &Found) -> io::Result<File> {
    let file = home.read(&f.path)?;
    if found(&file)?.identity == f.identity { Ok(file) } else { Err(io::ErrorKind::NotFound.into()) }
}

/// The beginning and the end.
fn taste(home: &Root, f: &Found) -> Option<blake3::Hash> {
    let mut file = open(home, f).ok()?;
    let mut sum = blake3::Hasher::new();
    io::copy(&mut Read::by_ref(&mut file).take(TASTE), &mut sum).ok()?;
    file.seek(SeekFrom::End(-(TASTE.min(f.identity.size) as i64))).ok()?;
    io::copy(&mut file.take(TASTE), &mut sum).ok()?;
    Some(sum.finalize())
}

/// Everything. The file must still be the same afterwards.
fn whole(home: &Root, f: &Found, stop: &Stop) -> io::Result<blake3::Hash> {
    let mut file = open(home, f)?;
    let mut sum = blake3::Hasher::new();
    let mut piece = vec![0; 1 << 20];
    loop {
        if stop.is_set() {
            return Err(io::ErrorKind::Interrupted.into());
        }
        match file.read(&mut piece)? {
            0 => break,
            n => sum.update(&piece[..n]),
        };
    }
    if found(&file)?.identity == f.identity { Ok(sum.finalize()) } else { Err(io::ErrorKind::NotFound.into()) }
}

/// Decides which one stays: not the one that only came by, not the one that calls itself a copy, and
/// otherwise the oldest.
fn sorted(home: &Root, mut group: Vec<Found>) -> Option<Copies> {
    group.sort_by_cached_key(|f| {
        (is_passing(&f.path), calls_itself_copy(&f.path), f.identity.modified, f.path.as_os_str().len(), f.path.clone())
    });
    let mut all = group.into_iter();
    let kept = all.next()?;
    let place = extents::first(&home.read(&kept.path).ok()?);
    // Copies that share their place on the disk with the original take no room of their own.
    let own = |f: &Found| {
        let other = home.read(&f.path).ok().and_then(|o| extents::first(&o));
        place.is_none() || other.is_none() || other != place
    };
    let others: Vec<Thing> = all.filter(own).map(|f| thing(&f)).collect();
    (!others.is_empty()).then(|| Copies { kept: thing(&kept), others })
}

fn thing(f: &Found) -> Thing {
    Thing { path: f.path.clone(), identity: f.identity, inside: None, room: f.room, last: f.identity.modified }
}

fn is_passing(path: &Path) -> bool {
    let first = path.components().next().map(|c| c.as_os_str().to_string_lossy().to_lowercase());
    let names = ["downloads", "i̇ndirilenler", "indirilenler", "desktop", "masaüstü"];
    first.is_some_and(|f| names.contains(&f.as_str()))
}

fn calls_itself_copy(path: &Path) -> bool {
    let name = path.file_stem().unwrap_or(OsStr::new("")).to_string_lossy().to_lowercase();
    let numbered = name
        .strip_suffix(')')
        .and_then(|n| n.rsplit_once('('))
        .is_some_and(|(_, n)| !n.is_empty() && n.len() <= 3 && n.bytes().all(|b| b.is_ascii_digit()));
    numbered || name.contains("kopya") || name.contains("copy") || path.as_os_str().as_bytes().ends_with(b"~")
}

/// Where the content of a file begins on the disk. btrfs copies a file by pointing to the same place.
#[allow(unsafe_code)]
mod extents {
    use std::{fs::File, os::fd::AsRawFd};

    const FS_IOC_FIEMAP: libc::c_ulong = 0xC020_660B;
    /// The place is not known, or the content is kept elsewhere.
    const UNSURE: u32 = 0x2 | 0x4 | 0x200;

    /// `struct fiemap` with room for one `struct fiemap_extent`.
    #[repr(C)]
    #[derive(Default)]
    struct Map {
        start: u64,
        length: u64,
        flags: u32,
        mapped: u32,
        count: u32,
        reserved: u32,
        logical: u64,
        physical: u64,
        size: u64,
        more: [u64; 2],
        extent_flags: u32,
        rest: [u32; 3],
    }

    /// `None` when the file system does not tell.
    pub fn first(file: &File) -> Option<u64> {
        let mut map = Map { length: u64::MAX, count: 1, ..Map::default() };
        // SAFETY: the request reads and writes the 32 bytes of `struct fiemap` and `count` extents of 56
        // bytes behind it; `Map` has exactly that layout and lives for the whole call.
        let done = unsafe { libc::ioctl(file.as_raw_fd(), FS_IOC_FIEMAP as _, &mut map) };
        (done == 0 && map.mapped == 1 && map.extent_flags & UNSURE == 0 && map.physical != 0).then_some(map.physical)
    }

    #[cfg(test)]
    #[test]
    fn the_layout_is_that_of_the_kernel() {
        assert_eq!(std::mem::size_of::<Map>(), 32 + 56);
        assert_eq!(std::mem::offset_of!(Map, extent_flags), 32 + 40);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_one_that_stays_is_the_original() {
        for yes in ["Tez (1).pdf", "Tez - Kopya.pdf", "Copy of Thesis.odt", "a/Tez (12).pdf"] {
            assert!(calls_itself_copy(Path::new(yes)), "{yes}");
        }
        for no in ["Tez.pdf", "Tez (son).pdf", "Tatil (2024).mp4", "1).pdf"] {
            assert!(!calls_itself_copy(Path::new(no)), "{no}");
        }
        assert!(is_passing(Path::new("İndirilenler/a")) && !is_passing(Path::new("Belgeler/Downloads")));
    }
}
