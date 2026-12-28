//! The picker: one colour, or a gradient with the colour of the stop in
//! hand. [`face`] has its parts; here is whose it is, where it stands and
//! when it ends.
//!
//! There is one at a time, and it belongs to the field that opened it. It
//! stands beside that field's window as a popup which the field draws
//! ([`popup`]), or docked at the page's side, where the shell draws it
//! ([`docked`]) and it goes on to the next field that is picked. On a page
//! with no side to dock at, [`end`] draws it over the window. What is
//! picked where the field cannot see it goes to the field the next time
//! that draws ([`follow`]).
//!
//! [`docked`]: super::docked

use std::cell::{Cell, RefCell};

use dear_imgui_rs::{PopupQueryFlags, StyleVar, Ui, sys};

use super::face::{self, End, FIRST, HAND, Room};
use super::stops::{Past, Stops};
use super::strip::{Laid, Strip};
use super::value::{Colour, Kept, from_hsv, to_hsv};
use super::pane;
use crate::theme;
use crate::ui::kit::popup_anchor;
use crate::ui::kit::pane::{PaneHit, Pin};
use crate::ui::kit::tokens::space;
use crate::ui::kit::touch::Touch;

/// The room in the window, and how tall it is taken to be until it drew.
const W: f32 = 320.0;
const TALL: f32 = 560.0;
/// The wheel in the window, and with a gradient over it.
const WHEEL: f32 = 184.0;
const LESS: f32 = 152.0;
/// The swatches scroll past this.
const SWATCHES: f32 = 192.0;
/// How far a stored colour can be from the one in hand and still be it: a
/// packed one is a byte to a part.
const SAME: f32 = 0.004;

/// How long Before is held before letting go puts the colour back, in
/// seconds: less is a click.
const LOOKS: f64 = 0.3;

/// The colour while Before is held.
#[derive(Clone, Copy, Debug)]
struct Held {
    now: Colour,
    hsv: [f32; 3],
    since: f64,
}

/// What the picker is open on.
#[derive(Clone, Debug)]
pub(super) struct Open {
    /// The field.
    id: u32,
    pub name: String,
    pub kept: Kept,
    pub most: f32,
    pub sheer: bool,
    /// What it was when the picker opened.
    pub before: Colour,
    /// What it is, as it was picked: a brightness under a strength stays
    /// both, though the numbers kept are one product.
    pub now: Colour,
    /// Its hue, saturation and brightness: a grey keeps the hue it had.
    pub hsv: [f32; 3],
    /// The gradient whose stop the colour is.
    pub strip: Option<Strip>,
    /// What it was until [`Open::exchange`] showed the one before.
    aside: Option<(Colour, Option<Stops>)>,
    /// What it is, while Before is held to see what it was.
    held: Option<Held>,
    /// It is docked at the page's side.
    docked: bool,
    /// `now` was changed where the field could not see it.
    given: bool,
    /// The field is to open the window again: it was docked.
    reopens: bool,
    /// The frame the field last drew in.
    seen: usize,
    /// Why the field takes nothing now.
    off: Option<String>,
}

thread_local! {
    static OPEN: RefCell<Option<Open>> = const { RefCell::new(None) };
    /// The next one opens docked.
    static DOCKS: Cell<bool> = const { Cell::new(false) };
    /// It was docked, or went on to another field: its pane comes in front.
    static COMES: Cell<bool> = const { Cell::new(false) };
    /// The frame a page last had a side for it.
    static ROOM: Cell<Option<usize>> = const { Cell::new(None) };
    /// The window's top left, and whether its title put it there.
    static AT: Cell<([f32; 2], bool)> = const { Cell::new(([80.0; 2], false)) };
    static HIGH: Cell<f32> = const { Cell::new(TALL) };
    /// The colour fields of the frame, each with its window, and of the one
    /// before.
    static FIELDS: RefCell<(usize, [Vec<(u32, usize)>; 2])> = const { RefCell::new((0, [Vec::new(), Vec::new()])) };
    /// Tab goes on to this field.
    static NEXT: Cell<Option<u32>> = const { Cell::new(None) };
}

/// Draft picker state belongs to a context, including its remembered dock
/// and floating positions. A pose is drawn in a fresh offscreen context.
pub(crate) struct Capture {
    open: Option<Open>,
    docks: bool,
    comes: bool,
    room: Option<usize>,
    at: ([f32; 2], bool),
    high: f32,
    hand: u32,
    fields: (usize, [Vec<(u32, usize)>; 2]),
    next: Option<u32>,
}

impl Capture {
    pub(crate) fn start() -> Self {
        Self {
            open: OPEN.take(),
            docks: DOCKS.replace(false),
            comes: COMES.replace(false),
            room: ROOM.take(),
            at: AT.replace(([80.0; 2], false)),
            high: HIGH.replace(TALL),
            hand: HAND.replace(FIRST),
            fields: FIELDS.take(),
            next: NEXT.take(),
        }
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        OPEN.replace(self.open.take());
        DOCKS.set(self.docks);
        COMES.set(self.comes);
        ROOM.set(self.room);
        AT.set(self.at);
        HIGH.set(self.high);
        HAND.set(self.hand);
        FIELDS.replace(std::mem::take(&mut self.fields));
        NEXT.set(self.next);
    }
}

/// The field that shows a colour, as the picker needs it.
#[derive(Clone, Copy, Debug)]
pub(super) struct Of<'a> {
    pub id: u32,
    pub name: &'a str,
    pub kept: Kept,
    pub most: f32,
    pub sheer: bool,
    pub off: Option<&'a str>,
}

fn near(a: Colour, b: Colour) -> bool {
    let close = |a: f32, b: f32| (a - b).abs() <= SAME;
    a.shown.into_iter().zip(b.shown).all(|(a, b)| close(a, b)) && close(a.strength / b.strength.max(1e-6), 1.0) && close(a.alpha, b.alpha)
}

/// The hue, saturation and brightness of `shown`: what it has none of
/// stays as it `was`.
fn held(was: [f32; 3], shown: [f32; 3]) -> [f32; 3] {
    let [h, s, v] = to_hsv(shown);
    if v <= 0.0 {
        [was[0], was[1], 0.0]
    } else if s <= 0.0 {
        [was[0], 0.0, v]
    } else if h == 0.0 && was[0] >= 1.0 {
        // Red is at both ends of the bar.
        [1.0, s, v]
    } else {
        [h, s, v]
    }
}

impl Open {
    fn new(of: &Of<'_>, c: Colour) -> Self {
        Self {
            id: of.id,
            name: of.name.to_owned(),
            kept: of.kept,
            most: of.most,
            sheer: of.sheer,
            before: c,
            now: c,
            hsv: held([0.0; 3], c.shown),
            strip: None,
            aside: None,
            held: None,
            docked: false,
            given: false,
            reopens: false,
            seen: 0,
            off: None,
        }
    }

    fn on_stops(of: &Of<'_>, strip: Strip) -> Self {
        let mut o = Self::new(of, strip.colour());
        o.before = strip.was();
        o.strip = Some(strip);
        o
    }

    /// The field has `c`: unless that is what was picked here, it was
    /// changed elsewhere (Undo, another thing selected) and begins again.
    fn sees(&mut self, c: Colour) {
        if near(self.kept.read(self.kept.write(self.now)), c) {
            return;
        }
        (self.before, self.now, self.aside, self.held) = (c, c, None, None);
        self.hsv = held(self.hsv, c.shown);
    }

    fn set(&mut self, c: Colour) {
        self.now = c;
        self.hsv = held(self.hsv, c.shown);
    }

    /// The colour alone, as strong and as much of it as it was.
    pub(super) fn show(&mut self, shown: [f32; 3]) {
        self.set(Colour { shown, ..self.now });
    }

    pub(super) fn turn(&mut self, hsv: [f32; 3]) {
        self.hsv = hsv.map(|v| v.clamp(0.0, 1.0));
        self.now.shown = from_hsv(self.hsv);
    }

    /// Another colour with its strength: a swatch's, the eyedropper's.
    pub(super) fn take(&mut self, c: Colour) {
        self.set(Colour { shown: c.shown, strength: c.strength.min(self.most).max(1.0), alpha: self.now.alpha });
    }

    /// How many times as light as white: under it its brightness.
    pub(super) fn total(&self) -> f32 {
        self.hsv[2] * self.now.strength.max(1.0)
    }

    pub(super) fn shine(&mut self, total: f32) {
        let [h, s, _] = self.hsv;
        self.turn([h, s, total.min(1.0)]);
        self.now.strength = total.clamp(1.0, self.most.max(1.0));
    }

    /// Shows what it was before, and pressed again what it was since.
    pub(super) fn exchange(&mut self) {
        let stops = |o: &Self| o.strip.as_ref().map(|s| s.stops.clone());
        let is_before = match &self.strip {
            Some(s) => s.stops == s.before,
            None => self.now == self.before,
        };
        if !is_before {
            self.aside = Some((self.now, stops(self)));
            self.put_back();
        } else if let Some((c, stops)) = self.aside.take() {
            if let (Some(s), Some(stops)) = (&mut self.strip, stops) {
                s.stops = stops;
                s.stays();
                self.takes_stop();
            } else {
                self.set(c);
            }
        }
    }

    /// All of it as it was when the picker opened.
    pub(super) fn put_back(&mut self) {
        self.held = None;
        match &mut self.strip {
            Some(s) => {
                s.stops = s.before.clone();
                s.stays();
                self.takes_stop();
            }
            None => self.put_back_colour(),
        }
    }

    /// The colour in hand as it was.
    pub(super) fn put_back_colour(&mut self) {
        self.set(self.before);
    }

    /// Before is pressed: all that has the colour wears the one before.
    pub(super) fn hold(&mut self, at: f64) {
        self.held = Some(Held { now: self.now, hsv: self.hsv, since: at });
        self.put_back_colour();
    }

    /// Before is let go. Held, it was a look at what it was. A click goes
    /// back to it.
    pub(super) fn let_go(&mut self, at: f64, clicked: bool) {
        if let Some(h) = self.held.take()
            && (!clicked || at - h.since >= LOOKS)
        {
            (self.now, self.hsv) = (h.now, h.hsv);
        }
    }

    pub(super) fn is_held(&self) -> bool {
        self.held.is_some()
    }

    /// What it is, also while Before is held.
    pub(super) fn current(&self) -> Colour {
        self.held.map_or(self.now, |h| h.now)
    }

    /// The colour is that of the stop in hand.
    pub(super) fn takes_stop(&mut self) {
        let Some(s) = &self.strip else { return };
        let (now, before) = (s.colour(), s.was());
        self.set(now);
        self.before = before;
    }

    /// The stop in hand gets the colour.
    pub(super) fn gives_stop(&mut self) {
        if let Some(s) = &mut self.strip {
            s.give(self.now);
        }
    }

    /// Whether `was` is another colour or gradient than this.
    fn differs(&self, was: &Open) -> bool {
        self.now != was.now || self.strip.as_ref().map(|s| &s.stops) != was.strip.as_ref().map(|s| &s.stops)
    }

    /// Its keys, then its parts. What a key asked of the window.
    fn draw(&mut self, ui: &Ui, room: Room) -> Option<End> {
        let was = self.now;
        let end = face::keys(ui, self, !room.tabs);
        if self.now != was {
            self.gives_stop();
        }
        let _tight = ui.push_style_var(StyleVar::ItemSpacing([0.0; 2]));
        face::show(ui, self, room);
        if end == Some(End::Back) {
            self.put_back();
        }
        end
    }
}

/// The window that is being drawn, or the one it is a part of: its id, and
/// its corners.
fn root() -> (usize, [[f32; 2]; 2]) {
    // SAFETY: reads the window being drawn on the UI thread's context.
    unsafe {
        let window = sys::igGetCurrentWindow();
        if window.is_null() {
            return (0, [[0.0; 2]; 2]);
        }
        let w = if (*window).RootWindow.is_null() { window } else { (*window).RootWindow };
        let (at, size) = ((*w).Pos, (*w).Size);
        (w as usize, [[at.x, at.y], [at.x + size.x, at.y + size.y]])
    }
}

fn any_popup(ui: &Ui) -> bool {
    ui.is_popup_open_with_flags("", PopupQueryFlags::ANY_POPUP)
}

/// Whether the page has a side to dock at.
fn has_side(ui: &Ui) -> bool {
    ROOM.get().is_some_and(|f| ui.frame_count().saturating_sub(f) <= 1)
}

fn begin(ui: &Ui, list: &str, on: &Touch, mut o: Open) {
    HAND.set(FIRST);
    // The docked one is behind a menu or a dialog the field may be in.
    o.docked = DOCKS.get() && !any_popup(ui);
    o.seen = ui.frame_count();
    if o.docked {
        COMES.set(true);
    } else {
        ui.open_popup(list);
        stand(ui, [on.min, on.max]);
    }
    OPEN.with(|open| *open.borrow_mut() = Some(o));
}

/// Set the same dock and position the title pin and drag would choose.
/// The actual picker still opens via its field.
pub(super) fn place_capture(pinned: bool, at: Option<[f32; 2]>) {
    DOCKS.set(pinned);
    AT.set((at.unwrap_or_default(), at.is_some()));
}

/// Puts the window beside the field at `field`, unless its title was dragged.
fn stand(ui: &Ui, field: [[f32; 2]; 2]) {
    if !AT.get().1 {
        let size = [W + 2.0 * space::edge(), HIGH.get()];
        let at = pane::beside(root().1, field, size, ui.io().display_size());
        AT.set((at, false));
    }
}

/// The field `of`, drawn at `on` with the colour `c`, was pressed: the
/// picker is on it. `list` names its popup in the field's window.
pub(super) fn open(ui: &Ui, list: &str, of: &Of<'_>, on: &Touch, c: Colour) {
    begin(ui, list, on, Open::new(of, c));
}

/// [`open`] for a gradient's.
pub(super) fn open_stops(ui: &Ui, list: &str, of: &Of<'_>, on: &Touch, strip: Strip) {
    begin(ui, list, on, Open::on_stops(of, strip));
}

/// The colour `c`, from the eyedropper, for the field whose picker is open.
/// False with none open, or none that takes it.
pub(super) fn give(ui: &Ui, c: Colour) -> bool {
    let here = ui.frame_count();
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let Some(o) = o.as_mut().filter(|o| o.off.is_none() && here.saturating_sub(o.seen) <= 1) else { return false };
        o.take(c);
        o.gives_stop();
        o.given = true;
        true
    })
}

/// What was picked goes to the field; how much there is of it only when
/// that is what changed, so that the rest keeps its numbers.
fn hand_over(was: Colour, now: Colour, c: &mut Colour) -> bool {
    let colour = was.shown != now.shown || was.strength != now.strength;
    if colour {
        (c.shown, c.strength) = (now.shown, now.strength);
    }
    if was.alpha != now.alpha {
        c.alpha = now.alpha;
    }
    colour || was.alpha != now.alpha
}

/// Every field says so as it draws. True once when Tab goes on to it.
pub(super) fn passes(ui: &Ui, id: u32) -> bool {
    let (frame, window) = (ui.frame_count(), root().0);
    FIELDS.with(|f| {
        let (at, [now, before]) = &mut *f.borrow_mut();
        if *at != frame {
            std::mem::swap(now, before);
            now.clear();
            *at = frame;
        }
        now.push((id, window));
    });
    let mine = NEXT.get() == Some(id);
    if mine {
        NEXT.set(None);
    }
    mine
}

/// The field after `on` among `all`, or before it, of those in its window.
fn after(all: &[(u32, usize)], on: u32, back: bool) -> Option<u32> {
    let window = all.iter().find(|(id, _)| *id == on)?.1;
    let here: Vec<u32> = all.iter().filter(|(_, w)| *w == window).map(|(id, _)| *id).collect();
    let n = here.iter().position(|id| *id == on)?;
    let to = here[if back { n + here.len() - 1 } else { n + 1 } % here.len()];
    (to != on).then_some(to)
}

/// Whether the picker is open on the field.
pub(super) fn is_on(id: u32) -> bool {
    OPEN.with(|o| o.borrow().as_ref().is_some_and(|o| o.id == id))
}

/// Runs `take` on the picker that is open on the field `of`, whose facts it
/// is brought up to. `take` is told whether there is something for the field.
fn followed<T>(ui: &Ui, of: &Of<'_>, take: impl FnOnce(&mut Open, bool) -> T) -> Option<T> {
    OPEN.with(|o| {
        let mut o = o.borrow_mut();
        let o = o.as_mut().filter(|o| o.id == of.id)?;
        (o.kept, o.most, o.sheer) = (of.kept, of.most, of.sheer);
        o.off = of.off.map(str::to_owned);
        let here = ui.frame_count();
        let shown_before = here.saturating_sub(o.seen) <= 1;
        o.seen = here;
        let given = std::mem::take(&mut o.given) && shown_before;
        Some(take(o, given))
    })
}

/// Called by every colour's field as it draws: keeps the picker that is open
/// on it in step, and takes what there is for it.
pub(super) fn follow(ui: &Ui, of: &Of<'_>, c: &mut Colour) -> bool {
    let took = followed(ui, of, |o, given| {
        if !given {
            o.sees(*c);
            return false;
        }
        let was = *c;
        (c.shown, c.strength) = (o.now.shown, o.now.strength);
        if o.sheer && !near(Colour { alpha: o.now.alpha, ..was }, was) {
            c.alpha = o.now.alpha;
        }
        was != *c
    });
    took.unwrap_or(false)
}

/// [`follow`] for a gradient's field, whose stops are `stops`.
pub(super) fn follow_stops(ui: &Ui, of: &Of<'_>, laid: Laid<'_>, stops: &mut Stops, past: Past) -> bool {
    let took = followed(ui, of, |o, given| {
        let Some(s) = &mut o.strip else { return false };
        if given {
            let changed = s.stops != *stops;
            *stops = s.stops.clone();
            return changed;
        }
        if s.sees(laid, stops, past) {
            o.aside = None;
            o.takes_stop();
        }
        false
    });
    took.unwrap_or(false)
}

/// The window of the field `id`, named `list` in the one it is in, while it
/// is open: what the picker was, and is.
fn window(ui: &Ui, list: &str, id: u32, field: [[f32; 2]; 2]) -> Option<(Open, Open)> {
    let mut o = OPEN.with(|o| o.borrow().clone()).filter(|o| o.id == id && !o.docked)?;
    if std::mem::take(&mut o.reopens) {
        ui.open_popup(list);
    }
    if !ui.is_popup_open(list) {
        // Closed: the eyedropper has no field to give to.
        OPEN.with(|o| *o.borrow_mut() = None);
        return None;
    }
    stand(ui, field);
    let (mut at, put) = AT.get();
    let put = pane::moved(ui, "colour", &mut at) || put;
    let at = pane::inside(at, [W + 2.0 * space::edge(), HIGH.get()], ui.io().display_size());
    AT.set((at, put));
    popup_anchor::next_at(at);
    let style = crate::ui::kit::popup_anchor::style(ui);
    let bare = theme::Around::default()
        .pair(sys::ImGuiStyleVar_WindowPadding, [0.0; 2])
        .one(sys::ImGuiStyleVar_WindowBorderSize, 0.0)
        .one(sys::ImGuiStyleVar_PopupBorderSize, 0.0);
    let popup = popup_anchor::begin_placed(ui, list);
    drop(bare);
    drop(style);
    popup.as_ref()?;
    crate::paint_probe::pose::colour_drawn(&o.name, false, o.strip.as_ref().map(|strip| strip.on));
    let was = o.clone();
    // Inside another popup there is nothing to be docked beside.
    // SAFETY: reads the context's open popups on the UI thread.
    let alone = unsafe { (*sys::igGetCurrentContext()).OpenPopupStack.Size } <= 1;
    let pin = if has_side(ui) && alone { Pin::Dock } else { Pin::None };
    let wheel = if o.strip.is_some() { LESS } else { WHEEL };
    let room = Room { wide: W, wheel, swatches: SWATCHES, tabs: true };
    let name = o.name.clone();
    let (end, hit, tall) = pane::face(ui, "colour", &name, pin, at, W, || o.draw(ui, room));
    HIGH.set(tall);
    if pin == Pin::Dock && (end == Some(End::Pin) || hit == Some(PaneHit::Pin)) {
        DOCKS.set(true);
        COMES.set(true);
        o.docked = true;
        ui.close_current_popup();
    } else if matches!(end, Some(End::Keep | End::Back)) || hit == Some(PaneHit::Close) {
        ui.close_current_popup();
    }
    OPEN.with(|open| *open.borrow_mut() = Some(o.clone()));
    Some((was, o))
}

/// The window of the colour's field `of` at `on`.
pub(super) fn popup(ui: &Ui, list: &str, of: &Of<'_>, on: &Touch, c: &mut Colour) -> bool {
    window(ui, list, of.id, [on.min, on.max]).is_some_and(|(was, is)| hand_over(was.now, is.now, c))
}

/// The window of the gradient's field `of` at `on`.
pub(super) fn popup_stops(ui: &Ui, list: &str, of: &Of<'_>, on: &Touch, stops: &mut Stops) -> bool {
    let Some((was, is)) = window(ui, list, of.id, [on.min, on.max]) else { return false };
    let changed = is.differs(&was);
    if let Some(s) = is.strip.filter(|_| changed) {
        *stops = s.stops;
    }
    changed
}

/// Why the picker that is not in its field's window can do nothing.
fn stopped(ui: &Ui, o: &Open) -> Option<String> {
    let gone = ui.frame_count().saturating_sub(o.seen) > 1;
    o.off.clone().or_else(|| gone.then(|| "Its field is not on the screen. Press another colour, or go back to it".to_owned()))
}

/// The page can have the picker at its side this frame.
pub(super) fn room(ui: &Ui) {
    ROOM.set(Some(ui.frame_count()));
}

/// The docked picker's name, while there is one.
pub(super) fn docked() -> Option<String> {
    OPEN.with(|o| o.borrow().as_ref().filter(|o| o.docked).map(|o| o.name.clone()))
}

/// What the status bar says while the picker is open: how to use it, and what
/// it is open on.
pub(super) fn says(ui: &Ui) -> Option<(&'static str, String)> {
    let here = ui.frame_count();
    OPEN.with(|o| {
        let o = o.borrow();
        let o = o.as_ref().filter(|o| here.saturating_sub(o.seen) <= 1)?;
        let hint = match (&o.strip, o.docked) {
            (Some(_), _) => "Click the bar for a new stop. Drag a stop off it to take it out.",
            (None, true) => "Pinned. It follows the colour field you pick.",
            (None, false) => "Drag in the wheel. Shift keeps the hue, Option keeps how rich it is.",
        };
        let of = o.strip.as_ref().map(|s| format!("Stop {} of {}", s.on + 1, super::stops::count(&s.stops)));
        Some((hint, of.unwrap_or_else(|| o.name.clone())))
    })
}

/// Whether it came, or went on to another field, since the last call.
pub(super) fn comes() -> bool {
    COMES.replace(false)
}

/// It floats beside its field again, and so does the next.
pub(super) fn float() {
    DOCKS.set(false);
    OPEN.with(|o| {
        if let Some(o) = o.borrow_mut().as_mut() {
            (o.docked, o.reopens) = (false, true);
        }
    });
}

/// It closes. The next colour opens where this one was.
pub(super) fn close() {
    OPEN.with(|o| *o.borrow_mut() = None);
}

/// The docked picker, `width` across from the cursor.
pub(super) fn show_docked(ui: &Ui, width: f32) {
    let Some(mut o) = OPEN.with(|o| o.borrow().clone()).filter(|o| o.docked) else { return };
    crate::paint_probe::pose::colour_drawn(&o.name, true, o.strip.as_ref().map(|strip| strip.on));
    let why = stopped(ui, &o);
    let was = o.clone();
    let end = {
        let _off = crate::ui::kit::touch::disabled::off(ui, why.as_deref());
        o.draw(ui, Room { wide: width, wheel: 128.0, swatches: f32::INFINITY, tabs: false })
    };
    o.given |= o.differs(&was);
    if let Some(End::Next { back }) = end {
        NEXT.set(FIELDS.with(|f| after(&f.borrow().1[0], o.id, back)));
    }
    OPEN.with(|open| *open.borrow_mut() = Some(o));
    if end == Some(End::Pin) {
        float();
    }
}

/// The picker over the window, where a page has no side to dock it at.
/// Called once a frame, after the last window.
pub(super) fn end(ui: &Ui) {
    if has_side(ui) {
        return;
    }
    let Some(mut o) = OPEN.with(|o| o.borrow().clone()).filter(|o| o.docked) else { return };
    let why = stopped(ui, &o);
    let was = o.clone();
    let name = o.name.clone();
    let (mut at, put) = AT.get();
    let wheel = if o.strip.is_some() { LESS } else { WHEEL };
    let room = Room { wide: W, wheel, swatches: SWATCHES, tabs: true };
    let (end, shut) = pane::floating(ui, "colour", &name, &mut at, W, || {
        crate::paint_probe::pose::colour_drawn(&name, true, o.strip.as_ref().map(|strip| strip.on));
        let _off = crate::ui::kit::touch::disabled::off(ui, why.as_deref());
        o.draw(ui, room)
    });
    AT.set((at, put));
    o.given |= o.differs(&was);
    let stays = !shut || end.flatten() == Some(End::Back) && o.given;
    OPEN.with(|open| *open.borrow_mut() = stays.then_some(o));
}

#[cfg(test)]
mod tests {
    use super::super::stops::Along;
    use super::*;
    use key_curves::{Curve, Key, Keyed};

    fn of(name: &str, kept: Kept, most: f32) -> Of<'_> {
        Of { id: 1, name, kept, most, sheer: false, off: None }
    }

    fn lamp() -> Open {
        Open::new(&of("Lamp", Kept::Light, 100.0), Kept::Light.read([6.0, 3.0, 1.0, 1.0]))
    }

    fn day() -> Open {
        let stops = Keyed::Curve(Curve::new([(0.0, 0.0f32), (12.0, 0.5), (24.0, 1.0)].map(|(at, v)| Key::new(at, [v, v, v, 1.0])).to_vec()).unwrap());
        let laid = Laid { along: Along::HOURS, kept: Kept::Screen, most: 1.0, sheer: false, fixed: false };
        Open::on_stops(&of("Horizon", Kept::Screen, 1.0), Strip::new(laid, &stops, Past::default(), 1))
    }

    /// Brightness under a strength is one product in the numbers kept: the
    /// picker keeps both, so a bar does not jump under the pointer.
    #[test]
    fn a_dim_strong_light_stays_as_it_was_picked() {
        let mut o = lamp();
        let [h, s, _] = o.hsv;
        o.turn([h, s, 0.5]);
        let stored = o.kept.read(o.kept.write(o.now));
        assert!(stored.strength < 6.0, "the numbers kept are the product");
        o.sees(stored);
        assert_eq!((o.hsv[2], o.now.strength), (0.5, 6.0));
        assert_eq!(o.before.strength, 6.0);
    }

    #[test]
    fn a_colour_changed_elsewhere_begins_again() {
        let mut o = lamp();
        let other = Kept::Light.read([0.1, 0.2, 0.9, 1.0]);
        o.sees(other);
        assert_eq!((o.before, o.now), (other, other));
    }

    /// A packed colour comes back a byte to a part: that is not a change.
    #[test]
    fn a_packed_colour_is_still_the_one_picked() {
        let mut o = Open::new(&of("Armour", Kept::Screen, 1.0), Colour::plain([0.5, 0.25, 0.125]));
        o.turn([0.111, 0.222, 0.333]);
        let was = o.hsv;
        o.sees(Colour::plain(o.now.bytes().map(|b| f32::from(b) / 255.0)));
        assert_eq!(o.hsv, was);
    }

    #[test]
    fn a_grey_and_a_black_keep_their_hue() {
        let blue = held([0.0; 3], [0.0, 0.0, 1.0]);
        let grey = held(blue, [0.5; 3]);
        assert_eq!(grey, [blue[0], 0.0, 0.5]);
        assert_eq!(held([blue[0], 0.8, 1.0], [0.0; 3]), [blue[0], 0.8, 0.0]);
        assert_eq!(held([1.0, 1.0, 1.0], [1.0, 0.0, 0.0])[0], 1.0, "red at the bar's far end stays there");
    }

    /// Only what was changed is handed over: a faint colour made fainter
    /// keeps the other three numbers.
    #[test]
    fn how_much_of_it_changes_alone() {
        let was = Colour { alpha: 0.5, ..Colour::plain([0.2, 0.4, 0.6]) };
        let stored = Colour { shown: [0.21, 0.4, 0.6], ..was };
        let mut c = stored;
        assert!(hand_over(was, Colour { alpha: 0.25, ..was }, &mut c));
        assert_eq!(c, Colour { alpha: 0.25, ..stored });
        assert!(!hand_over(was, was, &mut c));
    }

    #[test]
    fn past_white_a_light_grows_stronger_and_no_lighter() {
        let mut o = lamp();
        o.shine(0.5);
        assert_eq!((o.hsv[2], o.now.strength, o.total()), (0.5, 1.0, 0.5));
        o.shine(4.0);
        assert_eq!((o.hsv[2], o.now.strength, o.total()), (1.0, 4.0, 4.0));
        o.shine(1000.0);
        assert_eq!(o.now.strength, 100.0);
    }

    #[test]
    fn before_and_now_change_places_and_back() {
        let mut o = lamp();
        let first = o.now;
        o.show([0.0, 0.0, 1.0]);
        let picked = o.now;
        o.exchange();
        assert_eq!((o.now, o.before), (first, first));
        o.exchange();
        assert_eq!((o.now, o.before), (picked, first));
        o.put_back();
        assert_eq!(o.now, first);
    }

    #[test]
    fn the_stop_in_hand_has_the_colour() {
        let mut o = day();
        assert_eq!((o.now.bytes(), o.before.bytes()), ([128; 3], [128; 3]));
        o.show([1.0, 0.0, 0.0]);
        o.gives_stop();
        let strip = o.strip.as_mut().unwrap();
        assert_eq!(strip.colour().bytes(), [255, 0, 0]);
        strip.on = 2;
        o.takes_stop();
        assert_eq!((o.now.bytes(), o.before.bytes()), ([255; 3], [255; 3]));
        o.exchange();
        assert_eq!(o.strip.as_ref().unwrap().stops, day().strip.unwrap().stops, "the whole gradient as it was");
        o.exchange();
        assert_ne!(o.strip.as_ref().unwrap().stops, day().strip.unwrap().stops);
        o.put_back();
        assert_eq!(o.strip.unwrap().stops, day().strip.unwrap().stops);
    }

    #[test]
    fn tab_goes_round_the_colours_of_one_window() {
        let all = [(1, 7), (2, 9), (3, 7), (4, 7)];
        assert_eq!((after(&all, 1, false), after(&all, 4, false), after(&all, 1, true)), (Some(3), Some(1), Some(4)));
        assert_eq!((after(&all, 2, false), after(&all, 5, false)), (None, None), "alone, or gone");
    }
}
