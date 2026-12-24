//! The disks that are plugged in, as UDisks2 knows them.
//!
//! Only disks that can be taken away are ever shown: a copy on the disk that is inside the computer
//! would be lost with it.

use hale_apps_common::bus::{Buses, Line, Options, Peer, Trouble, Which, path_of};
use hale_ui::Words;
use serde_json::{Map, Value};
use std::{collections::HashMap, path::PathBuf, time::Duration};
use zbus::wire::Variant;

const NAME: &str = "org.freedesktop.UDisks2";
const ROOT: &str = "/org/freedesktop/UDisks2";
const BLOCK: &str = "org.freedesktop.UDisks2.Block";
const FILES: &str = "org.freedesktop.UDisks2.Filesystem";
const LOCKED: &str = "org.freedesktop.UDisks2.Encrypted";
const DRIVE: &str = "org.freedesktop.UDisks2.Drive";
const TABLE: &str = "org.freedesktop.UDisks2.PartitionTable";

/// Whether somebody who finds the disk can read it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cover {
    /// Anybody can read it.
    Open,
    /// It has a password and is unlocked.
    Unlocked,
    /// It has a password and is locked.
    Locked,
    /// There is nothing on it that this computer can read.
    Blank,
}

/// A disk that can be taken away.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Disk {
    /// The object that holds the files, or the locked one.
    pub object: String,
    /// The object that is formatted or locked: the outer one of an encrypted disk.
    pub outer: String,
    /// The drive it is on.
    pub drive: String,
    /// What people call it.
    pub name: String,
    /// The size in bytes.
    pub size: u64,
    /// Where it can be opened, if it is.
    pub mount: Option<PathBuf>,
    /// Who can read it.
    pub cover: Cover,
    /// It cannot be written to.
    pub sealed: bool,
    /// What tells this disk from every other.
    pub uuid: String,
}

type Objects = HashMap<String, Map<String, Value>>;

fn get<'v>(o: &'v Map<String, Value>, interface: &str, name: &str) -> Option<&'v Value> {
    o.get(interface)?.get(name)
}

fn text(o: &Map<String, Value>, interface: &str, name: &str) -> String {
    get(o, interface, name).and_then(Value::as_str).unwrap_or_default().trim().to_owned()
}

fn is(o: &Map<String, Value>, interface: &str, name: &str) -> bool {
    get(o, interface, name).and_then(Value::as_bool).unwrap_or_default()
}

/// Finds the disks among everything UDisks2 knows.
fn read(all: &Objects) -> Vec<Disk> {
    let mut found = Vec::new();
    for (path, o) in all {
        if !o.contains_key(BLOCK) || is(o, BLOCK, "HintIgnore") || text(o, BLOCK, "CryptoBackingDevice").len() > 1 {
            continue;
        }
        let drive_path = text(o, BLOCK, "Drive");
        let Some(drive) = all.get(&drive_path) else { continue };
        let away = is(drive, DRIVE, "Removable") || text(drive, DRIVE, "ConnectionBus") == "usb";
        let size = get(o, BLOCK, "Size").and_then(Value::as_u64).unwrap_or_default();
        // HintSystem is what UDisks2 says about disks inside the computer. A small one is a leftover of an
        // installation medium.
        if !away || is(o, BLOCK, "HintSystem") || size < 64 << 20 || is(drive, DRIVE, "Optical") {
            continue;
        }
        let locked = o.contains_key(LOCKED);
        let inner = locked.then(|| all.iter().find(|(_, i)| text(i, BLOCK, "CryptoBackingDevice") == *path)).flatten();
        let (object, files) = inner.map_or((path, o), |(p, i)| (p, i));
        let cover = match (locked, inner.is_some(), files.contains_key(FILES)) {
            (true, false, _) => Cover::Locked,
            (true, true, _) => Cover::Unlocked,
            (false, _, true) => Cover::Open,
            // A disk with parts is shown by its parts.
            (false, _, false) if o.contains_key(TABLE) => continue,
            (false, _, false) => Cover::Blank,
        };
        let mount =
            get(files, FILES, "MountPoints").and_then(Value::as_array).and_then(|m| m.first()).and_then(path_of);
        let label = Some(text(files, BLOCK, "IdLabel")).filter(|l| !l.is_empty());
        let model = || {
            let all = format!("{} {}", text(drive, DRIVE, "Vendor"), text(drive, DRIVE, "Model"));
            Some(all.trim().to_owned()).filter(|a| !a.is_empty())
        };
        found.push(Disk {
            object: object.clone(),
            outer: path.clone(),
            drive: drive_path,
            name: hale_apps_common::shown(&label.or_else(model).unwrap_or_else(|| "USB".into())),
            size,
            mount,
            cover,
            sealed: is(o, BLOCK, "ReadOnly"),
            uuid: text(o, BLOCK, "IdUUID"),
        });
    }
    found.sort_by(|a, b| a.outer.cmp(&b.outer));
    found
}

/// The way to the disks.
pub struct Disks(Line);

fn no_questions() -> Options<'static> {
    Options::new()
}

impl Disks {
    /// Connects.
    pub fn at(buses: &Buses) -> Result<Self, Trouble> {
        buses.line(Which::System).map(Self)
    }

    /// The disks that are plugged in now.
    pub fn list(&self) -> Result<Vec<Disk>, Trouble> {
        let peer = Peer { name: NAME, path: ROOT, interface: "org.freedesktop.DBus.ObjectManager" };
        match self.0.call(&peer, "GetManagedObjects", &())?.into_iter().next() {
            Some(Value::Object(all)) => {
                Ok(read(&all.into_iter().filter_map(|(k, v)| Some((k, v.as_object()?.clone()))).collect()))
            }
            other => Err(Trouble::Failed(format!("GetManagedObjects answered {other:?}"))),
        }
    }

    /// Opens a disk and tells where.
    pub fn mount(&self, disk: &Disk) -> Result<PathBuf, Trouble> {
        if let Some(at) = &disk.mount {
            return Ok(at.clone());
        }
        let peer = Peer { name: NAME, path: &disk.object, interface: FILES };
        self.0.text(&peer, "Mount", &(no_questions(),)).map(PathBuf::from)
    }

    /// Unlocks a disk with its password.
    pub fn unlock(&self, disk: &Disk, password: &str) -> Result<(), Trouble> {
        let peer = Peer { name: NAME, path: &disk.outer, interface: LOCKED };
        self.0.call(&peer, "Unlock", &(password, no_questions())).map(drop)
    }

    /// Closes a disk so that it can be pulled out.
    pub fn eject(&self, disk: &Disk) -> Result<(), Trouble> {
        if disk.mount.is_some() {
            let peer = Peer { name: NAME, path: &disk.object, interface: FILES };
            self.0.call(&peer, "Unmount", &(no_questions(),))?;
        }
        if disk.cover == Cover::Unlocked {
            self.0.call(&Peer { name: NAME, path: &disk.outer, interface: LOCKED }, "Lock", &(no_questions(),))?;
        }
        // Card readers cannot be switched off; the disk is safe to pull out all the same.
        let _ = self.0.call(&Peer { name: NAME, path: &disk.drive, interface: DRIVE }, "PowerOff", &(no_questions(),));
        Ok(())
    }

    /// Erases a disk and sets it up anew, with a password if one is given.
    pub fn prepare(&self, disk: &Disk, name: &str, password: Option<&str>) -> Result<(), Trouble> {
        // The list may be old, and another disk may have taken this place.
        let now = self.list()?.into_iter().find(|d| d.outer == disk.outer);
        if !now.is_some_and(|d| (d.uuid.as_str(), d.size, d.drive.as_str()) == (&disk.uuid, disk.size, &disk.drive)) {
            return Err(Trouble::Said(crate::say::other_disk()));
        }
        if let Some(at) = &disk.mount {
            let peer = Peer { name: NAME, path: &disk.object, interface: FILES };
            self.0
                .call(&peer, "Unmount", &(no_questions(),))
                .inspect_err(|_| eprintln!("hale-backup: {} is in use", at.display()))?;
        }
        if disk.cover == Cover::Unlocked {
            self.0.call(&Peer { name: NAME, path: &disk.outer, interface: LOCKED }, "Lock", &(no_questions(),))?;
        }
        let mut options: Options<'_> = HashMap::from([
            ("label", Variant::from(name)),
            ("take-ownership", Variant::from(true)),
            ("update-partition-type", Variant::from(true)),
        ]);
        if let Some(password) = password {
            options.insert("encrypt.passphrase", Variant::from(password));
            options.insert("encrypt.type", Variant::from("luks2"));
        }
        let peer = Peer { name: NAME, path: &disk.outer, interface: BLOCK };
        self.0.call(&peer, "Format", &("ext4", options)).map(drop)
    }
}

/// Calls `act` whenever a disk comes, goes, or changes; it says whether it wants to hear more.
pub fn watch(buses: &Buses, act: impl FnMut() -> bool + Send + 'static) {
    let rules = vec![format!("type='signal',sender='{NAME}',path_namespace='{ROOT}'")];
    buses.changes(Which::System, rules, Duration::from_millis(300), act);
}

/// What to say when a password was wrong.
pub fn is_wrong_password(t: &Trouble) -> bool {
    matches!(t, Trouble::Failed(why) if why.to_lowercase().contains("passphrase") || why.contains("Operation not permitted"))
}

/// Words for a trouble with a disk.
pub fn words(t: &Trouble) -> Words {
    match t {
        Trouble::Failed(why) if why.contains("busy") || why.contains("in use") => hale_ui::t(
            "Disk şu anda kullanılıyor. Üzerindeki açık dosyaları kapatıp yeniden dene.",
            "The disk is in use. Close the files that are open on it and try again.",
        ),
        other => other.words(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn objects(v: Value) -> Objects {
        v.as_object().unwrap().iter().map(|(k, v)| (k.clone(), v.as_object().unwrap().clone())).collect()
    }

    #[test]
    fn only_disks_that_can_be_taken_away_are_shown() {
        let usb = json!({DRIVE: {"Removable": true, "ConnectionBus": "usb", "Vendor": "SanDisk", "Model": "Ultra"}});
        let inside = json!({DRIVE: {"Removable": false, "ConnectionBus": "", "Model": "NVMe"}});
        let gb = 1_000_000_000u64;
        let all = objects(json!({
            "/d/usb": usb, "/d/in": inside,
            "/b/sda": {BLOCK: {"Drive": "/d/usb", "Size": 64 * gb}, TABLE: {}},
            "/b/sda1": {BLOCK: {"Drive": "/d/usb", "Size": 63 * gb, "IdLabel": "FOTO", "IdUUID": "1"}, FILES: {"MountPoints": [[47, 109, 0]]}},
            "/b/sda2": {BLOCK: {"Drive": "/d/usb", "Size": 63 * gb}, LOCKED: {}},
            "/b/dm": {BLOCK: {"Drive": "/", "Size": 63 * gb, "CryptoBackingDevice": "/b/sda3", "IdLabel": "Yedek"}, FILES: {"MountPoints": []}},
            "/b/sda3": {BLOCK: {"Drive": "/d/usb", "Size": 63 * gb, "CryptoBackingDevice": "/"}, LOCKED: {}},
            "/b/sda4": {BLOCK: {"Drive": "/d/usb", "Size": 1000}, FILES: {}},
            "/b/nvme": {BLOCK: {"Drive": "/d/in", "Size": 500 * gb}, FILES: {}},
            "/b/odd": {BLOCK: {"Drive": "/d/usb", "HintSystem": true, "Size": 500 * gb}, FILES: {}},
        }));
        let found = read(&all);
        let got: Vec<_> = found.iter().map(|d| (d.name.as_str(), d.cover, d.object.as_str())).collect();
        assert_eq!(
            got,
            [
                ("FOTO", Cover::Open, "/b/sda1"),
                ("SanDisk Ultra", Cover::Locked, "/b/sda2"),
                ("Yedek", Cover::Unlocked, "/b/dm")
            ]
        );
        assert_eq!(found[0].mount.as_deref(), Some("/m".as_ref()));
    }
}
