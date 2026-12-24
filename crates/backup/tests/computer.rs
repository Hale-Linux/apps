//! The whole way from a question to the disk, with a UDisks2 that only pretends.

use hale_apps_common::{
    bus::Buses,
    testing::{Daemon, Place},
};
use hale_backup::{
    disks::{Cover, Disk},
    run::End,
    state::State,
    work::{Ask, Backend, Computer, Places, To, Told, remind},
};
use hale_ui::{Lang, Secret};
use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, channel},
    },
    time::Duration,
};
use zbus::{
    Connection, block_on,
    connection::Builder,
    fdo, interface,
    wire::{OwnedObjectPath, OwnedVariant, Variant},
};

const DAY: i64 = 86_400_000;
const PART: &str = "/org/freedesktop/UDisks2/block_devices/sda1";
const DRIVE: &str = "/org/freedesktop/UDisks2/drives/Stick";

#[derive(Default)]
struct Stick {
    at: PathBuf,
    mounted: bool,
    locked: bool,
    busy: bool,
    uuid: String,
    log: Vec<String>,
}

type Shared = Arc<Mutex<Stick>>;
type Properties = HashMap<String, OwnedVariant>;

fn own(v: Variant<'_>) -> OwnedVariant {
    v.try_into_owned().unwrap()
}

struct Manager(Shared);

#[interface(name = "org.freedesktop.DBus.ObjectManager")]
impl Manager {
    fn get_managed_objects(&self) -> HashMap<OwnedObjectPath, HashMap<String, Properties>> {
        let s = self.0.lock().unwrap();
        let text = |t: &str| own(Variant::from(t));
        let block = Properties::from([
            ("Drive".into(), text(DRIVE)),
            ("Size".into(), own(Variant::from(64_000_000_000u64))),
            ("IdLabel".into(), text("FOTO")),
            ("IdUUID".into(), text(&s.uuid)),
            ("CryptoBackingDevice".into(), text("/")),
        ]);
        let mut at = s.at.to_str().unwrap().as_bytes().to_vec();
        at.push(0);
        let points: Vec<Vec<u8>> = if s.mounted { vec![at] } else { vec![] };
        let files = Properties::from([("MountPoints".into(), own(Variant::from(points)))]);
        let drive = Properties::from([("Removable".into(), own(Variant::from(true)))]);
        let kind = if s.locked { "org.freedesktop.UDisks2.Encrypted" } else { "org.freedesktop.UDisks2.Filesystem" };
        HashMap::from([
            (
                PART.try_into().unwrap(),
                HashMap::from([("org.freedesktop.UDisks2.Block".into(), block), (kind.into(), files)]),
            ),
            (DRIVE.try_into().unwrap(), HashMap::from([("org.freedesktop.UDisks2.Drive".into(), drive)])),
        ])
    }
}

struct Files(Shared);

#[interface(name = "org.freedesktop.UDisks2.Filesystem")]
impl Files {
    fn mount(&self, _options: HashMap<String, OwnedVariant>) -> String {
        let mut s = self.0.lock().unwrap();
        s.mounted = true;
        s.log.push("mount".into());
        s.at.display().to_string()
    }

    fn unmount(&self, _options: HashMap<String, OwnedVariant>) -> fdo::Result<()> {
        let mut s = self.0.lock().unwrap();
        s.log.push("unmount".into());
        if s.busy {
            return Err(fdo::Error::Failed("Error unmounting: target is busy".into()));
        }
        s.mounted = false;
        Ok(())
    }
}

struct Block(Shared);

#[interface(name = "org.freedesktop.UDisks2.Block")]
impl Block {
    fn format(&self, kind: String, options: HashMap<String, OwnedVariant>) {
        let mut names: Vec<_> = options.keys().cloned().collect();
        names.sort();
        self.0.lock().unwrap().log.push(format!("format {kind} {}", names.join(" ")));
    }
}

struct Encrypted(Shared);

#[interface(name = "org.freedesktop.UDisks2.Encrypted")]
impl Encrypted {
    fn unlock(&self, password: String, _options: HashMap<String, OwnedVariant>) -> fdo::Result<OwnedObjectPath> {
        if password != "doğru parola" {
            return Err(fdo::Error::Failed("Error unlocking: Failed to activate device: Incorrect passphrase".into()));
        }
        self.0.lock().unwrap().locked = false;
        Ok(PART.try_into().unwrap())
    }
}

struct Drive(Shared);

#[interface(name = "org.freedesktop.UDisks2.Drive")]
impl Drive {
    fn power_off(&self, _options: HashMap<String, OwnedVariant>) {
        self.0.lock().unwrap().log.push("off".into());
    }
}

struct Notices(Shared);

#[interface(name = "org.freedesktop.Notifications")]
impl Notices {
    #[allow(clippy::too_many_arguments)] // that is how the desktop wants it
    fn notify(
        &self,
        _app: String,
        _replaces: u32,
        _icon: String,
        title: String,
        _text: String,
        _actions: Vec<String>,
        _hints: HashMap<String, OwnedVariant>,
        _timeout: i32,
    ) -> u32 {
        self.0.lock().unwrap().log.push(title);
        1
    }
}

struct World {
    p: Place,
    stick: Shared,
    computer: Computer,
    ears: Receiver<Told>,
    buses: Buses,
    places: Places,
    service: Connection,
    _daemon: Daemon,
}

fn world(name: &str) -> World {
    let p = Place::new(&format!("computer-{name}"));
    fs::create_dir_all(p.at("home")).unwrap();
    fs::create_dir_all(p.at("disk")).unwrap();
    let daemon = Daemon::start(name);
    let stick: Shared = Arc::new(Mutex::new(Stick { at: p.at("disk"), uuid: "AB-12".into(), ..Stick::default() }));
    let service = Builder::address(&*daemon.address)
        .name("org.freedesktop.UDisks2")
        .name("org.freedesktop.Notifications")
        .serve_at("/org/freedesktop/UDisks2", Manager(stick.clone()))
        .serve_at(PART, Files(stick.clone()))
        .serve_at(PART, Block(stick.clone()))
        .serve_at(PART, Encrypted(stick.clone()))
        .serve_at(DRIVE, Drive(stick.clone()))
        .serve_at("/org/freedesktop/Notifications", Notices(stick.clone()));
    let service = block_on(service.build()).unwrap();
    let buses = Buses::at(&daemon.address);
    let places = Places { home: p.at("home"), state: p.at("state/backup.json"), name: "Ada · dizüstü".into() };
    let mut computer = Computer::new(Some(places.clone()), buses.clone());
    let (say, ears) = channel();
    computer.begin(Arc::new(move |t| drop(say.send(t))), Lang::Tr);
    World { p, stick, computer, ears, buses, places, service, _daemon: daemon }
}

impl World {
    /// Asks, and waits for the answer that `take` understands.
    fn ask<T>(&mut self, ask: Ask, take: impl Fn(Told) -> Option<T>) -> T {
        self.computer.ask(ask);
        loop {
            match self.ears.recv_timeout(Duration::from_secs(20)).expect("no answer") {
                Told::Trouble(words) => panic!("{words:?}"),
                told => {
                    if let Some(t) = take(told) {
                        return t;
                    }
                }
            }
        }
    }

    fn disk(&mut self) -> Disk {
        self.ask(Ask::Disks, |t| if let Told::Disks(d) = t { Some(d) } else { None }).remove(0)
    }

    fn log(&self) -> Vec<String> {
        std::mem::take(&mut self.stick.lock().unwrap().log)
    }
}

#[test]
fn from_the_stick_to_the_files_and_back() {
    let mut w = world("whole");
    w.p.write("home/Belgeler/tez.txt", "tez");
    let disk = w.disk();
    assert_eq!((disk.name.as_str(), disk.cover, &disk.mount), ("FOTO", Cover::Open, &None));
    let out = w.ask(Ask::Start(disk.clone()), |t| if let Told::Backed(o) = t { Some(o) } else { None });
    assert_eq!((out.end, out.copied), (End::Done, 1));
    let state = State::read(&w.places.state);
    assert_eq!((state.stores.len(), state.last.as_ref().unwrap().uuid.as_str()), (1, "AB-12"));
    assert!(w.p.at("disk/Hale Yedek/Ada · dizüstü/Dosyalar/Belgeler/tez.txt").exists());
    let out = w.ask(Ask::Start(disk.clone()), |t| if let Told::Backed(o) = t { Some(o) } else { None });
    assert_eq!(out.copied, 0);
    let (mount, all) = w.ask(Ask::Find(disk), |t| if let Told::Found(m, a) = t { Some((m, a)) } else { None });
    assert_eq!(all.len(), 1, "the same backup goes on");
    let open = Ask::Open(mount.clone(), all[0].0.clone());
    let content = w.ask(open, |t| if let Told::Content(c) = t { Some(c) } else { None });
    fs::remove_file(w.p.at("home/Belgeler/tez.txt")).unwrap();
    let back = Ask::Restore(mount, all[0].0.clone(), content.inside(Path::new("")), To::Home);
    let (out, place) = w.ask(back, |t| if let Told::Restored(o, p) = t { Some((o, p)) } else { None });
    assert_eq!((out.back.len(), place), (1, w.p.at("home")));
    assert_eq!(fs::read_to_string(w.p.at("home/Belgeler/tez.txt")).unwrap(), "tez");
}

#[test]
fn a_disk_in_use_is_not_closed_and_the_person_hears_why() {
    let mut w = world("eject");
    w.stick.lock().unwrap().mounted = true;
    let disk = w.disk();
    w.stick.lock().unwrap().busy = true;
    let take = |t| if let Told::Ejected(r) = t { Some(r) } else { None };
    let why = w.ask(Ask::Eject(disk.clone()), take).unwrap_err();
    assert!(why.tr.contains("kullanılıyor"), "{why:?}");
    assert_eq!(w.log(), ["unmount"], "it is not switched off either");
    w.stick.lock().unwrap().busy = false;
    w.ask(Ask::Eject(disk), take).unwrap();
    assert_eq!(w.log(), ["unmount", "off"]);
}

#[test]
fn only_the_disk_that_was_shown_is_erased() {
    let mut w = world("prepare");
    let disk = w.disk();
    let take = |t| if let Told::Prepared(r) = t { Some(r) } else { None };
    let password = Secret::new("uzun bir parola".into());
    w.stick.lock().unwrap().uuid = "another".into();
    assert!(w.ask(Ask::Prepare(disk.clone(), password.clone()), take).is_err());
    assert!(w.log().is_empty(), "nothing was touched");
    w.stick.lock().unwrap().uuid = disk.uuid.clone();
    w.ask(Ask::Prepare(disk, password), take).unwrap();
    assert_eq!(w.log(), ["format ext4 encrypt.passphrase encrypt.type label take-ownership update-partition-type"]);
}

#[test]
fn a_locked_disk_opens_with_the_right_password_only() {
    let mut w = world("unlock");
    w.stick.lock().unwrap().locked = true;
    let disk = w.disk();
    assert_eq!(disk.cover, Cover::Locked);
    let take = |t| if let Told::Unlocked(r) = t { Some(r) } else { None };
    let why = w.ask(Ask::Unlock(disk.clone(), Secret::new("yanlış".into())), take).unwrap_err();
    assert!(why.tr.contains("doğru değil"), "{why:?}");
    w.ask(Ask::Unlock(disk, Secret::new("doğru parola".into())), take).unwrap();
}

#[test]
fn it_reminds_once() {
    let mut w = world("remind");
    let now = hale_apps_common::time::now();
    assert!(!remind(&w.places, &w.buses, Lang::Tr, now), "nobody made a backup yet");
    let disk = w.disk();
    w.ask(Ask::Start(disk), |t| if let Told::Backed(o) = t { Some(o) } else { None });
    w.log();
    assert!(!remind(&w.places, &w.buses, Lang::Tr, now + DAY));
    assert!(remind(&w.places, &w.buses, Lang::Tr, now + 9 * DAY));
    assert!(!remind(&w.places, &w.buses, Lang::Tr, now + 10 * DAY));
    assert_eq!(w.log(), ["Son yedek 9 gün önce"]);
}

#[test]
fn a_disk_that_comes_is_seen_without_asking() {
    let w = world("comes");
    let from = w.service.clone();
    // The window listens a moment after it opened.
    let seen = (0..50).any(|_| {
        let said = from.emit_signal(None::<&str>, PART, "org.freedesktop.DBus.Properties", "PropertiesChanged", &());
        block_on(said).unwrap();
        std::iter::from_fn(|| w.ears.recv_timeout(Duration::from_millis(400)).ok())
            .any(|t| matches!(t, Told::Disks(d) if d.len() == 1))
    });
    assert!(seen);
}
