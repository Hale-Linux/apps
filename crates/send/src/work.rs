//! What the window asks for and what it is told.

use crate::{
    PORT,
    hub::{Event, Hub, downloads},
    inbox::sweep,
    net::{self, Network, lets_through},
    server::Server,
};
use hale_apps_common::{
    bus::{Buses, Trouble},
    files::Root,
    haled::{Haled, Step},
    portal,
};
use hale_ui::{Lang, Words, t};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashSet,
    fs, io,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, MutexGuard, PoisonError,
        atomic::{AtomicBool, Ordering},
        mpsc::channel,
    },
    thread,
    time::Duration,
};

/// A question or an order.
#[derive(Clone, Debug, PartialEq)]
pub enum Ask {
    /// Looks at the network and serves the page if that is fine.
    Look,
    /// This network is at home.
    Trust(String),
    /// Asks haled to let phones through.
    OpenDoor,
    /// The numbers were compared.
    Decide(bool),
    /// A new code; the phone of now has to go.
    Renew,
    /// Lets the person choose files for the phone.
    ChooseFiles,
    /// Offers these.
    Offer(Vec<PathBuf>),
    /// Takes one back, or stops it.
    Withdraw(String),
    /// Sends what is in the field.
    Say(String),
    /// Lets the person choose where files go.
    ChooseFolder,
    /// Shows files, or the folder.
    Show(Option<PathBuf>),
    /// Puts text into the clipboard.
    Copy(String),
    /// Opens an address in the browser.
    Browse(String),
}

/// Whether phones get through the firewall.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Door {
    /// They do.
    Open,
    /// They do not, but haled can change that.
    Shut,
    /// Nobody can tell; the page says what to do when it does not work.
    Unknown,
}

/// How it stands.
#[derive(Clone, Debug, PartialEq)]
pub enum Standing {
    /// This computer is in no network at home.
    NoNetwork,
    /// The Wi-Fi has no password.
    OpenWifi(Network),
    /// The person has to say whether this network is at home.
    Unknown(Network),
    /// The page is served at this address.
    Serving(Network, String, Door),
    /// It cannot be served.
    Failed(Words),
}

/// An answer.
#[derive(Clone, Debug, PartialEq)]
pub enum Told {
    /// See [`Ask::Look`].
    Standing(Standing),
    /// Something that the phone did.
    Event(Event),
    /// This is offered to the phone now: a number, a name, a size.
    Offered(String, String, u64),
    /// Files go here.
    Folder(PathBuf),
    /// How far [`Ask::OpenDoor`] is; `false` when the approval screen waits.
    Asking(bool),
    /// See [`Ask::OpenDoor`].
    Door(Result<(), Words>),
    /// Something did not work.
    Trouble(Words),
    /// It is in the clipboard.
    Copied,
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

/// What is remembered.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Memory {
    /// The networks at home.
    pub trusted: HashSet<String>,
    /// Where files go, if not to the downloads.
    pub folder: Option<PathBuf>,
}

/// Where things are on this computer.
#[derive(Clone, Debug)]
pub struct Places {
    /// The home folder.
    pub home: PathBuf,
    /// Where the memory is kept.
    pub memory: PathBuf,
    /// The port; tests have others.
    pub port: u16,
}

impl Places {
    /// Those of this person.
    pub fn here() -> Option<Self> {
        let home = std::env::home_dir()?;
        let own = std::env::var_os("XDG_STATE_HOME").map(PathBuf::from).filter(|p| p.is_absolute());
        let memory = own.unwrap_or_else(|| home.join(".local/state")).join("hale/send.json");
        Some(Self { home, memory, port: PORT })
    }

    fn remembered(&self) -> Memory {
        let text = fs::read_to_string(&self.memory).unwrap_or_default();
        serde_json::from_str(&text).unwrap_or_default()
    }

    fn remember(&self, m: &Memory) {
        let new = self.memory.with_extension("new");
        let done = self.memory.parent().map_or(Ok(()), fs::create_dir_all);
        let done = done.and_then(|()| fs::write(&new, serde_json::to_vec_pretty(m)?)).and_then(|()| fs::rename(&new, &self.memory));
        if let Err(e) = done {
            eprintln!("hale-send: nothing was remembered: {e}");
        }
    }

    fn folder(&self) -> PathBuf {
        self.remembered().folder.filter(|f| f.is_dir()).unwrap_or_else(|| downloads(&self.home))
    }
}

/// What runs now.
#[derive(Default)]
struct Running {
    network: Option<Network>,
    server: Option<Server>,
    hub: Option<Arc<Hub>>,
}

/// The computer this program runs on.
#[derive(Clone)]
pub struct Computer(Arc<Inner>);

struct Inner {
    places: Option<Places>,
    buses: Buses,
    running: Mutex<Running>,
    tell: Mutex<Option<(Tell, Lang)>>,
    open: AtomicBool,
}

impl Computer {
    /// Works on these places.
    pub fn new(places: Option<Places>, buses: Buses) -> Self {
        let (running, tell) = (Mutex::default(), Mutex::default());
        Self(Arc::new(Inner { places, buses, running, tell, open: AtomicBool::new(true) }))
    }

    /// Stops to serve the page.
    pub fn close(&self) {
        self.0.open.store(false, Ordering::SeqCst);
        *self.0.running() = Running::default();
    }
}

/// The window's end of it: when the window goes, so does the server.
pub struct Window(pub Computer);

impl Drop for Window {
    fn drop(&mut self) {
        self.0.close();
    }
}

impl Backend for Window {
    fn begin(&mut self, tell: Tell, lang: Lang) {
        let inner = self.0.0.clone();
        *inner.tell.lock().unwrap_or_else(PoisonError::into_inner) = Some((tell, lang));
        let (say, ears) = channel();
        net::watch(&inner.buses, move || say.send(()).is_ok());
        let weak = Arc::downgrade(&inner);
        let started = thread::Builder::new().name("network".into()).spawn(move || {
            while ears.recv().is_ok() {
                // One change brings many signals; a short rest makes one look out of them.
                thread::sleep(Duration::from_millis(700));
                while ears.try_recv().is_ok() {}
                match weak.upgrade().filter(|i| i.open.load(Ordering::SeqCst)) {
                    Some(inner) => inner.look_again(),
                    None => return,
                }
            }
        });
        if let Err(e) = started {
            eprintln!("hale-send: changes of the network are not noticed: {e}");
        }
    }

    fn ask(&mut self, ask: Ask) {
        let inner = self.0.0.clone();
        let started = thread::Builder::new().name("work".into()).spawn(move || inner.answer(ask));
        if let Err(e) = started {
            eprintln!("hale-send: no thread for the work: {e}");
        }
    }
}

impl Inner {
    fn running(&self) -> MutexGuard<'_, Running> {
        self.running.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn tell(&self, told: Told) {
        let tell = self.tell.lock().unwrap_or_else(PoisonError::into_inner).clone();
        if let Some((tell, _)) = tell {
            tell(told);
        }
    }

    fn lang(&self) -> Lang {
        self.tell.lock().unwrap_or_else(PoisonError::into_inner).as_ref().map_or(Lang::Tr, |t| t.1)
    }

    fn trouble(&self, e: &Trouble) {
        eprintln!("hale-send: {e:?}");
        self.tell(Told::Trouble(e.words()));
    }

    /// The network may be another one now. Nothing happens when it is the same.
    fn look_again(self: &Arc<Self>) {
        let now = net::find(&self.buses).ok().flatten();
        if self.running().network != now {
            self.look();
        }
    }

    fn look(self: &Arc<Self>) {
        let Some(places) = &self.places else { return };
        let network = match net::find(&self.buses) {
            Ok(n) => n,
            Err(e) => {
                eprintln!("hale-send: {e:?}");
                None
            }
        };
        // Only one address is served at a time, and none while it is not clear that it may be.
        let old = std::mem::take(&mut *self.running());
        drop(old);
        self.running().network.clone_from(&network);
        let standing = match network {
            None => Standing::NoNetwork,
            Some(n) if n.open => Standing::OpenWifi(n),
            Some(n) if !places.remembered().trusted.contains(&n.uuid) => Standing::Unknown(n),
            Some(n) => match self.serve(places, &n) {
                Ok(address) => Standing::Serving(n, address, self.door(places.port)),
                Err(e) => Standing::Failed(cannot_serve(&e)),
            },
        };
        self.tell(Told::Folder(places.folder()));
        self.tell(Told::Standing(standing));
    }

    fn serve(self: &Arc<Self>, places: &Places, network: &Network) -> io::Result<String> {
        let folder = places.folder();
        fs::create_dir_all(&folder)?;
        let folder = Arc::new(Root::open(&folder)?);
        sweep(&folder);
        let weak = Arc::downgrade(self);
        let ear = Arc::new(move |e| {
            if let Some(i) = weak.upgrade() {
                i.tell(Told::Event(e));
            }
        });
        let hub = Arc::new(Hub::new(folder, ear)?);
        let server = Server::start(hub.clone(), network.address, places.port)?;
        let address = server.address();
        let mut r = self.running();
        if !self.open.load(Ordering::SeqCst) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        (r.server, r.hub) = (Some(server), Some(hub));
        Ok(address)
    }

    fn door(&self, port: u16) -> Door {
        let audit = Haled::at(&self.buses).and_then(|h| h.look("sys_network_security", "audit"));
        let Ok(audit) = audit else { return Door::Unknown };
        if audit["firewall"] != "on" {
            return Door::Unknown;
        }
        let list = |n: &str| -> Vec<String> {
            audit[n].as_array().into_iter().flatten().filter_map(Value::as_str).map(str::to_owned).collect()
        };
        if lets_through(&list("open_ports"), port) || list("open_services").iter().any(|s| s == "hale-send") {
            Door::Open
        } else {
            Door::Shut
        }
    }

    fn open_door(&self) {
        let port = self.places.as_ref().map_or(PORT, |p| p.port);
        let reason = t("Telefonun bu bilgisayara bağlanabilsin diye.", "So that your phone can connect to this computer.");
        let done = Haled::at(&self.buses).and_then(|h| {
            let args = json!({"port": format!("{port}/tcp")});
            h.carry_out("sys_network_security", "firewall_add_port", args, reason.get(self.lang()), |step| {
                self.tell(Told::Asking(step == Step::Working));
            })
        });
        self.tell(Told::Door(done.map_err(|e| e.words())));
    }

    fn hub(&self) -> Option<Arc<Hub>> {
        self.running().hub.clone()
    }

    fn answer(self: &Arc<Self>, ask: Ask) {
        let Some(places) = &self.places else { return };
        match ask {
            Ask::Look | Ask::Renew => self.look(),
            Ask::Trust(uuid) => {
                let mut m = places.remembered();
                m.trusted.insert(uuid);
                places.remember(&m);
                self.look();
            }
            Ask::OpenDoor => self.open_door(),
            Ask::Decide(yes) => {
                if let Some(h) = self.hub() {
                    h.decide(yes);
                }
                if !yes {
                    // The page of that phone gets its answer before the code changes.
                    thread::sleep(Duration::from_millis(800));
                    self.look();
                }
            }
            Ask::ChooseFiles => {
                let title = t("Telefona gidecek dosyalar", "Files for the phone");
                match portal::choose(&self.buses, portal::Choose::Files, &title, self.lang()) {
                    Ok(all) => self.offer(&all),
                    Err(e) => self.trouble(&e),
                }
            }
            Ask::Offer(all) => self.offer(&all),
            Ask::Withdraw(id) => {
                if let Some(h) = self.hub() {
                    h.withdraw(&id);
                }
            }
            Ask::Say(text) => {
                if let Some(h) = self.hub() {
                    h.say(&text);
                }
            }
            Ask::ChooseFolder => self.choose_folder(places),
            Ask::Show(what) => {
                let shown = match what {
                    Some(p) => portal::show(&self.buses, &[&p]),
                    None => portal::open_folder(&self.buses, &places.folder()),
                };
                if let Err(e) = shown {
                    self.trouble(&e);
                }
            }
            Ask::Copy(text) => match portal::copy(&text) {
                Ok(()) => self.tell(Told::Copied),
                Err(e) => {
                    eprintln!("hale-send: {e}");
                    self.tell(Told::Trouble(t("Kopyalanamadı.", "It could not be copied.")));
                }
            },
            Ask::Browse(address) if portal::is_web(&address) => {
                if let Err(e) = portal::open_address(&self.buses, &address) {
                    self.trouble(&e);
                }
            }
            Ask::Browse(_) => {}
        }
    }

    fn offer(&self, all: &[PathBuf]) {
        let Some(hub) = self.hub() else { return };
        for path in all.iter().take(200) {
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            let name = hale_apps_common::shown(&name);
            match (hub.offer(path), fs::metadata(path)) {
                (Ok(id), Ok(m)) => self.tell(Told::Offered(id, name, m.len())),
                _ => self.tell(Told::Trouble(t(
                    format!("“{name}” gönderilemiyor. Klasörleri önce tek dosya hâline getir."),
                    format!("“{name}” cannot be sent. Turn folders into a single file first."),
                ))),
            }
        }
    }

    fn choose_folder(&self, places: &Places) {
        let title = t("Dosyalar nereye gelsin?", "Where should files go?");
        let chosen = match portal::choose(&self.buses, portal::Choose::Folder, &title, self.lang()) {
            Ok(all) => all.into_iter().next(),
            Err(e) => return self.trouble(&e),
        };
        let Some(folder) = chosen else { return };
        match Root::open(&folder) {
            Ok(root) if is_writable(&root) => {
                if let Some(h) = self.hub() {
                    h.set_folder(Arc::new(root));
                }
                places.remember(&Memory { folder: Some(folder.clone()), ..places.remembered() });
                self.tell(Told::Folder(folder));
            }
            _ => self.tell(Told::Trouble(t("Bu klasöre yazılamıyor. Başka birini seç.", "This folder cannot be written to. Choose another one."))),
        }
    }
}

fn is_writable(folder: &Root) -> bool {
    use rustix::fs::{Access, AtFlags, accessat};
    accessat(folder.as_folder(), Path::new("."), Access::WRITE_OK, AtFlags::empty()).is_ok()
}

fn cannot_serve(e: &io::Error) -> Words {
    eprintln!("hale-send: the page cannot be served: {e}");
    match e.kind() {
        io::ErrorKind::AddrInUse => t(
            "Aktar başka bir pencerede açık ya da başka bir uygulama yerini tutuyor. Onu kapatıp yeniden dene.",
            "Send is open in another window, or another app holds its place. Close that and try again.",
        ),
        io::ErrorKind::PermissionDenied => t(
            "Dosyaların geleceği klasör açılamadı. Başka bir klasör seç.",
            "The folder for the files could not be opened. Choose another one.",
        ),
        _ => t("Biraz sonra yeniden dene.", "Try again in a moment."),
    }
}
