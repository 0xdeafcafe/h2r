//! Whether the standing capsule fits at a point: the test the superbounce
//! charge's `under` phase and `world.object`'s `physics.standing_fits` use
//! (docs/live/superbounce/superbounce.md, "Charge").
//!
//! The engine has its own answer, output flags bit 1 of the character
//! physics update (`0x001e55d0`), but keeps it in no field a reader can
//! find, so this is the scan's test run live: a standing capsule (bottom at
//! the origin, `superbounce::STANDING` tall, `superbounce::RADIUS` round)
//! against the loaded structure BSP's collision polygons, in deeper than
//! 5 mm, faces under the feet that look up being support. It is the
//! forced-crouch scan's `capsule_hits` (`crates/live/superbounce/src/crouch.rs`)
//! with the same geometry helpers (`geom.rs`), over a grid of the map's
//! polygons kept from the scan.

use std::collections::HashMap;

use superbounce::{Poly, RADIUS, STANDING, Vec3};

/// The grid's cell, world units.
const CELL: f32 = 2.0;
/// A polygon wider than this many cells on either axis is kept in a list
/// every query tests, not in the grid.
const MAX_SPAN: i32 = 32;
/// A capsule hits a polygon when it is in deeper than this (the scan's).
const HIT_EPS: f32 = 0.005;
/// A face looking up more than this whose nearest point is under the
/// capsule's lower sphere centre is support (the scan's).
const SUPPORT_NZ: f32 = 0.3;

struct Face {
    verts: Vec<Vec3>,
    normal: Vec3,
    min: Vec3,
    max: Vec3,
}

/// A map's collision polygons, gridded for the capsule test.
#[derive(Default)]
pub struct Room {
    faces: Vec<Face>,
    grid: HashMap<(i32, i32), Vec<u32>>,
    big: Vec<u32>,
    /// The same polygons for the bounce view: its sight test and its map
    /// (`superbounce::view`, `crate::superbounce_view`).
    view: std::sync::Arc<superbounce::view::Geometry>,
}

impl std::fmt::Debug for Room {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Room")
            .field("faces", &self.faces.len())
            .finish()
    }
}

fn cell(v: f32) -> i32 {
    (v / CELL).floor() as i32
}

impl Room {
    pub fn new(polys: &[Poly]) -> Room {
        let mut room = Room {
            view: std::sync::Arc::new(superbounce::view::Geometry::new(polys)),
            ..Room::default()
        };
        for p in polys {
            if p.verts.len() < 3 || !p.verts.iter().flatten().all(|v| v.is_finite()) {
                continue;
            }
            let mut min = p.verts[0];
            let mut max = p.verts[0];
            for v in &p.verts {
                for i in 0..3 {
                    min[i] = min[i].min(v[i]);
                    max[i] = max[i].max(v[i]);
                }
            }
            let i = room.faces.len() as u32;
            let (x0, x1, y0, y1) = (cell(min[0]), cell(max[0]), cell(min[1]), cell(max[1]));
            if x1 - x0 > MAX_SPAN || y1 - y0 > MAX_SPAN {
                room.big.push(i);
            } else {
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        room.grid.entry((x, y)).or_default().push(i);
                    }
                }
            }
            room.faces.push(Face {
                verts: p.verts.clone(),
                normal: p.normal,
                min,
                max,
            });
        }
        room
    }

    /// The bounce view's geometry of the same polygons.
    pub fn view(&self) -> &std::sync::Arc<superbounce::view::Geometry> {
        &self.view
    }

    /// No polygons: nothing to test against.
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Whether a standing capsule with its bottom at `origin` is clear of
    /// every polygon.
    pub fn standing_fits(&self, origin: Vec3) -> bool {
        if !origin.iter().all(|v| v.is_finite()) {
            return true;
        }
        let z0 = origin[2] + RADIUS;
        let z1 = origin[2] + STANDING - RADIUS;
        let (p0, p1) = ([origin[0], origin[1], z0], [origin[0], origin[1], z1]);
        let hits = |i: &u32| {
            let f = &self.faces[*i as usize];
            if f.min[0] > origin[0] + RADIUS
                || f.max[0] < origin[0] - RADIUS
                || f.min[1] > origin[1] + RADIUS
                || f.max[1] < origin[1] - RADIUS
                || f.min[2] > z1 + RADIUS
                || f.max[2] < z0 - RADIUS
            {
                return false;
            }
            let (d, nearest) = seg_poly(p0, p1, &f.verts);
            d < RADIUS - HIT_EPS && !(f.normal[2] > SUPPORT_NZ && nearest[2] < z0 + 1e-3)
        };
        let (x0, x1) = (cell(origin[0] - RADIUS), cell(origin[0] + RADIUS));
        let (y0, y1) = (cell(origin[1] - RADIUS), cell(origin[1] + RADIUS));
        for x in x0..=x1 {
            for y in y0..=y1 {
                if self.grid.get(&(x, y)).is_some_and(|v| v.iter().any(hits)) {
                    return false;
                }
            }
        }
        !self.big.iter().any(hits)
    }

    /// The height of the highest floor under `xy` at or below `top`: a
    /// face that looks up more than [`FLOOR_NZ`] whose outline, seen from
    /// above, holds `xy`. `None` over a hole or with no such face.
    pub fn floor_at(&self, xy: [f32; 2], top: f32) -> Option<f32> {
        if !xy.iter().chain([&top]).all(|v| v.is_finite()) {
            return None;
        }
        let mut best: Option<f32> = None;
        let mut test = |i: &u32| {
            let f = &self.faces[*i as usize];
            if f.normal[2] <= FLOOR_NZ
                || f.min[0] > xy[0]
                || f.max[0] < xy[0]
                || f.min[1] > xy[1]
                || f.max[1] < xy[1]
                || f.min[2] > top
                || !inside_xy(&f.verts, xy)
            {
                return;
            }
            let v = f.verts[0];
            let n = f.normal;
            let z = v[2] - (n[0] * (xy[0] - v[0]) + n[1] * (xy[1] - v[1])) / n[2];
            if z <= top + 1e-3 && best.is_none_or(|b| z > b) {
                best = Some(z);
            }
        };
        if let Some(v) = self.grid.get(&(cell(xy[0]), cell(xy[1]))) {
            v.iter().for_each(&mut test);
        }
        self.big.iter().for_each(&mut test);
        best
    }

    /// The floor polygons within `r` of `xy` across the ground: the set
    /// the bounce rule steps a flight over (`superbounce::rule::predict`,
    /// `superbounce::rule::floors_near` on the grid's cells). Empty for a
    /// point that is not a number.
    pub fn floors_near(&self, xy: [f32; 2], r: f32) -> Vec<Poly> {
        if !(xy.iter().all(|v| v.is_finite()) && r.is_finite() && r >= 0.0) {
            return Vec::new();
        }
        let mut seen = std::collections::HashSet::new();
        let mut near: Vec<Poly> = Vec::new();
        let mut take = |i: &u32| {
            if seen.insert(*i) {
                let f = &self.faces[*i as usize];
                near.push(Poly {
                    verts: f.verts.clone(),
                    normal: f.normal,
                });
            }
        };
        for x in cell(xy[0] - r)..=cell(xy[0] + r) {
            for y in cell(xy[1] - r)..=cell(xy[1] + r) {
                if let Some(v) = self.grid.get(&(x, y)) {
                    v.iter().for_each(&mut take);
                }
            }
        }
        self.big.iter().for_each(&mut take);
        superbounce::rule::floors_near(&near, xy, r)
    }

    /// Whether a polygon stands between `from` and `to`: the segment
    /// between them crosses one, short of the last [`SIGHT_END`] before
    /// `to` (the face a mark lies on, or the edge it is on, does not hide
    /// it). The world marks' sight test from the eye to a mark's anchor
    /// (`superbounce_world::occlude`). False for an empty room, a bad
    /// point, or two points closer than [`SIGHT_END`].
    pub fn blocked(&self, from: Vec3, to: Vec3) -> bool {
        if self.faces.is_empty() || !from.iter().chain(&to).all(|v| v.is_finite()) {
            return false;
        }
        let d = sub(to, from);
        let length = len(d);
        if length <= SIGHT_END {
            return false;
        }
        let end = add(from, scale(d, 1.0 - SIGHT_END / length));
        let (lo, hi) = (
            std::array::from_fn::<f32, 3, _>(|k| from[k].min(end[k])),
            std::array::from_fn::<f32, 3, _>(|k| from[k].max(end[k])),
        );
        let mut seen = std::collections::HashSet::new();
        let mut crosses = |i: &u32| {
            if !seen.insert(*i) {
                return false;
            }
            let f = &self.faces[*i as usize];
            (0..3).all(|k| f.min[k] <= hi[k] && f.max[k] >= lo[k])
                && seg_crosses(from, end, &f.verts)
        };
        // The cells along the segment, a cell's length at a time.
        let pieces = (length / CELL).ceil().max(1.0) as usize;
        for p in 0..pieces {
            let at = |t: f32| add(from, scale(sub(end, from), t));
            let (a, b) = (
                at(p as f32 / pieces as f32),
                at((p + 1) as f32 / pieces as f32),
            );
            let (x0, x1) = (cell(a[0].min(b[0])), cell(a[0].max(b[0])));
            let (y0, y1) = (cell(a[1].min(b[1])), cell(a[1].max(b[1])));
            for x in x0..=x1 {
                for y in y0..=y1 {
                    if self
                        .grid
                        .get(&(x, y))
                        .is_some_and(|v| v.iter().any(&mut crosses))
                    {
                        return true;
                    }
                }
            }
        }
        self.big.iter().any(crosses)
    }
}

/// [`Room::blocked`] leaves this much of the segment before its far end
/// untested (world units).
pub const SIGHT_END: f32 = 0.15;

/// Whether segment `p0 p1` crosses the convex polygon `verts` (touching
/// its plane inside it counts; lying in its plane does not).
fn seg_crosses(p0: Vec3, p1: Vec3, verts: &[Vec3]) -> bool {
    let Some(n) = winding_normal(verts) else {
        return false;
    };
    let o = verts[0];
    let (d0, d1) = (dot(n, sub(p0, o)), dot(n, sub(p1, o)));
    if d0 * d1 > 0.0 || d0 == d1 {
        return false;
    }
    let x = add(p0, scale(sub(p1, p0), d0 / (d0 - d1)));
    inside3(verts, n, x)
}

/// A face looking up more than this is floor for [`Room::floor_at`]: walkable
/// ground, not a wall's slope.
pub const FLOOR_NZ: f32 = 0.7;

/// Whether `xy` is inside the outline of `verts` seen from above (even-odd).
fn inside_xy(verts: &[Vec3], xy: [f32; 2]) -> bool {
    let mut inside = false;
    let mut j = verts.len() - 1;
    for i in 0..verts.len() {
        let (a, b) = (verts[i], verts[j]);
        if (a[1] > xy[1]) != (b[1] > xy[1])
            && xy[0] < (b[0] - a[0]) * (xy[1] - a[1]) / (b[1] - a[1]) + a[0]
        {
            inside = !inside;
        }
        j = i;
    }
    inside
}

// ---- geometry (as crates/live/superbounce/src/geom.rs has it) ----

fn sub(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
fn add(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale(a: Vec3, s: f32) -> Vec3 {
    [a[0] * s, a[1] * s, a[2] * s]
}
fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn len(a: Vec3) -> f32 {
    dot(a, a).sqrt()
}

/// The unit normal of a polygon's own winding (Newell's method).
fn winding_normal(verts: &[Vec3]) -> Option<Vec3> {
    let mut n = [0.0f32; 3];
    for (i, a) in verts.iter().enumerate() {
        let b = verts[(i + 1) % verts.len()];
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let l = len(n);
    (l > 1e-6 && l.is_finite()).then(|| scale(n, 1.0 / l))
}

/// `p` (on the polygon's plane) inside a convex polygon wound
/// counter-clockwise about `n`.
fn inside3(verts: &[Vec3], n: Vec3, p: Vec3) -> bool {
    (0..verts.len()).all(|i| {
        let (a, b) = (verts[i], verts[(i + 1) % verts.len()]);
        dot(cross(sub(b, a), sub(p, a)), n) >= -1e-6
    })
}

/// The closest points of segments `p1 q1` and `p2 q2` (Ericson, Real-Time
/// Collision Detection, 5.1.9).
fn closest_seg_seg(p1: Vec3, q1: Vec3, p2: Vec3, q2: Vec3) -> (Vec3, Vec3) {
    const EPS: f32 = 1e-12;
    let (d1, d2, r) = (sub(q1, p1), sub(q2, p2), sub(p1, p2));
    let (a, e, f) = (dot(d1, d1), dot(d2, d2), dot(d2, r));
    let (s, t) = if a <= EPS && e <= EPS {
        (0.0, 0.0)
    } else if a <= EPS {
        (0.0, (f / e).clamp(0.0, 1.0))
    } else {
        let c = dot(d1, r);
        if e <= EPS {
            ((-c / a).clamp(0.0, 1.0), 0.0)
        } else {
            let b = dot(d1, d2);
            let denom = a * e - b * b;
            let s = if denom > EPS {
                ((b * f - c * e) / denom).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let t = (b * s + f) / e;
            if t < 0.0 {
                ((-c / a).clamp(0.0, 1.0), 0.0)
            } else if t > 1.0 {
                (((b - c) / a).clamp(0.0, 1.0), 1.0)
            } else {
                (s, t)
            }
        }
    };
    (add(p1, scale(d1, s)), add(p2, scale(d2, t)))
}

/// The distance from segment `p0 p1` to a convex polygon, and the
/// polygon's point nearest it.
fn seg_poly(p0: Vec3, p1: Vec3, verts: &[Vec3]) -> (f32, Vec3) {
    let mut best = (f32::INFINITY, verts[0]);
    if let Some(n) = winding_normal(verts) {
        let o = verts[0];
        let (d0, d1) = (dot(n, sub(p0, o)), dot(n, sub(p1, o)));
        if d0 * d1 <= 0.0 && d0 != d1 {
            let x = add(p0, scale(sub(p1, p0), d0 / (d0 - d1)));
            if inside3(verts, n, x) {
                return (0.0, x);
            }
        }
        for (p, d) in [(p0, d0), (p1, d1)] {
            let q = sub(p, scale(n, d));
            if d.abs() < best.0 && inside3(verts, n, q) {
                best = (d.abs(), q);
            }
        }
    }
    for i in 0..verts.len() {
        let (a, b) = (verts[i], verts[(i + 1) % verts.len()]);
        let (c1, c2) = closest_seg_seg(p0, p1, a, b);
        let d = len(sub(c1, c2));
        if d < best.0 {
            best = (d, c2);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quad(verts: [Vec3; 4], normal: Vec3) -> Poly {
        Poly {
            verts: verts.to_vec(),
            normal,
        }
    }

    /// A floor at z 0 and a ceiling at `ceiling` over x 0..1, y 0..1.
    fn room(ceiling: f32) -> Room {
        let floor = quad(
            [
                [-5.0, -5.0, 0.0],
                [5.0, -5.0, 0.0],
                [5.0, 5.0, 0.0],
                [-5.0, 5.0, 0.0],
            ],
            [0.0, 0.0, 1.0],
        );
        let lid = quad(
            [
                [0.0, 0.0, ceiling],
                [0.0, 1.0, ceiling],
                [1.0, 1.0, ceiling],
                [1.0, 0.0, ceiling],
            ],
            [0.0, 0.0, -1.0],
        );
        Room::new(&[floor, lid])
    }

    /// The floor under a point is the highest upward face at or below the
    /// height asked from; none over a hole.
    #[test]
    fn the_floor_under_a_point_is_the_highest_up_to_the_top() {
        let ledge = quad(
            [
                [0.0, 0.0, 2.0],
                [2.0, 0.0, 2.0],
                [2.0, 2.0, 2.0],
                [0.0, 2.0, 2.0],
            ],
            [0.0, 0.0, 1.0],
        );
        let floor = quad(
            [
                [-5.0, -5.0, 0.0],
                [5.0, -5.0, 0.0],
                [5.0, 5.0, 0.0],
                [-5.0, 5.0, 0.0],
            ],
            [0.0, 0.0, 1.0],
        );
        // A wall's face, looking sideways: never floor.
        let wall = quad(
            [
                [2.0, 0.0, 0.0],
                [2.0, 2.0, 0.0],
                [2.0, 2.0, 2.0],
                [2.0, 0.0, 2.0],
            ],
            [1.0, 0.0, 0.0],
        );
        let r = Room::new(&[floor, ledge, wall]);
        assert_eq!(r.floor_at([1.0, 1.0], 3.0), Some(2.0));
        // From under the ledge: the floor below it.
        assert_eq!(r.floor_at([0.5, 0.5], 1.0), Some(0.0));
        assert_eq!(r.floor_at([3.0, 3.0], 3.0), Some(0.0));
        // Off the map's floor: a hole.
        assert_eq!(r.floor_at([9.0, 9.0], 3.0), None);
        assert_eq!(r.floor_at([f32::NAN, 0.0], 3.0), None);
    }

    #[test]
    fn standing_fits_in_the_open_and_not_under_a_low_ceiling() {
        // Between crouched (0.5) and standing (0.725) height.
        let r = room(0.6);
        assert!(!r.is_empty());
        assert!(!r.standing_fits([0.5, 0.5, 0.0]));
        // Away from the lid; the floor under the feet is support.
        assert!(r.standing_fits([3.0, 3.0, 0.0]));
        // A ceiling over standing height leaves room.
        assert!(room(0.8).standing_fits([0.5, 0.5, 0.0]));
        // Beside the lid, the capsule's radius clear of its edge.
        assert!(r.standing_fits([1.0 + RADIUS + 0.01, 0.5, 0.0]));
        assert!(!r.standing_fits([1.0 + RADIUS - 0.02, 0.5, 0.0]));
    }

    #[test]
    fn an_empty_room_and_a_bad_origin_fit() {
        let r = Room::new(&[]);
        assert!(r.is_empty() && r.standing_fits([0.0; 3]));
        assert!(room(0.6).standing_fits([f32::NAN, 0.5, 0.0]));
    }

    /// The sight test: a wall between the eye and a mark blocks it; a
    /// mark on the floor, or beside the wall, is seen; the face a mark
    /// lies on does not hide it; a face wider than the grid blocks too.
    #[test]
    fn a_wall_between_the_eye_and_a_mark_blocks_it() {
        let floor = quad(
            [
                [-5.0, -5.0, 0.0],
                [5.0, -5.0, 0.0],
                [5.0, 5.0, 0.0],
                [-5.0, 5.0, 0.0],
            ],
            [0.0, 0.0, 1.0],
        );
        // A wall across x 2, y -1..1, up to z 2.
        let wall = quad(
            [
                [2.0, -1.0, 0.0],
                [2.0, 1.0, 0.0],
                [2.0, 1.0, 2.0],
                [2.0, -1.0, 2.0],
            ],
            [-1.0, 0.0, 0.0],
        );
        let r = Room::new(&[floor.clone(), wall]);
        let eye = [0.0, 0.0, 0.62];
        // Behind the wall: blocked; over its top or round its end: seen.
        assert!(r.blocked(eye, [4.0, 0.0, 0.02]));
        assert!(!r.blocked(eye, [4.0, 0.0, 5.0]));
        assert!(!r.blocked(eye, [4.0, 3.0, 0.02]));
        // In front of it, on the floor it lies on: seen.
        assert!(!r.blocked(eye, [1.5, 0.0, 0.02]));
        assert!(!r.blocked(eye, [1.5, 0.0, 0.0]));
        // On the wall's own face, toward the eye: seen.
        assert!(!r.blocked(eye, [2.0, 0.0, 1.0]));
        // From under the floor every mark over it is hidden.
        assert!(r.blocked([0.0, 0.0, -1.0], [1.0, 1.0, 0.5]));
        // Far apart across many cells, the wall still blocks.
        assert!(r.blocked([-40.0, 0.0, 0.62], [4.0, 0.0, 0.3]));
        // Bad points, close points and an empty room block nothing.
        assert!(!r.blocked([f32::NAN, 0.0, 0.0], [4.0, 0.0, 0.0]));
        assert!(!r.blocked(eye, [0.0, 0.0, 0.62 + SIGHT_END / 2.0]));
        assert!(!Room::new(&[]).blocked(eye, [4.0, 0.0, 0.02]));
        // A wall wider than the grid (kept in the list every query tests).
        let long = quad(
            [
                [2.0, -500.0, 0.0],
                [2.0, 500.0, 0.0],
                [2.0, 500.0, 2.0],
                [2.0, -500.0, 2.0],
            ],
            [-1.0, 0.0, 0.0],
        );
        let r = Room::new(&[floor, long]);
        assert_eq!(r.big.len(), 1);
        assert!(r.blocked(eye, [4.0, 300.0, 0.5]));
        assert!(r.blocked([0.0, 300.0, 0.62], [4.0, 300.0, 0.5]));
        assert!(!r.blocked(eye, [4.0, 300.0, 5.0]));
    }

    #[test]
    fn a_face_wider_than_the_grid_is_still_tested() {
        let lid = quad(
            [
                [-500.0, -500.0, 0.6],
                [-500.0, 500.0, 0.6],
                [500.0, 500.0, 0.6],
                [500.0, -500.0, 0.6],
            ],
            [0.0, 0.0, -1.0],
        );
        let r = Room::new(&[lid]);
        assert_eq!(r.big.len(), 1);
        assert!(!r.standing_fits([123.0, -77.0, 0.0]));
    }
}
