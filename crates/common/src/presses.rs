//! For the tests of the programs: presses everything on a page, by mouse and by key, and looks at what
//! the program is told. A picture shows that a button is there, not that it does something.

use crate::testing::{Play, SMALLEST};
use hale_ui::{
    App, Code, Cx, Env, Event, Key, Lang, Mood, Node,
    headless::{Reach, Reached},
};
use std::{cell::RefCell, rc::Rc};

/// What the program was told, once it does not listen any more.
type Heard = Rc<RefCell<Option<Vec<String>>>>;

/// A program that is brought to a page and then only writes down what it is told, so that the page stays.
pub struct Deaf<A: App> {
    app: A,
    say: fn(&A::Msg) -> String,
    heard: Heard,
}

impl<A: App> App for Deaf<A> {
    type Msg = A::Msg;

    fn view(&self, env: &Env) -> Node<A::Msg> {
        self.app.view(env)
    }

    fn update(&mut self, msg: A::Msg, cx: &mut Cx<A::Msg>) {
        match &mut *self.heard.borrow_mut() {
            Some(all) => all.push((self.say)(&msg)),
            None => self.app.update(msg, cx),
        }
    }

    fn start(&mut self, cx: &mut Cx<A::Msg>) {
        self.app.start(cx);
    }

    fn key(&mut self, key: &Key, cx: &mut Cx<A::Msg>) {
        self.app.key(key, cx);
    }
}

/// Everything that can be pressed on a page and what the program has to be told then. For a list it is what
/// its first row says, for a field what one letter does.
pub type Table<'a> = &'a [(&'a str, &'a str)];

/// Opens a page in the usual window in Turkish and in the smallest one in English, and presses everything on
/// it, with the mouse, with Enter and with the space bar. `table` has to name everything there is: a new
/// button without a line in it is a mistake, too. `prepare` brings the program to the page.
#[track_caller]
pub fn presses<A: App>(
    page: &str,
    app: impl Fn() -> A,
    say: fn(&A::Msg) -> String,
    prepare: impl Fn(&mut Play<Deaf<A>>),
    table: Table<'_>,
) {
    for (size, lang) in [((940, 700), Lang::Tr), (SMALLEST, Lang::En)] {
        let heard = Heard::default();
        let deaf = Deaf { app: app(), say, heard: heard.clone() };
        let mut play = Play::new(deaf, size, 1.0, lang, Mood::Night);
        prepare(&mut play);
        play.stage.advance(700.0);
        *heard.borrow_mut() = Some(Vec::new());
        Hand { page: format!("{page}, {lang:?}"), play, heard }.press_all(table, size == SMALLEST);
    }
}

struct Hand<A: App> {
    page: String,
    play: Play<Deaf<A>>,
    heard: Heard,
}

impl<A: App> Hand<A> {
    #[track_caller]
    fn press_all(&mut self, table: Table<'_>, small: bool) {
        let all: Vec<Reach> = self.play.stage.reach().into_iter().filter(|r| r.kind != Reached::Scroll).collect();
        for (id, _) in table {
            // Links that the foot of a small window has no room for are left out there.
            let there = all.iter().any(|r| r.id == (*id).into());
            assert!(there || small, "{}: {id:?} is not on the page or cannot be pressed", self.page);
        }
        let main = all.iter().rfind(|r| matches!(r.kind, Reached::Press { main: true, hold: 0.0 }));
        if let (Some(main), None) = (main, self.play.stage.focus()) {
            self.play.stage.press(Code::Enter);
            self.told(main, table, "Enter on the page");
        }
        for r in &all {
            match r.kind {
                Reached::Press { hold, .. } => {
                    let (x, y) = self.see(r, 0.5);
                    self.play.stage.event(Event::Move { screen: 0, x, y });
                    self.play.stage.event(Event::Button(true));
                    self.play.stage.advance(f64::from(hold) + 100.0);
                    self.play.stage.event(Event::Button(false));
                    self.told(r, table, "the mouse");
                    for code in [Code::Enter, Code::Space] {
                        self.walk_to(r);
                        self.play.stage.hold(code);
                        self.play.stage.advance(f64::from(hold) + 100.0);
                        self.play.stage.release(code);
                        self.told(r, table, "a key");
                    }
                }
                Reached::List { rows, high } => {
                    let [.., h] = r.seen;
                    let (x, y) = self.see(r, high / 2.0 / h);
                    self.play.stage.click_at(x, y);
                    let first = self.told(r, table, "the mouse");
                    self.walk_to(r);
                    self.play.stage.press(Code::Home);
                    self.play.stage.press(Code::Space);
                    // A list that follows the cursor tells at once, and once more for the space bar.
                    assert_eq!(self.take().last(), Some(&first), "{}: the first row by key", self.page);
                    self.play.stage.press(Code::End);
                    self.play.stage.press(Code::Space);
                    assert!(!self.take().is_empty(), "{}: the last of {rows} rows by key", self.page);
                }
                Reached::Field => {
                    let (x, y) = self.see(r, 0.5);
                    self.play.stage.click_at(x, y);
                    self.play.stage.press(Code::Char('a'));
                    self.told(r, table, "a letter");
                    self.walk_to(r);
                    self.play.stage.press(Code::Char('b'));
                    self.told(r, table, "a letter");
                }
                Reached::Scroll => {}
            }
        }
    }

    /// Brings something into view and says where to press it.
    #[track_caller]
    fn see(&mut self, r: &Reach, part: f32) -> (f32, f32) {
        if r.seen[2] < 8.0 || r.seen[3] < 20.0 {
            self.walk_to(r);
        }
        let now = self.play.stage.reach().into_iter().find(|n| n.id == r.id);
        let [x, y, w, h] = now.expect("it was there").seen;
        assert!(w >= 8.0 && h >= 8.0, "{}: {r:?} cannot be brought into view", self.page);
        (x + w / 2.0, y + h * part)
    }

    /// Goes there with Tab, as somebody without a mouse does.
    #[track_caller]
    fn walk_to(&mut self, r: &Reach) {
        for _ in 0..500 {
            if self.play.stage.focus() == Some(r.id) {
                return;
            }
            self.play.stage.press(Code::Tab);
        }
        panic!("{}: Tab does not come to {r:?}", self.page);
    }

    fn take(&self) -> Vec<String> {
        self.heard.borrow_mut().as_mut().map(std::mem::take).unwrap_or_default()
    }

    /// Exactly one thing was told, and it is what the table says.
    #[track_caller]
    fn told(&self, r: &Reach, table: Table<'_>, by: &str) -> String {
        let mut all = self.take();
        let (page, line) = (&self.page, table.iter().find(|(id, _)| r.id == (*id).into()));
        let Some((id, want)) = line else { panic!("{page}: something says {all:?} and is not in the table") };
        let right = match r.kind {
            Reached::Field => all.len() == 1 && all[0].starts_with(want),
            _ => all == [*want],
        };
        assert!(right, "{page}: {id:?} by {by} has to say {want:?}, not {all:?}");
        all.remove(0)
    }
}
