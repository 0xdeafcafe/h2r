//! What the interface asked for while a test listens
//! (docs/apps/studio/ui-hits.md): the actions, the calls of the
//! agent API and the calls of `App`'s own methods, in order, each with
//! its values in words. An action and an API call are written down and not
//! carried out. A method runs, for the page needs its answer; what it goes on
//! to call is its own doing and is not told.
//!
//! `heard_macro::heard` puts [`enter`] in the methods; `App::dispatch` asks
//! [`takes`] and `Api::call` asks [`takes_call`]. Nothing here is in the
//! shipped program.

use std::cell::{Cell, RefCell};
use std::fmt::{self, Debug, Display, Write};

/// How much of one value is kept: a name and a step whole, a mesh not.
const LONGEST: usize = 240;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum By {
    /// `App::dispatch`, or an entry of the frame's queue.
    Action,
    /// `Api::call`.
    Api,
    /// Something for the game: `Play::request`, or `App::pairing`'s own list.
    Game,
    /// A method of the state itself.
    Call,
    /// Something outside the program: a file to be picked, a page of the web,
    /// the clipboard.
    Outside,
}

/// One thing that was asked for.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Sent {
    pub by: By,
    pub name: String,
    pub values: String,
}

impl Display for Sent {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.by {
            By::Action => write!(f, "action {}", self.values),
            By::Api => write!(f, "api {} {}", self.name, self.values),
            By::Game => write!(f, "game {}", self.values),
            By::Outside => write!(f, "outside: {}", self.values),
            By::Call if self.values.is_empty() => f.write_str(&self.name),
            By::Call => write!(f, "{}: {}", self.name, self.values),
        }
    }
}

thread_local! {
    static HEARD: RefCell<Option<Vec<Sent>>> = const { RefCell::new(None) };
    /// How many told methods are running, one inside the other.
    static DEEP: Cell<usize> = const { Cell::new(0) };
}

/// Begin, or begin again with nothing told.
pub fn listen() {
    HEARD.set(Some(Vec::new()));
    DEEP.set(0);
}

/// What was told since [`listen`]. Everything is carried out again.
pub fn stop() -> Vec<Sent> {
    HEARD.take().unwrap_or_default()
}

/// What was told since the last look, still listening.
pub fn so_far() -> Vec<Sent> {
    HEARD.with_borrow_mut(|h| h.as_mut().map(std::mem::take).unwrap_or_default())
}

fn listening() -> bool {
    HEARD.with_borrow(Option::is_some)
}

fn tell(by: By, name: &str, values: String) {
    if DEEP.get() == 0 {
        HEARD.with_borrow_mut(|h| h.as_mut().expect("listening").push(Sent { by, name: name.to_owned(), values }));
    }
}

/// Whether a test keeps `action` instead of letting it run.
pub fn takes(action: &impl Debug) -> bool {
    let kept = listening();
    if kept {
        tell(By::Action, "", in_words(action));
    }
    kept
}

/// The same for something asked of the game.
pub fn takes_request(request: &impl Debug) -> bool {
    let kept = listening();
    if kept {
        tell(By::Game, "", in_words(request));
    }
    kept
}

/// The same for a call of the agent API.
pub fn takes_call(method: &str, params: &impl Display) -> bool {
    let kept = listening();
    if kept {
        tell(By::Api, method, params.to_string());
    }
    kept
}

/// Something outside the program was asked for, `what` it is in words. The
/// caller does not carry it out.
pub fn outside(what: &str) {
    if listening() {
        HEARD.with_borrow_mut(|h| h.as_mut().expect("listening").push(Sent { by: By::Outside, name: String::new(), values: what.to_owned() }));
    }
}

/// A told method is running.
pub struct Within(bool);

impl Drop for Within {
    fn drop(&mut self) {
        if self.0 {
            DEEP.set(DEEP.get().saturating_sub(1));
        }
    }
}

/// The method `name` begins. Held until it is done.
pub fn enter(name: &str, values: impl FnOnce() -> String) -> Within {
    // An action is told as one ([`takes`]).
    if !listening() || name == "dispatch" {
        return Within(false);
    }
    if DEEP.get() == 0 {
        tell(By::Call, name, values());
    }
    DEEP.set(DEEP.get() + 1);
    Within(true)
}

/// A method that only reads begins, though it takes `&mut self` for what it
/// keeps. It is not told, and nor is what it goes on to call.
pub fn look() -> Within {
    if !listening() {
        return Within(false);
    }
    DEEP.set(DEEP.get() + 1);
    Within(true)
}

/// A method's arguments: `name=value, name=value`.
#[derive(Default)]
pub struct Values(String);

impl Values {
    pub fn put(&mut self, name: &str, value: String) {
        let comma = if self.0.is_empty() { "" } else { ", " };
        let _ = write!(self.0, "{comma}{name}={value}");
    }

    pub fn finish(self) -> String {
        self.0
    }
}

/// An argument, in words if it has any. `(&Of(&x)).words()` takes [`Shown`]
/// for a type with `Debug` and falls back to [`Unshown`] for one without.
pub struct Of<'a, T: ?Sized>(pub &'a T);

pub trait Shown {
    fn words(&self) -> String;
}

impl<T: Debug + ?Sized> Shown for Of<'_, T> {
    fn words(&self) -> String {
        in_words(&self.0)
    }
}

pub trait Unshown {
    fn words(&self) -> String;
}

impl<T: ?Sized> Unshown for &Of<'_, T> {
    fn words(&self) -> String {
        "?".to_owned()
    }
}

struct Short {
    words: String,
    left: usize,
}

impl Write for Short {
    fn write_str(&mut self, part: &str) -> fmt::Result {
        for c in part.chars() {
            if self.left == 0 {
                return Err(fmt::Error);
            }
            self.left -= 1;
            self.words.push(c);
        }
        Ok(())
    }
}

fn in_words(value: &impl Debug) -> String {
    let mut short = Short { words: String::new(), left: LONGEST };
    if write!(short, "{value:?}").is_err() {
        short.words.push('\u{2026}');
    }
    short.words
}
