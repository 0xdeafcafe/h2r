//! Many colours changed together: the ones a tag, a level or an effect has,
//! and a level's own pictures, ticked or not. A sheet of them ([`sheet`])
//! and what is done to the ticked ones ([`changes`]) are two panes of a
//! screen that has room for them, and one floating window everywhere else.
//!
//! Every change is from what each colour was when the pane opened, so going
//! back to the middle of a bar goes back to the colours. The kit does not
//! know what they belong to: it is handed them ([`open`]) and says what
//! each is to be ([`told`]), and Studio's `app::colours` writes them, as
//! one step of Undo. What a picture comes to is Studio's to paint: it is
//! told the change itself.

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{FocusedFlags, Key, PopupQueryFlags, TextureId, Ui};
use key_curves::{Curve, Ease, Keyed};

use super::dropper;
use super::pane::floating;
use super::value::{Colour, to_hsv};
use crate::ui::kit::keys as steer;

mod changes;
mod sheet;
mod shift;

pub(crate) use changes::changes;
pub(crate) use sheet::sheet;
pub(crate) use shift::{BRIGHTEST, Ramp, Shift, Toward};

/// The floating window's room, and the sheet's part of it.
const W: f32 = 340.0;
const TALL: f32 = 200.0;
/// Less colour than this is a grey.
const GREY: f32 = 0.08;

/// One of the colours, or one of the pictures.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Item {
    /// What Studio knows it by.
    pub key: String,
    pub name: String,
    /// What it is a part of: its tag's block, the sky, the water; the rocks.
    pub group: String,
    /// Where it is and what has it: `sky, on 12 things`.
    pub note: String,
    /// The colour, or the one there is most of in a picture, as the disc
    /// has it.
    pub colour: Colour,
    /// How many times stronger than white it can be.
    pub most: f32,
    pub picture: bool,
    /// It tells the teams apart.
    pub team: bool,
    /// What a picture has been recoloured with before.
    pub kept: Option<Shift>,
    /// Why it cannot be changed.
    pub off: Option<String>,
}

/// What one of them has of its own, whatever the others do.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Own {
    #[default]
    With,
    /// This colour.
    Colour(Colour),
    /// A picture as the disc has it.
    Disc,
}

/// What the pane has to say.
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Told {
    /// Each changed colour's key and what it is to be, the keys of those to
    /// be as they were, and each changed picture's key and what is done to
    /// it. A picture that is not named is as it was.
    Now { to: Vec<(String, Colour)>, back: Vec<String>, pictures: Vec<(String, Shift)> },
    /// They stay: one step of Undo.
    Keep,
    /// All as they were.
    Back,
    /// Show the colours of another of the scopes.
    Scope(usize),
    /// Show where in the level this one is.
    Flash(String),
}

/// Whose colours the sheet can have: the words, what they mean, and why
/// not now.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Scope {
    pub words: &'static str,
    pub does: &'static str,
    pub off: Option<String>,
}

/// What the picture of the level shows while they are changed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Shows {
    Before,
    #[default]
    Now,
    /// Before at the left of a line that is dragged, now at its right.
    Both,
}

impl Shows {
    pub(crate) const ALL: [Shows; 3] = [Shows::Before, Shows::Now, Shows::Both];

    fn next(self) -> Shows {
        match self {
            Shows::Before => Shows::Now,
            Shows::Now => Shows::Both,
            Shows::Both => Shows::Before,
        }
    }
}

/// What was told last, so the same is not told each frame.
type Last = (Shift, Vec<bool>, Vec<Own>, [bool; 2]);

struct Open {
    title: String,
    items: Vec<Item>,
    on: Vec<bool>,
    own: Vec<Own>,
    shift: Shift,
    /// The gradient as its field has it: `shift.ramp` is made of it.
    ramp: Keyed<[f32; 3]>,
    /// The ready-made gradient under the pointer.
    trying: Option<usize>,
    /// Greys, and what tells the teams apart, stay as they are.
    leave: [bool; 2],
    typed: String,
    /// Only those as near to a colour as this many hundredths.
    close_to: ([f32; 3], f32),
    /// The groups folded.
    folded: Vec<String>,
    bands: [bool; 5],
    picked: Option<usize>,
    scopes: Vec<Scope>,
    scope: usize,
    /// What there is to say of those still to come.
    waits: Option<String>,
    last: Last,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    static AT: Cell<[f32; 2]> = const { Cell::new([360.0, 120.0]) };
    static TOLD: RefCell<Vec<Told>> = const { RefCell::new(Vec::new()) };
    static SHOWS: Cell<Shows> = const { Cell::new(Shows::Now) };
    /// The frame a screen last had the two panes.
    static HELD: Cell<Option<usize>> = const { Cell::new(None) };
}

/// Black to white: laid all the way it is the brightness alone.
fn plain_ramp() -> Keyed<[f32; 3]> {
    let keys = [(0.0, [0.0; 3]), (BRIGHTEST, [1.0; 3])].map(|(at, c)| key_curves::Key::eased(at, c, Ease::Linear));
    Curve::new(keys.to_vec()).map_or(Keyed::Fixed([1.0; 3]), Keyed::Curve)
}

/// Open the pane on `items`, every colour ticked and no picture.
pub(crate) fn open(title: &str, items: Vec<Item>) {
    SHOWS.set(Shows::Now);
    let on: Vec<bool> = items.iter().map(ticked_at_first).collect();
    let own = vec![Own::With; items.len()];
    let leave = [false, true];
    let last = (Shift::default(), on.clone(), own.clone(), leave);
    let o = Open {
        title: title.to_owned(),
        items,
        on,
        own,
        shift: Shift::default(),
        ramp: plain_ramp(),
        trying: None,
        leave,
        typed: String::new(),
        close_to: ([0.5; 3], 100.0),
        folded: Vec::new(),
        bands: [true; 5],
        picked: None,
        scopes: Vec::new(),
        scope: 0,
        waits: None,
        last,
    };
    OPEN.with(|open| *open.borrow_mut() = Some(o));
}

fn ticked_at_first(item: &Item) -> bool {
    !item.picture && item.off.is_none()
}

/// The scopes it can show, and which one these are.
pub(crate) fn scoped(scopes: Vec<Scope>, on: usize) {
    OPEN.with(|o| {
        if let Some(o) = o.borrow_mut().as_mut() {
            (o.scopes, o.scope) = (scopes, on);
        }
    });
}

/// More are to come, or why they do not: a line under the others.
pub(crate) fn waits(words: Option<String>) {
    OPEN.with(|o| {
        if let Some(o) = o.borrow_mut().as_mut() {
            o.waits = words;
        }
    });
}

/// More of them, that took a while to find.
pub(crate) fn add(items: Vec<Item>) {
    OPEN.with(|o| {
        if let Some(o) = o.borrow_mut().as_mut() {
            for item in items.into_iter().filter(|new| !o.items.iter().any(|i| i.key == new.key)).collect::<Vec<_>>() {
                let on = ticked_at_first(&item);
                o.on.push(on);
                o.own.push(Own::With);
                o.last.1.push(on);
                o.last.2.push(Own::With);
                o.items.push(item);
            }
        }
    });
}

pub(crate) fn is_open() -> bool {
    OPEN.with(|o| o.borrow().is_some())
}

/// Close it, telling nothing: what it was on is gone.
pub(crate) fn close() {
    OPEN.with(|o| *o.borrow_mut() = None);
}

/// Whether anything is changed: the level is not as it was.
pub(crate) fn changed() -> bool {
    OPEN.with(|o| o.borrow().as_ref().is_some_and(Open::changed))
}

/// How many are changed, of how many.
pub(crate) fn count() -> [usize; 2] {
    OPEN.with(|o| o.borrow().as_ref().map_or([0; 2], |o| [o.moved(), o.items.len()]))
}

pub(crate) fn shows() -> Shows {
    if is_open() { SHOWS.get() } else { Shows::Now }
}

pub(crate) fn show(what: Shows) {
    SHOWS.set(what);
}

/// What was told since the last call.
pub(crate) fn told() -> Vec<Told> {
    TOLD.with(|t| std::mem::take(&mut *t.borrow_mut()))
}

fn tell(what: Told) {
    TOLD.with(|t| t.borrow_mut().push(what));
}

/// Tells `what`, as the bars would.
#[cfg(test)]
pub(crate) fn say(what: Told) {
    tell(what);
}

/// This frame's page has the two panes, whether they are in front or not:
/// they do not float.
pub(crate) fn hold(ui: &Ui) {
    HELD.set(Some(ui.frame_count()));
}

/// What was open, for `body`, and whether it stays open is `body`'s answer.
fn with(ui: &Ui, body: impl FnOnce(&Ui, &mut Open) -> Option<Told>) {
    let Some(mut o) = OPEN.with(|o| o.borrow_mut().take()) else { return };
    let end = o.keys(ui).or(body(ui, &mut o));
    o.say();
    match end {
        Some(end) => tell(end),
        None => OPEN.with(|open| *open.borrow_mut() = Some(o)),
    }
}

impl Open {
    /// What is done to the ticked ones, a gradient under the pointer with
    /// it.
    fn worn(&self) -> Shift {
        let mut shift = self.shift.clone();
        if let Some(n) = self.trying {
            shift.ramp = changes::ready(n, shift.ramp.how_far);
        }
        shift
    }

    /// Whether the change is `n`'s too.
    fn goes(&self, n: usize) -> bool {
        let item = &self.items[n];
        let [_, s, v] = to_hsv(item.colour.shown);
        let left = self.leave[0] && s * v < GREY || self.leave[1] && item.team;
        self.on[n] && !left && item.off.is_none() && self.own[n] == Own::With
    }

    /// What `n` was when the pane opened.
    fn was(&self, n: usize) -> Colour {
        let item = &self.items[n];
        item.kept.as_ref().map_or(item.colour, |k| k.of(item.colour, item.most))
    }

    /// What it is to be with `shift`.
    fn to_be(&self, n: usize, shift: &Shift) -> Colour {
        let item = &self.items[n];
        match self.own[n] {
            Own::Colour(c) => c,
            Own::Disc => item.colour,
            // A picture's new recipe takes the place of the one it has.
            Own::With if self.goes(n) && !shift.is_nothing() => shift.of(item.colour, item.most),
            Own::With => self.was(n),
        }
    }

    fn changed(&self) -> bool {
        self.moved() > 0
    }

    /// How many come to be another colour or picture.
    fn moved(&self) -> usize {
        let nothing = self.shift.is_nothing();
        let moves = |n: &usize| match self.own[*n] {
            Own::With => self.goes(*n) && !nothing,
            Own::Colour(c) => c != self.items[*n].colour,
            Own::Disc => self.items[*n].kept.is_some(),
        };
        (0..self.items.len()).filter(moves).count()
    }

    fn now(&self) -> Told {
        let shift = self.worn();
        let (mut to, mut back, mut pictures) = (Vec::new(), Vec::new(), Vec::new());
        for (n, item) in self.items.iter().enumerate() {
            let key = item.key.clone();
            match (item.picture, self.own[n]) {
                (true, Own::Disc) => pictures.push((key, Shift::default())),
                (true, _) if self.goes(n) && !shift.is_nothing() => pictures.push((key, shift.clone())),
                (true, _) => {}
                (false, Own::With) if !self.goes(n) => back.push(key),
                (false, _) => to.push((key, self.to_be(n, &shift))),
            }
        }
        Told::Now { to, back, pictures }
    }

    /// Tells what they are to be, when that is something else.
    fn say(&mut self) {
        let now = (self.worn(), self.on.clone(), self.own.clone(), self.leave);
        if now != self.last {
            self.last = now;
            tell(self.now());
        }
    }

    fn put_back(&mut self) {
        self.shift = Shift::default();
        self.ramp = plain_ramp();
        self.own.fill(Own::With);
        self.trying = None;
    }

    fn tick_all(&mut self, on: bool) {
        for n in self.found() {
            self.on[n] = on && self.items[n].off.is_none();
        }
    }

    /// The keys of both panes, while either has the keyboard.
    fn keys(&mut self, ui: &Ui) -> Option<Told> {
        let busy = ui.io().want_text_input() || dropper::on() || ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP);
        if busy || crate::theme::posed().is_some() || !ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) {
            return None;
        }
        let io = ui.io();
        let press = |key| ui.is_key_pressed_with_repeat(key, false);
        if io.key_super() || io.key_ctrl() {
            if press(Key::A) {
                self.tick_all(!io.key_shift());
            }
            return None;
        }
        if press(Key::X) {
            SHOWS.set(SHOWS.get().next());
        }
        // While a part has the ring these are its own.
        if !steer::steering() {
            if press(Key::Space) && let Some(n) = self.picked.filter(|n| self.items[*n].off.is_none()) {
                self.on[n] = !self.on[n];
            }
            if press(Key::Enter) && self.changed() {
                return Some(Told::Keep);
            }
        }
        if press(Key::Escape) {
            if !self.changed() {
                return Some(Told::Back);
            }
            self.put_back();
        }
        None
    }
}

/// The floating window, where no screen has the panes. Its cross puts the
/// colours back.
pub(super) fn end(ui: &Ui) {
    let held = HELD.get().is_some_and(|f| ui.frame_count().saturating_sub(f) <= 1);
    if held {
        return;
    }
    let Some(mut o) = OPEN.with(|o| o.borrow_mut().take()) else { return };
    let mut at = AT.get();
    let title = o.title.clone();
    let mut told = None;
    let (_, shut) = floating(ui, "colours", &title, &mut at, W, || {
        told = o.keys(ui);
        o.sheet(ui, [W, TALL], &mut |_| [None; 2]);
        told = told.take().or(o.changes(ui, [W, changes::FLOATS]));
    });
    AT.set(at);
    o.say();
    match told {
        Some(end) => tell(end),
        None if shut => tell(Told::Back),
        None => OPEN.with(|open| *open.borrow_mut() = Some(o)),
    }
}

/// A picture's textures by its key: as it was, and as it is to be.
pub(crate) type Faces<'a> = dyn FnMut(&str) -> [Option<TextureId>; 2] + 'a;

#[cfg(test)]
mod tests {
    use super::*;

    fn item(key: &str) -> Item {
        Item { key: key.into(), name: key.into(), colour: Colour::plain([1.0, 0.0, 0.0]), most: 1.0, ..Item::default() }
    }

    fn picture(key: &str) -> Item {
        Item { picture: true, ..item(key) }
    }

    /// What the pane open on `items` says once `change` is done to it.
    fn after(items: Vec<Item>, change: impl FnOnce(&mut Open)) -> (Open, Told) {
        open("", items);
        let mut o = OPEN.with(|o| o.borrow_mut().take()).unwrap();
        change(&mut o);
        let now = o.now();
        (o, now)
    }

    fn green() -> Shift {
        Shift { hue: 120.0, ..Shift::default() }
    }

    #[test]
    fn only_the_ticked_ones_are_told_and_the_rest_go_back() {
        let (o, now) = after(vec![item("a"), item("b")], |o| (o.on[1], o.shift) = (false, green()));
        let Told::Now { to, back, pictures } = now else { panic!() };
        assert_eq!((to.len(), to[0].0.as_str(), back), (1, "a", vec!["b".to_owned()]));
        assert!(pictures.is_empty());
        assert_eq!(o.moved(), 1);
    }

    #[test]
    fn a_picture_is_told_the_change_and_starts_unticked() {
        let (_, now) = after(vec![item("a"), picture("p")], |o| o.shift = green());
        assert!(matches!(now, Told::Now { pictures, .. } if pictures.is_empty()));
        let (o, now) = after(vec![item("a"), picture("p"), picture("q")], |o| {
            o.on = vec![false, true, false];
            o.shift = green();
        });
        assert!(matches!(now, Told::Now { pictures, .. } if pictures == [("p".to_owned(), green())]));
        assert_eq!(o.moved(), 1);
    }

    /// Bars that do nothing leave a recoloured picture as it is; taking its
    /// recolour away is a thing to be told.
    #[test]
    fn a_picture_recoloured_before_stays_so_until_it_is_changed() {
        let was = Item { kept: Some(green()), ..picture("p") };
        let (o, now) = after(vec![was.clone()], |o| o.on[0] = true);
        assert!(matches!(now, Told::Now { pictures, .. } if pictures.is_empty()) && !o.changed());
        assert_eq!(o.to_be(0, &o.shift).bytes(), [0, 255, 0]);
        let (o, now) = after(vec![was], |o| o.own[0] = Own::Disc);
        assert!(matches!(now, Told::Now { pictures, .. } if pictures == [("p".to_owned(), Shift::default())]));
        assert!(o.changed());
    }

    #[test]
    fn greys_and_the_teams_are_left_alone_when_asked() {
        let grey = Item { colour: Colour::plain([0.5; 3]), ..item("grey") };
        let red = Item { team: true, ..item("red base") };
        let shift = || Shift { brightness: -1.0, ..Shift::default() };
        let (o, _) = after(vec![grey.clone(), red.clone(), item("a")], |o| o.shift = shift());
        assert_eq!([0, 1, 2].map(|n| o.goes(n)), [true, false, true], "the teams' from the start");
        let (o, _) = after(vec![grey, red, item("a")], |o| (o.shift, o.leave) = (shift(), [true, false]));
        assert_eq!([0, 1, 2].map(|n| o.goes(n)), [false, true, true]);
    }

    #[test]
    fn one_with_a_colour_of_its_own_keeps_it() {
        let blue = Colour::plain([0.0, 0.0, 1.0]);
        let (o, now) = after(vec![item("a"), item("b")], |o| {
            (o.own[0], o.on[0]) = (Own::Colour(blue), false);
            o.shift = green();
        });
        let Told::Now { to, back, .. } = now else { panic!() };
        assert_eq!((to[0].clone(), to.len(), back.len(), o.moved()), (("a".to_owned(), blue), 2, 0, 2));
    }

    #[test]
    fn what_comes_later_is_there_once_and_is_no_change() {
        open("", vec![item("a")]);
        add(vec![item("a"), picture("p")]);
        let o = OPEN.with(|o| o.borrow_mut().take()).unwrap();
        assert_eq!((o.items.len(), o.on.len(), o.own.len()), (2, 2, 2));
        assert_eq!(o.last, (o.worn(), o.on.clone(), o.own.clone(), o.leave));
    }

    #[test]
    fn put_back_is_all_of_it() {
        let (o, _) = after(vec![item("a")], |o| {
            (o.shift, o.own[0]) = (green(), Own::Colour(Colour::default()));
            o.put_back();
        });
        assert!(!o.changed() && o.shift.is_nothing());
    }
}
