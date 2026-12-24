//! Files that come from the phone, on their way into the folder that the person chose.

use hale_apps_common::files::{Root, cut, numbered, rename_new, room};
use rustix::{
    fs::{AtFlags, Mode, OFlags, openat, unlinkat},
    io::Errno,
};
use std::{ffi::OsString, fs::File, io::Write, path::Path, sync::Arc};

/// So much stays free on the disk.
const SPARE: u64 = 200 << 20;

/// Turns what a phone calls a file into a name that harms nobody.
pub fn clean(name: &str) -> String {
    let last = name.rsplit(['/', '\\']).next().unwrap_or_default();
    // Signs that turn the direction of the text can make `fdp.exe` look like `exe.pdf`.
    let bad = |c: &char| {
        !c.is_control()
            && !matches!(*c, '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}')
    };
    let plain: String = last.chars().filter(bad).collect();
    let plain = plain.trim().trim_start_matches(['.', '-']).trim_start();
    let whole = Path::new(plain);
    let end = whole.extension().and_then(|e| e.to_str()).filter(|e| e.len() <= 12).unwrap_or_default();
    let stem = if end.is_empty() { plain } else { whole.file_stem().and_then(|s| s.to_str()).unwrap_or(plain) };
    let stem = cut(stem.as_ref(), 180).to_string_lossy();
    match (stem.trim().is_empty(), end.is_empty()) {
        (true, true) => "Dosya".into(),
        (true, false) => format!("Dosya.{end}"),
        (false, true) => stem.trim().into(),
        (false, false) => format!("{stem}.{end}"),
    }
}

/// A file that is on its way.
pub struct Incoming {
    folder: Arc<Root>,
    part: String,
    file: Option<File>,
    /// Its clean name.
    pub name: String,
    /// The size it will have.
    pub size: u64,
    /// How much of it is here.
    pub at: u64,
}

impl Incoming {
    /// Begins, if there is room for all of it.
    pub fn new(folder: &Arc<Root>, name: &str, size: u64, id: &str) -> Result<Self, Errno> {
        if room(folder.as_folder())?.1 < size.saturating_add(SPARE) {
            return Err(Errno::NOSPC);
        }
        let part = format!(".hale-{id}.part");
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let file = openat(folder.as_folder(), &part, flags, Mode::from_raw_mode(0o644))?;
        Ok(Self { folder: folder.clone(), part, file: Some(file.into()), name: clean(name), size, at: 0 })
    }

    /// Adds a piece. It has to be the next one, and no more than was announced.
    pub fn add(&mut self, at: u64, piece: &[u8]) -> Result<(), Errno> {
        if at != self.at || piece.len() as u64 > self.size - self.at {
            return Err(Errno::INVAL);
        }
        let file = self.file.as_mut().ok_or(Errno::BADF)?;
        file.write_all(piece).map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))?;
        self.at += piece.len() as u64;
        Ok(())
    }

    /// Gives it its name, or the next free one. Tells which.
    pub fn finish(mut self) -> Result<OsString, Errno> {
        if self.at != self.size {
            return Err(Errno::INVAL);
        }
        let file = self.file.take().ok_or(Errno::BADF)?;
        file.sync_all().map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))?;
        for n in 1..10_000 {
            let name = numbered(self.name.as_ref(), n);
            match rename_new(self.folder.as_folder(), self.part.as_ref(), self.folder.as_folder(), &name) {
                Ok(()) => {
                    self.part.clear();
                    return Ok(name);
                }
                Err(Errno::EXIST) => {}
                Err(e) => return Err(e),
            }
        }
        Err(Errno::EXIST)
    }
}

impl Drop for Incoming {
    fn drop(&mut self) {
        if !self.part.is_empty() {
            let _ = unlinkat(self.folder.as_folder(), &self.part, AtFlags::empty());
        }
    }
}

/// Throws away what was left half when the computer went off.
pub fn sweep(folder: &Root) {
    for f in folder.list(Path::new("")).unwrap_or_default() {
        let name = f.path.to_string_lossy();
        let id = name.strip_prefix(".hale-").and_then(|n| n.strip_suffix(".part"));
        if id.is_some_and(|i| i.len() == 16 && i.bytes().all(|b| b.is_ascii_hexdigit())) {
            let _ = unlinkat(folder.as_folder(), &f.path, AtFlags::empty());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hale_apps_common::testing::Place;
    use std::{fs, os::unix::fs::symlink};

    #[test]
    fn names_from_a_phone_harm_nobody() {
        for (is, becomes) in [
            ("IMG_0001.HEIC", "IMG_0001.HEIC"),
            ("../../.bashrc", "bashrc"),
            ("C:\\a\\b.txt", "b.txt"),
            ("/etc/passwd", "passwd"),
            ("", "Dosya"),
            ("..", "Dosya"),
            (".jpg", "jpg"),
            ("-rf", "rf"),
            ("a\nb\0.txt", "ab.txt"),
            ("fatura\u{202e}fdp.exe", "faturafdp.exe"),
            ("  boş luk .pdf", "boş luk .pdf"),
        ] {
            assert_eq!(clean(is), becomes, "{is:?}");
        }
        let long = clean(&format!("{}.jpeg", "ş".repeat(400)));
        assert!(long.len() <= 190 && long.ends_with("ş.jpeg"));
    }

    #[test]
    fn pieces_come_in_order_and_nothing_is_replaced() {
        let p = Place::new("inbox");
        p.write("a.txt", "mine");
        symlink("/etc/passwd", p.at("b.txt")).unwrap();
        let folder = Arc::new(Root::open(&p.0).unwrap());
        for (name, want) in [("a.txt", "a (2).txt"), ("b.txt", "b (2).txt")] {
            let mut i = Incoming::new(&folder, name, 6, "0123456789abcdef").unwrap();
            i.add(0, b"yeni").unwrap();
            assert_eq!(i.add(0, b"yeni"), Err(Errno::INVAL));
            assert_eq!(i.add(4, b"123"), Err(Errno::INVAL), "more than it said");
            i.add(4, b"12").unwrap();
            assert_eq!(i.finish().unwrap(), want);
            assert_eq!(fs::read_to_string(p.at(want)).unwrap(), "yeni12");
        }
        assert_eq!(fs::read_to_string(p.at("a.txt")).unwrap(), "mine");
        assert_eq!(fs::read_dir(&p.0).unwrap().count(), 4);
    }

    #[test]
    fn what_is_not_finished_does_not_stay() {
        let p = Place::new("inbox-half");
        let folder = Arc::new(Root::open(&p.0).unwrap());
        let mut i = Incoming::new(&folder, "a", 6, "0123456789abcdef").unwrap();
        i.add(0, b"half").unwrap();
        assert!(i.finish().is_err());
        assert_eq!(fs::read_dir(&p.0).unwrap().count(), 0);
        assert!(Incoming::new(&folder, "a", u64::MAX, "0123456789abcdef").is_err(), "no disk is that large");
        p.write(".hale-0123456789abcdef.part", "left by a power cut");
        p.write(".hale-other.part", "not ours");
        sweep(&folder);
        assert_eq!(fs::read_dir(&p.0).unwrap().count(), 1);
    }
}
