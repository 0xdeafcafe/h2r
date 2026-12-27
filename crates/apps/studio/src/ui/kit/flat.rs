<<<<<<< HEAD
//! A flat picture with parts that can be taken hold of: a HUD, a menu. It
//! pans and zooms, a press picks the part under it, a drag moves it or, by
//! a grip, sizes it, and what is dragged snaps to the rest. A screen
//! describes the parts ([`Part`]), keeps what is looked at ([`View`]) and
//! does what the picture answers ([`Hit`]); the part changes nothing
//! itself. Places are in the picture's own pixels from its top left, a box
//! as left, top, right, bottom.

use dear_imgui_rs::{FocusedFlags, Key, MouseButton, MouseCursor, TextureId, Ui, sys};

use super::icon::{self, Icon};
use super::tips::{self, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, aside, end_at, fill, label, line, still, text, tight, touch};
use crate::theme::{self, Paint};

/// The zooms the wheel steps through. A fitted picture may stand between.
const ZOOMS: [f32; 12] = [0.25, 0.5, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
/// How much of a pinch is a step of the zoom.
const PINCH: f32 = 0.08;
/// How far a press goes before it is a drag, on the screen.
const SLOP: f32 = 3.0;
/// How near a line a drag snaps to it, on the screen.
const REACH: f32 = 6.0;
/// A grip, across, and the square that takes its press.
const GRIP: f32 = 7.0;
const GRIP_HIT: f32 = 14.0;
/// The room a fitted picture keeps round it.
const EDGE: f32 = 16.0;
/// A dash of a frame, and the gap after it.
const DASH: f32 = 4.0;
/// The dot where a part is held.
const HELD: f32 = 3.0;

/// The side of a box a grip moves: before, neither or after, across and
/// down. Neither twice is the box itself.
type Side = [i8; 2];

const GRIPS: [Side; 8] = [[-1, -1], [0, -1], [1, -1], [1, 0], [1, 1], [0, 1], [-1, 1], [-1, 0]];

/// One thing on the picture. The last of a list is on top.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Part<'a> {
    /// Its own among the parts.
    pub id: &'a str,
    pub name: &'a str,
    /// The line of its tooltip.
    pub does: &'a str,
    pub at: [f32; 4],
    /// Why a drag does not move it.
    pub stays: Option<&'a str>,
    /// Why it has no grips.
    pub keeps: Option<&'a str>,
}

/// A frame that is not a part: the safe area.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame<'a> {
    pub name: &'a str,
    pub at: [f32; 4],
}

/// What was asked of the picture. A drag answers whole boxes as it goes,
/// and `done` with the last, so a screen makes one undo step of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Hit {
    Pick(Option<usize>),
    /// The part's new box.
    Put { part: usize, at: [f32; 4], done: bool },
    /// An arrow: how far to move it, or its right and lower edge. `again`
    /// while the key is held down.
    Nudge { part: usize, by: [i32; 2], sizes: bool, again: bool },
    /// Double clicked, or Return.
    Open(usize),
    /// A right press, on a part or on nothing.
    Menu(Option<usize>),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hand {
    #[default]
    None,
    Pan,
    /// `was` is the part's box when it was pressed, `now` the last one
    /// answered. `again` when it was picked already.
    Take { part: usize, side: Side, from: [f32; 2], was: [f32; 4], now: [f32; 4], moved: bool, again: bool },
}

/// What a picture shows, kept by the screen that shows it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct View {
    /// The place of the picture in the middle of the room.
    at: [f32; 2],
    zoom: f32,
    /// It keeps filling the room until it is zoomed or panned.
    fitted: bool,
    hand: Hand,
    pinch: f32,
    /// What a drag snaps to is snapped to.
    pub snaps: bool,
=======
//! A flat picture, looked at near and far: the sheet a picture is painted
//! on. The wheel and a pinch zoom on the pointer, a drag with Space held or
//! with the middle button moves it, and with the keyboard on it `+` and `-`
//! zoom and `0` fits it. From [`PIXELS_FROM`] points a pixel each pixel is
//! square with a line round it. What a press does is the screen's: the part
//! says which pixel the pointer is on ([`FlatHit`]), and draws what the
//! screen has over the picture ([`Mark`]), whose places are in pixels.

use dear_imgui_rs::{Key, MouseButton, MouseCursor, TextureId, Ui, sys};

use super::tips::{self, Tip};
use super::tokens as t;
use super::touch::{Touch, end_at, fill, label, line, touch};
use crate::theme::{self, Paint};

/// The nearest and the farthest, in points for a pixel.
const ENDS: [f32; 2] = [0.05, 64.0];
/// The zooms a key steps along, and the ones a picture is fitted at: a
/// pixel is as wide as the next one at the whole ones.
const STEPS: [f32; 20] = [0.05, 0.1, 0.25, 0.33, 0.5, 0.67, 0.75, 1.0, 1.25, 1.5, 2.0, 3.0, 4.0, 6.0, 8.0, 12.0, 16.0, 24.0, 32.0, 64.0];
/// How much nearer a notch of the wheel goes.
const WHEEL: f32 = 1.2;
/// From here on the pixels are told apart.
pub(crate) const PIXELS_FROM: f32 = 8.0;
/// The room round a fitted picture.
const EDGE: f32 = 24.0;
/// A dash of the line round what is selected.
const DASH: f32 = 4.0;
/// With more edges than this the line round what is selected is plain.
const DASHED: usize = 2_000;
/// A corner to take hold of, half across, and how near the pointer takes it.
const CORNER: f32 = 4.0;
const CORNER_HIT: f32 = 10.0;
/// How faint the picture is round itself.
const AROUND: f32 = 0.4;

/// How near the picture is, and which pixel of it is in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    zoom: f32,
    mid: [f32; 2],
    /// It is fitted until it is moved or zoomed.
    fits: bool,
>>>>>>> worktree-agent-af64b13582028763c
}

impl Default for View {
    fn default() -> Self {
<<<<<<< HEAD
        Self { at: [0.0; 2], zoom: 1.0, fitted: true, hand: Hand::None, pinch: 0.0, snaps: true }
=======
        Self { zoom: 1.0, mid: [0.0; 2], fits: true }
>>>>>>> worktree-agent-af64b13582028763c
    }
}

impl View {
<<<<<<< HEAD
=======
    /// Points for a pixel.
>>>>>>> worktree-agent-af64b13582028763c
    pub(crate) fn zoom(&self) -> f32 {
        self.zoom
    }

<<<<<<< HEAD
    /// Let it fill the room.
    pub(crate) fn fit(&mut self) {
        self.fitted = true;
    }

    /// A pixel of it to a point of the window.
    pub(crate) fn whole(&mut self) {
        (self.zoom, self.fitted) = (1.0, false);
    }

    /// A part is being dragged.
    pub(crate) fn drags(&self) -> bool {
        matches!(self.hand, Hand::Take { moved: true, .. })
    }

    /// Stand so that `size` fills `room`, while it is fitted.
    fn settle(&mut self, size: [f32; 2], room: [f32; 2]) {
        if self.fitted {
            self.at = size.map(|v| v * 0.5);
            let fits = [0, 1].map(|i| (room[i] - 2.0 * EDGE).max(1.0) / size[i].max(1.0));
            self.zoom = fits[0].min(fits[1]).clamp(ZOOMS[0], ZOOMS[ZOOMS.len() - 1]);
        }
    }

    /// The place of the picture at `p` from the room's corner.
    fn place(&self, p: [f32; 2], room: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.at[i] + (p[i] - room[i] * 0.5) / self.zoom)
    }

    /// Zoom by `steps`, what is `p` from the room's corner staying there.
    fn zoom_at(&mut self, steps: i32, p: [f32; 2], room: [f32; 2]) {
        let keep = self.place(p, room);
        for _ in 0..steps.unsigned_abs() {
            let next = if steps > 0 { ZOOMS.iter().find(|z| **z > self.zoom * 1.001) } else { ZOOMS.iter().rev().find(|z| **z < self.zoom * 0.999) };
            self.zoom = next.copied().unwrap_or(self.zoom);
        }
        self.at = [0, 1].map(|i| keep[i] - (p[i] - room[i] * 0.5) / self.zoom);
        self.fitted = false;
    }
}

fn holds(at: &[f32; 4], p: [f32; 2]) -> bool {
    p[0] >= at[0] && p[0] < at[2] && p[1] >= at[1] && p[1] < at[3]
}

/// The box `was` with its `side` moved by `by`, never less than a pixel.
fn moved(was: [f32; 4], side: Side, by: [f32; 2]) -> [f32; 4] {
    let mut at = was;
    for i in 0..2 {
        match side[i] {
            _ if side == [0, 0] => {
                at[i] += by[i];
                at[i + 2] += by[i];
            }
            -1 => at[i] = (at[i] + by[i]).min(at[i + 2] - 1.0),
            1 => at[i + 2] = (at[i + 2] + by[i]).max(at[i] + 1.0),
            _ => {}
        }
    }
    at
}

/// `at` with the edges `side` moves brought onto the nearest line of
/// `others` within `reach`, and the lines it is on. A box moved whole snaps
/// by its edges and its middle.
fn snapped(at: [f32; 4], side: Side, others: &[[f32; 4]], reach: f32) -> ([f32; 4], [Option<f32>; 2]) {
    let mut out = at;
    let mut lines = [None; 2];
    for i in 0..2 {
        let whole = side == [0, 0];
        let own: Vec<f32> = match side[i] {
            _ if whole => vec![at[i], at[i + 2], (at[i] + at[i + 2]) * 0.5],
            -1 => vec![at[i]],
            1 => vec![at[i + 2]],
            _ => continue,
        };
        let mut best: Option<(f32, f32)> = None;
        for other in others {
            for to in [other[i], other[i + 2], (other[i] + other[i + 2]) * 0.5] {
                for from in &own {
                    let by = to - from;
                    // A middle may be half a pixel off: a piece is not.
                    if by.abs() <= reach && by.fract() == 0.0 && best.is_none_or(|(b, _)| by.abs() < b.abs()) {
                        best = Some((by, to));
                    }
                }
            }
        }
        if let Some((by, to)) = best {
            let next = moved(out, if whole { [0, 0] } else { side }, if i == 0 { [by, 0.0] } else { [0.0, by] });
            // An edge that would cross the other one stays where it is.
            let on = if side[i] < 0 { next[i] } else { next[i + 2] };
            if whole || (on - to).abs() < 0.5 {
                out = next;
                lines[i] = Some(to);
            }
        }
    }
    (out, lines)
}

/// The next part a press on the same place takes: the one beneath `picked`,
/// round to the top one again. `under` has the top one first.
fn beneath(under: &[usize], picked: usize) -> Option<usize> {
    let at = under.iter().position(|p| *p == picked)?;
    under.get((at + 1) % under.len()).copied().filter(|p| *p != picked)
}

/// Where the picture lies on the screen.
#[derive(Clone, Copy)]
struct Place {
    corner: [f32; 2],
    room: [f32; 2],
    at: [f32; 2],
    zoom: f32,
}

impl Place {
    fn to(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| (self.corner[i] + self.room[i] * 0.5 + (p[i] - self.at[i]) * self.zoom).round())
    }

    fn rect(&self, at: &[f32; 4]) -> ([f32; 2], [f32; 2]) {
        (self.to([at[0], at[1]]), self.to([at[2], at[3]]))
    }
}

pub(crate) struct Flat<'a> {
    pub id: &'a str,
    /// The picture, or while there is none why.
    pub picture: Option<TextureId>,
    pub words: &'a str,
    /// Its size in its own pixels.
    pub size: [f32; 2],
    pub parts: &'a [Part<'a>],
    pub picked: Option<usize>,
    pub frames: &'a [Frame<'a>],
    /// A thin line round every part.
    pub outlines: bool,
    /// From where the picked part is counted, to where it is.
    pub held: Option<[[f32; 2]; 2]>,
}

impl Flat<'_> {
    /// The picture in `room` points.
    pub(crate) fn show(&self, ui: &Ui, room: [f32; 2], view: &mut View) -> Vec<Hit> {
        let mut hits = Vec::new();
        let room = room.map(|v| v.max(1.0));
        view.settle(self.size, room);
        if let Hand::Take { part, .. } = view.hand
            && part >= self.parts.len()
        {
            view.hand = Hand::None;
        }
        tight(ui, || still(ui, &format!("##{}-room", self.id), room, || self.draw(ui, room, view, &mut hits)));
        hits
    }

    /// The parts at `p`, the top one first.
    fn under(&self, p: [f32; 2]) -> Vec<usize> {
        (0..self.parts.len()).rev().filter(|i| holds(&self.parts[*i].at, p)).collect()
    }

    fn draw(&self, ui: &Ui, room: [f32; 2], view: &mut View, hits: &mut Vec<Hit>) {
        let corner = ui.window_pos();
        let live = theme::posed().is_none() && theme::off_now().is_none();
        let mouse = ui.io().mouse_pos();
        let from_corner = [mouse[0] - corner[0], mouse[1] - corner[1]];
        if live && ui.is_window_hovered() {
            let wheel = ui.io().mouse_wheel();
            view.pinch += crate::ui::interact::pinch_take() / PINCH;
            let steps = if wheel == 0.0 { view.pinch.trunc() as i32 } else { wheel.signum() as i32 };
            if steps != 0 {
                view.pinch = 0.0;
                view.zoom_at(steps, from_corner, room);
            }
        }
        let place = Place { corner, room, at: view.at, zoom: view.zoom };
        let at = view.place(from_corner, room);

        // The first laid has the press: the grips, then the top part down.
        let grips = self.touch_grips(ui, &place);
        let parts = self.touch_parts(ui, &place);
        ui.set_cursor_screen_pos(corner);
        let sheet = aside(ui, || touch(ui, &format!("##{}", self.id), room, &Tip::new("Picture", "A press picks a piece")));
        if sheet.hovered {
            tips::withdraw();
        }
        let mut lines = [None; 2];
        if live {
            self.press(ui, view, at, mouse, &grips, &parts, &sheet, hits);
            lines = self.drag(ui, view, at, mouse, hits);
            self.keys(ui, view, sheet.id, hits);
        }

        let dl = theme::paint();
        let _in = dl.clip(corner, [corner[0] + room[0], corner[1] + room[1]]);
        fill(&dl, corner, [corner[0] + room[0], corner[1] + room[1]], t::DOCUMENT);
        let (a, b) = place.rect(&[0.0, 0.0, self.size[0], self.size[1]]);
        fill(&dl, a, b, t::WELL);
        match self.picture {
            Some(picture) => ui.get_window_draw_list().add_image(picture, a, b, [0.0; 2], [1.0; 2], theme::ink([1.0; 4])),
            None => self.nothing(ui, &dl, corner, room),
        }
        line(&dl, [a[0] - 1.0, a[1] - 1.0], [b[0] + 1.0, b[1] + 1.0], t::LINE);
        for frame in self.frames {
            self.paint_frame(ui, &dl, &place, frame);
        }
        let hovered = parts.iter().find(|(_, on)| on.hovered).map(|(i, _)| *i);
        self.paint_parts(&dl, &place, hovered, &grips);
        for (i, to) in lines.into_iter().enumerate() {
            let Some(to) = to else { continue };
            let p = place.to([to, to]);
            let ends = if i == 0 { [[p[0], a[1]], [p[0], b[1]]] } else { [[a[0], p[1]], [b[0], p[1]]] };
            dl.add_line(ends[0], ends[1], theme::ink(t::LINK)).build();
        }
        if view.hand != Hand::None {
            crate::perf::keep_drawing("flat picture");
        }
        end_at(ui, corner);
    }

    fn nothing(&self, ui: &Ui, dl: &Paint, corner: [f32; 2], room: [f32; 2]) {
        const SIDE: f32 = 24.0;
        let mid = [0, 1].map(|i| corner[i] + room[i] * 0.5);
        icon::draw_at(ui, Icon::Picture, [(mid[0] - SIDE * 0.5).floor(), (mid[1] - SIDE).floor()], SIDE, 0.6);
        let wide = room[0] - 2.0 * space::EDGE;
        let words = theme::fit(ui, self.words, wide);
        let x = (mid[0] - ui.calc_text_size(&words)[0] * 0.5).floor();
        text(ui, dl, x, mid[1] + space::ICON, size::ROW, wide, t::DIM, &words);
    }

    /// The part that is picked, where a drag has put it.
    fn picked(&self) -> Option<(usize, &Part<'_>)> {
        let i = self.picked?;
        Some((i, self.parts.get(i)?))
    }

    fn touch_grips(&self, ui: &Ui, place: &Place) -> Vec<(Side, Touch)> {
        let Some((_, part)) = self.picked().filter(|(_, p)| p.keeps.is_none()) else { return Vec::new() };
        let (a, b) = place.rect(&part.at);
        let tip = Tip::new("Size", "Drag to size it. Command does not snap");
        aside(ui, || {
            GRIPS
                .iter()
                .map(|side| {
                    let c = grip_at(a, b, *side);
                    ui.set_cursor_screen_pos(c.map(|v| v - GRIP_HIT * 0.5));
                    let on = touch(ui, &format!("##{}-grip-{}-{}", self.id, side[0], side[1]), [GRIP_HIT; 2], &tip);
                    if on.hovered || on.held {
                        ui.set_mouse_cursor(Some(match side {
                            [0, _] => MouseCursor::ResizeNS,
                            [_, 0] => MouseCursor::ResizeEW,
                            [x, y] if x == y => MouseCursor::ResizeNWSE,
                            _ => MouseCursor::ResizeNESW,
                        }));
                    }
                    (*side, on)
                })
                .collect()
        })
    }

    fn touch_parts(&self, ui: &Ui, place: &Place) -> Vec<(usize, Touch)> {
        let end = [0, 1].map(|i| place.corner[i] + place.room[i]);
        aside(ui, || {
            (0..self.parts.len())
                .rev()
                .filter_map(|i| {
                    let part = &self.parts[i];
                    let (a, b) = place.rect(&part.at);
                    let (a, b) = ([0, 1].map(|n| a[n].max(place.corner[n])), [0, 1].map(|n| b[n].min(end[n])));
                    if b[0] <= a[0] || b[1] <= a[1] {
                        return None;
                    }
                    ui.set_cursor_screen_pos(a);
                    let tip = Tip::new(part.name, part.does).note(part.stays.unwrap_or(""));
                    let on = touch(ui, &label(part.name, &format!("{}-{}", self.id, part.id)), [b[0] - a[0], b[1] - a[1]], &tip);
                    if on.hovered {
                        ui.set_mouse_cursor(Some(if part.stays.is_none() { MouseCursor::ResizeAll } else { MouseCursor::Arrow }));
                    }
                    Some((i, on))
                })
                .collect()
        })
    }

    /// The presses that begin something.
    #[allow(clippy::too_many_arguments)]
    fn press(&self, ui: &Ui, view: &mut View, at: [f32; 2], mouse: [f32; 2], grips: &[(Side, Touch)], parts: &[(usize, Touch)], sheet: &Touch, hits: &mut Vec<Hit>) {
        if !ui.is_window_hovered() || view.hand != Hand::None {
            return;
        }
        let pressed = sheet.pressed || parts.iter().any(|(_, on)| on.pressed);
        if ui.is_mouse_clicked(MouseButton::Middle) || pressed && ui.is_key_down(Key::Space) {
            view.hand = Hand::Pan;
            return;
        }
        let under = self.under(at);
        // The one picked keeps the press though another lies over it.
        let own = self.picked.filter(|p| under.contains(p));
        if ui.is_mouse_clicked(MouseButton::Right) {
            let on = own.or(under.first().copied());
            if on.is_some() && on != self.picked {
                hits.push(Hit::Pick(on));
            }
            hits.push(Hit::Menu(on));
            return;
        }
        if let (Some((side, _)), Some((part, p))) = (grips.iter().find(|(_, on)| on.pressed), self.picked()) {
            view.hand = Hand::Take { part, side: *side, from: mouse, was: p.at, now: p.at, moved: false, again: false };
            return;
        }
        if !pressed {
            return;
        }
        let Some(part) = own.or(under.first().copied()) else {
            if self.picked.is_some() {
                hits.push(Hit::Pick(None));
            }
            return;
        };
        if ui.is_mouse_double_clicked(MouseButton::Left) && own.is_some() {
            hits.push(Hit::Open(part));
            return;
        }
        if own.is_none() {
            hits.push(Hit::Pick(Some(part)));
        }
        let was = self.parts[part].at;
        view.hand = Hand::Take { part, side: [0, 0], from: mouse, was, now: was, moved: false, again: own.is_some() };
    }

    /// The drag in hand, and the lines it has snapped to.
    fn drag(&self, ui: &Ui, view: &mut View, at: [f32; 2], mouse: [f32; 2], hits: &mut Vec<Hit>) -> [Option<f32>; 2] {
        match view.hand {
            Hand::None => [None; 2],
            Hand::Pan => {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
                let by = ui.io().mouse_delta();
                view.at = [0, 1].map(|i| view.at[i] - by[i] / view.zoom);
                view.fitted &= by == [0.0; 2];
                if !ui.is_mouse_down(MouseButton::Middle) && !ui.is_mouse_down(MouseButton::Left) {
                    view.hand = Hand::None;
                }
                [None; 2]
            }
            Hand::Take { part, side, from, was, mut now, mut moved, again } => {
                let far = [0, 1].map(|i| mouse[i] - from[i]);
                let stays = side == [0, 0] && self.parts[part].stays.is_some();
                let mut lines = [None; 2];
                if ui.is_mouse_down(MouseButton::Left) {
                    moved |= !stays && far[0].abs().max(far[1].abs()) > SLOP;
                    if moved {
                        let (to, on) = self.dragged(ui, view, (part, side), was, far);
                        lines = on;
                        if to != now {
                            now = to;
                            hits.push(Hit::Put { part, at: now, done: false });
                        }
                    }
                    view.hand = Hand::Take { part, side, from, was, now, moved, again };
                    return lines;
                }
                view.hand = Hand::None;
                if moved {
                    hits.push(Hit::Put { part, at: now, done: true });
                } else if again && let Some(next) = beneath(&self.under(at), part) {
                    hits.push(Hit::Pick(Some(next)));
                }
                lines
            }
        }
    }

    /// Where the drag of `side` by `far` points puts the part.
    fn dragged(&self, ui: &Ui, view: &View, (part, side): (usize, Side), was: [f32; 4], far: [f32; 2]) -> ([f32; 4], [Option<f32>; 2]) {
        let mut by = far.map(|v| (v / view.zoom).round());
        if ui.io().key_shift() && side == [0, 0] {
            by[usize::from(by[0].abs() >= by[1].abs())] = 0.0;
        }
        let at = moved(was, side, by);
        let free = ui.io().key_super() || ui.io().key_ctrl();
        if !view.snaps || free {
            return (at, [None; 2]);
        }
        let mut others: Vec<[f32; 4]> = self.parts.iter().enumerate().filter(|(i, _)| *i != part).map(|(_, p)| p.at).collect();
        others.extend(self.frames.iter().map(|f| f.at));
        others.push([0.0, 0.0, self.size[0], self.size[1]]);
        snapped(at, side, &others, (REACH / view.zoom).max(1.0))
    }

    fn keys(&self, ui: &Ui, view: &mut View, owner: u32, hits: &mut Vec<Hit>) {
        if !ui.is_window_focused_with_flags(FocusedFlags::CHILD_WINDOWS) || ui.io().want_text_input() {
            return;
        }
        let own = |key: Key| {
            // SAFETY: names the key's owner on the UI thread's context, so
            // it does not also move the keyboard's ring.
            unsafe { sys::igSetKeyOwner(key as sys::ImGuiKey, owner, 0) };
            ui.is_key_pressed(key)
        };
        let io = ui.io();
        let (shift, alt, command) = (io.key_shift(), io.key_alt(), io.key_super() || io.key_ctrl());
        if let Hand::Take { part, was, moved: true, .. } = view.hand {
            if own(Key::Escape) {
                view.hand = Hand::None;
                hits.push(Hit::Put { part, at: was, done: true });
            }
            return;
        }
        if command {
            return;
        }
        if !alt && ui.is_key_pressed(Key::F) {
            view.fit();
        }
        if !alt && ui.is_key_pressed(Key::Key0) {
            view.whole();
        }
        let Some((part, p)) = self.picked() else {
            if own(Key::Enter) && !self.parts.is_empty() {
                hits.push(Hit::Pick(Some(0)));
            }
            return;
        };
        if own(Key::Escape) {
            hits.push(Hit::Pick(None));
        }
        if own(Key::Enter) {
            hits.push(Hit::Open(part));
        }
        if own(Key::Tab) {
            let n = self.parts.len();
            hits.push(Hit::Pick(Some(if shift { part + n - 1 } else { part + 1 } % n)));
        }
        let far = if shift { 10 } else { 1 };
        for (key, by) in [(Key::LeftArrow, [-far, 0]), (Key::RightArrow, [far, 0]), (Key::UpArrow, [0, -far]), (Key::DownArrow, [0, far])] {
            if own(key) && if alt { p.keeps } else { p.stays }.is_none() {
                hits.push(Hit::Nudge { part, by, sizes: alt, again: !ui.is_key_pressed_with_repeat(key, false) });
            }
        }
    }

    fn paint_frame(&self, ui: &Ui, dl: &Paint, place: &Place, frame: &Frame<'_>) {
        let (a, b) = place.rect(&frame.at);
        let ink = theme::ink(t::LABEL);
        for (i, along) in [(0, [a, [b[0], a[1]]]), (0, [[a[0], b[1]], b]), (1, [a, [a[0], b[1]]]), (1, [[b[0], a[1]], b])] {
            let [from, to] = along;
            let mut p = from[i];
            while p < to[i] {
                let end = (p + DASH).min(to[i]);
                let (mut x, mut y) = (from, from);
                (x[i], y[i]) = (p, end);
                dl.add_line(x, y, ink).build();
                p += 2.0 * DASH;
            }
        }
        text(ui, dl, a[0] + space::ICON, a[1], size::ROW, b[0] - a[0] - 2.0 * space::ICON, t::LABEL, frame.name);
    }

    fn paint_parts(&self, dl: &Paint, place: &Place, hovered: Option<usize>, grips: &[(Side, Touch)]) {
        for (i, part) in self.parts.iter().enumerate() {
            let near = hovered == Some(i);
            if self.picked == Some(i) || !(near || self.outlines) {
                continue;
            }
            let (a, b) = place.rect(&part.at);
            line(dl, a, b, if near { t::TEXT } else { t::DIM });
        }
        if let Some([from, to]) = self.held {
            let (from, to) = (place.to(from), place.to(to));
            dl.add_line(from, to, theme::ink(t::GOLD)).build();
            dl.add_circle(from, HELD, theme::ink(t::GOLD)).filled(true).build();
        }
        let Some((_, part)) = self.picked() else { return };
        let (a, b) = place.rect(&part.at);
        dl.add_rect(a, b, theme::ink(t::ACCENT)).thickness(2.0).build();
        for (side, on) in grips {
            let c = grip_at(a, b, *side);
            let half = GRIP * 0.5;
            let (p, q) = (c.map(|v| (v - half).round()), c.map(|v| (v + half).round()));
            fill(dl, p, q, on.ease(t::TEXT, t::LINK, t::ACCENT));
            line(dl, p, q, t::ACCENT);
        }
    }
}

/// The middle of the grip of `side` of the box `a`..`b`.
fn grip_at(a: [f32; 2], b: [f32; 2], side: Side) -> [f32; 2] {
    [0, 1].map(|i| match side[i] {
        -1 => a[i],
        0 => (a[i] + b[i]) * 0.5,
        _ => b[i],
    })
=======
    /// All of it in sight, until it is moved.
    pub(crate) fn fit(&mut self) {
        self.fits = true;
    }

    /// A pixel to a point, the middle where it is.
    pub(crate) fn full(&mut self) {
        (self.zoom, self.fits) = (1.0, false);
    }

    /// The next zoom of [`STEPS`], the middle where it is.
    pub(crate) fn step(&mut self, nearer: bool) {
        let next = if nearer { STEPS.iter().find(|z| **z > self.zoom * 1.001) } else { STEPS.iter().rfind(|z| **z < self.zoom * 0.999) };
        self.zoom = next.copied().unwrap_or(self.zoom);
        self.fits = false;
    }

    /// `by` times as near, with pixel `keep` where it is on the screen.
    fn nearer(&mut self, by: f32, keep: [f32; 2]) {
        let to = (self.zoom * by).clamp(ENDS[0], ENDS[1]);
        let left = self.zoom / to;
        self.mid = [0, 1].map(|i| keep[i] + (self.mid[i] - keep[i]) * left);
        (self.zoom, self.fits) = (to, false);
    }

    /// Fitted to `room`, when it is; and never so far aside that none of
    /// the picture is in sight.
    fn settle(&mut self, size: [f32; 2], room: [f32; 2]) {
        if self.fits {
            let most = [0, 1].map(|i| (room[i] - 2.0 * EDGE).max(1.0) / size[i].max(1.0));
            let most = most[0].min(most[1]);
            self.zoom = STEPS.iter().rfind(|z| **z <= most).copied().unwrap_or(ENDS[0]);
            self.mid = size.map(|s| s * 0.5);
        }
        self.mid = [0, 1].map(|i| self.mid[i].clamp(0.0, size[i]));
    }
}

/// Something over the picture, placed in its pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mark<'a> {
    /// A brush: its edge, and where it stops painting whole.
    Ring { at: [f32; 2], across: f32, whole: f32 },
    /// The line round what is selected, by its edges.
    Dashes(&'a [[[f32; 2]; 2]]),
    Line { from: [f32; 2], to: [f32; 2], ink: [f32; 4] },
    /// Something to take hold of ([`Lies::on_corner`]).
    Corner { at: [f32; 2], held: bool },
    /// Where a copy is read from.
    Cross([f32; 2]),
    /// Another picture on it, by its corners from the top left round.
    Face { picture: TextureId, corners: [[f32; 2]; 4], ink: [f32; 4] },
}

/// Where the picture lies on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Lies {
    /// Its top left corner.
    corner: [f32; 2],
    /// Points for a pixel.
    pub zoom: f32,
}

impl Lies {
    /// The pixel, and the part of it, at `p` on the screen.
    pub(crate) fn pixel(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| (p[i] - self.corner[i]) / self.zoom)
    }

    pub(crate) fn screen(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| self.corner[i] + p[i] * self.zoom)
    }

    /// Whether a pointer on pixel `p` takes the corner at `at`.
    pub(crate) fn on_corner(&self, at: [f32; 2], p: [f32; 2]) -> bool {
        (0..2).all(|i| (at[i] - p[i]).abs() * self.zoom <= CORNER_HIT)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct FlatHit {
    /// The pixel under the pointer, and the part of it. It goes on past the
    /// picture's edges.
    pub at: [f32; 2],
    pub lies: Lies,
    pub touch: Touch,
    /// The drag moves the picture: it is no press of a tool.
    pub moving: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Flat<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    pub picture: Option<TextureId>,
    /// In pixels.
    pub size: [u32; 2],
    /// Drawn round itself, as it is when it repeats.
    pub around: bool,
    /// Lines every so many pixels.
    pub grid: Option<f32>,
}

impl Flat<'_> {
    /// Draw it over `room`. `marks` are what is over it, worked out from
    /// where the pointer is this frame.
    pub(crate) fn show<'m>(&self, ui: &Ui, room: [f32; 2], view: &mut View, marks: impl FnOnce(&FlatHit) -> Vec<Mark<'m>>) -> FlatHit {
        let size = self.size.map(|s| s as f32);
        view.settle(size, room);
        let on = touch(ui, &label("", self.id), room, &self.tip);
        let live = theme::posed().is_none() && theme::off_now().is_none();
        let moving = live && self.steer(ui, &on, view, room);
        view.settle(size, room);
        let lies = lies(view, on.min, room);
        let hit = FlatHit { at: lies.pixel(ui.io().mouse_pos()), lies, touch: on, moving };
        if on.hovered {
            // What the pointer is on is what the page says, not a tip.
            tips::withdraw();
        }
        let dl = theme::paint();
        fill(&dl, on.min, on.max, t::DOCUMENT);
        {
            let _in = dl.clip(on.min, on.max);
            self.paint(ui, &dl, &lies, &on);
            for mark in marks(&hit) {
                paint_mark(ui, &dl, &lies, &on, &mark);
            }
        }
        on.ring(ui, &dl, false);
        end_at(ui, [on.min[0], on.max[1]]);
        hit
    }

    /// Whether the pointer moves the picture this frame.
    fn steer(&self, ui: &Ui, on: &Touch, view: &mut View, room: [f32; 2]) -> bool {
        let io = ui.io();
        if on.hovered {
            // SAFETY: names the wheel's owner on the UI thread's context, so
            // the window round it does not scroll as well.
            unsafe { sys::igSetKeyOwner(sys::ImGuiKey_MouseWheelY as sys::ImGuiKey, on.id, 0) };
            let by = WHEEL.powf(io.mouse_wheel()) * (1.0 + crate::ui::interact::pinch_take()).max(0.1);
            if by != 1.0 {
                view.nearer(by, lies(view, on.min, room).pixel(io.mouse_pos()));
            }
        }
        for (keys, nearer) in [([Key::Equal, Key::KeypadAdd], true), ([Key::Minus, Key::KeypadSubtract], false)] {
            if keys.iter().any(|k| on.key(ui, *k)) {
                view.step(nearer);
            }
        }
        let space = ui.is_key_down(Key::Space) && !io.want_text_input();
        let middle = on.hovered && ui.is_mouse_down(MouseButton::Middle);
        let moving = middle || space && (on.held || on.hovered);
        if moving {
            ui.set_mouse_cursor(Some(MouseCursor::Hand));
        }
        if middle || space && on.held {
            let by = io.mouse_delta();
            if by != [0.0; 2] {
                view.mid = [0, 1].map(|i| view.mid[i] - by[i] / view.zoom);
                view.fits = false;
            }
        } else if on.focused {
            for (key, along) in [(Key::LeftArrow, [-1.0, 0.0]), (Key::RightArrow, [1.0, 0.0]), (Key::UpArrow, [0.0, -1.0]), (Key::DownArrow, [0.0, 1.0])] {
                if on.key(ui, key) {
                    view.mid = [0, 1].map(|i| view.mid[i] + along[i] * room[i] * 0.1 / view.zoom);
                    view.fits = false;
                }
            }
        }
        moving
    }

    fn paint(&self, ui: &Ui, dl: &Paint, lies: &Lies, on: &Touch) {
        let size = self.size.map(|s| s as f32);
        let (a, b) = (lies.screen([0.0; 2]), lies.screen(size));
        let Some(picture) = self.picture else {
            fill(dl, a, b, t::WELL);
            line(dl, a, b, t::LINE);
            return;
        };
        let wide = [b[0] - a[0], b[1] - a[1]];
        let sharp = lies.zoom >= 2.0 && has_samplers();
        {
            let draw = ui.get_window_draw_list();
            if sharp {
                draw.set_sampler_nearest();
            }
            for (x, y) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)].into_iter().filter(|_| self.around) {
                let at = [a[0] + x * wide[0], a[1] + y * wide[1]];
                draw.add_image(picture, at, [at[0] + wide[0], at[1] + wide[1]], [0.0; 2], [1.0; 2], theme::ink([1.0, 1.0, 1.0, AROUND]));
            }
            draw.add_image(picture, a, b, [0.0; 2], [1.0; 2], theme::ink([1.0; 4]));
            if sharp {
                draw.set_sampler_linear();
            }
        }
        if lies.zoom >= PIXELS_FROM {
            self.rule(dl, lies, on, 1.0, t::SHADE);
        }
        if let Some(every) = self.grid.filter(|e| *e * lies.zoom >= 4.0) {
            self.rule(dl, lies, on, every, theme::faded(t::LINK, 0.35));
        }
        dl.add_rect([a[0] - 1.0, a[1] - 1.0], [b[0] + 1.0, b[1] + 1.0], theme::ink(t::LINE)).build();
    }

    /// Lines over the picture, `every` so many pixels, where it is in sight.
    fn rule(&self, dl: &Paint, lies: &Lies, on: &Touch, every: f32, ink: [f32; 4]) {
        let (from, to) = (lies.pixel(on.min), lies.pixel(on.max));
        for i in 0..2 {
            let other = 1 - i;
            let long = self.size[other] as f32;
            let first = (from[i].max(0.0) / every).ceil() as u32;
            let last = (to[i].min(self.size[i] as f32) / every).floor().max(0.0) as u32;
            for n in first..=last {
                let mut p = [[0.0; 2]; 2];
                p[0][i] = n as f32 * every;
                p[1][i] = p[0][i];
                p[1][other] = long;
                dl.add_line(lies.screen(p[0]), lies.screen(p[1]), theme::ink(ink)).build();
            }
        }
    }
}

/// Where a picture lies that is looked at as `view` says, in `room` from
/// `corner`. It is put on whole points, so no pixel is smeared.
fn lies(view: &View, corner: [f32; 2], room: [f32; 2]) -> Lies {
    Lies { corner: [0, 1].map(|i| (corner[i] + room[i] * 0.5 - view.mid[i] * view.zoom).round()), zoom: view.zoom }
}

/// Whether what draws the window can show a picture unsmoothed. A test's
/// own may not.
fn has_samplers() -> bool {
    // SAFETY: reads the UI thread's own platform table.
    unsafe {
        let io = sys::igGetPlatformIO_Nil();
        !io.is_null() && (*io).DrawCallback_SetSamplerNearest.is_some() && (*io).DrawCallback_SetSamplerLinear.is_some()
    }
}

fn paint_mark(ui: &Ui, dl: &Paint, lies: &Lies, on: &Touch, mark: &Mark<'_>) {
    let dark = theme::ink([0.0, 0.0, 0.0, 0.8]);
    let light = theme::ink([1.0; 4]);
    match mark {
        Mark::Ring { at, across, whole } => {
            let p = lies.screen(*at);
            let r = (across * 0.5 * lies.zoom).max(1.5);
            dl.add_circle(p, r + 1.0, dark).build();
            dl.add_circle(p, r, light).build();
            let inside = r * whole;
            if inside > 3.0 && inside < r - 2.0 {
                dl.add_circle(p, inside, theme::ink([1.0, 1.0, 1.0, 0.6])).build();
            }
        }
        Mark::Dashes(edges) => {
            for [a, b] in edges.iter() {
                let (a, b) = (lies.screen(*a), lies.screen(*b));
                if (0..2).any(|i| a[i].max(b[i]) < on.min[i] || a[i].min(b[i]) > on.max[i]) {
                    continue;
                }
                dl.add_line(a, b, dark).build();
                if edges.len() > DASHED {
                    dl.add_line(a, b, light).build();
                } else {
                    for [p, q] in dashes(a, b, on) {
                        dl.add_line(p, q, light).build();
                    }
                }
            }
        }
        Mark::Line { from, to, ink } => {
            let (a, b) = (lies.screen(*from), lies.screen(*to));
            dl.add_line(a, b, dark).thickness(3.0).build();
            dl.add_line(a, b, theme::ink(*ink)).build();
        }
        Mark::Corner { at, held } => {
            let [x, y] = lies.screen(*at);
            let (a, b) = ([x - CORNER, y - CORNER], [x + CORNER, y + CORNER]);
            fill(dl, a, b, if *held { t::ACCENT } else { t::ON_SELECTED });
            line(dl, a, b, t::DOCUMENT);
        }
        Mark::Cross(at) => {
            let [x, y] = lies.screen(*at);
            for (ink, wide) in [(dark, 3.0), (light, 1.0)] {
                dl.add_line([x - 7.0, y], [x + 7.0, y], ink).thickness(wide).build();
                dl.add_line([x, y - 7.0], [x, y + 7.0], ink).thickness(wide).build();
            }
        }
        Mark::Face { picture, corners, ink } => {
            let [a, b, c, d] = corners.map(|p| lies.screen(p));
            ui.get_window_draw_list().add_image_quad(*picture, a, b, c, d, [0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], theme::ink(*ink));
        }
    }
}

/// The light dashes of the line from `a` to `b` that are in sight. They
/// stand on the screen, so the dashes of two edges that meet go on.
fn dashes(a: [f32; 2], b: [f32; 2], on: &Touch) -> Vec<[[f32; 2]; 2]> {
    let long = (b[0] - a[0]).abs() + (b[1] - a[1]).abs();
    if long <= 0.0 {
        return Vec::new();
    }
    let along = |d: f32| [0, 1].map(|i| a[i] + (b[i] - a[i]) * (d / long));
    // The part of it that is in sight, for a line along one axis.
    let (mut from, mut to) = (0.0f32, long);
    for i in 0..2 {
        if a[1 - i] == b[1 - i] && a[i] != b[i] {
            let ends = [on.min[i], on.max[i]].map(|e| (e - a[i]) / (b[i] - a[i]) * long);
            from = from.max(ends[0].min(ends[1]));
            to = to.min(ends[0].max(ends[1]));
        }
    }
    let shift = (a[0] + a[1]).rem_euclid(2.0 * DASH);
    let up = if (b[0] - a[0]) + (b[1] - a[1]) >= 0.0 { -shift } else { shift - 2.0 * DASH };
    let mut n = ((from - up) / (2.0 * DASH)).floor();
    let mut out = Vec::new();
    loop {
        let start = up + n * 2.0 * DASH;
        if start >= to {
            return out;
        }
        let (p, q) = (start.max(from), (start + DASH).min(to));
        if q > p {
            out.push([along(p), along(q)]);
        }
        n += 1.0;
    }
>>>>>>> worktree-agent-af64b13582028763c
}

#[cfg(test)]
mod tests {
    use super::*;

<<<<<<< HEAD
    const ROOM: [f32; 2] = [900.0, 700.0];

    #[test]
    fn a_fitted_picture_fills_the_room_until_it_is_zoomed() {
        let mut v = View::default();
        v.settle([640.0, 480.0], [672.0, 900.0]);
        assert_eq!((v.zoom(), v.at), (1.0, [320.0, 240.0]));
        v.settle([640.0, 480.0], [1312.0, 1000.0]);
        assert_eq!(v.zoom(), 2.0, "it follows the room");
        v.zoom_at(1, [0.0; 2], [1312.0, 1000.0]);
        v.settle([640.0, 480.0], [672.0, 900.0]);
        assert_eq!(v.zoom(), 3.0, "until it is zoomed");
        v.fit();
        v.settle([640.0, 480.0], [672.0, 900.0]);
        assert_eq!(v.zoom(), 1.0);
    }

    #[test]
    fn zoom_keeps_what_the_pointer_is_on() {
        let mut v = View::default();
        v.settle([640.0, 480.0], ROOM);
        let p = [100.0, 620.0];
        let was = v.place(p, ROOM);
        for steps in [1, 1, -3, 40, -40] {
            v.zoom_at(steps, p, ROOM);
            let now = v.place(p, ROOM);
            assert!((now[0] - was[0]).abs() < 0.01 && (now[1] - was[1]).abs() < 0.01, "{now:?}");
        }
        assert_eq!(v.zoom(), ZOOMS[0]);
    }

    #[test]
    fn a_grip_moves_its_own_side_and_never_turns_the_box_over() {
        let was = [10.0, 20.0, 50.0, 40.0];
        assert_eq!(moved(was, [0, 0], [5.0, -5.0]), [15.0, 15.0, 55.0, 35.0]);
        assert_eq!(moved(was, [-1, 0], [5.0, 9.0]), [15.0, 20.0, 50.0, 40.0]);
        assert_eq!(moved(was, [1, 1], [-100.0, 3.0]), [10.0, 20.0, 11.0, 43.0]);
        assert_eq!(moved(was, [-1, -1], [100.0, 100.0]), [49.0, 39.0, 50.0, 40.0]);
    }

    #[test]
    fn a_box_snaps_by_its_edges_and_its_middle() {
        let other = [[100.0, 100.0, 200.0, 140.0]];
        // Its left edge to the other's right.
        let (at, lines) = snapped([203.0, 10.0, 243.0, 30.0], [0, 0], &other, 4.0);
        assert_eq!((at, lines), ([200.0, 10.0, 240.0, 30.0], [Some(200.0), None]));
        // Middle to middle, both ways.
        let (at, lines) = snapped([131.0, 111.0, 171.0, 131.0], [0, 0], &other, 4.0);
        assert_eq!((at, lines), ([130.0, 110.0, 170.0, 130.0], [Some(150.0), Some(120.0)]));
        // Out of reach.
        let far = [300.0, 300.0, 310.0, 310.0];
        assert_eq!(snapped(far, [0, 0], &other, 4.0), (far, [None; 2]));
    }

    #[test]
    fn a_grip_snaps_the_side_it_moves_alone() {
        let other = [[100.0, 100.0, 200.0, 140.0]];
        let (at, lines) = snapped([98.0, 98.0, 198.0, 120.0], [1, 0], &other, 4.0);
        assert_eq!((at, lines), ([98.0, 98.0, 200.0, 120.0], [Some(200.0), None]));
    }

    #[test]
    fn a_half_pixel_is_not_snapped_to() {
        let other = [[0.0, 0.0, 101.0, 10.0]];
        let (at, lines) = snapped([40.0, 100.0, 60.0, 110.0], [0, 0], &other, 1.0);
        assert_eq!((at[0], lines[0]), (40.0, None));
    }

    #[test]
    fn a_second_press_goes_to_the_one_beneath() {
        assert_eq!(beneath(&[4, 2, 0], 4), Some(2));
        assert_eq!(beneath(&[4, 2, 0], 0), Some(4), "round to the top");
        assert_eq!(beneath(&[4], 4), None);
        assert_eq!(beneath(&[4, 2], 7), None);
    }

    #[test]
    fn the_top_part_is_the_last() {
        let part = |at| Part { at, ..Part::default() };
        let parts = [part([0.0, 0.0, 10.0, 10.0]), part([5.0, 5.0, 20.0, 20.0])];
        let flat = Flat { id: "t", picture: None, words: "", size: [20.0; 2], parts: &parts, picked: None, frames: &[], outlines: false, held: None };
        assert_eq!(flat.under([6.0, 6.0]), [1, 0]);
        assert_eq!(flat.under([1.0, 1.0]), [0]);
        assert!(flat.under([20.0, 20.0]).is_empty(), "its ends are not in it");
=======
    const ROOM: [f32; 2] = [800.0, 600.0];
    const SIZE: [f32; 2] = [256.0, 128.0];

    #[test]
    fn a_picture_is_fitted_until_it_is_zoomed() {
        let mut view = View::default();
        view.settle(SIZE, ROOM);
        assert_eq!((view.zoom, view.mid), (2.0, [128.0, 64.0]), "a zoom of the steps, not 2.9");
        view.settle(SIZE, [300.0, 200.0]);
        assert_eq!(view.zoom, 0.75, "it follows the room");
        view.step(true);
        view.settle(SIZE, ROOM);
        assert_eq!(view.zoom, 1.0);
        view.fit();
        view.settle([4096.0, 4096.0], ROOM);
        assert_eq!(view.zoom, 0.1);
    }

    #[test]
    fn a_zoom_keeps_the_pixel_under_the_pointer() {
        let mut view = View::default();
        view.settle(SIZE, ROOM);
        let pointer = [430.0, 340.0];
        let was = lies(&view, [0.0; 2], ROOM).pixel(pointer);
        for by in [1.2, 3.0, 0.5] {
            view.nearer(by, was);
            let now = lies(&view, [0.0; 2], ROOM).pixel(pointer);
            assert!((0..2).all(|i| (now[i] - was[i]).abs() * view.zoom <= 0.51), "{now:?} is {was:?}");
        }
        view.nearer(1e9, was);
        assert_eq!(view.zoom, ENDS[1]);
        view.step(true);
        assert_eq!(view.zoom, ENDS[1], "no nearer");
    }

    #[test]
    fn some_of_the_picture_stays_in_sight() {
        let mut view = View { zoom: 4.0, mid: [900.0, -40.0], fits: false };
        view.settle(SIZE, ROOM);
        assert_eq!(view.mid, [256.0, 0.0]);
    }

    #[test]
    fn a_corner_is_taken_within_reach_at_any_zoom() {
        for zoom in [0.25, 1.0, 16.0] {
            let lies = Lies { corner: [100.0, 50.0], zoom };
            let at = [40.0, 30.0];
            let p = lies.screen(at);
            assert!(lies.on_corner(at, lies.pixel([p[0] + 9.0, p[1] - 9.0])));
            assert!(!lies.on_corner(at, lies.pixel([p[0] + 12.0, p[1]])));
        }
    }

    #[test]
    fn dashes_cover_half_of_a_line_and_only_what_is_in_sight() {
        let on = Touch { min: [0.0; 2], max: [100.0; 2], ..Touch::default() };
        let long = |d: &[[[f32; 2]; 2]]| d.iter().map(|[a, b]| (b[0] - a[0]).abs() + (b[1] - a[1]).abs()).sum::<f32>();
        assert_eq!(long(&dashes([0.0, 10.0], [80.0, 10.0], &on)), 40.0);
        assert_eq!(long(&dashes([10.0, 80.0], [10.0, 0.0], &on)), 40.0);
        let far = dashes([-1.0e4, 10.0], [1.0e4, 10.0], &on);
        assert!(far.len() <= 14 && far.iter().flatten().all(|p| (-0.2..=100.2).contains(&p[0])), "{far:?}");
        assert!(dashes([5.0, 5.0], [5.0, 5.0], &on).is_empty());
>>>>>>> worktree-agent-af64b13582028763c
    }
}
