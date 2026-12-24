//! The two buses. Calls wait, so they belong in a thread of their own, never in the window's.

use futures_core::Stream;
use hale_ui::{Words, t};
use serde::Serialize;
use serde_json::Value;
use std::{
    collections::HashMap,
    future::poll_fn,
    io::ErrorKind,
    pin::Pin,
    sync::mpsc::{Sender, channel},
    thread,
    time::Duration,
};
use zbus::{
    Connection, DBusError, Message, MessageStream,
    connection::Builder,
    message::{Body, Type as Kind},
    wire::{OwnedVariant, Type, Variant},
};

/// How long a call may take. A service may have to start first.
const PATIENCE: Duration = Duration::from_secs(25);

/// Why something could not be learned or done.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Trouble {
    /// The service is not there and cannot be started.
    Missing,
    /// It did not answer in time.
    Silent,
    /// Not everybody may ask for this.
    Away,
    /// The service does not know what it was asked for.
    Unknown,
    /// The service said why, in words for the person.
    Said(Words),
    /// Anything else, in the words of the service, for the log.
    Failed(String),
}

impl Trouble {
    /// What to tell the person: why it is so, and what helps.
    pub fn words(&self) -> Words {
        match self {
            Trouble::Missing => t(
                "Sistemin bu işi yapan parçası çalışmıyor. Bilgisayarı yeniden başlatmak çoğu zaman yeter.",
                "The part of the system that does this is not running. Restarting the computer usually helps.",
            ),
            Trouble::Silent => t(
                "Sistem yanıt vermedi. Biraz sonra yeniden dene.",
                "The system did not answer. Try again in a moment.",
            ),
            Trouble::Away => t("Sistem buna izin vermedi.", "The system did not allow this."),
            Trouble::Unknown => t("Sistemin bu sürümü bunu yapamıyor.", "This version of the system cannot do that."),
            Trouble::Said(words) => words.clone(),
            Trouble::Failed(_) => t(
                "Beklenmeyen bir hata oldu. Biraz sonra yeniden dene.",
                "Something unexpected went wrong. Try again in a moment.",
            ),
        }
    }
}

/// Which of the two.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Which {
    /// The one of the computer.
    System,
    /// The one of the person's session.
    Session,
}

/// Where the buses are. Tests have their own.
#[derive(Clone, Debug, Default)]
pub struct Buses {
    system: Option<String>,
    session: Option<String>,
}

/// An object of a service, with the interface it is used through.
#[derive(Clone, Copy, Debug)]
pub struct Peer<'a> {
    /// The name on the bus.
    pub name: &'a str,
    /// The object.
    pub path: &'a str,
    /// The interface.
    pub interface: &'a str,
}

/// Something that was said without a question.
#[derive(Clone, Debug, PartialEq)]
pub struct Said {
    /// The interface.
    pub interface: String,
    /// The name of the signal.
    pub member: String,
    /// Which object said it.
    pub path: String,
    /// What was said.
    pub body: Vec<Value>,
}

/// A connection to one of the buses.
#[derive(Clone)]
pub struct Line(Connection);

impl Buses {
    /// Both buses at one address.
    pub fn at(address: &str) -> Self {
        Self { system: Some(address.to_owned()), session: Some(address.to_owned()) }
    }

    fn builder(&self, which: Which) -> Builder<'_> {
        let address = match which {
            Which::System => self.system.as_deref(),
            Which::Session => self.session.as_deref(),
        };
        let builder = match (address, which) {
            (Some(address), _) => Builder::address(address),
            (None, Which::System) => Builder::system(),
            (None, Which::Session) => Builder::session(),
        };
        builder.method_timeout(PATIENCE)
    }

    /// Connects.
    pub fn line(&self, which: Which) -> Result<Line, Trouble> {
        zbus::block_on(self.builder(which).build()).map(Line).map_err(|e| why(&e))
    }

    /// Calls `act` when something was said that fits the rules, on a thread where it may take its time and
    /// ask on. One change brings many signals: it waits for `rest` and is called once for all of them. It
    /// says whether it wants to hear more.
    pub fn changes(
        &self,
        which: Which,
        rules: Vec<String>,
        rest: Duration,
        mut act: impl FnMut() -> bool + Send + 'static,
    ) {
        let (say, ears) = channel();
        let started = thread::Builder::new().name("changes".into()).spawn(move || {
            while ears.recv().is_ok() {
                thread::sleep(rest);
                while ears.try_recv().is_ok() {}
                if !act() {
                    return;
                }
            }
        });
        if let Err(e) = started.and_then(|_| self.listen(which, rules, say)) {
            eprintln!("hale-apps: no thread to hear the {which:?} bus: {e}");
        }
    }

    /// Hears signals on a thread of its own until nobody is interested or the bus breaks off. Nothing may
    /// be asked in there: the thread belongs to the bus.
    fn listen(&self, which: Which, rules: Vec<String>, say: Sender<()>) -> std::io::Result<()> {
        let buses = self.clone();
        let started = thread::Builder::new().name("bus".into()).spawn(move || {
            let heard = zbus::block_on(async {
                let line = Line(buses.builder(which).build().await?);
                let mut stream = line.hear(&rules).await?;
                while stream.next().await.is_some() {
                    if say.send(()).is_err() {
                        return Ok(());
                    }
                }
                zbus::Result::Ok(())
            });
            if let Err(e) = heard {
                eprintln!("hale-apps: the {which:?} bus: {e}");
            }
        });
        started.map(drop)
    }
}

/// Signals as they come.
pub(crate) struct Ear(MessageStream);

impl Ear {
    /// The next signal; `None` when the connection has ended.
    pub(crate) async fn next(&mut self) -> Option<Said> {
        while let Some(message) = poll_fn(|cx| Pin::new(&mut self.0).poll_next(cx)).await {
            if let Some(said) = message.ok().as_ref().and_then(understand) {
                return Some(said);
            }
        }
        None
    }
}

fn understand(m: &Message) -> Option<Said> {
    let header = m.header();
    if header.message_type() != Kind::Signal {
        return None;
    }
    Some(Said {
        interface: header.interface()?.to_string(),
        member: header.member()?.to_string(),
        path: header.path()?.to_string(),
        body: values(&m.body()).unwrap_or_default(),
    })
}

impl Line {
    pub(crate) async fn hear(&self, rules: &[String]) -> zbus::Result<Ear> {
        const DRIVER: &str = "org.freedesktop.DBus";
        let stream = MessageStream::from(&self.0);
        for rule in rules {
            self.0.call_method(Some(DRIVER), "/org/freedesktop/DBus", Some(DRIVER), "AddMatch", rule).await?;
        }
        Ok(Ear(stream))
    }

    /// Our own name on the bus, such as `:1.42`.
    pub fn name(&self) -> String {
        self.0.unique_name().map(ToString::to_string).unwrap_or_default()
    }

    /// Calls a method and waits for its answer.
    pub fn call<B: Serialize + Type>(&self, peer: &Peer<'_>, method: &str, body: &B) -> Result<Vec<Value>, Trouble> {
        zbus::block_on(self.call_async(peer, method, body))
    }

    pub(crate) async fn call_async<B: Serialize + Type>(
        &self,
        peer: &Peer<'_>,
        method: &str,
        body: &B,
    ) -> Result<Vec<Value>, Trouble> {
        let answer = self.0.call_method(Some(peer.name), peer.path, Some(peer.interface), method, body).await;
        let answer = answer.map_err(|e| {
            eprintln!("hale-apps: {}.{method}: {e}", peer.interface);
            why(&e)
        })?;
        values(&answer.body()).map_err(|e| Trouble::Failed(e.to_string()))
    }

    /// Calls a method whose answer is one text.
    pub fn text<B: Serialize + Type>(&self, peer: &Peer<'_>, method: &str, body: &B) -> Result<String, Trouble> {
        match self.call(peer, method, body)?.first() {
            Some(Value::String(s)) => Ok(s.clone()),
            other => Err(Trouble::Failed(format!("{method} answered {other:?}"))),
        }
    }

    /// Every property of an interface.
    pub fn properties(&self, peer: &Peer<'_>) -> Result<HashMap<String, Value>, Trouble> {
        let all = Peer { interface: "org.freedesktop.DBus.Properties", ..*peer };
        match self.call(&all, "GetAll", &peer.interface)?.into_iter().next() {
            Some(Value::Object(all)) => Ok(all.into_iter().collect()),
            other => Err(Trouble::Failed(format!("GetAll answered {other:?}"))),
        }
    }
}

/// What a message carries.
fn values(body: &Body) -> zbus::Result<Vec<Value>> {
    if body.is_empty() {
        return Ok(Vec::new());
    }
    let all: zbus::wire::Structure<'_> = body.deserialize()?;
    Ok(all.fields().iter().map(plain).collect())
}

/// A value of the bus in the shape of JSON. Bytes become a list of numbers; a file descriptor nothing.
pub fn plain(v: &Variant<'_>) -> Value {
    match v {
        Variant::U8(n) => (*n).into(),
        Variant::Bool(b) => (*b).into(),
        Variant::I16(n) => (*n).into(),
        Variant::U16(n) => (*n).into(),
        Variant::I32(n) => (*n).into(),
        Variant::U32(n) => (*n).into(),
        Variant::I64(n) => (*n).into(),
        Variant::U64(n) => (*n).into(),
        Variant::F64(n) => (*n).into(),
        Variant::Str(s) => s.as_str().into(),
        Variant::Signature(s) => s.to_string().into(),
        Variant::ObjectPath(p) => p.as_str().into(),
        Variant::Variant(v) => plain(v),
        Variant::Array(all) => all.iter().map(plain).collect(),
        Variant::Structure(s) => s.fields().iter().map(plain).collect(),
        Variant::Dict(d) => {
            let key = |v: &Variant<'_>| match plain(v) {
                Value::String(s) => s,
                other => other.to_string(),
            };
            Value::Object(d.iter().map(|(k, v)| (key(k), plain(v))).collect())
        }
        Variant::Fd(_) => Value::Null,
    }
}

/// Options as many services take them.
pub type Options<'a> = HashMap<&'a str, Variant<'a>>;

/// A text of the bus that is a path: bytes that end with a zero.
pub fn path_of(v: &Value) -> Option<std::path::PathBuf> {
    use std::os::unix::ffi::OsStringExt;
    let mut bytes: Vec<u8> =
        v.as_array()?.iter().map(|b| b.as_u64().and_then(|b| u8::try_from(b).ok())).collect::<Option<_>>()?;
    while bytes.last() == Some(&0) {
        bytes.pop();
    }
    (!bytes.is_empty() && !bytes.contains(&0)).then(|| std::ffi::OsString::from_vec(bytes).into())
}

/// Keeps a value beyond the message it came with.
pub fn owned(v: Variant<'_>) -> Option<OwnedVariant> {
    v.try_into_owned().ok()
}

/// What an error means for the person.
fn why(e: &zbus::Error) -> Trouble {
    let (name, text) = match e {
        zbus::Error::MethodError(name, text, _) => (name.to_string(), text.clone().unwrap_or_default()),
        zbus::Error::FDO(e) => (e.name().to_string(), e.description().unwrap_or_default().to_owned()),
        zbus::Error::InputOutput(e) if e.kind() == ErrorKind::TimedOut => return Trouble::Silent,
        zbus::Error::InputOutput(_)
        | zbus::Error::Connection(..)
        | zbus::Error::Address(_)
        | zbus::Error::Handshake(_) => return Trouble::Missing,
        other => return Trouble::Failed(other.to_string()),
    };
    match name.rsplit('.').next().unwrap_or_default() {
        "ServiceUnknown" | "NameHasNoOwner" | "Disconnected" | "NoServer" => Trouble::Missing,
        "NoReply" | "Timeout" | "TimedOut" => Trouble::Silent,
        "UnknownMethod" | "UnknownObject" | "UnknownInterface" | "UnknownProperty" | "Invalid" => Trouble::Unknown,
        "AccessDenied" | "NotAllowed" | "NotAuthorized" | "NotAuthorizedCanObtain" | "NotAuthorizedDismissed" => {
            Trouble::Away
        }
        _ if name.starts_with("org.freedesktop.systemd1.") || name.contains(".Spawn.") => Trouble::Missing,
        last => Trouble::Failed(format!("{last}: {text}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn values_of_the_bus_become_plain_ones() {
        let inner: Options<'_> = HashMap::from([("Size", Variant::U64(5)), ("On", Variant::Bool(true))]);
        assert_eq!(plain(&Variant::from(inner)), json!({"Size": 5, "On": true}));
        assert_eq!(plain(&Variant::from(vec!["a", "b"])), json!(["a", "b"]));
    }

    #[test]
    fn a_path_is_bytes_with_a_zero_behind_it() {
        assert_eq!(path_of(&json!([47, 97, 0])), Some("/a".into()));
        assert_eq!(path_of(&json!([])), None);
        assert_eq!(path_of(&json!([47, 0, 97, 0])), None);
        assert_eq!(path_of(&json!([300])), None);
    }
}
