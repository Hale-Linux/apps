//! Names that every computer can read.
//!
//! The disk may be opened on a Windows computer or a Mac, so a name on it holds nothing they stumble
//! over. What cannot stay is written as `%` and two digits, as in web addresses.

use std::{
    ffi::OsString,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Component, Path, PathBuf},
};

/// Longer names are cut: some disks count differently, and the name still gets additions.
const LONGEST: usize = 230;

fn digit(b: u8) -> Option<u8> {
    char::from(b).to_digit(16).map(|d| d as u8)
}

/// Writes bytes as text that can be turned back into them.
fn escape(bytes: &[u8], bad: impl Fn(char) -> bool) -> String {
    let mut out = String::with_capacity(bytes.len());
    let hex = |out: &mut String, all: &[u8]| all.iter().for_each(|b| out.push_str(&format!("%{b:02X}")));
    for part in bytes.utf8_chunks() {
        let text = part.valid();
        for (i, c) in text.char_indices() {
            let rest = &text.as_bytes()[i + c.len_utf8()..];
            // A percent sign only when it would be read as something else.
            let code = c == '%' && rest.len() >= 2 && digit(rest[0]).is_some() && digit(rest[1]).is_some();
            if code || bad(c) {
                hex(&mut out, c.encode_utf8(&mut [0; 4]).as_bytes());
            } else {
                out.push(c);
            }
        }
        hex(&mut out, part.invalid());
    }
    out
}

/// A path as text, and nothing lost.
pub fn text(path: &Path) -> String {
    escape(path.as_os_str().as_bytes(), |c| c == '\0')
}

/// The path that a text stands for; only if it leads further down and nowhere else.
pub fn path(text: &str) -> Option<PathBuf> {
    let b = text.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && let (Some(high), Some(low)) =
                (b.get(i + 1).copied().and_then(digit), b.get(i + 2).copied().and_then(digit))
        {
            out.push(high << 4 | low);
            i += 3;
        } else {
            out.push(b[i]);
            i += 1;
        }
    }
    let path = PathBuf::from(OsString::from_vec(out));
    hale_apps_common::files::is_plain(&path).then_some(path)
}

/// One name as it is written on the disk.
fn one(name: &[u8]) -> String {
    let mut out = escape(name, |c| c.is_control() || r#"<>:"\|?*"#.contains(c));
    // Windows drops these at the end of a name.
    if let Some(last) = out.pop() {
        match last {
            '.' => out.push_str("%2E"),
            ' ' => out.push_str("%20"),
            other => out.push(other),
        }
    }
    let stem = out.split('.').next().unwrap_or_default().trim_end().to_ascii_uppercase();
    let numbered = |p: &str| {
        stem.strip_prefix(p).is_some_and(|n| n.len() == 1 && n != "0" && digit(n.as_bytes()[0]).is_some_and(|d| d < 10))
    };
    if ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str()) || numbered("COM") || numbered("LPT") {
        let first = out.remove(0);
        out.insert_str(0, &format!("%{:02X}", first as u32));
    }
    if out.len() > LONGEST {
        let sum = blake3::hash(name).to_hex();
        let end =
            Path::new(&out).extension().and_then(|e| e.to_str()).filter(|e| e.len() <= 12).map(|e| format!(".{e}"));
        let end = end.unwrap_or_default();
        let keep = hale_apps_common::files::cut(out.as_ref(), LONGEST - 9 - end.len());
        out = format!("{}~{}{end}", keep.to_string_lossy(), &sum[..8]);
    }
    out
}

/// Where a file is kept on the disk.
pub fn stored(path: &Path) -> PathBuf {
    let names = path.components().filter_map(|c| match c {
        Component::Normal(n) => Some(one(n.as_bytes())),
        _ => None,
    });
    names.collect()
}

/// Two names with the same key are one file for many disks.
pub fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

/// Another place for a file whose name is taken by one that only differs in small and large letters.
pub fn beside(path: &Path, n: u32) -> PathBuf {
    let name = path.file_name().unwrap_or_default();
    path.with_file_name(hale_apps_common::files::numbered(name, n))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    #[test]
    fn names_for_every_computer() {
        for (is, becomes) in [
            ("Tez.pdf", "Tez.pdf"),
            ("ne: bu?.txt", "ne%3A bu%3F.txt"),
            ("son.", "son%2E"),
            ("boşluk ", "boşluk%20"),
            ("aux.txt", "%61ux.txt"),
            ("COM1", "%43OM1"),
            ("com10", "com10"),
            ("%50 indirim", "%2550 indirim"),
            ("%zz", "%zz"),
            ("a/b:c/d", "a/b%3Ac/d"),
        ] {
            assert_eq!(stored(Path::new(is)), Path::new(becomes));
            assert_eq!(path(becomes).as_deref(), Some(Path::new(is)), "and back");
        }
    }

    #[test]
    fn any_bytes_survive_as_text() {
        let strange = Path::new(OsStr::from_bytes(b"k\xff\n%41/\xc3\x28"));
        assert_eq!(path(&text(strange)).as_deref(), Some(strange));
        assert!(text(strange).starts_with("k%FF\n%2541/"));
    }

    #[test]
    fn a_text_from_a_disk_never_leads_out() {
        for bad in ["../x", "/etc/passwd", "a/%2E%2E/x", "", "%2Fetc", "a%00b"] {
            assert_eq!(path(bad), None, "{bad}");
        }
    }

    #[test]
    fn long_names_are_cut_and_stay_different() {
        let (a, b) = (format!("{}1.jpg", ":".repeat(200)), format!("{}2.jpg", ":".repeat(200)));
        let (a, b) = (stored(Path::new(&a)), stored(Path::new(&b)));
        assert!(a != b && a.as_os_str().len() <= LONGEST && a.extension() == Some("jpg".as_ref()));
    }
}
