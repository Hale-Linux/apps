//! The pages, with a made-up computer behind them.

use hale_apps_common::{
    presses::presses,
    testing::{Play, every_way, follows_the_desktop},
};
use hale_send::{
    app::{Guest, Msg, Send},
    hub::{Event, Fail},
    net::Network,
    server::Address,
    start::SIZE,
    work::{Ask, Backend, Door, Standing, Tell, Told},
};
use hale_ui::{Lang, Mood, t};
use std::{cell::RefCell, path::PathBuf, rc::Rc};

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Vec<Ask>>>);

impl Backend for Fake {
    fn begin(&mut self, _: Tell, _: Lang) {}
    fn ask(&mut self, ask: Ask) {
        self.0.borrow_mut().push(ask);
    }
}

impl Fake {
    fn last(&self) -> Ask {
        self.0.borrow().last().unwrap().clone()
    }
}

fn network() -> Network {
    Network {
        uuid: "u".into(),
        name: "Ev Wi-Fi".into(),
        wifi: true,
        open: false,
        address: Address { ip: [192, 168, 1, 20].into(), prefix: 24 },
    }
}

fn serving(door: Door) -> Standing {
    Standing::Serving(network(), format!("http://192.168.1.20:4253/#{}", "Ab3-_".repeat(8) + "xyz"), door)
}

fn told(t: Told) -> Msg {
    Msg::Told(Box::new(t))
}

fn event(e: Event) -> Msg {
    told(Told::Event(e))
}

fn moving(id: &str, name: &str, out: bool, done: u64, size: u64) -> Msg {
    event(Event::Moving { id: id.into(), name: name.into(), out, done, size })
}

fn knock() -> Msg {
    event(Event::Knock { name: "iPhone".into(), code: 482 })
}

fn open(files: Vec<PathBuf>) -> (Play<Send>, Fake) {
    let fake = Fake::default();
    let mut play = Play::usual(Send::new(Box::new(fake.clone()), files));
    play.tell(told(Told::Folder("/home/ada/İndirilenler".into())));
    play.tell(told(Told::Standing(serving(Door::Open))));
    (play, fake)
}

#[test]
fn the_person_compares_the_number_and_only_then_files_are_offered() {
    let (mut play, fake) = open(vec!["/a/tez.pdf".into()]);
    play.shows("Telefonunla bu kodu okut.");
    play.shows("Bağlanınca 1 dosya telefona sunulur.");
    play.rests();
    play.tell(Msg::Choose);
    assert_eq!(fake.last(), Ask::Look, "nobody is there");
    play.tell(knock());
    play.shows("iPhone ekranında bu sayı mı yazıyor?");
    play.shows("0482");
    play.press("yes");
    assert_eq!(fake.0.borrow()[1..], [Ask::Decide(true), Ask::Offer(vec!["/a/tez.pdf".into()])]);
    play.tell(told(Told::Offered("1".into(), "tez.pdf".into(), 5)));
    play.shows("Telefonda indirilmeyi bekliyor");
    play.tell(Msg::Line(0));
    assert_eq!(fake.last(), Ask::Withdraw("1".into()));
}

#[test]
fn no_means_no() {
    let (mut play, fake) = open(vec!["/a".into()]);
    play.tell(knock());
    play.press("no");
    assert_eq!(fake.last(), Ask::Decide(false));
    assert_eq!(play.stage.app().guest, Guest::None);
    assert_eq!(play.stage.app().waiting(), 1, "the file is still there for the right phone");
}

#[test]
fn what_arrives_is_shown_where_it_is() {
    let (mut play, fake) = open(vec![]);
    play.tell(knock());
    play.tell(Msg::Decide(true));
    play.tell(moving("1", "IMG.jpg", false, 1_000_000, 3_000_000));
    play.shows("1 MB / 3 MB");
    play.tell(event(Event::Arrived("1".into(), Some("IMG (2).jpg".into()))));
    play.shows("IMG (2).jpg");
    play.tell(Msg::Line(0));
    assert_eq!(fake.last(), Ask::Show(Some("/home/ada/İndirilenler/IMG (2).jpg".into())));
    play.tell(moving("2", "film.mov", false, 0, 9));
    play.tell(event(Event::Failed("2".into(), Fail::Full)));
    play.shows("Gelmedi, diskte yer yok");
    play.rests();
}

#[test]
fn only_real_addresses_can_be_opened() {
    let (mut play, fake) = open(vec![]);
    play.tell(knock());
    play.tell(Msg::Decide(true));
    let n = fake.0.borrow().len();
    for bad in ["javascript:alert(1)", "file:///etc/passwd", "bak: https://a.b", "https://a.b c"] {
        play.tell(event(Event::Text(bad.into())));
        play.shows(bad);
        play.hides("Tarayıcıda aç");
        play.tell(Msg::Browse);
    }
    assert_eq!(fake.0.borrow().len(), n);
    play.tell(event(Event::Text("https://halelinux.org/ ".into())));
    play.press("browse");
    assert_eq!(fake.last(), Ask::Browse("https://halelinux.org/".into()));
}

#[test]
fn the_way_in_is_asked_for_once() {
    let (mut play, fake) = open(vec![]);
    play.tell(told(Told::Standing(serving(Door::Shut))));
    play.shows("Telefonuna bir kapı açılmalı.");
    play.press("door");
    assert_eq!(fake.last(), Ask::OpenDoor);
    play.tell(Msg::OpenDoor);
    assert_eq!(fake.0.borrow().iter().filter(|a| **a == Ask::OpenDoor).count(), 1);
    play.tell(told(Told::Asking(false)));
    play.shows("Onayını bekliyor");
    play.tell(told(Told::Door(Err(t("Onay vermedin.", "You said no.")))));
    play.shows("Onay vermedin.");
    play.press("door");
    assert_eq!(fake.0.borrow().iter().filter(|a| **a == Ask::OpenDoor).count(), 2, "asked again");
    play.tell(told(Told::Door(Ok(()))));
    play.shows("Telefonunla bu kodu okut.");
}

#[test]
fn another_network_ends_everything() {
    let (mut play, _) = open(vec![]);
    play.tell(knock());
    play.tell(Msg::Decide(true));
    play.tell(moving("1", "a", false, 1, 3));
    play.tell(told(Told::Standing(Standing::Unknown(network()))));
    play.shows("“Ev Wi-Fi” senin ağın mı?");
    play.tell(told(Told::Standing(serving(Door::Open))));
    play.shows("Yarıda kaldı");
}

#[test]
fn the_code_is_black_on_white_in_every_design() {
    for look in every_way() {
        let mut play = look.open(Send::new(Box::new(Fake::default()), vec![]));
        let many = |play: &Play<Send>, colour| play.stage.pixels().iter().filter(|p| **p == colour).count();
        let before = many(&play, 0xFF00_0000);
        play.tell(told(Told::Standing(serving(Door::Open))));
        let (black, white) = (many(&play, 0xFF00_0000) - before, many(&play, 0xFFFF_FFFF));
        assert!(black > 5_000 && white > black, "{}: {black} black and {white} white", look.name);
    }
}

/// The desktop turns to day and night while the window is open.
#[test]
fn it_follows_night_and_day() {
    follows_the_desktop(Send::new(Box::new(Fake::default()), vec![]), Msg::Looks, |_| {});
}

#[test]
fn everything_on_every_page_can_be_pressed() {
    let page = |name: &str, all: &[Msg], table: &[(&str, &str)]| {
        let app = || Send::new(Box::new(Fake::default()), vec![]);
        presses(name, app, |m| format!("{m:?}"), |play| all.iter().for_each(|m| play.tell(m.clone())), table);
    };
    let standing = |s: Standing| told(Told::Standing(s));
    page("nothing", &[standing(Standing::NoNetwork)], &[("again", "Again")]);
    let cafe = Network { open: true, ..network() };
    page("open", &[standing(Standing::OpenWifi(cafe))], &[("again", "Again")]);
    let failed = standing(Standing::Failed(t("Olmadı.", "It did not work.")));
    page("failed", &[failed], &[("folder", "Folder"), ("again", "Again")]);
    page("trust", &[standing(Standing::Unknown(network()))], &[("trust", "Trust")]);
    page("door", &[standing(serving(Door::Shut))], &[("door", "OpenDoor")]);
    let code = [("copy address", "CopyAddress"), ("again", "Again")];
    page("code", &[standing(serving(Door::Open))], &code);
    let compare = [("no", "Decide(false)"), ("yes", "Decide(true)")];
    page("compare", &[standing(serving(Door::Open)), knock()], &compare);
    let inside = [
        standing(serving(Door::Open)),
        knock(),
        Msg::Decide(true),
        moving("1", "a.jpg", false, 0, 9),
        event(Event::Arrived("1".into(), Some("a.jpg".into()))),
        told(Told::Offered("2".into(), "b.pdf".into(), 5)),
        moving("3", "c.mov", false, 1, 9),
        event(Event::Text("https://halelinux.org/".into())),
    ];
    let table = [
        ("browse", "Browse"),
        ("copy text", "CopyText"),
        ("line 3", "Line(0)"),
        ("line 2", "Line(1)"),
        ("line 1", "Line(2)"),
        ("write", "Write("),
        ("show folder", "ShowFolder"),
        ("folder", "Folder"),
        ("again", "Again"),
        ("choose", "Choose"),
    ];
    page("inside", &inside, &table);
}

/// The window opens as high as its first pages need: nothing has to be scrolled.
#[test]
fn the_first_pages_fit_into_the_window() {
    for (lang, mood) in [(Lang::Tr, Mood::Night), (Lang::En, Mood::Day)] {
        let mut play = Play::new(Send::new(Box::new(Fake::default()), vec![]), SIZE, 1.0, lang, mood);
        let all = [Standing::NoNetwork, Standing::Unknown(network()), serving(Door::Shut), serving(Door::Open)];
        for (i, s) in all.into_iter().enumerate() {
            play.tell(told(Told::Standing(s)));
            play.fits(&format!("send-own-{i}-{lang:?}"));
        }
        play.tell(knock());
        play.fits(&format!("send-own-compare-{lang:?}"));
    }
}

#[test]
fn every_page_in_pictures() {
    for look in every_way() {
        let way = &look.name;
        let mut play = look.open(Send::new(Box::new(Fake::default()), vec![]));
        play.tell(told(Told::Folder("/home/ada/İndirilenler".into())));
        for (name, s) in [
            ("0-nothing", Standing::NoNetwork),
            ("1-open", Standing::OpenWifi(Network { name: "Kafe".into(), open: true, ..network() })),
            ("2-trust", Standing::Unknown(network())),
            ("3-door", serving(Door::Shut)),
            ("4-code", serving(Door::Open)),
        ] {
            play.tell(told(Told::Standing(s)));
            play.keep(&format!("send-{name}-{way}"));
        }
        play.tell(knock());
        play.keep(&format!("send-5-compare-{way}"));
        play.tell(Msg::Decide(true));
        play.keep(&format!("send-6-inside-{way}"));
        play.tell(moving("1", "IMG_2041.HEIC", false, 0, 3_400_000));
        play.tell(event(Event::Arrived("1".into(), Some("IMG_2041.HEIC".into()))));
        play.tell(told(Told::Offered("3".into(), "Uçak bileti.pdf".into(), 240_000)));
        play.tell(moving("2", "Doğum günü.mov", false, 310_000_000, 820_000_000));
        play.tell(event(Event::Text("https://halelinux.org/indir".into())));
        play.keep(&format!("send-7-moving-{way}"));
    }
}
