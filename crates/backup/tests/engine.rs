//! The backup and the way back, with real files, and everything that can go wrong with them.

use hale_apps_common::{files::Root, stop::Stop, testing::Place};
use hale_backup::{
    restore::{self, From, restore},
    run::{Choice, End, Outcome, Progress, Why, check, run},
    store::{Entry, Kept, Store, find},
};
use hale_ui::Lang;
use std::{
    fs::{self, File, FileTimes, Permissions},
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

const NOW: i64 = 1_790_000_000_000;
const DAY: i64 = 86_400_000;

struct World {
    p: Place,
    base: PathBuf,
}

impl World {
    fn new(name: &str) -> Self {
        let p = Place::new(&format!("backup-{name}"));
        fs::create_dir_all(p.at("home")).unwrap();
        fs::create_dir_all(p.at("disk")).unwrap();
        Self::on(p)
    }

    fn on(p: Place) -> Self {
        let base = Store::create(&p.at("disk"), "Ada · dizüstü", Lang::Tr).unwrap().base;
        Self { p, base }
    }

    fn store(&self) -> Store {
        // A program that another test starts holds the lock for a moment, too.
        for _ in 0..100 {
            if let Some(store) = Store::open(&self.p.at("disk"), &self.base, true).unwrap() {
                return store;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the backup stays locked")
    }

    fn home(&self) -> Root {
        Root::open(&self.p.at("home")).unwrap()
    }

    fn run_at(&self, now: i64) -> Outcome {
        run(&self.home(), &mut self.store(), Choice::default(), now, &Stop::default(), &mut |_| {})
    }

    fn run(&self) -> Outcome {
        let out = self.run_at(NOW);
        assert_eq!(out.end, End::Done);
        out
    }

    fn kept(&self, path: &str) -> PathBuf {
        self.p.at("disk").join(&self.base).join("Dosyalar").join(path)
    }

    fn read(&self, path: &str) -> String {
        fs::read_to_string(self.kept(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    fn back(&self, to: &str) -> restore::Outcome {
        let store = Store::open(&self.p.at("disk"), &self.base, false).unwrap().unwrap();
        let all: Vec<(PathBuf, Entry, From)> =
            store.entries.iter().map(|(p, e)| (p.clone(), e.clone(), From::Now)).collect();
        fs::create_dir_all(self.p.at(to)).unwrap();
        restore(&store, &Root::open(&self.p.at(to)).unwrap(), &all, "yedekten", &Stop::default(), &mut |_, _| {})
    }
}

/// Changes a file and its time, as time would do.
fn change(path: &Path, content: &str, later: u64) {
    fs::write(path, content).unwrap();
    let time = SystemTime::now() + Duration::from_secs(later);
    File::options().write(true).open(path).unwrap().set_times(FileTimes::new().set_modified(time)).unwrap();
}

#[test]
fn the_copy_is_made_of_plain_files_and_only_what_changed_is_copied() {
    let w = World::new("plain");
    w.p.write("home/Belgeler/tez.txt", "bir");
    w.p.write("home/.gizli/x", "x");
    w.p.write("home/ne: bu?.txt", "iki");
    let out = w.run();
    assert_eq!((out.copied, out.files, out.retired), (2, 2, 0));
    assert_eq!(w.read("Belgeler/tez.txt"), "bir");
    assert_eq!(w.read("ne%3A bu%3F.txt"), "iki");
    assert!(w.p.at("disk").join(&w.base).join("OKU.txt").exists());
    assert_eq!(w.run().copied, 0);
    change(&w.p.at("home/Belgeler/tez.txt"), "üç", 5);
    let out = w.run_at(NOW + DAY);
    assert_eq!((out.copied, out.retired), (1, 1));
    assert_eq!(w.read("Belgeler/tez.txt"), "üç");
    let store = w.store();
    let day = store.days().remove(0);
    let old = store.versions(&day);
    assert_eq!(old.len(), 1);
    let old = store.older(&day).join(&old[Path::new("Belgeler/tez.txt")].stored);
    assert_eq!(fs::read_to_string(w.p.at("disk").join(old)).unwrap(), "bir");
    assert_eq!(find(&w.p.at("disk")).len(), 1);
}

#[test]
fn deleted_files_are_kept_and_renamed_ones_not_copied_again() {
    let w = World::new("gone");
    w.p.write("home/a/silinen.txt", "a");
    w.p.write("home/a/taşınan.txt", "taşındı");
    w.run();
    fs::remove_file(w.p.at("home/a/silinen.txt")).unwrap();
    fs::rename(w.p.at("home/a"), w.p.at("home/b")).unwrap();
    let out = w.run_at(NOW + DAY);
    assert_eq!((out.copied, out.retired), (0, 1));
    assert_eq!(w.read("b/taşınan.txt"), "taşındı");
    assert!(!w.kept("a").exists(), "empty folders do not stay");
    let store = w.store();
    assert!(store.versions(&store.days()[0]).contains_key(Path::new("a/silinen.txt")));
}

#[test]
fn a_folder_that_cannot_be_read_does_not_count_as_deleted() {
    let w = World::new("unread");
    w.p.write("home/a/x", "x");
    w.run();
    fs::set_permissions(w.p.at("home/a"), Permissions::from_mode(0)).unwrap();
    let closed = fs::read_dir(w.p.at("home/a")).is_err();
    let out = w.run_at(NOW + DAY);
    fs::set_permissions(w.p.at("home/a"), Permissions::from_mode(0o700)).unwrap();
    if closed {
        assert_eq!(out.skipped, [(PathBuf::from("a"), Why::Unreadable)]);
        assert_eq!(out.retired, 0);
    }
    assert_eq!(w.read("a/x"), "x");
}

#[test]
fn links_are_noted_and_never_followed() {
    let w = World::new("links");
    w.p.write("outside/secret", "x");
    symlink(w.p.at("outside"), w.p.at("home/there")).unwrap();
    symlink("/etc/passwd", w.p.at("home/passwd")).unwrap();
    let out = w.run();
    assert_eq!((out.copied, out.files), (0, 2));
    assert!(!w.kept("there").exists() && !w.kept("passwd").exists());
    let out = w.back("new");
    assert_eq!(out.back.len(), 2);
    assert_eq!(fs::read_link(w.p.at("new/passwd")).unwrap(), Path::new("/etc/passwd"));
}

#[test]
fn names_that_only_differ_in_letters_both_stay() {
    let w = World::new("letters");
    w.p.write("home/Foto.jpg", "büyük");
    w.p.write("home/foto.jpg", "küçük");
    w.p.write("home/Dizi/a", "1");
    w.p.write("home/dizi", "2");
    w.run();
    let out = w.back("new");
    assert_eq!((out.back.len(), out.beside), (4, 0));
    assert_eq!(fs::read_to_string(w.p.at("new/Foto.jpg")).unwrap(), "büyük");
    assert_eq!(fs::read_to_string(w.p.at("new/foto.jpg")).unwrap(), "küçük");
    assert_eq!(fs::read_to_string(w.p.at("new/dizi")).unwrap(), "2");
    let mut keys: Vec<String> =
        w.store().entries.values().map(|e| e.stored.to_string_lossy().to_lowercase()).collect();
    keys.dedup();
    assert_eq!(keys.len(), 4);
    assert_eq!(w.run_at(NOW + DAY).copied, 0, "and they keep their places");
}

#[test]
fn what_is_missing_or_cut_on_the_disk_is_copied_again() {
    let w = World::new("missing");
    w.p.write("home/a", "aaaa");
    w.p.write("home/b", "bbbb");
    w.run();
    fs::remove_file(w.kept("a")).unwrap();
    fs::write(w.kept("b"), "b").unwrap();
    assert_eq!(w.run_at(NOW + DAY).copied, 2);
    assert_eq!((w.read("a").as_str(), w.read("b").as_str()), ("aaaa", "bbbb"));
}

#[test]
fn damage_is_found_and_never_brought_back() {
    let w = World::new("damage");
    w.p.write("home/a", "right");
    w.run();
    fs::write(w.kept("a"), "wrong").unwrap();
    let out = w.back("new");
    assert_eq!(out.failed, [PathBuf::from("a")]);
    assert!(fs::read_dir(w.p.at("new")).unwrap().next().is_none(), "nothing half is left behind");
    let bad = check(&mut w.store(), &Stop::default(), &mut |_| {}).unwrap();
    assert_eq!(bad, [PathBuf::from("a")]);
    assert_eq!(w.run_at(NOW + DAY).copied, 1);
    assert_eq!(w.read("a"), "right");
}

#[test]
fn a_run_that_was_cut_off_goes_on_where_it_was() {
    let w = World::new("cut");
    for i in 0..40 {
        w.p.write(&format!("home/{i:02}"), vec![i as u8; 50_000]);
    }
    let stop = Stop::default();
    let ear = stop.clone();
    let mut hear = move |p| {
        if let Progress::Copying(done, _) = p
            && done >= 1_000_000
        {
            ear.now();
        }
    };
    let out = run(&w.home(), &mut w.store(), Choice::default(), NOW, &stop, &mut hear);
    assert_eq!(out.end, End::Stopped);
    assert!(out.copied > 10 && out.copied < 40, "{}", out.copied);
    // As if the disk had been pulled out in the middle of a line, with half a file lying about.
    let own = w.p.at("disk").join(&w.base).join(".hale");
    let mut journal = File::options().append(true).open(own.join("journal")).unwrap();
    journal.write_all(b"{\"p\":\"39\",\"si").unwrap();
    fs::write(own.join("tmp/half"), "ha").unwrap();
    let rest = w.run();
    assert_eq!(rest.copied + out.copied, 40);
    assert!(fs::read_dir(own.join("tmp")).unwrap().next().is_none());
    assert_eq!(w.back("new").back.len(), 40);
}

#[test]
fn lost_lists_do_not_cost_the_files() {
    let w = World::new("lists");
    w.p.write("home/a", "aaaa");
    w.p.write("home/b", "bbbb");
    w.run();
    let own = w.p.at("disk").join(&w.base).join(".hale");
    let list = fs::read(own.join("files.jsonl")).unwrap();
    // The newest list is cut: the one before it is used.
    w.run();
    fs::write(own.join("files.jsonl"), &list[..list.len() / 2]).unwrap();
    assert_eq!(Store::open(&w.p.at("disk"), &w.base, false).unwrap().unwrap().entries.len(), 2);
    // Both are lost: what lies there is compared and taken over.
    for f in ["files.jsonl", "files.1.jsonl", "journal"] {
        fs::write(own.join(f), "{\"p\"").unwrap();
    }
    let mut store = w.store();
    assert!(store.damaged && store.entries.is_empty());
    let out = run(&w.home(), &mut store, Choice::default(), NOW + DAY, &Stop::default(), &mut |_| {});
    assert_eq!((out.end, out.files, out.retired), (End::Done, 2, 0));
    drop(store);
    assert!(!w.p.at("disk").join(&w.base).join("Eski hâlleri").exists(), "nothing was copied twice");
}

#[test]
fn a_file_that_never_rests_is_told() {
    let w = World::new("restless");
    let path = w.p.write("home/kayıt.log", vec![0; 3_000_000]);
    w.p.write("home/z", "z");
    let stop = Stop::default();
    let ear = stop.clone();
    let writer = std::thread::spawn(move || {
        let mut f = File::options().append(true).open(path).unwrap();
        while !ear.is_set() {
            f.write_all(b"x").unwrap();
        }
    });
    let out = w.run_at(NOW);
    stop.now();
    writer.join().unwrap();
    assert_eq!(out.end, End::Done);
    assert_eq!(out.skipped, [(PathBuf::from("kayıt.log"), Why::Changing)]);
    assert_eq!(w.read("z"), "z");
}

#[test]
fn nobody_writes_twice_at_once() {
    let w = World::new("lock");
    let first = w.store();
    assert!(Store::open(&w.p.at("disk"), &w.base, true).unwrap().is_none());
    assert!(Store::open(&w.p.at("disk"), &w.base, false).unwrap().is_some());
    drop(first);
    drop(w.store());
}

#[test]
fn a_second_backup_of_the_same_name_gets_its_own_folder() {
    let w = World::new("second");
    let other = Store::create(&w.p.at("disk"), "Ada · dizüstü", Lang::Tr).unwrap();
    assert_ne!(other.base, w.base);
    assert_eq!(find(&w.p.at("disk")).len(), 2);
}

#[test]
fn bringing_back_replaces_nothing() {
    let w = World::new("back");
    w.p.write("home/a/tez.txt", "yedekteki");
    w.p.write("home/a/aynı", "aynı");
    w.run();
    change(&w.p.at("home/a/tez.txt"), "yenisi", 9);
    let out = w.back("home");
    assert_eq!((out.same, out.beside), (1, 1));
    assert_eq!(fs::read_to_string(w.p.at("home/a/tez.txt")).unwrap(), "yenisi");
    assert_eq!(fs::read_to_string(w.p.at("home/a/tez (yedekten).txt")).unwrap(), "yedekteki");
}

#[test]
fn a_disk_from_a_stranger_cannot_write_elsewhere() {
    let w = World::new("stranger");
    w.p.write("home/x", "x");
    w.run();
    let own = w.p.at("disk").join(&w.base).join(".hale");
    let sum = "0".repeat(64);
    let text = format!(
        "{{\"p\":\"../out\",\"sum\":\"{sum}\"}}\n{{\"p\":\"/abs\",\"sum\":\"{sum}\"}}\n{{\"p\":\"y\",\"at\":\"../../x\",\"sum\":\"{sum}\"}}\n\
         {{\"p\":\"dir\",\"link\":\"{}\"}}\n{{\"p\":\"dir/planted\",\"sum\":\"{sum}\"}}\n{{\"p\":\"\",\"end\":6}}\n",
        w.p.at("target").display()
    );
    fs::write(own.join("files.jsonl"), text).unwrap();
    fs::write(own.join("journal"), "").unwrap();
    fs::create_dir_all(w.p.at("target")).unwrap();
    let store = Store::open(&w.p.at("disk"), &w.base, false).unwrap().unwrap();
    assert_eq!(store.entries.keys().collect::<Vec<_>>(), [Path::new("dir"), Path::new("dir/planted")]);
    assert!(matches!(store.entries[Path::new("dir")].kept, Kept::Link(_)));
    let out = w.back("new");
    assert_eq!(out.failed, [PathBuf::from("dir/planted")]);
    assert!(fs::read_dir(w.p.at("target")).unwrap().next().is_none());
}

#[test]
fn settings_are_left_out_unless_wanted() {
    let w = World::new("settings");
    w.p.write("home/.config/a", "a");
    w.p.write("home/.cache/b", "b");
    w.p.write("home/.var/app/x.y.z/cache/c", "c");
    w.p.write("home/.var/app/x.y.z/data/d", "d");
    w.p.write("home/.local/share/Trash/files/e", "e");
    assert_eq!(w.run().files, 0);
    let all = Choice { settings: true };
    let out = run(&w.home(), &mut w.store(), all, NOW, &Stop::default(), &mut |_| {});
    assert_eq!(out.files, 2);
}

// From here on the tests need disks of their own; see the Makefile.

struct Mounted(PathBuf);

impl Mounted {
    fn memory(at: PathBuf, size: &str) -> Option<Self> {
        std::env::var_os("HALE_APPS_MOUNT")?;
        fs::create_dir_all(&at).unwrap();
        assert!(Command::new("mount").args(["-t", "tmpfs", "-o", size, "tmpfs"]).arg(&at).status().unwrap().success());
        Some(Self(at))
    }

    /// A disk as Windows makes it, in a file.
    fn windows(at: PathBuf, image: &Path) -> Option<Self> {
        std::env::var_os("HALE_APPS_MOUNT")?;
        fs::create_dir_all(&at).unwrap();
        File::create(image).unwrap().set_len(64 << 20).unwrap();
        let run = |c: &mut Command| assert!(c.output().unwrap().status.success(), "{c:?}");
        run(Command::new("mkntfs").args(["-q", "-F", "-f"]).arg(image));
        run(Command::new("ntfs-3g").args(["-o", "windows_names"]).arg(image).arg(&at));
        Some(Self(at))
    }

    /// Pulls it out: the program that serves it is killed.
    fn pull(image: &Path) {
        let done = Command::new("pkill").args(["-9", "-f", &format!("ntfs-3g.*{}", image.display())]).status();
        assert!(done.unwrap().success());
    }
}

impl Drop for Mounted {
    fn drop(&mut self) {
        let _ = Command::new("umount").arg("-l").arg(&self.0).status();
    }
}

fn place(name: &str) -> Place {
    let p = Place::new(&format!("backup-{name}"));
    fs::create_dir_all(p.at("home")).unwrap();
    p
}

#[test]
fn a_full_disk_ends_the_run_and_harms_nothing() {
    let p = place("full");
    let Some(_disk) = Mounted::memory(p.at("disk"), "size=20m") else { return };
    let w = World::on(p);
    w.p.write("home/a", vec![1; 5_000_000]);
    w.run();
    w.p.write("home/b", vec![2; 30_000_000]);
    let out = w.run_at(NOW + DAY);
    assert!(matches!(out.end, End::Full(n) if n > 10_000_000), "{:?}", out.end);
    assert_eq!(out.files, 1);
    assert_eq!(fs::read(w.kept("a")).unwrap().len(), 5_000_000);
    assert_eq!(check(&mut w.store(), &Stop::default(), &mut |_| {}).unwrap(), Vec::<PathBuf>::new());
}

#[test]
fn old_versions_make_room_but_young_ones_never() {
    let p = place("room");
    let Some(_disk) = Mounted::memory(p.at("disk"), "size=30m") else { return };
    let w = World::on(p);
    let path = w.p.write("home/a", vec![1; 9_000_000]);
    w.run();
    let grow = |n: u8, later| {
        fs::write(&path, vec![n; 9_000_000]).unwrap();
        File::options().write(true).open(&path).unwrap().set_modified(SystemTime::now() + Duration::from_secs(later)).unwrap();
    };
    grow(2, 10);
    assert_eq!(w.run_at(NOW + DAY).end, End::Done);
    grow(3, 20);
    assert!(matches!(w.run_at(NOW + 2 * DAY).end, End::Full(_)), "a day old: it stays");
    let out = w.run_at(NOW + 60 * DAY);
    assert_eq!((out.end, out.dropped), (End::Done, 1));
    assert_eq!(fs::read(w.kept("a")).unwrap()[0], 3);
}

#[test]
fn a_windows_disk_works_and_may_be_pulled_out() {
    let p = place("pull");
    let image = p.at("image");
    let Some(disk) = Mounted::windows(p.at("disk"), &image) else { return };
    let w = World::on(p);
    w.p.write("home/ne: bu?.txt", "ad");
    w.p.write("home/Foto.jpg", "1");
    w.p.write("home/foto.jpg", "2");
    w.p.write("home/con.txt", "3");
    w.p.write("home/son. ", "4");
    assert_eq!(w.run().skipped, []);
    for i in 0..30 {
        w.p.write(&format!("home/büyük/{i}"), vec![i as u8; 1_000_000]);
    }
    let mut pulled = false;
    let at = image.clone();
    let mut hear = |p| {
        if let Progress::Copying(done, _) = p
            && done > 12_000_000
            && !pulled
        {
            pulled = true;
            Mounted::pull(&at);
        }
    };
    let out = run(&w.home(), &mut w.store(), Choice::default(), NOW, &Stop::default(), &mut hear);
    assert_eq!(out.end, End::Gone);
    drop(disk);
    // Plugged in again.
    let run = Command::new("ntfs-3g").arg(&image).arg(w.p.at("disk")).output().unwrap();
    assert!(run.status.success());
    let _disk = Mounted(w.p.at("disk"));
    let again = w.run();
    assert_eq!((again.files, again.skipped.len()), (35, 0));
    assert_eq!(check(&mut w.store(), &Stop::default(), &mut |_| {}).unwrap(), Vec::<PathBuf>::new());
    let back = w.back("new");
    assert_eq!((back.back.len(), back.failed.len()), (35, 0));
    assert_eq!(fs::read_to_string(w.p.at("new/son. ")).unwrap(), "4");
    assert_eq!(fs::read_to_string(w.p.at("new/con.txt")).unwrap(), "3");
}

#[test]
fn a_disk_pulled_out_while_files_come_back_leaves_nothing_half() {
    let p = place("pullback");
    let image = p.at("image");
    let Some(_disk) = Mounted::windows(p.at("disk"), &image) else { return };
    let w = World::on(p);
    for i in 0..20 {
        w.p.write(&format!("home/{i:02}"), vec![i as u8; 1_000_000]);
    }
    w.run();
    let store = w.store();
    let all: Vec<_> = store.entries.iter().map(|(p, e)| (p.clone(), e.clone(), From::Now)).collect();
    fs::create_dir_all(w.p.at("new")).unwrap();
    let mut pulled = false;
    let mut hear = |done, _| {
        if done > 5_000_000 && !pulled {
            pulled = true;
            Mounted::pull(&image);
        }
    };
    let out = restore(&store, &Root::open(&w.p.at("new")).unwrap(), &all, "x", &Stop::default(), &mut hear);
    assert_eq!(out.end, restore::End::Gone);
    let there: Vec<_> = fs::read_dir(w.p.at("new")).unwrap().map(|f| f.unwrap()).collect();
    assert_eq!(there.len(), out.back.len());
    assert!(there.iter().all(|f| f.metadata().unwrap().len() == 1_000_000));
}

#[test]
fn a_full_home_is_told_with_what_is_missing() {
    let p = place("fullhome");
    let Some(_disk) = Mounted::memory(p.at("new"), "size=3m") else { return };
    fs::create_dir_all(p.at("disk")).unwrap();
    let w = World::on(p);
    w.p.write("home/a", vec![1; 1_000_000]);
    w.p.write("home/b", vec![1; 6_000_000]);
    w.run();
    let out = w.back("new");
    assert!(matches!(out.end, restore::End::Full(n) if n > 3_000_000), "{:?}", out.end);
    assert_eq!(out.back, [PathBuf::from("a")]);
    assert_eq!(fs::read_dir(w.p.at("new")).unwrap().count(), 1);
}
