//! The window: four short ways, none of which has to be gone.

use crate::{
    pages,
    table::Table,
    work::{Ask, Backend, Look, Tell, Told},
};
use hale_apps_common::{frame::page as page_top, looks::Looks};
use hale_ui::{Words, prelude::*};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

/// What is open.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Page {
    /// The four ways.
    Home,
    /// What one used before.
    Programs,
    /// One of them.
    Program(usize),
    /// Bright or dark.
    Looks,
    /// How to talk to Memo.
    Memo,
}

/// How an installation is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Doing {
    /// The approval screen waits.
    Asked,
    /// It is being installed.
    Working,
    /// It did not work.
    Failed(Words),
}

/// Everything that can happen.
#[derive(Clone, Debug)]
pub enum Msg {
    /// The desktop has turned to night or day, or nothing shall move.
    Looks(Looks),
    /// Opens a page.
    Go(Page),
    /// One step back.
    Back,
    /// Something is typed into the search.
    Type(String),
    /// Opens the first that was found.
    First,
    /// Installs an app.
    Install(String),
    /// Opens an app.
    Open(String),
    /// Starts a program that is here already.
    Run(String),
    /// Opens the page in the browser.
    Browse(String),
    /// Changes the look.
    Look(Look),
    /// Opens Memo.
    Memo,
    /// Closes the window.
    Close,
    /// An answer.
    Told(Told),
}

/// The program.
pub struct Steps {
    backend: Box<dyn Backend>,
    /// What is known.
    pub table: Table,
    /// What is open.
    pub page: Page,
    /// What is typed into the search.
    pub typed: String,
    /// The apps that are installed.
    pub installed: HashSet<String>,
    /// The apps that are on their way.
    pub doing: HashMap<String, Doing>,
    /// How the desktop looks.
    pub look: Option<Look>,
    /// Memo is set up.
    pub memo: bool,
    /// What did not work.
    pub trouble: Option<Words>,
}

impl Steps {
    /// A window with this behind it.
    pub fn new(backend: Box<dyn Backend>) -> Self {
        Self {
            backend,
            table: Table::read(),
            page: Page::Home,
            typed: String::new(),
            installed: HashSet::new(),
            doing: HashMap::new(),
            look: None,
            memo: false,
            trouble: None,
        }
    }

    fn told(&mut self, told: Told) {
        match told {
            Told::Installed(all) => self.installed.extend(all),
            Told::Installing(id, working) => {
                self.doing.insert(id, if working { Doing::Working } else { Doing::Asked });
            }
            Told::Install(id, Ok(())) => {
                self.doing.remove(&id);
                self.installed.insert(id);
            }
            Told::Install(id, Err(why)) => {
                self.doing.insert(id, Doing::Failed(why));
            }
            Told::Session { look, memo } => (self.look, self.memo) = (look, memo),
            Told::Trouble(why) => self.trouble = Some(why),
        }
    }

    fn go(&mut self, page: Page, cx: &mut Cx<Msg>) {
        (self.page, self.trouble) = (page, None);
        cx.unfocus();
        match page {
            Page::Programs => cx.focus("search"),
            Page::Program(i) => {
                cx.to_top(page_top("program"));
                if let Some(u) = self.table.used.get(i) {
                    self.backend.ask(Ask::Installed(u.apps.clone()));
                }
            }
            // Somebody may have changed it elsewhere meanwhile.
            Page::Looks | Page::Memo => self.backend.ask(Ask::Session),
            Page::Home => {}
        }
    }
}

impl App for Steps {
    type Msg = Msg;

    fn start(&mut self, cx: &mut Cx<Msg>) {
        let to = cx.sender();
        let tell: Tell = Arc::new(move |told| to.send(Msg::Told(told)));
        self.backend.begin(tell, cx.lang());
        self.backend.ask(Ask::Session);
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx<Msg>) {
        match msg {
            Msg::Looks(looks) => looks.apply(cx),
            Msg::Told(told) => self.told(told),
            Msg::Go(page) => self.go(page, cx),
            Msg::Back => {
                let to = if matches!(self.page, Page::Program(_)) { Page::Programs } else { Page::Home };
                self.go(to, cx);
            }
            Msg::Type(text) => {
                self.typed = text;
                cx.to_top(page_top("programs"));
            }
            Msg::First => {
                if let Some(i) = self.table.find(&self.typed).first().filter(|_| !self.typed.trim().is_empty()) {
                    self.go(Page::Program(*i), cx);
                }
            }
            Msg::Install(id) => {
                let busy = matches!(self.doing.get(&id), Some(Doing::Asked | Doing::Working));
                if let Some(app) = self.table.apps.get(&id).filter(|_| !busy && !self.installed.contains(&id)) {
                    self.trouble = None;
                    self.doing.insert(id.clone(), Doing::Working);
                    self.backend.ask(Ask::Install(id, app.name.clone()));
                }
            }
            Msg::Open(id) if self.installed.contains(&id) => self.backend.ask(Ask::Open(id)),
            Msg::Open(_) => {}
            Msg::Run(program) => self.backend.ask(Ask::Run(program)),
            Msg::Browse(address) => self.backend.ask(Ask::Browse(address)),
            Msg::Look(look) => {
                (self.look, self.trouble) = (Some(look), None);
                self.backend.ask(Ask::Look(look));
            }
            Msg::Memo => self.backend.ask(Ask::Memo { ready: self.memo }),
            Msg::Close => cx.quit(0),
        }
    }

    fn view(&self, env: &Env) -> Node<Msg> {
        pages::draw(self, env)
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
