//! Who is connected, and what goes to and fro.
//!
//! The secret in the QR code belongs to the first phone that uses it, and even that one may do nothing
//! before the person has compared the number on both screens.

use crate::{
    inbox::Incoming,
    seal::{self, Key, Keys, lock, unlock},
};
use hale_apps_common::files::{Root, found};
use rustix::io::Errno;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    ffi::OsString,
    fs::File,
    os::unix::fs::FileExt,
    path::{Path, PathBuf},
    sync::{Arc, Condvar, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

/// One piece of a file.
pub const PIECE: usize = 1 << 20;
/// The longest text.
const TEXT: usize = 100_000;
/// How many files may be on their way at once.
const AT_ONCE: usize = 4;
/// How long a question about news waits for some.
const PATIENCE: Duration = Duration::from_secs(20);
/// A phone that says nothing for this long has gone.
const QUIET: Duration = Duration::from_secs(45);

/// What the window hears.
#[derive(Clone, Debug, PartialEq)]
pub enum Event {
    /// A phone is there; both sides show this number.
    Knock {
        /// What it calls itself.
        name: String,
        /// The number.
        code: u16,
    },
    /// Something is moving.
    Moving {
        /// Which one.
        id: String,
        /// Its name.
        name: String,
        /// It goes to the phone.
        out: bool,
        /// How much of it is there.
        done: u64,
        /// Its size.
        size: u64,
    },
    /// It has arrived; for a file from the phone, under this name.
    Arrived(String, Option<OsString>),
    /// It did not, and why.
    Failed(String, Fail),
    /// A text or an address from the phone.
    Text(String),
    /// The phone said goodbye, or fell silent.
    Left,
}

/// Why something did not arrive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fail {
    /// There is no room for it.
    Full,
    /// The phone stopped it.
    Stopped,
    /// The file on this computer has changed or gone.
    Changed,
    /// The folder does not take it.
    Refused,
}

/// Something for the phone.
struct Offer {
    id: String,
    name: String,
    size: u64,
    file: File,
    done: u64,
}

struct Guest {
    id: [u8; 8],
    device: String,
    keys: Keys,
    /// `None` until the person has decided.
    allowed: Option<bool>,
    /// The messages that have been seen: all below `next`, except those in the window.
    next: u64,
    seen: HashSet<u64>,
    heard: Instant,
}

#[derive(Default)]
struct State {
    guest: Option<Guest>,
    device: Option<String>,
    greetings: HashSet<[u8; 16]>,
    offers: Vec<Offer>,
    texts: Vec<(String, String)>,
    incoming: HashMap<String, Incoming>,
    version: u64,
    closed: bool,
    /// Files that were stopped, perhaps while a piece of them was being written.
    stopped: HashSet<String>,
    /// Grows whenever everything on its way is given up.
    round: u64,
    /// How many questions wait for news.
    waiting: usize,
}

impl State {
    /// Gives up everything that is on its way.
    fn give_up(&mut self) {
        self.incoming.clear();
        self.stopped.clear();
        self.round += 1;
    }
}

/// Hears what happens; called on any thread.
pub type Ear = Arc<dyn Fn(Event) + Send + Sync>;

/// The middle of everything.
pub struct Hub {
    secret: Key,
    folder: Mutex<Arc<Root>>,
    state: Mutex<State>,
    news: Condvar,
    ear: Ear,
}

#[derive(Deserialize)]
struct Greeting {
    #[serde(default)]
    name: String,
    device: String,
}

#[derive(Default, Deserialize, Serialize)]
#[serde(default)]
struct Order {
    op: String,
    id: String,
    name: String,
    size: u64,
    at: u64,
    text: String,
    version: u64,
}

fn id() -> String {
    seal::random::<8>().map(|b| b.iter().map(|b| format!("{b:02x}")).collect()).unwrap_or_default()
}

/// Joins an answer and the piece of a file that belongs to it.
fn frame(answer: &Value, piece: &[u8]) -> Vec<u8> {
    let text = answer.to_string();
    let mut all = Vec::with_capacity(4 + text.len() + piece.len() + seal::TAG);
    all.extend_from_slice(&(text.len() as u32).to_le_bytes());
    all.extend_from_slice(text.as_bytes());
    all.extend_from_slice(piece);
    all
}

fn unframe(all: &[u8]) -> Option<(Order, &[u8])> {
    let (n, rest) = all.split_first_chunk::<4>()?;
    let (text, piece) = rest.split_at_checked(u32::from_le_bytes(*n) as usize)?;
    Some((serde_json::from_slice(text).ok()?, piece))
}

impl Hub {
    /// A new one, with a secret of its own.
    pub fn new(folder: Arc<Root>, ear: Ear) -> std::io::Result<Self> {
        let secret = seal::random()?;
        Ok(Self { secret, folder: Mutex::new(folder), state: Mutex::default(), news: Condvar::new(), ear })
    }

    /// The secret as it stands in the address.
    pub fn secret(&self) -> String {
        seal::in_address(&self.secret)
    }

    fn state(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn changed(&self, mut s: MutexGuard<'_, State>) {
        s.version += 1;
        drop(s);
        self.news.notify_all();
    }

    /// Files go here from now on.
    pub fn set_folder(&self, folder: Arc<Root>) {
        *self.folder.lock().unwrap_or_else(PoisonError::into_inner) = folder;
    }

    /// The person has compared the numbers.
    pub fn decide(&self, yes: bool) {
        let mut s = self.state();
        if let Some(g) = &mut s.guest {
            g.allowed = Some(yes);
        }
        self.changed(s);
    }

    /// Offers a file to the phone. Tells its number.
    pub fn offer(&self, path: &Path) -> std::io::Result<String> {
        // The person chose it, so a link may lead to it; a pipe or a device may not be read.
        let flags = rustix::fs::OFlags::RDONLY | rustix::fs::OFlags::NONBLOCK | rustix::fs::OFlags::CLOEXEC;
        let file = File::from(rustix::fs::open(path, flags, rustix::fs::Mode::empty())?);
        let is = found(&file)?;
        if is.kind != hale_apps_common::files::Kind::File {
            return Err(std::io::ErrorKind::InvalidInput.into());
        }
        let name = path.file_name().unwrap_or_default().to_string_lossy().into_owned();
        let id = id();
        let mut s = self.state();
        s.offers.push(Offer { id: id.clone(), name, size: is.identity.size, file, done: 0 });
        self.changed(s);
        Ok(id)
    }

    /// Takes an offer back, or stops something on its way.
    pub fn withdraw(&self, id: &str) {
        let mut s = self.state();
        s.offers.retain(|o| o.id != id);
        s.incoming.remove(id);
        s.stopped.insert(id.into());
        self.changed(s);
    }

    /// Offers a text to the phone.
    pub fn say(&self, text: &str) {
        let mut s = self.state();
        s.texts.push((id(), text.into()));
        if s.texts.len() > 20 {
            s.texts.remove(0);
        }
        self.changed(s);
    }

    /// The window closes: nobody waits any longer, and half files go.
    pub fn close(&self) {
        let mut s = self.state();
        s.closed = true;
        s.give_up();
        s.guest = None;
        self.changed(s);
    }

    /// Whether the phone is still there. Tells the window once when it is not.
    pub fn look_after(&self) {
        let mut s = self.state();
        if s.guest.as_ref().is_some_and(|g| g.heard.elapsed() > QUIET) {
            s.guest = None;
            s.give_up();
            drop(s);
            (self.ear)(Event::Left);
        }
    }

    /// The first message of a phone. `None` for everybody who does not know the secret.
    pub fn greet(&self, body: &[u8]) -> Option<Vec<u8>> {
        let (phone, locked) = body.split_first_chunk::<16>()?;
        let text = unlock(&seal::hello(&self.secret), 0, phone, locked.to_vec())?;
        let greeting: Greeting = serde_json::from_slice(&text).ok()?;
        let is_token = greeting.device.len() == 32 && greeting.device.bytes().all(|b| b.is_ascii_hexdigit());
        let here = seal::random::<16>().ok()?;
        let session = seal::random::<8>().ok()?;
        let mut s = self.state();
        // Whoever only heard it and says it again learns nothing, and disturbs nobody.
        if !is_token || s.closed || s.greetings.len() > 1000 || !s.greetings.insert(*phone) {
            return None;
        }
        let keys = Keys::new(&self.secret, phone, &here);
        let answer = |v: Value| {
            let mut all = here.to_vec();
            all.extend_from_slice(&session);
            all.extend(lock(&keys.from_here, 0, &session, frame(&v, &[])));
            Some(all)
        };
        if s.device.as_ref().is_some_and(|d| *d != greeting.device) {
            return answer(json!({"state": "taken"}));
        }
        // The same phone that has loaded the page again does not have to be compared once more.
        let known = s.device.is_some();
        let allowed = s.guest.as_ref().filter(|g| g.device == greeting.device).and_then(|g| g.allowed);
        let code = keys.code;
        s.device = Some(greeting.device.clone());
        s.give_up();
        s.guest = Some(Guest {
            id: session,
            device: greeting.device,
            keys: keys.clone(),
            allowed,
            next: 1,
            seen: HashSet::new(),
            heard: Instant::now(),
        });
        self.changed(s);
        if allowed != Some(true) || !known {
            let name: String = hale_apps_common::shown(&greeting.name).chars().take(40).collect();
            (self.ear)(Event::Knock { name, code });
        }
        answer(json!({"state": "ok"}))
    }

    /// Any later message. `None` when it is not from the phone, or not new.
    pub fn message(&self, body: &[u8]) -> Option<Vec<u8>> {
        let (session, rest) = body.split_first_chunk::<8>()?;
        let (counter, locked) = rest.split_first_chunk::<8>()?;
        let counter = u64::from_le_bytes(*counter);
        let guest = |s: &State| s.guest.as_ref().filter(|g| g.id == *session).map(|g| (g.keys.clone(), g.allowed));
        let keys = guest(&self.state())?.0;
        let text = unlock(&keys.from_phone, counter, session, locked.to_vec())?;
        let (order, piece) = unframe(&text)?;
        let allowed = {
            let mut s = self.state();
            let g = s.guest.as_mut().filter(|g| g.id == *session)?;
            if !g.is_new(counter) {
                return None;
            }
            g.heard = Instant::now();
            g.allowed
        };
        let (answer, piece) = match order.op.as_str() {
            "news" => (self.wait_for_news(session, order.version)?, Vec::new()),
            "bye" => {
                let mut s = self.state();
                s.guest = None;
                s.give_up();
                drop(s);
                (self.ear)(Event::Left);
                (json!({}), Vec::new())
            }
            _ if allowed != Some(true) => (json!({"error": "wait"}), Vec::new()),
            _ => self.order(&order, piece),
        };
        Some(lock(&keys.from_here, counter, session, frame(&answer, &piece)))
    }

    /// Waits until there is something new, or for a while.
    fn wait_for_news(&self, session: &[u8; 8], known: u64) -> Option<Value> {
        let until = Instant::now() + PATIENCE;
        let mut s = self.state();
        // One phone asks one question at a time; more would only hold lines.
        s.waiting += 1;
        while s.version == known && !s.closed && s.waiting <= 3 {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            s = self.news.wait_timeout(s, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        s.waiting -= 1;
        let version = s.version;
        let guest = s.guest.as_mut().filter(|g| g.id == *session)?;
        guest.heard = Instant::now();
        let state = match guest.allowed {
            None => "compare",
            Some(false) => "refused",
            Some(true) => "open",
        };
        let mut answer = json!({"state": state, "version": version});
        if state == "open" {
            answer["offers"] = s.offers.iter().map(|o| json!({"id": o.id, "name": o.name, "size": o.size})).collect();
            answer["texts"] = s.texts.iter().map(|(i, t)| json!({"id": i, "text": t})).collect();
        }
        Some(answer)
    }

    fn order(&self, o: &Order, piece: &[u8]) -> (Value, Vec<u8>) {
        let plain = |v: Value| (v, Vec::new());
        match o.op.as_str() {
            "put" => plain(self.put(o)),
            "piece" => plain(self.piece(o, piece)),
            "end" => plain(self.end(o)),
            "stop" => {
                let mut s = self.state();
                s.stopped.insert(o.id.clone());
                let known = s.incoming.remove(&o.id).is_some() || s.offers.iter().any(|f| f.id == o.id);
                drop(s);
                if known {
                    (self.ear)(Event::Failed(o.id.clone(), Fail::Stopped));
                }
                plain(json!({}))
            }
            "text" if !o.text.trim().is_empty() && o.text.len() <= TEXT => {
                (self.ear)(Event::Text(o.text.clone()));
                plain(json!({}))
            }
            "get" => self.get(o),
            _ => plain(json!({"error": "unknown"})),
        }
    }

    fn put(&self, o: &Order) -> Value {
        let folder = self.folder.lock().unwrap_or_else(PoisonError::into_inner).clone();
        let mut s = self.state();
        if s.incoming.len() >= AT_ONCE {
            return json!({"error": "busy"});
        }
        let id = id();
        match Incoming::new(&folder, &o.name, o.size, &id) {
            Ok(i) => {
                let name = i.name.clone();
                s.incoming.insert(id.clone(), i);
                drop(s);
                (self.ear)(Event::Moving { id: id.clone(), name, out: false, done: 0, size: o.size });
                json!({"id": id})
            }
            Err(e) => {
                drop(s);
                let (word, why) = said(e);
                let name = crate::inbox::clean(&o.name);
                (self.ear)(Event::Moving { id: id.clone(), name, out: false, done: 0, size: o.size });
                (self.ear)(Event::Failed(id, why));
                json!({"error": word})
            }
        }
    }

    fn piece(&self, o: &Order, piece: &[u8]) -> Value {
        // It is taken out while it is written, so that the others do not wait for the disk.
        let (taken, round) = {
            let mut s = self.state();
            (s.incoming.remove(&o.id), s.round)
        };
        let Some(mut i) = taken else { return json!({"error": "gone"}) };
        if o.at != i.at {
            // The answer to the last piece got lost; the phone goes on from here.
            let at = i.at;
            self.state().incoming.insert(o.id.clone(), i);
            return json!({"at": at});
        }
        match i.add(o.at, piece) {
            Ok(()) => {
                let (at, name, size) = (i.at, i.name.clone(), i.size);
                let mut s = self.state();
                // It may have been stopped, or the phone may have gone, while the disk was busy.
                if s.closed || s.round != round || s.stopped.contains(&o.id) {
                    return json!({"error": "gone"});
                }
                s.incoming.insert(o.id.clone(), i);
                drop(s);
                (self.ear)(Event::Moving { id: o.id.clone(), name, out: false, done: at, size });
                json!({"at": at})
            }
            Err(e) => {
                let (word, why) = said(e);
                (self.ear)(Event::Failed(o.id.clone(), why));
                json!({"error": word})
            }
        }
    }

    fn end(&self, o: &Order) -> Value {
        let Some(i) = self.state().incoming.remove(&o.id) else { return json!({"error": "gone"}) };
        match i.finish() {
            Ok(name) => {
                let shown = name.to_string_lossy().into_owned();
                (self.ear)(Event::Arrived(o.id.clone(), Some(name)));
                json!({"name": shown})
            }
            Err(e) => {
                let (word, why) = said(e);
                (self.ear)(Event::Failed(o.id.clone(), why));
                json!({"error": word})
            }
        }
    }

    fn get(&self, o: &Order) -> (Value, Vec<u8>) {
        let gone = || (json!({"error": "gone"}), Vec::new());
        let mut s = self.state();
        let Some(offer) = s.offers.iter_mut().find(|f| f.id == o.id) else { return gone() };
        let Some(left) = offer.size.checked_sub(o.at) else { return gone() };
        let mut piece = vec![0; left.min(PIECE as u64) as usize];
        let same = found(&offer.file).is_ok_and(|f| f.identity.size == offer.size);
        if !same || offer.file.read_exact_at(&mut piece, o.at).is_err() {
            let id = o.id.clone();
            s.offers.retain(|f| f.id != id);
            self.changed(s);
            (self.ear)(Event::Failed(id, Fail::Changed));
            return gone();
        }
        // Everything up to here has arrived, or the phone would not ask for what comes after it.
        offer.done = offer.done.max(o.at);
        let last = o.at + piece.len() as u64 == offer.size;
        let (name, size, done) = (offer.name.clone(), offer.size, o.at + piece.len() as u64);
        drop(s);
        (self.ear)(Event::Moving { id: o.id.clone(), name, out: true, done, size });
        if last {
            (self.ear)(Event::Arrived(o.id.clone(), None));
        }
        (json!({"at": o.at, "size": size}), piece)
    }
}

impl Guest {
    /// Every message counts once. They may overtake each other a little.
    fn is_new(&mut self, counter: u64) -> bool {
        const WINDOW: u64 = 256;
        if counter == 0 || counter + WINDOW < self.next || counter > self.next + (1 << 40) || !self.seen.insert(counter) {
            return false;
        }
        if counter >= self.next {
            self.next = counter + 1;
            let old = self.next.saturating_sub(WINDOW);
            self.seen.retain(|c| *c >= old);
        }
        true
    }
}

fn said(e: Errno) -> (&'static str, Fail) {
    match e {
        Errno::NOSPC | Errno::DQUOT | Errno::FBIG => ("full", Fail::Full),
        _ => {
            eprintln!("hale-send: a file did not arrive: {e}");
            ("refused", Fail::Refused)
        }
    }
}

/// The folder for downloads, unless another one was chosen.
pub fn downloads(home: &Path) -> PathBuf {
    let text = std::fs::read_to_string(home.join(".config/user-dirs.dirs")).unwrap_or_default();
    let own = text.lines().find_map(|l| l.trim().strip_prefix("XDG_DOWNLOAD_DIR=\"$HOME/")?.strip_suffix('"'));
    home.join(own.filter(|p| !p.is_empty()).unwrap_or("Downloads"))
}
