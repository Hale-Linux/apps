//! From the network to the served page, with a NetworkManager and a haled that only pretend.

use hale_apps_common::{
    bus::Buses,
    testing::{Daemon, Place},
};
use hale_send::work::{Ask, Backend, Computer, Door, Places, Standing, Told, Window};
use hale_ui::Lang;
use std::{
    collections::HashMap,
    fs,
    io::{Read, Write},
    net::{IpAddr, Ipv4Addr, TcpStream, UdpSocket},
    sync::{
        Arc, Mutex,
        mpsc::{Receiver, channel},
    },
    time::Duration,
};
use zbus::{
    block_on,
    connection::Builder,
    interface,
    object_server::SignalEmitter,
    wire::{OwnedObjectPath, OwnedVariant, Variant},
};

const ROOT: &str = "/org/freedesktop/NetworkManager";
const ACTIVE: &str = "/org/freedesktop/NetworkManager/ActiveConnection/1";
const POINT: &str = "/org/freedesktop/NetworkManager/AccessPoint/1";
const CONFIG: &str = "/org/freedesktop/NetworkManager/IP4Config/1";

fn path(p: &str) -> OwnedObjectPath {
    p.try_into().unwrap()
}

struct Manager;

#[interface(name = "org.freedesktop.NetworkManager")]
impl Manager {
    #[zbus(property)]
    fn active_connections(&self) -> Vec<OwnedObjectPath> {
        vec![path(ACTIVE)]
    }

    #[zbus(signal)]
    async fn state_changed(emitter: &SignalEmitter<'_>, state: u32) -> zbus::Result<()>;
}

struct Active;

#[interface(name = "org.freedesktop.NetworkManager.Connection.Active")]
impl Active {
    #[zbus(property)]
    fn uuid(&self) -> String {
        "home-1".into()
    }
    #[zbus(property)]
    fn id(&self) -> String {
        "Ev".into()
    }
    #[zbus(property, name = "Type")]
    fn kind(&self) -> String {
        "802-11-wireless".into()
    }
    #[zbus(property)]
    fn state(&self) -> u32 {
        2
    }
    #[zbus(property)]
    fn ip4_config(&self) -> OwnedObjectPath {
        path(CONFIG)
    }
    #[zbus(property)]
    fn specific_object(&self) -> OwnedObjectPath {
        path(POINT)
    }
}

struct Config(Ipv4Addr);

#[interface(name = "org.freedesktop.NetworkManager.IP4Config")]
impl Config {
    #[zbus(property)]
    fn address_data(&self) -> Vec<HashMap<String, OwnedVariant>> {
        let own = |v: Variant<'_>| v.try_into_owned().unwrap();
        vec![HashMap::from([
            ("address".into(), own(Variant::from(self.0.to_string()))),
            ("prefix".into(), own(Variant::from(24u32))),
        ])]
    }
}

struct Point(Arc<Mutex<bool>>);

#[interface(name = "org.freedesktop.NetworkManager.AccessPoint")]
impl Point {
    #[zbus(property)]
    fn flags(&self) -> u32 {
        u32::from(*self.0.lock().unwrap())
    }
    #[zbus(property)]
    fn wpa_flags(&self) -> u32 {
        0
    }
    #[zbus(property)]
    fn rsn_flags(&self) -> u32 {
        if *self.0.lock().unwrap() { 0x188 } else { 0 }
    }
}

struct Haled(Arc<Mutex<Vec<String>>>);

#[interface(name = "org.halelinux.System1")]
impl Haled {
    fn execute(&self, request: String) -> String {
        let r: serde_json::Value = serde_json::from_str(&request).unwrap();
        let mut asked = self.0.lock().unwrap();
        if r["action"] == "audit" {
            let open = if asked.is_empty() { "[]" } else { r#"["4253/tcp"]"# };
            let found = format!(r#"{{"firewall":"on","zone":"home","open_ports":{open},"open_services":["ssh"]}}"#);
            return serde_json::json!({"status": "ok", "output": found}).to_string();
        }
        asked.push(format!("{} {}", r["action"].as_str().unwrap(), r["args"]["port"].as_str().unwrap()));
        r#"{"status":"ok"}"#.into()
    }
}

/// The address of this computer in a private network, if it is in one.
fn own() -> Option<Ipv4Addr> {
    let s = UdpSocket::bind("0.0.0.0:0").ok()?;
    s.connect("192.0.2.1:9").ok()?;
    match s.local_addr().ok()?.ip() {
        IpAddr::V4(ip) if ip.is_private() => Some(ip),
        _ => None,
    }
}

fn standing(ears: &Receiver<Told>) -> Standing {
    loop {
        if let Told::Standing(s) = ears.recv_timeout(Duration::from_secs(20)).expect("no answer") {
            return s;
        }
    }
}

#[test]
fn only_a_trusted_network_gets_the_page() {
    let Some(ip) = own() else {
        eprintln!("left out: this computer is in no private network");
        return;
    };
    let (p, daemon) = (Place::new("network"), Daemon::start("network"));
    let (locked, asked) = (Arc::new(Mutex::new(true)), Arc::new(Mutex::new(Vec::new())));
    let service = Builder::address(&*daemon.address)
        .name("org.freedesktop.NetworkManager")
        .name("org.halelinux.System1")
        .serve_at(ROOT, Manager)
        .serve_at(ACTIVE, Active)
        .serve_at(CONFIG, Config(ip))
        .serve_at(POINT, Point(locked.clone()))
        .serve_at("/org/halelinux/System1", Haled(asked.clone()));
    let service = block_on(service.build()).unwrap();
    // Nobody else on this computer has the port that the firewall is asked for, so the tests take it, too.
    let places = Places { home: p.at("home"), memory: p.at("state/send.json"), port: 4253 };
    let mut window = Window(Computer::new(Some(places), Buses::at(&daemon.address)));
    let (say, ears) = channel();
    window.begin(Arc::new(move |t| drop(say.send(t))), Lang::Tr);

    window.ask(Ask::Look);
    let Standing::Unknown(n) = standing(&ears) else { panic!("a new network is asked about") };
    assert_eq!((n.name.as_str(), n.open, n.address.ip), ("Ev", false, ip));
    assert!(TcpStream::connect((ip, 4253)).is_err(), "nothing is served yet");

    window.ask(Ask::Trust(n.uuid));
    let Standing::Serving(_, address, door) = standing(&ears) else { panic!("it is served now") };
    assert!(address.starts_with(&format!("http://{ip}:4253/#")));
    assert_eq!(door, Door::Shut);
    window.ask(Ask::OpenDoor);
    loop {
        if let Told::Door(done) = ears.recv_timeout(Duration::from_secs(20)).unwrap() {
            break done.unwrap();
        }
    }
    assert_eq!(*asked.lock().unwrap(), ["firewall_add_port 4253/tcp"]);

    let mut s = TcpStream::connect((ip, 4253)).unwrap();
    write!(s, "GET / HTTP/1.1\r\nHost: {ip}:4253\r\nConnection: close\r\n\r\n").unwrap();
    let mut page = String::new();
    s.read_to_string(&mut page).unwrap();
    assert!(page.starts_with("HTTP/1.1 200") && page.contains("/page.js"));
    assert!(fs::read_to_string(p.at("state/send.json")).unwrap().contains("home-1"));

    // A new code: the old address is worth nothing, and the way in is open already.
    window.ask(Ask::Renew);
    let Standing::Serving(_, second, door) = standing(&ears) else { panic!() };
    assert!(second != address && door == Door::Open);

    // The same network without a password is not the same any more.
    *locked.lock().unwrap() = false;
    let emitter = SignalEmitter::new(&service, ROOT).unwrap();
    block_on(Manager::state_changed(&emitter, 70)).unwrap();
    assert!(matches!(standing(&ears), Standing::OpenWifi(_)), "noticed without asking");
    assert!(TcpStream::connect((ip, 4253)).is_err());
    drop(window);
}
