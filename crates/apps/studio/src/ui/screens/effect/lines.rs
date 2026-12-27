//! What is drawn over an effect's picture, as lines in the world and where
//! they are seen. Nothing here draws.

use dear_imgui_rs::TextureId;

use crate::app::fx::preview::{self, Dot, project};
use crate::app::fx::render::{self, picture};
use crate::app::fx::{Decal, Emitter, Lens, Light};
use crate::theme::faded;
use crate::ui::kit::stage::Over;
use crate::ui::kit::tokens as t;

/// Half the ground, and a square of it.
const GROUND: f32 = 2.0;
const SQUARE: f32 = 0.5;
/// How tall someone stands.
const FIGURE: f32 = 0.7;
/// The steps of a circle.
const ROUND: usize = 32;
/// The least a shape is drawn, so that a point is seen.
const LEAST: f32 = 0.05;

/// A line in the world.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Seg {
    pub from: [f32; 3],
    pub to: [f32; 3],
    pub ink: [f32; 4],
}

/// Where the picture is seen from, and how much wider than tall it is.
#[derive(Clone, Copy, Debug)]
pub(super) struct View {
    pub turn: [f32; 2],
    /// What it is looked round.
    pub centre: [f32; 3],
    pub away: f32,
    pub aspect: f32,
}

impl View {
    /// Where a point is on the picture, 0 to 1 from the top left.
    fn at(&self, p: [f32; 3]) -> Option<[f32; 2]> {
        let p = std::array::from_fn(|i| p[i] - self.centre[i]);
        let ([x, y], _) = project(p, self.turn[0], self.turn[1], self.away)?;
        Some([0.5 + (x - 0.5) / self.aspect.max(1e-3), y])
    }

    /// What it is looked round once the picture is slid by `by`, a share of
    /// its height, as a drag would.
    pub(super) fn slid(&self, by: [f32; 2]) -> [f32; 3] {
        let ((sy, cy), (sp, cp)) = (self.turn[0].sin_cos(), self.turn[1].sin_cos());
        let (right, up) = ([sy, -cy, 0.0], [-sp * cy, -sp * sy, cp]);
        // `project`'s view is 60 degrees high.
        let tall = 2.0 * self.away * std::f32::consts::FRAC_PI_6.tan();
        std::array::from_fn(|i| self.centre[i] + (up[i] * by[1] - right[i] * by[0]) * tall)
    }

    /// A line that is all in front of the eye.
    pub(super) fn line(&self, seg: &Seg) -> Option<Over> {
        Some(Over::Line { from: self.at(seg.from)?, to: self.at(seg.to)?, ink: seg.ink })
    }
}

fn joined(points: &[[f32; 3]], ink: [f32; 4]) -> Vec<Seg> {
    points.windows(2).map(|p| Seg { from: p[0], to: p[1], ink }).collect()
}

fn circle(at: impl Fn(f32, f32) -> [f32; 3], ink: [f32; 4]) -> Vec<Seg> {
    let points: Vec<[f32; 3]> = (0..=ROUND)
        .map(|n| {
            let (s, c) = (n as f32 / ROUND as f32 * std::f32::consts::TAU).sin_cos();
            at(c, s)
        })
        .collect();
    joined(&points, ink)
}

/// The way a particle came.
pub(super) fn path(dot: &Dot) -> Seg {
    let from = [0, 1, 2].map(|i| dot.position[i] - dot.velocity[i] * dot.lived);
    Seg { from, to: dot.position, ink: faded(t::LINK, 0.6) }
}

/// The box round some points; none has none.
pub(super) fn boxed(points: impl Iterator<Item = [f32; 3]>, ink: [f32; 4]) -> Vec<Seg> {
    let mut ends: Option<([f32; 3], [f32; 3])> = None;
    for p in points {
        let (min, max) = ends.unwrap_or((p, p));
        ends = Some(([0, 1, 2].map(|i| min[i].min(p[i])), [0, 1, 2].map(|i| max[i].max(p[i]))));
    }
    let Some((min, max)) = ends else { return Vec::new() };
    let corner = |n: usize| [0, 1, 2].map(|i| if n >> i & 1 == 0 { min[i] } else { max[i] });
    let edges = (0..8_usize).flat_map(|n| (0..3).filter(move |i| n >> i & 1 == 0).map(move |i| (n, n | 1 << i)));
    edges.map(|(a, b)| Seg { from: corner(a), to: corner(b), ink }).collect()
}

pub(super) fn ground() -> Vec<Seg> {
    let ink = faded(t::DIM, 0.25);
    let count = (2.0 * GROUND / SQUARE) as usize;
    let along = (0..=count).map(|n| n as f32 * SQUARE - GROUND);
    along.flat_map(|k| [([k, -GROUND, 0.0], [k, GROUND, 0.0]), ([-GROUND, k, 0.0], [GROUND, k, 0.0])]).map(|(from, to)| Seg { from, to, ink }).collect()
}

/// Someone standing beside it.
pub(super) fn figure() -> Vec<Seg> {
    let ink = t::BONE;
    let at = |y: f32, z: f32| [0.0, 0.6 + y * FIGURE, z * FIGURE];
    let mut out = joined(&[at(-0.12, 0.0), at(0.0, 0.48), at(0.12, 0.0)], ink);
    out.extend(joined(&[at(0.0, 0.48), at(0.0, 0.84)], ink));
    out.extend(joined(&[at(-0.2, 0.5), at(0.0, 0.8), at(0.2, 0.5)], ink));
    out.extend(circle(|c, s| at(0.08 * c, 0.92 + 0.08 * s), ink));
    out
}

/// An emitter's shape in its own space, from its size and its spread half
/// way along what moves them.
pub(super) fn shape(e: &Emitter) -> Vec<[[f32; 3]; 2]> {
    let mid = preview::inputs(0.5, 0.0, [0.5; 4], 0.0, 0.0);
    let value = |at: u32| e.prop(at).map_or(0.0, |p| p.value(&mid));
    let finite = |v: f32| if v.is_finite() { v } else { 0.0 };
    let (size, spread) = (finite(value(0x7c)), finite(value(0x8c)).to_radians());
    let ends = |segs: Vec<Seg>| segs.into_iter().map(|s| [s.from, s.to]).collect::<Vec<_>>();
    let ring = |r: f32| ends(circle(|c, s| [0.0, r * s, r * c], t::DIM));
    let cone = |angle: f32| -> Vec<[[f32; 3]; 2]> {
        let edge = |n: usize| {
            let (s, c) = (n as f32 / 8.0 * std::f32::consts::TAU).sin_cos();
            [[0.0; 3], [angle.cos(), s * angle.sin(), c * angle.sin()]]
        };
        (0..8).map(edge).chain([[[0.0; 3], [1.0, 0.0, 0.0]]]).collect()
    };
    let r = size.max(LEAST);
    let mut out = match e.shape {
        0 => cone(spread),
        1 | 8 => ring(r),
        4 => [ring(r), cone(spread)].concat(),
        2 | 3 | 5 => [ring(r), ends(circle(|c, s| [r * c, 0.0, r * s], t::DIM)), ends(circle(|c, s| [r * c, r * s, 0.0], t::DIM))].concat(),
        6 | 7 => ends(joined(&[[0.0, -1.0, -1.0], [0.0, 1.0, -1.0], [0.0, 1.0, 1.0], [0.0, -1.0, 1.0], [0.0, -1.0, -1.0]], t::DIM)),
        9 => vec![[[0.0, -size, 0.0], [0.0, size, 0.0]]],
        _ => Vec::new(),
    };
    for p in out.iter_mut().flatten() {
        *p = [0, 1, 2].map(|i| p[i] + e.offset[i]);
    }
    out
}

/// The line over a particle alone that says which age the clock is at.
pub(super) fn strip_at(age: f32, spacing: f32, aspect: f32) -> Over {
    let size = [(aspect * 1000.0).clamp(1.0, 30_000.0) as u32, 1000];
    let camera = render::strip_camera(picture::ALONE, spacing, size);
    let away = camera.position.iter().map(|v| v * v).sum::<f32>().sqrt();
    let y = render::strip_y(age.clamp(0.0, 1.0) * (picture::ALONE - 1) as f32, picture::ALONE, spacing);
    let x = View { turn: [0.0; 2], centre: [0.0; 3], away, aspect }.at([0.0, y, 0.0]).map_or(0.5, |[x, _]| x);
    Over::Line { from: [x, 0.0], to: [x, 1.0], ink: t::TEXT }
}

// ------------------------------------------------------- decal, flare, light

fn some(v: f32, or: f32) -> f32 {
    if v.is_finite() && v > 0.0 { v } else { or }
}

pub(super) fn decal_radius(d: &Decal) -> f32 {
    some(d.radius[0].max(d.radius[1]), 0.5)
}

/// Half way between two colours, `a` of it.
pub(super) fn between(lower: [f32; 3], upper: [f32; 3], a: f32) -> [f32; 4] {
    let [r, g, b] = [0, 1, 2].map(|i| ((lower[i] + upper[i]) * 0.5).clamp(0.0, 1.0));
    [r, g, b, a]
}

fn corners(r: f32) -> [[f32; 3]; 4] {
    // The top of the picture is away from who looks at it to start.
    [[r, r, 0.0], [r, -r, 0.0], [-r, -r, 0.0], [-r, r, 0.0]]
}

/// A flat square of the ground, `r` to each side, as it is seen.
pub(super) fn flat(view: &View, r: f32) -> Option<[[f32; 2]; 4]> {
    let [a, b, c, d] = corners(r).map(|p| view.at(p));
    Some([a?, b?, c?, d?])
}

pub(super) fn square(r: f32, ink: [f32; 4]) -> Vec<Seg> {
    let [a, b, c, d] = corners(r);
    joined(&[a, b, c, d, a], ink)
}

/// A flare's light and its reflections, on the line through the middle of
/// the picture.
pub(super) fn flare(l: &Lens, aspect: f32, picture: Option<TextureId>, out: &mut Vec<Over>) {
    let from = [0.22, 0.28];
    let to = [1.0 - from[0], 1.0 - from[1]];
    out.push(Over::Line { from, to, ink: faded(t::DIM, 0.5) });
    let square = |at: [f32; 2], r: f32| {
        let (x, y) = (r / aspect.max(1e-3), r);
        [[at[0] - x, at[1] - y], [at[0] + x, at[1] - y], [at[0] + x, at[1] + y], [at[0] - x, at[1] + y]]
    };
    let mut put = |at, r, ink| match picture {
        Some(picture) => out.push(Over::Face { picture, corners: square(at, r), ink }),
        None => {
            let c = square(at, r);
            out.extend((0..4).map(|n| Over::Line { from: c[n], to: c[(n + 1) % 4], ink }));
        }
    };
    put(from, 0.12, [1.0; 4]);
    for r in &l.reflections {
        let at = [0, 1].map(|i| from[i] + (to[i] - from[i]) * r.position);
        let bright = r.brightness[0].max(r.brightness[1]).clamp(0.05, 1.0);
        put(at, (r.radius[0].max(r.radius[1]) * 0.12).clamp(0.01, 0.4), between(r.tint, r.tint, bright));
    }
}

/// How far a light goes.
pub(super) fn light_reach(l: &Light) -> f32 {
    if l.kind == 0 { some(l.radius, 1.0) } else { some(l.cutoff_distance, 1.0) }
}

/// What a light reaches: a ball, or a cone to where it stops with a ring
/// where it starts to fade.
pub(super) fn light(l: &Light) -> Vec<Seg> {
    let ink = between(l.diffuse[1], l.diffuse[1], 1.0);
    let reach = light_reach(l);
    if l.kind == 0 {
        return [circle(|c, s| [reach * c, reach * s, 0.0], ink), circle(|c, s| [reach * c, 0.0, reach * s], ink), circle(|c, s| [0.0, reach * c, reach * s], ink)].concat();
    }
    let half = (0.5 * l.field_of_view).clamp(0.01, 1.5).tan();
    let ring = |x: f32, ink| circle(move |c, s| [x, x * half * c, x * half * s], ink);
    let mut out = ring(reach, ink);
    let fades = l.falloff_distance.clamp(0.0, reach);
    if fades > 0.0 && fades < reach {
        out.extend(ring(fades, faded(ink, 0.5)));
    }
    let edge = |c: f32, s: f32| Seg { from: [0.0; 3], to: [reach, reach * half * c, reach * half * s], ink };
    out.extend([edge(1.0, 0.0), edge(-1.0, 0.0), edge(0.0, 1.0), edge(0.0, -1.0)]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const VIEW: View = View { turn: [0.6, 0.35], centre: [0.0; 3], away: 4.0, aspect: 2.0 };

    #[test]
    fn a_slide_takes_what_is_seen_with_it() {
        let view = View { centre: VIEW.slid([0.2, -0.1]), ..VIEW };
        // A tenth of the width at this shape, and a tenth of the height up.
        let [x, y] = view.at([0.0; 3]).unwrap();
        assert!((x - 0.6).abs() < 1e-3 && (y - 0.4).abs() < 1e-3, "{x} {y}");
    }

    #[test]
    fn the_middle_of_the_world_is_the_middle_of_the_picture() {
        let [x, y] = VIEW.at([0.0; 3]).unwrap();
        assert!((x - 0.5).abs() < 1e-5 && (y - 0.5).abs() < 1e-5);
        let behind = Seg { from: [0.0; 3], to: [-40.0, -20.0, -20.0], ink: t::DIM };
        assert_eq!(VIEW.line(&behind), None, "a line past the eye is left out");
    }

    #[test]
    fn a_box_has_twelve_edges_round_all_of_it() {
        let edges = boxed([[0.0, 1.0, 2.0], [-1.0, 3.0, 0.0], [0.5, 0.0, 1.0]].into_iter(), t::GOLD);
        assert_eq!(edges.len(), 12);
        for (i, [lo, hi]) in [[-1.0, 0.5], [0.0, 3.0], [0.0, 2.0]].into_iter().enumerate() {
            assert!(edges.iter().flat_map(|e| [e.from[i], e.to[i]]).all(|v| v == lo || v == hi));
        }
        assert!(boxed(std::iter::empty(), t::GOLD).is_empty());
    }

    #[test]
    fn the_age_of_a_particle_alone_goes_from_left_to_right() {
        let x = |age| match strip_at(age, 0.2, 2.0) {
            Over::Line { from, .. } => from[0],
            Over::Face { .. } => unreachable!(),
        };
        assert!(0.0 < x(0.0) && x(0.0) < x(0.5) && x(0.5) < x(1.0) && x(1.0) < 1.0);
        assert!((x(0.5) - 0.5).abs() < 1e-4);
    }

    #[test]
    fn a_path_ends_where_its_particle_is() {
        let dot = Dot { position: [1.0, 2.0, 3.0], velocity: [2.0, 0.0, 0.0], lived: 0.5, ..Dot::default() };
        let seg = path(&dot);
        assert_eq!((seg.from, seg.to), ([0.0, 2.0, 3.0], [1.0, 2.0, 3.0]));
    }
}
