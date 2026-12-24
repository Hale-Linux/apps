//! What a run is asked for and what it tells.

use super::*;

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
    if !choice.settings
        || [&b".cache"[..], b"cache", b"Cache", b"CacheStorage", b"Code Cache", b"GPUCache"].contains(&name)
    {
        return false;
    }
    let skipped = [".local/share/Trash", ".local/share/flatpak", ".local/state", ".local/share/baloo"];
    !skipped.iter().any(|s| path == Path::new(s))
}
