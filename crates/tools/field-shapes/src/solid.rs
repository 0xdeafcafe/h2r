//! Triangles: rods, tubes, arrows and balls that are solid, and films that are
//! seen through.

use std::f32::consts::{PI, TAU};

use crate::V3;
use crate::space::{aside, cross, long, out, sub, unit};

/// A corner of a triangle, as the shader takes it.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub at: V3,
    /// The way its face looks.
    pub out: V3,
    /// Red, green, blue; of a film, then how much of it covers.
    pub ink: [f32; 4],
    /// Of a film: how much more it covers here, how much of it is here at all,
    /// and how much its edges catch the light. Of a solid: how much shows
    /// through what hides it, and how much it glows.
    pub soft: [f32; 4],
}

/// What a solid is made of.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Stuff {
    pub ink: V3,
    pub glow: f32,
    /// How much of it shows through what hides it.
    pub through: f32,
}

impl Stuff {
    pub(crate) const fn new(ink: V3, glow: f32) -> Self {
        Self { ink, glow, through: 0.28 }
    }

    /// Nothing of it shows through what hides it.
    pub(crate) const fn covered(self) -> Self {
        Self { through: 0.0, ..self }
    }

    fn at(&self, at: V3, out: V3) -> Vertex {
        let [r, g, b] = self.ink;
        Vertex { at, out, ink: [r, g, b, 1.0], soft: [self.through, self.glow, 0.0, 0.0] }
    }
}

/// What a film is made of.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Film {
    pub ink: V3,
    pub cover: f32,
    pub edge: f32,
    /// How much less it shines where it meets the model: one that lies on
    /// the floor meets it everywhere.
    pub calm: f32,
}

impl Film {
    pub(crate) fn at(&self, at: V3, out: V3, more: f32, here: f32) -> Vertex {
        let [r, g, b] = self.ink;
        Vertex { at, out, ink: [r, g, b, self.cover], soft: [more, here, self.edge, self.calm] }
    }
}

pub(crate) fn quad(to: &mut Vec<Vertex>, [a, b, c, d]: [Vertex; 4]) {
    to.extend([a, b, c, a, c, d]);
}

const SIDES: usize = 10;

/// A tube along `n` steps of `at`, in a plane that faces `face`.
pub(crate) fn tube(to: &mut Vec<Vertex>, n: usize, face: V3, r: f32, stuff: Stuff, at: impl Fn(f32) -> V3) {
    let place = |i: usize| at(i as f32 / n as f32);
    let across = |i: usize| {
        let (a, b) = (place(i.saturating_sub(1)), place((i + 1).min(n)));
        unit(sub(b, a)).and_then(|way| unit(cross(face, way))).unwrap_or_else(|| aside(face))
    };
    let mut was = (place(0), across(0));
    for i in 1..=n {
        let now = (place(i), across(i));
        for s in 0..SIDES {
            let turn = |k: usize, side: V3| {
                let (sin, cos) = (k as f32 * TAU / SIDES as f32).sin_cos();
                std::array::from_fn(|c| side[c] * cos + face[c] * sin)
            };
            let corner = |(p, side): (V3, V3), k: usize| {
                let o = turn(k, side);
                stuff.at(out(p, o, r), o)
            };
            quad(to, [corner(was, s), corner(now, s), corner(now, s + 1), corner(was, s + 1)]);
        }
        was = now;
    }
}

/// A round rod from `a` to `b`, as thick at each end as `r` says: a point
/// where that is nothing.
pub(crate) fn rod(to: &mut Vec<Vertex>, a: V3, b: V3, r: [f32; 2], sides: usize, stuff: Stuff) {
    let Some(way) = unit(sub(b, a)) else { return };
    let side = aside(way);
    let other = cross(way, side);
    // A cone's sides lean the way it narrows.
    let lean = (r[0] - r[1]) / long(sub(b, a));
    let around = |k: usize| -> V3 {
        let (sin, cos) = (k as f32 * TAU / sides as f32).sin_cos();
        std::array::from_fn(|c| side[c] * cos + other[c] * sin)
    };
    for s in 0..sides {
        let [o, p] = [around(s), around(s + 1)];
        let lit = |v: V3| unit(out(v, way, lean)).unwrap_or(v);
        quad(to, [
            stuff.at(out(a, o, r[0]), lit(o)),
            stuff.at(out(b, o, r[1]), lit(o)),
            stuff.at(out(b, p, r[1]), lit(p)),
            stuff.at(out(a, p, r[0]), lit(p)),
        ]);
        for (end, r, face) in [(a, r[0], way.map(|c| -c)), (b, r[1], way)] {
            if r > 0.0 {
                to.extend([stuff.at(end, face), stuff.at(out(end, o, r), face), stuff.at(out(end, p, r), face)]);
            }
        }
    }
}

pub(crate) fn arrow(to: &mut Vec<Vertex>, a: V3, b: V3, r: f32, stuff: Stuff) {
    let whole = long(sub(b, a));
    let Some(way) = unit(sub(b, a)) else { return };
    let head = (whole * 0.4).min(r * 9.0);
    rod(to, a, out(a, way, whole - head * 0.9), [r; 2], 12, stuff);
    rod(to, out(a, way, whole - head), b, [r * 3.1, 0.0], 20, stuff);
}

/// A broken line, a dash and a gap to every `step`.
pub(crate) fn dashes(to: &mut Vec<Vertex>, a: V3, b: V3, r: f32, step: f32, stuff: Stuff) {
    let whole = long(sub(b, a));
    let Some(way) = unit(sub(b, a)) else { return };
    // One far off has longer dashes, not thousands.
    let step = step.max(whole / 64.0).max(1e-4);
    for n in 0..(whole / step).ceil() as usize {
        let from = n as f32 * step;
        rod(to, out(a, way, from), out(a, way, (from + step * 0.5).min(whole)), [r; 2], 6, stuff);
    }
}

/// Every corner of a ball, by the way it looks.
fn ball(rings: usize, around: usize, mut face: impl FnMut([V3; 4])) {
    let way = |i: usize, k: usize| -> V3 {
        let (up, out) = (i as f32 * PI / rings as f32).sin_cos();
        let (sin, cos) = (k as f32 * TAU / around as f32).sin_cos();
        [up * cos, up * sin, out]
    };
    for i in 0..rings {
        for k in 0..around {
            face([way(i, k), way(i + 1, k), way(i + 1, k + 1), way(i, k + 1)]);
        }
    }
}

pub(crate) fn ball_solid(to: &mut Vec<Vertex>, at: V3, r: f32, stuff: Stuff) {
    ball(14, 22, |c| quad(to, c.map(|way| stuff.at(out(at, way, r), way))));
}

pub(crate) fn ball_film(to: &mut Vec<Vertex>, at: V3, r: f32, film: Film) {
    ball(40, 64, |c| quad(to, c.map(|way| film.at(out(at, way, r), way, 0.0, 1.0))));
}

/// A ring `big` across from its middle, `r` thick, that faces `face`.
pub(crate) fn ring(to: &mut Vec<Vertex>, at: V3, face: V3, big: f32, r: f32, n: usize, stuff: Stuff) {
    let side = aside(face);
    let other = cross(face, side);
    tube(to, n, face, r, stuff, |t| {
        let (sin, cos) = (t * TAU).sin_cos();
        std::array::from_fn(|c| at[c] + (side[c] * cos + other[c] * sin) * big)
    });
}
