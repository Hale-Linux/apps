//! The window: what was found, what is chosen, what is being done.

use crate::{
    pages,
    scan::{Report, Seen, Thing, is_film},
    trash::{Thrown, Why},
    work::{Ask, Backend, Told},
};
use hale_apps_common::{count, looks::Looks};
use hale_ui::{Words, lang::bytes, prelude::*};
use std::{collections::HashSet, path::PathBuf, sync::Arc};

/// The pages.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Page {
    /// What fills the disk.
    #[default]
    Home,
    /// Films and videos.
    Films,
    /// Other large files.
    Large,
    /// Downloads that lay still for long.
    Still,
    /// Files that are there more than once.
    Copies,
    /// What removed apps left behind.
    Left,
    /// The trash.
    Trash,
}

/// What is being done.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doing {
    /// Looking at everything.
    Looking(Seen),
    /// Moving so many things of so many to the trash.
    Throwing(usize, usize),
    /// Bringing them back.
    Returning,
    /// Emptying the trash: so many of so many.
    Emptying(usize, usize),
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

/// Everything that can happen.
#[derive(Clone, Debug)]
pub enum Msg {
    /// The desktop has turned to night or day, or nothing shall move.
    Looks(Looks),
    /// Opens a page.
    Go(Page),
    /// Chooses something in the list, or no longer.
    Toggle(usize),
    /// Chooses everything in the list, or nothing.
    All,
    /// Looks at everything again.
    Look,
    /// Moves what is chosen to the trash.
    Throw,
    /// Brings back what went last.
    Undo,
    /// Empties the trash.
    Empty,
    /// Shows what is chosen in the file manager.
    Show,
    /// Opens the trash in the file manager.
    ShowTrash,
    /// Opens the place where apps are removed.
    ShowApps,
    /// An answer.
    Told(Box<Told>),
}

/// The program.
pub struct Space {
    backend: Box<dyn Backend>,
    /// The page that is open.
    pub page: Page,
    /// What was found.
    pub report: Option<Report>,
    /// Nothing could be found out.
    pub failed: bool,
    /// What is being done.
    pub doing: Option<Doing>,
    /// What is chosen on this page.
    pub chosen: HashSet<PathBuf>,
    /// What came of the last thing.
    pub news: Option<News>,
    /// What went to the trash last.
    pub last: Vec<Thrown>,
    /// How many restore points there are.
    pub points: usize,
}

impl Space {
    /// A window; nothing is looked at before it opens.
    pub fn new(backend: Box<dyn Backend>) -> Self {
        Self {
            backend,
            page: Page::Home,
            report: None,
            failed: false,
            doing: None,
            chosen: HashSet::new(),
            news: None,
            last: Vec::new(),
            points: 0,
        }
    }

    /// The time, in milliseconds since 1970.
    pub fn now(&self) -> i64 {
        self.backend.now()
    }

    /// What is listed on this page: a thing, and the room that is gained without it.
    pub fn listed(&self) -> Vec<(&Thing, u64)> {
        let Some(r) = &self.report else { return Vec::new() };
        let all = match self.page {
            Page::Home | Page::Trash => return Vec::new(),
            Page::Copies => return r.copies.iter().map(|c| (&c.kept, c.room())).collect(),
            Page::Films => &r.films,
            Page::Large => &r.large,
            Page::Still => &r.still,
            Page::Left => &r.left,
        };
        all.iter().map(|t| (t, t.room)).collect()
    }

    /// How much room what is chosen takes.
    pub fn gain(&self) -> u64 {
        self.listed().iter().filter(|(t, _)| self.chosen.contains(&t.path)).map(|(_, room)| room).sum()
    }

    fn look(&mut self) {
        self.doing = Some(Doing::Looking(Seen::Files(0)));
        self.failed = false;
        self.backend.ask(Ask::Scan);
        self.backend.ask(Ask::Points);
    }

    fn go(&mut self, page: Page, cx: &mut Cx<Msg>) {
        self.page = page;
        self.chosen.clear();
        self.news = None;
        cx.unfocus();
        cx.to_top("list");
    }

    fn throw(&mut self) {
        let Some(r) = &self.report else { return };
        let ask = if self.page == Page::Copies {
            let all: Vec<_> = r.copies.iter().filter(|c| self.chosen.contains(&c.kept.path)).cloned().collect();
            (all.iter().map(|c| c.others.len()).sum(), Ask::ThrowCopies(all))
        } else {
            let all = self.listed().into_iter().filter(|(t, _)| self.chosen.contains(&t.path));
            let all: Vec<Thing> = all.map(|(t, _)| t.clone()).collect();
            (all.len(), Ask::Throw(all))
        };
        if ask.0 > 0 {
            self.news = None;
            self.doing = Some(Doing::Throwing(0, ask.0));
            self.backend.ask(ask.1);
        }
    }

    fn told(&mut self, told: Told) {
        match told {
            Told::Seen(seen) => {
                if let Some(Doing::Looking(s)) = &mut self.doing {
                    *s = seen;
                }
            }
            Told::Report(report) => {
                self.doing = None;
                self.failed = report.is_none();
                self.report = report.map(|r| *r);
            }
            Told::Moved(n) => {
                if let Some(Doing::Throwing(at, _) | Doing::Emptying(at, _)) = &mut self.doing {
                    *at = n;
                }
            }
            Told::Thrown(thrown, stayed) => {
                self.doing = None;
                self.chosen.clear();
                let room: u64 = thrown.iter().map(|t| t.room).sum();
                if let Some(r) = &mut self.report {
                    r.forget(&thrown);
                }
                self.news = Some(gone(&thrown, &stayed, room));
                self.last = thrown;
            }
            Told::Back(back, not) => {
                self.news = Some(returned(&back, &not));
                self.last.clear();
                // What came back has to be found again.
                self.look();
            }
            Told::Points(n) => self.points = n,
            Told::Emptied(done) => {
                let before = self.report.as_ref().map_or(0, |r| r.sizes.trash);
                self.last.clear();
                self.news = Some(pages::emptied(done, before, self.points));
                self.look();
            }
            Told::NotShown => {
                self.news = Some(News {
                    tone: Tone::Bad,
                    title: t("Açılamadı.", "It did not open."),
                    detail: t("Dosya yöneticisinden bakabilirsin.", "You can look in the file manager."),
                });
            }
        }
    }
}

impl Report {
    /// Takes what is in the trash now out of the lists.
    fn forget(&mut self, thrown: &[Thrown]) {
        let inside = |t: &Thing| thrown.iter().any(|g| t.path.starts_with(&g.path));
        for list in [&mut self.films, &mut self.large, &mut self.still, &mut self.left] {
            list.retain(|t| !inside(t));
        }
        for c in &mut self.copies {
            c.others.retain(|t| !inside(t));
        }
        self.copies.retain(|c| !c.others.is_empty() && !inside(&c.kept));
        for g in thrown {
            let from = if g.path.starts_with(".var") {
                &mut self.sizes.apps
            } else if is_film(&g.path) {
                &mut self.sizes.films
            } else {
                &mut self.sizes.other
            };
            *from = from.saturating_sub(g.room);
            self.sizes.trash += g.room;
        }
        self.thrown += thrown.len();
    }
}

/// Why something stayed, as a sentence.
fn because(why: Why) -> Words {
    match why {
        Why::Changed => t("Sen baktıktan sonra değişmiş.", "It has changed since you looked at it."),
        Why::Gone => t("Artık yerinde değil.", "It is no longer there."),
        Why::Full => t(
            "Diskte hiç yer kalmamış. Önce çöp kutusunu boşalt.",
            "There is no space left at all. Empty the trash first.",
        ),
        Why::NotAllowed => t("Sistem buna izin vermedi.", "The system did not allow it."),
        Why::Taken => t("Yerinde aynı adda başka bir şey var.", "Something else has its name and place now."),
        Why::Failed(_) => t("Disk bir hata bildirdi.", "The disk reported an error."),
    }
}

fn stayed_words(stayed: &[(PathBuf, Why)]) -> Words {
    let Some((path, why)) = stayed.first() else { return Words::default() };
    let name = hale_apps_common::shown(&path.file_name().unwrap_or_default().to_string_lossy());
    let why = because(*why);
    match stayed.len() {
        1 => t(format!("“{name}” yerinde kaldı. {}", why.tr), format!("“{name}” stayed. {}", why.en)),
        n => t(
            format!("“{name}” ve {} tanesi daha yerinde kaldı. {}", n - 1, why.tr),
            format!("“{name}” and {} more stayed. {}", n - 1, why.en),
        ),
    }
}

fn gone(thrown: &[Thrown], stayed: &[(PathBuf, Why)], room: u64) -> News {
    if thrown.is_empty() {
        return News {
            tone: Tone::Bad,
            title: t("Hiçbir şey taşınmadı.", "Nothing was moved."),
            detail: stayed_words(stayed),
        };
    }
    let (n, size) = (count(thrown.len(), "öğe", "item", "items"), bytes(room));
    let title = t(format!("{} çöp kutusunda ({}).", n.tr, size.tr), format!("{} in the trash ({}).", n.en, size.en));
    if stayed.is_empty() {
        let detail = t("Yer, çöp kutusu boşalınca açılır.", "The space is free once the trash is emptied.");
        News { tone: Tone::Good, title, detail }
    } else {
        News { tone: Tone::Care, title, detail: stayed_words(stayed) }
    }
}

/// Where things are that did not come back: still in the trash, unless somebody has emptied that.
fn not_back(not: &[(PathBuf, Why)]) -> Words {
    let mut all: Vec<_> = not.iter().filter(|(_, why)| *why != Why::Gone).collect();
    let mut at = t("çöp kutusunda duruyor.", "still in the trash.");
    if all.is_empty() {
        all.extend(not);
        at = t("artık çöp kutusunda değil.", "no longer in the trash.");
    }
    let Some((path, why)) = all.first() else { return Words::default() };
    let name = hale_apps_common::shown(&path.file_name().unwrap_or_default().to_string_lossy());
    let why = match *why {
        Why::Gone => Words::default(),
        Why::Taken => t(" Eski yerinde aynı adda başka bir şey var.", " Something else has its name and place now."),
        // Emptying the trash would take it along, so that is no advice here.
        Why::Full => t(" Diskte hiç yer kalmamış.", " There is no space left at all."),
        other => t(format!(" {}", because(other).tr), format!(" {}", because(other).en)),
    };
    match all.len() - 1 {
        0 => t(format!("“{name}” {}{}", at.tr, why.tr), format!("“{name}” is {}{}", at.en, why.en)),
        n => t(
            format!("“{name}” ve {n} tanesi daha {}{}", at.tr, why.tr),
            format!("“{name}” and {n} more are {}{}", at.en, why.en),
        ),
    }
}

fn returned(back: &[Thrown], not: &[(PathBuf, Why)]) -> News {
    if back.is_empty() {
        let title = t("Geri gelmedi.", "Nothing came back.");
        return News { tone: Tone::Bad, title, detail: not_back(not) };
    }
    let n = count(back.len(), "öğe", "item", "items");
    let title = t(format!("{} eski yerinde.", n.tr), format!("{} back in place.", n.en));
    News { tone: if not.is_empty() { Tone::Good } else { Tone::Care }, title, detail: not_back(not) }
}

impl App for Space {
    type Msg = Msg;

    fn start(&mut self, cx: &mut Cx<Msg>) {
        let to = cx.sender();
        self.backend.begin(Arc::new(move |told| to.send(Msg::Told(Box::new(told)))));
        self.look();
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx<Msg>) {
        // One thing at a time: whatever is chosen or pressed while files move would mean something else
        // by the time it is done.
        let busy = self.doing.is_some();
        match msg {
            Msg::Looks(looks) => looks.apply(cx),
            Msg::Told(told) => self.told(*told),
            Msg::Go(page) if !matches!(self.doing, Some(Doing::Throwing(..) | Doing::Emptying(..))) => {
                self.go(page, cx);
            }
            _ if busy => {}
            Msg::Toggle(i) => {
                let Some(path) = self.listed().get(i).map(|(t, _)| t.path.clone()) else { return };
                self.news = None;
                if !self.chosen.remove(&path) {
                    self.chosen.insert(path);
                }
            }
            Msg::All => {
                let all: HashSet<PathBuf> = self.listed().iter().map(|(t, _)| t.path.clone()).collect();
                self.chosen = if self.chosen.len() == all.len() { HashSet::new() } else { all };
            }
            Msg::Look => {
                self.news = None;
                self.look();
            }
            Msg::Throw => self.throw(),
            Msg::Undo if !self.last.is_empty() => {
                self.doing = Some(Doing::Returning);
                self.backend.ask(Ask::BringBack(self.last.clone()));
            }
            Msg::Empty => {
                let n = self.report.as_ref().map_or(0, |r| r.thrown);
                self.doing = Some(Doing::Emptying(0, n));
                self.backend.ask(Ask::Empty);
            }
            Msg::Show => {
                let all: Vec<PathBuf> = self
                    .listed()
                    .iter()
                    .map(|(t, _)| &t.path)
                    .filter(|p| self.chosen.contains(*p))
                    .take(20)
                    .cloned()
                    .collect();
                self.backend.ask(Ask::Show(all));
            }
            Msg::ShowTrash => self.backend.ask(Ask::ShowTrash),
            Msg::ShowApps => self.backend.ask(Ask::ShowApps),
            Msg::Go(_) | Msg::Undo => {}
        }
    }

    fn view(&self, env: &Env) -> Node<Msg> {
        pages::draw(self, env)
    }

    fn key(&mut self, key: &Key, cx: &mut Cx<Msg>) {
        match key.code {
            _ if key.press == Press::Up => {}
            Code::Escape if self.page != Page::Home => self.update(Msg::Go(Page::Home), cx),
            Code::F(5) => self.update(Msg::Look, cx),
            Code::Char('q' | 'w') if key.mods.ctrl => cx.quit(0),
            _ => {}
        }
    }
}
