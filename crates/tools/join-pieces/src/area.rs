//! One side of a join, and the rough part of it a person drew over.
//!
//! The area only says where. It may be larger than the edge that is meant,
//! smaller, or off to one side of it: [`crate::lip`] finds the edge.

use std::collections::BTreeSet;

use building_kit::Face;
use mesh_edit::math::{Vec3, add, cross, dot, length, normalize, scale, sub};
use serde::Deserialize;

/// How near a face a point of an area may be and still be on it.
const ON: f32 = 0.25;

/// What one side is made of, in the map.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skin {
    pub faces: Vec<Face>,
    /// Shaders, by path.
    pub materials: Vec<String>,
}

/// A rough part of a [`Skin`]: any of the three, or several.
#[derive(Clone, Debug, Default, PartialEq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Area {
    /// Faces it touches, into [`Skin::faces`].
    pub faces: Vec<u32>,
    /// Places on what it touches.
    pub points: Vec<Vec3>,
    /// A box round it: two corners.
    pub within: Option<[Vec3; 2]>,
}

/// The faces an area touches, and where on them.
pub(crate) struct Touched {
    pub faces: BTreeSet<usize>,
    /// A place on each part of a face that is in the area.
    pub spots: Vec<Vec3>,
    pub middle: Vec3,
}

impl Touched {
    /// A box round its spots.
    pub fn bounds(&self) -> [Vec3; 2] {
        let least = |k: usize| self.spots.iter().map(|p| p[k]).fold(f32::MAX, f32::min);
        let most = |k: usize| self.spots.iter().map(|p| p[k]).fold(f32::MIN, f32::max);
        [std::array::from_fn(least), std::array::from_fn(most)]
    }
}

/// The corners of `face`.
pub(crate) fn corners(face: &Face) -> [Vec3; 3] {
    face.corners.map(|c| c.position)
}

/// The way `face` is seen from: its corners may be in either order, and
/// their normals say.
pub(crate) fn facing(face: &Face) -> Vec3 {
    let [a, b, c] = corners(face);
    let flat = normalize(cross(sub(b, a), sub(c, a)));
    let said = face.corners.iter().fold([0.0; 3], |sum, c| add(sum, c.normal));
    if dot(flat, said) < 0.0 { scale(flat, -1.0) } else { flat }
}

pub(crate) fn area_of([a, b, c]: [Vec3; 3]) -> f32 {
    0.5 * length(cross(sub(b, a), sub(c, a)))
}

fn middle_of(points: &[Vec3]) -> Vec3 {
    let sum = points.iter().fold([0.0; 3], |sum, p| add(sum, *p));
    scale(sum, 1.0 / points.len().max(1) as f32)
}

/// The place of triangle `t` that is nearest `p`.
pub(crate) fn nearest_on([a, b, c]: [Vec3; 3], p: Vec3) -> Vec3 {
    let n = cross(sub(b, a), sub(c, a));
    let long = dot(n, n);
    if long > 1e-14 {
        let inside = |from: Vec3, to: Vec3| dot(n, cross(sub(to, from), sub(p, from))) >= 0.0;
        if inside(a, b) && inside(b, c) && inside(c, a) {
            return sub(p, scale(n, dot(n, sub(p, a)) / long));
        }
    }
    let mut best = nearest_between([a, b], p);
    for edge in [[b, c], [c, a]] {
        let at = nearest_between(edge, p);
        if length(sub(at, p)) < length(sub(best, p)) {
            best = at;
        }
    }
    best
}

/// The place between two ends that is nearest `p`.
pub(crate) fn nearest_between([a, b]: [Vec3; 2], p: Vec3) -> Vec3 {
    let along = sub(b, a);
    let long = dot(along, along);
    if long < 1e-12 {
        return a;
    }
    add(a, scale(along, (dot(sub(p, a), along) / long).clamp(0.0, 1.0)))
}

/// What of a triangle is inside a box, as a ring; empty for none of it.
fn inside_box(t: [Vec3; 3], [min, max]: [Vec3; 2]) -> Vec<Vec3> {
    let mut ring = t.to_vec();
    for k in 0..3 {
        for (at, sign) in [(min[k], 1.0), (max[k], -1.0)] {
            let depth = |p: &Vec3| (p[k] - at) * sign;
            let mut kept = Vec::with_capacity(ring.len() + 1);
            for (i, p) in ring.iter().enumerate() {
                let q = &ring[(i + 1) % ring.len()];
                let (dp, dq) = (depth(p), depth(q));
                if dp >= 0.0 {
                    kept.push(*p);
                }
                if (dp >= 0.0) != (dq >= 0.0) {
                    let share = dp / (dp - dq);
                    kept.push(std::array::from_fn(|j| p[j] + (q[j] - p[j]) * share));
                }
            }
            ring = kept;
            if ring.is_empty() {
                return ring;
            }
        }
    }
    ring
}

impl Area {
    /// What it touches of `skin`. None when there is no face in it.
    pub(crate) fn touched(&self, skin: &Skin) -> Option<Touched> {
        let mut faces = BTreeSet::new();
        // Points say best where a person was, a box next, and whole faces
        // least: one of them can be as large as the level.
        let (mut by_point, mut by_box, mut by_face) = (Vec::new(), Vec::new(), Vec::new());
        for i in self.faces.iter().map(|i| *i as usize) {
            if let Some(face) = skin.faces.get(i) {
                faces.insert(i);
                by_face.push(middle_of(&corners(face)));
            }
        }
        let within = self.within.map(|[a, b]| {
            let least = std::array::from_fn(|k| a[k].min(b[k]));
            let most = std::array::from_fn(|k| a[k].max(b[k]));
            [least, most]
        });
        let mut on_point = vec![false; self.points.len()];
        for (i, face) in skin.faces.iter().enumerate() {
            let t = corners(face);
            for (point, on) in self.points.iter().zip(&mut on_point) {
                if length(sub(nearest_on(t, *point), *point)) <= ON {
                    faces.insert(i);
                    *on = true;
                }
            }
            let Some(within) = within else { continue };
            let part = inside_box(t, within);
            if !part.is_empty() {
                faces.insert(i);
                by_box.push(middle_of(&part));
            }
        }
        by_point.extend(self.points.iter().zip(on_point).filter(|(_, on)| *on).map(|(p, _)| *p));
        if faces.is_empty() {
            return None;
        }
        let spots = [by_point, by_box, by_face].into_iter().find(|s| !s.is_empty())?;
        Some(Touched { faces, middle: middle_of(&spots), spots })
    }
}
