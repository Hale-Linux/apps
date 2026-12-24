//! The pages, and the whole way to the services with some that only pretend.

use hale_apps_common::{
    bus::Buses,
    presses::presses,
    testing::{Daemon, Place, Play, every_way, follows_the_desktop},
};
use hale_first_steps::{
    app::{Doing, Msg, Page, Steps},
    start::SIZE,
    table::Shelves,
    work::{Ask, Backend, Computer, Look, Tell, Told, first_time},
};
use hale_ui::{Lang, Mood, t};
use std::{
    cell::RefCell,
    fs,
    rc::Rc,
    sync::{Arc, Mutex, mpsc::channel},
    time::Duration,
};
use zbus::{block_on, connection::Builder, interface};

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

fn open() -> (Play<Steps>, Fake) {
    let fake = Fake::default();
    (Play::usual(Steps::new(Box::new(fake.clone()))), fake)
}

fn of(play: &Play<Steps>, id: &str) -> usize {
    play.stage.app().table.used.iter().position(|u| u.id == id).unwrap()
}

#[test]
fn from_an_old_name_to_a_new_app() {
    let (mut play, fake) = open();
    play.press("programs");
    play.tell(Msg::Type("photosh".into()));
    play.shows("GIMP, Krita");
    play.hides("WhatsApp");
    play.tell(Msg::First);
    play.shows("Photoshop burada çalışmaz.");
    assert_eq!(fake.last(), Ask::Installed(vec!["org.gimp.GIMP".into(), "org.kde.krita".into()]));
    play.press("app org.gimp.GIMP");
    let install = Ask::Install("org.gimp.GIMP".into(), "GIMP".into());
    assert_eq!(fake.last(), install);
    play.tell(Msg::Told(Told::Installing("org.gimp.GIMP".into(), false)));
    play.shows("Onayını bekliyor");
    play.tell(Msg::Install("org.gimp.GIMP".into()));
    assert_eq!(fake.0.borrow().iter().filter(|a| **a == install).count(), 1, "asked for once");
    play.tell(Msg::Told(Told::Install("org.gimp.GIMP".into(), Err(t("Ağ yok.", "No network.")))));
    play.shows("GIMP kurulamadı.");
    play.shows("Ağ yok.");
    play.press("app org.gimp.GIMP");
    play.tell(Msg::Told(Told::Install("org.gimp.GIMP".into(), Ok(()))));
    play.press("app org.gimp.GIMP");
    assert_eq!(fake.last(), Ask::Open("org.gimp.GIMP".into()));
    play.rests();
}

#[test]
fn what_nobody_knows_still_leads_somewhere() {
    let (mut play, fake) = open();
    play.tell(Msg::Go(Page::Programs));
    play.tell(Msg::Type("qwertz".into()));
    play.shows("Bunu bilmiyoruz.");
    play.tell(Msg::First);
    assert_eq!(play.stage.app().page, Page::Programs);
    play.press("store");
    assert_eq!(fake.last(), Ask::Run("plasma-discover".into()));
}

#[test]
fn look_phone_and_memo() {
    let (mut play, fake) = open();
    play.press("phone");
    assert_eq!(fake.last(), Ask::Run("hale-send".into()));
    play.press("looks");
    play.tell(Msg::Told(Told::Session { look: Some(Look::Auto), memo: false }));
    play.press("night");
    assert_eq!(fake.last(), Ask::Look(Look::Night));
    play.tell(Msg::Back);
    play.press("memo");
    play.shows("Memo’yu kur");
    play.press("open memo");
    assert_eq!(fake.last(), Ask::Memo { ready: false });
    play.tell(Msg::Told(Told::Session { look: None, memo: true }));
    play.shows("Memo’yu aç");
}

#[test]
fn it_comes_by_itself_only_once() {
    let p = Place::new("once");
    assert!(first_time(Some(p.at("state/hale/seen"))));
    assert!(!first_time(Some(p.at("state/hale/seen"))));
    p.write("file", "");
    assert!(!first_time(Some(p.at("file/seen"))), "what cannot be remembered does not come again and again");
    assert!(!first_time(None));
}

struct System(Arc<Mutex<Vec<String>>>);

#[interface(name = "org.halelinux.System1")]
impl System {
    fn execute(&self, request: String) -> String {
        self.0.lock().unwrap().push(request);
        r#"{"status":"pending_approval","snapshot_id":"7"}"#.into()
    }

    fn list_events(&self, _limit: u32, _before: i64) -> String {
        r#"[{"id":"7","state":"done"}]"#.into()
    }
}

struct Session(Arc<Mutex<Vec<String>>>);

#[interface(name = "org.halelinux.Session1")]
impl Session {
    #[zbus(property)]
    fn mood_choice(&self) -> String {
        "night".into()
    }
    #[zbus(property)]
    fn configured(&self) -> bool {
        true
    }
    fn set_mood(&self, mood: String) {
        self.0.lock().unwrap().push(mood);
    }
    fn open_assistant(&self) {
        self.0.lock().unwrap().push("assistant".into());
    }
}

#[test]
fn the_services_hear_what_the_contract_says() {
    let (p, daemon) = (Place::new("services"), Daemon::start("services"));
    let log = Arc::new(Mutex::new(Vec::new()));
    let service = Builder::address(&*daemon.address)
        .name("org.halelinux.System1")
        .name("org.halelinux.Session1")
        .serve_at("/org/halelinux/System1", System(log.clone()))
        .serve_at("/org/halelinux/Session1", Session(log.clone()));
    let _service = block_on(service.build()).unwrap();
    fs::create_dir_all(p.at("app/org.gimp.GIMP/current/active")).unwrap();
    fs::create_dir_all(p.at("app/org.kde.krita")).unwrap();
    let mut computer = Computer::new(Shelves(vec![p.at("none"), p.at("app")]), Buses::at(&daemon.address));
    let (say, ears) = channel();
    computer.begin(Arc::new(move |t| drop(say.send(t))), Lang::En);
    let hear = || ears.recv_timeout(Duration::from_secs(20)).unwrap();

    computer.ask(Ask::Installed(vec!["org.gimp.GIMP".into(), "org.kde.krita".into()]));
    assert_eq!(hear(), Told::Installed(vec!["org.gimp.GIMP".into()]), "what was removed is not here");
    computer.ask(Ask::Session);
    assert_eq!(hear(), Told::Session { look: Some(Look::Night), memo: true });
    computer.ask(Ask::Install("org.kde.krita".into(), "Krita".into()));
    assert_eq!(hear(), Told::Installing("org.kde.krita".into(), false));
    assert_eq!(hear(), Told::Install("org.kde.krita".into(), Ok(())));
    let request: serde_json::Value = serde_json::from_str(&log.lock().unwrap().pop().unwrap()).unwrap();
    assert_eq!(request["tool"], "sys_package_env");
    assert_eq!(request["action"], "flatpak_install");
    assert_eq!(request["args"]["app_id"], "org.kde.krita");
    assert_eq!(request["reason"], "You asked to install Krita.");
    computer.ask(Ask::Look(Look::Auto));
    computer.ask(Ask::Memo { ready: true });
    let both = (0..100).any(|_| {
        std::thread::sleep(Duration::from_millis(50));
        log.lock().unwrap().len() == 2
    });
    assert!(both);
    let mut heard = log.lock().unwrap().clone();
    heard.sort();
    assert_eq!(heard, ["assistant", "auto"]);
}

/// The desktop turns to day and night while the window is open.
#[test]
fn it_follows_night_and_day() {
    follows_the_desktop(Steps::new(Box::new(Fake::default())), Msg::Looks, |_| {});
}

#[test]
fn everything_on_every_page_can_be_pressed() {
    let page = |name: &str, all: &[Msg], table: &[(&str, &str)]| {
        let app = || Steps::new(Box::new(Fake::default()));
        presses(name, app, |m| format!("{m:?}"), |play| all.iter().for_each(|m| play.tell(m.clone())), table);
    };
    let home = [
        ("programs", "Go(Programs)"),
        ("phone", r#"Run("hale-send")"#),
        ("looks", "Go(Looks)"),
        ("memo", "Go(Memo)"),
        ("close", "Close"),
    ];
    page("home", &[], &home);
    let play = open().0;
    let used = |id: &str| Msg::Go(Page::Program(of(&play, id)));
    // Every line of the whole list leads to its own page.
    let all = play.stage.app().table.used.iter().enumerate();
    let all: Vec<_> = all.map(|(i, u)| (format!("used {}", u.id), format!("Go(Program({i}))"))).collect();
    let lines = all.iter().map(|(id, says)| (&**id, &**says)).chain([("back", "Back"), ("search", "Type(")]);
    page("programs", &[Msg::Go(Page::Programs)], &lines.collect::<Vec<_>>());
    let nobody = [("back", "Back"), ("search", "Type("), ("store", r#"Run("plasma-discover")"#), ("memo", "Go(Memo)")];
    page("unknown", &[Msg::Go(Page::Programs), Msg::Type("qwertz".into())], &nobody);
    let shop = [
        ("back", "Back"),
        ("app org.gimp.GIMP", r#"Install("org.gimp.GIMP")"#),
        ("app org.kde.krita", r#"Open("org.kde.krita")"#),
    ];
    let krita = Msg::Told(Told::Installed(vec!["org.kde.krita".into()]));
    page("photoshop", &[used("photoshop"), krita], &shop);
    let looks = [("back", "Back"), ("auto", "Look(Auto)"), ("day", "Look(Day)"), ("night", "Look(Night)")];
    page("looks", &[Msg::Go(Page::Looks)], &looks);
    page("memo", &[Msg::Go(Page::Memo)], &[("back", "Back"), ("open memo", "Memo")]);
}

/// Every program in the table has a page with something on it that can be pressed.
#[test]
fn every_program_leads_somewhere() {
    let (mut play, _) = open();
    for i in 0..play.stage.app().table.used.len() {
        play.tell(Msg::Go(Page::Program(i)));
        let u = play.stage.app().table.used[i].clone();
        let own = u.run.as_ref().map(|r| format!("run {}", r.program));
        let apps = u.apps.iter().map(|a| format!("app {a}"));
        let web = u.web.as_ref().map(|_| "web".to_owned());
        for id in own.into_iter().chain(apps).chain(web) {
            let there = play.stage.reach().iter().any(|r| r.id == (&*id).into());
            assert!(there, "{}: {id} cannot be pressed", u.id);
        }
    }
}

/// The window opens as high as its first pages need: nothing has to be scrolled.
#[test]
fn the_first_pages_fit_into_the_window() {
    for (lang, mood) in [(Lang::Tr, Mood::Night), (Lang::En, Mood::Day)] {
        let mut play = Play::new(Steps::new(Box::new(Fake::default())), SIZE, 1.0, lang, mood);
        play.fits(&format!("steps-own-home-{lang:?}"));
        for page in [Page::Looks, Page::Memo] {
            play.tell(Msg::Go(page));
            play.fits(&format!("steps-own-{page:?}-{lang:?}"));
        }
    }
}

#[test]
fn every_page_in_pictures() {
    for look in every_way() {
        let way = &look.name;
        let mut play = look.open(Steps::new(Box::new(Fake::default())));
        play.keep(&format!("steps-0-home-{way}"));
        play.tell(Msg::Go(Page::Programs));
        play.keep(&format!("steps-1-programs-{way}"));
        play.tell(Msg::Type("qwertz".into()));
        play.keep(&format!("steps-2-unknown-{way}"));
        let word = of(&play, "word");
        play.tell(Msg::Go(Page::Program(word)));
        play.keep(&format!("steps-3-word-{way}"));
        let shop = of(&play, "photoshop");
        play.tell(Msg::Go(Page::Program(shop)));
        play.tell(Msg::Install("org.gimp.GIMP".into()));
        play.tell(Msg::Told(Told::Installed(vec!["org.kde.krita".into()])));
        assert_eq!(play.stage.app().doing["org.gimp.GIMP"], Doing::Working);
        play.keep(&format!("steps-4-photoshop-{way}"));
        play.tell(Msg::Told(Told::Session { look: Some(Look::Auto), memo: way.len() % 2 == 0 }));
        play.tell(Msg::Go(Page::Looks));
        play.keep(&format!("steps-5-looks-{way}"));
        play.tell(Msg::Go(Page::Memo));
        play.keep(&format!("steps-6-memo-{way}"));
    }
}
