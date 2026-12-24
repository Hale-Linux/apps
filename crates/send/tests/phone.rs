//! A phone and everybody else who tries, against the real server.

use hale_apps_common::{files::Root, testing::Place};
use hale_send::{
    hub::{Event, Fail, Hub},
    seal::{self, Key, Keys, lock, unlock},
    server::{Address, Server},
};
use serde_json::{Value, json};
use std::{
    fs,
    io::{Read, Write},
    net::{Ipv4Addr, SocketAddr, TcpStream},
    process::{Command, Stdio},
    sync::{
        Arc,
        mpsc::{Receiver, channel},
    },
    time::Duration,
};

const DEVICE: &str = "0123456789abcdef0123456789abcdef";

struct Computer {
    p: Place,
    hub: Arc<Hub>,
    server: Option<Server>,
    ears: Receiver<Event>,
}

fn computer(name: &str) -> Computer {
    let p = Place::new(&format!("phone-{name}"));
    fs::create_dir_all(p.at("in")).unwrap();
    let (say, ears) = channel();
    let folder = Arc::new(Root::open(&p.at("in")).unwrap());
    let hub = Arc::new(Hub::new(folder, Arc::new(move |e| drop(say.send(e)))).unwrap());
    let near = Address { ip: Ipv4Addr::LOCALHOST, prefix: 8 };
    let server = Server::start(hub.clone(), near, 0).unwrap();
    Computer { p, hub, server: Some(server), ears }
}

impl Computer {
    fn at(&self) -> SocketAddr {
        self.server.as_ref().unwrap().at()
    }

    fn secret(&self) -> Key {
        let text = self.server.as_ref().unwrap().address();
        let text = text.split_once('#').unwrap().1;
        let value = |c: u8| {
            b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_".iter().position(|l| *l == c).unwrap()
                as u32
        };
        let mut out = Vec::new();
        for four in text.as_bytes().chunks(4) {
            let n = four.iter().fold(0, |n, c| n << 6 | value(*c)) << (6 * (4 - four.len()));
            out.extend_from_slice(&n.to_be_bytes()[1..four.len()]);
        }
        out.try_into().unwrap()
    }

    fn event(&self) -> Event {
        self.ears.recv_timeout(Duration::from_secs(10)).unwrap()
    }
}

/// Sends one request on a line of its own and returns the status and the content.
fn request(at: SocketAddr, text: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let mut s = TcpStream::connect(at).unwrap();
    s.set_read_timeout(Some(Duration::from_secs(40))).unwrap();
    s.write_all(text.as_bytes()).unwrap();
    let _ = s.write_all(body);
    let mut all = Vec::new();
    let _ = s.read_to_end(&mut all);
    let Some(end) = all.windows(4).position(|w| w == b"\r\n\r\n") else { return (0, all) };
    let status = std::str::from_utf8(&all[9..12]).unwrap().parse().unwrap();
    (status, all[end + 4..].to_vec())
}

fn post(at: SocketAddr, path: &str, body: &[u8]) -> (u16, Vec<u8>) {
    let head =
        format!("POST {path} HTTP/1.1\r\nHost: {at}\r\nConnection: close\r\nContent-Length: {}\r\n\r\n", body.len());
    request(at, &head, body)
}

struct Phone {
    at: SocketAddr,
    keys: Keys,
    session: [u8; 8],
    counter: u64,
    state: String,
}

fn hello(secret: &Key, mine: &[u8; 16], device: &str) -> Vec<u8> {
    let text = json!({"name": "Telefon", "device": device}).to_string().into_bytes();
    let mut all = mine.to_vec();
    all.extend(lock(&seal::hello(secret), 0, mine, text));
    all
}

fn open(all: Vec<u8>) -> (Value, Vec<u8>) {
    let n = u32::from_le_bytes(all[..4].try_into().unwrap()) as usize;
    (serde_json::from_slice(&all[4..4 + n]).unwrap(), all[4 + n..].to_vec())
}

impl Phone {
    fn new(c: &Computer, device: &str) -> Self {
        let (secret, mine) = (c.secret(), seal::random().unwrap());
        let (status, all) = post(c.at(), "/hello", &hello(&secret, &mine, device));
        assert_eq!(status, 200);
        let keys = Keys::new(&secret, &mine, &all[..16].try_into().unwrap());
        let session: [u8; 8] = all[16..24].try_into().unwrap();
        let first = open(unlock(&keys.from_here, 0, &session, all[24..].to_vec()).unwrap()).0;
        Phone { at: c.at(), keys, session, counter: 1, state: first["state"].as_str().unwrap().into() }
    }

    fn sealed(&self, counter: u64, order: &Value, piece: &[u8]) -> Vec<u8> {
        let text = order.to_string();
        let mut all = (text.len() as u32).to_le_bytes().to_vec();
        all.extend_from_slice(text.as_bytes());
        all.extend_from_slice(piece);
        let mut body = self.session.to_vec();
        body.extend_from_slice(&counter.to_le_bytes());
        body.extend(lock(&self.keys.from_phone, counter, &self.session, all));
        body
    }

    fn say(&mut self, order: Value, piece: &[u8]) -> (Value, Vec<u8>) {
        let counter = self.counter;
        self.counter += 1;
        let (status, all) = post(self.at, "/m", &self.sealed(counter, &order, piece));
        assert_eq!(status, 200, "{order}");
        open(unlock(&self.keys.from_here, counter, &self.session, all).unwrap())
    }
}

fn connected(c: &Computer) -> Phone {
    let phone = Phone::new(c, DEVICE);
    let Event::Knock { name, code } = c.event() else { panic!() };
    assert_eq!((name.as_str(), code), ("Telefon", phone.keys.code), "both show the same number");
    c.hub.decide(true);
    phone
}

#[test]
fn a_photo_arrives_whole() {
    let c = computer("photo");
    let mut phone = connected(&c);
    let photo: Vec<u8> = (0..2_500_000u32).map(|i| (i * 7 % 251) as u8).collect();
    let id = phone.say(json!({"op": "put", "name": "../IMG 1.jpg", "size": photo.len()}), &[]).0["id"].clone();
    let mut at = 0;
    while at < photo.len() {
        let end = (at + (1 << 20)).min(photo.len());
        let order = json!({"op": "piece", "id": id, "at": at});
        let (a, _) = phone.say(order.clone(), &photo[at..end]);
        assert_eq!(a["at"], end);
        // The answer got lost, and the phone says it again.
        assert_eq!(phone.say(order, &photo[at..end]).0["at"], end);
        at = end;
    }
    assert_eq!(phone.say(json!({"op": "end", "id": id}), &[]).0["name"], "IMG 1.jpg");
    assert_eq!(fs::read(c.p.at("in/IMG 1.jpg")).unwrap(), photo);
    assert_eq!(fs::read_dir(c.p.at("in")).unwrap().count(), 1);
}

#[test]
fn nothing_works_before_the_numbers_are_compared() {
    let c = computer("compare");
    let mut phone = Phone::new(&c, DEVICE);
    c.p.write("secret", "x");
    c.hub.offer(&c.p.at("secret")).unwrap();
    c.hub.say("gizli");
    for op in ["put", "piece", "end", "get", "text", "stop"] {
        assert_eq!(phone.say(json!({"op": op, "name": "a", "size": 1, "text": "x"}), b"x").0["error"], "wait");
    }
    let news = phone.say(json!({"op": "news"}), &[]).0;
    assert_eq!(news["state"], "compare");
    assert!(news.get("offers").is_none() && news.get("texts").is_none(), "not even the names");
    c.hub.decide(false);
    assert_eq!(phone.say(json!({"op": "news"}), &[]).0["state"], "refused");
    assert_eq!(phone.say(json!({"op": "put", "name": "a", "size": 1}), &[]).0["error"], "wait");
    assert_eq!(fs::read_dir(c.p.at("in")).unwrap().count(), 0);
}

#[test]
fn the_code_belongs_to_one_phone() {
    let c = computer("one");
    let mut first = connected(&c);
    let other = Phone::new(&c, "ffffffffffffffffffffffffffffffff");
    assert_eq!(other.state, "taken");
    let (status, _) = post(c.at(), "/m", &other.sealed(1, &json!({"op": "news"}), &[]));
    assert_eq!(status, 403);
    assert_eq!(first.say(json!({"op": "text", "text": "ben"}), &[]).0, json!({}));
    assert_eq!(c.event(), Event::Text("ben".into()));
    // The same phone loads the page again: it goes on without a question.
    let mut again = Phone::new(&c, DEVICE);
    assert_eq!(again.say(json!({"op": "news"}), &[]).0["state"], "open");
    assert!(c.ears.try_recv().is_err());
}

#[test]
fn what_was_heard_cannot_be_said_again() {
    let c = computer("replay");
    let secret = c.secret();
    let greeting = hello(&secret, &[3; 16], DEVICE);
    assert_eq!(post(c.at(), "/hello", &greeting).0, 200);
    assert_eq!(post(c.at(), "/hello", &greeting).0, 403);
    c.event();
    let mut phone = connected(&c);
    let text = phone.sealed(phone.counter, &json!({"op": "text", "text": "bir"}), &[]);
    phone.counter += 1;
    assert_eq!(post(c.at(), "/m", &text).0, 200);
    assert_eq!(post(c.at(), "/m", &text).0, 403);
    let mut bent = phone.sealed(phone.counter, &json!({"op": "text", "text": "iki"}), &[]);
    *bent.last_mut().unwrap() ^= 1;
    assert_eq!(post(c.at(), "/m", &bent).0, 403);
    // A new number in front of an old message does not make it new.
    let mut moved = text.clone();
    moved[8] = 99;
    assert_eq!(post(c.at(), "/m", &moved).0, 403);
    assert_eq!(c.event(), Event::Text("bir".into()));
    assert!(c.ears.try_recv().is_err());
}

#[test]
fn strangers_get_nothing() {
    let c = computer("strangers");
    let at = c.at();
    let wrong = hello(&[1; 32], &[2; 16], DEVICE);
    assert_eq!(post(at, "/hello", &wrong).0, 403);
    for body in [&b""[..], b"x", &[0; 15], &[0; 40], &[255; 5000]] {
        assert_eq!(post(at, "/hello", body).0, 403);
        assert_eq!(post(at, "/m", body).0, 403);
    }
    let get = |path: &str, host: &str, more: &str| {
        request(at, &format!("GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n{more}\r\n"), b"").0
    };
    let own = at.to_string();
    assert_eq!(get("/", &own, ""), 200);
    assert_eq!(get("/", "evil.example:4253", ""), 403, "another name for this computer");
    assert_eq!(get("/", &own, "Origin: http://evil.example\r\n"), 403);
    for path in ["/../etc/passwd", "/%2e%2e/etc/passwd", "/in", "/page.js/", "//"] {
        assert_eq!(get(path, &own, ""), 404, "{path}");
    }
    assert_eq!(request(at, "GARBAGE\r\n\r\n", b"").0, 400);
    assert_eq!(request(at, &format!("GET /{} HTTP/1.1\r\n", "a".repeat(9000)), b"").0, 413);
    assert_eq!(
        request(at, &format!("POST /m HTTP/1.1\r\nHost: {own}\r\nContent-Length: 99999999999\r\n\r\n"), b"").0,
        413
    );
    assert!(c.ears.try_recv().is_err(), "the window hears nothing of it");
}

#[test]
fn many_open_lines_do_not_stop_the_window_from_closing() {
    let mut c = computer("many");
    let at = c.at();
    let lines: Vec<_> = (0..60).map(|_| TcpStream::connect(at).unwrap()).collect();
    std::thread::sleep(Duration::from_millis(200));
    let begin = std::time::Instant::now();
    c.server = None;
    std::thread::sleep(Duration::from_millis(100));
    assert!(begin.elapsed() < Duration::from_secs(3));
    assert!(TcpStream::connect_timeout(&at, Duration::from_millis(300)).is_err(), "nobody listens any more");
    drop(lines);
}

#[test]
fn files_go_to_the_phone_and_changes_are_noticed() {
    let c = computer("out");
    let mut phone = connected(&c);
    let big: Vec<u8> = (0..1_500_000u32).map(|i| (i % 253) as u8).collect();
    let path = c.p.write("tez.pdf", &big);
    c.hub.offer(&path).unwrap();
    assert!(c.hub.offer(&c.p.at("in")).is_err(), "not a folder");
    let offer = phone.say(json!({"op": "news"}), &[]).0["offers"][0].clone();
    assert_eq!((offer["name"].as_str(), offer["size"].as_u64()), (Some("tez.pdf"), Some(1_500_000)));
    let mut got = Vec::new();
    while got.len() < big.len() {
        let (a, piece) = phone.say(json!({"op": "get", "id": offer["id"], "at": got.len()}), &[]);
        assert_eq!(a["size"], 1_500_000);
        got.extend(piece);
    }
    assert_eq!(got, big);
    assert_eq!(phone.say(json!({"op": "get", "id": offer["id"], "at": 9_999_999}), &[]).0["error"], "gone");
    assert_eq!(phone.say(json!({"op": "get", "id": "../../etc/passwd", "at": 0}), &[]).0["error"], "gone");
    fs::write(&path, "short").unwrap();
    assert_eq!(phone.say(json!({"op": "get", "id": offer["id"], "at": 0}), &[]).0["error"], "gone");
    let last = std::iter::from_fn(|| c.ears.try_recv().ok()).last().unwrap();
    assert!(matches!(last, Event::Failed(_, Fail::Changed)));
}

#[test]
fn news_come_at_once_and_waiting_costs_nothing() {
    let c = computer("news");
    let mut phone = connected(&c);
    let version = phone.say(json!({"op": "news"}), &[]).0["version"].clone();
    let hub = c.hub.clone();
    let later = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(400));
        hub.say("https://halelinux.org");
    });
    let begin = std::time::Instant::now();
    let news = phone.say(json!({"op": "news", "version": version}), &[]).0;
    later.join().unwrap();
    assert!(begin.elapsed() > Duration::from_millis(300) && begin.elapsed() < Duration::from_secs(5));
    assert_eq!(news["texts"][0]["text"], "https://halelinux.org");
}

#[test]
fn closing_the_window_leaves_no_half_files() {
    let mut c = computer("half");
    let mut phone = connected(&c);
    let id = phone.say(json!({"op": "put", "name": "a", "size": 100}), &[]).0["id"].clone();
    phone.say(json!({"op": "piece", "id": id, "at": 0}), b"half");
    assert_eq!(fs::read_dir(c.p.at("in")).unwrap().count(), 1);
    c.server = None;
    assert_eq!(fs::read_dir(c.p.at("in")).unwrap().count(), 0);
}

#[test]
fn a_full_disk_is_told_to_both() {
    let c = computer("full");
    let mut phone = connected(&c);
    let a = phone.say(json!({"op": "put", "name": "a.mov", "size": 1u64 << 60}), &[]).0;
    assert_eq!(a["error"], "full");
    let all: Vec<_> = std::iter::from_fn(|| c.ears.try_recv().ok()).collect();
    assert!(matches!(all.last(), Some(Event::Failed(_, Fail::Full))));
    for _ in 0..4 {
        phone.say(json!({"op": "put", "name": "a", "size": 5}), &[]);
    }
    assert_eq!(phone.say(json!({"op": "put", "name": "a", "size": 5}), &[]).0["error"], "busy");
}

/// The page itself, with the hands of node instead of a browser.
#[test]
fn the_page_speaks_the_same_language() {
    if Command::new("node").arg("--version").stdout(Stdio::null()).status().is_err() {
        eprintln!("left out: node is not here");
        return;
    }
    let c = computer("node");
    let script = format!(
        "{}\n{}",
        include_str!("../page/seal.js"),
        r#"
globalThis.crypto ??= require("node:crypto").webcrypto; // browsers have it, node 18 does not
const [at, secret] = process.argv[2].split("/#");
const post = async (path, body) => {
  const r = await fetch(at + path, { method: "POST", body });
  if (!r.ok) throw new Error(path + " " + r.status);
  return new Uint8Array(await r.arrayBuffer());
};
(async () => {
  const v = new Visit(Seal.fromAddress(secret), "00112233445566778899aabbccddeeff", "Düğüm", post);
  console.log(await v.begin(), v.code);
  let news;
  do [news] = await v.say({ op: "news", version: news ? news.version : 0 }); while (news.state !== "open");
  for (const n of [0, 1, 15, 16, 17, 63, 64, 65, 1000, 1 << 20]) {
    const data = Uint8Array.from({ length: n }, (_, i) => i * 31 + n);
    const [{ id }] = await v.say({ op: "put", name: n + ".bin", size: n });
    if (n) await v.say({ op: "piece", id, at: 0 }, data);
    await v.say({ op: "end", id });
  }
  const offer = news.offers[0];
  const [, piece] = await v.say({ op: "get", id: offer.id, at: 0 });
  console.log(offer.name, new TextDecoder().decode(piece));
  const begin = Date.now(), big = new Uint8Array(1 << 20);
  for (let i = 0; i < 20; i++) Seal.lock(v.out, i + 1e6, v.id, big);
  console.error("20 MB locked in " + (Date.now() - begin) + " ms");
  await v.say({ op: "bye" });
})().catch((e) => { console.error(e); process.exit(1); });
"#
    );
    let path = c.p.write("page.js", script);
    c.hub.offer(&c.p.write("selam.txt", "günaydın")).unwrap();
    let node = Command::new("node")
        .arg(path)
        .arg(c.server.as_ref().unwrap().address())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let Event::Knock { name, code } = c.event() else { panic!() };
    assert_eq!(name, "Düğüm");
    c.hub.decide(true);
    let out = node.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8(out.stdout).unwrap(), format!("ok {code:04}\nselam.txt günaydın\n"));
    for n in [0usize, 1, 15, 16, 17, 63, 64, 65, 1000, 1 << 20] {
        let want: Vec<u8> = (0..n).map(|i| (i * 31 + n) as u8).collect();
        assert_eq!(fs::read(c.p.at(&format!("in/{n}.bin"))).unwrap(), want, "{n}");
    }
}

/// "New code" ends one server and starts the next one with the same address.
#[test]
fn a_server_that_ended_leaves_its_port_at_once() {
    let mut c = computer("port");
    let at = c.at();
    let near = Address { ip: Ipv4Addr::LOCALHOST, prefix: 8 };
    for round in 0..200 {
        c.server = None;
        assert!(TcpStream::connect(at).is_err(), "round {round}: somebody still answers");
        c.server = Some(Server::start(c.hub.clone(), near, at.port()).expect("the port is free"));
        assert!(TcpStream::connect(at).is_ok());
    }
}
