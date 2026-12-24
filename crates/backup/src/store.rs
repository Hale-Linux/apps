//! A backup on a disk.
//!
//! ```text
//! Hale Yedek/ada · dizüstü/
//!     OKU.txt                      what this is and how to get a file out by hand
//!     Dosyalar/…                   the files as they are now, under their own names
//!     Eski hâlleri/2026-12-24 15.04.11/…   what was changed or deleted since
//!     .hale/store.json             the names of the folders above
//!     .hale/files.jsonl            every file with its sum; .hale/journal what came since
//!     .hale/older/….jsonl          the same for the old versions
//! ```
//!
//! Everything read from here is checked: the disk may come from anywhere.

use crate::names;
use hale_apps_common::{
    files::{Root, lock, rename_new, room},
    time::Moment,
};
use hale_ui::Lang;
use rustix::{
    fs::{AtFlags, Mode, OFlags, openat, renameat, unlinkat},
    io::Errno,
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    ffi::OsStr,
    fs::File,
    io::{BufRead, BufReader, BufWriter, Read, Write},
    path::{Path, PathBuf},
};

/// The folder on the disk, in both languages.
const TOPS: [&str; 2] = ["Hale Yedek", "Hale Backup"];
/// The largest line that is read from a list.
const LINE: u64 = 64 * 1024;

/// What is kept of something.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kept {
    /// A file with the sum of its content.
    File(String),
    /// A link; only where it leads is kept.
    Link(PathBuf),
}

/// One file of the person, and where it is on the disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Where it is on the disk, from the folder with the files.
    pub stored: PathBuf,
    /// Its size.
    pub size: u64,
    /// When it was changed, in nanoseconds since 1970.
    pub modified: i64,
    /// Its rights.
    pub mode: u32,
    /// What is kept.
    pub kept: Kept,
}

/// All files, by their way from the home folder.
pub type Entries = BTreeMap<PathBuf, Entry>;

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
struct Row {
    p: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    at: String,
    #[serde(skip_serializing_if = "is_default")]
    size: u64,
    #[serde(skip_serializing_if = "is_default")]
    time: i64,
    #[serde(skip_serializing_if = "is_default")]
    mode: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    sum: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    link: String,
    #[serde(skip_serializing_if = "is_default")]
    gone: bool,
    #[serde(skip_serializing_if = "is_default")]
    end: u64,
}

fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl Row {
    fn of(path: &Path, e: &Entry) -> Self {
        let stored = names::stored(path);
        let mut row = Row {
            p: names::text(path),
            at: if stored == e.stored { String::new() } else { names::text(&e.stored) },
            size: e.size,
            time: e.modified,
            mode: e.mode,
            ..Row::default()
        };
        match &e.kept {
            Kept::File(sum) => row.sum.clone_from(sum),
            Kept::Link(to) => row.link = names::text(to),
        }
        row
    }

    fn read(self) -> Option<(PathBuf, Entry)> {
        let path = names::path(&self.p)?;
        let stored = if self.at.is_empty() { names::stored(&path) } else { names::path(&self.at)? };
        let kept = if self.link.is_empty() {
            let is_sum = self.sum.len() == 64 && self.sum.bytes().all(|b| b.is_ascii_hexdigit());
            Kept::File(is_sum.then_some(self.sum)?)
        } else {
            Kept::Link(link(&self.link))
        };
        Some((path, Entry { stored, size: self.size, modified: self.time, mode: self.mode & 0o777, kept }))
    }
}

/// Where a link leads may be anything; it is only ever written down.
fn link(text: &str) -> PathBuf {
    match text.strip_prefix('/') {
        Some(rest) => names::path(rest).map_or_else(|| text.into(), |p| Path::new("/").join(p)),
        None => names::path(text).unwrap_or_else(|| text.into()),
    }
}

/// What a backup says about itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct About {
    /// The form of everything here.
    pub format: u32,
    /// Tells this backup from every other.
    pub id: String,
    /// Whose it is, for people.
    pub name: String,
    /// The folder with the files.
    pub files: String,
    /// The folder with the old versions.
    pub older: String,
    /// When it was last completed, in milliseconds since 1970.
    #[serde(default)]
    pub done: i64,
}

/// A backup.
pub struct Store {
    /// The disk.
    pub disk: Root,
    /// The folder of this backup on it.
    pub base: PathBuf,
    /// What it says about itself.
    pub about: About,
    /// Every file in it.
    pub entries: Entries,
    /// The lists were damaged; what is there has to be compared with the files again.
    pub damaged: bool,
    journal: Option<BufWriter<File>>,
    _lock: Option<File>,
}

/// Finds every backup on a disk.
pub fn find(mount: &Path) -> Vec<(PathBuf, About)> {
    let Ok(disk) = Root::open(mount) else { return Vec::new() };
    let mut all = Vec::new();
    for top in TOPS {
        for f in disk.list(Path::new(top)).unwrap_or_default() {
            if let Some(about) = about(&disk, &f.path) {
                all.push((f.path, about));
            }
        }
    }
    all
}

fn about(disk: &Root, base: &Path) -> Option<About> {
    let mut text = String::new();
    disk.read(&base.join(".hale/store.json")).ok()?.take(LINE).read_to_string(&mut text).ok()?;
    let about: About = serde_json::from_str(&text).ok()?;
    let is_name = |n: &str| n != ".hale" && Path::new(n).components().count() == 1 && names::path(n).is_some();
    (about.format == 1 && is_name(&about.files) && is_name(&about.older) && about.files != about.older).then_some(about)
}

/// A new, random name.
fn random_id() -> Result<String, Errno> {
    let mut bytes = [0u8; 16];
    rustix::rand::getrandom(&mut bytes, rustix::rand::GetRandomFlags::empty())?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn text_for(lang: Lang, about: &About) -> String {
    match lang {
        Lang::Tr => format!(
            "Bu klasör, Hale'nin Yedek uygulamasının “{}” için aldığı yedektir.\r\n\r\n\
             “{}” klasöründe dosyaların bugünkü hâlleri, kendi adlarıyla durur.\r\n\
             “{}” klasöründe değişen ve silinen dosyaların önceki hâlleri, tarihleriyle durur.\r\n\r\n\
             Dosyaları açmak veya kopyalamak için hiçbir programa gerek yok, her bilgisayarda açılırlar.\r\n\
             Bir addaki % ve iki karakter, başka bilgisayarların okuyamadığı bir harfin yerini tutar.\r\n\
             Buradaki dosyaları değiştirme: kopyalayıp öyle kullan.\r\n",
            about.name, about.files, about.older
        ),
        Lang::En => format!(
            "This folder is the backup that Backup, an app of Hale, made for “{}”.\r\n\r\n\
             “{}” holds the files as they are now, under their own names.\r\n\
             “{}” holds earlier versions of files that were changed or deleted, by date.\r\n\r\n\
             You need no program to open or copy them; they open on any computer.\r\n\
             A % with two characters in a name stands for a letter that other computers cannot read.\r\n\
             Please do not change the files here: copy them first.\r\n",
            about.name, about.files, about.older
        ),
    }
}

impl Store {
    /// Makes a new backup on a disk. A folder that is there already is never used.
    pub fn create(mount: &Path, name: &str, lang: Lang) -> Result<Self, Errno> {
        let disk = Root::open(mount)?;
        let (top, files, older, read) = match lang {
            Lang::Tr => (TOPS[0], "Dosyalar", "Eski hâlleri", "OKU.txt"),
            Lang::En => (TOPS[1], "Files", "Older versions", "README.txt"),
        };
        let plain = names::stored(Path::new(&name.replace('/', "-")));
        let first = Path::new(top).join(if plain.as_os_str().is_empty() { Path::new("Hale") } else { &plain });
        let mut n = 1;
        let base = loop {
            let base = names::beside(&first, n);
            match disk.look(&base) {
                Err(Errno::NOENT) => break base,
                Err(e) => return Err(e),
                Ok(_) if n > 99 => return Err(Errno::EXIST),
                Ok(_) => n += 1,
            }
        };
        let about = About { format: 1, id: random_id()?, name: name.into(), files: files.into(), older: older.into(), done: 0 };
        disk.make(&base.join(".hale/tmp"), 0o755)?;
        disk.make(&base.join(&about.files), 0o755)?;
        let store = Self { disk, base, about, entries: Entries::new(), damaged: false, journal: None, _lock: None };
        store.write(&PathBuf::from(read), text_for(lang, &store.about).as_bytes())?;
        store.write_about()?;
        let base = store.base.clone();
        drop(store);
        Self::open(mount, &base, true)?.ok_or(Errno::BUSY)
    }

    /// Opens a backup, to write to it or only to look. `None` when another program writes to it.
    pub fn open(mount: &Path, base: &Path, write: bool) -> Result<Option<Self>, Errno> {
        let disk = Root::open(mount)?;
        let about = about(&disk, base).ok_or(Errno::NOENT)?;
        let mut held = None;
        if write {
            disk.make(&base.join(".hale/tmp"), 0o755)?;
            disk.make(&base.join(".hale/older"), 0o755)?;
            let folder = disk.folder(&base.join(".hale"))?;
            let flags = OFlags::RDWR | OFlags::CREATE | OFlags::CLOEXEC | OFlags::NOFOLLOW;
            let file = File::from(openat(&folder, "lock", flags, Mode::from_raw_mode(0o644))?);
            match lock(&file) {
                Ok(true) => held = Some(file),
                Ok(false) => return Ok(None),
                // Not every disk of every computer knows locks.
                Err(_) => {}
            }
        }
        let mut store = Self { disk, base: base.into(), about, entries: Entries::new(), damaged: false, journal: None, _lock: held };
        store.load()?;
        if write {
            store.tidy();
            // From here on the journal only holds what is not in the list yet.
            store.save()?;
        }
        Ok(Some(store))
    }

    fn load(&mut self) -> Result<(), Errno> {
        let list = self.read_list(".hale/files.jsonl").or_else(|| self.read_list(".hale/files.1.jsonl"));
        self.damaged = list.is_none() && self.about.done != 0;
        self.entries = list.unwrap_or_default();
        let Ok(file) = self.disk.read(&self.base.join(".hale/journal")) else { return Ok(()) };
        for row in rows(file) {
            // The end of a journal may be cut off when the disk was pulled out.
            let Some(row) = row else { break };
            if row.gone {
                names::path(&row.p).map(|p| self.entries.remove(&p));
            } else if let Some((path, entry)) = row.read() {
                self.entries.insert(path, entry);
            }
        }
        Ok(())
    }

    /// Reads a list; only a complete one counts.
    fn read_list(&self, path: &str) -> Option<Entries> {
        let mut all = Entries::new();
        let mut n = 0;
        for row in rows(self.disk.read(&self.base.join(path)).ok()?) {
            let row = row?;
            if row.end > 0 {
                return (row.end == n + 1).then_some(all);
            }
            n += 1;
            all.extend(row.read());
        }
        None
    }

    /// Throws away what was half written when the disk went.
    fn tidy(&self) {
        let place = self.base.join(".hale/tmp");
        if let Ok(folder) = self.disk.folder(&place) {
            for f in self.disk.list(&place).unwrap_or_default() {
                let _ = unlinkat(&folder, f.path.file_name().unwrap_or_default(), AtFlags::empty());
            }
        }
    }

    /// The folder with the files.
    pub fn files(&self) -> PathBuf {
        self.base.join(&self.about.files)
    }

    /// The folder with the old versions of one day.
    pub fn older(&self, day: &str) -> PathBuf {
        self.base.join(&self.about.older).join(day)
    }

    /// Writes something about this backup: a new file first, then in one step to its place.
    fn write(&self, path: &Path, content: &[u8]) -> Result<(), Errno> {
        self.write_with(path, |f| f.write_all(content))
    }

    fn write_with(&self, path: &Path, fill: impl FnOnce(&mut BufWriter<File>) -> std::io::Result<()>) -> Result<(), Errno> {
        let folder = self.disk.folder(&self.base.join(".hale"))?;
        let _ = unlinkat(&folder, "new", AtFlags::empty());
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let mut file = BufWriter::new(File::from(openat(&folder, "new", flags, Mode::from_raw_mode(0o644))?));
        let done = fill(&mut file).and_then(|()| file.flush()).and_then(|()| file.get_ref().sync_all());
        done.map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))?;
        let (to, name) = self.disk.parent(&self.base.join(path)).map(|(f, n)| (f, n.to_owned()))?;
        renameat(&folder, "new", &to, &name)?;
        let _ = rustix::fs::fsync(&to);
        Ok(())
    }

    fn write_about(&self) -> Result<(), Errno> {
        let text = serde_json::to_vec_pretty(&self.about).map_err(|_| Errno::INVAL)?;
        self.write(Path::new(".hale/store.json"), &text)
    }

    /// Writes the list anew and starts an empty journal.
    pub fn save(&mut self) -> Result<(), Errno> {
        self.journal = None;
        let folder = self.disk.folder(&self.base.join(".hale"))?;
        if self.read_list(".hale/files.jsonl").is_some() {
            renameat(&folder, "files.jsonl", &folder, "files.1.jsonl")?;
        }
        self.write_with(Path::new(".hale/files.jsonl"), |f| {
            for (path, entry) in &self.entries {
                serde_json::to_writer(&mut *f, &Row::of(path, entry))?;
                f.write_all(b"\n")?;
            }
            serde_json::to_writer(&mut *f, &Row { end: self.entries.len() as u64 + 1, ..Row::default() })?;
            f.write_all(b"\n")
        })?;
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::TRUNC | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let file = File::from(openat(&folder, "journal", flags, Mode::from_raw_mode(0o644))?);
        self.journal = Some(BufWriter::new(file));
        Ok(())
    }

    /// Notes that everything is there.
    pub fn complete(&mut self, now: i64) -> Result<(), Errno> {
        self.save()?;
        self.about.done = now;
        self.write_about()?;
        rustix::fs::syncfs(self.disk.as_folder())
    }

    fn note(&mut self, row: &Row) -> Result<(), Errno> {
        let Some(j) = &mut self.journal else { return Err(Errno::BADF) };
        let done = serde_json::to_writer(&mut *j, row).map_err(std::io::Error::from).and_then(|()| j.write_all(b"\n"));
        done.map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))
    }

    /// Notes that a file is there.
    pub fn put(&mut self, path: PathBuf, entry: Entry) -> Result<(), Errno> {
        self.note(&Row::of(&path, &entry))?;
        self.entries.insert(path, entry);
        Ok(())
    }

    /// Notes that a file is no longer among the files.
    pub fn forget(&mut self, path: &Path) -> Result<(), Errno> {
        self.note(&Row { p: names::text(path), gone: true, ..Row::default() })?;
        self.entries.remove(path);
        Ok(())
    }

    /// Makes sure that the notes so far survive when the disk is pulled out.
    pub fn settle(&mut self) -> Result<(), Errno> {
        let Some(j) = &mut self.journal else { return Ok(()) };
        let done = j.flush().and_then(|()| j.get_ref().sync_data());
        done.map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))
    }

    /// Moves a file to the old versions of a day.
    pub fn retire(&mut self, path: &Path, day: &str) -> Result<(), Errno> {
        let Some(entry) = self.entries.get(path).cloned() else { return Ok(()) };
        if matches!(entry.kept, Kept::File(_)) {
            let folder = self.disk.folder(&self.base.join(".hale/older"))?;
            let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::APPEND | OFlags::CLOEXEC | OFlags::NOFOLLOW;
            let mut list = File::from(openat(&folder, format!("{day}.jsonl"), flags, Mode::from_raw_mode(0o644))?);
            let line = serde_json::to_string(&Row::of(path, &entry)).map_err(|_| Errno::INVAL)?;
            list.write_all(format!("{line}\n").as_bytes()).map_err(|e| Errno::from_io_error(&e).unwrap_or(Errno::IO))?;
            match self.set_aside(&entry.stored, day) {
                Ok(()) | Err(Errno::NOENT) => {}
                Err(e) => return Err(e),
            }
        }
        self.forget(path)
    }

    /// Moves something on the disk to the old versions, whatever it is.
    pub fn set_aside(&self, stored: &Path, day: &str) -> Result<(), Errno> {
        let from = self.files().join(stored);
        let (folder, name) = self.disk.parent(&from)?;
        let to = self.disk.make(&self.older(day).join(stored.parent().unwrap_or(Path::new(""))), 0o755)?;
        rename_new(&folder, name, &to, name)?;
        self.clear_above(stored);
        Ok(())
    }

    /// Deletes folders that have become empty.
    fn clear_above(&self, stored: &Path) {
        let files = self.files();
        for above in stored.ancestors().skip(1).filter(|a| !a.as_os_str().is_empty()) {
            let Ok((folder, name)) = self.disk.parent(&files.join(above)).map(|(f, n)| (f, n.to_owned())) else { return };
            if unlinkat(&folder, &name, AtFlags::REMOVEDIR).is_err() {
                return;
            }
        }
    }

    /// The days that have old versions, the newest first.
    pub fn days(&self) -> Vec<String> {
        let all = self.disk.list(&self.base.join(".hale/older")).unwrap_or_default();
        let name = |p: &Path| Some(p.file_name()?.to_str()?.strip_suffix(".jsonl")?.to_owned());
        let mut all: Vec<String> = all.iter().filter_map(|f| name(&f.path)).filter(|d| is_day(d)).collect();
        all.sort_unstable_by(|a, b| b.cmp(a));
        all
    }

    /// The old versions of a day.
    pub fn versions(&self, day: &str) -> Entries {
        let Ok(file) = self.disk.read(&self.base.join(format!(".hale/older/{day}.jsonl"))) else { return Entries::new() };
        rows(file).flatten().filter_map(Row::read).collect()
    }

    /// Deletes the old versions of a day for good.
    pub fn drop_day(&self, day: &str) -> Result<(), Errno> {
        if !is_day(day) {
            return Err(Errno::INVAL);
        }
        if let Ok(folder) = self.disk.folder(&self.base.join(&self.about.older)) {
            hale_apps_common::files::delete(&folder, OsStr::new(day), &hale_apps_common::stop::Stop::default())?;
        }
        unlinkat(self.disk.folder(&self.base.join(".hale/older"))?, format!("{day}.jsonl"), AtFlags::empty())
    }

    /// The size of the disk and what is free on it.
    pub fn room(&self) -> Result<(u64, u64), Errno> {
        room(self.disk.as_folder())
    }

    /// Whether the disk still answers.
    pub fn is_there(&self) -> bool {
        about(&self.disk, &self.base).is_some() && self.write(Path::new(".hale/alive"), b"").is_ok()
    }
}

/// The name of a day's folder. Seconds make sure that two runs never share one.
pub fn day_name(now: i64) -> String {
    let m = Moment::of(now);
    format!("{:04}-{:02}-{:02} {:02}.{:02}.{:02}", m.year, m.month, m.day, m.hour, m.minute, m.second)
}

fn is_day(day: &str) -> bool {
    day.len() == 19 && day.bytes().all(|b| b.is_ascii_digit() || b"- .".contains(&b)) && !day.starts_with('.')
}

/// The lines of a list; `None` for one that cannot be read.
fn rows(file: File) -> impl Iterator<Item = Option<Row>> {
    let mut file = BufReader::new(file);
    let mut line = Vec::new();
    std::iter::from_fn(move || {
        line.clear();
        let n = Read::by_ref(&mut file).take(LINE).read_until(b'\n', &mut line).ok()?;
        (n > 0).then(|| if line.ends_with(b"\n") { serde_json::from_slice(&line).ok() } else { None })
    })
}
