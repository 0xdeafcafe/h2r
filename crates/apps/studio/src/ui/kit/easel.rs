//! A flat picture, looked at near and far: the sheet a picture is painted
//! on. The wheel and a pinch zoom on the pointer, a drag with Space held or
//! with the middle button moves it, and with the keyboard on it `+` and `-`
//! zoom and `0` fits it. From [`PIXELS_FROM`] points a pixel each pixel is
//! square with a line round it. What a press does is the screen's: the part
//! says which pixel the pointer is on ([`EaselHit`]), and draws what the
//! screen has over the picture ([`Mark`]), whose places are in pixels.

use dear_imgui_rs::{Key, MouseButton, MouseCursor, TextureId, Ui, sys};

use super::tips::{self, Tip};
use super::tokens as t;
use super::touch::{Touch, end_at, fill, hair, label, line, touch};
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
/// The most thin lines in sight at once.
const WIRES: usize = 12_000;
/// How wide the line round something is.
const RIM: f32 = 2.0;
/// How far a point that can be picked reaches from its middle, and one that
/// is.
const DOTS: [f32; 2] = [1.5, 3.5];
/// How strong the colour of a filled triangle is.
const TINT: f32 = 0.7;
/// How faint the picture is round itself.
const AROUND: f32 = 0.4;

/// How near the picture is, and which pixel of it is in the middle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct View {
    zoom: f32,
    mid: [f32; 2],
    /// It is fitted until it is moved or zoomed.
    fits: bool,
    /// The arrows are the screen's.
    arrows_out: bool,
}

impl Default for View {
    fn default() -> Self {
        Self { zoom: 1.0, mid: [0.0; 2], fits: true, arrows_out: false }
    }
}

impl View {
    /// Points for a pixel.
    pub(crate) fn zoom(&self) -> f32 {
        self.zoom
    }

    /// All of it in sight, until it is moved.
    pub(crate) fn fit(&mut self) {
        self.fits = true;
    }

    /// Frame a box in picture pixels, leaving the same border as Fit.
    pub(crate) fn fit_bounds(&mut self, [lo, hi]: [[f32; 2]; 2], room: [f32; 2]) {
        let most = [0, 1].map(|i| (room[i] - 2.0 * EDGE).max(1.0) / (hi[i] - lo[i]).max(1.0));
        self.zoom = STEPS.iter().rfind(|z| **z <= most[0].min(most[1])).copied().unwrap_or(ENDS[0]);
        self.go([0, 1].map(|i| (lo[i] + hi[i]) * 0.5));
    }

    /// A pixel to a point, the middle where it is.
    pub(crate) fn full(&mut self) {
        (self.zoom, self.fits) = (1.0, false);
    }

    /// Pixel `at` in the middle, as near as it is.
    pub(crate) fn go(&mut self, at: [f32; 2]) {
        (self.mid, self.fits) = (at, false);
    }

    /// The same, where not all of it is in sight already.
    pub(crate) fn reach(&mut self, at: [f32; 2]) {
        if !self.fits {
            self.mid = at;
        }
    }

    /// The next zoom of [`STEPS`], the middle where it is.
    pub(crate) fn step(&mut self, nearer: bool) {
        let next = if nearer { STEPS.iter().find(|z| **z > self.zoom * 1.001) } else { STEPS.iter().rfind(|z| **z < self.zoom * 0.999) };
        self.zoom = next.copied().unwrap_or(self.zoom);
        self.fits = false;
    }

    /// The arrows do not move the picture: the screen has a mark of its own
    /// on it that they move.
    pub(crate) fn leave_arrows(&mut self) {
        self.arrows_out = true;
    }

    /// Moved by `by` points, as a drag in a screen with no tool in hand
    /// moves it.
    pub(crate) fn slide(&mut self, by: [f32; 2]) {
        if by != [0.0; 2] {
            self.mid = [0, 1].map(|i| self.mid[i] - by[i] / self.zoom);
            self.fits = false;
        }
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

/// A triangle of the picture, in its pixels, and one with a colour for it.
pub(crate) type Corners = [[f32; 2]; 3];
pub(crate) type Tinted = (Corners, [u8; 3]);

/// Something over the picture, placed in its pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Mark<'a> {
    /// A brush: its edge, and where it stops painting whole.
    Ring { at: [f32; 2], across: f32, whole: f32 },
    /// The line round what is selected, by its edges.
    Dashes(&'a [[[f32; 2]; 2]]),
    /// The line a drag is drawing, over any picture.
    Line { from: [f32; 2], to: [f32; 2], ink: [f32; 4] },
    /// A preview of the brush, in its actual colour.
    Stroke { from: [f32; 2], to: [f32; 2], ink: [f32; 4] },
    /// Lines one pixel of the screen wide, as round each piece of a model's
    /// skin.
    Wires { lines: &'a [[[f32; 2]; 2]], ink: [f32; 4] },
    /// The lines round something, over any picture: whole, or in dashes.
    Rim { lines: &'a [[[f32; 2]; 2]], ink: [f32; 4], dashed: bool },
    /// Triangles filled in one colour, which is as strong as `ink` says.
    Wash { faces: &'a [Corners], ink: [f32; 4] },
    /// Triangles filled so that the picture shows through a little.
    Tints(&'a [Tinted]),
    /// The points of something, small, or larger as those that are `picked`.
    Dots { at: &'a [[f32; 2]], ink: [f32; 4], picked: bool },
    /// Something to take hold of ([`Lies::on_corner`]).
    Corner { at: [f32; 2], held: bool },
    /// Where a copy is read from.
    Cross([f32; 2]),
    /// Another picture in its place, `size` pixels big as it is, from so far
    /// down the room (0 to 1) to the foot.
    Under { picture: TextureId, size: [f32; 2], from: f32 },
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
pub(crate) struct EaselHit {
    /// The pixel under the pointer, and the part of it. It goes on past the
    /// picture's edges.
    pub at: [f32; 2],
    pub lies: Lies,
    pub touch: Touch,
    /// The drag moves the picture: it is no press of a tool.
    pub moving: bool,
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Easel<'a> {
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

impl Easel<'_> {
    /// Draw it over `room`. `marks` are what is over it, worked out from
    /// where the pointer is this frame.
    pub(crate) fn show<'m>(&self, ui: &Ui, room: [f32; 2], view: &mut View, marks: impl FnOnce(&EaselHit) -> Vec<Mark<'m>>) -> EaselHit {
        let size = self.size.map(|s| s as f32);
        view.settle(size, room);
        let on = touch(ui, &label("", self.id), room, &self.tip);
        let live = crate::ui::kit::touch::posed().is_none() && crate::ui::kit::touch::disabled::off_now().is_none();
        let moving = live && self.steer(ui, &on, view, room);
        view.settle(size, room);
        let lies = lies(view, on.min, room);
        let hit = EaselHit { at: lies.pixel(ui.io().mouse_pos()), lies, touch: on, moving };
        if on.hovered {
            // What the pointer is on is what the page says, not a tip.
            tips::withdraw();
        }
        let dl = theme::paint();
        fill(&dl, on.min, on.max, theme::STAGE);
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
            view.slide(io.mouse_delta());
        } else if on.focused && !view.arrows_out {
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
        square(ui, lies.zoom >= 2.0, || {
            let draw = ui.get_window_draw_list();
            for (x, y) in [(-1.0, -1.0), (0.0, -1.0), (1.0, -1.0), (-1.0, 0.0), (1.0, 0.0), (-1.0, 1.0), (0.0, 1.0), (1.0, 1.0)].into_iter().filter(|_| self.around) {
                let at = [a[0] + x * wide[0], a[1] + y * wide[1]];
                draw.add_image(picture, at, [at[0] + wide[0], at[1] + wide[1]], [0.0; 2], [1.0; 2], theme::value_ink(theme::white(AROUND)));
            }
            draw.add_image(picture, a, b, [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE));
        });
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

/// The pictures `draw` draws, each of their pixels square and none smoothed
/// into the next, where they are drawn at a whole number of points a pixel
/// (`on`).
pub(crate) fn square(ui: &Ui, on: bool, draw: impl FnOnce()) {
    let on = on && has_samplers();
    if on {
        ui.get_window_draw_list().set_sampler_nearest();
    }
    draw();
    if on {
        ui.get_window_draw_list().set_sampler_linear();
    }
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
    let dark = theme::ink(t::MARK_EDGE);
    let light = theme::ink(t::MARK);
    match mark {
        Mark::Ring { at, across, whole } => {
            let p = lies.screen(*at);
            let r = (across * 0.5 * lies.zoom).max(1.5);
            dl.add_circle(p, r + 1.0, dark).build();
            dl.add_circle(p, r, light).build();
            let inside = r * whole;
            if inside > 3.0 && inside < r - 2.0 {
                dl.add_circle(p, inside, theme::ink(t::MARK_PART)).build();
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
        Mark::Wires { lines, ink } => {
            let wide = hair(ui);
            for [a, b] in in_sight(lines, lies, on) {
                dl.add_line(a, b, theme::ink(*ink)).thickness(wide).build();
            }
        }
        Mark::Rim { lines, ink, dashed } => {
            let ink = theme::ink(*ink);
            for [a, b] in in_sight(lines, lies, on) {
                if *dashed && lines.len() <= DASHED {
                    for [p, q] in dashes(a, b, on) {
                        dl.add_line(p, q, ink).thickness(RIM).build();
                    }
                } else {
                    dl.add_line(a, b, ink).thickness(RIM).build();
                }
            }
        }
        Mark::Wash { faces, ink } => {
            let draw = ui.get_window_draw_list();
            for corners in in_view(faces.iter().copied(), lies, on) {
                let [p, q, s] = corners;
                draw.add_triangle(p, q, s, theme::ink(*ink)).filled(true).build();
            }
        }
        Mark::Tints(faces) => {
            let draw = ui.get_window_draw_list();
            for (corners, [r, g, b]) in faces.iter() {
                let [p, q, s] = corners.map(|c| lies.screen(c));
                let near = |i: usize| p[i].max(q[i]).max(s[i]) >= on.min[i] && p[i].min(q[i]).min(s[i]) <= on.max[i];
                if near(0) && near(1) {
                    let ink = theme::value_ink([f32::from(*r) / 255.0, f32::from(*g) / 255.0, f32::from(*b) / 255.0, TINT]);
                    draw.add_triangle(p, q, s, ink).filled(true).build();
                }
            }
        }
        Mark::Line { from, to, ink } | Mark::Stroke { from, to, ink } => {
            let (a, b) = (lies.screen(*from), lies.screen(*to));
            dl.add_line(a, b, dark).thickness(3.0).build();
            let colour = if matches!(mark, Mark::Stroke { .. }) { theme::value_ink(*ink) } else { theme::ink(*ink) };
            dl.add_line(a, b, colour).build();
        }
        Mark::Dots { at, ink, picked } => {
            let r = DOTS[usize::from(*picked)];
            let there = |p: &[f32; 2]| (0..2).all(|i| p[i] >= on.min[i] - r && p[i] <= on.max[i] + r);
            for p in at.iter().map(|p| lies.screen(*p)).filter(there).take(WIRES) {
                dl.add_circle(p, r + 1.0, dark).filled(true).build();
                dl.add_circle(p, r, theme::ink(*ink)).filled(true).build();
            }
        }
        Mark::Corner { at, held } => {
            let [x, y] = lies.screen(*at);
            let (a, b) = ([x - CORNER, y - CORNER], [x + CORNER, y + CORNER]);
            fill(dl, a, b, if *held { t::ACCENT } else { t::ON_SELECTED });
            line(dl, a, b, t::MARK_EDGE);
        }
        Mark::Cross(at) => {
            let [x, y] = lies.screen(*at);
            for (ink, wide) in [(dark, 3.0), (light, 1.0)] {
                dl.add_line([x - 7.0, y], [x + 7.0, y], ink).thickness(wide).build();
                dl.add_line([x, y - 7.0], [x, y + 7.0], ink).thickness(wide).build();
            }
        }
        Mark::Under { picture, size, from } => {
            let high = size[1].max(1.0);
            let top = lies.pixel([on.min[0], on.min[1] + (on.max[1] - on.min[1]) * from])[1].clamp(0.0, high);
            if top < high {
                ui.get_window_draw_list().add_image(*picture, lies.screen([0.0, top]), lies.screen([size[0], high]), [0.0, top / high], [1.0; 2], theme::value_ink(theme::IMAGE));
            }
        }
        Mark::Face { picture, corners, ink } => {
            let [a, b, c, d] = corners.map(|p| lies.screen(p));
            ui.get_window_draw_list().add_image_quad(*picture, a, b, c, d, [0.0, 0.0], [1.0, 0.0], [1.0, 1.0], [0.0, 1.0], theme::value_ink(*ink));
        }
    }
}

/// The lines on the screen that are in sight, at most [`WIRES`] of them.
fn in_sight<'a>(lines: &'a [[[f32; 2]; 2]], lies: &'a Lies, on: &'a Touch) -> impl Iterator<Item = [[f32; 2]; 2]> + 'a {
    let there = |[a, b]: &[[f32; 2]; 2]| (0..2).all(|i| a[i].max(b[i]) >= on.min[i] && a[i].min(b[i]) <= on.max[i]);
    lines.iter().map(|l| l.map(|p| lies.screen(p))).filter(there).take(WIRES)
}

/// The triangles on the screen that are in sight.
fn in_view<'a>(faces: impl Iterator<Item = Corners> + 'a, lies: &'a Lies, on: &'a Touch) -> impl Iterator<Item = Corners> + 'a {
    let there = |c: &Corners| (0..2).all(|i| c.iter().any(|p| p[i] >= on.min[i]) && c.iter().any(|p| p[i] <= on.max[i]));
    faces.map(|c| c.map(|p| lies.screen(p))).filter(there)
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
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn a_drag_slides_the_picture_with_the_pointer() {
        let mut view = View::default();
        view.settle(SIZE, ROOM);
        view.slide([0.0; 2]);
        view.settle(SIZE, [300.0, 200.0]);
        assert_eq!(view.zoom, 0.75, "at rest it stays fitted");
        view.settle(SIZE, ROOM);
        let was = lies(&view, [0.0; 2], ROOM).pixel([400.0, 300.0]);
        view.slide([30.0, -10.0]);
        let now = lies(&view, [0.0; 2], ROOM).pixel([430.0, 290.0]);
        assert!((was[0] - now[0]).abs() < 0.01 && (was[1] - now[1]).abs() < 0.01, "{was:?} {now:?}");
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
        let mut view = View { zoom: 4.0, mid: [900.0, -40.0], fits: false, ..View::default() };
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
    fn only_lines_in_sight_are_drawn_and_not_without_end() {
        let on = Touch { min: [0.0; 2], max: [100.0; 2], ..Touch::default() };
        let lies = Lies { corner: [10.0, 10.0], zoom: 2.0 };
        let lines = [[[0.0, 0.0], [5.0, 5.0]], [[60.0, 0.0], [90.0, 5.0]], [[-20.0, 20.0], [90.0, 20.0]]];
        let seen: Vec<_> = in_sight(&lines, &lies, &on).collect();
        assert_eq!(seen, [[[10.0, 10.0], [20.0, 20.0]], [[-30.0, 50.0], [190.0, 50.0]]]);
        assert_eq!(in_sight(&[lines[0]].repeat(WIRES + 5), &lies, &on).count(), WIRES);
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
    }
}
