//! The mouse on the stage: which thing is under it, and where on a floor or
//! on top of a thing one that is dragged would stand.
//!
//! ```text
//!  a place in the picture ─> a ray ─> the nearest face of any body ─> Hit
//!                                 └─> the floor ─> where a prop stands
//! ```
//!
//! The bodies are the faces the last picture drew, posed.

use crate::lens::View;
use crate::math::{Vec3, add, cross, dot, far, scale, sub, unit};
use crate::moment::{Id, Moment};

/// How far from the middle of a light's mark the mouse still has it, as a
/// share of the picture's shorter side.
const LIGHT_NEAR: f32 = 0.022;
/// A thing dragged towards the horizon stops here.
const FARTHEST: f32 = 60.0;
/// A face this level holds a thing up: 30 degrees.
const LEVEL: f32 = 0.86;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum What {
    Person(Id),
    Prop(Id),
    Light(Id),
    /// The floor of the grid, of a plain stage, or a level.
    Ground,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    pub what: What,
    pub place: Vec3,
    /// Out of the face, towards the camera's side.
    pub normal: Vec3,
    /// How far from the eye.
    pub far: f32,
}

pub type Face = [Vec3; 3];

/// One thing's faces on the stage, and the box that holds them.
#[derive(Clone, Debug, PartialEq)]
pub struct Solid {
    pub what: What,
    faces: Vec<Face>,
    low: Vec3,
    high: Vec3,
}

impl Solid {
    pub fn new(what: What, faces: Vec<Face>) -> Self {
        let mut ends = ([f32::MAX; 3], [f32::MIN; 3]);
        for p in faces.iter().flatten() {
            for i in 0..3 {
                ends.0[i] = ends.0[i].min(p[i]);
                ends.1[i] = ends.1[i].max(p[i]);
            }
        }
        Self { what, faces, low: ends.0, high: ends.1 }
    }

    pub fn faces(&self) -> &[Face] {
        &self.faces
    }

    /// The box that holds it, none for a thing with no faces.
    pub fn bounds(&self) -> Option<(Vec3, Vec3)> {
        (!self.faces.is_empty()).then_some((self.low, self.high))
    }

    fn may_meet(&self, from: Vec3, way: Vec3) -> bool {
        let (mut near, mut off) = (0.0f32, f32::MAX);
        for i in 0..3 {
            if way[i].abs() < 1e-9 {
                if from[i] < self.low[i] || from[i] > self.high[i] {
                    return false;
                }
                continue;
            }
            let (a, b) = ((self.low[i] - from[i]) / way[i], (self.high[i] - from[i]) / way[i]);
            near = near.max(a.min(b));
            off = off.min(a.max(b));
        }
        near <= off + 1e-5
    }

    /// The nearest face along a ray, how far, and the way out of it.
    pub fn meet(&self, from: Vec3, way: Vec3) -> Option<(f32, Vec3)> {
        if self.faces.is_empty() || !self.may_meet(from, way) {
            return None;
        }
        let met = self.faces.iter().filter_map(|f| meet(f, from, way).map(|t| (t, f)));
        let (t, face) = met.min_by(|a, b| a.0.total_cmp(&b.0))?;
        let out = unit(cross(sub(face[1], face[0]), sub(face[2], face[0]))).unwrap_or(scale(way, -1.0));
        Some((t, if dot(out, way) > 0.0 { scale(out, -1.0) } else { out }))
    }
}

fn meet(face: &Face, from: Vec3, way: Vec3) -> Option<f32> {
    let (a, b) = (sub(face[1], face[0]), sub(face[2], face[0]));
    let p = cross(way, b);
    let det = dot(a, p);
    if det.abs() < 1e-12 {
        return None;
    }
    let to = sub(from, face[0]);
    let u = dot(to, p) / det;
    let q = cross(to, a);
    let v = dot(way, q) / det;
    let t = dot(b, q) / det;
    (u >= -1e-5 && v >= -1e-5 && u + v <= 1.0 + 1e-5 && t > 1e-4).then_some(t)
}

/// Everything of one picture that the mouse may touch.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Bodies {
    pub solids: Vec<Solid>,
    /// Whether the stage has a floor of its own at a height of nought. A
    /// level is a solid.
    pub floor: bool,
}

impl Bodies {
    /// What a ray meets first, `leave_out` not counted.
    pub fn meet(&self, from: Vec3, way: Vec3, leave_out: Option<Id>) -> Option<Hit> {
        let counted = |s: &&Solid| match s.what {
            What::Person(id) | What::Prop(id) | What::Light(id) => Some(id) != leave_out,
            What::Ground => true,
        };
        let hits = self.solids.iter().filter(counted).filter_map(|s| {
            let (far, normal) = s.meet(from, way)?;
            Some(Hit { what: s.what, place: add(from, scale(way, far)), normal, far })
        });
        let floor = (self.floor && way[2] < -1e-5 && from[2] > 0.0).then(|| {
            let far = -from[2] / way[2];
            let place = add(from, scale(way, far));
            Hit { what: What::Ground, place: [place[0], place[1], 0.0], normal: [0.0, 0.0, 1.0], far }
        });
        hits.chain(floor).min_by(|a, b| a.far.total_cmp(&b.far))
    }

    /// The person, the prop or the light at a place of the picture, 0 to 1
    /// from its top left. A light's mark is over everything.
    pub fn under(&self, view: &View, at: [f32; 2], moment: &Moment) -> Option<Hit> {
        let light = moment.lights.iter().filter_map(|l| {
            let (on, _) = view.project(l.at)?;
            let short = view.aspect.min(1.0);
            let off = [(on[0] - at[0]) * view.aspect / short, (on[1] - at[1]) / short];
            let off = off[0].hypot(off[1]);
            (off <= LIGHT_NEAR).then_some((off, l))
        });
        if let Some((_, l)) = light.min_by(|a, b| a.0.total_cmp(&b.0)) {
            let normal = scale(view.axes[0], -1.0);
            return Some(Hit { what: What::Light(l.id), place: l.at, normal, far: far(l.at, view.eye) });
        }
        self.meet(view.eye, view.ray(at), None).filter(|hit| hit.what != What::Ground)
    }

    /// Where a thing dragged to a place of the picture would stand: on the
    /// floor or on top of what is there, and at the foot of a wall. None over
    /// the sky. `leave_out` is the thing itself.
    pub fn stand(&self, view: &View, at: [f32; 2], leave_out: Option<Id>) -> Option<Hit> {
        let hit = self.meet(view.eye, view.ray(at), leave_out).filter(|hit| hit.far <= FARTHEST)?;
        if hit.normal[2] >= LEVEL {
            return Some(hit);
        }
        // A step out from the wall, and down.
        let out = unit([hit.normal[0], hit.normal[1], 0.0]).unwrap_or([0.0; 3]);
        let from = add(hit.place, add(scale(out, 0.04), [0.0, 0.0, 0.01]));
        let down = self.meet(from, [0.0, 0.0, -1.0], leave_out)?;
        Some(Hit { far: far(down.place, view.eye), ..down })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moment::{Camera, Light};

    fn boxed(what: What, low: Vec3, high: Vec3) -> Solid {
        let p = |i: usize| -> Vec3 { std::array::from_fn(|k| if i >> k & 1 == 1 { high[k] } else { low[k] }) };
        let quads = [[0, 1, 3, 2], [4, 5, 7, 6], [0, 1, 5, 4], [2, 3, 7, 6], [0, 2, 6, 4], [1, 3, 7, 5]];
        let faces = quads.iter().flat_map(|q| [[p(q[0]), p(q[1]), p(q[2])], [p(q[0]), p(q[2]), p(q[3])]]).collect();
        Solid::new(what, faces)
    }

    fn stage() -> (Bodies, View, Moment) {
        let moment = Moment {
            camera: Camera { at: [4.0, 0.0, 1.5], toward: [0.0, 0.0, 0.5], ..Camera::default() },
            lights: vec![Light { id: 9, at: [0.0, 1.0, 1.4], ..Light::default() }],
            ..Moment::default()
        };
        let bodies = Bodies {
            solids: vec![
                boxed(What::Prop(1), [-0.5, -0.5, 0.0], [0.5, 0.5, 1.0]),
                boxed(What::Person(2), [1.0, -0.2, 0.0], [1.2, 0.2, 0.6]),
            ],
            floor: true,
        };
        let view = View::of(&moment.camera, 0.0, [1280, 720]);
        (bodies, view, moment)
    }

    #[test]
    fn the_nearest_thing_is_picked() {
        let (bodies, view, moment) = stage();
        let at = |p: Vec3| view.project(p).unwrap().0;
        assert_eq!(bodies.under(&view, at([1.2, 0.0, 0.3]), &moment).unwrap().what, What::Person(2));
        assert_eq!(bodies.under(&view, at([0.5, 0.0, 0.95]), &moment).unwrap().what, What::Prop(1));
        assert_eq!(bodies.under(&view, at([0.0, 1.0, 1.4]), &moment).unwrap().what, What::Light(9));
        assert_eq!(bodies.under(&view, at([1.0, 1.2, 0.0]), &moment), None, "the floor is no thing");
    }

    #[test]
    fn a_dragged_thing_stands_on_a_floor_or_on_a_top_or_by_a_wall() {
        let (bodies, view, _) = stage();
        let at = |p: Vec3| view.project(p).unwrap().0;
        let floor = bodies.stand(&view, at([1.0, 1.2, 0.0]), None).unwrap();
        assert!(far(floor.place, [1.0, 1.2, 0.0]) < 1e-3 && floor.what == What::Ground);
        let top = bodies.stand(&view, at([0.2, 0.1, 1.0]), None).unwrap();
        assert!(far(top.place, [0.2, 0.1, 1.0]) < 1e-3 && top.what == What::Prop(1));
        let foot = bodies.stand(&view, at([0.5, -0.4, 0.6]), None).unwrap();
        assert!(foot.what == What::Ground && far(foot.place, [0.54, -0.4, 0.0]) < 1e-2, "{foot:?}");
        // The person himself is not in his own way.
        let him = at([1.2, 0.0, 0.2]);
        assert!(bodies.stand(&view, him, Some(2)).unwrap().place[0] < 1.0);
        let up = View { axes: crate::math::STRAIGHT, ..view };
        assert_eq!(bodies.stand(&up, [0.5, 0.2], None), None, "the sky");
    }
}
