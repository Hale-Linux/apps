//! What the desktop does for a program: choose files, show them, open an address, put text into the
//! clipboard, say something at the edge of the screen.

use crate::bus::{Buses, Options, Peer, Trouble, Which};
use hale_ui::{Lang, Words};
use serde_json::Value;
use std::{
    ffi::OsString,
    io::Write,
    os::unix::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use zbus::wire::Variant;

const PORTAL: Peer<'static> = Peer {
    name: "org.freedesktop.portal.Desktop",
    path: "/org/freedesktop/portal/desktop",
    interface: "org.freedesktop.portal.FileChooser",
};
const FILES: Peer<'static> = Peer {
    name: "org.freedesktop.FileManager1",
    path: "/org/freedesktop/FileManager1",
    interface: "org.freedesktop.FileManager1",
};
const NOTES: Peer<'static> = Peer {
    name: "org.freedesktop.Notifications",
    path: "/org/freedesktop/Notifications",
    interface: "org.freedesktop.Notifications",
};

/// What shall be chosen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Choose {
    /// Any number of files.
    Files,
    /// One folder.
    Folder,
}

/// Lets the person choose in the window of the desktop, and waits for it. Nothing chosen is an empty list.
pub fn choose(buses: &Buses, what: Choose, title: &Words, lang: Lang) -> Result<Vec<PathBuf>, Trouble> {
    let line = buses.line(Which::Session)?;
    let token = format!("hale{}", std::process::id());
    // The answer can come before the call returns, so the place where it will come is worked out before.
    let name = line.name().trim_start_matches(':').replace('.', "_");
    let request = format!("/org/freedesktop/portal/desktop/request/{name}/{token}");
    zbus::block_on(async {
        let rule = "type='signal',interface='org.freedesktop.portal.Request',member='Response'".to_owned();
        let mut ear = line.hear(&[rule]).await.map_err(|e| Trouble::Failed(e.to_string()))?;
        let mut options: Options<'_> = Options::new();
        options.insert("handle_token", Variant::from(token.as_str()));
        match what {
            Choose::Files => options.insert("multiple", Variant::from(true)),
            Choose::Folder => options.insert("directory", Variant::from(true)),
        };
        let answer = line.call_async(&PORTAL, "OpenFile", &("", title.get(lang), options)).await?;
        let place = answer.first().and_then(Value::as_str).unwrap_or(&request).to_owned();
        while let Some(said) = ear.next().await {
            if said.path == place || said.path == request {
                return Ok(chosen(&said.body));
            }
        }
        Err(Trouble::Silent)
    })
}

/// Reads the answer of the portal: a number that is 0 when something was chosen, and the addresses.
fn chosen(body: &[Value]) -> Vec<PathBuf> {
    if body.first().and_then(Value::as_u64) != Some(0) {
        return Vec::new();
    }
    let uris = body.get(1).and_then(|r| r.get("uris")).and_then(Value::as_array);
    uris.into_iter().flatten().filter_map(Value::as_str).filter_map(path_of).collect()
}

/// The file that an address means, if it is one of this computer.
pub fn path_of(address: &str) -> Option<PathBuf> {
    let rest = address.strip_prefix("file://")?;
    let rest = &rest[rest.find('/')?..];
    let bytes = unescaped(rest.as_bytes())?;
    (!bytes.contains(&0)).then(|| OsString::from_vec(bytes).into())
}

fn unescaped(text: &[u8]) -> Option<Vec<u8>> {
    let mut all = Vec::with_capacity(text.len());
    let mut i = 0;
    while i < text.len() {
        if text[i] == b'%' {
            let hex = std::str::from_utf8(text.get(i + 1..i + 3)?).ok()?;
            all.push(u8::from_str_radix(hex, 16).ok()?);
            i += 3;
        } else {
            all.push(text[i]);
            i += 1;
        }
    }
    Some(all)
}

/// A path with everything but plain letters, digits and a few signs written in the long form, as in the
/// address of a file and in the trash.
pub fn escaped(path: &Path) -> String {
    let mut all = String::new();
    for b in path.as_os_str().as_bytes() {
        if b.is_ascii_alphanumeric() || b"/-._~".contains(b) {
            all.push(char::from(*b));
        } else {
            all.push_str(&format!("%{b:02X}"));
        }
    }
    all
}

/// Shows files in the file manager.
pub fn show(buses: &Buses, paths: &[&Path]) -> Result<(), Trouble> {
    let all: Vec<String> = paths.iter().map(|p| format!("file://{}", escaped(p))).collect();
    buses.line(Which::Session)?.call(&FILES, "ShowItems", &(all, "")).map(|_| ())
}

/// Opens a folder in the file manager.
pub fn open_folder(buses: &Buses, path: &Path) -> Result<(), Trouble> {
    let all = vec![format!("file://{}", escaped(path))];
    buses.line(Which::Session)?.call(&FILES, "ShowFolders", &(all, "")).map(|_| ())
}

/// Opens an address of the web in the browser. Nothing else is opened.
pub fn open_address(buses: &Buses, address: &str) -> Result<(), Trouble> {
    if !is_web(address) {
        return Err(Trouble::Failed("not an address of the web".into()));
    }
    let peer = Peer { interface: "org.freedesktop.portal.OpenURI", ..PORTAL };
    let options: Options<'_> = Options::new();
    buses.line(Which::Session)?.call(&peer, "OpenURI", &("", address, options)).map(|_| ())
}

/// Whether a text is one address of the web and nothing more.
pub fn is_web(text: &str) -> bool {
    let low = text.get(..8).unwrap_or(text).to_ascii_lowercase();
    let rest =
        if low.starts_with("https://") { text.get(8..) } else { text.get(7..).filter(|_| low.starts_with("http://")) };
    let fine = |c: char| !c.is_control() && !c.is_whitespace() && !"\"<>\\^`{|}".contains(c);
    text.len() <= 4096 && rest.is_some_and(|r| !r.is_empty() && !r.starts_with(['/', ':', '@']) && r.chars().all(fine))
}

/// Puts text into the clipboard. The helper stays in the background as long as the text is wanted there.
pub fn copy(text: &str) -> std::io::Result<()> {
    let mut child = Command::new("wl-copy")
        .args(["--type", "text/plain;charset=utf-8"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()?;
    child.stdin.take().map_or(Ok(()), |mut to| to.write_all(text.as_bytes()))?;
    child.wait()?.success().then_some(()).ok_or_else(|| std::io::Error::other("wl-copy failed"))
}

/// Starts a program that lives on its own.
pub fn launch(program: &str, args: &[&str]) -> std::io::Result<()> {
    // A thread waits for it, so that nothing of it is left over when it ends.
    let mut child =
        Command::new(program).args(args).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn()?;
    std::thread::spawn(move || child.wait());
    Ok(())
}

/// Says something at the edge of the screen, in the name of this program.
pub fn notify(buses: &Buses, id: &str, title: &str, text: &str) -> Result<(), Trouble> {
    let hints: Options<'_> = Options::from([("desktop-entry", Variant::from(id)), ("urgency", Variant::from(0u8))]);
    let body = ("Hale", 0u32, id, title, text, Vec::<&str>::new(), hints, -1i32);
    buses.line(Which::Session)?.call(&NOTES, "Notify", &body).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn addresses_of_files_are_read_and_written() {
        let path = Path::new("/home/a/Tatil fotoğrafı #1%.jpg");
        let written = format!("file://{}", escaped(path));
        assert_eq!(written, "file:///home/a/Tatil%20foto%C4%9Fraf%C4%B1%20%231%25.jpg");
        assert_eq!(path_of(&written).as_deref(), Some(path));
        assert_eq!(path_of("file://localhost/a%20b"), Some("/a b".into()));
        for bad in ["http://a/b", "file://", "file:///a%0", "file:///a%zz", "file:///a%00b"] {
            assert_eq!(path_of(bad), None, "{bad}");
        }
    }

    #[test]
    fn an_answer_without_a_choice_is_empty() {
        assert_eq!(chosen(&[json!(1), json!({})]), Vec::<PathBuf>::new());
        assert_eq!(chosen(&[json!(0), json!({"uris": ["file:///a", "smb://b/c"]})]), [PathBuf::from("/a")]);
        assert_eq!(chosen(&[]), Vec::<PathBuf>::new());
    }

    #[test]
    fn only_addresses_of_the_web_are_opened() {
        for good in ["https://halelinux.org", "HTTP://a.b/c?d=e#f", "https://tr.wikipedia.org/wiki/Güneş"] {
            assert!(is_web(good), "{good}");
        }
        for bad in [
            "",
            "https://",
            "file:///etc/passwd",
            "javascript:alert(1)",
            "https://a b",
            "http:///x",
            "bak: https://a.b",
        ] {
            assert!(!is_web(bad), "{bad}");
        }
    }
}
