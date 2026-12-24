//! The window: the code, the number, and what went to and fro.

use crate::{
    hub::{Event, Fail},
    pages,
    work::{Ask, Backend, Door, Standing, Tell, Told},
};
use hale_apps_common::{looks::Looks, portal::is_web};
use hale_ui::{Picture, Words, prelude::*};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

/// How a transfer is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum How {
    /// The phone can fetch it.
    Offered,
    /// So many bytes are there.
    Moving(u64),
    /// It is there; for a file from the phone, here.
    Arrived(Option<PathBuf>),
    /// It is not.
    Failed(Fail),
}

/// Something that goes to or comes from the phone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transfer {
    /// Its number.
    pub id: String,
    /// Its name.
    pub name: String,
    /// It goes to the phone.
    pub out: bool,
    /// Its size.
    pub size: u64,
    /// How it is doing.
    pub how: How,
}

/// Who is there.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Guest {
    /// Nobody.
    #[default]
    None,
    /// A phone with this name and number waits.
    Knocks(String, u16),
    /// A phone is connected.
    In(String),
}

/// Everything that can happen.
#[derive(Clone, Debug)]
pub enum Msg {
    /// The desktop has turned to night or day, or nothing shall move.
    Looks(Looks),
    /// Looks at the network again, or makes a new code.
    Again,
    /// This network is at home.
    Trust,
    /// Asks for the way through the firewall.
    OpenDoor,
    /// The numbers were compared.
    Decide(bool),
    /// Chooses files for the phone.
    Choose,
    /// Chooses where files go.
    Folder,
    /// Shows the folder.
    ShowFolder,
    /// A line of the list was pressed.
    Line(usize),
    /// Something is typed for the phone.
    Write(String),
    /// Sends it.
    Say,
    /// Copies the address of the page.
    CopyAddress,
    /// Copies the text that came.
    CopyText,
    /// Opens the address that came.
    Browse,
    /// An answer.
    Told(Box<Told>),
}

/// The program.
pub struct Send {
    backend: Box<dyn Backend>,
    waiting: Vec<PathBuf>,
    /// How it stands; `None` until it is known.
    pub standing: Option<Standing>,
    /// The code, drawn once for the size it is shown at.
    code: RefCell<Option<(u32, Rc<Picture>)>>,
    /// Who is there.
    pub guest: Guest,
    /// Everything of today, the newest first.
    pub list: Vec<Transfer>,
    /// The last text that came.
    pub text: Option<String>,
    /// What is typed for the phone.
    pub typed: String,
    /// Where files go.
    pub folder: PathBuf,
    /// haled is asked: `false` while the person has to answer.
    pub asking: Option<bool>,
    /// What there is to say.
    pub news: Option<(Tone, Words)>,
}

impl Send {
    /// A window. These files are offered as soon as a phone is there.
    pub fn new(backend: Box<dyn Backend>, files: Vec<PathBuf>) -> Self {
        Self {
            backend,
            waiting: files,
            standing: None,
            code: RefCell::new(None),
            guest: Guest::None,
            list: Vec::new(),
            text: None,
            typed: String::new(),
            folder: PathBuf::new(),
            asking: None,
            news: None,
        }
    }

    /// How many files wait for a phone.
    pub fn waiting(&self) -> usize {
        self.waiting.len()
    }

    /// The code for the phone, about so many pixels wide.
    pub fn code(&self, size: u32) -> Option<Rc<Picture>> {
        let Some(Standing::Serving(_, address, _)) = &self.standing else { return None };
        let mut kept = self.code.borrow_mut();
        if kept.as_ref().is_none_or(|(s, _)| *s != size) {
            *kept = crate::qr::draw(address, size).map(|p| (size, Rc::new(p)));
        }
        kept.as_ref().map(|(_, p)| p.clone())
    }

    fn standing(&mut self, s: Standing) {
        self.guest = Guest::None;
        // What was on its way is over; the server that carried it is gone.
        for t in &mut self.list {
            if matches!(t.how, How::Offered | How::Moving(_)) {
                t.how = How::Failed(Fail::Stopped);
            }
        }
        self.code.take();
        self.standing = Some(s);
    }

    fn event(&mut self, e: Event) {
        match e {
            Event::Knock { name, code } => {
                self.guest = Guest::Knocks(name, code);
                self.news = None;
            }
            Event::Left => {
                self.guest = Guest::None;
                self.news = Some((
                    Tone::Care,
                    t(
                        "Telefon ayrıldı. Kodu yeniden okutabilirsin.",
                        "The phone has left. You can scan the code again.",
                    ),
                ));
                for t in self.list.iter_mut().filter(|t| !t.out && matches!(t.how, How::Moving(_))) {
                    t.how = How::Failed(Fail::Stopped);
                }
            }
            Event::Moving { id, name, out, done, size } => match self.list.iter_mut().find(|t| t.id == id) {
                Some(t) => t.how = How::Moving(done),
                None => {
                    let name = hale_apps_common::shown(&name);
                    self.list.insert(0, Transfer { id, name, out, size, how: How::Moving(done) });
                    self.list.truncate(1000);
                }
            },
            Event::Arrived(id, name) => {
                let folder = self.folder.clone();
                if let Some(t) = self.list.iter_mut().find(|t| t.id == id) {
                    if let Some(name) = &name {
                        t.name = hale_apps_common::shown(&name.to_string_lossy());
                    }
                    t.how = How::Arrived(name.map(|n| folder.join(n)));
                }
            }
            Event::Failed(id, why) => {
                if let Some(t) = self.list.iter_mut().find(|t| t.id == id) {
                    t.how = How::Failed(why);
                }
            }
            Event::Text(text) => self.text = Some(text),
        }
    }

    fn told(&mut self, told: Told) {
        match told {
            Told::Standing(s) => self.standing(s),
            Told::Event(e) => self.event(e),
            Told::Offered(id, name, size) => {
                self.list.insert(0, Transfer { id, name, out: true, size, how: How::Offered });
            }
            Told::Folder(f) => self.folder = f,
            Told::Asking(working) => self.asking = Some(working),
            Told::Door(done) => {
                self.asking = None;
                match done {
                    Ok(()) => {
                        if let Some(Standing::Serving(_, _, door)) = &mut self.standing {
                            *door = Door::Open;
                        }
                    }
                    Err(why) => self.news = Some((Tone::Bad, why)),
                }
            }
            Told::Trouble(why) => self.news = Some((Tone::Bad, why)),
            Told::Copied => self.news = Some((Tone::Good, t("Kopyalandı.", "Copied."))),
        }
    }
}

impl App for Send {
    type Msg = Msg;

    fn start(&mut self, cx: &mut Cx<Msg>) {
        let to = cx.sender();
        let tell: Tell = Arc::new(move |told| to.send(Msg::Told(Box::new(told))));
        self.backend.begin(tell, cx.lang());
        self.backend.ask(Ask::Look);
    }

    fn update(&mut self, msg: Msg, cx: &mut Cx<Msg>) {
        match msg {
            Msg::Looks(looks) => looks.apply(cx),
            Msg::Told(told) => self.told(*told),
            Msg::Again => {
                self.news = None;
                self.backend.ask(Ask::Renew);
            }
            Msg::Trust => {
                if let Some(Standing::Unknown(n)) = &self.standing {
                    self.backend.ask(Ask::Trust(n.uuid.clone()));
                }
            }
            Msg::OpenDoor if self.asking.is_none() => {
                (self.news, self.asking) = (None, Some(true));
                self.backend.ask(Ask::OpenDoor);
            }
            Msg::Decide(yes) => {
                if let Guest::Knocks(name, _) = &self.guest {
                    self.guest = if yes { Guest::In(name.clone()) } else { Guest::None };
                    self.backend.ask(Ask::Decide(yes));
                    if yes && !self.waiting.is_empty() {
                        self.backend.ask(Ask::Offer(std::mem::take(&mut self.waiting)));
                    }
                }
            }
            Msg::Choose if matches!(self.guest, Guest::In(_)) => {
                self.news = None;
                self.backend.ask(Ask::ChooseFiles);
            }
            Msg::Folder => self.backend.ask(Ask::ChooseFolder),
            Msg::ShowFolder => self.backend.ask(Ask::Show(None)),
            Msg::Line(i) => {
                let Some(t) = self.list.get(i) else { return };
                match &t.how {
                    How::Arrived(Some(path)) => self.backend.ask(Ask::Show(Some(path.clone()))),
                    How::Offered | How::Moving(_) => {
                        self.backend.ask(Ask::Withdraw(t.id.clone()));
                        self.list[i].how = How::Failed(Fail::Stopped);
                    }
                    _ => {}
                }
            }
            Msg::Write(text) => self.typed = text,
            Msg::Say if !self.typed.trim().is_empty() && matches!(self.guest, Guest::In(_)) => {
                self.backend.ask(Ask::Say(std::mem::take(&mut self.typed)));
                self.news = Some((Tone::Good, t("Yazı telefonda.", "The text is on the phone.")));
            }
            Msg::CopyAddress => {
                if let Some(Standing::Serving(_, address, _)) = &self.standing {
                    self.backend.ask(Ask::Copy(address.clone()));
                }
            }
            Msg::CopyText => {
                if let Some(text) = &self.text {
                    self.backend.ask(Ask::Copy(text.clone()));
                }
            }
            Msg::Browse => {
                if let Some(text) = self.text.as_deref().map(str::trim).filter(|x| is_web(x)) {
                    self.backend.ask(Ask::Browse(text.into()));
                }
            }
            _ => {}
        }
    }

    fn view(&self, env: &Env) -> Node<Msg> {
        pages::draw(self, env)
    }

    fn key(&mut self, key: &Key, cx: &mut Cx<Msg>) {
        if key.press != Press::Up && key.mods.ctrl && matches!(key.code, Code::Char('q' | 'w')) {
            cx.quit(0);
        }
    }
}
