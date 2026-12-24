//! A file in the list of a backup.

use super::*;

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
pub(super) struct Row {
    pub(super) p: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) at: String,
    #[serde(skip_serializing_if = "is_default")]
    pub(super) size: u64,
    #[serde(skip_serializing_if = "is_default")]
    pub(super) time: i64,
    #[serde(skip_serializing_if = "is_default")]
    pub(super) mode: u32,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) sum: String,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub(super) link: String,
    #[serde(skip_serializing_if = "is_default")]
    pub(super) gone: bool,
    #[serde(skip_serializing_if = "is_default")]
    pub(super) end: u64,
}

pub(super) fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

impl Row {
    pub(super) fn of(path: &Path, e: &Entry) -> Self {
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

    pub(super) fn read(self) -> Option<(PathBuf, Entry)> {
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
pub(super) fn link(text: &str) -> PathBuf {
    match text.strip_prefix('/') {
        Some(rest) => names::path(rest).map_or_else(|| text.into(), |p| Path::new("/").join(p)),
        None => names::path(text).unwrap_or_else(|| text.into()),
    }
}
