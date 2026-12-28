//! What the picker's window shows of a colour: the wheel with how strong it
//! is beside it, before and now, a bar for each number it is made of, and
//! its code.
//!
//! The window is one width where it floats and the pane's where it is
//! docked: every part is laid out from [`Room`].

use std::cell::Cell;

use dear_imgui_rs::{FocusedFlags, Key, MouseButton, MouseCursor, Ui, sys};

use super::gradient::squares;
use super::picker::Open;
use super::strip;
use super::swatches::{self, Ask};
use super::value::{Colour, Kept, WARMTH, from_hsv, kelvin, parse, to_hsv, warmth};
use super::wheel::{self, spot, whole};
use super::dropper;
use crate::theme::{self, Paint};
use crate::ui::interact;
use crate::ui::kit::button::Tool;
use crate::ui::kit::field::{Number, TextField};
use crate::ui::kit::icon::Icon;
use crate::ui::kit::layout::{Area, Column, Dock, Edge, Len, Stick, across as cells, column_wide};
use crate::ui::kit::keys as steer;
use crate::ui::kit::menu::{self, MenuRow};
use crate::ui::kit::tabs::switch;
use crate::ui::kit::tips::{Bound, Tip};
use crate::ui::kit::tokens::{self as t, size, space};
use crate::ui::kit::touch::{Touch, fill, fill_value, finish, line, text, tight, touch};

/// The room the parts have.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Room {
    pub wide: f32,
    /// The wheel's side.
    pub wheel: f32,
    /// How tall the swatches can be before they scroll.
    pub swatches: f32,
    /// There is a switch of which numbers the bars are.
    pub tabs: bool,
}

/// Before and Now.
const SIDES: f32 = 28.0;
/// A bar's name before it, itself, and its number after it.
const NAME_W: f32 = 48.0;
const BAR: f32 = 12.0;
const NUMBER_W: f32 = 64.0;
/// The upright bar with the words beside it.
const UPRIGHT: f32 = 20.0;
const UPRIGHT_W: f32 = 64.0;
/// Between the wheel, the upright bar and the tools.
const APART: f32 = 16.0;
const DOCKED_APART: f32 = 12.0;
/// What an arrow moves the wheel's dot or a bar by, of its length; Shift
/// ten times it.
const STEP: f32 = 0.01;

/// How the picker is looked at, which stays from one colour to the next.
#[derive(Clone, Copy, Debug, Default)]
struct Look {
    square: bool,
    /// Its numbers go to 1, not to 255.
    unit: bool,
    /// The bars are hue, richness and light.
    hue: bool,
}

/// What the arrows move in a window nothing was pressed in yet.
pub(super) const FIRST: u32 = 1;

thread_local! {
    static LOOK: Cell<Look> = const { Cell::new(Look { square: false, unit: false, hue: false }) };
    /// The part last pressed: the arrows are its until another press.
    pub(super) static HAND: Cell<u32> = const { Cell::new(FIRST) };
}

/// What a key asks of the window itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    /// Return: it closes, and the colour stays.
    Keep,
    /// Escape: the colour is what it was.
    Back,
    Pin,
    /// Tab: the next colour of the page, or the one before.
    Next { back: bool },
}

/// The part was pressed: the arrows are its.
pub(super) fn pressed(on: &Touch) {
    if on.pressed {
        HAND.set(on.id);
    }
}

/// Whether `press` is meant for the part: it has the keyboard's ring, or it
/// was the last one pressed and nobody steers.
pub(super) fn key(ui: &Ui, on: &Touch, press: Key) -> bool {
    if on.key(ui, press) {
        return true;
    }
    let mine = HAND.get() == on.id && !steer::steering() && crate::ui::kit::touch::posed().is_none();
    if !mine || !ui.is_window_focused() || ui.io().want_text_input() || dropper::on() {
        return false;
    }
    // SAFETY: names the key's owner on the UI thread's context.
    unsafe { sys::igSetKeyOwner(press as sys::ImGuiKey, on.id, 0) };
    ui.is_key_pressed(press)
}

/// Two arrows as a step of a part; with Shift ten of them.
fn arrows(ui: &Ui, on: &Touch, more: Key, less: Key) -> f32 {
    let by = f32::from(i8::from(key(ui, on, more)) - i8::from(key(ui, on, less)));
    by * STEP * if ui.io().key_shift() { 10.0 } else { 1.0 }
}

fn acts() -> bool {
    crate::ui::kit::touch::disabled::off_now().is_none() && crate::ui::kit::touch::posed().is_none()
}

/// The keys of the whole window, while it has the keyboard and nothing is
/// typed in.
pub(super) fn keys(ui: &Ui, o: &mut Open, docked: bool) -> Option<End> {
    let mine = ui.is_window_focused_with_flags(FocusedFlags::ROOT_AND_CHILD_WINDOWS) && !ui.io().want_text_input() && !dropper::on();
    if !mine || crate::ui::kit::touch::posed().is_some() {
        return None;
    }
    let hit = |key| ui.is_key_pressed_with_repeat(key, false);
    if hit(Key::Escape) {
        return Some(End::Back);
    }
    if ui.io().key_super() || ui.io().key_ctrl() {
        if hit(Key::C) {
            copy(ui, o);
        }
        if hit(Key::V) && acts() {
            paste(ui, o);
        }
        return None;
    }
    if ui.io().key_alt() {
        return None;
    }
    if (hit(Key::Enter) || hit(Key::KeypadEnter)) && !steer::steering() {
        return Some(End::Keep);
    }
    if docked && o.strip.is_none() {
        steer::hold_tab();
        if hit(Key::Tab) && !steer::steering() {
            return Some(End::Next { back: ui.io().key_shift() });
        }
    }
    if hit(Key::P) {
        return Some(End::Pin);
    }
    if hit(Key::S) {
        swatches::ask(Ask::Keep(o.now));
    }
    if !acts() {
        return None;
    }
    if hit(Key::E) {
        dropper::start();
    }
    if hit(Key::X) {
        o.exchange();
    }
    let by = f32::from(i8::from(ui.is_key_pressed(Key::RightBracket)) - i8::from(ui.is_key_pressed(Key::LeftBracket)));
    if by != 0.0 {
        let by = by * 2.0 * STEP * if ui.io().key_shift() { 10.0 } else { 1.0 };
        o.shine(unrung((rung(o.total(), o.most) + by).clamp(0.0, 1.0), o.most));
    }
    None
}

/// The colour's code, or the whole gradient.
fn copy(ui: &Ui, o: &Open) {
    match &o.strip {
        Some(s) => strip::copy(s.clip()),
        None => interact::set_system_text(ui, &o.now.hex()),
    }
}

fn paste(ui: &Ui, o: &mut Open) {
    if let Some(s) = &mut o.strip
        && let Ok(clip) = strip::copied(|clip| s.refuses(clip))
    {
        s.wear(&clip);
        o.takes_stop();
        return;
    }
    if let Some(to) = interact::system_text(ui).as_deref().and_then(parse) {
        o.show(to);
    }
}

/// All of it, from the cursor down.
pub(super) fn show(ui: &Ui, o: &mut Open, room: Room) {
    column_wide(ui, room.wide, |body| {
        if ui.is_mouse_clicked(MouseButton::Left) && ui.is_window_hovered() {
            HAND.set(FIRST);
        }
        if let Some(s) = &mut o.strip {
            let on = s.on;
            let was = s.stops.clone();
            body.put(|width| s.show(ui, width));
            if s.on != on || s.stops != was {
                o.takes_stop();
            }
            body.space(space::GROUP);
            body.band(1.0, |area| area.paint(t::LINE));
            body.space(space::EDGE);
        }
        steer::own(o.strip.is_some() && !hand_is_a_colour(), o.strip.is_none() || hand_is_a_colour());
        let was = o.now;
        body.put(|_| top(ui, o, room));
        body.space(space::EDGE);
        body.put(|width| sides(ui, o, width));
        body.space(space::GROUP);
        if room.tabs && o.strip.is_none() {
            body.put(|_| tabs(ui));
        }
        bars(ui, o, body);
        body.put(|width| code(ui, o, width));
        if o.now != was {
            o.gives_stop();
        }
        body.band(1.0, |area| area.paint(t::LINE));
        body.space(space::GROUP);
        body.put(|width| {
            if let Some(s) = &mut o.strip {
                let this = s.clip();
                if let Some(clip) = swatches::gradients(ui, width, room.swatches, &this, |c| s.refuses(c)) {
                    s.wear(&clip);
                    o.takes_stop();
                }
            } else if let Some(c) = swatches::rows(ui, width, room.swatches, o.now) {
                o.take(c);
            }
        });
    });
}

thread_local! {
    /// The wheel's and the bars' part was the last one pressed.
    static COLOURED: Cell<bool> = const { Cell::new(false) };
}

fn hand_is_a_colour() -> bool {
    HAND.get() != FIRST && COLOURED.get()
}

/// The wheel or the square, how strong it is, and the tools.
fn top(ui: &Ui, o: &mut Open, room: Room) {
    let apart = if room.tabs { APART } else { DOCKED_APART };
    let side = room.wheel.min((room.wide - 2.0 * apart - UPRIGHT_W - size::TOOL).max(size::TOOL));
    let toolbar = 4.0 * size::TOOL + 3.0 * space::FIELD;
    let parts = [Len::Is(side), Len::Is(UPRIGHT_W), Len::Is(size::TOOL)];
    cells(ui, [room.wide, side.max(toolbar)], &parts, apart, |n, cell| match n {
        0 => {
            let mut hsv = o.hsv;
            let before = to_hsv(o.before.shown);
            let side = cell.width();
            let moved = if LOOK.get().square { square(ui, side, &mut hsv) } else { round(ui, side, &mut hsv, before) };
            if moved {
                o.turn(hsv);
            }
        }
        1 => upright(ui, o, side),
        _ => tools(ui, o),
    });
}

fn tools(ui: &Ui, o: &mut Open) {
    const LIST: &str = "##colour-look";
    column_wide(ui, size::TOOL, |buttons| {
        buttons.gap(space::FIELD);
        let mut tool = |tool: Tool<'_>| buttons.put(|_| tool.show(ui));
        let drop = Tool::new("colour-dropper", Icon::Dropper, "Dropper", "Takes a colour from anything in the window, the level included")
            .key(Bound::Own("E")).on(dropper::on()).off(dropper::why_not());
        if tool(drop) {
            dropper::start();
        }
        if tool(Tool::new("colour-back", Icon::Undo, "Back to before", "Makes it what it was when the picker opened")) {
            o.put_back();
        }
        if tool(Tool::new("colour-keep", Icon::Star, "Keep in Yours", "Puts the colour with your own, saved with the package").key(Bound::Own("S"))) {
            swatches::ask(Ask::Keep(o.now));
        }
        buttons.put(|_| {
            if Tool::new("colour-look-open", Icon::Settings, "How it shows", "A wheel or a square, and which numbers the bars are").show(ui) {
                menu::open_below(ui, LIST, false);
            }
        });
    });
    let Some(_list) = menu::popup(ui, LIST) else { return };
    let mut look = LOOK.get();
    if MenuRow::new("wheel", "Wheel").does("Hue round, richness out from the middle").radio(!look.square).show(ui) {
        look.square = false;
    }
    if MenuRow::new("square", "Square").does("Richness across, light up").radio(look.square).show(ui) {
        look.square = true;
    }
    menu::rule(ui);
    if MenuRow::new("rgb", "Red green blue").radio(!look.hue).show(ui) {
        look.hue = false;
    }
    if MenuRow::new("hue", "Hue, rich, light").radio(look.hue).show(ui) {
        look.hue = true;
    }
    menu::rule(ui);
    if MenuRow::new("bytes", "Numbers to 255").radio(!look.unit).show(ui) {
        look.unit = false;
    }
    if MenuRow::new("unit", "Numbers to 1").radio(look.unit).show(ui) {
        look.unit = true;
    }
    LOOK.set(look);
}

fn tabs(ui: &Ui) {
    let look = LOOK.get();
    let words = [("Red green blue", "A bar for each of the screen's three lights"), ("Hue, rich, light", "Which colour, how much of it, and how light")];
    if let Some(n) = switch(ui, "colour-bars", &words, usize::from(look.hue)) {
        LOOK.set(Look { hue: n == 1, ..look });
    }
}

/// What was pressed is a part of the colour, not a stop.
fn coloured(on: &Touch) {
    if on.pressed {
        COLOURED.set(true);
    }
    pressed(on);
}

/// Saturation across and brightness up, for the hue in hand.
fn square(ui: &Ui, side: f32, hsv: &mut [f32; 3]) -> bool {
    let tip = Tip::new("Richness and light", "Richness across, light up").key(Bound::Own("Arrows, with Shift further"));
    let on = tight(ui, || touch(ui, "##colour-square-field", [side; 2], &tip));
    first(&on);
    coloured(&on);
    let was = *hsv;
    if on.held && acts() {
        let [x, y] = ui.io().mouse_pos();
        hsv[1] = ((x - on.min[0]) / side).clamp(0.0, 1.0);
        hsv[2] = 1.0 - ((y - on.min[1]) / side).clamp(0.0, 1.0);
    }
    if acts() {
        hsv[1] = (hsv[1] + arrows(ui, &on, Key::RightArrow, Key::LeftArrow)).clamp(0.0, 1.0);
        hsv[2] = (hsv[2] + arrows(ui, &on, Key::UpArrow, Key::DownArrow)).clamp(0.0, 1.0);
    }
    let dl = theme::paint();
    // White to the hue across, then black over it from the top down: the
    // two washes multiply to the colour at every point.
    dl.add_rect_across(on.min, on.max, whole([1.0; 3]), whole(from_hsv([hsv[0], 1.0, 1.0])));
    dl.add_rect_down(on.min, on.max, theme::FLAT_BUTTON, whole([0.0; 3]));
    line(&dl, on.min, on.max, t::FIELD_LINE);
    {
        let _in = dl.clip(on.min, on.max);
        spot(&dl, [on.min[0] + hsv[1] * side, on.min[1] + (1.0 - hsv[2]) * side], from_hsv(*hsv));
    }
    on.ring(ui, &dl, false);
    *hsv != was
}

/// The arrows are this part's until another is pressed.
fn first(on: &Touch) {
    if HAND.get() == FIRST {
        HAND.set(on.id);
        COLOURED.set(true);
    }
}

/// Where a drag to `to` leaves the hue and richness that were `was`: with
/// Shift the hue stays, and with Option the richness.
fn kept(was: [f32; 2], to: [f32; 2], [hue, rich]: [bool; 2]) -> [f32; 2] {
    [if hue { was[0] } else { to[0] }, if rich && !hue { was[1] } else { to[1] }]
}

/// Hue round and richness out, with a line from what it was.
fn round(ui: &Ui, side: f32, hsv: &mut [f32; 3], before: [f32; 3]) -> bool {
    let tip = Tip::new("Hue and richness", "Hue round, richness out. Shift keeps the hue, Option keeps how rich it is").key(Bound::Own("Arrows, with Shift further"));
    let on = tight(ui, || touch(ui, "##colour-wheel-field", [side; 2], &tip));
    first(&on);
    coloured(&on);
    let was = *hsv;
    let r = side * 0.5 - 1.0;
    let centre = [on.min[0] + side * 0.5, on.min[1] + side * 0.5];
    if on.held && acts() {
        let [x, y] = ui.io().mouse_pos();
        let to = wheel::of([x - centre[0], y - centre[1]], r, hsv[0]);
        [hsv[0], hsv[1]] = kept([hsv[0], hsv[1]], to, [ui.io().key_shift(), ui.io().key_alt()]);
    }
    if acts() {
        let by = [arrows(ui, &on, Key::RightArrow, Key::LeftArrow), arrows(ui, &on, Key::DownArrow, Key::UpArrow)];
        if by != [0.0; 2] {
            let [x, y] = wheel::place([0.0; 2], 1.0, [hsv[0], hsv[1]]);
            [hsv[0], hsv[1]] = wheel::of_unit([x + by[0], y + by[1]], hsv[0]);
        }
    }
    let dl = theme::paint();
    // As bright as it goes: how light the colour is has a bar of its own.
    wheel::face(&dl, centre, r, 1.0);
    let (a, b) = (wheel::place(centre, r, [before[0], before[1]]), wheel::place(centre, r, [hsv[0], hsv[1]]));
    if (a[0] - b[0]).hypot(a[1] - b[1]) > 2.0 {
        dl.add_line(a, b, theme::ink(t::MARK_EDGE)).build();
        wheel::ring(&dl, a);
    }
    spot(&dl, b, from_hsv([hsv[0], hsv[1], 1.0]));
    on.ring(ui, &dl, false);
    *hsv != was
}

/// Where white is on the upright bar of a colour that can be stronger.
const WHITE: f32 = 0.6;

/// How far up the bar a colour `total` times as light as white stands, when
/// it can be `most` times: evenly up to white, and by doublings over it.
fn rung(total: f32, most: f32) -> f32 {
    if most <= 1.0 {
        return total.clamp(0.0, 1.0);
    }
    if total <= 1.0 { WHITE * total.max(0.0) } else { (WHITE + (1.0 - WHITE) * total.ln() / most.ln()).min(1.0) }
}

fn unrung(at: f32, most: f32) -> f32 {
    if most <= 1.0 {
        return at;
    }
    if at <= WHITE { at / WHITE } else { most.powf((at - WHITE) / (1.0 - WHITE)) }
}

/// The words beside a bar `tall` high: none, half and white, and as many
/// doublings as there is room for.
fn marks(most: f32, tall: f32) -> Vec<(f32, String)> {
    const EACH: f32 = 14.0;
    let mut out: Vec<(f32, String)> = [(0.0, "none"), (0.5, "half"), (1.0, "white")].map(|(v, w)| (v, w.to_owned())).to_vec();
    if most <= 1.0 {
        return out;
    }
    let room = |a: f32, b: f32| (rung(a, most) - rung(b, most)).abs() * tall >= EACH;
    let mut last = 1.0;
    let mut v = 2.0;
    while v < most {
        if room(v, last) && room(most, v) {
            out.push((v, format!("{v:.0}\u{d7}")));
            last = v;
        }
        v *= 2.0;
    }
    let words = if most.fract() == 0.0 { format!("{most:.0}\u{d7}") } else { format!("{most:.1}\u{d7}") };
    out.push((most, words));
    out
}

/// How strong it is, from nothing past white: how light the colour is up to
/// white, and its strength over it.
fn upright(ui: &Ui, o: &mut Open, tall: f32) {
    let does = if o.most > 1.0 { "How light it is. Past the white line it is stronger than white" } else { "How light it is" };
    let tip = Tip::new("How strong", does).key(Bound::Own("[ and ]"));
    let on = tight(ui, || touch(ui, "##colour-upright", [UPRIGHT, tall], &tip));
    coloured(&on);
    let mut at = rung(o.total(), o.most);
    if on.held && acts() {
        at = 1.0 - ((ui.io().mouse_pos()[1] - on.min[1]) / tall).clamp(0.0, 1.0);
        o.shine(unrung(at, o.most));
    }
    if on.hovered || on.held {
        ui.set_mouse_cursor(Some(MouseCursor::ResizeNS));
    }
    if acts() {
        let by = arrows(ui, &on, Key::UpArrow, Key::DownArrow);
        if by != 0.0 {
            at = (at + by).clamp(0.0, 1.0);
            o.shine(unrung(at, o.most));
        }
    }
    let dl = theme::paint();
    let y = |at: f32| on.max[1] - at * tall;
    let full = from_hsv([o.hsv[0], o.hsv[1], 1.0]);
    let white = if o.most > 1.0 { WHITE } else { 1.0 };
    dl.add_rect_down([on.min[0], y(white)], on.max, whole(full), whole([0.0; 3]));
    if o.most > 1.0 {
        let pale = full.map(|v| v + (1.0 - v) * 0.75);
        dl.add_rect_down(on.min, [on.max[0], y(white)], whole(pale), whole(full));
        fill(&dl, [on.min[0], y(white)], [on.max[0], y(white) + 1.0], t::MARK_EDGE);
    }
    line(&dl, on.min, on.max, t::FIELD_LINE);
    for (v, words) in marks(o.most, tall) {
        let at = y(rung(v, o.most)).clamp(on.min[1], on.max[1] - 1.0).round();
        fill(&dl, [on.max[0], at], [on.max[0] + 4.0, at + 1.0], t::DIM);
        text(ui, &dl, on.max[0] + 6.0, at - size::row() * 0.5, size::row(), UPRIGHT_W - UPRIGHT - 6.0, t::DIM, &words);
    }
    let at = y(at).round();
    handle(&dl, [on.min[0] - 3.0, at - 3.0], [on.max[0] + 3.0, at + 3.0]);
    on.ring(ui, &dl, false);
}

/// The white frame a bar is held by.
fn handle(dl: &Paint, a: [f32; 2], b: [f32; 2]) {
    line(dl, [a[0] - 1.0, a[1] - 1.0], [b[0] + 1.0, b[1] + 1.0], t::MARK_EDGE);
    line(dl, a, b, t::MARK);
    line(dl, [a[0] + 1.0, a[1] + 1.0], [b[0] - 1.0, b[1] - 1.0], t::MARK);
}

/// Words that can be read over `c`: dark ones on a light colour.
fn ink_over(c: Colour) -> [f32; 4] {
    let [r, g, b] = c.shown;
    let light = 0.3 * r + 0.59 * g + 0.11 * b;
    // Seen through, there are grey squares under it.
    if light * c.alpha + 0.45 * (1.0 - c.alpha) > 0.45 { t::ON_LIGHT } else { t::MARK }
}

/// Before and now, side by side. Before is pressed to go back to it.
fn sides(ui: &Ui, o: &mut Open, wide: f32) {
    let words = [o.before.words(), o.current().words()];
    let back = Tip::new("Before", "What it was when the picker opened. Hold it to see that on everything that has the colour, press it to go back").key(Bound::Own("X")).note(&words[0]);
    let now = Tip::new("Now", "What it is now. Drag it on to any colour, or into Yours").note(&words[1]);
    let mut on_before = (false, false, false);
    let current = o.current();
    cells(ui, [wide, SIDES], &[Len::REST; 2], 0.0, |n, cell| {
        let (id, tip, c) = if n == 0 { ("##colour-before", back, o.before) } else { ("##colour-now", now, current) };
        let at = touch(ui, id, cell.size(), &tip);
        let dl = theme::paint();
        let c = Colour { alpha: if o.sheer { c.alpha } else { 1.0 }, ..c };
        if c.alpha < 1.0 {
            squares(&dl, at.min, at.max);
        }
        fill_value(&dl, at.min, at.max, [c.shown[0], c.shown[1], c.shown[2], c.alpha]);
        text(ui, &dl, at.min[0] + space::WORD, at.min[1], SIDES, cell.width() - space::WORD, ink_over(c), tip.name);
        line(&dl, at.min, at.max, t::FIELD_LINE);
        at.ring(ui, &dl, false);
        if n == 0 {
            on_before = (at.pressed, at.held, at.clicked);
        } else {
            swatches::carry(ui, &at, current);
        }
    });
    if !acts() {
        return;
    }
    let (pressed, held, clicked) = on_before;
    if o.is_held() && !held {
        o.let_go(ui.time(), clicked);
    } else if pressed && !clicked {
        o.hold(ui.time());
    } else if clicked {
        o.put_back_colour();
    }
}

/// One bar: its name, its length and its number.
struct Bar<'a> {
    id: &'a str,
    tip: Tip<'a>,
    /// The number at each end, and its places and unit.
    ends: [f32; 2],
    decimals: usize,
    unit: &'a str,
}

impl Bar<'_> {
    /// `along` is how far along it is, 0 to 1, or nothing when it has no
    /// place there; `number` goes from that to what is said and back.
    fn show(&self, ui: &Ui, body: &mut Column<'_>, along: Option<f32>, number: [&dyn Fn(f32) -> f32; 2], paint: impl FnOnce(&Paint, [f32; 2], [f32; 2])) -> Option<f32> {
        let mut to = None;
        let mut paint = Some(paint);
        let parts = [Len::Is(NAME_W), Len::REST, Len::Is(NUMBER_W)];
        body.band(size::PROPERTY, |row| cells(ui, row.size(), &parts, space::FIELD, |n, cell| match n {
            0 => name_at_right(ui, cell, self.tip.name),
            1 => {
                if let Some(paint) = paint.take() {
                    to = self.slider(ui, cell, along, paint);
                }
            }
            _ => {
                let area = cell.stick(Stick::Centre, [cell.width(), size::field()]);
                area.draw(ui, |area| match to.or(along) {
                    Some(v) => {
                        let mut said = number[0](v);
                        let id = format!("colour-{}-number", self.id);
                        if Number::new(&id, self.tip, area.width()).step((self.ends[1] - self.ends[0]) / 200.0, self.decimals).unit(self.unit).show(ui, &mut said) {
                            to = Some(number[1](said).clamp(0.0, 1.0));
                        }
                    }
                    None => crate::ui::kit::words::muted(ui, "none"),
                });
            }
        }));
        to
    }

    fn slider(&self, ui: &Ui, area: Area, along: Option<f32>, paint: impl FnOnce(&Paint, [f32; 2], [f32; 2])) -> Option<f32> {
        let long = area.width();
        let dl = theme::paint();
        let tip = self.tip.key(Bound::Own("Left, Right, with Shift further"));
        let on = tight(ui, || touch(ui, &format!("##colour-{}", self.id), [long, size::PROPERTY], &tip));
        coloured(&on);
        let mut to = None;
        if acts() {
            if on.held {
                to = Some(((ui.io().mouse_pos()[0] - on.min[0]) / long).clamp(0.0, 1.0)).filter(|v| along != Some(*v));
            }
            let by = arrows(ui, &on, Key::RightArrow, Key::LeftArrow);
            if by != 0.0 {
                to = Some((along.unwrap_or(0.5) + by).clamp(0.0, 1.0));
            }
            for (press, end) in [(Key::Home, 0.0), (Key::End, 1.0)] {
                if key(ui, &on, press) {
                    to = Some(end);
                }
            }
        }
        if on.hovered || on.held {
            ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
        }
        let top = on.min[1] + (size::PROPERTY - BAR) * 0.5;
        let (a, b) = ([on.min[0], top], [on.max[0], top + BAR]);
        paint(&dl, a, b);
        line(&dl, a, b, on.ease(t::FIELD_LINE, t::TEXT, t::ACCENT));
        if let Some(along) = to.or(along) {
            let at = (a[0] + along * long).round();
            handle(&dl, [at - 3.0, a[1] - 3.0], [at + 3.0, b[1] + 3.0]);
        }
        finish(ui, &dl, on.min, on.max, on.focused, false);
        to
    }
}

fn name_at_right(ui: &Ui, area: Area, words: &str) {
    let wide = ui.calc_text_size(words)[0].ceil();
    let name = area.stick(Stick::Right, [wide, area.height()]);
    let ([x, y], _) = name.corners();
    text(ui, &theme::paint(), x, y, name.height(), name.width(), t::LABEL, words);
}

/// Where `v` is from `lo` to `hi` when each step is the same share more.
fn share(v: f32, [lo, hi]: [f32; 2]) -> f32 {
    ((v / lo).ln() / (hi / lo).ln()).clamp(0.0, 1.0)
}

fn unshare(at: f32, [lo, hi]: [f32; 2]) -> f32 {
    lo * (hi / lo).powf(at)
}

/// `parts` washes side by side, of the colours `at` gives from end to end.
fn across(dl: &Paint, a: [f32; 2], b: [f32; 2], parts: usize, at: impl Fn(f32) -> [f32; 3]) {
    let long = (b[0] - a[0]) / parts as f32;
    for n in 0..parts {
        let from = a[0] + long * n as f32;
        dl.add_rect_across([from, a[1]], [from + long, b[1]], whole(at(n as f32 / parts as f32)), whole(at((n + 1) as f32 / parts as f32)));
    }
}

fn bars(ui: &Ui, o: &mut Open, body: &mut Column<'_>) {
    let look = LOOK.get();
    let part = |id, tip, unit, most, decimals| Bar { id, tip, ends: [0.0, most], decimals, unit };
    let hundred: [&dyn Fn(f32) -> f32; 2] = [&|v| v * 100.0, &|v| v / 100.0];
    if look.hue {
        let [h, s, v] = o.hsv;
        let hue: [&dyn Fn(f32) -> f32; 2] = [&|v| v * 360.0, &|v| v / 360.0];
        let bar = part("hue", Tip::new("Hue", "Which colour it is, round the wheel from red"), "\u{b0}", 360.0, 0);
        if let Some(to) = bar.show(ui, body, Some(h), hue, |dl, a, b| across(dl, a, b, 6, |h| from_hsv([h, 1.0, 1.0]))) {
            o.turn([to, s, v]);
        }
        let bar = part("rich", Tip::new("Rich", "From grey to the plain colour"), "%", 100.0, 0);
        if let Some(to) = bar.show(ui, body, Some(s), hundred, |dl, a, b| across(dl, a, b, 1, |s| from_hsv([h, s, v]))) {
            o.turn([h, to, v]);
        }
        let bar = part("light", Tip::new("Light", "From black to as light as a screen goes"), "%", 100.0, 0);
        if let Some(to) = bar.show(ui, body, Some(v), hundred, |dl, a, b| across(dl, a, b, 1, |v| from_hsv([h, s, v]))) {
            o.turn([h, s, to]);
        }
    } else {
        let (most, decimals) = if look.unit { (1.0, 3) } else { (255.0, 0) };
        let number: [&dyn Fn(f32) -> f32; 2] = [&|v| v * most, &|v| if look.unit { v } else { v.round() / most }];
        let does = if look.unit { "0 to 1, as the screen shows it" } else { "0 to 255, as the screen shows it" };
        for (n, (id, name)) in [("red", "Red"), ("green", "Green"), ("blue", "Blue")].into_iter().enumerate() {
            let now = o.now.shown;
            let of = |v: f32| [0, 1, 2].map(|i| if i == n { v } else { now[i] });
            let bar = part(id, Tip::new(name, does), "", most, decimals);
            if let Some(to) = bar.show(ui, body, Some(now[n]), number, |dl, a, b| across(dl, a, b, 1, of)) {
                o.show(of(to));
            }
        }
    }
    if o.kept == Kept::Light || o.most > 1.0 {
        let v = o.hsv[2];
        let bar = Bar { id: "warmth", tip: Tip::new("Warmth", "From a candle to a clear sky, in kelvin"), ends: WARMTH, decimals: 0, unit: "K" };
        let words: [&dyn Fn(f32) -> f32; 2] = [&|at| unshare(at, WARMTH), &|v| share(v, WARMTH)];
        let now = kelvin(o.now.shown).map(|k| share(k, WARMTH));
        if let Some(to) = bar.show(ui, body, now, words, |dl, a, b| across(dl, a, b, 16, |at| warmth(unshare(at, WARMTH)))) {
            let [h, s, _] = to_hsv(warmth(unshare(to, WARMTH)));
            // A black light has no warmth to see: it is lit.
            o.turn([h, s, if v > 0.0 { v } else { 1.0 }]);
        }
    }
    if o.sheer {
        let bar = part("alpha", Tip::new("Amount", "How much there is of the colour, from none to all"), "%", 100.0, 0);
        let [r, g, b] = o.now.shown;
        if let Some(to) = bar.show(ui, body, Some(o.now.alpha), hundred, |dl, a, z| {
            squares(dl, a, z);
            dl.add_rect_across(a, z, [r, g, b, 0.0], [r, g, b, 1.0]);
        }) {
            o.now.alpha = to;
        }
    }
}

/// The code with copy and paste, and how many times as strong as white.
fn code(ui: &Ui, o: &mut Open, wide: f32) {
    let label = ui.calc_text_size("Strength")[0].ceil();
    let strength = label + space::FIELD + NUMBER_W;
    let tight = o.most > 1.0 && wide < NAME_W + 2.0 * space::WORD + size::VALUE_ROW_INLINE + 2.0 * size::TOOL + strength;
    column_wide(ui, wide, |body| {
        body.put(|width| code_row(ui, o, width, if tight { None } else { (o.most > 1.0).then_some((label, strength)) }));
        if tight {
            body.band(size::TOOL, |area| strength_row(ui, o, area, label));
        }
    });
}

fn code_row(ui: &Ui, o: &mut Open, wide: f32, strength: Option<(f32, f32)>) {
    let mut row = Dock::new(ui, Area::here(ui, [wide, size::TOOL]));
    row.gap(space::WORD).left(Len::Is(NAME_W), |cell| name_at_right(ui, cell, "Code"));
    let end = strength.map(|(label, width)| (label, row.cut(Edge::Right, Len::Is(width))));
    row.rest().draw(ui, |area| {
        let room = area.width();
        let width = (room - 2.0 * size::TOOL).max(1.0);
        let parts = [Len::Is(width.min(size::FACT_LABEL[0])), Len::Is(size::TOOL), Len::Is(size::TOOL)];
        cells(ui, area.size(), &parts, 0.0, |n, cell| match n {
            0 => {
                cell.stick(Stick::Centre, [cell.width(), size::field()]).draw(ui, |field| {
                    let tip = Tip::new("Code", "Type #RRGGBB, or three numbers to 255 or to 1");
                    let mut hex = o.now.hex();
                    if TextField::new("colour-hex", tip, "#RRGGBB", field.width()).show(ui, &mut hex)
                        && let Some(to) = parse(&hex)
                        && Colour::plain(to).bytes() != o.now.bytes()
                    {
                        o.show(to);
                    }
                });
            }
            1 => {
                if Tool::new("colour-copy", Icon::Copy, "Copy the code", "Puts #RRGGBB on the clipboard").show(ui) {
                    interact::set_system_text(ui, &o.now.hex());
                }
            }
            _ => {
                if Tool::new("colour-paste", Icon::Paste, "Paste a code", "Takes #RRGGBB, or three numbers, from the clipboard").show(ui)
                    && let Some(to) = interact::system_text(ui).as_deref().and_then(parse)
                {
                    o.show(to);
                }
            }
        });
    });
    if let Some((label, area)) = end {
        area.draw(ui, |area| strength_row(ui, o, area, label));
    }
}

fn strength_row(ui: &Ui, o: &mut Open, area: Area, label: f32) {
    let [width, height] = area.size();
    let part = label + space::FIELD + NUMBER_W;
    let slot = area.stick(Stick::Right, [part.min(width), height]);
    slot.draw(ui, |slot| cells(ui, slot.size(), &[Len::Is(label), Len::REST], space::FIELD, |n, cell| {
        if n == 0 {
            name_at_right(ui, cell, "Strength");
        } else {
            cell.stick(Stick::Centre, [cell.width(), size::field()]).draw(ui, |field| {
                let mut to = o.now.strength;
                let tip = Tip::new("Strength", "How many times as strong as white the light is");
                if Number::new("colour-strength", tip, field.width()).ends([1.0, o.most]).step(0.01, 2).unit("\u{d7}").show(ui, &mut to) {
                    o.now.strength = to;
                }
            });
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_on_the_upright_bar_is_the_strength_it_was_for() {
        for most in [1.0_f32, 8.0, 100.0] {
            for total in [0.0, 0.25, 1.0, most * 0.5, most] {
                let total = f32::min(total, most);
                assert!((unrung(rung(total, most), most) - total).abs() <= 1e-4 * total.max(1.0), "{total} of {most}");
            }
        }
        // The drawing's: half is at 0.3 of it, white at 0.6, and 2 a third
        // of the way on to 8.
        assert_eq!((rung(0.5, 8.0), rung(1.0, 8.0)), (0.3, 0.6));
        assert!((rung(2.0, 8.0) - (0.6 + 0.4 / 3.0)).abs() < 1e-6);
    }

    #[test]
    fn the_words_beside_it_have_room() {
        let words = |most, tall| marks(most, tall).into_iter().map(|(_, w)| w).collect::<Vec<_>>();
        assert_eq!(words(1.0, 128.0), ["none", "half", "white"]);
        assert_eq!(words(8.0, 184.0), ["none", "half", "white", "2\u{d7}", "4\u{d7}", "8\u{d7}"]);
        for (most, tall) in [(100.0, 184.0), (16.0, 128.0), (1000.0, 128.0)] {
            let at: Vec<f32> = marks(most, tall).iter().map(|(v, _)| rung(*v, most) * tall).collect();
            assert!(at.windows(2).all(|w| w[1] - w[0] >= 13.9), "{at:?}");
        }
    }

    #[test]
    fn words_are_dark_on_a_light_colour_and_white_on_a_dark_one() {
        let dark = |c: [f32; 3]| ink_over(Colour::plain(c))[0] < 0.5;
        // The two of the drawing that could not be read.
        assert!(dark([1.0, 0.94, 0.84]) && dark([1.0, 0.64, 0.36]));
        assert!(!dark([0.1, 0.2, 0.6]) && !dark([0.0; 3]));
    }

    #[test]
    fn shift_keeps_the_hue_and_option_how_rich_it_is() {
        let (was, to) = ([0.1, 0.4], [0.6, 0.9]);
        assert_eq!(kept(was, to, [false, false]), to);
        assert_eq!(kept(was, to, [true, false]), [0.1, 0.9]);
        assert_eq!(kept(was, to, [false, true]), [0.6, 0.4]);
        assert_eq!(kept(was, to, [true, true]), [0.1, 0.9]);
    }
}
