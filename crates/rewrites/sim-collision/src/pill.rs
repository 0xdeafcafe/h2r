//! A pill (a capsule: the segment between two sphere centres, swept by a
//! radius) moved through the convex hulls of [`crate::hulls`], and the
//! contact points it leaves: what Halo 3's biped movement needs where
//! Havok's world step was (docs/rewrites/h3-bipeds.md, "Collision").
//!
//! Float math, not retail and not bit-exact, like [`crate::hulls`]; it
//! touches no guest memory. A hull is its outward face planes, and the pill
//! meets a hull only through them: the pill's extent along each face normal
//! is exact, so a face-to-face contact (a floor, a slope, a wall, a step's
//! tread and riser) is exact. The planes a hull's edges and corners add to
//! the true swept shape are not tested, so a pill meeting an edge or a
//! corner is stopped a little early (the hull is grown by the pill's
//! extent along each face, a box with square corners where the true shape
//! is rounded) and the contact it reports there is the face's, not the
//! edge's.

use crate::hulls::Hull;

/// A pill: the two sphere centres (`bottom` below `top` for an upright
/// biped) and the radius.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Pill {
    pub bottom: [f32; 3],
    pub top: [f32; 3],
    pub radius: f32,
}

impl Pill {
    /// An upright pill standing with its feet at `origin`: the bottom
    /// sphere's centre one radius above, the top sphere's one radius below
    /// `height` (a biped's `height_standing` or `height_crouching` and its
    /// `radius`); a pill too short for two spheres has one.
    pub fn upright(origin: [f32; 3], height: f32, radius: f32) -> Pill {
        let at = |z: f32| [origin[0], origin[1], origin[2] + z];
        let top = (height - radius).max(radius);
        Pill { bottom: at(radius), top: at(top), radius }
    }

    /// The pill moved by `delta`.
    pub fn moved(&self, delta: [f32; 3]) -> Pill {
        Pill { bottom: add(self.bottom, delta), top: add(self.top, delta), radius: self.radius }
    }

    /// How far along `n` (a unit direction) the pill reaches at its lowest.
    fn low(&self, n: [f32; 3]) -> f32 {
        dot(n, self.bottom).min(dot(n, self.top)) - self.radius
    }

    /// The point of the pill lowest along `n`.
    fn low_point(&self, n: [f32; 3]) -> [f32; 3] {
        let c = if dot(n, self.bottom) <= dot(n, self.top) { self.bottom } else { self.top };
        [c[0] - n[0] * self.radius, c[1] - n[1] * self.radius, c[2] - n[2] * self.radius]
    }
}

/// A contact of a pill with a hull face.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// The point on the pill's surface nearest the face.
    pub point: [f32; 3],
    /// The face's outward unit normal.
    pub normal: [f32; 3],
    /// The gap between the pill and the face along the normal; below zero
    /// when they overlap.
    pub gap: f32,
}

/// Where a swept pill first meets a hull.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hit {
    /// Along the move, `0..=1` of its delta.
    pub fraction: f32,
    /// The face's outward unit normal.
    pub normal: [f32; 3],
}

/// The gap under which a pill and a face are touching (a contact point
/// Havok keeps for a body at rest is within its collision tolerance).
pub const TOUCH: f32 = 1e-3;

/// The distance a move stops short of the face it meets, so the next
/// sweep does not start inside it.
pub const SKIN: f32 = 1e-4;

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn add(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

fn unit(p: [f32; 4]) -> Option<[f32; 4]> {
    let l = (p[0] * p[0] + p[1] * p[1] + p[2] * p[2]).sqrt();
    (l > 0.0).then(|| [p[0] / l, p[1] / l, p[2] / l, p[3] / l])
}

/// Where `pill` moving by `delta` first enters `hull`, for a move of at
/// most `limit` of `delta`. A pill that starts overlapping the hull does
/// not hit it (it leaves), as [`crate::hulls::enter`] does.
pub fn enter(hull: &Hull, pill: &Pill, delta: [f32; 3], limit: f32) -> Option<Hit> {
    let (mut near, mut far) = (0.0f32, limit);
    let mut entered: Option<[f32; 4]> = None;
    for &raw in &hull.planes {
        let Some(plane) = unit(raw) else { continue };
        let n = [plane[0], plane[1], plane[2]];
        let side = pill.low(n) - plane[3];
        let slope = dot(n, delta);
        if slope == 0.0 {
            if side > TOUCH {
                return None;
            }
            continue;
        }
        let t = -side / slope;
        if slope < 0.0 {
            if t > near {
                near = t;
                entered = Some(plane);
            }
        } else if t < far {
            far = t;
        }
        if near > far {
            return None;
        }
    }
    entered.map(|p| Hit { fraction: near, normal: [p[0], p[1], p[2]] })
}

/// The nearest hit of any hull within `limit` of `delta`.
pub fn sweep(hulls: &[Hull], pill: &Pill, delta: [f32; 3], limit: f32) -> Option<Hit> {
    let mut best: Option<Hit> = None;
    for hull in hulls {
        let bound = best.map_or(limit, |b| b.fraction);
        if let Some(hit) = enter(hull, pill, delta, bound) {
            if hit.fraction < bound || best.is_none() {
                best = Some(hit);
            }
        }
    }
    best
}

/// The contact of `pill` with `hull`: the face the pill is nearest, when
/// it is within `margin` of the hull on every face (it touches or overlaps
/// the hull's grown shape). One contact per hull.
pub fn contact(hull: &Hull, pill: &Pill, margin: f32) -> Option<Contact> {
    let mut nearest: Option<(f32, [f32; 4])> = None;
    for &raw in &hull.planes {
        let plane = unit(raw)?;
        let side = pill.low([plane[0], plane[1], plane[2]]) - plane[3];
        if side > margin {
            return None;
        }
        if nearest.is_none_or(|(s, _)| side > s) {
            nearest = Some((side, plane));
        }
    }
    let (gap, p) = nearest?;
    let normal = [p[0], p[1], p[2]];
    Some(Contact { point: pill.low_point(normal), normal, gap })
}

/// Every contact of `pill` with `hulls` within `margin` (usually [`TOUCH`]).
pub fn contacts(hulls: &[Hull], pill: &Pill, margin: f32) -> Vec<Contact> {
    hulls.iter().filter_map(|h| contact(h, pill, margin)).collect()
}

/// What a move of a pill came to.
#[derive(Clone, Debug, PartialEq)]
pub struct Moved {
    /// The pill where the move left it.
    pub pill: Pill,
    /// Each face the move met, in order.
    pub hits: Vec<Hit>,
}

/// The most faces one move slides along.
pub const SLIDES: usize = 4;

/// Moves `pill` by `delta`: it stops [`SKIN`] short of the first face it
/// meets, loses the part of the remaining move into that face, and goes on
/// along it, up to [`SLIDES`] faces.
pub fn slide(hulls: &[Hull], pill: &Pill, delta: [f32; 3]) -> Moved {
    let mut at = *pill;
    let mut left = delta;
    let mut hits = Vec::new();
    for _ in 0..SLIDES {
        if left == [0.0; 3] {
            break;
        }
        let Some(hit) = sweep(hulls, &at, left, 1.0) else {
            at = at.moved(left);
            break;
        };
        let length = dot(left, left).sqrt();
        let go = (hit.fraction - SKIN / length).max(0.0);
        at = at.moved([left[0] * go, left[1] * go, left[2] * go]);
        let rest = 1.0 - hit.fraction;
        let into = dot(left, hit.normal) * rest;
        left = [0, 1, 2].map(|i| left[i] * rest - hit.normal[i] * into);
        hits.push(hit);
    }
    Moved { pill: at, hits }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The box `[lo, hi]`.
    fn block(lo: [f32; 3], hi: [f32; 3]) -> Hull {
        let mut planes = Vec::new();
        for a in 0..3 {
            let mut p = [0.0; 4];
            p[a] = 1.0;
            p[3] = hi[a];
            planes.push(p);
            let mut q = [0.0; 4];
            q[a] = -1.0;
            q[3] = -lo[a];
            planes.push(q);
        }
        Hull { planes }
    }

    /// A floor with its top at z 0.
    fn floor() -> Hull {
        block([-50.0, -50.0, -5.0], [50.0, 50.0, 0.0])
    }

    /// A wedge rising along +x at `rise` per unit run from x 0 (where the
    /// floor's top is): its top face is `z = rise * x`, up to x 10.
    fn slope(rise: f32) -> Hull {
        let l = (1.0 + rise * rise).sqrt();
        Hull {
            planes: vec![
                [-rise / l, 0.0, 1.0 / l, 0.0],
                [0.0, 1.0, 0.0, 5.0],
                [0.0, -1.0, 0.0, 5.0],
                [-1.0, 0.0, 0.0, 0.0],
                [0.0, 0.0, -1.0, 0.0],
                [1.0, 0.0, 0.0, 10.0],
            ],
        }
    }

    fn standing(at: [f32; 3]) -> Pill {
        Pill::upright(at, 1.5, 0.3)
    }

    fn near(a: f32, b: f32, eps: f32) {
        assert!((a - b).abs() <= eps, "{a} is not within {eps} of {b}");
    }

    #[test]
    fn an_upright_pill_has_its_spheres_a_radius_in_from_the_ends() {
        let p = standing([1.0, 2.0, 3.0]);
        assert_eq!(p.bottom, [1.0, 2.0, 3.3]);
        assert_eq!(p.top, [1.0, 2.0, 4.2]);
        let crouched = Pill::upright([0.0; 3], 0.4, 0.3);
        assert_eq!(crouched.bottom, crouched.top, "too short for two spheres: one");
    }

    #[test]
    fn a_pill_falling_onto_a_floor_stops_with_its_feet_on_it() {
        let hit = sweep(&[floor()], &standing([0.0, 0.0, 2.0]), [0.0, 0.0, -4.0], 1.0).unwrap();
        near(hit.fraction, 0.5, 1e-6);
        assert_eq!(hit.normal, [0.0, 0.0, 1.0]);
        let moved = slide(&[floor()], &standing([0.0, 0.0, 2.0]), [0.0, 0.0, -4.0]);
        near(moved.pill.bottom[2], 0.3 + SKIN, 1e-5);
        assert_eq!(moved.hits.len(), 1);
    }

    #[test]
    fn a_pill_resting_on_a_floor_has_one_contact_at_its_feet() {
        let cs = contacts(&[floor()], &standing([0.0, 0.0, 0.0]), TOUCH);
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].normal, [0.0, 0.0, 1.0]);
        near(cs[0].point[2], 0.0, 1e-6);
        near(cs[0].gap, 0.0, 1e-6);
        assert!(contacts(&[floor()], &standing([0.0, 0.0, 0.05]), TOUCH).is_empty(), "above it");
    }

    #[test]
    fn a_pill_sliding_across_a_floor_keeps_its_height() {
        let moved = slide(&[floor()], &standing([0.0, 0.0, 0.0]), [3.0, 0.0, 0.0]);
        near(moved.pill.bottom[0], 3.0, 1e-6);
        near(moved.pill.bottom[2], 0.3, 1e-6);
        assert!(moved.hits.is_empty());
    }

    #[test]
    fn a_slope_gives_its_own_normal_and_a_contact_below_the_sphere_centre() {
        let hulls = [floor(), slope(0.5)];
        let l = 1.25f32.sqrt();
        let n = [-0.5 / l, 0.0, 1.0 / l];
        // Feet raised until the bottom sphere rests on the slope's face.
        let (x, lift) = (4.0, 0.3 * (1.0 - n[2]) / n[2]);
        let p = standing([x, 0.0, 0.5 * x + lift]);
        let cs = contacts(&hulls, &p, TOUCH);
        assert_eq!(cs.len(), 1, "the floor is far below: {cs:?}");
        near(cs[0].normal[0], n[0], 1e-6);
        near(cs[0].normal[2], n[2], 1e-6);
        near(cs[0].gap, 0.0, 1e-5);
        near(cs[0].point[2], p.bottom[2] - 0.3 * n[2], 1e-5);
    }

    #[test]
    fn walking_up_a_slope_gains_height() {
        let hulls = [floor(), slope(0.5)];
        let moved = slide(&hulls, &standing([-1.0, 0.0, 0.0]), [4.0, 0.0, 0.0]);
        let last = moved.hits.last().expect("it met the slope");
        assert!(last.normal[2] > 0.0 && last.normal[0] < 0.0, "the slope's face: {last:?}");
        assert!(moved.pill.bottom[0] > -1.0 && moved.pill.bottom[2] > 0.3, "{:?}", moved.pill);
    }

    #[test]
    fn a_step_stops_a_pill_at_its_riser_and_leaves_its_tread_a_ground_contact() {
        let step = block([2.0, -5.0, 0.0], [6.0, 5.0, 0.2]);
        let hulls = [floor(), step];
        let moved = slide(&hulls, &standing([0.0, 0.0, 0.0]), [5.0, 0.0, 0.0]);
        near(moved.pill.bottom[0], 2.0 - 0.3, 1e-3);
        assert_eq!(moved.hits[0].normal, [-1.0, 0.0, 0.0]);
        // On the tread, the floor's face is too far below to touch.
        let on = standing([3.0, 0.0, 0.2]);
        let cs = contacts(&hulls, &on, TOUCH);
        assert_eq!(cs.len(), 1);
        assert_eq!(cs[0].normal, [0.0, 0.0, 1.0]);
        near(cs[0].point[2], 0.2, 1e-6);
    }

    #[test]
    fn a_pill_against_a_wall_has_a_side_contact_at_its_centre_height() {
        let wall = block([2.0, -5.0, 0.0], [3.0, 5.0, 4.0]);
        let p = standing([2.0 - 0.3, 0.0, 0.0]);
        let cs = contacts(&[floor(), wall], &p, TOUCH);
        let side = cs.iter().find(|c| c.normal[0] < -0.5).expect("the wall");
        near(side.point[2], p.bottom[2], 1e-6);
    }

    #[test]
    fn a_pill_starting_inside_a_hull_does_not_hit_it() {
        assert_eq!(sweep(&[floor()], &standing([0.0, 0.0, -1.0]), [0.0, 0.0, -1.0], 1.0), None);
    }
}
