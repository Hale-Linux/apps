//! What is found, and what happens to it, with real files in a folder of its own.

use hale_apps_common::{files::Root, stop::Stop, testing::Place};
use hale_space::{
    scan::{Places, Report, TRASH, Thing, scan},
    trash::{self, Why},
};
use std::{
    ffi::OsStr,
    fs::{self, File, Permissions},
    os::unix::{
        ffi::OsStrExt,
        fs::{MetadataExt, PermissionsExt, symlink},
    },
    path::{Path, PathBuf},
    process::Command,
};

const YEAR: i64 = 365 * 86_400 * 1_000_000_000;

fn now() -> i64 {
    hale_apps_common::time::now() * 1_000_000
}

/// Looks as if so much time had passed.
fn look(place: &Place, later: i64) -> Report {
    let places = Places { home: place.at("home"), apps: vec![place.at("apps")], now: now() + later };
    scan(&places, &Stop::default(), &mut |_| {}).unwrap()
}

fn home(place: &Place) -> Root {
    fs::create_dir_all(place.at("home")).unwrap();
    Root::open(&place.at("home")).unwrap()
}

fn paths(all: &[Thing]) -> Vec<&Path> {
    all.iter().map(|t| t.path.as_path()).collect()
}

fn noise(size: usize, seed: u64) -> Vec<u8> {
    let mut x = seed | 1;
    let next = || {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        x as u8
    };
    std::iter::repeat_with(next).take(size).collect()
}

fn thing(root: &Root, path: &str) -> Thing {
    let f = root.look(Path::new(path)).unwrap();
    let inside = (f.kind == hale_apps_common::files::Kind::Folder)
        .then(|| hale_space::scan::inside(root, Path::new(path), &Stop::default()).unwrap().0);
    Thing { path: path.into(), identity: f.identity, inside, room: f.room, last: 0 }
}

#[test]
fn everything_is_sorted_into_the_right_group() {
    let p = Place::new("space-groups");
    p.write("home/Videolar/tatil.mp4", noise(60_000_000, 1));
    p.write("home/Videolar/kısa.mp4", noise(2_000_000, 2));
    p.write("home/İndirilenler/kurulum.exe", noise(3_000_000, 3));
    p.write("home/İndirilenler/okunan.pdf", noise(1000, 4));
    p.write("home/.config/user-dirs.dirs", "XDG_DOWNLOAD_DIR=\"$HOME/İndirilenler\"\n");
    let read = format!("<bookmark href=\"file://{}/%C4%B0ndirilenler/okunan.pdf\" x>", p.at("home").display());
    p.write("home/.local/share/recently-used.xbel", read);
    p.write("home/Belgeler/tez.pdf", noise(2_000_000, 5));
    p.write("home/İndirilenler/tez (1).pdf", noise(2_000_000, 5));
    p.write("home/kod/.git/HEAD", "x");
    p.write("home/kod/tez.pdf", noise(2_000_000, 5));
    p.write("home/.var/app/org.eski.Oyun/data/a", noise(5000, 6));
    p.write("home/.var/app/org.yeni.Oyun/data/a", noise(5000, 7));
    p.write("home/.var/app/tuhaf/a", "x");
    p.write("apps/org.yeni.Oyun/current", "");
    let r = look(&p, YEAR);
    assert_eq!(paths(&r.films), [Path::new("Videolar/tatil.mp4")]);
    assert_eq!(paths(&r.left), [Path::new(".var/app/org.eski.Oyun")]);
    let still = paths(&r.still);
    assert!(still.contains(&Path::new("İndirilenler/kurulum.exe")));
    assert!(!still.contains(&Path::new("İndirilenler/okunan.pdf")), "it was opened lately");
    assert_eq!(r.copies.len(), 1);
    assert_eq!(r.copies[0].kept.path, Path::new("Belgeler/tez.pdf"), "the download is the copy");
    assert_eq!(paths(&r.copies[0].others), [Path::new("İndirilenler/tez (1).pdf")], "projects are left alone");
    assert!(r.sizes.films >= 62_000_000 && r.sizes.apps > 0 && r.total > r.free);
    assert!(look(&p, 0).still.is_empty(), "what is new is not old");
}

#[test]
fn nobody_calls_apps_removed_when_nobody_can_tell() {
    let p = Place::new("space-noapps");
    p.write("home/.var/app/org.bir.Oyun/a", "x");
    assert!(look(&p, YEAR).left.is_empty());
}

#[test]
fn links_are_neither_followed_nor_offered() {
    let p = Place::new("space-links");
    p.write("outside/film.mkv", noise(60_000_000, 1));
    p.write("home/Downloads/mine", "x");
    symlink(p.at("outside"), p.at("home/Downloads/there")).unwrap();
    symlink(p.at("outside/film.mkv"), p.at("home/film.mkv")).unwrap();
    symlink(p.at("home"), p.at("home/round")).unwrap();
    // Two names of one file free nothing.
    p.write("home/a.bin", noise(2_000_000, 9));
    fs::hard_link(p.at("home/a.bin"), p.at("home/b.bin")).unwrap();
    let r = look(&p, YEAR);
    assert!(r.films.is_empty() && r.copies.is_empty());
    assert_eq!(paths(&r.still), [Path::new("Downloads/mine")]);
    assert!(r.sizes.films < 1_000_000);
}

#[test]
fn a_trash_that_is_a_link_is_not_used() {
    let p = Place::new("space-trashlink");
    p.write("home/a", "a");
    p.write("outside/files/precious", "x");
    fs::create_dir_all(p.at("home/.local/share")).unwrap();
    symlink(p.at("outside"), p.at("home").join(TRASH)).unwrap();
    let root = home(&p);
    assert!(trash::throw(&root, &thing(&root, "a"), 0).is_err());
    assert!(trash::content(&root).is_empty());
    assert!(trash::empty(&root, &["precious".into()], &Stop::default(), &mut |_| {}).is_err());
    assert!(p.at("home/a").exists() && p.at("outside/files/precious").exists());
}

#[test]
fn strange_names_go_and_come_back() {
    let p = Place::new("space-names");
    let root = home(&p);
    let long = format!("{}.pdf", "ş".repeat(125));
    let bad = OsStr::from_bytes(b"k\xff\xfer\n\"%20.txt");
    let names: Vec<PathBuf> = [OsStr::new(&long), bad, OsStr::new(" "), OsStr::new("-rf"), OsStr::new("a%b")]
        .iter()
        .map(PathBuf::from)
        .collect();
    for n in &names {
        fs::write(p.at("home").join(n), "içerik").unwrap();
        let f = root.look(n).unwrap();
        let t = Thing { path: n.clone(), identity: f.identity, inside: None, room: f.room, last: 0 };
        let gone = trash::throw(&root, &t, 1_700_000_000_000).unwrap();
        assert!(!p.at("home").join(n).exists());
        let mut note = gone.name.clone();
        note.push(".trashinfo");
        let note = fs::read_to_string(p.at("home").join(TRASH).join("info").join(note)).unwrap();
        assert_eq!(note.lines().count(), 3, "{note}");
        assert!(note.starts_with("[Trash Info]\nPath=/"));
        trash::bring_back(&root, &gone).unwrap();
        assert_eq!(fs::read_to_string(p.at("home").join(n)).unwrap(), "içerik");
    }
    assert!(trash::content(&root).is_empty());
}

#[test]
fn what_changed_meanwhile_stays() {
    let p = Place::new("space-changed");
    let root = home(&p);
    p.write("home/a", "one");
    p.write("home/dir/x", "one");
    let (a, dir) = (thing(&root, "a"), thing(&root, "dir"));
    p.write("home/a", "two!");
    p.write("home/dir/new", "just saved");
    assert_eq!(trash::throw(&root, &a, 0), Err(Why::Changed));
    assert_eq!(trash::throw(&root, &dir, 0), Err(Why::Changed));
    // Another file under the same name.
    let a = thing(&root, "a");
    fs::remove_file(p.at("home/a")).unwrap();
    assert_eq!(trash::throw(&root, &a, 0), Err(Why::Gone));
    p.write("home/a", "two!");
    assert_eq!(trash::throw(&root, &a, 0), Err(Why::Changed));
    fs::remove_file(p.at("home/a")).unwrap();
    symlink("dir", p.at("home/a")).unwrap();
    assert_eq!(trash::throw(&root, &a, 0), Err(Why::Changed));
    assert!(trash::content(&root).is_empty());
}

#[test]
fn what_took_the_place_is_not_replaced() {
    let p = Place::new("space-taken");
    let root = home(&p);
    p.write("home/new/a", "old");
    let gone = trash::throw(&root, &thing(&root, "new/a"), 0).unwrap();
    p.write("home/new/a", "new");
    assert_eq!(trash::bring_back(&root, &gone), Err(Why::Taken));
    assert_eq!(fs::read_to_string(p.at("home/new/a")).unwrap(), "new");
    fs::remove_dir_all(p.at("home/new")).unwrap();
    trash::bring_back(&root, &gone).unwrap();
    assert_eq!(fs::read_to_string(p.at("home/new/a")).unwrap(), "old", "the folder is made again");
}

#[test]
fn equal_names_in_the_trash_get_a_number() {
    let p = Place::new("space-equal");
    let root = home(&p);
    let mut all = Vec::new();
    for i in 0..3 {
        p.write("home/a.txt", i.to_string());
        all.push(trash::throw(&root, &thing(&root, "a.txt"), 0).unwrap().name);
    }
    assert_eq!(all, ["a.txt", "a (2).txt", "a (3).txt"]);
}

#[test]
fn emptying_follows_no_link_and_leaves_what_came_later() {
    let p = Place::new("space-empty");
    let root = home(&p);
    p.write("outside/precious", "x");
    p.write("home/dir/a/b/c", noise(3_000_000, 1));
    symlink(p.at("outside"), p.at("home/dir/a/link")).unwrap();
    fs::create_dir(p.at("home/dir/closed")).unwrap();
    p.write("home/dir/closed/x", "x");
    trash::throw(&root, &thing(&root, "dir"), 0).unwrap();
    fs::set_permissions(p.at("home").join(TRASH).join("files/dir/closed"), Permissions::from_mode(0o500)).unwrap();
    let seen = trash::content(&root);
    p.write("home/later", "x");
    trash::throw(&root, &thing(&root, "later"), 0).unwrap();
    let done = trash::empty(&root, &seen, &Stop::default(), &mut |_| {}).unwrap();
    assert_eq!((done.gone, done.stayed), (1, 0));
    assert!(p.at("outside/precious").exists());
    assert_eq!(trash::content(&root), ["later"]);
    assert_eq!(fs::read_dir(p.at("home").join(TRASH).join("info")).unwrap().count(), 1);
}

#[test]
fn a_folder_without_a_bottom_can_be_deleted() {
    let p = Place::new("space-deep");
    let root = home(&p);
    // As deep as this computer lets anybody go.
    let build = "import os\nos.chdir(os.sys.argv[1])\ntry:\n for i in range(3000):\n  os.mkdir('dddddddd');os.chdir('dddddddd')\nexcept OSError: pass\nassert i > 300";
    let place = p.at("home").join(TRASH).join("files/deep");
    fs::create_dir_all(&place).unwrap();
    assert!(Command::new("python3").args(["-c", build]).arg(&place).status().unwrap().success());
    let done = trash::empty(&root, &["deep".into()], &Stop::default(), &mut |_| {}).unwrap();
    assert_eq!((done.gone, done.stayed), (1, 0));
    assert!(trash::content(&root).is_empty());
}

#[test]
fn an_unreadable_folder_is_told_and_not_offered() {
    let p = Place::new("space-rights");
    p.write("home/Downloads/closed/x", "x");
    p.write("home/ok", "x");
    fs::set_permissions(p.at("home/Downloads/closed"), Permissions::from_mode(0o0)).unwrap();
    // Root may read everything.
    if File::open(p.at("home/Downloads/closed/x")).is_err() && p.at("home").metadata().unwrap().uid() != 0 {
        let r = look(&p, YEAR);
        assert_eq!(r.unread, 1);
        assert!(r.still.is_empty());
    }
    fs::set_permissions(p.at("home/Downloads/closed"), Permissions::from_mode(0o700)).unwrap();
}

/// A disk of its own in memory; only on a machine where tests may do that.
struct Disk(PathBuf);

impl Disk {
    fn new(at: PathBuf, size: &str) -> Option<Self> {
        if std::env::var_os("HALE_APPS_MOUNT").is_none() {
            eprintln!("left out: HALE_APPS_MOUNT is not set");
            return None;
        }
        fs::create_dir_all(&at).unwrap();
        let done = Command::new("mount").args(["-t", "tmpfs", "-o", size, "tmpfs"]).arg(&at).status().unwrap();
        assert!(done.success());
        Some(Self(at))
    }
}

impl Drop for Disk {
    fn drop(&mut self) {
        let _ = Command::new("umount").arg("-l").arg(&self.0).status();
    }
}

#[test]
fn a_full_disk_still_lets_things_go() {
    let p = Place::new("space-full");
    let Some(_disk) = Disk::new(p.at("home"), "size=2m") else { return };
    let root = home(&p);
    p.write("home/big", noise(1_000_000, 1));
    p.write("home/.cache/thumbnails/normal/a.png", noise(20_000, 2));
    let big = thing(&root, "big");
    let mut rest = File::create(p.at("home/rest")).unwrap();
    while std::io::Write::write(&mut rest, &[1; 4096]).is_ok() {}
    assert_eq!(fs::write(p.at("home/x"), "x").unwrap_err().raw_os_error(), Some(28));
    let _ = fs::remove_file(p.at("home/x"));
    let gone = trash::throw(&root, &big, 0).expect("the small pictures make room for the note");
    assert!(!p.at("home/.cache/thumbnails/normal/a.png").exists());
    let done = trash::empty(&root, &[gone.name], &Stop::default(), &mut |_| {}).unwrap();
    assert!(done.freed >= 1_000_000);
}

#[test]
fn without_any_room_the_file_stays_where_it_is() {
    let p = Place::new("space-full2");
    let Some(_disk) = Disk::new(p.at("home"), "size=1m") else { return };
    let root = home(&p);
    p.write("home/big", noise(500_000, 1));
    let big = thing(&root, "big");
    let mut rest = File::create(p.at("home/rest")).unwrap();
    while std::io::Write::write(&mut rest, &[1; 4096]).is_ok() {}
    assert_eq!(trash::throw(&root, &big, 0), Err(Why::Full));
    assert_eq!(fs::read(p.at("home/big")).unwrap(), noise(500_000, 1));
}

#[test]
fn another_disk_inside_the_home_folder_is_left_alone() {
    let p = Place::new("space-other");
    fs::create_dir_all(p.at("home/Downloads/usb")).unwrap();
    let Some(_disk) = Disk::new(p.at("home/Downloads/usb"), "size=80m") else { return };
    p.write("home/Downloads/usb/film.mkv", noise(60_000_000, 1));
    let r = look(&p, YEAR);
    assert!(r.films.is_empty() && r.still.is_empty());
}
