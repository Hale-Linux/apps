//! Listens in the home network while the window is open, and nowhere else.

use crate::{
    http::{Bad, Line},
    hub::Hub,
};
use hale_ui::{Mood, tokens::RADIUS};
use std::{
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr, TcpListener, TcpStream},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
    time::Duration,
};

/// How many lines may be open at once.
const LINES: usize = 24;

const PAGE: &str = include_str!("../page/index.html");
const STYLE: &str = include_str!("../page/page.css");
const SCRIPT: &str = concat!(include_str!("../page/seal.js"), include_str!("../page/page.js"));

/// The rules of the page, and before them the colours of the brand for a bright and for a dark phone.
fn style() -> String {
    let colours = |mood: Mood| {
        let p = mood.palette();
        let names = [
            ("panel", p.panel),
            ("text", p.text),
            ("text3", p.text3),
            ("hairline", p.hairline),
            ("border", p.border),
            ("accent", p.accent),
            ("accent-text", p.accent_text),
            ("red", p.red),
            ("green", p.green),
            ("action", p.action),
            ("on-action", p.on_action),
        ];
        names.map(|(n, c)| format!("--{n}:#{:02x}{:02x}{:02x}{:02x};", c.r, c.g, c.b, c.a)).concat()
    };
    let (day, night) = (colours(Mood::Day), colours(Mood::Night));
    format!(":root{{--radius:{RADIUS}px;{day}}}\n@media(prefers-color-scheme:dark){{:root{{{night}}}}}\n{STYLE}")
}

/// The address of this computer in its network.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Address {
    /// The address itself.
    pub ip: Ipv4Addr,
    /// How many bits of it are the same for everybody in the network.
    pub prefix: u8,
}

impl Address {
    /// Whether another address is in the same network.
    pub fn is_near(&self, other: Ipv4Addr) -> bool {
        let mask = u32::MAX.checked_shl(32 - u32::from(self.prefix.min(32))).unwrap_or(0);
        u32::from(self.ip) & mask == u32::from(other) & mask
    }

    /// Whether it is an address that only counts at home.
    pub fn is_private(&self) -> bool {
        self.ip.is_private() && self.prefix >= 8
    }
}

struct Shared {
    hub: Arc<Hub>,
    near: Address,
    host: String,
    stop: AtomicBool,
    lines: AtomicUsize,
}

/// A server; it ends when this is dropped.
pub struct Server {
    shared: Arc<Shared>,
    at: SocketAddr,
    listener: Arc<TcpListener>,
    listens: Option<JoinHandle<()>>,
}

impl Server {
    /// Starts to listen on this address only.
    pub fn start(hub: Arc<Hub>, near: Address, port: u16) -> io::Result<Self> {
        let listener = Arc::new(TcpListener::bind((near.ip, port))?);
        let at = listener.local_addr()?;
        let shared =
            Shared { hub, near, host: at.to_string(), stop: AtomicBool::new(false), lines: AtomicUsize::new(0) };
        let shared = Arc::new(shared);
        let (own, ear) = (shared.clone(), listener.clone());
        let listens = thread::Builder::new().name("server".into()).spawn(move || listen(&ear, &own))?;
        let server = Self { shared, at, listener, listens: Some(listens) };
        let own = Arc::downgrade(&server.shared);
        thread::Builder::new().name("care".into()).spawn(move || {
            while let Some(s) = own.upgrade().filter(|s| !s.stop.load(Ordering::Relaxed)) {
                s.hub.look_after();
                drop(s);
                thread::sleep(Duration::from_secs(5));
            }
        })?;
        Ok(server)
    }

    /// The address for the QR code. What stands behind the `#` never leaves the phone.
    pub fn address(&self) -> String {
        format!("http://{}/#{}", self.at, self.shared.hub.secret())
    }

    /// Where it listens.
    pub fn at(&self) -> SocketAddr {
        self.at
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::SeqCst);
        self.shared.hub.close();
        // Wakes the thread that waits for the next line, also when the network is gone. The port has to be
        // free when this returns: the next server wants the same one.
        let _ = rustix::net::shutdown(&self.listener, rustix::net::Shutdown::Both);
        if let Some(thread) = self.listens.take() {
            let _ = thread.join();
        }
    }
}

fn listen(listener: &TcpListener, shared: &Arc<Shared>) {
    for stream in listener.incoming() {
        if shared.stop.load(Ordering::SeqCst) {
            return;
        }
        let Ok(stream) = stream else {
            thread::sleep(Duration::from_millis(50));
            continue;
        };
        let near = stream.peer_addr().is_ok_and(|p| matches!(p.ip(), IpAddr::V4(ip) if shared.near.is_near(ip)));
        if !near || shared.lines.fetch_add(1, Ordering::SeqCst) >= LINES {
            if near {
                shared.lines.fetch_sub(1, Ordering::SeqCst);
            }
            continue;
        }
        let own = shared.clone();
        let started = thread::Builder::new().name("line".into()).stack_size(256 * 1024).spawn(move || {
            serve(stream, &own);
            own.lines.fetch_sub(1, Ordering::SeqCst);
        });
        if started.is_err() {
            shared.lines.fetch_sub(1, Ordering::SeqCst);
        }
    }
}

fn serve(stream: TcpStream, s: &Shared) {
    const TEXT: &str = "text/plain; charset=utf-8";
    let Ok(mut line) = Line::new(stream) else { return };
    while !s.stop.load(Ordering::SeqCst) {
        let r = match line.request() {
            Ok(r) => r,
            Err(Bad::Gone) => return,
            Err(e) => {
                let _ = line.answer(if e == Bad::Long { 413 } else { 400 }, TEXT, b"", false);
                return;
            }
        };
        // A page from elsewhere may send its visitors here under another name.
        let home = r.host == s.host && r.origin.as_ref().is_none_or(|o| o.strip_prefix("http://") == Some(&s.host));
        let (status, kind, body) = match (r.post, r.path.as_str()) {
            _ if !home => (403, TEXT, Vec::new()),
            (false, "/") => (200, "text/html; charset=utf-8", PAGE.into()),
            (false, "/page.css") => (200, "text/css; charset=utf-8", style().into()),
            (false, "/page.js") => (200, "text/javascript; charset=utf-8", SCRIPT.into()),
            (true, "/hello") => {
                s.hub.greet(&r.body).map_or((403, TEXT, Vec::new()), |b| (200, "application/octet-stream", b))
            }
            (true, "/m") => {
                s.hub.message(&r.body).map_or((403, TEXT, Vec::new()), |b| (200, "application/octet-stream", b))
            }
            _ => (404, TEXT, Vec::new()),
        };
        if line.answer(status, kind, &body, r.stays && status == 200).is_err() || !r.stays || status != 200 {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Nobody types a colour for the phone: it has those of the brand, as the window does.
    #[test]
    fn the_page_wears_the_colours_of_the_brand() {
        let typed = STYLE.match_indices('#').filter(|(i, _)| {
            let word = STYLE[i + 1..].bytes().take_while(u8::is_ascii_alphanumeric);
            word.clone().count() >= 3 && word.clone().all(|c| c.is_ascii_hexdigit())
        });
        assert_eq!(typed.map(|(i, _)| &STYLE[i..i + 7]).collect::<Vec<_>>(), [""; 0]);
        let all = style();
        for name in STYLE.split("var(").skip(1).filter_map(|s| s.split(')').next()) {
            let values = all.matches(&format!("{name}:")).count();
            assert_eq!(values, if name == "--radius" { 1 } else { 2 }, "{name}, by day and by night");
        }
    }

    #[test]
    fn near_means_the_same_network() {
        let a = |ip: [u8; 4], prefix| Address { ip: ip.into(), prefix };
        assert!(a([192, 168, 1, 4], 24).is_near([192, 168, 1, 200].into()));
        assert!(!a([192, 168, 1, 4], 24).is_near([192, 168, 2, 4].into()));
        assert!(a([10, 0, 0, 4], 0).is_near([1, 2, 3, 4].into()));
        assert!(
            a([10, 0, 0, 4], 32).is_near([10, 0, 0, 4].into()) && !a([10, 0, 0, 4], 32).is_near([10, 0, 0, 5].into())
        );
        assert!(a([172, 20, 10, 2], 28).is_private() && !a([88, 1, 2, 3], 24).is_private());
        assert!(!a([10, 0, 0, 1], 0).is_private());
    }
}
