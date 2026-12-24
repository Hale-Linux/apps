//! The window: which disk, what is being done, and what is in a backup.

use crate::{
    content::{Content, Version},
    disks::{Cover, Disk},
    look, pages,
    restore::{self, From},
    run::{self, End, Progress},
    say,
    state::State,
    store::{About, Entry},
    work::{Ask, Backend, Tell, To, Told, is_ready},
};
use hale_apps_common::{frame::page as page_top, looks::Looks};
use hale_ui::{Secret, Words, prelude::*};
use std::{path::PathBuf, sync::Arc};

/// The pages.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Page {
    /// Plug in, press, done.
    #[default]
    Home,
    /// The password of a locked disk.
    Unlock,
    /// Giving a disk a password erases it.
    Prepare,
    /// What is taken along, and when to remind.
    Settings,
    /// Which of several backups on a disk.
    Which,
    /// A folder in a backup.
    Folder(PathBuf),
    /// A file in a backup with its versions.
    File(PathBuf),
    /// What was left out, and why.
    Skipped,
}

/// What is being done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    /// The backup.
    Backing(Progress),
    /// Bringing files back.
    Restoring(u64, u64),
    /// Reading everything again.
    Checking(u64, u64),
    /// Something short.
    Moment,
}

/// What came of the last thing that was done.
#[derive(Clone, Debug, PartialEq)]
pub struct News {
    /// Whether it went well.
    pub tone: Tone,
    /// What happened.
    pub title: Words,
    /// What there is to know about it.
    pub detail: Words,
}

/// More lines than this are only shown when one asks for them.
const MOST: usize = 200;

/// Everything that can happen.
#[derive(Clone)]
pub enum Msg {
    /// The desktop has turned to night or day, or nothing shall move.
    Looks(Looks),
    /// Opens a page.
    Go(Page),
    /// Shows all of a long folder.
    More,
    /// One step back.
    Back,
    /// Chooses a disk.
    Pick(usize),
    /// Makes a backup.
    Start,
    /// Stops what is being done.
    Stop,
    /// Closes the disk.
    Eject,
    /// Looks into the backups on the disk.
    Look,
    /// Opens one of the backups.
    Open(usize),
    /// A line of the folder was pressed.
    Enter(usize),
    /// Chooses a version of a file.
    Version(usize),
    /// Brings back what the page shows.
    Restore(To),
    /// Reads everything again.
    Check,
    /// The first password field.
    Password(Secret),
    /// The second one.
    Again(Secret),
    /// Unlocks the disk.
    Unlock,
    /// Erases the disk and gives it a password.
    Prepare,
    /// Takes settings along, or not.
    Settings,
    /// Reminds, or not.
    Remind,
    /// Shows the files that came back.
    Show,
    /// An answer.
    Told(Box<Told>),
}

/// The program.
pub struct Backup {
    backend: Box<dyn Backend>,
    /// The page that is open.
    pub page: Page,
    /// What is remembered.
    pub state: State,
    /// The disks that are plugged in; `None` until they are known.
    pub disks: Option<Vec<Disk>>,
    /// The disk that is chosen.
    pub picked: Option<String>,
    /// What is being done.
    pub doing: Option<Doing>,
    /// What came of the last thing.
    pub news: Option<News>,
    /// What was left out last time.
    pub skipped: Vec<(PathBuf, run::Why)>,
    /// The backups on the disk and where it is.
    pub found: Option<(PathBuf, Vec<(PathBuf, About)>)>,
    /// The backup that is looked into.
    pub content: Option<Arc<Content>>,
    /// The version of a file that is chosen.
    pub version: usize,
    /// How many lines of a folder are shown.
    pub most: usize,
    /// What is typed as a password.
    pub password: (Secret, Secret),
    /// Where files went when they came back.
    pub went: Option<PathBuf>,
}

impl Backup {
    /// A window.
    pub fn new(backend: Box<dyn Backend>) -> Self {
        Self {
            backend,
            page: Page::Home,
            state: State::default(),
            disks: None,
            picked: None,
            doing: None,
            news: None,
            skipped: Vec::new(),
            found: None,
            content: None,
            version: 0,
            most: MOST,
            password: Default::default(),
            went: None,
        }
    }

    /// The time, in milliseconds since 1970.
    pub fn now(&self) -> i64 {
        self.backend.now()
    }

    /// The disk that everything on the page is about.
    pub fn disk(&self) -> Option<&Disk> {
        let all = self.disks.as_ref()?;
        let picked = self.picked.as_ref().and_then(|p| all.iter().find(|d| d.outer == *p));
        picked.or_else(|| all.iter().find(|d| self.is_known(d))).or_else(|| all.first())
    }

    /// Whether the last backup is on this disk.
    pub fn is_known(&self, disk: &Disk) -> bool {
        self.state.last.as_ref().is_some_and(|l| !l.uuid.is_empty() && l.uuid == disk.uuid)
    }

    /// Whether the passwords can be used.
    pub fn is_password_good(&self) -> bool {
        self.password.0.len() >= 8 && self.password.0 == self.password.1
    }

    /// The versions of the file that is shown.
    pub fn versions(&self) -> Vec<Version> {
        match (&self.content, &self.page) {
            (Some(c), Page::File(path)) => c.versions(path),
            _ => Vec::new(),
        }
    }

    /// What would come back from this page.
    fn wanted(&self) -> Vec<(PathBuf, Entry, From)> {
        match (&self.content, &self.page) {
            (Some(c), Page::Folder(path)) => c.inside(path),
            (Some(_), Page::File(path)) => self
                .versions()
                .into_iter()
                .nth(self.version)
                .map(|v| (path.clone(), v.entry, v.from))
                .into_iter()
                .collect(),
            _ => Vec::new(),
        }
    }

    fn go(&mut self, page: Page, cx: &mut Cx<Msg>) {
        self.page = page;
        self.news = None;
        (self.version, self.most) = (0, MOST);
        self.password = Default::default();
        cx.unfocus();
        cx.to_top("list");
        cx.to_top(page_top("folder"));
        if matches!(self.page, Page::Unlock | Page::Prepare) {
            cx.focus("password");
        }
    }

    fn back(&mut self, cx: &mut Cx<Msg>) {
        let to = match &self.page {
            Page::Folder(p) | Page::File(p) => match p.parent() {
                Some(above) => Page::Folder(above.to_owned()),
                None if self.found.as_ref().is_some_and(|(_, all)| all.len() > 1) => Page::Which,
                None => Page::Home,
            },
            _ => Page::Home,
        };
        self.go(to, cx);
    }

    fn ask_disk(&mut self, doing: Doing, ask: impl FnOnce(Disk) -> Ask) {
        if let Some(disk) = self.disk().cloned() {
            self.news = None;
            self.doing = Some(doing);
            self.backend.ask(ask(disk));
        }
    }

    fn told(&mut self, told: Told, cx: &mut Cx<Msg>) {
        match told {
            Told::State(state) => self.state = state,
            Told::Disks(all) => {
                let locked = self.disk().map(|d| (d.outer.clone(), d.cover));
                self.disks = Some(all);
                // Pages about a disk that is no longer there make no sense.
                let same = self.disk().map(|d| d.outer.clone()) == locked.map(|l| l.0);
                if !same && matches!(self.page, Page::Unlock | Page::Prepare) {
                    self.go(Page::Home, cx);
                }
            }
            Told::Progress(p) => match (&mut self.doing, p) {
                (Some(Doing::Backing(at)), p) => *at = p,
                (Some(Doing::Restoring(a, b) | Doing::Checking(a, b)), Progress::Copying(done, all)) => {
                    (*a, *b) = (done, all)
                }
                _ => {}
            },
            Told::Backed(out) => {
                self.doing = None;
                self.news = Some(say::backed(&out));
                self.skipped = out.skipped;
                if out.end == End::Gone {
                    self.backend.ask(Ask::Disks);
                }
            }
            Told::Unlocked(done) => {
                self.doing = None;
                match done {
                    Ok(()) => {
                        self.go(Page::Home, cx);
                        self.backend.ask(Ask::Disks);
                    }
                    Err(why) => {
                        self.password = Default::default();
                        self.news = Some(say::bad(t("Açılmadı.", "It did not open."), why));
                    }
                }
            }
            Told::Prepared(done) => {
                self.doing = None;
                match done {
                    Ok(()) => {
                        self.go(Page::Home, cx);
                        self.news = Some(say::prepared());
                    }
                    Err(why) => self.news = Some(say::bad(t("Disk hazırlanamadı.", "The disk was not prepared."), why)),
                }
                self.backend.ask(Ask::Disks);
            }
            Told::Ejected(done) => {
                self.doing = None;
                self.news = Some(match done {
                    Ok(()) => say::ejected(),
                    Err(why) => say::bad(t("Disk çıkarılamadı.", "The disk could not be closed."), why),
                });
                self.backend.ask(Ask::Disks);
            }
            Told::Found(mount, all) => {
                self.doing = None;
                match all.as_slice() {
                    [] => {
                        self.news = Some(say::bad(
                            t("Bu diskte yedek yok.", "There is no backup on this disk."),
                            Words::default(),
                        ))
                    }
                    [(base, _)] => self.backend.ask(Ask::Open(mount.clone(), base.clone())),
                    _ => self.go(Page::Which, cx),
                }
                self.found = Some((mount, all));
            }
            Told::Content(content) => {
                self.doing = None;
                self.content = Some(content);
                self.go(Page::Folder(PathBuf::new()), cx);
            }
            Told::Restored(out, place) => {
                self.doing = None;
                self.news = Some(say::restored(&out));
                self.went = (out.end != restore::End::Gone && !out.back.is_empty()).then(|| {
                    let above = out.back.first().and_then(|p| p.parent()).filter(|_| out.back.len() == 1);
                    place.join(above.unwrap_or("".as_ref()))
                });
            }
            Told::Checked(n, bad) => {
                self.doing = None;
                self.news = Some(say::checked(n, &bad));
            }
            Told::NotChosen => self.doing = None,
            Told::Trouble(why) => {
                self.doing = None;
                self.news = Some(say::bad(t("Olmadı.", "That did not work."), why));
            }
        }
    }
}

impl App for Backup {
    type Msg = Msg;

    fn start(&mut self, cx: &mut Cx<Msg>) {
        let to = cx.sender();
        let tell: Tell = Arc::new(move |told| to.send(Msg::Told(Box::new(told))));
        self.backend.begin(tell, cx.lang());
        self.backend.ask(Ask::Disks);
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx<Msg>) {
        match msg {
            Msg::Looks(looks) => return looks.apply(cx),
            Msg::Told(told) => return self.told(*told, cx),
            Msg::Stop => return self.backend.ask(Ask::Stop),
            _ if self.doing.is_some() => return,
            _ => {}
        }
        match msg {
            Msg::Go(page) => self.go(page, cx),
            Msg::Back => self.back(cx),
            Msg::Pick(i) => {
                self.picked = self.disks.as_ref().and_then(|d| d.get(i)).map(|d| d.outer.clone());
                self.news = None;
            }
            Msg::Start => match self.disk().map(|d| (d.cover, is_ready(d))) {
                Some((Cover::Locked, _)) => self.go(Page::Unlock, cx),
                Some((_, true)) => self.ask_disk(Doing::Backing(Progress::Looking(0)), Ask::Start),
                _ => {}
            },
            Msg::Eject => self.ask_disk(Doing::Moment, Ask::Eject),
            Msg::Look => match self.disk().map(|d| d.cover) {
                Some(Cover::Locked) => self.go(Page::Unlock, cx),
                Some(_) => self.ask_disk(Doing::Moment, Ask::Find),
                None => {}
            },
            Msg::Open(i) => {
                let Some((mount, all)) = &self.found else { return };
                if let Some((base, _)) = all.get(i) {
                    self.backend.ask(Ask::Open(mount.clone(), base.clone()));
                    self.doing = Some(Doing::Moment);
                }
            }
            Msg::Enter(i) => {
                let (Some(c), Page::Folder(at)) = (&self.content, &self.page) else { return };
                if let Some(line) = c.list(at).into_iter().nth(i) {
                    let page = if line.folder.is_some() { Page::Folder(line.path) } else { Page::File(line.path) };
                    self.go(page, cx);
                }
            }
            Msg::More => self.most = usize::MAX,
            Msg::Version(i) => self.version = i,
            Msg::Restore(to) => {
                let all = self.wanted();
                let Some(c) = self.content.clone().filter(|_| !all.is_empty()) else { return };
                let total = all.iter().map(|(_, e, _)| e.size).sum();
                self.news = None;
                self.doing = Some(Doing::Restoring(0, total));
                self.backend.ask(Ask::Restore(c.mount.clone(), c.base.clone(), all, to));
            }
            Msg::Check => {
                self.go(Page::Home, cx);
                self.ask_disk(Doing::Checking(0, 0), Ask::Check);
            }
            Msg::Password(p) => self.password.0 = p,
            Msg::Again(p) => self.password.1 = p,
            Msg::Unlock if !self.password.0.is_empty() => {
                let password = self.password.0.clone();
                self.ask_disk(Doing::Moment, |d| Ask::Unlock(d, password));
            }
            Msg::Prepare if self.is_password_good() => {
                let password = self.password.0.clone();
                self.ask_disk(Doing::Moment, |d| Ask::Prepare(d, password));
            }
            Msg::Settings => {
                self.state.settings = !self.state.settings;
                self.backend.ask(Ask::Remember(self.state.clone()));
            }
            Msg::Remind => {
                self.state.remind = !self.state.remind;
                self.backend.ask(Ask::Remember(self.state.clone()));
            }
            Msg::Show => {
                if let Some(at) = &self.went {
                    self.backend.ask(Ask::Show(at.clone()));
                }
            }
            _ => {}
        }
    }

    fn view(&self, env: &Env) -> Node<Msg> {
        match self.page {
            Page::Which | Page::Folder(_) | Page::File(_) => look::draw(self, env),
            _ => pages::draw(self, env),
        }
    }

    fn key(&mut self, key: &Key, cx: &mut Cx<Msg>) {
        match key.code {
            _ if key.press == Press::Up => {}
            Code::Escape if self.page != Page::Home => self.update(Msg::Back, cx),
            Code::Char('q' | 'w') if key.mods.ctrl => cx.quit(0),
            _ => {}
        }
    }
}
