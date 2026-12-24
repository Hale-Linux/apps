//! What every page has: a sentence, what there is to know about it, the content, and the foot with
//! the buttons. Words, lines and buttons of a page begin and end at the same two edges; only the ground of a
//! row reaches beyond them.

use hale_ui::{Action, Color, Face, Id, Link, REACH, ROUNDED, Words, prelude::*, pressable};

/// Text never gets wider than this: longer lines are hard to read.
pub const READABLE: f32 = 640.0;
/// The content never gets wider than this. In a larger window it stands in the middle.
const WIDEST: f32 = 820.0;

/// The content of a page.
pub enum Body<M> {
    /// It scrolls when it is higher than its place.
    Flows(Node<M>),
    /// It takes the place that is left, and scrolls by itself if it wants to.
    Fills(Node<M>),
}

/// A page of a program.
pub struct Sheet<M> {
    name: &'static str,
    title: Words,
    lead: Words,
    back: Option<Node<M>>,
    body: Body<M>,
    state: RingState,
    word: Words,
    detail: Words,
    right: Vec<Node<M>>,
}

/// The scroll area of the page with this name, for `Cx::to_top`. It is never called like something on the
/// page: a button of the same name could not be pressed.
pub fn page(name: &str) -> Id {
    Id::from(&*format!("page: {name}"))
}

/// A page that begins with this sentence. `name` tells the pages of a program apart, so that each
/// begins at its top.
pub fn sheet<M: Clone + 'static>(name: &'static str, title: impl Into<Words>) -> Sheet<M> {
    Sheet {
        name,
        title: title.into(),
        lead: Words::default(),
        back: None,
        body: Body::Flows(space()),
        state: RingState::Idle,
        word: Words::default(),
        detail: Words::default(),
        right: Vec::new(),
    }
}

impl<M: Clone + 'static> Sheet<M> {
    /// What there is to know about it.
    pub fn lead(mut self, words: impl Into<Words>) -> Self {
        self.lead = words.into();
        self
    }

    /// A way back, above the sentence.
    pub fn back(mut self, words: impl Into<Words>, msg: M) -> Self {
        self.back = Some(link(words, msg).id("back").size(15.0).icon(Icon::Left).node().shift(-6.0, 0.0));
        self
    }

    /// Parts one below the other.
    pub fn parts(mut self, parts: impl IntoIterator<Item = Node<M>>) -> Self {
        self.body = Body::Flows(column(parts).gap(28.0).width(FILL));
        self
    }

    /// Something that takes all the place there is, such as a long list.
    pub fn fills(mut self, node: impl Into<Node<M>>) -> Self {
        self.body = Body::Fills(node.into());
        self
    }

    /// What the ring in the foot tells; without a word of its own it has the usual one. While nothing happens
    /// there is no ring, and without words nothing at all.
    pub fn state(mut self, state: RingState, word: impl Into<Words>, detail: impl Into<Words>) -> Self {
        (self.state, self.word, self.detail) = (state, word.into(), detail.into());
        self
    }

    /// Buttons, at the right end of the foot; the main one comes last.
    pub fn right(mut self, node: impl Into<Node<M>>) -> Self {
        self.right.push(node.into());
        self
    }

    /// Draws it.
    pub fn draw(self, env: &Env) -> Node<M> {
        let side = (env.width * 0.075).clamp(28.0, 160.0).max((env.width - WIDEST) / 2.0);
        // Above the content, between it and the foot, and below the foot.
        let (top, gap, under) = match env.height {
            h if h < 400.0 => (12.0, 10.0, 12.0),
            h if h < 640.0 => (28.0, 16.0, 24.0),
            _ => (40.0, 20.0, 32.0),
        };
        let mut head = Vec::new();
        head.extend(self.back);
        head.push(title(env, self.title));
        if !self.lead.is_empty() {
            head.push(lead(self.lead));
        }
        let head = column(head).gap(10.0).width(FILL);
        let upper = match self.body {
            Body::Flows(body) => {
                let all = column([head, body]).gap(if env.height < 640.0 { 20.0 } else { 28.0 }).width(FILL);
                scroll(page(self.name), all.pad_each(side, top, side, 24.0))
            }
            Body::Fills(body) => {
                let body = stack([body]).fill();
                column([head, body]).gap(18.0).fill().pad_each(side, top, side, 14.0)
            }
        };
        let mut parts = vec![upper];
        if let Some(foot) = foot(self.state, self.word, self.detail, self.right) {
            parts.push(foot.width(FILL).pad_each(side, gap, side, under));
        }
        column(parts).fill().back(Ink::Panel)
    }
}

/// What is going on at the left, the buttons at the right. Nothing when there is neither.
fn foot<M: Clone + 'static>(state: RingState, word: Words, detail: Words, right: Vec<Node<M>>) -> Option<Node<M>> {
    let quiet = state == RingState::Idle;
    if quiet && word.is_empty() && detail.is_empty() && right.is_empty() {
        return None;
    }
    let mut left = Vec::new();
    if !quiet {
        left.push(ring(state).size(26.0).stroke(2.5).into());
    }
    let word = if word.is_empty() && !quiet { state_word(state) } else { word };
    let words = match (word.is_empty(), detail.is_empty()) {
        (true, true) => None,
        (false, true) => Some(text(word).medium()),
        (true, false) => Some(text(detail).medium()),
        (false, false) => {
            Some(text(word).medium().span("  ", None, None).span(detail, Some(Face::Text), Some(Ink::Text2)))
        }
    };
    left.extend(words.map(|w| w.lines(1).into()));
    let left = row(left).gap(12.0).items(Align::Center).width(FILL);
    let right = row(right).gap(12.0).items(Align::Center);
    Some(stack([row([left, right]).gap(20.0).items(Align::Center).width(FILL).at(Align::Start, Align::Center)]))
}

/// A button in the foot or below something. With a size below 16 it is a small one.
pub fn button<M: Clone + 'static>(words: impl Into<Words>, msg: M) -> Link<M> {
    link(words, msg).framed()
}

/// The main button of a page.
pub fn main_button<M: Clone + 'static>(words: impl Into<Words>, msg: M) -> Action<M> {
    action(words, msg).whole()
}

/// A message. Its bar stands outside, so that its words begin where all the others do.
pub fn news<M: Clone + 'static>(tone: Tone, title: impl Into<Words>, detail: impl Into<Words>) -> Node<M> {
    stack([note(tone, title, detail)]).width(FILL).pad_each(-18.0, 0.0, 0.0, 0.0).max_width(READABLE)
}

/// Lets the grounds of rows reach out to both sides of the words above and below them.
pub fn reaching<M: Clone + 'static>(node: impl Into<Node<M>>) -> Node<M> {
    stack([node.into().width(FILL)]).width(FILL).pad_each(-REACH, 0.0, -REACH, 0.0)
}

/// The one sentence a page begins with.
pub fn title<M: Clone + 'static>(env: &Env, words: impl Into<Words>) -> Node<M> {
    heading(words).size(if env.width < 760.0 { 26.0 } else { 32.0 }).max_width(780.0)
}

/// A quiet paragraph.
pub fn lead<M: Clone + 'static>(words: impl Into<Words>) -> Node<M> {
    text(words).ink(Ink::Text2).max_width(READABLE)
}

/// A small quiet title above a group.
pub fn group<M: Clone + 'static>(words: impl Into<Words>) -> Node<M> {
    text(words).size(14.0).medium().ink(Ink::Text2).node()
}

/// Small print.
pub fn small<M: Clone + 'static>(words: impl Into<Words>) -> Node<M> {
    text(words).size(14.0).ink(Ink::Text2).max_width(READABLE)
}

/// A row that leads somewhere: a name, what there is to know about it, a few words at the right end.
/// Without a message it only tells.
pub fn way<M: Clone + 'static>(
    id: &str,
    icon: Option<Icon>,
    title: impl Into<Words>,
    detail: impl Into<Words>,
    right: impl Into<Words>,
    on: Option<M>,
) -> Node<M> {
    let (title, detail, right) = (title.into(), detail.into(), right.into());
    let leads = on.is_some();
    pressable(id, on, move |look| {
        let mut words = vec![text(title).medium().lines(1).node()];
        if !detail.is_empty() {
            words.push(text(detail).size(14.0).lines(2).ink(Ink::Text2).node());
        }
        let mut all = Vec::new();
        if let Some(i) = icon {
            all.push(hale_ui::icon(i, 24.0, 1.5, Ink::Text2));
        }
        all.push(column(words).gap(2.0).width(FILL));
        if !right.is_empty() {
            all.push(text(right).size(15.0).figures().lines(1).ink(Ink::Text2).node());
        }
        if leads {
            all.push(hale_ui::icon(Icon::Right, 18.0, 1.5, if look.hovered { Ink::Text } else { Ink::Text3 }));
        }
        let back = match (look.focused, look.hovered) {
            (true, _) => Ink::Selection,
            (_, true) => Ink::Hairline,
            _ => Ink::Raw(Color::CLEAR),
        };
        row(all).gap(16.0).width(FILL).pad_xy(REACH, 13.0).back(back).radius(ROUNDED)
    })
    .width(FILL)
}

/// Rows one below the other, with a line between two of them.
pub fn rows<M: Clone + 'static>(all: impl IntoIterator<Item = Node<M>>) -> Node<M> {
    let mut lines = Vec::new();
    for one in all {
        if !lines.is_empty() {
            lines.push(rule());
        }
        lines.push(reaching(one));
    }
    column(lines).width(FILL)
}
