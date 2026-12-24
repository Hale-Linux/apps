//! What the window asks for and what it is told.

use crate::table::Shelves;
use hale_apps_common::{
    bus::{Buses, Peer, Trouble, Which},
    haled::{Haled, Step},
    portal,
};
use hale_ui::{Lang, Words, t};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc, thread};

const SESSION: Peer<'static> =
    Peer { name: "org.halelinux.Session1", path: "/org/halelinux/Session1", interface: "org.halelinux.Session1" };

/// How the desktop looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Look {
    /// It follows the time of day.
    Auto,
    /// Always bright.
    Day,
    /// Always dark.
    Night,
}

impl Look {
    fn name(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Day => "day",
            Self::Night => "night",
        }
    }
}

/// A question or an order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Ask {
    /// Which of these apps are installed.
    Installed(Vec<String>),
    /// Installs an app; its id and its name.
    Install(String, String),
    /// Opens an installed app.
    Open(String),
    /// Starts a program that Hale brings along.
    Run(String),
    /// Opens an address in the browser.
    Browse(String),
    /// How the desktop looks, and whether Memo is set up.
    Session,
    /// Changes the look.
    Look(Look),
    /// Opens the window of Memo, or the page that sets it up.
    Memo {
        /// It is set up.
        ready: bool,
    },
}

/// An answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// Of those that were asked for, these are installed.
    Installed(Vec<String>),
    /// How an installation goes on; `false` when the approval screen waits.
    Installing(String, bool),
    /// It is over.
    Install(String, Result<(), Words>),
    /// See [`Ask::Session`]. The look is not known when the desktop does not say.
    Session {
        /// What the person chose.
        look: Option<Look>,
        /// Memo has a model.
        memo: bool,
    },
    /// Something did not work.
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
}

/// The computer this program runs on.
pub struct Computer {
    shelves: Shelves,
    buses: Buses,
    tell: Option<(Tell, Lang)>,
}

impl Computer {
    /// Looks at these shelves and speaks on these buses.
    pub fn new(shelves: Shelves, buses: Buses) -> Self {
        Self { shelves, buses, tell: None }
    }
}

impl Backend for Computer {
    fn begin(&mut self, tell: Tell, lang: Lang) {
        self.tell = Some((tell, lang));
    }

    fn ask(&mut self, ask: Ask) {
        let Some((tell, lang)) = self.tell.clone() else { return };
        let (shelves, buses) = (self.shelves.clone(), self.buses.clone());
        let started = thread::Builder::new().name("work".into()).spawn(move || {
            if let Some(told) = answer(ask, &shelves, &buses, lang, &tell) {
                tell(told);
            }
        });
        if let Err(e) = started {
            eprintln!("hale-first-steps: no thread for the work: {e}");
        }
    }
}

fn answer(ask: Ask, shelves: &Shelves, buses: &Buses, lang: Lang, tell: &Tell) -> Option<Told> {
    let trouble = |e: Trouble| {
        eprintln!("hale-first-steps: {e:?}");
        Told::Trouble(e.words())
    };
    let started = |r: std::io::Result<()>| {
        r.err().map(|e| {
            eprintln!("hale-first-steps: {e}");
            Told::Trouble(t("Açılamadı.", "It could not be opened."))
        })
    };
    match ask {
        Ask::Installed(all) => Some(Told::Installed(all.into_iter().filter(|a| shelves.has(a)).collect())),
        Ask::Install(id, name) => {
            let reason = t(format!("{name} uygulamasını kurmak istedin."), format!("You asked to install {name}."));
            let done = Haled::at(buses).and_then(|h| {
                h.carry_out("sys_package_env", "flatpak_install", json!({"app_id": id}), reason.get(lang), |step| {
                    tell(Told::Installing(id.clone(), step == Step::Working));
                })
            });
            if let Err(e) = &done {
                eprintln!("hale-first-steps: {id}: {e:?}");
            }
            Some(Told::Install(id, done.map_err(|e| e.words())))
        }
        Ask::Open(id) => started(portal::launch("flatpak", &["run", &id])),
        Ask::Run(program) => started(portal::launch(&program, &[])),
        Ask::Browse(address) => portal::open_address(buses, &address).err().map(trouble),
        Ask::Session => {
            let all = buses.line(Which::Session).and_then(|l| l.properties(&SESSION)).unwrap_or_else(|e| {
                eprintln!("hale-first-steps: {e:?}");
                Default::default()
            });
            let look = match all.get("MoodChoice").and_then(Value::as_str) {
                Some("auto") => Some(Look::Auto),
                Some("day") => Some(Look::Day),
                Some("night") => Some(Look::Night),
                _ => None,
            };
            Some(Told::Session { look, memo: all.get("Configured") == Some(&Value::Bool(true)) })
        }
        Ask::Look(look) => {
            let done = buses.line(Which::Session).and_then(|l| l.call(&SESSION, "SetMood", &look.name()));
            done.err().map(trouble)
        }
        Ask::Memo { ready: true } => {
            buses.line(Which::Session).and_then(|l| l.call(&SESSION, "OpenAssistant", &())).err().map(trouble)
        }
        Ask::Memo { ready: false } => started(portal::launch("hale-center", &["memo"])),
    }
}

/// Remembers that the window opened by itself once. `false` when it did before, or when that cannot be
/// remembered: then it stays away rather than come at every login.
pub fn first_time(mark: Option<PathBuf>) -> bool {
    let Some(mark) = mark else { return false };
    let made = mark.parent().map_or(Ok(()), std::fs::create_dir_all);
    made.and_then(|()| std::fs::File::create_new(&mark)).is_ok()
}

/// Where that is remembered. The service of the session looks at the same file.
pub fn mark() -> Option<PathBuf> {
    let own = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
    own.or_else(|| Some(std::env::home_dir()?.join(".local/state"))).map(|s| s.join("hale/first-steps-seen"))
}
