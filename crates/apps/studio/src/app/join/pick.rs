//! What a rough drag over the picture takes hold of: a net of rays through
//! it, the thing most of them meet, and the places where they do.
//!
//! ```text
//!  the drag ─► a net of rays ─► the faces before each part of the net ─► nearest of each
//!                                                                            │
//!                       places on one thing, and what is tinted of it ◄──────┘
//! ```
//!
//! It is quick enough for the window's thread: a part of the net looks only
//! at the faces that are before it.

use scenario_edit::Session;
use scenario_edit::geometry::{Camera, Ray, Vec3, add, cross, dot, normalize, scale, sub};

/// Rays across the net and down it.
const NET: usize = 24;
/// A drag is at least this much of the picture, so that a click is one.
const LEAST: f32 = 0.012;
/// What stands in the level is before the copy of it the level was built
/// with, when they are this near.
const SAME: f32 = 0.03;
/// The most places kept of one drag.
const PLACES: usize = 96;

/// A thing by its number, or the level's own structure.
type Of = Option<u32>;
type Tri = [Vec3; 3];

/// A box drawn on the picture: two corners of it, 0 to 1 right and down.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Drag {
    camera: Camera,
    aspect: f32,
    least: [f32; 2],
    most: [f32; 2],
}

impl Drag {
    pub(crate) fn new(camera: Camera, aspect: f32, [a, b]: [[f32; 2]; 2]) -> Self {
        let wide = |k: usize| 0.5 * ((a[k] - b[k]).abs().max(LEAST));
        let middle = |k: usize| 0.5 * (a[k] + b[k]);
        Self {
            camera,
            aspect,
            least: std::array::from_fn(|k| middle(k) - wide(k)),
            most: std::array::from_fn(|k| middle(k) + wide(k)),
        }
    }

    /// Ray `x` across and `y` down of the net.
    fn ray(&self, x: usize, y: usize) -> Ray {
        let at = |k: usize, n: usize| self.least[k] + (self.most[k] - self.least[k]) * n as f32 / (NET - 1) as f32;
        self.camera.ray(at(0, x), at(1, y), self.aspect)
    }

    /// Whether `p` is seen in the box.
    pub(crate) fn holds(&self, p: Vec3) -> bool {
        let Some(at) = self.camera.project(p, self.aspect) else { return false };
        (0..2).all(|k| (self.least[k]..=self.most[k]).contains(&at[k]))
    }
}

/// What the drag took hold of.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Caught {
    pub of: Of,
    pub points: Vec<Vec3>,
    /// What of it is tinted, a flat of four corners each.
    pub cells: Vec<[Vec3; 4]>,
}

/// The flats round a part of the net: what is out of one of them no ray of
/// that part meets.
struct Beam([(Vec3, f32); 4]);

impl Beam {
    fn new(rays: [Ray; 4]) -> Self {
        let seen = rays.map(|r| add(r.origin, r.dir));
        let middle = scale(seen.iter().fold([0.0; 3], |sum, p| add(sum, *p)), 0.25);
        Self(std::array::from_fn(|k| {
            let out = normalize(cross(sub(seen[(k + 1) % 4], seen[k]), rays[k].dir));
            let out = if dot(out, sub(middle, seen[k])) > 0.0 { scale(out, -1.0) } else { out };
            (out, dot(out, seen[k]) + 1e-3)
        }))
    }

    fn misses(&self, points: &[Vec3]) -> bool {
        self.0.iter().any(|(out, far)| points.iter().all(|p| dot(*out, *p) > *far))
    }
}

#[derive(Clone, Copy, Debug)]
struct Hit {
    of: Of,
    /// How far along its ray.
    far: f32,
    at: Vec3,
}

/// Rays `x` and `y` of the net, both ends in.
#[derive(Clone, Copy, Debug)]
struct Part {
    x: [usize; 2],
    y: [usize; 2],
}

impl Part {
    const ALL: Part = Part { x: [0, NET - 1], y: [0, NET - 1] };

    fn beam(&self, drag: &Drag) -> Beam {
        let ([left, right], [top, foot]) = (self.x, self.y);
        Beam::new([drag.ray(left, top), drag.ray(right, top), drag.ray(right, foot), drag.ray(left, foot)])
    }

    /// Two halves of it, or none when it is small enough to be looked at.
    fn halves(&self) -> Option<[Part; 2]> {
        let [wide, high] = [self.x, self.y].map(|[a, b]| b - a);
        if wide.max(high) < 4 {
            return None;
        }
        let cut = |[a, b]: [usize; 2]| [[a, (a + b) / 2], [(a + b) / 2 + 1, b]];
        Some(if wide >= high {
            cut(self.x).map(|x| Part { x, ..*self })
        } else {
            cut(self.y).map(|y| Part { y, ..*self })
        })
    }
}

/// The nearest of `faces` along `ray`.
fn nearest(ray: &Ray, faces: &[(Of, Tri)]) -> Option<Hit> {
    // Its own nearest, and that of what stands in it.
    let mut best: [Option<(f32, Of)>; 2] = [None; 2];
    for (of, face) in faces {
        let Some(far) = ray.triangle(face) else { continue };
        let best = &mut best[usize::from(of.is_some())];
        if best.is_none_or(|(had, _)| far < had) {
            *best = Some((far, *of));
        }
    }
    let [level, stands] = best;
    let stands = stands.filter(|(far, _)| level.is_none_or(|(near, _)| *far <= near + SAME));
    let (far, of) = stands.or(level)?;
    Some(Hit { of, far, at: add(ray.origin, scale(ray.dir, far)) })
}

fn cast(drag: &Drag, part: Part, faces: &[(Of, Tri)], hits: &mut [Option<Hit>]) {
    let beam = part.beam(drag);
    let near: Vec<(Of, Tri)> = faces.iter().filter(|(_, t)| !beam.misses(t)).copied().collect();
    if near.is_empty() {
        return;
    }
    if let Some(halves) = part.halves() {
        return halves.into_iter().for_each(|half| cast(drag, half, &near, hits));
    }
    for y in part.y[0]..=part.y[1] {
        for x in part.x[0]..=part.x[1] {
            hits[y * NET + x] = nearest(&drag.ray(x, y), &near);
        }
    }
}

/// The faces of the level and of what stands in it that are before the drag.
fn before(session: &Session, drag: &Drag) -> Vec<(Of, Tri)> {
    let beam = Part::ALL.beam(drag);
    let mut out: Vec<(Of, Tri)> = session.world().0.iter().map(|t| (None, t.p)).filter(|(_, t)| !beam.misses(t)).collect();
    for s in session.stood() {
        if s.bounds.is_empty() || beam.misses(&s.corners()) {
            continue;
        }
        let faces = s.faces.iter().map(|t| (Some(s.id), t.map(|p| s.point(p))));
        out.extend(faces.filter(|(_, t)| !beam.misses(t)));
    }
    out
}

/// The thing most of the drag is over. What stands in the level counts twice:
/// there is always ground behind it.
fn most(hits: &[Option<Hit>]) -> Option<Of> {
    let mut counts: Vec<(Of, usize)> = Vec::new();
    for hit in hits.iter().flatten() {
        let one = 1 + usize::from(hit.of.is_some());
        match counts.iter_mut().find(|(of, _)| *of == hit.of) {
            Some((_, n)) => *n += one,
            None => counts.push((hit.of, one)),
        }
    }
    counts.into_iter().max_by_key(|(_, n)| *n).map(|(of, _)| of)
}

/// What `drag` is over: the thing `only` names, or the one most of it is on.
/// None when that is nothing.
pub(crate) fn caught(session: &Session, drag: &Drag, only: Option<Of>) -> Option<Caught> {
    let mut hits: Vec<Option<Hit>> = vec![None; NET * NET];
    cast(drag, Part::ALL, &before(session, drag), &mut hits);
    let of = only.or_else(|| most(&hits))?;
    let mut far: Vec<f32> = hits.iter().flatten().filter(|h| h.of == of).map(|h| h.far).collect();
    if far.is_empty() {
        return None;
    }
    // What is a long way behind the near part of it was not meant.
    far.sort_by(f32::total_cmp);
    let reach = far[far.len() / 4] * 1.8 + 1.0;
    for hit in &mut hits {
        *hit = hit.filter(|h| h.of == of && h.far <= reach);
    }
    let places: Vec<Vec3> = hits.iter().flatten().map(|h| h.at).collect();
    let step = places.len().div_ceil(PLACES).max(1);
    Some(Caught { of, points: places.into_iter().step_by(step).collect(), cells: cells(&hits) })
}

/// The squares of the net whose four rays met it side by side.
fn cells(hits: &[Option<Hit>]) -> Vec<[Vec3; 4]> {
    let mut out = Vec::new();
    for y in 0..NET - 1 {
        for x in 0..NET - 1 {
            let at = [y * NET + x, y * NET + x + 1, (y + 1) * NET + x + 1, (y + 1) * NET + x];
            let [Some(a), Some(b), Some(c), Some(d)] = at.map(|n| hits[n]) else { continue };
            let far = [a, b, c, d].map(|h| h.far);
            let (near, last) = (far.into_iter().fold(f32::MAX, f32::min), far.into_iter().fold(0.0, f32::max));
            if last <= near * 1.25 + 0.5 {
                out.push([a, b, c, d].map(|h| h.at));
            }
        }
    }
    out
}

/// The middle of `points`.
pub(super) fn middle(points: &[Vec3]) -> Vec3 {
    let sum = points.iter().fold([0.0; 3], |sum, p| add(sum, *p));
    scale(sum, 1.0 / points.len().max(1) as f32)
}

/// How far the nearest of `points` is from `p`.
pub(super) fn how_far(points: &[Vec3], p: Vec3) -> f32 {
    points.iter().map(|q| sub(*q, p)).map(|v| dot(v, v).sqrt()).fold(f32::MAX, f32::min)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Looking straight down from 10 up, over the middle.
    fn down() -> Camera {
        let bounds = scenario_edit::geometry::Bounds { min: [-4.0, -4.0, 0.0], max: [4.0, 4.0, 0.0] };
        Camera::frame(&bounds)
    }

    fn square(x: f32, z: f32) -> [Tri; 2] {
        let [a, b, c, d] = [[x, -2.0, z], [x + 4.0, -2.0, z], [x + 4.0, 2.0, z], [x, 2.0, z]];
        [[a, b, c], [a, c, d]]
    }

    fn hits(drag: &Drag, faces: &[(Of, Tri)]) -> Vec<Option<Hit>> {
        let mut out = vec![None; NET * NET];
        cast(drag, Part::ALL, faces, &mut out);
        out
    }

    #[test]
    fn the_parts_of_the_net_meet_what_every_ray_would() {
        let drag = Drag::new(down(), 1.5, [[0.1, 0.1], [0.9, 0.9]]);
        let mut faces: Vec<(Of, Tri)> = square(-4.0, 0.0).map(|t| (None, t)).to_vec();
        faces.extend(square(-3.99, 0.01).map(|t| (Some(7), t)));
        faces.extend(square(0.5, 0.0).map(|t| (Some(8), t)));
        let parted = hits(&drag, &faces);
        for y in 0..NET {
            for x in 0..NET {
                let whole = nearest(&drag.ray(x, y), &faces);
                let part = parted[y * NET + x];
                assert_eq!(part.map(|h| h.of), whole.map(|h| h.of), "{x}, {y}");
            }
        }
        assert!(parted.iter().flatten().any(|h| h.of == Some(7)), "what stands there is before the level's copy of it");
        assert!(parted.iter().any(Option::is_none));
    }

    #[test]
    fn what_is_behind_who_looks_is_out_of_the_net() {
        let camera = down();
        let drag = Drag::new(camera, 1.5, [[0.0, 0.0], [1.0, 1.0]]);
        let eye = camera.eye();
        let ahead = drag.ray(NET / 2, NET / 2).dir;
        let at = |far: f32| [[0.0, 0.0, 0.1], [0.1, 0.0, 0.0], [0.0, 0.1, 0.0]].map(|off| add(eye, add(scale(ahead, far), off)));
        let beam = Part::ALL.beam(&drag);
        assert!(!beam.misses(&at(3.0)));
        assert!(beam.misses(&at(-3.0)));
    }

    #[test]
    fn a_click_is_a_small_drag_and_a_drag_goes_either_way() {
        let click = Drag::new(down(), 1.5, [[0.5, 0.5]; 2]);
        assert!((click.most[0] - click.least[0] - LEAST).abs() < 1e-6);
        let [a, b] = [[0.2, 0.7], [0.6, 0.3]];
        let drag = Drag::new(down(), 1.5, [a, b]);
        assert!((drag.least[0] - 0.2).abs() < 1e-6 && (drag.least[1] - 0.3).abs() < 1e-6 && (drag.most[1] - 0.7).abs() < 1e-6);
    }
}
