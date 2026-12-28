//! The triangles of a shape, its balls and its chips. One [`Drawing`] is kept
//! and filled again, so a shape that changes takes no new room.
//!
//! Lengths are shares of [`Stage::unit`], which goes by the model's size: a
//! fan reaches about half as far as its model does.

use std::f32::consts::{FRAC_PI_2, PI, TAU};

use crate::solid::{Film, Stuff, Vertex, arrow, ball_film, ball_solid, dashes, quad, ring, rod, tube};
use crate::space::{out, sub, unit};
use crate::{Frame, Grip, Ray, Shape, V3};

const REACH: f32 = 1.45;
const HOLE: f32 = 0.26;
const THICK: f32 = 0.055;
const KNOB: f32 = 0.095;
const WALL: f32 = 1.05;
/// Clear of the floor it lies on.
const LIFT: f32 = 0.012;
/// An offset's arrows, from the thing they move.
const ARROW: [f32; 2] = [0.12, 0.85];
/// A cone that goes further than this is cut there.
const FURTHEST: f32 = 4.0;
/// Which way the ball that sizes a sphere is from its middle.
const SIZES: V3 = [-0.720, 0.605, 0.340];

const WHITE: V3 = [1.0; 3];

/// What the shapes stand on and how big they are drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub unit: f32,
    /// How high the floor is.
    pub floor: f32,
}

impl Stage {
    /// For a model as big as `lo` to `hi`, standing on its lowest point.
    pub fn of((lo, hi): (V3, V3)) -> Self {
        let whole = crate::space::long(sub(hi, lo));
        Self { unit: (whole * 0.155).max(0.01), floor: lo[2] }
    }

    fn u(&self, v: f32) -> f32 {
        v * self.unit
    }
}

/// The colours that are the editor's own: its accent, and X, Y and Z.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Inks {
    pub accent: V3,
    pub axes: [V3; 3],
}

/// `ink`, so much of the way to white.
fn pale(ink: V3, by: f32) -> V3 {
    ink.map(|c| c + (1.0 - c) * by)
}

/// A part to take hold of: a ball at `at`, or an arrow from there to `to`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Grab {
    /// Which of the shapes drawn it is of.
    pub item: usize,
    pub grip: Grip,
    pub at: V3,
    pub to: Option<V3>,
    pub r: f32,
}

/// A number beside its ball.
#[derive(Clone, Debug, PartialEq)]
pub struct Chip {
    pub item: usize,
    pub grip: Grip,
    pub at: V3,
    pub number: String,
    pub word: &'static str,
}

/// Shapes as triangles, ready to draw.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drawing {
    pub solid: Vec<Vertex>,
    pub film: Vec<Vertex>,
    pub grabs: Vec<Grab>,
    pub chips: Vec<Chip>,
}

impl Shape {
    /// The unit way of a fan's angle.
    pub(crate) fn way(&self, frame: &Frame, angle: f32) -> V3 {
        let side = if matches!(self, Self::Tilt { .. }) { frame.axes[2] } else { frame.axes[1] };
        let (sin, cos) = angle.sin_cos();
        std::array::from_fn(|i| frame.axes[0][i] * cos + side[i] * sin)
    }

    /// The way the plane of its angles faces.
    pub(crate) fn face(&self, frame: &Frame) -> V3 {
        if matches!(self, Self::Tilt { .. }) { frame.axes[1].map(|c| -c) } else { frame.axes[2] }
    }

    /// The frame it is drawn in: a fan and an entry are level, and an entry
    /// lies on the floor under its marker.
    pub fn stands(&self, stage: &Stage, frame: &Frame) -> Frame {
        match self {
            Self::Turn { .. } | Self::Tilt { .. } => frame.level(),
            Self::Entry { .. } => {
                let level = frame.level();
                Frame { at: [level.at[0], level.at[1], stage.floor + stage.u(LIFT)], ..level }
            }
            _ => *frame,
        }
    }

    /// How far out its angles are drawn, and whether that is short of what the
    /// field says.
    fn radius(&self, stage: &Stage) -> (f32, bool) {
        match *self {
            Self::Entry { radius, .. } | Self::Ball { radius } => (radius, false),
            Self::Cone { reach: Some(reach), .. } if reach > 0.0 => (reach.min(stage.u(FURTHEST)), reach > stage.u(FURTHEST)),
            _ => (stage.u(REACH), false),
        }
    }

    /// Where the ball of `grip` is. `frame` is the one its field hangs from.
    pub fn grip_at(&self, stage: &Stage, frame: &Frame, grip: Grip) -> V3 {
        let stands = self.stands(stage, frame);
        let (r, _) = self.radius(stage);
        match (*self, grip) {
            (Self::Turn { .. } | Self::Tilt { .. } | Self::Cone { .. } | Self::Entry { .. }, Grip::Lo | Grip::Hi | Grip::Half) => {
                out(stands.at, self.way(&stands, self.value(grip).unwrap_or(0.0)), r)
            }
            (Self::Entry { .. } | Self::Cone { .. }, _) => out(stands.at, stands.axes[0], r),
            (Self::Ball { .. }, _) => out(stands.at, sizes(&stands), r),
            (Self::Offset { by }, Grip::Axis(n)) => out(stands.point(by), stands.axes[usize::from(n).min(2)], stage.u(ARROW[1])),
            (Self::Offset { by }, _) => stands.point(by),
            _ => stands.at,
        }
    }
}

/// The way of a sphere's ball.
pub(crate) fn sizes(frame: &Frame) -> V3 {
    let at = Frame { at: [0.0; 3], ..*frame }.point(SIZES);
    unit(at).unwrap_or(frame.axes[0])
}

impl Drawing {
    /// Empty, with the room it has.
    pub fn clear(&mut self) {
        self.solid.clear();
        self.film.clear();
        self.grabs.clear();
        self.chips.clear();
    }

    /// Adds `shape`, number `item`: whole when `strong`, with its balls and
    /// its numbers, else as a thin line.
    pub fn add(&mut self, item: usize, stage: &Stage, shape: &Shape, frame: &Frame, strong: bool, inks: &Inks) {
        let stands = shape.stands(stage, frame);
        if !strong {
            return self.faint(stage, shape, &stands, inks);
        }
        match *shape {
            Shape::Turn { lo, hi } | Shape::Tilt { lo, hi } => self.fan(stage, shape, &stands, [lo, hi], inks),
            Shape::Entry { radius, half } => self.entry(stage, shape, &stands, frame.at, [radius, half], inks),
            Shape::Cone { half, .. } => self.cone(stage, shape, &stands, half, inks),
            Shape::Ball { radius } => self.sphere(stage, &stands, radius, inks),
            Shape::Offset { by } => self.offset(stage, &stands, by, inks),
        }
        self.balls(item, stage, shape, frame, inks);
    }

    fn faint(&mut self, stage: &Stage, shape: &Shape, at: &Frame, inks: &Inks) {
        let stuff = Stuff::new(pale(inks.accent.map(|c| c * 0.35), 0.15), 0.05);
        let (r, _) = shape.radius(stage);
        let ends = match *shape {
            Shape::Turn { .. } if shape.is_free() => [-PI, PI],
            Shape::Tilt { .. } if shape.is_free() => [-FRAC_PI_2, FRAC_PI_2],
            Shape::Turn { lo, hi } | Shape::Tilt { lo, hi } => [lo, hi],
            Shape::Entry { .. } => [-PI, PI],
            Shape::Cone { half, .. } => [-half, half],
            Shape::Ball { .. } | Shape::Offset { .. } => return,
        };
        self.arc(shape, at, ends, r, stage.u(0.006), stuff);
    }

    fn arc(&mut self, shape: &Shape, at: &Frame, [lo, hi]: [f32; 2], r: f32, thick: f32, stuff: Stuff) {
        let n = steps(lo, hi);
        tube(&mut self.solid, n, shape.face(at), thick, stuff, |t| out(at.at, shape.way(at, lo + (hi - lo) * t), r));
    }

    /// A slab between two angles and two distances, thick below its plane.
    fn slab(&mut self, shape: &Shape, at: &Frame, [lo, hi]: [f32; 2], [from, to]: [f32; 2], thick: f32, film: Film, more: f32) {
        let n = steps(lo, hi);
        let face = shape.face(at);
        let edge = |i: usize| shape.way(at, lo + (hi - lo) * i as f32 / n as f32);
        for i in 0..n {
            let [a, b] = [edge(i), edge(i + 1)];
            for (up, look) in [(thick * 0.5, face), (-thick * 0.5, face.map(|c| -c))] {
                let corner = |way: V3, r: f32| film.at(out(out(at.at, way, r), face, up), look, more * (r / to.max(1e-6)).powi(2), 1.0);
                // Rings, so the way it covers more further out is smooth.
                let rings = 6;
                for k in 0..rings {
                    let [near, far] = [k, k + 1].map(|k| from + (to - from) * k as f32 / rings as f32);
                    quad(&mut self.film, [corner(a, near), corner(a, far), corner(b, far), corner(b, near)]);
                }
            }
        }
    }

    fn fan(&mut self, stage: &Stage, shape: &Shape, at: &Frame, [lo, hi]: [f32; 2], inks: &Inks) {
        let u = |v| stage.u(v);
        let bright = Stuff::new(inks.accent, 0.45);
        let level = matches!(shape, Shape::Turn { .. });
        let whole = if level { PI } else { FRAC_PI_2 };
        let free = shape.is_free();
        let (r, _) = shape.radius(stage);
        if free {
            self.arc(shape, at, [-whole, whole], r, u(0.008), Stuff::new(pale(inks.accent, 0.2), 0.3));
        } else {
            let film = Film { ink: inks.accent, cover: if level { 0.17 } else { 0.2 }, edge: 0.35, calm: 0.0 };
            self.slab(shape, at, [lo, hi], [u(HOLE), r], u(THICK), film, 1.5);
            self.arc(shape, at, [lo, hi], r, u(0.02), bright);
            self.arc(shape, at, [lo, hi], u(HOLE), u(0.01), Stuff::new(inks.accent, 0.4));
            for end in [lo, hi] {
                let way = shape.way(at, end);
                rod(&mut self.solid, out(at.at, way, u(HOLE)), out(at.at, way, r), [u(0.014); 2], 12, bright);
            }
            let rest = Stuff::new([0.49, 0.53, 0.58], 0.15);
            if level && hi - lo < TAU - 0.02 {
                // The rest of the circle, broken.
                let gap = TAU - (hi - lo);
                for n in 0..24 {
                    let ends = [0.0, 0.5].map(|half| hi + gap * (n as f32 + half) / 24.0).map(|a| out(at.at, shape.way(at, a), r));
                    rod(&mut self.solid, ends[0], ends[1], [u(0.005); 2], 6, rest);
                }
            }
        }
        // Ticks: a long white one every so often.
        let (every, long) = if level { (15, 45) } else { (10, 30) };
        let [first, last] = if free { [-whole, whole] } else { [lo, hi] }.map(f32::to_degrees);
        let clear = shape.face(at).map(|c| c * u(THICK) * 0.55);
        for n in (first / every as f32).ceil() as i32..=(last / every as f32).floor() as i32 {
            let big = n * every % long == 0;
            let way = shape.way(at, ((n * every) as f32).to_radians());
            let [a, b] = [r - u(if big { 0.17 } else { 0.08 }), r].map(|r| out(out(at.at, way, r), clear, 1.0));
            let ink = if big { WHITE } else { pale(inks.accent, 0.5) };
            rod(&mut self.solid, a, b, [u(if big { 0.011 } else { 0.007 }); 2], 8, Stuff::new(ink, 0.4));
        }
        // Which way it looks when it looks to neither side: inside the fan.
        let ahead = if free { 0.0 } else { 0.0f32.clamp(lo, hi) };
        let way = shape.way(at, ahead);
        if !level && !free {
            dashes(&mut self.solid, out(at.at, at.axes[0], u(HOLE)), out(at.at, at.axes[0], u(1.7)), u(0.007), u(0.09), Stuff::new([0.77, 0.8, 0.84], 0.5));
        }
        let lift = clear.map(|c| c * 1.2);
        arrow(&mut self.solid, out(out(at.at, way, u(0.16)), lift, 1.0), out(out(at.at, way, u(1.12)), lift, 1.0), u(0.02), Stuff::new(WHITE, 0.35));
        ball_solid(&mut self.solid, at.at, u(0.1), Stuff::new([0.91, 0.93, 0.96], 0.15));
    }

    /// `mark` is the marker itself, over the entry on the floor.
    fn entry(&mut self, stage: &Stage, shape: &Shape, at: &Frame, mark: V3, [radius, half]: [f32; 2], inks: &Inks) {
        let u = |v| stage.u(v);
        let bright = Stuff::new(inks.accent, 0.5);
        let soft = |cover, edge, calm| Film { ink: inks.accent, cover, edge, calm };
        self.slab(shape, at, [-PI, PI], [0.0, radius], 0.0, soft(0.035, 0.0, 1.0), 1.0);
        self.arc(shape, at, [-PI, PI], radius, u(0.011), Stuff::new(pale(inks.accent, 0.3), 0.35));
        self.arc(shape, at, [-half, half], radius, u(0.024), bright);
        self.slab(shape, &Frame { at: out(at.at, at.axes[2], u(0.02)), ..*at }, [-half, half], [0.0, radius], u(0.02), soft(0.1, 0.35, 1.0), 1.0);
        // The wall of it, fading upwards.
        let n = steps(-half, half);
        let up = at.axes[2];
        let film = soft(0.34, 0.1, 0.0);
        let fade = |t: f32| (1.0 - t).powf(1.6);
        let rows = 6;
        for k in 0..rows {
            let [low, high] = [k, k + 1].map(|k| k as f32 / rows as f32);
            let corner = |foot: V3, look: V3, t: f32| film.at(out(foot, up, u(WALL) * t), look, 0.3, fade(t));
            for i in 0..n {
                let [a, b] = [i, i + 1].map(|i| shape.way(at, -half + 2.0 * half * i as f32 / n as f32));
                let [p, q] = [a, b].map(|way| out(at.at, way, radius));
                quad(&mut self.film, [corner(p, a, low), corner(q, b, low), corner(q, b, high), corner(p, a, high)]);
            }
            if half < PI {
                for end in [-half, half] {
                    let foot = out(at.at, shape.way(at, end), radius);
                    let look = shape.way(at, end + FRAC_PI_2);
                    quad(&mut self.film, [corner(at.at, look, low), corner(foot, look, low), corner(foot, look, high), corner(at.at, look, high)]);
                }
            }
        }
        if half < PI {
            for end in [-half, half] {
                rod(&mut self.solid, at.at, out(at.at, shape.way(at, end), radius), [u(0.012); 2], 12, Stuff::new(inks.accent, 0.45));
            }
        }
        let over = out(at.at, up, u(0.06));
        arrow(&mut self.solid, out(over, at.axes[0], radius * 0.86), out(over, at.axes[0], radius * 0.2), u(0.028), Stuff::new(WHITE, 0.35));
        dashes(&mut self.solid, at.at, mark, u(0.009), u(0.09), Stuff::new([0.84, 0.9, 0.97], 0.5));
        ball_solid(&mut self.solid, mark, u(0.06), Stuff::new(WHITE, 0.4));
    }

    fn cone(&mut self, stage: &Stage, shape: &Shape, at: &Frame, half: f32, inks: &Inks) {
        let u = |v| stage.u(v);
        let (r, _) = shape.radius(stage);
        let [ahead, left, up] = at.axes;
        let on = |turn: f32, angle: f32| -> V3 {
            let ((ts, tc), (s, c)) = (turn.sin_cos(), angle.sin_cos());
            std::array::from_fn(|i| ahead[i] * c + (left[i] * tc + up[i] * ts) * s)
        };
        let film = Film { ink: inks.accent, cover: 0.12, edge: 0.45, calm: 0.0 };
        let around = 64;
        for k in 0..around {
            let [a, b] = [k, k + 1].map(|k| k as f32 * TAU / around as f32);
            let rows = 6;
            for i in 0..rows {
                let [near, far] = [i, i + 1].map(|i| r * i as f32 / rows as f32);
                let corner = |turn: f32, d: f32| film.at(out(at.at, on(turn, half), d), on(turn, half + FRAC_PI_2), (d / r.max(1e-6)).powi(2), 1.0);
                quad(&mut self.film, [corner(a, near), corner(a, far), corner(b, far), corner(b, near)]);
            }
        }
        let bright = Stuff::new(inks.accent, 0.5);
        let (sin, cos) = half.sin_cos();
        ring(&mut self.solid, out(at.at, ahead, r * cos), ahead, (r * sin).abs().max(1e-4), u(0.02), 72, bright);
        for turn in [0.0, 1.0, 2.0, 3.0].map(|q| q * FRAC_PI_2) {
            rod(&mut self.solid, at.at, out(at.at, on(turn, half), r), [u(0.01); 2], 10, Stuff::new(inks.accent, 0.4));
        }
        arrow(&mut self.solid, at.at, out(at.at, ahead, r * 0.8), u(0.02), Stuff::new(WHITE, 0.35));
        ball_solid(&mut self.solid, at.at, u(0.06), Stuff::new(WHITE, 0.4));
    }

    fn sphere(&mut self, stage: &Stage, at: &Frame, radius: f32, inks: &Inks) {
        let u = |v| stage.u(v);
        ball_film(&mut self.film, at.at, radius, Film { ink: inks.accent, cover: 0.05, edge: 0.55, calm: 0.0 });
        for face in at.axes {
            ring(&mut self.solid, at.at, face, radius, u(0.011), 120, Stuff::new(pale(inks.accent, 0.4), 0.35));
        }
        // Where it meets the floor.
        let down = at.at[2] - stage.floor;
        let foot = (radius * radius - down * down).max(0.0).sqrt();
        if foot > u(0.05) {
            let on = [at.at[0], at.at[1], stage.floor + u(LIFT)];
            ring(&mut self.solid, on, [0.0, 0.0, 1.0], foot, u(0.017), 120, Stuff::new(WHITE, 0.4).covered());
        }
        dashes(&mut self.solid, at.at, out(at.at, sizes(at), radius), u(0.009), u(0.09), Stuff::new(WHITE, 0.5));
        ball_solid(&mut self.solid, at.at, u(0.06), Stuff::new(WHITE, 0.4));
    }

    fn offset(&mut self, stage: &Stage, at: &Frame, by: V3, inks: &Inks) {
        let u = |v| stage.u(v);
        // The box it is the far corner of, so its depth is seen.
        let film = Film { ink: inks.accent, cover: 0.16, edge: 0.25, calm: 0.0 };
        let side = by.map(|v| if v.abs() < u(0.02) { u(0.02) } else { v });
        for n in 0..3 {
            let [p, q] = [(n + 1) % 3, (n + 2) % 3];
            for far in [0.0, side[n]] {
                let corner = |a: f32, b: f32| {
                    let mut v = [0.0; 3];
                    (v[n], v[p], v[q]) = (far, a, b);
                    film.at(at.point(v), at.axes[n], 0.0, 1.0)
                };
                quad(&mut self.film, [corner(0.0, 0.0), corner(side[p], 0.0), corner(side[p], side[q]), corner(0.0, side[q])]);
            }
        }
        // Along X, then Y, then up Z.
        let mut from = [0.0; 3];
        for n in 0..3 {
            let mut to = from;
            to[n] = by[n];
            if by[n].abs() > u(0.02) {
                rod(&mut self.solid, at.point(from), at.point(to), [u(0.018); 2], 12, Stuff::new(inks.axes[n], 0.4));
            }
            from = to;
        }
        let tip = at.point(by);
        for n in 0..3 {
            let [a, b] = ARROW.map(|far| out(tip, at.axes[n], u(far)));
            arrow(&mut self.solid, a, b, u(0.024), Stuff::new(inks.axes[n], 0.35));
        }
        ball_solid(&mut self.solid, at.at, u(0.055), Stuff::new([0.6, 0.64, 0.69], 0.2));
    }

    /// The balls that change it, the line each drops to the floor, and the
    /// numbers over them.
    fn balls(&mut self, item: usize, stage: &Stage, shape: &Shape, frame: &Frame, inks: &Inks) {
        let u = |v| stage.u(v);
        let stands = shape.stands(stage, frame);
        let (_, cut) = shape.radius(stage);
        for &grip in shape.grips() {
            // Its end is not where the picture stops.
            let held = !(cut && grip == Grip::Reach);
            let at = shape.grip_at(stage, frame, grip);
            if let (Grip::Axis(n), Shape::Offset { by }) = (grip, *shape) {
                let from = out(stands.point(by), stands.axes[usize::from(n).min(2)], u(ARROW[0]));
                self.grabs.push(Grab { item, grip, at: from, to: Some(at), r: u(0.08) });
            } else if held {
                let low = matches!(grip, Grip::Lo | Grip::Hi | Grip::Half);
                ball_solid(&mut self.solid, at, u(KNOB), Stuff::new(if low { pale(inks.accent, 0.35) } else { WHITE }, 0.27));
                ring(&mut self.solid, at, [0.0, 0.0, 1.0], u(0.102), u(0.016), 40, Stuff::new(inks.accent.map(|c| c * 0.75), 0.3));
                self.grabs.push(Grab { item, grip, at, to: None, r: u(KNOB) });
                if !matches!(shape, Shape::Entry { .. }) {
                    self.drop(stage, at);
                }
            }
            if grip != Grip::Middle && !(shape.is_free() && grip == Grip::Hi) {
                let word = if held { shape.word(grip) } else { "units, further than shown" };
                self.chips.push(Chip { item, grip, at: out(at, [0.0, 0.0, 1.0], u(0.17)), number: shape.said(grip), word });
            }
        }
    }

    /// From `at` down to the floor, and a ring there.
    fn drop(&mut self, stage: &Stage, at: V3) {
        let u = |v| stage.u(v);
        let foot = [at[0], at[1], stage.floor + u(LIFT)];
        if at[2] - foot[2] < u(0.15) {
            return;
        }
        let stuff = Stuff::new([0.62, 0.72, 0.84], 0.5);
        dashes(&mut self.solid, out(at, [0.0, 0.0, -1.0], u(0.1)), foot, u(0.006), u(0.09), stuff);
        ring(&mut self.solid, foot, [0.0, 0.0, 1.0], u(0.07), u(0.009), 36, stuff.covered());
    }

    /// What is under the pointer: the nearest ball or arrow. One is taken from
    /// a little beside it too.
    pub fn hit(&self, ray: &Ray) -> Option<Grab> {
        const ROOM: f32 = 1.35;
        let far = |g: &Grab| match g.to {
            Some(to) => ray.rod(g.at, to, g.r * ROOM),
            None => {
                let (far, off) = ray.near(g.at);
                (off <= g.r * ROOM && far > 0.0).then_some(far)
            }
        };
        let seen = self.grabs.iter().filter_map(|g| Some((far(g)?, *g)));
        seen.min_by(|a, b| a.0.total_cmp(&b.0)).map(|(_, g)| g)
    }
}

/// How many straight parts an arc is made of.
fn steps(lo: f32, hi: f32) -> usize {
    (((hi - lo).abs() / TAU * 96.0).ceil() as usize).max(2)
}

#[cfg(test)]
mod tests {
    use super::*;

    const STAGE: Stage = Stage { unit: 0.4, floor: -0.5 };
    const INKS: Inks = Inks { accent: [0.33, 0.67, 1.0], axes: [[1.0, 0.0, 0.0], [0.0, 1.0, 0.0], [0.0, 0.0, 1.0]] };

    fn near(a: V3, b: V3) -> bool {
        a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    fn drawn(shape: Shape, frame: Frame) -> Drawing {
        let mut out = Drawing::default();
        out.add(0, &STAGE, &shape, &frame, true, &INKS);
        out
    }

    #[test]
    fn a_fans_ends_stand_where_its_angles_say() {
        let r = 1.45 * 0.4;
        let fan = Shape::Turn { lo: -FRAC_PI_2, hi: FRAC_PI_2 };
        assert!(near(fan.grip_at(&STAGE, &Frame::ROOT, Grip::Hi), [0.0, r, 0.0]), "more is to the left");
        assert!(near(fan.grip_at(&STAGE, &Frame::ROOT, Grip::Lo), [0.0, -r, 0.0]));
        let up = Shape::Tilt { lo: 0.0, hi: FRAC_PI_2 };
        assert!(near(up.grip_at(&STAGE, &Frame::ROOT, Grip::Hi), [0.0, 0.0, r]));
    }

    #[test]
    fn every_corner_of_a_fan_is_inside_it() {
        let made = drawn(Shape::Turn { lo: -1.0, hi: 0.5 }, Frame::ROOT);
        assert!(!made.film.is_empty());
        for v in &made.film {
            let (far, angle) = (v.at[0].hypot(v.at[1]), v.at[1].atan2(v.at[0]));
            assert!((0.26 * 0.4 - 1e-3..=1.45 * 0.4 + 1e-3).contains(&far) && (-1.001..=0.501).contains(&angle), "{v:?}");
            assert!(v.at[2].abs() <= 0.055 * 0.4, "it is flat");
        }
    }

    #[test]
    fn an_entry_lies_on_the_floor_under_its_marker_and_faces_as_it_does() {
        // A marker that looks out to the left and up.
        let mark = Frame { at: [1.0, 2.0, 0.3], axes: [[0.0, 0.8, 0.6], [-1.0, 0.0, 0.0], [0.0, -0.6, 0.8]] };
        let door = Shape::Entry { radius: 0.5, half: 0.7 };
        let at = door.grip_at(&STAGE, &mark, Grip::Radius);
        assert!(near(at, [1.0, 2.5, -0.5 + 0.012 * 0.4]), "{at:?}");
        let made = drawn(door, mark);
        assert!(made.solid.iter().all(|v| v.at[2] > -0.6 && v.at.iter().all(|c| c.is_finite())));
    }

    #[test]
    fn a_cone_keeps_its_angle_all_the_way_round() {
        let made = drawn(Shape::Cone { half: 0.4, reach: Some(1.0) }, Frame::ROOT);
        for v in made.film.iter().filter(|v| crate::space::long(v.at) > 0.01) {
            assert!((v.at[1].hypot(v.at[2]).atan2(v.at[0]) - 0.4).abs() < 1e-3, "{v:?}");
        }
        // One that goes on for ever is cut, says so, and has no ball there.
        let far = drawn(Shape::Cone { half: 0.4, reach: Some(100.0) }, Frame::ROOT);
        assert_eq!(far.grabs.iter().map(|g| g.grip).collect::<Vec<_>>(), [Grip::Half]);
        assert_eq!(far.chips[1].word, "units, further than shown");
    }

    #[test]
    fn a_ball_is_hit_where_it_is_and_not_beside_it() {
        let made = drawn(Shape::Turn { lo: -FRAC_PI_2, hi: FRAC_PI_2 }, Frame::ROOT);
        let down = |x: f32, y: f32| Ray { from: [x, y, 5.0], way: [0.0, 0.0, -1.0] };
        let r = 1.45 * 0.4;
        assert_eq!(made.hit(&down(0.0, r)).map(|g| g.grip), Some(Grip::Hi));
        assert_eq!(made.hit(&down(0.0, -r)).map(|g| g.grip), Some(Grip::Lo));
        assert_eq!(made.hit(&down(0.3, 0.0)), None);
        assert_eq!(made.hit(&Ray { from: [0.0, r, 5.0], way: [0.0, 0.0, 1.0] }), None, "it is behind");
    }

    #[test]
    fn an_offsets_arrows_are_taken_anywhere_along_them() {
        let made = drawn(Shape::Offset { by: [0.0, 0.0, 0.35] }, Frame::ROOT);
        let from_the_side = |z: f32| Ray { from: [0.0, 5.0, z], way: [0.0, -1.0, 0.0] };
        assert_eq!(made.hit(&from_the_side(0.35)).map(|g| g.grip), Some(Grip::Axis(1)), "the one that comes at the eye is in front");
        assert_eq!(made.hit(&from_the_side(0.55)).map(|g| g.grip), Some(Grip::Axis(2)));
    }

    #[test]
    fn drawn_again_it_takes_no_new_room() {
        let mut out = drawn(Shape::Ball { radius: 1.08 }, Frame::ROOT);
        let room = [out.solid.capacity(), out.film.capacity(), out.grabs.capacity(), out.chips.capacity()];
        let first = out.clone();
        out.clear();
        out.add(0, &STAGE, &Shape::Ball { radius: 1.08 }, &Frame::ROOT, true, &INKS);
        assert_eq!(out, first);
        assert_eq!([out.solid.capacity(), out.film.capacity(), out.grabs.capacity(), out.chips.capacity()], room);
    }

    #[test]
    fn no_shape_makes_a_corner_that_is_nowhere() {
        for shape in [
            Shape::Turn { lo: 0.0, hi: 0.0 },
            Shape::Turn { lo: -PI, hi: PI },
            Shape::Turn { lo: 0.4, hi: 0.4 },
            Shape::Tilt { lo: 0.0, hi: 0.0 },
            Shape::Entry { radius: 0.0, half: 0.0 },
            Shape::Entry { radius: 1.0, half: PI },
            Shape::Cone { half: 0.0, reach: Some(0.0) },
            Shape::Cone { half: PI, reach: None },
            Shape::Ball { radius: 0.0 },
            Shape::Offset { by: [0.0; 3] },
        ] {
            for strong in [false, true] {
                let mut out = Drawing::default();
                out.add(0, &STAGE, &shape, &Frame::ROOT, strong, &INKS);
                let all = out.solid.iter().chain(&out.film);
                assert!(all.clone().all(|v| v.at.iter().chain(&v.out).chain(&v.soft).all(|c| c.is_finite())), "{shape:?} {strong}");
            }
        }
    }
}
