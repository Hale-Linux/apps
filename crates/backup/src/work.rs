//! What the window asks for and what it is told. The work is done on threads of its own.

use crate::{
    content::Content,
    disks::{self, Cover, Disk, Disks},
    restore::{self, From, restore},
    run::{self, Choice, End, Progress, check, run},
    say,
    state::{Last, State},
    store::{About, Entry, Store, find},
};
use hale_apps_common::{
    bus::{Buses, Trouble},
    files::Root,
    portal,
    stop::Stop,
    time,
};
use hale_ui::{Lang, Secret, Words};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

/// Where files go when they come back.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum To {
    /// To where they were.
    Home,
    /// To a folder that the person chooses.
    Chosen,
}

/// A question or an order.
#[derive(Clone, PartialEq)]
pub enum Ask {
    /// The disks that are plugged in.
    Disks,
    /// Makes a backup on this disk.
    Start(Disk),
    /// Stops what is being done.
    Stop,
    /// Unlocks a disk.
    Unlock(Disk, Secret),
    /// Erases a disk and gives it a password.
    Prepare(Disk, Secret),
    /// Closes a disk.
    Eject(Disk),
    /// Looks for backups on a disk.
    Find(Disk),
    /// Reads one of them.
    Open(PathBuf, PathBuf),
    /// Brings files back from the backup at this place and folder.
    Restore(PathBuf, PathBuf, Vec<(PathBuf, Entry, From)>, To),
    /// Reads everything on a disk again.
    Check(Disk),
    /// Remembers this.
    Remember(State),
    /// Shows a folder in the file manager.
    Show(PathBuf),
}

/// An answer.
#[derive(Clone, Debug)]
pub enum Told {
    /// What is remembered.
    State(State),
    /// The disks that are plugged in.
    Disks(Vec<Disk>),
    /// How far it is.
    Progress(Progress),
    /// See [`Ask::Start`].
    Backed(run::Outcome),
    /// See [`Ask::Unlock`]; a wrong password has no other words.
    Unlocked(Result<(), Words>),
    /// See [`Ask::Prepare`].
    Prepared(Result<(), Words>),
    /// See [`Ask::Eject`].
    Ejected(Result<(), Words>),
    /// The backups on a disk.
    Found(PathBuf, Vec<(PathBuf, About)>),
    /// See [`Ask::Open`].
    Content(Arc<Content>),
    /// See [`Ask::Restore`], with the folder they went to.
    Restored(restore::Outcome, PathBuf),
    /// See [`Ask::Check`]: how many files were read, and what was damaged.
    Checked(usize, Vec<PathBuf>),
    /// No folder was chosen.
    NotChosen,
    /// Something else did not work.
    Trouble(Words),
}

/// Hands an answer to the window; called on any thread.
pub type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// Everything outside this program.
pub trait Backend {
    /// Called once, before anything else.
    fn begin(&mut self, tell: Tell, lang: Lang);
    /// Takes a question and returns at once.
    fn ask(&mut self, ask: Ask);
    /// The time, in milliseconds since 1970.
    fn now(&self) -> i64;
}

/// Where things are on this computer.
#[derive(Clone)]
pub struct Places {
    /// The home folder.
    pub home: PathBuf,
    /// Where the state is kept.
    pub state: PathBuf,
    /// Whose backup it is, for people.
    pub name: String,
}

impl Places {
    /// Those of this person.
    pub fn here() -> Option<Self> {
        let read = |f: &str| std::fs::read_to_string(f).unwrap_or_default().trim().to_owned();
        let person = std::env::var("USER").unwrap_or_else(|_| "Hale".into());
        let host = read("/proc/sys/kernel/hostname");
        Some(Self { home: std::env::home_dir()?, state: crate::state::place()?, name: format!("{person} · {host}") })
    }
}

/// The computer this program runs on.
pub struct Computer {
    places: Option<Places>,
    buses: Buses,
    tell: Option<Tell>,
    lang: Lang,
    stop: Stop,
    open: Arc<AtomicBool>,
}

impl Computer {
    /// Works on these places.
    pub fn new(places: Option<Places>, buses: Buses) -> Self {
        let open = Arc::new(AtomicBool::new(true));
        Self { places, buses, tell: None, lang: Lang::Tr, stop: Stop::default(), open }
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        self.stop.now();
        self.open.store(false, Ordering::Relaxed);
    }
}

impl Backend for Computer {
    fn begin(&mut self, tell: Tell, lang: Lang) {
        (self.tell, self.lang) = (Some(tell.clone()), lang);
        if let Some(places) = &self.places {
            tell(Told::State(State::read(&places.state)));
        }
        let (buses, open) = (self.buses.clone(), self.open.clone());
        disks::watch(&self.buses, move || {
            if let Ok(all) = Disks::at(&buses).and_then(|d| d.list()) {
                tell(Told::Disks(all));
            }
            open.load(Ordering::Relaxed)
        });
    }

    fn ask(&mut self, ask: Ask) {
        let (Some(tell), Some(places)) = (self.tell.clone(), self.places.clone()) else { return };
        if ask == Ask::Stop {
            self.stop.now();
            return;
        }
        if matches!(ask, Ask::Start(_) | Ask::Restore(..) | Ask::Check(_)) {
            self.stop = Stop::default();
        }
        let job =
            Job { places, buses: self.buses.clone(), stop: self.stop.clone(), lang: self.lang, tell: tell.clone() };
        let started = thread::Builder::new().name("work".into()).spawn(move || {
            if let Some(told) = job.answer(ask) {
                tell(told);
            }
        });
        if let Err(e) = started {
            eprintln!("hale-backup: no thread for the work: {e}");
        }
    }

    fn now(&self) -> i64 {
        time::now()
    }
}

struct Job {
    places: Places,
    buses: Buses,
    stop: Stop,
    lang: Lang,
    tell: Tell,
}

fn failed(t: Trouble) -> Words {
    eprintln!("hale-backup: {t:?}");
    disks::words(&t)
}

impl Job {
    /// Tells how far it is, but not more often than anybody can read.
    fn teller(&self) -> impl FnMut(Progress) {
        let tell = self.tell.clone();
        let mut last: Option<Instant> = None;
        move |p| {
            if last.is_none_or(|l| l.elapsed() > Duration::from_millis(200)) {
                last = Some(Instant::now());
                tell(Told::Progress(p));
            }
        }
    }

    fn disks(&self) -> Result<Disks, Words> {
        Disks::at(&self.buses).map_err(failed)
    }

    fn answer(&self, ask: Ask) -> Option<Told> {
        let done = match ask {
            Ask::Disks => self.disks().and_then(|d| d.list().map_err(failed)).map(Told::Disks),
            Ask::Start(disk) => self.start(&disk),
            Ask::Stop => return None,
            Ask::Unlock(disk, password) => Ok(Told::Unlocked(self.disks().and_then(|d| {
                d.unlock(&disk, password.reveal())
                    .map_err(|t| if disks::is_wrong_password(&t) { say::wrong_password() } else { failed(t) })
            }))),
            Ask::Prepare(disk, password) => {
                let name = hale_ui::t("Yedek", "Backup");
                Ok(Told::Prepared(
                    self.disks()
                        .and_then(|d| d.prepare(&disk, name.get(self.lang), Some(password.reveal())).map_err(failed)),
                ))
            }
            Ask::Eject(disk) => Ok(Told::Ejected(self.disks().and_then(|d| d.eject(&disk).map_err(failed)))),
            Ask::Find(disk) => self.mount(&disk).map(|at| Told::Found(at.clone(), find(&at))),
            Ask::Open(mount, base) => match Store::open(&mount, &base, false) {
                Ok(Some(store)) => Ok(Told::Content(Arc::new(Content::read(store)))),
                other => Err(say::cannot_read(other.err())),
            },
            Ask::Restore(mount, base, all, to) => return self.restore(&mount, &base, &all, to),
            Ask::Check(disk) => self.check(&disk),
            Ask::Remember(state) => {
                let now = State::read(&self.places.state);
                // Only what the person can switch: the rest may have changed since.
                self.save(State { settings: state.settings, remind: state.remind, ..now });
                return None;
            }
            Ask::Show(path) => {
                let Err(e) = portal::open_folder(&self.buses, &path) else { return None };
                Err(e.words())
            }
        };
        Some(done.unwrap_or_else(Told::Trouble))
    }

    fn save(&self, state: State) {
        if let Err(e) = state.write(&self.places.state) {
            eprintln!("hale-backup: the state was not kept: {e}");
        }
        (self.tell)(Told::State(state));
    }

    fn mount(&self, disk: &Disk) -> Result<PathBuf, Words> {
        self.disks()?.mount(disk).map_err(failed)
    }

    /// Opens the backup of this person on a disk; `None` when there is none yet.
    fn own(&self, mount: &Path, state: &State) -> Result<Option<Store>, Words> {
        let Some((base, _)) = find(mount).into_iter().find(|(_, a)| state.stores.contains(&a.id)) else {
            return Ok(None);
        };
        match Store::open(mount, &base, true) {
            Ok(Some(store)) => Ok(Some(store)),
            Ok(None) => Err(say::in_use()),
            Err(e) => Err(say::cannot_write(e)),
        }
    }

    fn start(&self, disk: &Disk) -> Result<Told, Words> {
        let mount = self.mount(disk)?;
        let mut state = State::read(&self.places.state);
        let mut store = match self.own(&mount, &state)? {
            Some(store) => store,
            None => {
                let store = Store::create(&mount, &self.places.name, self.lang).map_err(say::cannot_write)?;
                state.stores.push(store.about.id.clone());
                self.save(state.clone());
                store
            }
        };
        let home = Root::open(&self.places.home).map_err(|_| say::no_home())?;
        let choice = Choice { settings: state.settings };
        let out = run(&home, &mut store, choice, time::now(), &self.stop, &mut self.teller());
        if out.end == End::Done {
            let last =
                Last { uuid: disk.uuid.clone(), disk: disk.name.clone(), done: store.about.done, files: out.files };
            self.save(State { last: Some(last), ..State::read(&self.places.state) });
        }
        Ok(Told::Backed(out))
    }

    fn check(&self, disk: &Disk) -> Result<Told, Words> {
        let mount = self.mount(disk)?;
        let state = State::read(&self.places.state);
        let mut store = self.own(&mount, &state)?.ok_or_else(say::no_backup)?;
        let n = store.entries.len();
        match check(&mut store, &self.stop, &mut self.teller()) {
            Ok(bad) => Ok(Told::Checked(n, bad)),
            Err(End::Stopped) => Err(say::stopped()),
            Err(_) => Err(say::disk_gone()),
        }
    }

    fn restore(&self, mount: &Path, base: &Path, all: &[(PathBuf, Entry, From)], to: To) -> Option<Told> {
        let place = match to {
            To::Home => self.places.home.clone(),
            To::Chosen => match portal::choose(&self.buses, portal::Choose::Folder, &say::where_to(), self.lang) {
                Ok(some) => match some.into_iter().next() {
                    Some(place) => place,
                    None => return Some(Told::NotChosen),
                },
                Err(e) => return Some(Told::Trouble(e.words())),
            },
        };
        let root = match Root::open(&place) {
            Ok(root) => root,
            Err(_) => return Some(Told::Trouble(say::no_home())),
        };
        let store = match Store::open(mount, base, false) {
            Ok(Some(store)) => store,
            other => return Some(Told::Trouble(say::cannot_read(other.err()))),
        };
        let m = time::Moment::of(time::now());
        let mark = format!(
            "{} {:04}-{:02}-{:02}",
            hale_ui::t("yedekten", "from backup").get(self.lang),
            m.year,
            m.month,
            m.day
        );
        let mut teller = self.teller();
        let mut tell = |done, total| teller(Progress::Copying(done, total));
        Some(Told::Restored(restore(&store, &root, all, &mark, &self.stop, &mut tell), place))
    }
}

/// Whether anything can be written to a disk now.
pub fn is_ready(disk: &Disk) -> bool {
    !disk.sealed && matches!(disk.cover, Cover::Open | Cover::Unlocked)
}

/// A quiet word when the last backup is old. Called by a timer, not by the window.
pub fn remind(places: &Places, buses: &Buses, lang: Lang, now: i64) -> bool {
    let state = State::read(&places.state);
    if !state.is_time(now) {
        return false;
    }
    let (title, text) = say::reminder(&state, now);
    match portal::notify(buses, crate::ID, title.get(lang), text.get(lang)) {
        Ok(()) => {
            let _ = State { reminded: now, ..state }.write(&places.state);
            true
        }
        Err(e) => {
            eprintln!("hale-backup: {e:?}");
            false
        }
    }
}
