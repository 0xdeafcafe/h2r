//! Two pictures of one thing on one page: side by side, one over the other,
//! or one large with the other small in a corner. A person in front of a
//! camera and the character that copies them is one use; a before and an
//! after another.
//!
//! The page keeps a [`TwoUp`], draws its four buttons ([`TwoUp::buttons`]) in
//! its bar and gives both pictures to [`TwoUp::show`]. The line between two
//! pictures drags. The small one drags to another corner, its inner corner
//! makes it larger, and a click on it makes it the large one.

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui};
use dear_imgui_rs::TextureId;

use super::bar;
use super::button::Tool;
use super::icon::Icon;
use super::layout::{Area, Pad, Stick};
use super::stage::{Stage, StageHit};
use super::tips::{Bound, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{fill, finish, plate, line, still, text, touch};
use crate::theme;

/// The line between two pictures, and how near an edge it comes.
const LINE: f32 = 4.0;
const GRIP: f32 = 24.0;
const NEAR: f32 = 0.15;
/// The small picture: as it starts, the least it is, and the most of a side
/// of the page it takes.
const SMALL: [f32; 2] = [264.0, 220.0];
const LEAST: [f32; 2] = [120.0, 100.0];
const MOST: f32 = 0.6;
/// Its corner that makes it larger, and how far a press goes before it is a
/// drag.
const PULL: f32 = 18.0;
const SLOP: f32 = 4.0;
/// The slider from one picture to the other.
const BLEND: [f32; 2] = [220.0, 32.0];
const KNOB: f32 = 10.0;
const STEP: f32 = 0.05;

/// How two pictures stand.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stand {
    #[default]
    Side,
    Over,
    First,
    Second,
}

impl Stand {
    pub(crate) const ALL: [Self; 4] = [Self::Side, Self::Over, Self::First, Self::Second];
    const KEYS: [(Key, &'static str); 4] = [(Key::Key1, "1"), (Key::Key2, "2"), (Key::Key3, "3"), (Key::Key4, "4")];

    fn icon(self) -> Icon {
        match self {
            Self::Side => Icon::ViewSide,
            Self::Over => Icon::ViewOver,
            Self::First => Icon::ViewYou,
            Self::Second => Icon::ViewCharacter,
        }
    }
}

/// What a page calls the four and says of them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Names<'a>(pub [(&'a str, &'a str); 4]);

/// One of the two pictures.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Side<'a> {
    pub id: &'a str,
    /// In its corner while it is the small one, and at the end of the slider.
    pub name: &'a str,
    pub does: &'a str,
    pub picture: Option<TextureId>,
    /// Its width over its height, for one that must show whole. One made for
    /// the room it has fills it.
    pub shape: Option<f32>,
    /// Left is right.
    pub mirrored: bool,
    pub icon: Icon,
    /// Why there is no picture.
    pub words: &'a str,
}

/// What the page is told of a frame.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Seen {
    /// The hands on the first and on the second.
    pub hits: [StageHit; 2],
    /// How they stand changed.
    pub changed: bool,
}

/// How two pictures stand on a page, kept by it.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct TwoUp {
    pub stand: Stand,
    /// Where the line between them is, as a share of the width.
    pub line: f32,
    /// The corner the small one is in: right, and at the foot.
    pub corner: [bool; 2],
    small: [f32; 2],
    /// From all of the first to all of the second, one over the other.
    pub blend: f32,
    /// Where the small one is while it is dragged, from its corner.
    lifted: Option<[f32; 2]>,
    /// Its size when its corner was taken hold of.
    pulled: Option<[f32; 2]>,
}

impl Default for TwoUp {
    fn default() -> Self {
        Self { stand: Stand::Side, line: 0.5, corner: [true, true], small: SMALL, blend: 0.7, lifted: None, pulled: None }
    }
}

/// Room for the small one in a page of `room`.
fn small_in(small: [f32; 2], room: [f32; 2]) -> [f32; 2] {
    [0, 1].map(|k| small[k].clamp(LEAST[k].min(room[k] * MOST), (room[k] * MOST).max(1.0)).round())
}

/// The corner nearest the middle of a picture.
fn nearest(middle: [f32; 2], room: [f32; 2]) -> [bool; 2] {
    [0, 1].map(|k| middle[k] > room[k] * 0.5)
}

/// The most of `room` a picture of `shape` takes, whole.
fn whole(shape: Option<f32>, [w, h]: [f32; 2]) -> [f32; 2] {
    match shape.filter(|s| s.is_finite() && *s > 0.0) {
        Some(s) if w / h.max(1.0) > s => [(h * s).round(), h],
        Some(s) => [w, (w / s).round()],
        None => [w, h],
    }
}

/// How strongly each is drawn over the other.
fn inks(blend: f32) -> [f32; 2] {
    [(2.0 * (1.0 - blend)).clamp(0.0, 1.0), blend.clamp(0.0, 1.0)]
}

impl TwoUp {
    /// Two pictures that open standing this way.
    pub(crate) fn standing(stand: Stand) -> Self {
        Self { stand, ..Self::default() }
    }

    /// How large each picture is drawn on a page of `room`, none for one
    /// that is not. A page that makes its picture makes it this large.
    pub(crate) fn sizes(&self, room: [f32; 2]) -> [[f32; 2]; 2] {
        let small = small_in(self.small, room);
        match self.stand {
            Stand::Side => {
                let [a, b] = self.halves(room[0]);
                [[a, room[1]], [b, room[1]]]
            }
            Stand::Over => [room, room],
            Stand::First => [room, small],
            Stand::Second => [small, room],
        }
    }

    fn halves(&self, width: f32) -> [f32; 2] {
        let left = ((width - LINE).max(0.0) * self.line.clamp(NEAR, 1.0 - NEAR)).round();
        [left, (width - LINE - left).max(0.0)]
    }

    /// Stand another way. Whether that is another way.
    pub(crate) fn turn(&mut self, to: Stand) -> bool {
        let changed = self.stand != to;
        (self.stand, self.lifted, self.pulled) = (to, None, None);
        changed
    }

    /// The small one is the large one, and the large one small.
    pub(crate) fn swap(&mut self) -> bool {
        match self.stand {
            Stand::First => self.turn(Stand::Second),
            Stand::Second => self.turn(Stand::First),
            Stand::Side | Stand::Over => false,
        }
    }

    /// The keys 1 to 4, for a page that has the keyboard to itself.
    pub(crate) fn keys(&mut self, ui: &Ui) -> bool {
        let to = Stand::ALL.into_iter().zip(Stand::KEYS).find(|(_, (key, _))| ui.is_key_pressed_with_repeat(*key, false));
        to.is_some_and(|(to, _)| self.turn(to))
    }

    /// Four small buttons, in a bar.
    pub(crate) fn buttons(&mut self, ui: &Ui, id: &str, names: Names<'_>) -> bool {
        let mut changed = false;
        for (n, (to, (name, does))) in Stand::ALL.into_iter().zip(names.0).enumerate() {
            if n > 0 {
                bar::next(ui);
            }
            let key = Bound::Own(Stand::KEYS[n].1);
            if Tool::new(&format!("{id}-{n}"), to.icon(), name, does).one_of(self.stand == to).key(key).show(ui) {
                changed |= self.turn(to);
            }
        }
        changed
    }

    /// Both pictures over `room` from the cursor. `laid` is where the second
    /// lies when it is over the first: its top left and its size, as shares
    /// of the first. `over` draws on a picture, 0 or 1, at the place it has.
    pub(crate) fn show(
        &mut self, ui: &Ui, id: &str, room: [f32; 2], [first, second]: [Side<'_>; 2], laid: Option<[[f32; 2]; 2]>, mut over: impl FnMut(usize, Area),
    ) -> Seen {
        let all = Area::here(ui, room);
        let mut seen = Seen::default();
        match self.stand {
            Stand::Side => {
                let [a, _] = self.halves(room[0]);
                let sizes = self.sizes(room);
                let areas = [all.stick(Stick::Left, sizes[0]), all.stick(Stick::Right, sizes[1])];
                for (n, side) in [first, second].iter().enumerate() {
                    seen.hits[n] = side.draw(ui, areas[n], &mut |at| over(n, at));
                }
                seen.changed |= self.divide(ui, id, all, a);
            }
            Stand::Over => {
                self.lay(ui, id, all, &first, &second, laid, &mut seen, &mut over);
            }
            Stand::First | Stand::Second => {
                let large = usize::from(self.stand == Stand::Second);
                let sides = [first, second];
                seen.hits[large] = sides[large].draw(ui, all, &mut |at| over(large, at));
                seen.changed |= self.inset(ui, id, all, &sides[1 - large], &mut |at| over(1 - large, at));
            }
        }
        all.draw(ui, |_| ());
        seen
    }

    /// The line between them.
    fn divide(&mut self, ui: &Ui, id: &str, all: Area, left: f32) -> bool {
        let ([x, y], _) = all.corners();
        let was = self.line;
        let hit = 3.0 * LINE;
        Area::new([x + left - LINE, y], [hit, all.height()]).overlay_controls(ui, &format!("##{id}-line"), |area| {
            let tip = Tip::new("The line between them", "Drag it to give one more room. A double click puts it in the middle");
            let on = touch(ui, &format!("##{id}-divide"), area.size(), &tip);
            let dl = theme::paint();
            let (from, to) = ([on.min[0] + LINE, on.min[1]], [on.min[0] + 2.0 * LINE, on.max[1]]);
            fill(&dl, from, to, t::WINDOW);
            let mid = ((from[1] + to[1]) * 0.5).round();
            fill(&dl, [from[0] + 1.0, mid - GRIP * 0.5], [to[0] - 1.0, mid + GRIP * 0.5], on.ease(t::DIM, t::TEXT, t::ACCENT));
            finish(ui, &dl, from, to, on.focused, false);
            if on.hovered || on.held {
                ui.set_mouse_cursor(Some(MouseCursor::ResizeEW));
            }
            if on.held && !on.pressed && super::touch::posed().is_none() {
                self.line = (ui.io().mouse_pos()[0] - x) / all.width().max(1.0);
            }
            for (key, by) in [(Key::LeftArrow, -STEP), (Key::RightArrow, STEP)] {
                if on.key(ui, key) {
                    self.line += by;
                }
            }
            if on.hovered && ui.is_mouse_double_clicked(MouseButton::Left) {
                self.line = 0.5;
            }
            self.line = self.line.clamp(NEAR, 1.0 - NEAR);
        });
        self.line != was
    }

    /// One over the other, and the slider between them.
    #[allow(clippy::too_many_arguments)]
    fn lay(
        &mut self, ui: &Ui, id: &str, all: Area, first: &Side<'_>, second: &Side<'_>, laid: Option<[[f32; 2]; 2]>, seen: &mut Seen,
        over: &mut impl FnMut(usize, Area),
    ) {
        let [under, top] = inks(self.blend);
        let at = first.place(all);
        // The hand on it turns nothing: the camera is where it is.
        seen.hits[0] = first.faded(ui, all, under);
        over(0, at);
        if let (Some(picture), Some([shift, share])) = (second.picture, laid) {
            let ([x, y], _) = at.corners();
            let from = [x + shift[0] * at.width(), y + shift[1] * at.height()];
            let to = [from[0] + share[0] * at.width(), from[1] + share[1] * at.height()];
            let dl = theme::paint();
            let (a, b) = all.corners();
            let _clip = dl.clip(a, b);
            let [u, v] = second.part();
            let ink = theme::IMAGE;
            dl.image(picture, from, to, u, v, [ink[0], ink[1], ink[2], top]);
            over(1, Area::new(from, [to[0] - from[0], to[1] - from[1]]));
        }
        let ends = [first.name, second.name].map(|w| ui.calc_text_size(w)[0].ceil());
        let wide = BLEND[0] + ends[0] + ends[1] + 4.0 * space::EDGE;
        let pad = Pad { bottom: 1.5 * space::EDGE, ..Pad::sides(space::EDGE, space::EDGE) };
        all.inset(Stick::Bottom, [wide, BLEND[1]], pad).overlay_controls(ui, &format!("##{id}-blend"), |area| {
            seen.changed |= self.slide(ui, id, area, [first.name, second.name], ends);
        });
    }

    fn slide(&mut self, ui: &Ui, id: &str, area: Area, names: [&str; 2], ends: [f32; 2]) -> bool {
        let was = self.blend;
        let (a, b) = area.corners();
        let dl = theme::paint();
        plate(&dl, a, b);
        text(ui, &dl, a[0] + space::EDGE, a[1], BLEND[1], ends[0] + 1.0, t::TEXT, names[0]);
        text(ui, &dl, b[0] - space::EDGE - ends[1], a[1], BLEND[1], ends[1] + 1.0, t::TEXT, names[1]);
        let track = area.pad(Pad { left: ends[0] + 2.0 * space::EDGE, right: ends[1] + 2.0 * space::EDGE, top: 0.0, bottom: 0.0 });
        track.draw(ui, |track| {
            let tip = Tip::new("How much of each", "Drag from one picture to the other. The arrows move it too");
            let on = touch(ui, &format!("##{id}-share"), track.size(), &tip);
            let run = (track.width() - KNOB).max(1.0);
            let y = ((on.min[1] + on.max[1]) * 0.5).round();
            if on.held && super::touch::posed().is_none() {
                self.blend = (ui.io().mouse_pos()[0] - on.min[0] - KNOB * 0.5) / run;
            }
            for (key, by) in [(Key::LeftArrow, -STEP), (Key::RightArrow, STEP)] {
                if on.key(ui, key) {
                    self.blend += by;
                }
            }
            self.blend = self.blend.clamp(0.0, 1.0);
            let x = on.min[0] + (run * self.blend).round();
            let dl = theme::paint();
            fill(&dl, [on.min[0], y - 1.0], [on.max[0], y + 1.0], t::DIM);
            fill(&dl, [on.min[0], y - 1.0], [x, y + 1.0], t::ACCENT);
            fill(&dl, [x, y - KNOB], [x + KNOB, y + KNOB], on.ease(t::LABEL, t::TEXT, t::LINK));
            finish(ui, &dl, [x, y - KNOB], [x + KNOB, y + KNOB], on.focused, false);
        });
        self.blend != was
    }

    /// The small one in its corner.
    fn inset(&mut self, ui: &Ui, id: &str, all: Area, side: &Side<'_>, over: &mut dyn FnMut(Area)) -> bool {
        let small = small_in(self.small, all.size());
        let stick = match self.corner {
            [true, true] => Stick::BottomRight,
            [false, true] => Stick::BottomLeft,
            [true, false] => Stick::TopRight,
            [false, false] => Stick::TopLeft,
        };
        let home = all.inset(stick, small, Pad::all(space::EDGE));
        let ([x, y], _) = home.corners();
        let ([left, top], [right, foot]) = all.corners();
        let by = self.lifted.unwrap_or_default();
        let at = Area::new([(x + by[0]).clamp(left, (right - small[0]).max(left)), (y + by[1]).clamp(top, (foot - small[1]).max(top))], home.size());
        let mut changed = false;
        at.overlay_controls(ui, &format!("##{id}-small"), |area| {
            let (a, b) = area.corners();
            let dl = theme::paint();
            // The hand is asked first: its corner is over the rest of it.
            let pull = area.stick(self.inner(), [PULL; 2]);
            let grip = pull
                .draw(ui, |spot| touch(ui, &format!("##{id}-pull"), spot.size(), &Tip::new("Its size", "Drag it to make the small picture larger or smaller")))
                .unwrap_or_default();
            ui.set_cursor_screen_pos(a);
            let on = touch(ui, &format!("##{id}-swap"), area.size(), &Tip::new(side.name, side.does).key(Bound::Focused("Return")));
            fill(&dl, a, b, t::WELL);
            side.paint(ui, area);
            over(side.place(area));
            line(&dl, a, b, on.ease(t::LABEL, t::TEXT, t::LINK));
            let name = ui.calc_text_size(side.name)[0].ceil() + 2.0 * space::WORD;
            let chip = area.inset(if self.corner[0] { Stick::BottomLeft } else { Stick::BottomRight }, [name, size::TOOL], Pad::all(space::WORD));
            let (p, q) = chip.corners();
            plate(&dl, p, q);
            text(ui, &dl, p[0] + space::WORD, p[1], size::TOOL, name - 2.0 * space::WORD + 1.0, t::TEXT, side.name);
            self.pull_mark(&dl, pull, if grip.hovered || grip.held { t::LINK } else { t::TEXT });
            on.ring(ui, &dl, false);
            changed |= self.pull(ui, grip.held, grip.pressed, small, all.size()) | self.carry(ui, &on, area, all);
        });
        changed
    }

    /// The corner of the small one that is nearest the page's middle.
    fn inner(&self) -> Stick {
        match self.corner {
            [true, true] => Stick::TopLeft,
            [false, true] => Stick::TopRight,
            [true, false] => Stick::BottomLeft,
            [false, false] => Stick::BottomRight,
        }
    }

    /// Two strokes round the corner that pulls.
    fn pull_mark(&self, dl: &theme::Paint, spot: Area, ink: [f32; 4]) {
        let (a, b) = spot.corners();
        for far in [4.0, 8.0] {
            let x = if self.corner[0] { a[0] + far } else { b[0] - far };
            let y = if self.corner[1] { a[1] + far } else { b[1] - far };
            let (to_x, to_y) = (if self.corner[0] { b[0] } else { a[0] }, if self.corner[1] { b[1] } else { a[1] });
            for (width, ink) in [(3.0, t::LABEL_SHADE), (1.0, ink)] {
                dl.add_line([x, y], [to_x, y], theme::ink(ink)).thickness(width).build();
                dl.add_line([x, y], [x, to_y], theme::ink(ink)).thickness(width).build();
            }
        }
    }

    fn pull(&mut self, ui: &Ui, held: bool, pressed: bool, small: [f32; 2], room: [f32; 2]) -> bool {
        if !held {
            self.pulled = None;
            return false;
        }
        if pressed || self.pulled.is_none() {
            self.pulled = Some(small);
        }
        let went = ui.mouse_drag_delta(MouseButton::Left);
        let from = self.pulled.unwrap_or(small);
        let next = [0, 1].map(|k| if self.corner[k] { from[k] - went[k] } else { from[k] + went[k] });
        self.small = small_in(next, room);
        self.small != small
    }

    fn carry(&mut self, ui: &Ui, on: &super::touch::Touch, area: Area, all: Area) -> bool {
        if on.held && self.pulled.is_none() && super::touch::posed().is_none() {
            let went = ui.mouse_drag_delta(MouseButton::Left);
            if self.lifted.is_some() || went.iter().any(|v| v.abs() >= SLOP) {
                self.lifted = Some(went);
                ui.set_mouse_cursor(Some(MouseCursor::ResizeAll));
            }
            return false;
        }
        if self.lifted.take().is_some() {
            let (origin, _) = all.corners();
            let (a, b) = area.corners();
            let middle = [0, 1].map(|k| (a[k] + b[k]) * 0.5 - origin[k]);
            let to = nearest(middle, all.size());
            return std::mem::replace(&mut self.corner, to) != to;
        }
        on.clicked && self.swap()
    }
}

impl Side<'_> {
    /// It by itself over `room` from the cursor. `over` draws on it.
    pub(crate) fn alone(&self, ui: &Ui, room: [f32; 2], mut over: impl FnMut(Area)) -> StageHit {
        let all = Area::here(ui, room);
        let hit = self.draw(ui, all, &mut over);
        all.draw(ui, |_| ());
        hit
    }

    /// `picture` over it in `area`, clear where it has nothing: what is drawn
    /// apart and seen by the same camera.
    pub(crate) fn lay(&self, picture: TextureId, area: Area) {
        let (a, b) = self.place(area).corners();
        let [from, to] = self.part();
        theme::paint().image(picture, a, b, from, to, theme::IMAGE);
    }

    /// Where all of it is in `area`.
    fn place(&self, area: Area) -> Area {
        area.stick(Stick::Centre, whole(self.shape, area.size()))
    }

    fn part(&self) -> [[f32; 2]; 2] {
        if self.mirrored { [[1.0, 0.0], [0.0, 1.0]] } else { [[0.0, 0.0], [1.0, 1.0]] }
    }

    fn stage(&self) -> Stage<'_> {
        let tip = Tip::new(self.name, self.does);
        // With no picture there is nothing to turn: it says why.
        let tip = if self.picture.is_some() { tip } else { tip.only_says() };
        Stage { id: self.id, tip, picture: self.picture, icon: self.icon, words: self.words, busy: false }
    }

    /// It over `area`, with what the page draws on it.
    fn draw(&self, ui: &Ui, area: Area, over: &mut dyn FnMut(Area)) -> StageHit {
        area.paint(theme::STAGE);
        let at = if self.picture.is_some() { self.place(area) } else { area };
        let hit = at.draw(ui, |at| self.stage().show_part(ui, at.size(), &[], self.part())).unwrap_or_default();
        if self.picture.is_some() {
            over(at);
        }
        hit
    }

    /// It over `area`, as strong as `ink`.
    fn faded(&self, ui: &Ui, area: Area, ink: f32) -> StageHit {
        let hit = self.draw(ui, area, &mut |_| ());
        if self.picture.is_some() && ink < 1.0 {
            let (a, b) = self.place(area).corners();
            let [r, g, blue, _] = theme::STAGE;
            fill(&theme::paint(), a, b, [r, g, blue, 1.0 - ink]);
        }
        hit
    }

    /// It with no hand on it: the small one has its own.
    fn paint(&self, ui: &Ui, area: Area) {
        let dl = theme::paint();
        match self.picture {
            Some(picture) => {
                let (a, b) = self.place(area).corners();
                let [from, to] = self.part();
                dl.image(picture, a, b, from, to, theme::IMAGE);
            }
            None => {
                let ([x, y], _) = area.corners();
                let room = (area.width() - 2.0 * space::EDGE).max(1.0);
                text(ui, &dl, x + space::EDGE, y, area.height(), room, t::DIM, self.words);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: [f32; 2] = [1200.0, 600.0];

    #[test]
    fn side_by_side_share_the_page_and_the_line() {
        let two = TwoUp::default();
        assert_eq!(two.sizes(ROOM), [[598.0, 600.0], [598.0, 600.0]]);
        let left = TwoUp { line: 0.0, ..TwoUp::default() }.sizes(ROOM);
        assert!(left[0][0] > 150.0, "neither is pushed off the page");
    }

    #[test]
    fn the_small_one_is_small_and_a_swap_changes_which() {
        let mut two = TwoUp { stand: Stand::First, ..TwoUp::default() };
        assert_eq!(two.sizes(ROOM), [ROOM, SMALL]);
        assert!(two.swap());
        assert_eq!(two.sizes(ROOM), [SMALL, ROOM]);
        assert!(!TwoUp::default().swap(), "side by side has no small one");
        assert_eq!(two.sizes([200.0, 100.0])[0], [120.0, 60.0], "a narrow page keeps most of the large one");
    }

    #[test]
    fn it_goes_to_the_corner_it_was_let_go_by() {
        assert_eq!(nearest([1100.0, 100.0], ROOM), [true, false]);
        assert_eq!(nearest([100.0, 590.0], ROOM), [false, true]);
    }

    #[test]
    fn a_camera_picture_shows_whole() {
        assert_eq!(whole(Some(2.0), [1200.0, 400.0]), [800.0, 400.0]);
        assert_eq!(whole(Some(2.0), [400.0, 400.0]), [400.0, 200.0]);
        assert_eq!(whole(None, ROOM), ROOM);
    }

    #[test]
    fn the_slider_goes_from_all_of_one_to_all_of_the_other() {
        assert_eq!(inks(0.0), [1.0, 0.0]);
        assert_eq!(inks(1.0), [0.0, 1.0]);
        assert_eq!(inks(0.5), [1.0, 0.5], "both are seen in the middle");
    }
}
