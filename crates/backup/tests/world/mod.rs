//! A home and a disk that the tests of the engine share.
#![allow(dead_code, unused_imports)] // no test needs all of it

pub use hale_apps_common::{files::Root, stop::Stop, testing::Place};
pub use hale_backup::{
    restore::{self, From, restore},
    run::{Choice, End, Outcome, Progress, Why, check, run},
    store::{Entry, Kept, Store, find},
};
pub use hale_ui::Lang;
pub use std::{
    fs::{self, File, FileTimes, Permissions},
    io::Write,
    os::unix::fs::{PermissionsExt, symlink},
    path::{Path, PathBuf},
    process::Command,
    time::{Duration, SystemTime},
};

pub const NOW: i64 = 1_790_000_000_000;
pub const DAY: i64 = 86_400_000;

pub struct World {
    pub p: Place,
    pub base: PathBuf,
}

impl World {
    pub fn new(name: &str) -> Self {
        let p = Place::new(&format!("backup-{name}"));
        fs::create_dir_all(p.at("home")).unwrap();
        fs::create_dir_all(p.at("disk")).unwrap();
        Self::on(p)
    }

    pub fn on(p: Place) -> Self {
        let base = Store::create(&p.at("disk"), "Ada · dizüstü", Lang::Tr).unwrap().base;
        Self { p, base }
    }

    pub fn store(&self) -> Store {
        // A program that another test starts holds the lock for a moment, too.
        for _ in 0..100 {
            if let Some(store) = Store::open(&self.p.at("disk"), &self.base, true).unwrap() {
                return store;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("the backup stays locked")
    }

    pub fn home(&self) -> Root {
        Root::open(&self.p.at("home")).unwrap()
    }

    pub fn run_at(&self, now: i64) -> Outcome {
        run(&self.home(), &mut self.store(), Choice::default(), now, &Stop::default(), &mut |_| {})
    }

    pub fn run(&self) -> Outcome {
        let out = self.run_at(NOW);
        assert_eq!(out.end, End::Done);
        out
    }

    pub fn kept(&self, path: &str) -> PathBuf {
        self.p.at("disk").join(&self.base).join("Dosyalar").join(path)
    }

    pub fn read(&self, path: &str) -> String {
        fs::read_to_string(self.kept(path)).unwrap_or_else(|e| panic!("{path}: {e}"))
    }

    pub fn back(&self, to: &str) -> restore::Outcome {
        let store = Store::open(&self.p.at("disk"), &self.base, false).unwrap().unwrap();
        let all: Vec<(PathBuf, Entry, From)> =
            store.entries.iter().map(|(p, e)| (p.clone(), e.clone(), From::Now)).collect();
        fs::create_dir_all(self.p.at(to)).unwrap();
        restore(&store, &Root::open(&self.p.at(to)).unwrap(), &all, "yedekten", &Stop::default(), &mut |_, _| {})
    }
}

/// Changes a file and its time, as time would do.
pub fn change(path: &Path, content: &str, later: u64) {
    fs::write(path, content).unwrap();
    let time = SystemTime::now() + Duration::from_secs(later);
    File::options().write(true).open(path).unwrap().set_times(FileTimes::new().set_modified(time)).unwrap();
}
