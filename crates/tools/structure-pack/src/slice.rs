//! Flat cuts through what stands in a map (docs/apps/studio/whole-levels.md,
//! "Slicing").
//!
//! A cut is numbers beside where the thing stands, never geometry: what is
//! left is worked out of the whole each time it is shown or built. It is in
//! the thing's own space, so moving or turning a part cuts nothing again. The
//! two parts of a cut have the same plane to the last bit and split each face
//! at the same places, and what lies in the plane is the front one's alone, so
//! they add up to the whole.

use std::collections::BTreeSet;

use building_kit::{Corner, Face, Part};
use mesh_edit::math::{Vec3, add, cross, dot, length, sub};
use serde::Deserialize;

use crate::collide::{CLIMBABLE, Solid};
use crate::level::{EMPTY, grow, points};
use crate::pack::{Packed, Stand};
use crate::played::Played;
use crate::volume::{Convex, Node, ON, Side, ring, whole};

/// Twice the area below which a part of a face is nothing.
const SLIVER: f32 = 2e-6;
/// A part's own middle is on a grid this fine. Numbers of a level's size hold
/// it exactly, so both parts stand where the whole did but for one rounding.
const GRID: f32 = 8.0;

/// A side of a plane.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Keep {
    /// The one its normal points to. What lies in the plane is on it.
    Front,
    Back,
}

impl Keep {
    pub fn key(self) -> &'static str {
        match self {
            Keep::Front => "front",
            Keep::Back => "back",
        }
    }
}

/// A cut through a thing, in the space the pack keeps it in.
#[derive(Copy, Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cut {
    /// Its normal, one long, and how far along that the plane is.
    pub plane: [f32; 4],
    pub keep: Keep,
}

impl Cut {
    fn normal(&self) -> Vec3 {
        let [x, y, z, _] = self.plane;
        [x, y, z]
    }

    /// Why it is no cut, if it is none.
    pub(crate) fn problem(&self) -> Option<&'static str> {
        let long = length(self.normal());
        let is_one = self.plane.iter().all(|x| x.is_finite()) && (long - 1.0).abs() < 1e-3;
        (!is_one).then_some("a cut is a normal one long and how far along it the plane is")
    }

    fn behind(&self) -> (Vec3, f32, bool) {
        let far = self.plane[3];
        match self.keep {
            Keep::Front => (self.normal().map(|x| -x), -far, true),
            Keep::Back => (self.normal(), far, false),
        }
    }
}

/// A flat cut in a map: a place on it, and the way it faces.
#[derive(Copy, Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plane {
    pub at: Vec3,
    pub normal: Vec3,
}

impl Plane {
    /// Whether it is numbers, and faces some way.
    pub fn is_one(&self) -> bool {
        self.at.iter().chain(&self.normal).all(|x| x.is_finite()) && length(self.normal) > 1e-6
    }

    /// How many of `faces`, of a thing that stands at `stand`, are in front of
    /// it and how many behind. One that it crosses is on both sides, and one
    /// that lies in it is in front.
    pub fn sides(&self, stand: &Stand, faces: &[[Vec3; 3]]) -> [usize; 2] {
        let Some([x, y, z, far]) = self.within(stand, [0.0; 3]) else {
            return [0; 2];
        };
        let mut out = [0; 2];
        for face in faces {
            let off = face.map(|p| dot([x, y, z], p) - far);
            let is_behind = off.iter().any(|d| *d < -ON);
            out[0] += usize::from(!is_behind || off.iter().any(|d| *d > ON));
            out[1] += usize::from(is_behind);
        }
        out
    }

    /// It in the space of what stands at `stand`, of which `middle` was taken
    /// off. `None` for one that faces no way.
    pub(crate) fn within(&self, stand: &Stand, middle: Vec3) -> Option<[f32; 4]> {
        if !self.is_one() {
            return None;
        }
        let long = length(self.normal);
        let [x, y, z] = stand.vector_back(self.normal).map(|v| v / long + 0.0);
        let at = add(stand.point_back(self.at), middle);
        Some([x, y, z, dot([x, y, z], at) + 0.0])
    }
}

/// What several cuts leave of a thing.
pub struct Left {
    shape: Convex,
}

impl Left {
    pub fn new(cuts: &[Cut]) -> Left {
        Left {
            shape: Convex::behind(cuts.iter().map(Cut::behind).collect()),
        }
    }

    /// Whether a thing at `p` is there. Each is in one part only.
    pub fn owns(&self, p: Vec3) -> bool {
        self.shape.owns(p)
    }

    fn holds(&self, points: &[Vec3]) -> bool {
        points.iter().all(|p| self.shape.holds(*p))
    }

    fn part(&self, polygon: Vec<Node>) -> Option<Vec<Node>> {
        let side = |plane| Side {
            leave: false,
            volume: 0,
            plane,
        };
        self.shape.split(polygon, side).0
    }

    /// What is left of a face, by triangles.
    pub fn face(&self, at: [Vec3; 3]) -> Vec<[Vec3; 3]> {
        let part = self.part(whole(at)).unwrap_or_default();
        triangles(&part).map(|t| t.map(|n| n.at)).collect()
    }

    /// What is left of a flat, convex face; none of one that is all gone.
    pub fn ring(&self, at: &[Vec3]) -> Option<Vec<Vec3>> {
        let part = self.part(ring(at))?;
        triangles(&part).next()?;
        Some(part.iter().map(|n| n.at).collect())
    }

    fn drawn(&self, face: &Face, out: &mut Vec<Face>) {
        let Some(part) = self.part(whole(points(face))) else {
            return;
        };
        if part.iter().all(|n| n.cut.is_none()) {
            return out.push(*face);
        }
        let mix = |n: &Node, of: &dyn Fn(&Corner) -> f32| -> f32 {
            (0..3).map(|k| n.of[k] * of(&face.corners[k])).sum()
        };
        let corner = |n: Node| Corner {
            position: n.at,
            normal: std::array::from_fn(|k| mix(&n, &|c| c.normal[k])),
            uv: std::array::from_fn(|k| mix(&n, &|c| c.uv[k])),
        };
        out.extend(triangles(&part).map(|t| Face {
            corners: t.map(corner),
            ..*face
        }));
    }

    fn solid(&self, solid: &Solid) -> Option<Solid> {
        let part = self.part(ring(&solid.ring))?;
        if part.iter().all(|n| n.cut.is_none()) {
            return Some(solid.clone());
        }
        triangles(&part).next()?;
        Some(Solid {
            ring: part.iter().map(|n| n.at).collect(),
            ..solid.clone()
        })
    }
}

/// A convex polygon by triangles, without those that are nothing.
fn triangles(part: &[Node]) -> impl Iterator<Item = [Node; 3]> + '_ {
    let fan = (1..part.len().saturating_sub(1)).map(|k| [part[0], part[k], part[k + 1]]);
    fan.filter(|[a, b, c]| length(cross(sub(b.at, a.at), sub(c.at, a.at))) > SLIVER)
}

/// The middle of what is there, where it is held and turned by; none of
/// nothing. Its height is `up`.
pub(crate) fn middle_of(faces: impl Iterator<Item = [Vec3; 3]>, up: f32) -> Option<Vec3> {
    let mut bounds = EMPTY;
    faces.flatten().for_each(|p| grow(&mut bounds, p));
    let middle = |k: usize| (0.5 * (bounds[0][k] + bounds[1][k]) * GRID).round() / GRID + 0.0;
    (bounds != EMPTY).then(|| [middle(0), middle(1), up])
}

impl Packed {
    /// What `cuts` leave of it, with `middle` for its new middle. What a game
    /// is played with comes only when `played` says so. Its hole-closing, its
    /// materials and its place in the pack are the whole's.
    pub fn sliced(&self, cuts: &[Cut], middle: Vec3, played: Played) -> Packed {
        let left = Left::new(cuts);
        let by = middle.map(|x| -x);
        let moved = |p: Vec3| add(p, by);
        let ring = |points: &Vec<Vec3>| points.iter().copied().map(moved).collect::<Vec<_>>();

        let mut faces = Vec::new();
        self.faces.iter().for_each(|f| left.drawn(f, &mut faces));
        let mut bounds = EMPTY;
        for corner in faces.iter_mut().flat_map(|f| &mut f.corners) {
            corner.position = moved(corner.position);
            grow(&mut bounds, corner.position);
        }
        let mut numbers = vec![None; self.materials.len()];
        let mut materials = Vec::new();
        for face in &mut faces {
            let of = usize::from(face.material);
            face.material = *numbers[of].get_or_insert_with(|| {
                materials.push(self.materials[of].clone());
                (materials.len() - 1) as u16
            });
        }

        let mut out = Packed {
            summary: self.summary.clone(),
            materials,
            faces,
            openings: self.openings.clone(),
            collision: crate::Collision {
                materials: self.collision.materials.clone(),
                solids: self.collision.solids.iter().filter_map(|s| left.solid(s)).collect(),
            },
            things: self.things.clone(),
            rims: self.rims.iter().filter(|r| left.holds(r)).map(ring).collect(),
            joints: self.joints.clone(),
        };
        out.openings.retain(|o| left.holds(&o.points));
        out.openings.iter_mut().for_each(|o| o.points = ring(&o.points));
        out.collision.solids.iter_mut().for_each(|s| s.ring = ring(&s.ring));
        out.things.retain(|t| left.owns(t.at) && played.brings(t.kind));
        out.things.iter_mut().for_each(|t| t.at = moved(t.at));
        out.joints.retain(|j| j.edges.iter().all(|e| left.holds(e)));
        for joint in &mut out.joints {
            joint.at = moved(joint.at);
            joint.edges.iter_mut().for_each(|e| *e = e.map(moved));
        }
        out.count(bounds);
        out
    }

    /// Says what it holds after a slice.
    pub(crate) fn count(&mut self, bounds: [Vec3; 2]) {
        let objects = self.faces.iter().filter_map(|f| match f.part {
            Part::Object(number) => Some(number),
            Part::Room(_) => None,
        });
        let objects: BTreeSet<u32> = objects.collect();
        let mut things = Vec::new();
        for kind in self.things.iter().map(|t| t.kind) {
            match things.iter_mut().find(|(k, _)| *k == kind) {
                Some((_, n)) => *n += 1,
                None => things.push((kind, 1)),
            }
        }
        things.sort_unstable();
        let solids = &self.collision.solids;
        let s = &mut self.summary;
        s.size = std::array::from_fn(|k| (bounds[1][k] - bounds[0][k]).max(0.0));
        s.triangles = self.faces.len();
        s.objects = objects.len();
        s.joints = self.joints.len();
        s.rims = self.rims.len();
        s.solid_faces = solids.len();
        s.ladders = solids.iter().filter(|s| s.flags & CLIMBABLE != 0).count();
        s.things = things;
        let missing = self.materials.iter().filter(|m| m.picture.is_none());
        s.missing = missing.map(|m| m.shader.clone()).collect();
    }
}

#[cfg(test)]
#[path = "slice_tests.rs"]
mod tests;
