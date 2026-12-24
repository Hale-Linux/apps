//! Night and day, and whether anything may move, while a window is open. KDE replaces its settings when
//! they change; the kernel tells that (inotify), nobody asks again and again.

use crate::looks::Looks;
use hale_ui::{App, Cx, Env, Key, Node};
use rustix::{
    event::{PollFd, PollFlags, Timespec, poll},
    fs::inotify::{self, CreateFlags, WatchFlags as W},
    io::Errno,
};
use std::{
    ffi::OsString,
    mem::MaybeUninit,
    os::{fd::OwnedFd, unix::ffi::OsStringExt},
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

/// One change of the look is several writes. They have ended when it was quiet for so long.
const QUIET: Duration = Duration::from_millis(80);
/// But nobody waits longer than this for the quiet.
const LONGEST: Duration = Duration::from_millis(600);

/// A program that hears of every new look of the desktop.
pub struct Following<A: App> {
    app: A,
    say: fn(Looks) -> A::Msg,
    files: Vec<PathBuf>,
    looks: Looks,
}

impl<A: App> Following<A> {
    /// `files` are settings of KDE, the strongest first; `say` makes the message for the program, which
    /// answers it with [`Looks::apply`].
    pub fn new(app: A, say: fn(Looks) -> A::Msg, files: Vec<PathBuf>) -> Self {
        let looks = Looks::of(&files);
        Self { app, say, files, looks }
    }

    /// The look to begin with.
    pub fn looks(&self) -> Looks {
        self.looks
    }
}

impl<A: App<Msg: Send>> App for Following<A> {
    type Msg = A::Msg;

    fn view(&self, env: &Env) -> Node<A::Msg> {
        self.app.view(env)
    }

    fn update(&mut self, msg: A::Msg, cx: &mut Cx<A::Msg>) {
        self.app.update(msg, cx);
    }

    fn start(&mut self, cx: &mut Cx<A::Msg>) {
        self.app.start(cx);
        let (to, say, files, looks) = (cx.sender(), self.say, self.files.clone(), self.looks);
        // Without it the window keeps the look it began with.
        let _ =
            thread::Builder::new().name("looks".into()).spawn(move || follow(&files, looks, |new| to.send(say(new))));
    }

    fn shown(&mut self, cx: &mut Cx<A::Msg>) {
        self.app.shown(cx);
    }

    fn key(&mut self, key: &Key, cx: &mut Cx<A::Msg>) {
        self.app.key(key, cx);
    }
}

/// Tells every look that differs from the one before, for as long as the kernel can be listened to.
fn follow(files: &[PathBuf], mut last: Looks, tell: impl Fn(Looks)) {
    let Some(ear) = Ear::new(files) else { return };
    loop {
        // First listen, then read: what changes in between is heard, and read in the next round.
        ear.listen();
        let new = Looks::of(files);
        if new != last {
            last = new;
            tell(new);
        }
        loop {
            match ear.heard(None) {
                Ok(true) => break,
                Ok(false) => {}
                Err(_) => return,
            }
        }
        let end = Instant::now() + LONGEST;
        while Instant::now() < end && ear.heard(Some(QUIET)) == Ok(true) {}
    }
}

/// Listens to the folders of some files: a file that is replaced would be lost, its folder stays.
struct Ear<'a> {
    fd: OwnedFd,
    files: &'a [PathBuf],
}

impl<'a> Ear<'a> {
    fn new(files: &'a [PathBuf]) -> Option<Self> {
        let fd = inotify::init(CreateFlags::CLOEXEC | CreateFlags::NONBLOCK).ok()?;
        Some(Self { fd, files })
    }

    /// Listens to the folder of every file, or as long as that is missing, to the nearest above it.
    /// A folder that is listened to already is not taken twice by the kernel.
    fn listen(&self) {
        let flags = W::CREATE
            | W::CLOSE_WRITE
            | W::MOVED_TO
            | W::MOVED_FROM
            | W::DELETE
            | W::DELETE_SELF
            | W::MOVE_SELF
            | W::ONLYDIR;
        for file in self.files {
            let near = || file.ancestors().skip(1).find(|p| p.is_dir());
            // Between looking and listening the next folder can be made.
            for _ in 0..8 {
                let Some(folder) = near() else { break };
                if inotify::add_watch(&self.fd, folder, flags).is_ok() && near() == Some(folder) {
                    break;
                }
            }
        }
    }

    /// Waits until something happens, and says whether it may concern the files. Many programs keep
    /// their settings in the same folder.
    fn heard(&self, limit: Option<Duration>) -> Result<bool, Errno> {
        let limit = limit.map(|d| Timespec { tv_sec: 0, tv_nsec: d.subsec_nanos().into() });
        match poll(&mut [PollFd::new(&self.fd, PollFlags::IN)], limit.as_ref()) {
            Ok(0) | Err(Errno::INTR) => return Ok(false),
            Ok(_) => {}
            Err(e) => return Err(e),
        }
        let mut room = [MaybeUninit::uninit(); 4096];
        let mut events = inotify::Reader::new(&self.fd, &mut room);
        let mut ours = false;
        loop {
            match events.next() {
                // Without a name it is about the folder itself, or too much happened at once.
                Ok(e) => ours |= e.file_name().is_none_or(|n| self.names(n.to_bytes())),
                Err(Errno::INTR) => {}
                Err(Errno::AGAIN) => return Ok(ours),
                Err(e) => return Err(e),
            }
        }
    }

    /// Whether this is the name of one of the files, or of a folder on the way to it.
    fn names(&self, name: &[u8]) -> bool {
        let name = OsString::from_vec(name.to_vec());
        self.files.iter().flat_map(|f| f.components()).any(|c| Path::new(&c) == Path::new(&name))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hale_ui::Mood;
    use std::{
        fs,
        sync::mpsc::{Receiver, RecvTimeoutError, channel},
    };

    const DAY: &str = "[General]\nColorScheme=HaleGunduz\n";
    const NIGHT: &str = "[General]\nColorScheme=HaleGece\n";

    struct Home(PathBuf);

    impl Home {
        fn new(name: &str) -> Self {
            let path = std::env::temp_dir().join(format!("hale-apps-follow-{name}-{}", std::process::id()));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).unwrap();
            Self(path)
        }

        /// Replaces a file in one step, as KDE does.
        fn put(&self, name: &str, text: &str) {
            let file = self.0.join(name);
            fs::write(file.with_extension("new"), text).unwrap();
            fs::rename(file.with_extension("new"), file).unwrap();
        }

        fn follow(&self) -> Receiver<Looks> {
            let files = vec![self.0.join("config/kdeglobals"), self.0.join("config/kdedefaults/kdeglobals")];
            let (to, from) = channel();
            let first = Looks::of(&files);
            thread::spawn(move || follow(&files, first, |l| to.send(l).unwrap_or_default()));
            from
        }
    }

    impl Drop for Home {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The look that stays in the end.
    #[track_caller]
    fn settles(from: &Receiver<Looks>, mood: Mood, still: bool) {
        let mut last = from.recv_timeout(Duration::from_secs(5)).expect("nothing was told");
        while let Ok(next) = from.recv_timeout(Duration::from_millis(700)) {
            last = next;
        }
        assert_eq!(last, Looks { mood, still });
    }

    #[test]
    fn night_day_and_stillness_are_told_and_nothing_else() {
        let home = Home::new("change");
        fs::create_dir_all(home.0.join("config/kdedefaults")).unwrap();
        home.put("config/kdeglobals", NIGHT);
        let from = home.follow();
        home.put("config/kdeglobals", DAY);
        settles(&from, Mood::Day, false);
        home.put("config/kdeglobals", &format!("{DAY}[KDE]\nAnimationDurationFactor=0\n"));
        settles(&from, Mood::Day, true);
        // The settings of others, and the same ones again.
        home.put("config/otherrc", NIGHT);
        home.put("config/kdeglobals", &format!("{DAY}[KDE]\nAnimationDurationFactor=0\n"));
        assert_eq!(from.recv_timeout(Duration::from_millis(500)), Err(RecvTimeoutError::Timeout));
        // What Plasma keeps of a look counts as soon as the person's own word is gone.
        home.put("config/kdedefaults/kdeglobals", NIGHT);
        home.put("config/kdeglobals", "[Icons]\nTheme=Hale\n");
        settles(&from, Mood::Night, false);
    }

    #[test]
    fn the_last_of_many_quick_changes_wins() {
        let home = Home::new("quick");
        fs::create_dir_all(home.0.join("config")).unwrap();
        home.put("config/kdeglobals", NIGHT);
        let from = home.follow();
        // Longer than anybody waits for the quiet.
        for i in 0..45 {
            home.put("config/kdeglobals", if i % 2 == 0 { DAY } else { NIGHT });
            thread::sleep(Duration::from_millis(20));
        }
        settles(&from, Mood::Day, false);
    }

    #[test]
    fn folders_may_come_later_and_go() {
        let home = Home::new("later");
        let from = home.follow();
        for _ in 0..2 {
            fs::create_dir_all(home.0.join("config/kdedefaults")).unwrap();
            home.put("config/kdedefaults/kdeglobals", DAY);
            settles(&from, Mood::Day, false);
            fs::remove_dir_all(home.0.join("config")).unwrap();
            settles(&from, Mood::Night, false);
        }
    }
}
