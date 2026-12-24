//! For the tests of the programs: a window on a made-up screen, and a bus nobody else is on.

use crate::{follow::Following, looks::Looks};
use hale_ui::{
    App, Lang, Mood, Options,
    headless::{Reached, Stage},
};
use std::{
    fs,
    io::{BufRead, BufReader},
    path::PathBuf,
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

/// A window on a made-up screen.
pub struct Play<A: App> {
    /// The screen.
    pub stage: Stage<A>,
}

/// The smallest window in which every page works.
pub const SMALLEST: (u32, u32) = (600, 460);

/// Designs of people, as `hale-design` writes them: a light one with a grey accent, a violet and a brown one.
pub const DESIGNS: [(&str, Mood, &str); 3] = [
    ("paper", Mood::Day, include_str!("../tests/looks/paper.json")),
    ("sunset", Mood::Night, include_str!("../tests/looks/sunset.json")),
    ("record", Mood::Night, include_str!("../tests/looks/record.json")),
];

/// One of the ways every page is looked at in.
pub struct Way {
    /// What its pictures are called.
    pub name: String,
    size: (u32, u32),
    scale: f32,
    lang: Lang,
    mood: Mood,
    /// The design of the person, empty for Hale's own.
    design: String,
    /// In letters that are all as wide as an m.
    mono: bool,
}

impl Way {
    /// Opens a program in it.
    pub fn open<A: App>(&self, app: A) -> Play<A> {
        let mut play = Play::new(app, self.size, self.scale, self.lang, self.mood);
        if !self.design.is_empty() {
            play.stage.follow(&self.design, SMALLEST);
        }
        if self.mono {
            play.stage.follow_mono();
        }
        play
    }
}

/// The sizes, languages, moods and designs every page is looked at in.
pub fn every_way() -> Vec<Way> {
    let hale = [
        ("tr-night", (940, 700), 1.0, Lang::Tr, Mood::Night),
        ("tr-day", (940, 700), 1.0, Lang::Tr, Mood::Day),
        ("en-night", (940, 700), 1.0, Lang::En, Mood::Night),
        ("en-day", (940, 700), 1.0, Lang::En, Mood::Day),
        ("tr-small", SMALLEST, 1.0, Lang::Tr, Mood::Night),
        ("en-small", SMALLEST, 1.0, Lang::En, Mood::Day),
        ("tr-large", (2400, 1500), 1.25, Lang::Tr, Mood::Day),
    ];
    let mut all: Vec<Way> = hale
        .into_iter()
        .map(|(name, size, scale, lang, mood)| Way {
            name: name.into(),
            size,
            scale,
            lang,
            mood,
            design: String::new(),
            mono: false,
        })
        .collect();
    for (name, mood, design) in DESIGNS {
        let way =
            |name: String, lang, design| Way { name, size: (940, 700), scale: 1.0, lang, mood, design, mono: false };
        all.push(way(format!("tr-{name}"), Lang::Tr, design.into()));
        // With letters as large as they go in this window.
        let grown = design.replace("\"scale\": 1,", "\"scale\": 2,");
        assert_ne!(grown, design);
        all.push(way(format!("en-{name}-grown"), Lang::En, grown));
    }
    for (name, lang, size) in [
        ("tr-mono", Lang::Tr, (940, 700)),
        ("en-mono", Lang::En, (940, 700)),
        ("tr-mono-small", Lang::Tr, SMALLEST),
        ("en-mono-small", Lang::En, SMALLEST),
    ] {
        let (design, mood) = (DESIGNS[2].2.into(), Mood::Night);
        all.push(Way { name: name.into(), size, scale: 1.0, lang, mood, design, mono: true });
    }
    all
}

/// An open window has to follow the desktop from night to day and back, the last of quick changes included.
/// `prepare` brings the program where it has to hear of it.
#[track_caller]
pub fn follows_the_desktop<A: App<Msg: Send>>(
    app: A,
    say: fn(Looks) -> A::Msg,
    prepare: impl FnOnce(&mut Play<Following<A>>),
) {
    let place = Place::new(&format!("looks-{}", std::any::type_name::<A>().replace("::", "-")));
    let turn = |scheme: &str| {
        let new = place.write("kdeglobals.new", format!("[General]\nColorScheme={scheme}\n"));
        fs::rename(new, place.at("kdeglobals")).unwrap();
    };
    turn("HaleGece");
    let app = Following::new(app, say, vec![place.at("kdeglobals")]);
    let mut play = Play::new(app, (940, 700), 1.0, Lang::Tr, Mood::Night);
    prepare(&mut play);
    let is = |play: &Play<Following<A>>, mood: Mood| {
        let p = mood.palette().panel;
        play.stage.pixels()[0] == u32::from_be_bytes([255, p.r, p.g, p.b])
    };
    assert!(is(&play, Mood::Night));
    for (schemes, mood) in [
        (["HaleGunduz"].as_slice(), Mood::Day),
        (&["HaleGece"], Mood::Night),
        (&["HaleGunduz", "HaleGece", "HaleGunduz"], Mood::Day),
    ] {
        schemes.iter().for_each(|s| turn(s));
        let end = Instant::now() + Duration::from_secs(5);
        while !is(&play, mood) && Instant::now() < end {
            thread::sleep(Duration::from_millis(20));
            play.stage.advance(20.0);
        }
        assert!(is(&play, mood), "the window did not turn to {mood:?}");
    }
}

impl<A: App> Play<A> {
    /// Opens a program.
    pub fn new(app: A, size: (u32, u32), scale: f32, lang: Lang, mood: Mood) -> Self {
        let mut stage = Stage::new(app, size.0, size.1, scale, Options { lang, mood, still: false });
        stage.advance(500.0);
        Play { stage }
    }

    /// In the usual size, in Turkish, by night.
    pub fn usual(app: A) -> Self {
        Self::new(app, (940, 700), 1.0, Lang::Tr, Mood::Night)
    }

    /// Something is said to the program.
    pub fn tell(&mut self, msg: A::Msg) {
        self.stage.engine().send(msg);
        self.stage.advance(700.0);
    }

    /// Presses something.
    #[track_caller]
    pub fn press(&mut self, id: &str) {
        assert!(self.stage.click(id), "{id:?} cannot be pressed: {:#?}", self.stage.words());
        self.stage.advance(400.0);
    }

    /// Keeps the picture when `HALE_APPS_OUT` says where. No word on it may break inside; a path and a long
    /// name from outside have no better place. And an apostrophe is a printed one, not the straight one of the keys.
    #[track_caller]
    pub fn keep(&self, name: &str) {
        let outside = |w: &str| w.contains('/') || w.chars().count() > 24;
        let broken = self.stage.broken().iter().find(|t| !t.split_whitespace().any(outside));
        assert_eq!(broken, None, "a word breaks in {name}");
        let straight = self.stage.words().iter().find(|w| w.contains('\''));
        assert_eq!(straight, None, "a straight apostrophe in {name}");
        if let Ok(dir) = std::env::var("HALE_APPS_OUT") {
            self.stage.save(format!("{dir}/{name}.png")).unwrap();
        }
    }

    /// Everything on the page can be seen without scrolling.
    #[track_caller]
    pub fn fits(&self, name: &str) {
        self.keep(name);
        let scrolls = self.stage.reach().iter().any(|r| r.kind == Reached::Scroll);
        assert!(!scrolls, "{name} is higher than the window");
    }

    /// Whether a text is on the page, with ordinary spaces instead of those that hold a number and its
    /// unit together.
    pub fn has(&self, text: &str) -> bool {
        self.stage.words().iter().any(|w| w.replace('\u{a0}', " ").contains(text))
    }

    /// A text has to be there.
    #[track_caller]
    pub fn shows(&self, text: &str) {
        assert!(self.has(text), "{text:?} is not among {:#?}", self.stage.words());
    }

    /// A text must not be there.
    #[track_caller]
    pub fn hides(&self, text: &str) {
        assert!(!self.has(text), "{text:?} is among {:#?}", self.stage.words());
    }

    /// Nothing moves, and nothing wants to.
    #[track_caller]
    pub fn rests(&mut self) {
        self.stage.advance(10_000.0);
        assert!(self.stage.engine().wake_at().is_infinite(), "the window wakes for nothing");
    }
}

/// A folder of its own that is gone afterwards.
pub struct Place(pub PathBuf);

impl Place {
    /// An empty folder.
    pub fn new(name: &str) -> Self {
        let dir = std::env::temp_dir().join(format!("hale-apps-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        Self(dir)
    }

    /// Something below it.
    pub fn at(&self, path: &str) -> PathBuf {
        self.0.join(path)
    }

    /// Writes a file and the folders above it.
    pub fn write(&self, path: &str, content: impl AsRef<[u8]>) -> PathBuf {
        let path = self.at(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// A bus nobody else is on.
pub struct Daemon {
    process: Child,
    folder: Place,
    /// Where to reach it.
    pub address: String,
}

impl Daemon {
    /// Starts it.
    pub fn start(name: &str) -> Self {
        let folder = Place::new(&format!("bus-{name}"));
        let rules = format!(
            "<!DOCTYPE busconfig PUBLIC \"-//freedesktop//DTD D-Bus Bus Configuration 1.0//EN\" \
             \"http://www.freedesktop.org/standards/dbus/1.0/busconfig.dtd\"><busconfig>\
             <listen>unix:path={}/bus</listen><policy context=\"default\"><allow send_destination=\"*\" \
             eavesdrop=\"true\"/><allow eavesdrop=\"true\"/><allow own=\"*\"/></policy></busconfig>",
            folder.0.display()
        );
        let config = folder.write("bus.conf", rules);
        let mut process = Command::new("dbus-daemon")
            .arg(format!("--config-file={}", config.display()))
            .args(["--nofork", "--print-address=1"])
            .stdout(Stdio::piped())
            .spawn()
            .expect("dbus-daemon is needed for this test");
        let mut address = String::new();
        BufReader::new(process.stdout.as_mut().unwrap()).read_line(&mut address).unwrap();
        Self { process, folder, address: address.trim().to_owned() }
    }

    /// The folder it lives in.
    pub fn folder(&self) -> &Place {
        &self.folder
    }
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = (self.process.kill(), self.process.wait());
    }
}
