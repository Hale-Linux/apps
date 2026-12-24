//! The pages, with a made-up computer behind them.

use hale_apps_common::testing::{Play, every_way, follows_the_desktop};
use hale_backup::{
    app::{Backup, Msg, Page},
    content::Content,
    disks::{Cover, Disk},
    restore::{self, From},
    run::{End, Outcome, Progress, Why},
    state::{Last, State},
    store::{About, Entries, Entry, Kept},
    work::{Ask, Backend, Tell, To, Told},
};
use hale_ui::{Lang, Secret};
use std::{cell::RefCell, path::PathBuf, rc::Rc, sync::Arc};

const NOW: i64 = 1_790_000_000_000;
const DAY: i64 = 86_400_000;
const GB: u64 = 1_000_000_000;

#[derive(Clone, Default)]
struct Fake(Rc<RefCell<Vec<Ask>>>);

impl Backend for Fake {
    fn begin(&mut self, _: Tell, _: Lang) {}
    fn ask(&mut self, ask: Ask) {
        self.0.borrow_mut().push(ask);
    }
    fn now(&self) -> i64 {
        NOW
    }
}

impl Fake {
    #[track_caller]
    fn last(&self, is: &Ask) {
        assert!(self.0.borrow().last() == Some(is), "something else was asked");
    }

    fn count(&self) -> usize {
        self.0.borrow().len()
    }
}

fn disk(name: &str, cover: Cover) -> Disk {
    Disk {
        object: format!("/{name}"),
        outer: format!("/{name}"),
        drive: "/d".into(),
        name: name.into(),
        size: 1000 * GB,
        mount: Some("/m".into()),
        cover,
        sealed: false,
        uuid: name.into(),
    }
}

fn state() -> State {
    let last = Last { uuid: "Seagate".into(), disk: "Seagate".into(), done: NOW - 3 * DAY, files: 48_211 };
    State { stores: vec!["1".into()], last: Some(last), ..State::default() }
}

fn entry(size: u64, days: i64) -> Entry {
    Entry {
        stored: "x".into(),
        size,
        modified: (NOW - days * DAY) * 1_000_000,
        mode: 0o644,
        kept: Kept::File("0".repeat(64)),
    }
}

fn content() -> Content {
    let all = |v: &[(&str, u64, i64)]| v.iter().map(|(p, s, d)| (PathBuf::from(p), entry(*s, *d))).collect::<Entries>();
    let about = About {
        format: 1,
        id: "1".into(),
        name: "ada · dizüstü".into(),
        files: "F".into(),
        older: "O".into(),
        done: NOW - 3 * DAY,
    };
    Content {
        mount: "/m".into(),
        base: "b".into(),
        about,
        now: all(&[
            ("Belgeler/tez.odt", 4_200_000, 4),
            ("Belgeler/Faturalar/ocak.pdf", 220_000, 90),
            ("Resimler/2024/a.jpg", 5_400_000, 400),
            ("Videolar/düğün.mov", 7 * GB, 900),
            ("notlar.txt", 1200, 12),
        ]),
        days: vec![
            (
                "2026-09-10 21.14.05".into(),
                all(&[("Belgeler/tez.odt", 4_100_000, 12), ("Belgeler/eski liste.ods", 40_000, 200)]),
            ),
            ("2026-08-01 20.02.11".into(), all(&[("Belgeler/tez.odt", 3_000_000, 60)])),
        ],
    }
}

fn told(t: Told) -> Msg {
    Msg::Told(Box::new(t))
}

fn out(end: End) -> Outcome {
    Outcome { end, copied: 182, bytes: 3 * GB, files: 48_300, skipped: vec![], retired: 4, dropped: 0 }
}

fn fill(play: &mut Play<Backup>, state: State, disks: Vec<Disk>) {
    play.tell(told(Told::State(state)));
    play.tell(told(Told::Disks(disks)));
}

fn open(disks: Vec<Disk>) -> (Play<Backup>, Fake) {
    let fake = Fake::default();
    let mut play = Play::usual(Backup::new(Box::new(fake.clone())));
    fill(&mut play, state(), disks);
    (play, fake)
}

#[test]
fn one_button_makes_a_backup() {
    let d = disk("Seagate", Cover::Open);
    let (mut play, fake) = open(vec![d.clone()]);
    play.shows("Son yedek 3 gün önce.");
    play.press("start");
    fake.last(&Ask::Start(d));
    let n = fake.count();
    play.tell(Msg::Start);
    play.tell(Msg::Eject);
    assert_eq!(fake.count(), n, "one thing at a time");
    play.tell(told(Told::Progress(Progress::Copying(GB, 3 * GB))));
    play.shows("1 GB / 3 GB");
    play.press("stop");
    fake.last(&Ask::Stop);
    play.tell(told(Told::Backed(out(End::Stopped))));
    play.shows("Yedek yarıda durduruldu.");
    play.tell(told(Told::Backed(out(End::Done))));
    play.shows("Yedeğin tamam.");
    play.rests();
}

#[test]
fn without_a_disk_there_is_nothing_to_press() {
    let (mut play, fake) = open(vec![]);
    play.shows("Yenilemek için “Seagate” adlı diski tak.");
    let n = fake.count();
    play.tell(Msg::Start);
    play.tell(Msg::Look);
    assert_eq!(fake.count(), n);
    play.rests();
}

#[test]
fn the_known_disk_is_taken_first() {
    let known = disk("Seagate", Cover::Open);
    let (mut play, fake) = open(vec![disk("Telefon", Cover::Open), known.clone()]);
    play.tell(Msg::Start);
    fake.last(&Ask::Start(known));
}

#[test]
fn a_disk_is_only_erased_with_two_equal_passwords() {
    let d = disk("Boş", Cover::Open);
    let (mut play, fake) = open(vec![d.clone()]);
    play.tell(Msg::Go(Page::Prepare));
    play.shows("“Boş” diskindeki (1 TB) her şey silinir.");
    let n = fake.count();
    let p = |s: &str| Secret::new(s.into());
    for (a, b) in [("", ""), ("kısa", "kısa"), ("uzun parola", "uzun parole")] {
        play.tell(Msg::Password(p(a)));
        play.tell(Msg::Again(p(b)));
        play.tell(Msg::Prepare);
        assert_eq!(fake.count(), n, "{a:?} {b:?}");
    }
    play.tell(Msg::Again(p("uzun parola")));
    play.stage.click("prepare");
    play.stage.advance(500.0);
    assert_eq!(fake.count(), n, "a click is not enough");
    // The disk is pulled out: the page about it goes with it.
    play.tell(told(Told::Disks(vec![])));
    play.tell(Msg::Prepare);
    assert_eq!(fake.count(), n);
    play.tell(told(Told::Disks(vec![d.clone()])));
    play.tell(Msg::Go(Page::Prepare));
    play.tell(Msg::Password(p("uzun parola")));
    play.tell(Msg::Again(p("uzun parola")));
    play.tell(Msg::Prepare);
    fake.last(&Ask::Prepare(d, p("uzun parola")));
}

#[test]
fn one_file_and_one_old_version_can_come_back() {
    let (mut play, fake) = open(vec![disk("Seagate", Cover::Open)]);
    play.press("look");
    play.tell(told(Told::Content(Arc::new(content()))));
    play.shows("Belgeler/");
    play.tell(Msg::Enter(0));
    play.shows("Sonradan silinmiş");
    play.tell(Msg::Enter(1));
    play.shows("Yedekteki son hâli");
    play.shows("10.09.2026 21:14 öncesi");
    play.tell(Msg::Version(1));
    play.press("restore");
    let want = vec![(PathBuf::from("Belgeler/tez.odt"), entry(4_100_000, 12), From::Day("2026-09-10 21.14.05".into()))];
    fake.last(&Ask::Restore("/m".into(), "b".into(), want, To::Home));
    let back = vec![PathBuf::from("Belgeler/tez (yedekten 2026-09-21).odt")];
    let o = restore::Outcome { end: restore::End::Done, back, same: 0, beside: 1, failed: vec![] };
    play.tell(told(Told::Restored(o, "/home/ada".into())));
    play.shows("1 dosya geri geldi.");
    play.press("show");
    fake.last(&Ask::Show("/home/ada/Belgeler".into()));
}

#[test]
fn a_locked_disk_asks_for_its_password_first() {
    let d = disk("Seagate", Cover::Locked);
    let (mut play, fake) = open(vec![d.clone()]);
    play.press("start");
    play.shows("“Seagate” kilitli.");
    play.tell(Msg::Password(Secret::new("x".into())));
    play.tell(Msg::Unlock);
    fake.last(&Ask::Unlock(d, Secret::new("x".into())));
    play.tell(told(Told::Unlocked(Err(hale_ui::t("Parola doğru değil.", "Wrong.")))));
    play.shows("Parola doğru değil.");
}

/// The desktop turns to day and night while the window is open, also while a backup runs.
#[test]
fn it_follows_night_and_day() {
    follows_the_desktop(Backup::new(Box::new(Fake::default())), Msg::Looks, |play| {
        play.tell(told(Told::State(state())));
        play.tell(told(Told::Disks(vec![disk("Seagate", Cover::Open)])));
        play.tell(Msg::Start);
        play.tell(told(Told::Progress(Progress::Copying(GB, 3 * GB))));
        play.shows("1 GB / 3 GB");
    });
}

#[test]
fn every_page_in_pictures() {
    for look in every_way() {
        let way = &look.name;
        let new = |state: State, disks: Vec<Disk>| {
            let mut play = look.open(Backup::new(Box::new(Fake::default())));
            fill(&mut play, state, disks);
            play
        };
        let seagate = || disk("Seagate", Cover::Open);
        new(State::default(), vec![]).keep(&format!("backup-0-first-{way}"));
        new(state(), vec![]).keep(&format!("backup-1-noplug-{way}"));
        new(state(), vec![seagate(), disk("FOTO", Cover::Locked)]).keep(&format!("backup-2-disks-{way}"));
        let mut play = new(state(), vec![seagate()]);
        play.keep(&format!("backup-3-ready-{way}"));
        play.tell(Msg::Start);
        play.tell(told(Told::Progress(Progress::Copying(GB, 3 * GB))));
        play.keep(&format!("backup-4-working-{way}"));
        play.tell(told(Told::Backed(out(End::Done))));
        play.keep(&format!("backup-5-done-{way}"));
        let mut some = out(End::Done);
        some.skipped =
            vec![("Videolar/ham çekim.mov".into(), Why::TooLarge), ("Belgeler/kayıt.db".into(), Why::Changing)];
        play.tell(told(Told::Backed(some)));
        play.keep(&format!("backup-6-missing-{way}"));
        play.tell(Msg::Go(Page::Skipped));
        play.keep(&format!("backup-7-skipped-{way}"));
        play.tell(told(Told::Backed(out(End::Full(12 * GB)))));
        play.tell(Msg::Go(Page::Settings));
        play.keep(&format!("backup-8-options-{way}"));
        play.tell(Msg::Go(Page::Prepare));
        play.tell(Msg::Password(Secret::new("uzun parola".into())));
        play.tell(Msg::Again(Secret::new("uzun par".into())));
        play.keep(&format!("backup-9-prepare-{way}"));
        play.tell(told(Told::Content(Arc::new(content()))));
        play.keep(&format!("backup-a-root-{way}"));
        play.tell(Msg::Go(Page::Folder("Belgeler".into())));
        play.keep(&format!("backup-b-folder-{way}"));
        play.tell(Msg::Go(Page::File("Belgeler/tez.odt".into())));
        play.keep(&format!("backup-c-file-{way}"));
        let mut play = new(state(), vec![disk("Seagate", Cover::Locked)]);
        play.tell(Msg::Start);
        play.keep(&format!("backup-d-unlock-{way}"));
        let mut play = new(state(), vec![seagate()]);
        play.tell(Msg::Start);
        play.tell(told(Told::Backed(out(End::Full(12 * GB)))));
        play.keep(&format!("backup-e-full-{way}"));
    }
}
