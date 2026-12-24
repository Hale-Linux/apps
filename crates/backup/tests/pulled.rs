//! Disks that are full, slow to answer, or gone. They are image files, and mounting them needs root.

mod world;

use world::*;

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
        File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(SystemTime::now() + Duration::from_secs(later))
            .unwrap();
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
