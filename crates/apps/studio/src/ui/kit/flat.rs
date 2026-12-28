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
use super::touch::{Touch, aside, cut_to, end_at, exact, fill, label, line, still, text, tight, touch};
use crate::theme::{self, Paint};

mod measure;
pub(crate) use measure::{Distance, Line, Measure, Wrong};
pub(super) use measure::{PLATE, distance_plate, plate_width};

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
/// The mark of an edge that can be dragged: how far from it, how wide and how
/// tall, and the strip that takes its press.
const EDGE_GAP: f32 = 4.0;
const EDGE_GRIP: f32 = 4.0;
const EDGE_TALL: f32 = 48.0;
const EDGE_HIT: f32 = 14.0;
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
    pub tone: Tone,
}

/// What the line round a part says of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tone {
    #[default]
    Plain,
    /// It is not drawn now.
    Faint,
    /// Something is wrong with it.
    Wrong,
    /// What is under the mouse elsewhere is about it: it has its line
    /// whether the others have theirs or not.
    Lit,
}

impl Tone {
    fn ink(self) -> [f32; 4] {
        match self {
            Self::Plain => t::MARK_PART,
            Self::Faint => theme::faded(t::MARK_PART, 0.5),
            Self::Wrong => t::STAGE_GOLD,
            Self::Lit => t::STAGE_LINK,
        }
    }
}

/// A frame that is not a part: the safe area.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Frame<'a> {
    pub name: &'a str,
    pub at: [f32; 4],
    /// Caption below this whole picture, even when the frame is inset.
    /// Otherwise the name sits above the frame.
    pub below: Option<[f32; 4]>,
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
    /// Its right edge was dragged, to make it this wide ([`View::edge`]).
    Widen { to: f32, done: bool },
    /// One of the things that are wrong was pressed ([`Flat::wrongs`]).
    Wrong(usize),
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Hand {
    #[default]
    None,
    Pan,
    /// `was` is the part's box when it was pressed, `now` the last one
    /// answered. `again` when it was picked already.
    Take { part: usize, side: Side, from: [f32; 2], was: [f32; 4], now: [f32; 4], moved: bool, again: bool },
    /// The right edge, `off` from the pointer. It was `fitted`, and is again
    /// once it is let go.
    Edge { off: f32, fitted: bool },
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
    /// The picture's right edge can be dragged ([`Hit::Widen`]).
    pub edge: bool,
    /// Fit a preview at one point per pixel, shrinking only when needed.
    pub actual_limit: bool,
    /// The part that was under the pointer in the last frame.
    over: Option<usize>,
}

impl Default for View {
    fn default() -> Self {
        Self { at: [0.0; 2], zoom: 1.0, fitted: true, hand: Hand::None, pinch: 0.0, snaps: true, edge: false, actual_limit: false, over: None }
    }
}

impl View {
    pub(crate) fn zoom(&self) -> f32 {
        self.zoom
    }

    /// Let it fill the room.
    pub(crate) fn fit(&mut self) {
        self.fitted = true;
    }

    /// A pixel of it to a point of the window.
    pub(crate) fn whole(&mut self) {
        (self.zoom, self.fitted) = (1.0, false);
    }

    /// The part under the pointer.
    pub(crate) fn over(&self) -> Option<usize> {
        self.over
    }

    /// A part is being dragged.
    pub(crate) fn drags(&self) -> bool {
        matches!(self.hand, Hand::Take { moved: true, .. })
    }

    /// Where the box `at` of the picture lies on the screen, in the `room` it
    /// was last drawn in from `corner`: its top left and its bottom right.
    pub(crate) fn on_screen(&self, corner: [f32; 2], room: [f32; 2], at: &[f32; 4]) -> ([f32; 2], [f32; 2]) {
        Place { corner, room, at: self.at, zoom: self.zoom }.rect(at)
    }

    /// Stand so that `size` fills `room`, while it is fitted.
    fn settle(&mut self, size: [f32; 2], room: [f32; 2], captions: bool) {
        if self.fitted {
            self.at = size.map(|v| v * 0.5);
            let foot = if captions { size::ROW } else { 0.0 };
            let usable = [room[0], room[1] - foot];
            let margin = if self.actual_limit { 0.0 } else { 2.0 * EDGE };
            let fits = [0, 1].map(|i| (usable[i] - margin).max(1.0) / size[i].max(1.0));
            // A sheet can fit below the first wheel step. At one eighth
            // its 160-pixel row gap still has room for a line of type.
            let least = if captions { 0.125 } else { ZOOMS[0] };
            let most = if self.actual_limit { 1.0 } else { ZOOMS[ZOOMS.len() - 1] };
            self.zoom = fits[0].min(fits[1]).clamp(least, most);
            self.at[1] += foot * 0.5 / self.zoom;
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

#[derive(Clone, Copy, Debug, Default)]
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
    /// Boxes that are drawn with it and are no parts of it: with the
    /// outlines they have a faint line.
    pub beside: &'a [[f32; 4]],
    /// From where the picked part is counted, to where it is.
    pub held: Option<[[f32; 2]; 2]>,
    /// What is wrong on it, in red over everything else.
    pub wrongs: &'a [Wrong<'a>],
    /// The rulers, the lines and the distances, while it is measured.
    pub measure: Option<Measure<'a>>,
}

impl Flat<'_> {
    /// The picture in `room` points.
    pub(crate) fn show(&self, ui: &Ui, room: [f32; 2], view: &mut View) -> Vec<Hit> {
        self.show_with(ui, room, view, |_| {})
    }

    /// Paint an overlay with the settled view in the picture's own child
    /// window. Marks drawn in the parent would be hidden by the picture.
    pub(crate) fn show_with(&self, ui: &Ui, room: [f32; 2], view: &mut View, overlay: impl FnOnce(&View)) -> Vec<Hit> {
        let mut hits = Vec::new();
        let room = room.map(|v| v.max(1.0));
        view.settle(self.size, room, self.frames.iter().any(|frame| frame.below.is_some()));
        if let Hand::Take { part, .. } = view.hand
            && part >= self.parts.len()
        {
            view.hand = Hand::None;
        }
        tight(ui, || still(ui, &format!("##{}-room", self.id), room, || {
            self.draw(ui, room, view, &mut hits);
            overlay(view);
        }));
        hits
    }

    /// Hidden alternatives keep their outlines but cannot intercept
    /// another part's click. They can still be picked in the list and moved.
    fn targets(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.parts.len()).rev().filter(move |&i| self.parts[i].tone != Tone::Faint || self.picked == Some(i))
    }

    /// The parts at `p`, the top one first.
    fn under(&self, p: [f32; 2]) -> Vec<usize> {
        self.targets().filter(|i| holds(&self.parts[*i].at, p)).collect()
    }

    fn draw(&self, ui: &Ui, room: [f32; 2], view: &mut View, hits: &mut Vec<Hit>) {
        let corner = ui.window_pos();
        let live = crate::ui::kit::touch::posed().is_none() && crate::ui::kit::touch::disabled::off_now().is_none();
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
        let edge = view.edge.then(|| self.touch_edge(ui, &place, view.actual_limit)).flatten();
        let grips = self.touch_grips(ui, &place);
        let wrongs = self.touch_wrongs(ui, &place);
        let parts = self.touch_parts(ui, &place);
        ui.set_cursor_screen_pos(corner);
        let sheet = aside(ui, || touch(ui, &format!("##{}", self.id), room, &Tip::new("Picture", "A press picks a piece")));
        if sheet.hovered {
            tips::withdraw();
        }
        let mut lines = [None; 2];
        if live {
            if edge.is_some_and(|on| on.pressed) && view.hand == Hand::None {
                view.hand = Hand::Edge { off: at[0] - self.size[0], fitted: view.fitted };
                view.fitted = false;
            }
            hits.extend(wrongs.iter().position(|on| on.clicked).map(Hit::Wrong));
            self.press(ui, view, at, mouse, &grips, &parts, &sheet, hits);
            lines = self.drag(ui, view, at, mouse, hits);
            self.keys(ui, view, sheet.id, hits);
        }

        let dl = theme::paint();
        let _in = dl.clip(corner, [corner[0] + room[0], corner[1] + room[1]]);
        let surround = if self.picture.is_some() { theme::VIEWPORT_BG } else { t::DOCUMENT };
        fill(&dl, corner, [corner[0] + room[0], corner[1] + room[1]], surround);
        let (a, b) = place.rect(&[0.0, 0.0, self.size[0], self.size[1]]);
        fill(&dl, a, b, if self.picture.is_some() { theme::STAGE } else { t::WELL });
        match self.picture {
            Some(picture) => ui.get_window_draw_list().add_image(picture, a, b, [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE)),
            None => self.nothing(ui, &dl, corner, room),
        }
        line(&dl, [a[0] - 1.0, a[1] - 1.0], [b[0] + 1.0, b[1] + 1.0], t::LINE);
        if let Some(on) = &edge {
            let held = matches!(view.hand, Hand::Edge { .. });
            let mid = (on.min[1] + on.max[1]) * 0.5;
            let tall = (EDGE_TALL * 0.5).min((on.max[1] - on.min[1]) * 0.5);
            let x = if view.actual_limit { on.min[0] } else { b[0] } + EDGE_GAP;
            fill(&dl, [x, (mid - tall).round()], [x + EDGE_GRIP, (mid + tall).round()], if held { t::ACCENT } else { on.ease(t::DISABLED, t::LINK, t::ACCENT) });
            on.ring(ui, &dl, false);
        }
        if let Some(measure) = &self.measure {
            self.paint_lines(ui, &dl, &place, measure);
        }
        for frame in self.frames {
            self.paint_frame(ui, &dl, &place, frame);
        }
        let hovered = parts.iter().find(|(_, on)| on.hovered).map(|(i, _)| *i);
        view.over = hovered;
        if let Some(measure) = &self.measure {
            self.paint_distances(ui, &dl, &place, measure);
            self.paint_rulers(ui, &dl, &place, measure);
        }
        self.paint_wrongs(ui, &dl, &place, &wrongs);
        self.paint_parts(&dl, &place, hovered, &grips);
        self.paint_held(ui, &dl, &place);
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
        let words = crate::ui::kit::words::fit(ui, self.words, wide);
        let x = (mid[0] - ui.calc_text_size(&words)[0] * 0.5).floor();
        text(ui, dl, x, mid[1] + space::ICON, size::ROW, wide, t::DIM, &words);
    }

    /// The part that is picked, where a drag has put it.
    fn picked(&self) -> Option<(usize, &Part<'_>)> {
        let i = self.picked?;
        Some((i, self.parts.get(i)?))
    }

    /// The strip beside the right edge that takes hold of it.
    fn touch_edge(&self, ui: &Ui, place: &Place, inset: bool) -> Option<Touch> {
        let (a, b) = place.rect(&[0.0, 0.0, self.size[0], self.size[1]]);
        let end = [0, 1].map(|i| place.corner[i] + place.room[i]);
        let (top, foot) = (a[1].max(place.corner[1]), b[1].min(end[1]));
        // A full-bleed preview still needs its width handle. Slide the
        // target inside the picture only while its right edge is in view.
        let to = (b[0] + EDGE_HIT).min(end[0]);
        let from = if inset && b[0] <= end[0] { to - EDGE_HIT } else { b[0] }.max(place.corner[0]);
        if to <= from || foot <= top {
            return None;
        }
        aside(ui, || {
            ui.set_cursor_screen_pos([from, top]);
            let on = touch(ui, &format!("##{}-edge", self.id), [to - from, foot - top], &Tip::new("Width", "Drag it to make the window as wide as you like"));
            if on.hovered || on.held {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
            Some(on)
        })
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
            self.targets()
                .filter_map(|i| {
                    let part = &self.parts[i];
                    let (a, b) = place.rect(&part.at);
                    let (a, b) = ([0, 1].map(|n| a[n].max(place.corner[n])), [0, 1].map(|n| b[n].min(end[n])));
                    if b[0] <= a[0] || b[1] <= a[1] {
                        return None;
                    }
                    ui.set_cursor_screen_pos(a);
                    let tip = Tip::new(part.name, part.does).note(part.stays.unwrap_or(""));
                    // This target follows the artwork, which can overlap other
                    // layers or be too small to hold its name. The name is a tip.
                    let on = exact(touch(ui, &label(part.name, &format!("{}-{}", self.id, part.id)), [b[0] - a[0], b[1] - a[1]], &tip));
                    // The picture has its look, and only the tip its name.
                    cut_to(part.name, "");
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
        // A part that was just pressed is the active one, and its window is
        // not hovered then.
        let pressed = sheet.pressed || parts.iter().any(|(_, on)| on.pressed) || grips.iter().any(|(_, on)| on.pressed);
        if view.hand != Hand::None || !(pressed || ui.is_window_hovered()) {
            return;
        }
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
            Hand::Edge { off, fitted } => {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
                let to = (at[0] - off).round().max(1.0);
                let done = !ui.is_mouse_down(MouseButton::Left);
                if done {
                    (view.hand, view.fitted) = (Hand::None, fitted);
                }
                if done || to != self.size[0] {
                    hits.push(Hit::Widen { to, done });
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

    /// A narrow split screen can borrow the empty space on either side,
    /// up to halfway to the next caption in its row.
    fn caption(&self, place: &Place, frame: &Frame<'_>) -> [f32; 4] {
        let Some(cell) = frame.below else {
            let (a, b) = place.rect(&frame.at);
            let top = a[1] - size::CAPTION_LINE - space::EDGE;
            let top = if top >= place.corner[1] { top } else { a[1] };
            return [a[0], top, b[0], top + size::CAPTION_LINE];
        };
        let centre = |c: [f32; 4]| place.to([(c[0] + c[2]) * 0.5, c[3]]);
        let [x, y] = centre(cell);
        let left = place.to([0.0; 2])[0];
        let right = place.to(self.size)[0];
        let mut half = (x - left).min(right - x);
        for other in self.frames.iter().filter_map(|f| f.below) {
            if other[3] == cell[3] && other != cell {
                half = half.min(((centre(other)[0] - x).abs() * 0.5 - space::ICON).floor());
            }
        }
        [x - half, y, x + half, y + size::ROW]
    }

    fn paint_frame(&self, ui: &Ui, dl: &Paint, place: &Place, frame: &Frame<'_>) {
        let (a, b) = place.rect(&frame.at);
        dashed_frame(dl, a, b);
        let [left, top, right, bottom] = self.caption(place, frame);
        let _small = super::words::push_caption(ui);
        let wide = (right - left).min(plate_width(ui, frame.name));
        let x = if frame.below.is_some() { ((left + right - wide) * 0.5).floor() } else { left };
        let caption = if self.picture.is_some() {
            fill(dl, [x, top], [x + wide, bottom], measure::BACK);
            t::MARK
        } else {
            t::LABEL
        };
        text(ui, dl, x + space::ICON, top, bottom - top, wide - 2.0 * space::ICON, caption, frame.name);
    }

    fn paint_parts(&self, dl: &Paint, place: &Place, hovered: Option<usize>, grips: &[(Side, Touch)]) {
        for at in self.beside.iter().filter(|_| self.outlines) {
            let (a, b) = place.rect(at);
            line(dl, a, b, Tone::Faint.ink());
        }
        for (i, part) in self.parts.iter().enumerate() {
            let (near, lit) = (hovered == Some(i), part.tone == Tone::Lit);
            if (self.picked == Some(i) && !lit) || !(near || lit || self.outlines) {
                continue;
            }
            let (a, b) = place.rect(&part.at);
            dl.outline(a, b, theme::ink(if near { t::MARK } else { part.tone.ink() }));
            if lit {
                dl.outline(a.map(|v| v - 1.0), b.map(|v| v + 1.0), theme::ink(part.tone.ink()));
            }
        }
        if let Some([from, to]) = self.held {
            let (from, to) = (place.to(from), place.to(to));
            let bend = [to[0], from[1]];
            for (p, q) in [(from, bend), (bend, to)] {
                if p != q {
                    dl.add_line(p, q, theme::ink(t::STAGE_GOLD)).thickness(2.0).build();
                }
            }
            dl.add_circle(from, HELD, theme::ink(t::STAGE_GOLD)).filled(true).build();
        }
        let Some((_, part)) = self.picked() else { return };
        let (a, b) = place.rect(&part.at);
        dl.add_rect(a, b, theme::ink(t::STAGE_LINK)).thickness(2.0).build();
        for (side, on) in grips {
            let c = grip_at(a, b, *side);
            let half = GRIP * 0.5;
            let (p, q) = (c.map(|v| (v - half).round()), c.map(|v| (v + half).round()));
            fill(dl, p, q, on.ease(t::MARK, t::ACCENT, t::ACCENT_PRESS));
            line(dl, p, q, t::ACCENT_PRESS);
        }
    }
}

/// The outline of a safe area, shared by flat pictures and their thumbnails.
pub(super) fn dashed_frame(dl: &Paint, a: [f32; 2], b: [f32; 2]) {
    dashed(dl, a, b, theme::faded(theme::motion::blend(t::STAGE_LINK, t::MARK, 0.72), 0.76));
}

fn dashed(dl: &Paint, a: [f32; 2], b: [f32; 2], colour: [f32; 4]) {
    let ink = theme::ink(colour);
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
}

/// The middle of the grip of `side` of the box `a`..`b`.
fn grip_at(a: [f32; 2], b: [f32; 2], side: Side) -> [f32; 2] {
    [0, 1].map(|i| match side[i] {
        -1 => a[i],
        0 => (a[i] + b[i]) * 0.5,
        _ => b[i],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: [f32; 2] = [900.0, 700.0];

    fn fitted(flat: &Flat<'_>, room: [f32; 2]) -> Place {
        let mut view = View::default();
        view.settle(flat.size, room, true);
        Place { corner: [0.0; 2], room, at: view.at, zoom: view.zoom }
    }

    #[test]
    fn safe_area_captions_clear_the_picture_including_its_margins() {
        let whole = [0.0, 0.0, 640.0, 480.0];
        for name in ["Every television shows this much", "Where the HUD is held"] {
            let frame = Frame { name, at: [48.0, 36.0, 592.0, 444.0], below: Some(whole) };
            let flat = Flat { size: [640.0, 480.0], frames: &[frame], ..Flat::default() };
            for room in [[880.0, 576.0], [400.0, 260.0]] {
                let place = fitted(&flat, room);
                let [left, top, right, bottom] = flat.caption(&place, &frame);
                assert!(top >= place.rect(&whole).1[1]);
                assert!(bottom <= room[1] && left >= 0.0 && right <= room[0]);
            }
        }
    }

    #[test]
    fn all_sizes_captions_fit_between_the_real_rows() {
        use hud_edit::shapes::{WINDOWS, Window, cells};

        let mut windows = WINDOWS.to_vec();
        windows.push(Window::of("Phone", [2556, 1179]));
        for modes in [&hud_edit::Mode::ALL[..], &[hud_edit::Mode::Full]] {
            let (cells, size) = cells(&windows, modes);
            let frames: Vec<_> = cells.iter().map(|cell| {
                let r = cell.frame(true);
                let [x, y] = cell.at.map(|v| v as f32);
                let whole = [x, y, x + cell.size[0] as f32, y + cell.size[1] as f32];
                Frame { name: cell.of.name, at: [r.x0, r.y0, r.x1, r.y1], below: Some(whole) }
            }).collect();
            let flat = Flat { size: size.map(|v| v as f32), frames: &frames, ..Flat::default() };
            for room in [[880.0, 576.0], [420.0, 360.0]] {
                let place = fitted(&flat, room);
                for (i, frame) in frames.iter().enumerate() {
                    let [l, t, r, b] = flat.caption(&place, frame);
                    assert!(l >= 0.0 && r <= room[0] && l < r && b <= room[1]);
                    assert!(t >= place.rect(&frame.below.unwrap()).1[1]);
                    for (j, other) in frames.iter().enumerate() {
                        let ([left, top], [right, bottom]) = place.rect(&other.below.unwrap());
                        assert!(r <= left || right <= l || b <= top || bottom <= t, "caption {i} covers picture {j}");
                        let [x, y, end, foot] = flat.caption(&place, other);
                        assert!(i == j || r <= x || end <= l || b <= y || foot <= t, "captions {i} and {j} overlap");
                    }
                }
            }
        }
    }

    #[test]
    fn a_fitted_picture_fills_the_room_until_it_is_zoomed() {
        let mut v = View::default();
        v.settle([640.0, 480.0], [672.0, 900.0], false);
        assert_eq!((v.zoom(), v.at), (1.0, [320.0, 240.0]));
        v.settle([640.0, 480.0], [1312.0, 1000.0], false);
        assert_eq!(v.zoom(), 2.0, "it follows the room");
        v.zoom_at(1, [0.0; 2], [1312.0, 1000.0]);
        v.settle([640.0, 480.0], [672.0, 900.0], false);
        assert_eq!(v.zoom(), 3.0, "until it is zoomed");
        v.fit();
        v.settle([640.0, 480.0], [672.0, 900.0], false);
        assert_eq!(v.zoom(), 1.0);
    }

    #[test]
    fn an_actual_size_preview_uses_the_whole_canvas_and_still_zooms() {
        let mut v = View { actual_limit: true, ..View::default() };
        let picture = [640.0, 480.0];
        for (room, zoom) in [(ROOM, 1.0), (picture, 1.0), ([320.0, 480.0], 0.5), ([640.0, 360.0], 0.75)] {
            v.settle(picture, room, false);
            assert_eq!(v.zoom(), zoom);
        }
        v.settle(picture, ROOM, false);
        v.zoom_at(1, [450.0, 350.0], ROOM);
        v.settle(picture, ROOM, false);
        assert_eq!(v.zoom(), 1.25);
    }

    #[test]
    fn a_box_is_found_on_the_screen() {
        let mut v = View::default();
        v.settle([640.0, 480.0], [672.0, 512.0], false);
        assert_eq!(v.on_screen([100.0, 50.0], [672.0, 512.0], &[0.0, 0.0, 640.0, 480.0]), ([116.0, 66.0], [756.0, 546.0]));
    }

    #[test]
    fn zoom_keeps_what_the_pointer_is_on() {
        let mut v = View::default();
        v.settle([640.0, 480.0], ROOM, false);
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
    fn a_hidden_alternative_does_not_take_a_visible_parts_click() {
        let at = [5.0, 5.0, 20.0, 20.0];
        let parts = [Part { at, ..Part::default() }, Part { at, tone: Tone::Faint, ..Part::default() }];
        let mut flat = Flat { parts: &parts, ..Flat::default() };
        assert_eq!(flat.under([6.0; 2]), [0]);
        flat.picked = Some(1);
        assert_eq!(flat.under([6.0; 2]), [1, 0]);
    }

    #[test]
    fn the_top_part_is_the_last() {
        let part = |at| Part { at, ..Part::default() };
        let parts = [part([0.0, 0.0, 10.0, 10.0]), part([5.0, 5.0, 20.0, 20.0])];
        let flat = Flat { id: "t", picture: None, words: "", size: [20.0; 2], parts: &parts, picked: None, frames: &[], outlines: false, beside: &[], held: None, wrongs: &[], measure: None };
        assert_eq!(flat.under([6.0, 6.0]), [1, 0]);
        assert_eq!(flat.under([1.0, 1.0]), [0]);
        assert!(flat.under([20.0, 20.0]).is_empty(), "its ends are not in it");
    }

    #[test]
    fn overlapping_art_and_small_labels_keep_their_document_hit_boxes() {
        use crate::headless::{Headless, ONE_CONTEXT};
        use crate::layout_check;
        use dear_imgui_rs::Condition;
        let _turn = ONE_CONTEXT.lock().unwrap_or_else(|e| e.into_inner());
        let display = [640.0, 480.0];
        let mut h = Headless::new(display, 1.0).unwrap();
        let parts = [
            Part { id: "shield", name: "Shield backing", at: [10.0, 10.0, 90.0, 40.0], ..Part::default() },
            Part { id: "tracker", name: "Motion tracker", at: [20.0, 30.0, 80.0, 90.0], ..Part::default() },
            Part { id: "count", name: "Frag count", at: [108.0, 10.0, 118.0, 30.0], ..Part::default() },
        ];
        let room = [580.0, 400.0];
        let flat = Flat { id: "test-hud", size: room, parts: &parts, ..Flat::default() };
        let mut view = View { actual_limit: true, ..View::default() };
        h.draw(|ui| {
            ui.window("HUD").position([0.0; 2], Condition::Always).size([620.0, 460.0], Condition::Always).build(|| {
                flat.show(ui, room, &mut view);
            });
        }).unwrap();
        for part in parts {
            let (rect, _) = h.scene.find(&format!("###test-hud-{}", part.id)).unwrap();
            assert_eq!([rect[2] - rect[0], rect[3] - rect[1]], [part.at[2] - part.at[0], part.at[3] - part.at[1]]);
        }
        let (items, windows) = (&h.scene.items, &h.scene.windows);
        let findings: Vec<_> = layout_check::check(items, windows, display)
            .into_iter()
            .chain(layout_check::check_items(items, windows))
            .chain(layout_check::check_text(items, |_| Some(40.0)))
            .filter(|f| f.item.contains("###test-hud-"))
            .collect();
        assert!(findings.is_empty(), "{findings:?}");
    }
}
