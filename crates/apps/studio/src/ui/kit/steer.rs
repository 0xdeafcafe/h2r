//! **Steer in 3D** (docs/apps/studio/design/tags.md, "Steer in 3D"): the rig
//! over a [`Stage`](super::stage::Stage) that places a camera or a marker
//! and turns it. Three rings turn it, a drag on the thing itself moves it
//! across the view, and with the keyboard on either the arrows do the same.
//! A controller's sticks move and turn it ([`pad`]).
//!
//! The rig keeps no place of its own: it draws the [`Stand`] it is given
//! and answers what was asked ([`Moved`]), so the screen that shows it
//! keeps the draft, and Return and Escape are its dialog's.
//!
//! ```text
//! let grips = rig.grips(ui);            // before the picture: they take the press first
//! let hit = Stage { .. }.show(ui, size);
//! let moved = rig.show(ui, grips, &hit.touch, &mut grip);
//! if !grip.held() { /* hit.turn looks round */ }
//! ```

use dear_imgui_rs::{Key, MouseButton, MouseCursor, TextureId, Ui, sys};

use super::bar;
use super::icon::{self, Icon};
use super::pad::{over, seconds};
use super::tips::Tip;
use super::tokens::{self as t, size, space};
use super::touch::{Touch, fill, text, touch};
use crate::theme;

type V3 = [f32; 3];

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

/// `at` and so far along each of `along`.
fn out(at: V3, along: &[(V3, f32)]) -> V3 {
    along.iter().fold(at, |p, (v, by)| std::array::from_fn(|i| p[i] + v[i] * by))
}

/// How big the rings are drawn, whatever the distance, in points.
const RING: f32 = 72.0;
/// How near the pointer has to be to a ring to take it.
const NEAR: f32 = 7.0;
const SEGMENTS: usize = 64;
/// The least a ball of the picture is across, for the pointer.
const LEAST: f32 = 16.0;
/// Where each ring has its knob, which the keyboard goes to.
const KNOB_AT: [f32; 3] = [0.9, 0.9, 0.7];
const KNOB: f32 = 12.0;
const BODY: f32 = 26.0;
/// A press of an arrow: how far it moves, in world units, and turns.
const STEP: f32 = 0.05;
const TURN: f32 = std::f32::consts::PI / 36.0;
/// What Shift makes of a drag and of a key.
const FINER: f32 = 0.1;
/// The controller: radians a second with a stick over.
const PAD_TURN: f32 = 1.6;

/// Where the thing stands in the picture's space, and its forward, left and
/// up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stand {
    pub at: V3,
    pub axes: [V3; 3],
}

impl Stand {
    /// It, moved or turned as asked.
    pub(crate) fn after(self, moved: Moved) -> Self {
        match moved {
            Moved::By(by) => Self { at: out(self.at, &[(by, 1.0)]), ..self },
            Moved::Turn(axis, by) => {
                let (sin, cos) = by.sin_cos();
                let turn = |v: V3| out([0.0; 3], &[(v, cos), (cross(axis, v), sin), (axis, dot(axis, v) * (1.0 - cos))]);
                Self { axes: self.axes.map(turn), ..self }
            }
        }
    }
}

/// What the picture is seen through: the eye, and across, up and away from
/// it.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Lens {
    pub eye: V3,
    pub across: V3,
    pub up: V3,
    pub away: V3,
    /// Half the picture's height, a unit away from the eye.
    pub tall: f32,
    /// The picture's corners on the screen.
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl Lens {
    fn half(&self) -> [f32; 2] {
        [0, 1].map(|i| (self.max[i] - self.min[i]) * 0.5)
    }

    /// How far in front of the eye `p` is.
    fn depth(&self, p: V3) -> f32 {
        dot(std::array::from_fn(|i| p[i] - self.eye[i]), self.away)
    }

    /// Points on the screen to a unit at `depth`.
    fn scale(&self, depth: f32) -> f32 {
        self.half()[1] / (self.tall * depth).max(1e-6)
    }

    /// Where `p` is on the screen; none behind the eye.
    pub(crate) fn see(&self, p: V3) -> Option<[f32; 2]> {
        let depth = self.depth(p);
        if depth < 1e-3 {
            return None;
        }
        let (d, s, [w, h]) = (std::array::from_fn(|i| p[i] - self.eye[i]), self.scale(depth), self.half());
        Some([self.min[0] + w + dot(d, self.across) * s, self.min[1] + h - dot(d, self.up) * s])
    }

    fn holds(&self, p: [f32; 2], room: f32) -> bool {
        (0..2).all(|i| p[i] > self.min[i] + room && p[i] < self.max[i] - room)
    }

    /// A ball of the picture's as an item of its own, `r` big in the
    /// picture's space and no smaller than a pointer can take. Draw it before
    /// the picture, which has the pointer everywhere else, and
    /// [`Lens::back`] after the last.
    pub(crate) fn ball(&self, ui: &Ui, label: &str, at: V3, r: f32, tip: &Tip<'_>) -> Option<Touch> {
        let middle = self.see(at)?;
        let side = (2.0 * r * self.scale(self.depth(at))).max(LEAST).min(self.half()[1]).round();
        if !self.holds(middle, side * 0.5) {
            return None;
        }
        ui.set_cursor_screen_pos(middle.map(|v| (v - side * 0.5).floor()));
        Some(touch(ui, label, [side; 2], tip))
    }

    /// The cursor back at the picture's corner.
    pub(crate) fn back(&self, ui: &Ui) {
        ui.set_cursor_screen_pos(self.min);
    }

    /// Another picture through the same lens, laid over this one.
    pub(crate) fn lay(&self, ui: &Ui, picture: TextureId) {
        ui.get_window_draw_list().add_image(picture, self.min, self.max, [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE));
    }

    /// A chip over a point of the picture; none where that is not in it.
    pub(crate) fn chip(&self, ui: &Ui, at: V3, name: &str, facts: &str) {
        if let Some(p) = self.see(at).filter(|p| self.holds(*p, 0.0)) {
            bar::facts_at(ui, p, [self.min, self.max], name, facts);
        }
    }

    /// A chip at the foot of the picture.
    pub(crate) fn foot(&self, ui: &Ui, words: &str) {
        let inset = space::word();
        bar::facts(ui, [self.min[0] + inset, self.max[1] - inset], self.max[0] - self.min[0] - 2.0 * inset, words, "");
    }
}

/// What a drag, a key or a stick asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Moved {
    /// By this much, in the picture's space.
    By(V3),
    /// Round this axis of the picture's space, in radians.
    Turn(V3, f32),
}

/// A part of the rig.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    Body,
    Ring(usize),
}

/// What the pointer holds of a rig, kept between frames.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Grip {
    /// The part, and where on its ring it was taken.
    on: Option<(Part, f32)>,
}

impl Grip {
    /// The rig has the pointer: the picture is not looked round.
    pub(crate) fn held(&self) -> bool {
        self.on.is_some()
    }
}

/// A ring: what it turns round, and the two ways it goes out from there.
/// They turn with the thing, so a place on a ring stays under the pointer.
#[derive(Clone, Copy, Debug)]
struct Ring {
    axis: V3,
    out: [V3; 2],
}

/// The words of each ring: its name, what a drag does.
const RINGS: [(&str, &str); 3] = [
    ("Roll", "Leans it to a side: drag it, or Left and Right. Shift is finer"),
    ("Tilt", "Points it up or down: drag it, or Up and Down. Shift is finer"),
    ("Turn", "Turns it round: drag it, or Left and Right. Shift is finer"),
];

/// What Left, Right, Up and Down do to each ring.
const KEYS: [[i8; 4]; 3] = [[-1, 1, 0, 0], [0, 0, -1, 1], [1, -1, 0, 0]];

#[derive(Clone, Copy, Debug)]
pub(crate) struct Rig<'a> {
    pub id: &'a str,
    /// What is steered, as its tip names it.
    pub name: &'a str,
    pub icon: Icon,
    pub stand: Stand,
    /// What is up in the picture's space: it turns round this.
    pub up: V3,
    pub lens: Lens,
    /// Half the width and height of what it sees, a unit away, for one that
    /// sees; and how far off that is drawn.
    pub sees: Option<([f32; 2], f32)>,
    /// Which rings it has: the one that leans it, tilts it and turns it.
    pub turns: [bool; 3],
}

/// The rig's own items, drawn before the picture under it.
pub(crate) struct Grips {
    body: Option<Touch>,
    knobs: [Option<Touch>; 3],
}

impl Rig<'_> {
    fn rings(&self) -> [Ring; 3] {
        let [forward, left, up] = self.stand.axes;
        // Level with the ground, whatever way it points.
        let level = |v: V3| {
            let flat = out(v, &[(self.up, -dot(v, self.up))]);
            let long = dot(flat, flat).sqrt();
            (long > 1e-3).then(|| flat.map(|c| c / long))
        };
        let ahead = level(forward).or_else(|| level(up)).unwrap_or(forward);
        [
            Ring { axis: forward, out: [left, up] },
            Ring { axis: left, out: [up, forward] },
            Ring { axis: self.up, out: [ahead, cross(self.up, ahead)] },
        ]
    }

    /// How big the rings are in the picture's space.
    fn radius(&self) -> f32 {
        RING / self.lens.scale(self.lens.depth(self.stand.at))
    }

    fn on_ring(&self, ring: &Ring, angle: f32) -> V3 {
        let (sin, cos) = angle.sin_cos();
        let r = self.radius();
        out(self.stand.at, &[(ring.out[0], cos * r), (ring.out[1], sin * r)])
    }

    /// The rig's items: the thing itself and a knob on each ring. Draw them
    /// before the picture, which has the pointer everywhere else.
    pub(crate) fn grips(&self, ui: &Ui) -> Grips {
        let item = |id: &str, at: Option<[f32; 2]>, side: f32, tip: Tip<'_>| {
            let at = at.filter(|p| self.lens.holds(*p, side))?;
            ui.set_cursor_screen_pos(at.map(|v| (v - side * 0.5).floor()));
            Some(touch(ui, &format!("##{}-{id}", self.id), [side; 2], &tip))
        };
        let tip = Tip::new(self.name, "Moves it: drag it, or the arrows, and Page Up and Page Down for further and nearer. Shift is finer");
        let body = item("move", self.lens.see(self.stand.at), BODY, tip);
        let rings = self.rings();
        let knobs = std::array::from_fn(|n| {
            let (name, does) = RINGS[n];
            let at = self.lens.see(self.on_ring(&rings[n], KNOB_AT[n])).filter(|_| self.turns[n]);
            item(["roll", "tilt", "turn"][n], at, KNOB, Tip::new(name, does))
        });
        ui.set_cursor_screen_pos(self.lens.min);
        Grips { body, knobs }
    }

    /// The ring under `mouse`, and where on it: the nearer half wins.
    fn under(&self, mouse: [f32; 2]) -> Option<(usize, f32)> {
        let centre = self.lens.depth(self.stand.at);
        let mut best: Option<(bool, f32, usize, f32)> = None;
        for (n, ring) in self.rings().iter().enumerate().filter(|(n, _)| self.turns[*n]) {
            for i in 0..SEGMENTS * 2 {
                let angle = i as f32 * std::f32::consts::PI / SEGMENTS as f32;
                let p = self.on_ring(ring, angle);
                let Some(at) = self.lens.see(p) else { continue };
                let far = (at[0] - mouse[0]).hypot(at[1] - mouse[1]);
                let behind = self.lens.depth(p) > centre + self.radius() * 0.05;
                if far < NEAR && best.is_none_or(|(b, f, ..)| (behind, far) < (b, f)) {
                    best = Some((behind, far, n, angle));
                }
            }
        }
        best.map(|(_, _, n, angle)| (n, angle))
    }

    /// How far a drag of `by` turns the ring taken at `angle`: along the
    /// way the ring runs there, on the screen.
    fn turned(&self, ring: &Ring, angle: f32, by: [f32; 2]) -> f32 {
        const BIT: f32 = 0.02;
        let ends = [angle - BIT, angle + BIT].map(|a| self.lens.see(self.on_ring(ring, a)));
        let [Some(a), Some(b)] = ends else { return 0.0 };
        // Points a radian. Where the ring runs straight at the eye it is
        // held to a share of its size, so a small drag is no wild turn.
        let way = [0, 1].map(|i| (b[i] - a[i]) / (2.0 * BIT));
        let long = way[0].hypot(way[1]);
        if long < 1e-3 {
            return 0.0;
        }
        (by[0] * way[0] + by[1] * way[1]) / (long * long.max(RING * 0.3))
    }

    /// How far a drag of `by` points across the picture moves it.
    fn dragged(&self, by: [f32; 2]) -> V3 {
        let k = 1.0 / self.lens.scale(self.lens.depth(self.stand.at));
        out([0.0; 3], &[(self.lens.across, by[0] * k), (self.lens.up, -by[1] * k)])
    }

    /// Paint it over the picture, and answer what was asked. `stage` is the
    /// picture's own touch: a press near a ring takes the ring.
    pub(crate) fn show(&self, ui: &Ui, grips: Grips, stage: &Touch, grip: &mut Grip) -> Option<Moved> {
        let posed = crate::ui::kit::touch::posed().is_some();
        let mouse = ui.io().mouse_pos();
        let near = if stage.hovered && !posed { self.under(mouse) } else { None };
        let mut fresh = false;
        if grip.on.is_some() && !ui.is_mouse_down(MouseButton::Left) {
            grip.on = None;
        } else if grip.on.is_none() {
            let knob = grips.knobs.iter().position(|k| k.is_some_and(|k| k.pressed));
            grip.on = if grips.body.is_some_and(|b| b.pressed) {
                Some((Part::Body, 0.0))
            } else if let Some(n) = knob {
                Some((Part::Ring(n), KNOB_AT[n]))
            } else {
                near.filter(|_| stage.pressed).map(|(n, angle)| (Part::Ring(n), angle))
            };
            fresh = grip.on.is_some();
        }
        let hot = grip.on.map(|(part, _)| part).or_else(|| {
            let knob = grips.knobs.iter().position(|k| k.is_some_and(|k| k.hovered || k.focused));
            let body = grips.body.is_some_and(|b| b.hovered || b.focused).then_some(Part::Body);
            body.or(knob.or(near.map(|(n, _)| n)).map(Part::Ring))
        });
        self.paint(ui, &grips, hot);
        if posed {
            return None;
        }
        if hot.is_some() {
            ui.set_mouse_cursor(Some(if hot == Some(Part::Body) { MouseCursor::ResizeAll } else { MouseCursor::Hand }));
        }
        let finer = if ui.io().key_shift() { FINER } else { 1.0 };
        let by = ui.io().mouse_delta().map(|d| d * finer);
        let asked = match grip.on.filter(|_| !fresh && by != [0.0; 2]) {
            Some((Part::Body, _)) => Some(Moved::By(self.dragged(by))),
            Some((Part::Ring(n), angle)) => {
                let ring = self.rings()[n];
                Some(Moved::Turn(ring.axis, self.turned(&ring, angle, by))).filter(|m| !matches!(m, Moved::Turn(_, 0.0)))
            }
            None => None,
        };
        asked.or_else(|| self.keys(ui, &grips, finer))
    }

    fn keys(&self, ui: &Ui, grips: &Grips, finer: f32) -> Option<Moved> {
        const ARROWS: [Key; 4] = [Key::LeftArrow, Key::RightArrow, Key::UpArrow, Key::DownArrow];
        let mut asked = None;
        if let Some(body) = &grips.body {
            let Lens { across, up, away, .. } = self.lens;
            let ways = [(across, -1.0), (across, 1.0), (up, 1.0), (up, -1.0), (away, 1.0), (away, -1.0)];
            for (key, (way, sign)) in ARROWS.into_iter().chain([Key::PageUp, Key::PageDown]).zip(ways) {
                if body.key(ui, key) {
                    asked = Some(Moved::By(way.map(|c| c * sign * STEP * finer)));
                }
            }
        }
        for (n, knob) in grips.knobs.iter().enumerate() {
            let Some(knob) = knob else { continue };
            for (key, sign) in ARROWS.into_iter().zip(KEYS[n]) {
                if knob.key(ui, key) && sign != 0 {
                    asked = Some(Moved::Turn(self.rings()[n].axis, f32::from(sign) * TURN * finer));
                }
            }
        }
        asked
    }

    fn paint(&self, ui: &Ui, grips: &Grips, hot: Option<Part>) {
        let Lens { min, max, .. } = self.lens;
        let dl = theme::paint();
        let _in = dl.clip(min, max);
        self.paint_sight(ui);
        let centre = self.lens.depth(self.stand.at);
        for (n, ring) in self.rings().iter().enumerate().filter(|(n, _)| self.turns[*n]) {
            let on = hot == Some(Part::Ring(n));
            let ink = theme::AXES[n];
            // The far half is dim, and under the near one.
            for far in [true, false] {
                let ink = [ink[0], ink[1], ink[2], if far { 0.35 } else { 1.0 }];
                for i in 0..SEGMENTS {
                    let ends = [i, i + 1].map(|k| self.on_ring(ring, k as f32 * std::f32::consts::TAU / SEGMENTS as f32));
                    let behind = (self.lens.depth(ends[0]) + self.lens.depth(ends[1])) * 0.5 > centre + self.radius() * 0.05;
                    if behind == far
                        && let [Some(a), Some(b)] = ends.map(|p| self.lens.see(p))
                    {
                        dl.add_line(a, b, theme::ink(ink)).thickness(if on { 3.5 } else { 2.0 }).build();
                    }
                }
            }
            if let Some(knob) = &grips.knobs[n] {
                let mid = [0, 1].map(|i| (knob.min[i] + knob.max[i]) * 0.5);
                dl.add_circle(mid, KNOB * 0.5 - 1.0, theme::ink(if on { t::ON_SELECTED } else { ink })).build();
                knob.ring(ui, &dl, false);
            }
        }
        if let Some(body) = &grips.body {
            let face = if hot == Some(Part::Body) { t::ACCENT } else { t::WINDOW };
            fill(&dl, body.min, body.max, face);
            let inset = (BODY - size::ICON) * 0.5;
            icon::on_face(ui, self.icon, body.min.map(|v| v + inset), size::ICON, 1.0, hot == Some(Part::Body));
            body.ring(ui, &dl, false);
        }
    }

    /// What it sees: four edges from it, and the frame at their ends.
    fn paint_sight(&self, ui: &Ui) {
        let Some(([wide, tall], reach)) = self.sees else { return };
        let [forward, left, up] = self.stand.axes;
        let corner = |x: f32, y: f32| out(self.stand.at, &[(forward, reach), (left, -x * wide * reach), (up, y * tall * reach)]);
        let frame = [[-1.0, 1.0], [1.0, 1.0], [1.0, -1.0], [-1.0, -1.0]].map(|[x, y]| self.lens.see(corner(x, y)));
        let from = self.lens.see(self.stand.at);
        let dl = theme::paint();
        let gold = t::GOLD;
        let glow = theme::ink([gold[0], gold[1], gold[2], 0.08]);
        for i in 0..4 {
            let (a, b) = (frame[i], frame[(i + 1) % 4]);
            if let (Some(o), Some(a), Some(b)) = (from, a, b) {
                ui.get_window_draw_list().add_triangle(o, a, b, glow).filled(true).build();
            }
            for (p, q) in [(from, a), (a, b)] {
                if let (Some(p), Some(q)) = (p, q) {
                    dl.add_line(p, q, theme::ink(gold)).thickness(1.5).build();
                }
            }
        }
    }

    /// Where it is and how it is turned, on a plate beside it.
    pub(crate) fn readout(&self, ui: &Ui, lines: [&str; 2]) {
        let Some(at) = self.lens.see(self.stand.at) else { return };
        let Lens { min, max, .. } = self.lens;
        let w = lines.map(|l| ui.calc_text_size(l)[0]).into_iter().fold(0.0, f32::max).ceil() + 2.0 * space::WORD;
        let h = 2.0 * size::ROW + space::ICON;
        let x = (at[0] + RING + space::WORD).clamp(min[0] + space::WORD, (max[0] - w - space::WORD).max(min[0]));
        // Under the switches along the picture's top.
        let top = min[1] + size::TOOL + 2.0 * space::WORD;
        let y = (at[1] - RING - space::WORD).clamp(top, (max[1] - h - space::WORD).max(top));
        ui.set_cursor_screen_pos([x, y]);
        bar::plate(ui, [w, h]);
        for (n, words) in lines.into_iter().enumerate() {
            let row = y + space::ICON * 0.5 + n as f32 * size::ROW;
            text(ui, &theme::paint(), x + space::WORD, row, size::ROW, w, t::TEXT, words);
        }
        ui.set_cursor_screen_pos(min);
    }
}

/// The other view of the steered thing, `size` big at the cursor, under its
/// name: what it sees, or while it is looked through, the thing itself.
/// Whether it was pressed, which changes the two over.
pub(crate) fn sight(ui: &Ui, id: &str, tip: Tip<'_>, picture: Option<TextureId>, size: [f32; 2]) -> bool {
    let words = tip.name;
    let on = touch(ui, &format!("##{id}"), size, &tip);
    let dl = theme::paint();
    fill(&dl, on.min, on.max, t::WELL);
    if let Some(picture) = picture {
        ui.get_window_draw_list().add_image(picture, on.min, on.max, [0.0; 2], [1.0; 2], theme::value_ink(theme::IMAGE));
    }
    super::touch::line(&dl, on.min, on.max, on.ease(t::ACCENT, t::LINK, t::LINK));
    let w = (ui.calc_text_size(words)[0].ceil() + 2.0 * space::WORD).min(size[0]);
    let a = on.min.map(|v| v + 1.0);
    fill(&dl, a, [a[0] + w, a[1] + size::ROW], t::WINDOW);
    text(ui, &dl, a[0] + space::WORD, a[1], size::ROW, w, t::TEXT, words);
    on.ring(ui, &dl, false);
    on.clicked
}

/// What a controller asks for this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Pad {
    /// Ahead, left and up, in world units.
    pub go: V3,
    /// Turned, tilted down and leaned right, in radians.
    pub turn: V3,
    /// A was pressed: keep it. B: go back.
    pub keep: bool,
    pub leave: bool,
}

impl Pad {
    pub(crate) fn moves(&self) -> bool {
        self.go != [0.0; 3] || self.turn != [0.0; 3]
    }
}

/// The controller while the dialog has it ([`super::pad::want`]): the left
/// stick goes ahead and to the sides, the triggers down and up, the right
/// stick turns and tilts, the bumpers lean. A keeps, B goes back. With the
/// left stick full over it goes `pace` world units a second. All still where
/// none is connected.
pub(crate) fn pad(ui: &Ui, pace: f32) -> Pad {
    if crate::ui::kit::touch::posed().is_some() {
        return Pad::default();
    }
    let dt = seconds(ui);
    let axis = |more: Key, less: Key| over(more) - over(less);
    let go = [axis(Key::GamepadLStickUp, Key::GamepadLStickDown), axis(Key::GamepadLStickLeft, Key::GamepadLStickRight), axis(Key::GamepadR2, Key::GamepadL2)];
    let turn = [axis(Key::GamepadRStickLeft, Key::GamepadRStickRight), axis(Key::GamepadRStickDown, Key::GamepadRStickUp), axis(Key::GamepadR1, Key::GamepadL1)];
    let pad = Pad {
        go: go.map(|v| v * pace * dt),
        turn: turn.map(|v| v * PAD_TURN * dt),
        keep: ui.is_key_pressed_with_repeat(Key::GamepadFaceDown, false),
        leave: ui.is_key_pressed_with_repeat(Key::GamepadFaceRight, false),
    };
    if pad.moves() {
        crate::perf::keep_drawing("controller");
    }
    pad
}

/// Keep `keys` from moving the keyboard's ring while they steer.
pub(crate) fn claim(keys: &[Key]) {
    // SAFETY: claims keys on the UI thread's context, inside a window, for
    // the frame to come.
    unsafe {
        let owner = sys::igGetID_Str(c"steer-keys".as_ptr());
        for key in keys {
            sys::igSetKeyOwner(*key as sys::ImGuiKey, owner, 0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ten away on the side the thing's right is, level with it.
    fn rig() -> Rig<'static> {
        let lens = Lens { eye: [0.0, -10.0, 0.0], across: [1.0, 0.0, 0.0], up: [0.0, 0.0, 1.0], away: [0.0, 1.0, 0.0], tall: 0.5, min: [0.0; 2], max: [800.0, 600.0] };
        let stand = Stand { at: [0.0; 3], axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };
        Rig { id: "rig", name: "Camera", icon: Icon::Camera, stand, up: [0.0, 0.0, 1.0], lens, sees: None, turns: [true; 3] }
    }

    fn close(a: [f32; 2], b: [f32; 2]) -> bool {
        (0..2).all(|i| (a[i] - b[i]).abs() < 0.01)
    }

    #[test]
    fn a_place_is_seen_where_it_is() {
        let lens = rig().lens;
        assert!(close(lens.see([0.0; 3]).unwrap(), [400.0, 300.0]));
        // Half the height at ten away is five units.
        assert!(close(lens.see([0.0, 0.0, 5.0]).unwrap(), [400.0, 0.0]));
        assert!(close(lens.see([5.0, 0.0, 0.0]).unwrap(), [700.0, 300.0]));
        assert!(lens.see([0.0, -11.0, 0.0]).is_none(), "behind the eye");
    }

    #[test]
    fn a_ring_it_does_not_have_is_not_taken() {
        let all = rig();
        let on = all.lens.see(all.on_ring(&all.rings()[2], 0.4)).unwrap();
        assert_eq!(all.under(on).map(|(n, _)| n), Some(2));
        let tilts = Rig { turns: [false, true, false], ..rig() };
        assert_ne!(tilts.under(on).map(|(n, _)| n), Some(2));
    }

    #[test]
    fn a_drag_keeps_it_under_the_pointer() {
        let r = rig();
        let by = r.dragged([60.0, -30.0]);
        assert!(close(r.lens.see(by).unwrap(), [460.0, 270.0]), "{by:?}");
    }

    #[test]
    fn the_rings_are_as_big_wherever_it_stands() {
        for y in [0.0, 30.0] {
            let mut r = rig();
            r.stand.at = [0.0, y, 0.0];
            let top = r.lens.see(r.on_ring(&r.rings()[1], 0.0)).unwrap();
            assert!((300.0 - top[1] - RING).abs() < 0.01, "{top:?}");
        }
    }

    #[test]
    fn a_ring_is_taken_on_its_line_and_follows_the_pointer() {
        let r = rig();
        // The one round its left faces this eye.
        let (n, angle) = r.under([400.0 + RING, 300.0]).unwrap();
        assert_ne!(n, 0, "the one round its forward is edge on through the middle");
        assert!(r.under([400.0 + RING * 0.5, 300.0 + RING * 0.4]).is_none(), "between the rings is the picture's");

        let tilt = r.rings()[1];
        let (n, angle) = if n == 1 { (n, angle) } else { (1, std::f32::consts::FRAC_PI_2) };
        assert_eq!(n, 1);
        let by = r.turned(&tilt, angle, [0.0, 7.2]);
        assert!((by.abs() - 0.1).abs() < 0.005, "a tenth of the ring's radius is a tenth of a radian: {by}");
        assert!(by > 0.0, "its front goes down with the pointer, as a turn round its left does");
    }

    #[test]
    fn a_ring_turns_level_even_when_it_points_straight_up() {
        let mut r = rig();
        r.stand.axes = [[0.0, 0.0, 1.0], [0.0, 1.0, 0.0], [-1.0, 0.0, 0.0]];
        let turn = r.rings()[2];
        assert!(turn.out.iter().all(|v| v[2].abs() < 1e-6 && (dot(*v, *v) - 1.0).abs() < 1e-4), "{turn:?}");
    }
}
