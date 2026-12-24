//! The pages, with a made-up computer behind them.

use hale_apps_common::{
    files::Identity,
    presses::presses,
    testing::{Play, every_way, follows_the_desktop},
};
use hale_space::{
    app::{Msg, Page, Space},
    copies::Copies,
    scan::{Report, Seen, Sizes, Thing},
    trash::{Emptied, Thrown, Why},
    work::{Ask, Backend, Tell, Told},
};
use std::{cell::RefCell, rc::Rc};

const NOW: i64 = 1_790_000_000_000;
const GB: u64 = 1_000_000_000;

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Vec<Ask>>>);

impl Backend for Fake {
    fn begin(&mut self, _: Tell) {}
    fn ask(&mut self, ask: Ask) {
        self.0.borrow_mut().push(ask);
    }
    fn now(&self) -> i64 {
        NOW
    }
}

impl Fake {
    fn last(&self) -> Ask {
        self.0.borrow().last().unwrap().clone()
    }
}

fn thing(path: &str, room: u64, days: i64) -> Thing {
    let last = (NOW - days * 86_400_000) * 1_000_000;
    let identity = Identity { device: 1, number: room ^ path.len() as u64, size: room, modified: last, changed: last };
    Thing { path: path.into(), identity, inside: None, room, last }
}

fn report() -> Report {
    let copy = Copies {
        kept: thing("Belgeler/Sunumlar/Yıl sonu sunumu.pptx", 310_000_000, 40),
        others: vec![
            thing("İndirilenler/Yıl sonu sunumu (1).pptx", 310_000_000, 39),
            thing("Masaüstü/Yıl sonu sunumu.pptx", 310_000_000, 30),
        ],
    };
    Report {
        total: 494 * GB,
        free: 18 * GB,
        sizes: Sizes {
            films: 122 * GB,
            pictures: 61 * GB,
            music: 9 * GB,
            other: 88 * GB,
            apps: 47 * GB,
            trash: 14 * GB,
        },
        films: vec![
            thing("Videolar/Tatil 2024/Bodrum son gün drone çekimi 4K.mp4", 21 * GB, 420),
            thing("İndirilenler/Belgesel.S01E03.2160p.mkv", 9 * GB, 200),
            thing("düğün.mov", 7 * GB, 900),
        ],
        large: vec![thing("Belgeler/eski bilgisayar yedeği.zip", 34 * GB, 700)],
        still: vec![thing("İndirilenler/office-kurulum.exe", 5 * GB, 800), thing("İndirilenler/harita.zip", GB, 100)],
        copies: vec![copy],
        left: vec![thing(".var/app/com.spotify.Client", 3 * GB, 220)],
        thrown: 212,
        unread: 1,
    }
}

fn told(t: Told) -> Msg {
    Msg::Told(Box::new(t))
}

fn open() -> (Play<Space>, Fake) {
    let fake = Fake::default();
    let mut play = Play::usual(Space::new(Box::new(fake.clone())));
    play.tell(told(Told::Report(Some(Box::new(report())))));
    (play, fake)
}

#[test]
fn it_looks_when_it_opens_and_then_rests() {
    let (mut play, fake) = open();
    assert_eq!(*fake.0.borrow(), [Ask::Scan, Ask::Points]);
    play.shows("Yer azaldı, 18 GB boş.");
    play.shows("Eski indirilenler");
    play.rests();
}

#[test]
fn nothing_is_chosen_in_advance() {
    let (mut play, fake) = open();
    for page in [Page::Films, Page::Large, Page::Still, Page::Copies, Page::Left] {
        play.tell(Msg::Go(page));
        play.tell(Msg::Throw);
        assert_eq!(fake.0.borrow().len(), 2, "nothing is chosen, so nothing is moved");
        assert!(!play.has("seçili"));
    }
}

#[test]
fn what_is_chosen_goes_and_can_come_back() {
    let (mut play, fake) = open();
    play.press("films");
    play.tell(Msg::Toggle(1));
    play.shows("1 seçili, 9 GB");
    play.tell(Msg::Throw);
    let Ask::Throw(all) = fake.last() else { panic!("{:?}", fake.last()) };
    assert_eq!(all, [report().films[1].clone()]);
    // While files move, nothing else is taken.
    play.tell(Msg::Toggle(0));
    play.tell(Msg::Throw);
    play.tell(Msg::Go(Page::Trash));
    assert_eq!(fake.0.borrow().len(), 3);
    let gone = Thrown { name: "x".into(), path: all[0].path.clone(), room: all[0].room };
    play.tell(told(Told::Thrown(vec![gone.clone()], vec![])));
    play.shows("1 öğe çöp kutusunda (9 GB).");
    play.hides("Belgesel.S01E03.2160p.mkv");
    play.press("undo");
    assert_eq!(fake.last(), Ask::BringBack(vec![gone.clone()]));
    play.tell(told(Told::Back(vec![gone], vec![])));
    play.shows("1 öğe eski yerinde.");
}

/// What does not come back is in the trash and not in its place, or somebody has emptied the trash.
#[test]
fn what_does_not_come_back_is_told_with_the_place_where_it_is() {
    let (mut play, _) = open();
    play.press("still");
    let not = |name: &str, why| (format!("İndirilenler/{name}").into(), why);
    for (all, says) in [
        (vec![not("a.zip", Why::Taken)], "“a.zip” çöp kutusunda duruyor. Eski yerinde aynı adda başka bir şey var."),
        (vec![not("a.zip", Why::Full)], "“a.zip” çöp kutusunda duruyor. Diskte hiç yer kalmamış."),
        (vec![not("a.zip", Why::Gone)], "“a.zip” artık çöp kutusunda değil."),
        (
            vec![not("a.zip", Why::Gone), not("b.zip", Why::NotAllowed), not("c.zip", Why::NotAllowed)],
            "“b.zip” ve 1 tanesi daha çöp kutusunda duruyor. Sistem buna izin vermedi.",
        ),
    ] {
        play.tell(told(Told::Back(vec![], all.clone())));
        play.shows("Geri gelmedi.");
        play.shows(says);
        play.hides("yerinde kaldı");
        play.tell(told(Told::Back(vec![Thrown { name: "x".into(), path: "x".into(), room: 1 }], all)));
        play.shows("1 öğe eski yerinde.");
        play.shows(says);
    }
}

#[test]
fn copies_go_and_the_original_is_named() {
    let (mut play, fake) = open();
    play.press("copies");
    play.shows("Kalan: Belgeler › Sunumlar · 2 kopya gider");
    play.tell(Msg::All);
    play.tell(Msg::Throw);
    assert_eq!(fake.last(), Ask::ThrowCopies(report().copies));
}

#[test]
fn what_stayed_is_told_with_the_reason() {
    let (mut play, _) = open();
    play.press("still");
    play.tell(Msg::All);
    play.tell(Msg::Throw);
    play.tell(told(Told::Thrown(vec![], vec![("İndirilenler/harita.zip".into(), Why::Changed)])));
    play.shows("Hiçbir şey taşınmadı.");
    play.shows("“harita.zip” yerinde kaldı. Sen baktıktan sonra değişmiş.");
}

#[test]
fn the_trash_is_emptied_only_by_holding() {
    let (mut play, fake) = open();
    play.press("trash");
    play.stage.click("empty");
    play.stage.advance(200.0);
    assert!(!fake.0.borrow().contains(&Ask::Empty), "a click is not enough");
    play.tell(Msg::Empty);
    assert_eq!(fake.last(), Ask::Empty);
    let done = Emptied { gone: 212, stayed: 0, freed: 14 * GB };
    play.tell(told(Told::Emptied(Ok(done))));
    play.shows("14 GB yer açıldı.");
}

#[test]
fn a_look_that_failed_says_so() {
    let mut play = Play::usual(Space::new(Box::new(Fake::default())));
    play.tell(told(Told::Report(None)));
    play.shows("Dosyalarına bakılamadı.");
}

/// The desktop turns to day and night while the window is open, also while files move.
#[test]
fn it_follows_night_and_day() {
    follows_the_desktop(Space::new(Box::new(Fake::default())), Msg::Looks, |play| {
        play.tell(told(Told::Report(Some(Box::new(report())))));
        play.tell(Msg::Go(Page::Films));
        play.tell(Msg::All);
        play.tell(Msg::Throw);
    });
}

#[test]
fn everything_on_every_page_can_be_pressed() {
    let page = |name: &str, all: &[Msg], table: &[(&str, &str)]| {
        let app = || Space::new(Box::new(Fake::default()));
        presses(name, app, |m| format!("{m:?}"), |play| all.iter().for_each(|m| play.tell(m.clone())), table);
    };
    let found = || told(Told::Report(Some(Box::new(report()))));
    let home = [
        ("films", "Go(Films)"),
        ("large", "Go(Large)"),
        ("still", "Go(Still)"),
        ("copies", "Go(Copies)"),
        ("left", "Go(Left)"),
        ("trash", "Go(Trash)"),
        ("apps", "ShowApps"),
        ("look", "Look"),
    ];
    page("home", &[found()], &home);
    page("failed", &[told(Told::Report(None))], &[("again", "Look")]);
    for open in [Page::Films, Page::Large, Page::Still, Page::Copies, Page::Left] {
        let nothing = [("back", "Go(Home)"), ("all", "All"), ("list", "Toggle(0)")];
        page("list", &[found(), Msg::Go(open)], &nothing);
        let some = [nothing.as_slice(), &[("show", "Show"), ("throw", "Throw")]].concat();
        page("list with something chosen", &[found(), Msg::Go(open), Msg::Toggle(0)], &some);
    }
    let gone = Thrown { name: "x".into(), path: report().films[1].path.clone(), room: 9 * GB };
    let thrown = [found(), Msg::Go(Page::Films), told(Told::Thrown(vec![gone], vec![]))];
    let undo = [("back", "Go(Home)"), ("undo", "Undo"), ("all", "All"), ("list", "Toggle(0)")];
    page("after something went", &thrown, &undo);
    // This one has to be held; the table is pressed for as long as each needs.
    let trash = [("back", "Go(Home)"), ("show trash", "ShowTrash"), ("empty", "Empty")];
    page("trash", &[found(), Msg::Go(Page::Trash)], &trash);
}

#[test]
fn every_page_in_pictures() {
    for look in every_way() {
        let way = &look.name;
        let new = || {
            let mut play = look.open(Space::new(Box::new(Fake::default())));
            play.tell(told(Told::Report(Some(Box::new(report())))));
            play
        };
        let mut play = look.open(Space::new(Box::new(Fake::default())));
        play.tell(told(Told::Seen(Seen::Files(48_211))));
        play.keep(&format!("space-0-looking-{way}"));
        let mut play = new();
        play.tell(told(Told::Points(2)));
        play.keep(&format!("space-1-home-{way}"));
        for (n, page) in [Page::Films, Page::Still, Page::Copies, Page::Left, Page::Trash].into_iter().enumerate() {
            play.tell(Msg::Go(page));
            if page != Page::Trash {
                play.tell(Msg::Toggle(0));
            }
            play.keep(&format!("space-{}-{page:?}-{way}", n + 2).to_lowercase());
        }
        let mut play = new();
        play.tell(Msg::Go(Page::Films));
        play.tell(Msg::Toggle(1));
        play.tell(Msg::Throw);
        let gone = Thrown { name: "x".into(), path: report().films[1].path.clone(), room: 9 * GB };
        play.tell(told(Told::Thrown(vec![gone], vec![("düğün.mov".into(), Why::Changed)])));
        play.keep(&format!("space-7-thrown-{way}"));
    }
}
