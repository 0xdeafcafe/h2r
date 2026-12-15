//! Extra convex hulls the whole collision query consults after the
//! structure's BSP (entry J, `sim_collision_bridge::queries::query`; the live instances of
//! docs/extensions/agent/agent-api-edit.md, "Live instances").
//!
//! A hull is its outward planes (`[nx, ny, nz, d]`, `n . p = d`, the form a
//! BSP plane has). The editor's agent API publishes the set ([`publish`]);
//! the query reads it ([`segment`]). Hulls are not retail and not
//! bit-exact: they are float math, run only when the set is not empty, so a
//! game with none answers every query as it did.
//!
//! A segment that starts inside a hull does not hit it (it leaves), so a
//! hull that appears around a player does not trap them.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};

/// One convex hull: the planes of its faces, outward.
#[derive(Clone, Debug, PartialEq)]
pub struct Hull {
    pub planes: Vec<[f32; 4]>,
}

/// The nearest hull a segment enters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct HullHit {
    /// Along the segment, `0..=1` of its delta.
    pub fraction: f32,
    /// The plane crossed, `[nx, ny, nz, d]`, facing the segment's start.
    pub plane: [f32; 4],
}

static HULLS: RwLock<Option<Arc<Vec<Hull>>>> = RwLock::new(None);
static ANY: AtomicBool = AtomicBool::new(false);
static REGISTERED: AtomicBool = AtomicBool::new(false);

/// Replaces the set. An empty one clears it.
pub fn publish(hulls: Vec<Hull>) {
    crate::live_floor::clear();
    crate::live_faces::publish(&hulls);
    let any = !hulls.is_empty();
    *HULLS.write().unwrap_or_else(|e| e.into_inner()) = any.then(|| Arc::new(hulls));
    ANY.store(any, Ordering::Release);
}

/// The face polygons of `hull`, one per plane, counter-clockwise seen from
/// outside and at most [`crate::live_faces::MAX_RING`] corners each (a larger
/// face is a fan of them). A plane with no area is left out.
pub fn faces(hull: &Hull) -> Vec<crate::live_faces::Face> {
    crate::live_faces::faces_of(hull)
}

/// The hulls now, or none.
pub fn current() -> Option<Arc<Vec<Hull>>> {
    if !ANY.load(Ordering::Acquire) {
        return None;
    }
    HULLS.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// The collision world's installer says it reads the set.
pub fn register() {
    REGISTERED.store(true, Ordering::Release);
}

/// Whether anything reads the set ([`register`] ran).
pub fn registered() -> bool {
    REGISTERED.load(Ordering::Acquire)
}

fn dot(n: [f32; 4], p: [f32; 3]) -> f32 {
    n[0] * p[0] + n[1] * p[1] + n[2] * p[2]
}

/// Where the segment `start + t * delta`, `t` in `0..limit`, first enters
/// `hull`, if it does from outside.
pub fn enter(hull: &Hull, start: [f32; 3], delta: [f32; 3], limit: f32) -> Option<HullHit> {
    let (mut near, mut far) = (0.0f32, limit);
    let mut entered: Option<[f32; 4]> = None;
    for &plane in &hull.planes {
        let side = dot(plane, start) - plane[3];
        let slope = dot(plane, delta);
        if slope == 0.0 {
            if side > 0.0 {
                return None;
            }
            continue;
        }
        let t = -side / slope;
        if slope < 0.0 {
            // Moving inward across this plane.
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
    entered.map(|plane| HullHit { fraction: near, plane })
}

/// The nearest entry of any hull in `hulls` before `limit`.
pub fn segment(hulls: &[Hull], start: [f32; 3], delta: [f32; 3], limit: f32) -> Option<HullHit> {
    segment_indexed(hulls, start, delta, limit).map(|(_, hit)| hit)
}

/// Same winner, preserving its identity in this immutable hull snapshot.
pub fn segment_indexed(hulls: &[Hull], start: [f32; 3], delta: [f32; 3], limit: f32) -> Option<(usize, HullHit)> {
    let mut best: Option<(usize, HullHit)> = None;
    for (i, hull) in hulls.iter().enumerate() {
        let bound = best.map_or(limit, |(_, b)| b.fraction);
        if let Some(hit) = enter(hull, start, delta, bound) {
            if hit.fraction < bound {
                best = Some((i, hit));
            }
        }
    }
    best
}

/// Whether `p` is inside any hull.
pub fn contains(hulls: &[Hull], p: [f32; 3]) -> bool {
    hulls.iter().any(|h| !h.planes.is_empty() && h.planes.iter().all(|&pl| dot(pl, p) - pl[3] <= 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The box `[0, 2]^3`.
    pub fn cube() -> Hull {
        Hull {
            planes: vec![
                [1.0, 0.0, 0.0, 2.0],
                [-1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 2.0],
                [0.0, -1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 2.0],
                [0.0, 0.0, -1.0, 0.0],
            ],
        }
    }

    #[test]
    fn a_ray_from_above_hits_the_top_face() {
        let hit = segment(&[cube()], [1.0, 1.0, 5.0], [0.0, 0.0, -10.0], 1.0).expect("it hits");
        assert!((hit.fraction - 0.3).abs() < 1e-6, "{}", hit.fraction);
        assert_eq!(hit.plane, [0.0, 0.0, 1.0, 2.0]);
    }

    #[test]
    fn a_short_a_missing_and_an_inside_segment_hit_nothing() {
        let c = [cube()];
        assert_eq!(segment(&c, [1.0, 1.0, 5.0], [0.0, 0.0, -2.0], 1.0), None, "stops short");
        assert_eq!(segment(&c, [5.0, 5.0, 5.0], [0.0, 0.0, -10.0], 1.0), None, "beside it");
        assert_eq!(segment(&c, [1.0, 1.0, 1.0], [0.0, 0.0, -10.0], 1.0), None, "starts inside");
        assert_eq!(segment(&c, [1.0, 1.0, 5.0], [0.0, 0.0, 10.0], 1.0), None, "away from it");
        assert_eq!(segment(&c, [1.0, 5.0, 1.0], [0.0, 0.0, 2.0], 1.0), None, "parallel to a face, outside");
    }

    #[test]
    fn the_nearest_hull_wins_and_the_limit_bounds_it() {
        let mut far = cube();
        for p in &mut far.planes {
            p[3] += p[2] * -3.0;
        }
        let hulls = [far, cube()];
        let hit = segment(&hulls, [1.0, 1.0, 9.0], [0.0, 0.0, -9.0], 1.0).unwrap();
        assert!((hit.fraction - 7.0 / 9.0).abs() < 1e-6, "the one at z 2, not the one at -1");
        assert_eq!(segment(&hulls, [1.0, 1.0, 9.0], [0.0, 0.0, -9.0], 0.5), None);
    }

    #[test]
    fn a_published_set_is_read_and_a_removed_one_is_gone() {
        // One test owns the global set.
        publish(vec![cube()]);
        let now = current().expect("published");
        assert!(contains(&now, [1.0, 1.0, 1.0]));
        assert!(segment(&now, [1.0, 1.0, 5.0], [0.0, 0.0, -10.0], 1.0).is_some());
        publish(Vec::new());
        assert!(current().is_none(), "removed, it no longer collides");
        assert!(!registered());
        register();
        assert!(registered());
    }
}
