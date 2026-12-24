//! Looks at everything a person has and sorts it by what they may want to do without.
//!
//! Nothing here changes anything. What is hidden, what belongs to a project of somebody who writes
//! programs, and what lies behind a link is counted but never offered.

use crate::copies::{self, Copies};
use hale_apps_common::{
    files::{Found, Identity, Kind, Root, room},
    stop::Stop,
};
use rustix::io::Errno;
use std::{
    collections::HashSet,
    ffi::OsStr,
    fs,
    os::unix::ffi::OsStrExt,
    path::{Path, PathBuf},
};

/// A film smaller than this is not worth a look.
const FILM: u64 = 50_000_000;
/// Anything else has to be larger to be listed on its own.
const LARGE: u64 = 200_000_000;
/// Downloads that lay still for this long, in nanoseconds: 90 days.
const STILL: i64 = 90 * 86_400 * 1_000_000_000;
/// No list is longer: nobody goes through more, and the largest come first.
const MOST: usize = 500;

/// Where the trash of a person is, from the home folder.
pub const TRASH: &str = ".local/share/Trash";

/// What the files of a person are, by their size on the disk.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Sizes {
    /// Films and videos.
    pub films: u64,
    /// Photos and other pictures.
    pub pictures: u64,
    /// Music.
    pub music: u64,
    /// Everything else that can be seen.
    pub other: u64,
    /// What apps keep for themselves.
    pub apps: u64,
    /// The trash.
    pub trash: u64,
}

/// What is inside a folder that is offered as a whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inside {
    /// How many files and folders.
    pub count: u64,
    /// Their sizes.
    pub size: u64,
    /// The last change.
    pub newest: i64,
}

/// A file or folder that can go to the trash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Thing {
    /// The way from the home folder.
    pub path: PathBuf,
    /// Which one it was when it was looked at.
    pub identity: Identity,
    /// For a folder: what was inside.
    pub inside: Option<Inside>,
    /// The room it takes.
    pub room: u64,
    /// The last sign of life, in nanoseconds since 1970.
    pub last: i64,
}

/// Everything that was found.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    /// The size of the disk.
    pub total: u64,
    /// What is free on it.
    pub free: u64,
    /// What the person's files are.
    pub sizes: Sizes,
    /// Films, the largest first.
    pub films: Vec<Thing>,
    /// Other large files, the largest first.
    pub large: Vec<Thing>,
    /// Downloads that nobody touched for long.
    pub still: Vec<Thing>,
    /// Files that are there more than once.
    pub copies: Vec<Copies>,
    /// What removed apps left behind.
    pub left: Vec<Thing>,
    /// How many things lie in the trash.
    pub thrown: usize,
    /// Folders that could not be read.
    pub unread: usize,
}

/// Where to look.
pub struct Places {
    /// The home folder.
    pub home: PathBuf,
    /// Where apps are installed, one folder for each. When none of them can be read, nobody knows
    /// what is left over.
    pub apps: Vec<PathBuf>,
    /// The time, in nanoseconds since 1970.
    pub now: i64,
}

impl Places {
    /// Those of this person.
    pub fn here() -> Option<Self> {
        let home = std::env::home_dir().filter(|h| h.is_absolute())?;
        let apps = vec!["/var/lib/flatpak/app".into(), home.join(".local/share/flatpak/app")];
        Some(Self { apps, now: hale_apps_common::time::now().saturating_mul(1_000_000), home })
    }

    /// The folder for downloads, from the home folder.
    fn downloads(&self) -> PathBuf {
        let text = fs::read_to_string(self.home.join(".config/user-dirs.dirs")).unwrap_or_default();
        let own = text.lines().find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR=\"$HOME/")?.strip_suffix('"'));
        let own = own.map(|p| PathBuf::from(p.trim_end_matches('/'))).filter(|p| hale_apps_common::files::is_plain(p));
        own.unwrap_or_else(|| "Downloads".into())
    }

    /// Whether an app is there; `None` when nobody can tell.
    pub fn installed(&self, id: &OsStr) -> Option<bool> {
        let mut known = false;
        for place in &self.apps {
            match fs::symlink_metadata(place.join(id)) {
                Ok(_) => return Some(true),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => known |= place.is_dir(),
                Err(_) => return None,
            }
        }
        known.then_some(false)
    }
}

fn ends_in(path: &Path, list: &str) -> bool {
    let end = path.extension().map(|e| e.to_string_lossy().to_ascii_lowercase());
    end.is_some_and(|e| list.split(' ').any(|l| l == e))
}

pub(crate) fn is_film(path: &Path) -> bool {
    ends_in(path, "mp4 mkv avi mov wmv flv webm m4v mpg mpeg vob 3gp mts m2ts ogv")
}

fn is_picture(path: &Path) -> bool {
    ends_in(path, "jpg jpeg png gif heic heif webp avif bmp tif tiff raw cr2 cr3 nef arw dng orf rw2 psd xcf kra svg")
}

fn is_music(path: &Path) -> bool {
    ends_in(path, "mp3 flac m4a ogg oga opus wav aac wma aiff mid")
}

fn is_hidden(path: &Path) -> bool {
    path.file_name().is_some_and(|n| n.as_bytes().starts_with(b"."))
}

impl Thing {
    fn file(f: &Found) -> Self {
        Self {
            path: f.path.clone(),
            identity: f.identity,
            inside: None,
            room: f.room,
            last: f.identity.modified.max(f.identity.changed),
        }
    }
}

/// Adds up what is inside a folder.
pub fn inside(home: &Root, path: &Path, stop: &Stop) -> Result<(Inside, u64), Errno> {
    let (mut all, mut taken, mut wrong) = (Inside::default(), 0u64, None);
    home.walk(
        path,
        stop,
        |_| true,
        |f| {
            all.count += 1;
            all.size += f.identity.size;
            all.newest = all.newest.max(f.identity.modified);
            taken += f.room;
        },
        |_, e| wrong = Some(e),
    );
    match wrong {
        Some(e) => Err(e),
        None if stop.is_set() => Err(Errno::INTR),
        None => Ok((all, taken)),
    }
}

/// Offers a folder as a whole; not when a part of it cannot be read.
fn folder(home: &Root, f: &Found, stop: &Stop) -> Option<Thing> {
    let (within, taken) = inside(home, &f.path, stop).ok()?;
    let last = within.newest.max(f.identity.modified).max(f.identity.changed);
    Some(Thing { path: f.path.clone(), identity: f.identity, inside: Some(within), room: taken + f.room, last })
}

/// Looks at everything. `tell` hears how many files have been seen, and later how many bytes were
/// compared out of how many.
pub fn scan(places: &Places, stop: &Stop, tell: &mut dyn FnMut(Seen)) -> Result<Report, Errno> {
    let home = Root::open(&places.home)?;
    let mut report = Report::default();
    (report.total, report.free) = room(home.as_folder())?;

    let downloads = places.downloads();
    let trash = Path::new(TRASH);
    // Folders whose content is counted and not offered.
    let mut quiet: HashSet<PathBuf> = HashSet::new();
    let mut twice: HashSet<u64> = HashSet::new();
    let mut offered: Vec<Found> = Vec::new();
    let (mut seen, mut unread) = (0usize, 0usize);
    let sizes = &mut report.sizes;
    let quiet_cell = std::cell::RefCell::new(&mut quiet);
    home.walk(
        Path::new(""),
        stop,
        |f| {
            let mut quiet = quiet_cell.borrow_mut();
            let above = f.path.parent().is_some_and(|p| quiet.contains(p));
            let project = || home.look(&f.path.join(".git")).is_ok();
            if above || is_hidden(&f.path) || f.path.ends_with("node_modules") || project() {
                quiet.insert(f.path.clone());
            }
            true
        },
        |f| {
            seen += 1;
            if seen.is_multiple_of(2000) {
                tell(Seen::Files(seen));
            }
            // A file with several names takes its room once.
            if f.names > 1 && f.kind != Kind::Folder && !twice.insert(f.identity.number) {
                return;
            }
            let hidden = f.path.components().next().is_some_and(|c| c.as_os_str().as_bytes().starts_with(b"."));
            let kind = match () {
                () if f.path.starts_with(trash) => &mut sizes.trash,
                () if hidden => &mut sizes.apps,
                () if is_film(&f.path) => &mut sizes.films,
                () if is_picture(&f.path) => &mut sizes.pictures,
                () if is_music(&f.path) => &mut sizes.music,
                () => &mut sizes.other,
            };
            *kind += f.room;
            let quiet = quiet_cell.borrow();
            let above = f.path.parent().is_some_and(|p| quiet.contains(p));
            if f.kind == Kind::File && f.names == 1 && !above && !is_hidden(&f.path) {
                offered.push(f.clone());
            }
        },
        |_, _| unread += 1,
    );
    if stop.is_set() {
        return Err(Errno::INTR);
    }
    report.unread = unread;
    tell(Seen::Files(seen));

    let films = offered.iter().filter(|f| is_film(&f.path) && f.room >= FILM);
    report.films = largest(films.map(Thing::file).collect());
    let large = offered.iter().filter(|f| !is_film(&f.path) && f.room >= LARGE);
    report.large = largest(large.map(Thing::file).collect());
    report.still = still(&home, places, &downloads, stop);
    report.left = left(&home, places, stop);
    report.thrown = home.list(&trash.join("files")).map_or(0, |all| all.len());
    report.copies = copies::find(&home, offered, stop, tell);
    report.copies.truncate(MOST);
    if stop.is_set() { Err(Errno::INTR) } else { Ok(report) }
}

/// How far the look is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// So many files so far.
    Files(usize),
    /// So many bytes compared, of so many.
    Compared(u64, u64),
}

fn largest(mut all: Vec<Thing>) -> Vec<Thing> {
    all.sort_by(|a, b| b.room.cmp(&a.room).then_with(|| a.path.cmp(&b.path)));
    all.truncate(MOST);
    all
}

/// What was opened lately, as programs of the desktop write it down.
fn opened(home: &Root) -> HashSet<PathBuf> {
    use std::io::Read;
    let mut text = String::new();
    if let Ok(file) = home.read(Path::new(".local/share/recently-used.xbel")) {
        let _ = file.take(16 << 20).read_to_string(&mut text);
    }
    let addresses = text.split("href=\"").skip(1).filter_map(|r| r.split('"').next());
    let paths =
        addresses.filter_map(|a| hale_apps_common::portal::path_of(&a.replace("&amp;", "&").replace("&apos;", "'")));
    paths.filter_map(|p| p.strip_prefix(home.path()).ok().map(Path::to_owned)).collect()
}

/// What lies in the folder for downloads and was not touched for long.
fn still(home: &Root, places: &Places, downloads: &Path, stop: &Stop) -> Vec<Thing> {
    let before = places.now.saturating_sub(STILL);
    let opened = opened(home);
    let mut all = Vec::new();
    for f in home.list(downloads).unwrap_or_default() {
        if stop.is_set() {
            break;
        }
        if is_hidden(&f.path) || f.identity.device != home.device() || opened.iter().any(|o| o.starts_with(&f.path)) {
            continue;
        }
        let thing = match f.kind {
            Kind::File if f.names == 1 => Some(Thing::file(&f)),
            Kind::Folder if home.look(&f.path.join(".git")).is_err() => folder(home, &f, stop),
            _ => None,
        };
        all.extend(thing.filter(|t| t.last < before && t.room > 0));
    }
    largest(all)
}

/// The data of apps that are not there any more.
fn left(home: &Root, places: &Places, stop: &Stop) -> Vec<Thing> {
    let mut all = Vec::new();
    for f in home.list(Path::new(".var/app")).unwrap_or_default() {
        let name = f.path.file_name().unwrap_or_default();
        let is_id = name.to_str().is_some_and(|n| n.matches('.').count() >= 2 && !n.starts_with('.'));
        if f.kind != Kind::Folder || f.identity.device != home.device() || !is_id || stop.is_set() {
            continue;
        }
        if places.installed(name) == Some(false) {
            all.extend(folder(home, &f, stop));
        }
    }
    largest(all)
}
