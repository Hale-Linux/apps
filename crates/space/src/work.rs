//! What the window asks for and what it is told. The work is done on threads of its own.

use crate::{
    copies::Copies,
    scan::{Places, Report, Seen, Thing, scan},
    trash::{self, Emptied, Thrown, Why},
};
use hale_apps_common::{bus::Buses, files::Root, haled::Haled, portal, stop::Stop, time};
use serde_json::Value;
use std::{ffi::OsString, path::PathBuf, sync::Arc, thread};

/// A question or an order.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Looks at everything.
    Scan,
    /// Moves these to the trash.
    Throw(Vec<Thing>),
    /// Moves the copies to the trash, the originals stay.
    ThrowCopies(Vec<Copies>),
    /// Brings these back.
    BringBack(Vec<Thrown>),
    /// Counts the restore points: what they hold is not freed.
    Points,
    /// Deletes what is in the trash now.
    Empty,
    /// Shows files in the file manager.
    Show(Vec<PathBuf>),
    /// Opens the trash in the file manager.
    ShowTrash,
    /// Opens the place where apps are removed.
    ShowApps,
}

/// An answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// How far the look is.
    Seen(Seen),
    /// See [`Ask::Scan`]; `None` when it was not possible.
    Report(Option<Box<Report>>),
    /// How many things are moved or deleted.
    Moved(usize),
    /// What is in the trash now, and what stayed and why.
    Thrown(Vec<Thrown>, Vec<(PathBuf, Why)>),
    /// What is back, and what is not.
    Back(Vec<Thrown>, Vec<(PathBuf, Why)>),
    /// See [`Ask::Points`].
    Points(usize),
    /// See [`Ask::Empty`].
    Emptied(Result<Emptied, Why>),
    /// Something of the desktop did not open.
    NotShown,
}

/// Hands an answer to the window; called on any thread.
pub type Tell = Arc<dyn Fn(Told) + Send + Sync>;

/// Everything outside this program.
pub trait Backend {
    /// Called once, before anything else.
    fn begin(&mut self, tell: Tell);
    /// Takes a question and returns at once.
    fn ask(&mut self, ask: Ask);
    /// The time, in milliseconds since 1970.
    fn now(&self) -> i64;
}

/// The computer this program runs on.
pub struct Computer {
    places: Option<Arc<Places>>,
    buses: Buses,
    tell: Option<Tell>,
    stop: Stop,
}

impl Computer {
    /// Works on these places.
    pub fn new(places: Option<Places>, buses: Buses) -> Self {
        Self { places: places.map(Arc::new), buses, tell: None, stop: Stop::default() }
    }
}

impl Drop for Computer {
    fn drop(&mut self) {
        self.stop.now();
    }
}

impl Backend for Computer {
    fn begin(&mut self, tell: Tell) {
        self.tell = Some(tell);
    }

    fn ask(&mut self, ask: Ask) {
        let (Some(tell), Some(places)) = (self.tell.clone(), self.places.clone()) else { return };
        let (buses, stop) = (self.buses.clone(), self.stop.clone());
        let started = thread::Builder::new().name("work".into()).spawn(move || {
            let told = answer(ask, &places, &buses, &stop, &tell);
            told.into_iter().for_each(|t| tell(t));
        });
        if let Err(e) = started {
            eprintln!("hale-space: no thread for the work: {e}");
        }
    }

    fn now(&self) -> i64 {
        time::now()
    }
}

fn answer(ask: Ask, places: &Places, buses: &Buses, stop: &Stop, tell: &Tell) -> Option<Told> {
    let shown = |r: Result<(), String>| {
        r.err().map(|e| {
            eprintln!("hale-space: {e}");
            Told::NotShown
        })
    };
    let home = Root::open(&places.home);
    Some(match ask {
        Ask::Scan => {
            let now = Places {
                now: time::now().saturating_mul(1_000_000),
                home: places.home.clone(),
                apps: places.apps.clone(),
            };
            let report = scan(&now, stop, &mut |seen| tell(Told::Seen(seen)));
            Told::Report(report.map_err(|e| eprintln!("hale-space: {e}")).ok().map(Box::new))
        }
        Ask::Throw(all) => {
            let of = all.into_iter().map(|t| (t, None)).collect();
            throw(home.ok()?, places, of, stop, tell)
        }
        Ask::ThrowCopies(all) => {
            let one = |c: Copies| c.others.into_iter().map(move |t| (t, Some(c.kept.clone())));
            throw(home.ok()?, places, all.into_iter().flat_map(one).collect(), stop, tell)
        }
        Ask::BringBack(all) => {
            let home = home.ok()?;
            let (mut back, mut not) = (Vec::new(), Vec::new());
            for one in all {
                match trash::bring_back(&home, &one) {
                    Ok(()) => back.push(one),
                    Err(why) => not.push((one.path, why)),
                }
            }
            Told::Back(back, not)
        }
        Ask::Points => {
            let found = Haled::at(buses).and_then(|h| h.look("sys_btrfs_snapshot", "list"));
            Told::Points(found.ok().as_ref().and_then(Value::as_array).map_or(0, Vec::len))
        }
        Ask::Empty => {
            let home = home.ok()?;
            let all: Vec<OsString> = trash::content(&home);
            Told::Emptied(trash::empty(&home, &all, stop, &mut |n| tell(Told::Moved(n))))
        }
        Ask::Show(paths) => {
            let all: Vec<PathBuf> = paths.iter().map(|p| places.home.join(p)).collect();
            let all: Vec<_> = all.iter().map(PathBuf::as_path).collect();
            return shown(portal::show(buses, &all).map_err(|e| format!("{e:?}")));
        }
        Ask::ShowTrash => return shown(portal::launch("dolphin", &["trash:/"]).map_err(|e| e.to_string())),
        Ask::ShowApps => {
            return shown(portal::launch("plasma-discover", &["--mode", "installed"]).map_err(|e| e.to_string()));
        }
    })
}

/// Moves things to the trash, each with the original that has to be there still if it is a copy.
fn throw(home: Root, places: &Places, all: Vec<(Thing, Option<Thing>)>, stop: &Stop, tell: &Tell) -> Told {
    let (mut thrown, mut stayed) = (Vec::new(), Vec::new());
    for (n, (thing, kept)) in all.into_iter().enumerate() {
        if stop.is_set() {
            break;
        }
        let original = kept.is_none_or(|k| home.look(&k.path).is_ok_and(|f| f.identity == k.identity));
        // An app may have been installed again since the look.
        let app = thing.path.strip_prefix(".var/app").ok().and_then(|p| p.iter().next().map(ToOwned::to_owned));
        let unused = app.is_none_or(|id| places.installed(&id) == Some(false));
        let done = if original && unused { trash::throw(&home, &thing, time::now()) } else { Err(Why::Changed) };
        match done {
            Ok(one) => thrown.push(one),
            Err(why) => stayed.push((thing.path, why)),
        }
        tell(Told::Moved(n + 1));
    }
    Told::Thrown(thrown, stayed)
}
