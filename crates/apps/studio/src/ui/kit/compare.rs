//! A thing before and after, large. A picture is looked at with a line to
//! drag across it, side by side, or one after the other; near enough, the
//! pixels of both are told apart. A sound is two waves ([`waves`]) and a
//! text two columns ([`text`]).

pub(crate) mod sizes;
pub(crate) mod text;
pub(crate) mod waves;

use dear_imgui_rs::{Key, MouseButton, MouseCursor, Ui, sys};

use super::card::{Shown, cover_uv};
use super::easel::square;
use super::marks::Over;
use super::split::split;
use super::tips::{self, Tip};
use super::tokens::{self as t, size, space};
use super::touch::{Touch, end_at, fill, label, line, touch};
use crate::theme::{self, motion};

/// How the two are looked at.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Way {
    #[default]
    Line,
    Beside,
    Blink,
}

/// How much nearer a notch of the wheel and a press of a key go, and the
/// nearest, in points for a pixel.
const WHEEL: f32 = 1.2;
const STEP: f32 = 1.5;
const NEAREST: f32 = 32.0;
/// A picture that is not made of its pixels is not blown up more than this
/// when it is fitted.
const FITTED: f32 = 2.0;
/// Each picture shows this long before the other, in seconds.
const BLINK: f64 = 0.8;
/// Between two that stand side by side.
const GAP: f32 = size::PANE_GAP;
/// Where the before/after divider opens.
const LINE_START: f32 = 0.44;
/// Where the pictures' pixels are drawn square.
const PIXELS_FROM: f32 = 2.0;
/// With more moved things than this only the one under the pointer is named.
const NAMED: usize = 4;

/// What somebody looks at of the two, kept between frames.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Sight {
    /// Where the line stands over the picture, 0 to 1.
    pub line: f32,
    /// How near, as a multiple of the starting framing.
    near: f32,
    /// The part of the picture in the middle, 0 to 1.
    mid: [f32; 2],
    /// The one that is up while nothing moves by itself.
    turned: bool,
    /// Pictures start by covering the well until the user fits them.
    cover: bool,
    /// The cover framing cut off part of at least one source this frame.
    cropped: bool,
}

impl Default for Sight {
    fn default() -> Self {
        Self { line: LINE_START, near: 1.0, mid: [0.5; 2], turned: false, cover: true, cropped: false }
    }
}

impl Sight {
    /// All of the picture.
    pub(crate) fn fit(&mut self) {
        (self.near, self.mid) = (1.0, [0.5; 2]);
        (self.cover, self.cropped) = (false, false);
    }

    pub(crate) fn step(&mut self, nearer: bool) {
        self.zoom(if nearer { STEP } else { 1.0 / STEP }, self.mid);
    }

    pub(crate) fn is_near(&self) -> bool {
        self.cropped || self.zoomed()
    }

    fn zoomed(&self) -> bool {
        self.near > 1.001
    }

    /// `by` times as near, with the part of the picture `keep` where it is.
    fn zoom(&mut self, by: f32, keep: [f32; 2]) {
        if by < 1.0 && !self.zoomed() && self.cropped {
            self.fit();
            return;
        }
        let to = (self.near * by).max(1.0);
        let left = self.near / to;
        self.mid = [0, 1].map(|i| keep[i] + (self.mid[i] - keep[i]) * left);
        self.near = to;
    }
}

/// Where a picture lies on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Lies {
    a: [f32; 2],
    b: [f32; 2],
    /// Points for one of its pixels.
    scale: f32,
}

impl Lies {
    /// A picture of `own` pixels in the room from `corner`, `room` big.
    fn new(own: [u32; 2], pixels: bool, corner: [f32; 2], room: [f32; 2], sight: &mut Sight) -> Self {
        let own = own.map(|v| v.max(1) as f32);
        let ratios = [0, 1].map(|i| room[i] / own[i]);
        let cover = sight.cover && !pixels;
        let mut fit = ratios[0].min(ratios[1]);
        if cover {
            fit = ratios[0].max(ratios[1]);
        } else if pixels && fit >= 1.0 {
            // Every pixel is as wide as the next.
            fit = fit.floor();
        } else if !pixels {
            fit = fit.min(FITTED);
        }
        sight.near = sight.near.clamp(1.0, (NEAREST / fit.max(0.001)).max(1.0));
        let scale = fit * sight.near;
        let wide = own.map(|v| v * scale);
        let a = [0, 1].map(|i| {
            let edge = (room[i] * 0.5 / wide[i]).min(0.5);
            sight.mid[i] = sight.mid[i].clamp(edge, 1.0 - edge);
            corner[i] + room[i] * 0.5 - sight.mid[i] * wide[i]
        });
        // Cover uses the exact source aspect. Pixel views keep their snapped geometry.
        let (a, wide) = if cover { (a, wide) } else { (a.map(f32::round), wide.map(f32::round)) };
        Self { a, b: [a[0] + wide[0], a[1] + wide[1]], scale }
    }

    /// The part of the picture at `p` on the screen, 0 to 1.
    fn part(&self, p: [f32; 2]) -> [f32; 2] {
        [0, 1].map(|i| ((p[i] - self.a[i]) / (self.b[i] - self.a[i]).max(f32::EPSILON)).clamp(0.0, 1.0))
    }

    /// The part of it in sight in the room from `a` to `b`.
    fn seen(&self, a: [f32; 2], b: [f32; 2]) -> [[f32; 2]; 2] {
        [[0, 1].map(|i| self.a[i].max(a[i])), [0, 1].map(|i| self.b[i].min(b[i]))]
    }
}

/// Something that stands in another place: the box round it before and
/// after, 0 to 1 over the picture (left, top, right, foot).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Ghost<'a> {
    pub name: &'a str,
    pub was: [f32; 4],
    pub is: [f32; 4],
}

pub(crate) struct Compare<'a> {
    pub id: &'a str,
    pub tip: Tip<'a>,
    /// What the two are called: "Before" and "After".
    pub names: [&'a str; 2],
    /// `None` where it was not there, or is gone.
    pub pictures: [Option<Shown>; 2],
    /// What the room of one that is `None` says.
    pub missing: [&'a str; 2],
    /// Its pixels are what it is.
    pub pixels: bool,
    pub ghosts: &'a [Ghost<'a>],
    pub way: Way,
}

/// What a [`Compare`] was like this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Seen {
    pub touch: Touch,
    /// Points for a pixel.
    pub scale: f32,
}

impl Compare<'_> {
    /// Draw it over `room`.
    pub(crate) fn show(&self, ui: &Ui, room: [f32; 2], sight: &mut Sight) -> Seen {
        self.show_labeled(ui, room, sight, false)
    }

    /// Keep names at the foot when tools occupy the top of the pictures.
    pub(crate) fn show_labeled(&self, ui: &Ui, room: [f32; 2], sight: &mut Sight, at_foot: bool) -> Seen {
        let room = room.map(|side| side.max(1.0));
        let on = touch(ui, &label("", self.id), room, &self.tip);
        let fallback = self.pictures.iter().flatten().map(|p| p.1).next_back().unwrap_or([16, 9]);
        let own = self.pictures.map(|picture| picture.map_or(fallback, |p| p.1));
        let gap = GAP.min((room[0] - 2.0).max(0.0));
        let half = [(room[0] - gap) * 0.5, room[1]];
        let each = if self.way == Way::Beside { half } else { room };
        let corners = match self.way {
            Way::Beside => [on.min, [on.min[0] + half[0] + gap, on.min[1]]],
            Way::Line | Way::Blink => [on.min; 2],
        };
        let blink_side = usize::from(self.way == Way::Blink && self.second(ui, &on, sight));
        let under = match self.way {
            Way::Beside => usize::from(ui.io().mouse_pos()[0] >= corners[1][0]),
            Way::Blink => blink_side,
            Way::Line => 1,
        };
        sight.cropped = sight.cover && !self.pixels && self.pictures.iter().flatten().any(|&(_, own)| {
            let (from, to) = cover_uv(own, each, [0.5; 2]);
            [0, 1].into_iter().any(|i| to[i] - from[i] < 0.999)
        });

        // Keep the shared pan position when switching wells. Each picture clamps
        // a copy to its own edge, and an interaction starts from the well it is in.
        let mut local = *sight;
        let anchor = Lies::new(own[under], self.pixels, corners[under], each, &mut local);
        let previous = local;
        Self::steer(ui, &on, &anchor, each, &mut local, Some(self.way));
        if local != previous {
            *sight = local;
        } else {
            sight.near = local.near;
        }
        let lies = [0, 1].map(|n| {
            let mut local = *sight;
            Lies::new(own[n], self.pixels, corners[n], each, &mut local)
        });

        fill(&theme::paint(), on.min, on.max, theme::VIEWPORT_BG);
        match self.way {
            Way::Line => self.over_one(ui, &on, lies, sight, at_foot),
            Way::Beside => {
                for n in 0..2 {
                    let b = [corners[n][0] + each[0], corners[n][1] + each[1]];
                    self.one(ui, n, lies[n], corners[n], b);
                    let seen = lies[n].seen(corners[n], b);
                    self.ghosts(ui, &lies[n], seen, [n == 0, n == 1]);
                    self.name(ui, n, seen, at_foot);
                }
            }
            Way::Blink => {
                let n = blink_side;
                self.one(ui, n, lies[n], on.min, on.max);
                let seen = lies[n].seen(on.min, on.max);
                self.ghosts(ui, &lies[n], seen, [n == 0, n == 1]);
                self.name(ui, n, seen, at_foot);
            }
        }
        on.ring(ui, &theme::paint(), false);
        end_at(ui, [on.min[0], on.max[1]]);
        Seen { touch: on, scale: lies[1].scale }
    }

    /// The wheel, a pinch, `+`, `-`, `0`, and a drag.
    fn steer(ui: &Ui, on: &Touch, lies: &Lies, room: [f32; 2], sight: &mut Sight, way: Option<Way>) {
        if crate::ui::kit::touch::posed().is_some() || crate::ui::kit::touch::disabled::off_now().is_some() {
            return;
        }
        let io = ui.io();
        if on.hovered {
            // SAFETY: names the wheel's owner on the UI thread's context, so
            // the window round it does not scroll as well.
            unsafe { sys::igSetKeyOwner(sys::ImGuiKey_MouseWheelY as sys::ImGuiKey, on.id, 0) };
            let by = WHEEL.powf(io.mouse_wheel()) * (1.0 + crate::ui::interact::pinch_take()).max(0.1);
            if by != 1.0 {
                sight.zoom(by, lies.part(io.mouse_pos()));
            }
        }
        for (keys, nearer) in [([Key::Equal, Key::KeypadAdd], true), ([Key::Minus, Key::KeypadSubtract], false)] {
            if keys.iter().any(|k| on.key(ui, *k)) {
                sight.step(nearer);
            }
        }
        if on.key(ui, Key::Key0) || on.key(ui, Key::Keypad0) {
            sight.fit();
        }
        let middle = on.hovered && ui.is_mouse_down(MouseButton::Middle);
        if on.held || middle {
            tips::withdraw();
            let wide = [0, 1].map(|i| (lies.b[i] - lies.a[i]).max(1.0));
            if sight.zoomed() || (middle && sight.cropped) {
                ui.set_mouse_cursor(Some(MouseCursor::Hand));
                sight.mid = [0, 1].map(|i| sight.mid[i] - io.mouse_delta()[i] / wide[i]);
            } else if way == Some(Way::Line) && !middle {
                let [a, b] = lies.seen(on.min, on.max);
                sight.line = Over::new(a, [b[0] - a[0], b[1] - a[1]]).along(io.mouse_pos());
            }
        }
        for (key, by) in [(Key::LeftArrow, [-1.0, 0.0]), (Key::RightArrow, [1.0, 0.0]), (Key::UpArrow, [0.0, -1.0]), (Key::DownArrow, [0.0, 1.0])] {
            if way.is_some() && sight.zoomed() && on.key(ui, key) {
                let wide = [0, 1].map(|i| (lies.b[i] - lies.a[i]).max(1.0));
                sight.mid = [0, 1].map(|i| sight.mid[i] + by[i] * room[i] * 0.1 / wide[i]);
            }
        }
    }

    /// Whether the second is up. It changes by itself, or by a press where
    /// things are to keep still.
    fn second(&self, ui: &Ui, on: &Touch, sight: &mut Sight) -> bool {
        if motion::reduced() || crate::ui::kit::touch::posed().is_some() {
            sight.turned ^= on.clicked;
            return !sight.turned;
        }
        crate::perf::keep_drawing("compare");
        (ui.time() / BLINK) as u64 % 2 == 1
    }

    /// One over the other, the first at the left of the line.
    fn over_one(&self, ui: &Ui, on: &Touch, lies: [Lies; 2], sight: &mut Sight, at_foot: bool) {
        let [a, b] = lies[1].seen(on.min, on.max);
        let at = (a[0] + (b[0] - a[0]) * sight.line).round();
        self.one(ui, 0, lies[0], on.min, [at, on.max[1]]);
        self.one(ui, 1, lies[1], [at, on.min[1]], on.max);
        self.ghosts(ui, &lies[1], [a, b], [true; 2]);
        self.name(ui, 0, [a, b], at_foot);
        self.name(ui, 1, [a, b], at_foot);
        let tip = Tip::new("The line", "Drag it to see more of one or the other").key(tips::Bound::Focused("\u{2190} \u{2192}"));
        split(ui, &format!("{}-line", self.id), &tip, a, [b[0] - a[0], b[1] - a[1]], &mut sight.line);
    }

    /// Picture `n`, as much of it as lies between `a` and `b`.
    fn one(&self, ui: &Ui, n: usize, lies: Lies, a: [f32; 2], b: [f32; 2]) {
        if b[0] <= a[0] || b[1] <= a[1] {
            return;
        }
        let dl = theme::paint();
        let _clip = dl.clip(a, b);
        match self.pictures[n] {
            Some((picture, _)) => {
                let [from, to] = lies.seen(a, b);
                if from[0] < to[0] && from[1] < to[1] {
                    square(ui, self.pixels && lies.scale >= PIXELS_FROM, || {
                        dl.image(picture, from, to, lies.part(from), lies.part(to), theme::value_ink(theme::IMAGE));
                    });
                }
            }
            None => {
                fill(&dl, lies.a, lies.b, t::WELL);
                line(&dl, lies.a, lies.b, t::LINE);
                let w = ui.calc_text_size(self.missing[n])[0];
                let [from, to] = lies.seen(a, b);
                if w + 2.0 * space::EDGE < to[0] - from[0] {
                    let x = ((from[0] + to[0] - w) * 0.5).round();
                    super::touch::text(ui, &dl, x, from[1], to[1] - from[1], w + 1.0, t::DIM, self.missing[n]);
                }
            }
        }
    }

    /// The name of picture `n`, in the corner of what is in sight of it.
    fn name(&self, ui: &Ui, n: usize, [a, b]: [[f32; 2]; 2], at_foot: bool) {
        let wide = b[0] - a[0];
        let tall = b[1] - a[1];
        let right = self.way == Way::Line && n == 1;
        let room = if self.way == Way::Line { wide * 0.5 } else { wide };
        let text_room = room - 4.0 * space::WORD;
        if text_room <= 0.0 || tall < size::CHIP + 2.0 * space::WORD {
            return;
        }
        let name = super::words::fit(ui, self.names[n], text_room);
        let name_w = ui.calc_text_size(&name)[0].ceil();
        if name_w > text_room {
            return;
        }
        let w = name_w + 2.0 * space::WORD;
        use super::layout::{Area, Pad, Stick};
        let corner = match (right, at_foot) {
            (false, false) => Stick::TopLeft,
            (true, false) => Stick::TopRight,
            (false, true) => Stick::BottomLeft,
            (true, true) => Stick::BottomRight,
        };
        let chip = Area::new(a, [wide, tall]).inset(corner, [w, size::CHIP], Pad::all(space::WORD));
        Over::new(a, [wide, tall]).chip(ui, chip.corners().0, &name, t::TEXT);
    }

    /// Where moved things stood and stand, those of `which`.
    fn ghosts(&self, ui: &Ui, lies: &Lies, [a, b]: [[f32; 2]; 2], which: [bool; 2]) {
        let dl = theme::paint();
        let _clip = dl.clip(a, b);
        let whole = Over::new(lies.a, [lies.b[0] - lies.a[0], lies.b[1] - lies.a[1]]);
        let mouse = lies.part(ui.io().mouse_pos());
        for ghost in self.ghosts {
            for (on, [left, top, right, foot], ink, dashed) in [(which[0], ghost.was, t::STAGE_GOLD, true), (which[1], ghost.is, t::STAGE_LINK, false)] {
                if on {
                    let round = [[left, top], [right, top], [right, foot], [left, foot], [left, top]];
                    for side in round.windows(2) {
                        whole.trace(&cut(side[0], side[1]), ink, dashed);
                    }
                }
            }
            let middle = |[left, top, right, foot]: [f32; 4]| [(left + right) * 0.5, (top + foot) * 0.5];
            let is = middle(ghost.is);
            if which == [true; 2] {
                whole.trace(&cut(middle(ghost.was), is), t::MARK_PART, true);
            }
            let [left, top, right, foot] = ghost.is;
            let under = (left..=right).contains(&mouse[0]) && (top..=foot).contains(&mouse[1]);
            if which[1] && (under || self.ghosts.len() <= NAMED) {
                let at = [0, 1].map(|i| lies.a[i] + [left, top][i] * (lies.b[i] - lies.a[i]));
                Over::new(a, [b[0] - a[0], b[1] - a[1]]).chip(ui, [at[0], at[1] - size::TOOL - space::ICON], ghost.name, t::TEXT);
            }
        }
    }
}

/// A fixed-size comparison with the first picture to the left of the
/// pointer-controlled divider. Either side fills the second picture's
/// frame. The item takes the caller's full label, including its ID marks.
pub(crate) fn wipe(ui: &Ui, label: &str, at: &mut Option<f32>, width: f32, before: Shown, after: Shown) {
    let width = width.max(1.0);
    let height = (width * after.1[1].max(1) as f32 / after.1[0].max(1) as f32).max(1.0);
    let [x, y] = ui.cursor_screen_pos();
    let tip = Tip::new("Before and after", "Drag to wipe between before and after. Left and Right move the divide")
        .key(tips::Bound::Focused("Left, Right"));
    let on = touch(ui, label, [width, height], &tip);
    if on.held && ui.is_mouse_down(MouseButton::Left) {
        *at = Some(((ui.io().mouse_pos()[0] - x) / width).clamp(0.0, 1.0));
    }
    let step = i32::from(on.key(ui, Key::RightArrow)) - i32::from(on.key(ui, Key::LeftArrow));
    if step != 0 {
        *at = Some((at.unwrap_or(0.5) + step as f32 * 0.02).clamp(0.0, 1.0));
    }
    let share = at.unwrap_or(0.5);
    let split = x + width * share;
    let (from, to) = cover_uv(after.1, [width, height], [0.5; 2]);
    super::icon::part(ui, after.0, [x, y], [x + width, y + height], from, to);
    if share > 0.0 {
        let (from, to) = cover_uv(before.1, [width, height], [0.5; 2]);
        let edge = from[0] + (to[0] - from[0]) * share;
        super::icon::part(ui, before.0, [x, y], [split, y + height], from, [edge, to[1]]);
    }
    let dl = theme::paint();
    dl.add_line([split, y], [split, y + height], theme::ink(t::MARK_EDGE)).thickness(3.0).build();
    dl.add_line([split, y], [split, y + height], theme::ink(t::MARK)).build();
    on.ring(ui, &dl, false);
    ui.text_disabled("Before");
    ui.same_line();
    let word = ui.calc_text_size("After")[0];
    let [_, row] = ui.cursor_screen_pos();
    ui.set_cursor_screen_pos([x + width - word, row]);
    ui.text_disabled("After");
}

/// A line in short pieces, so that it can be drawn in dashes.
fn cut(a: [f32; 2], b: [f32; 2]) -> Vec<Option<[f32; 2]>> {
    const PIECES: usize = 48;
    (0..=PIECES).map(|n| n as f32 / PIECES as f32).map(|k| Some([0, 1].map(|i| a[i] + (b[i] - a[i]) * k))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const ROOM: [f32; 2] = [800.0, 400.0];

    #[test]
    fn a_picture_can_be_fitted_and_pixel_views_keep_whole_pixels() {
        let mut sight = Sight { cropped: true, ..Sight::default() };
        assert!(sight.is_near());
        sight.step(false);
        assert!(!sight.is_near());
        let wide = Lies::new([1600, 400], false, [10.0, 20.0], ROOM, &mut sight);
        assert_eq!((wide.scale, wide.a, wide.b), (0.5, [10.0, 120.0], [810.0, 320.0]));
        assert_eq!(Lies::new([64, 64], true, [0.0; 2], ROOM, &mut Sight::default()).scale, 6.0);
        assert_eq!(Lies::new([64, 64], false, [0.0; 2], ROOM, &mut sight).scale, FITTED);
    }

    #[test]
    fn cover_uses_the_uvs_of_each_source_at_the_same_divider() {
        let mut sight = Sight::default();
        let before = Lies::new([1600, 400], false, [0.0; 2], ROOM, &mut sight);
        let after = Lies::new([400, 800], false, [0.0; 2], ROOM, &mut sight);
        let split = ROOM[0] * sight.line;
        let left = before.seen([0.0; 2], [split, ROOM[1]]);
        let right = after.seen([split, 0.0], ROOM);
        assert_eq!(split, 352.0);
        assert_eq!(left, [[0.0, 0.0], [split, ROOM[1]]]);
        assert_eq!(right, [[split, 0.0], ROOM]);
        assert_eq!(left.map(|p| before.part(p)), [[0.25, 0.0], [0.47, 1.0]]);
        assert_eq!(right.map(|p| after.part(p)), [[0.44, 0.375], [1.0, 0.625]]);
    }

    #[test]
    fn a_zoom_keeps_what_is_under_the_pointer_and_shows_nothing_past_the_edge() {
        let mut sight = Sight::default();
        let at = [600.0, 100.0];
        let before = Lies::new([800, 400], false, [0.0; 2], ROOM, &mut sight).part(at);
        sight.zoom(3.0, before);
        let near = Lies::new([800, 400], false, [0.0; 2], ROOM, &mut sight);
        let after = near.part(at);
        assert!((0..2).all(|i| (after[i] - before[i]).abs() < 0.01), "{before:?} {after:?}");
        sight.mid = [-3.0, 9.0];
        let end = Lies::new([800, 400], false, [0.0; 2], ROOM, &mut sight);
        assert!(end.a[0] <= 0.0 && end.b[0] >= 800.0 && end.a[1] <= 0.0 && end.b[1] >= 400.0, "{end:?}");
        sight.fit();
        assert!(!sight.is_near());
    }
}
