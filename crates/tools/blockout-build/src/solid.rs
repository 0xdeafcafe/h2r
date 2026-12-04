//! Convex solids in the world and what is done to them: placed from a
//! definition's hulls, clipped by a plane, and subtracted from one another.
//!
//! A `cut` brush removes its volume from the solids laid before it
//! (docs/apps/studio/blockout.md, Decisions 4). A solid minus a convex
//! cutter is the pieces left outside each of the cutter's planes in turn:
//! each piece is a closed convex solid again, so each compiles to
//! collision on its own and merges into the level
//! (`collision_build::merge`). The arithmetic is `f64`; nothing is random,
//! so the same solids give the same pieces.

use forge_shapes::Hull;

/// A point or a direction.
pub type V = [f64; 3];

/// How far from a plane a point is still on it, world units.
pub const EPS: f64 = 1e-5;
/// A piece smaller than this volume is dropped (cubic world units).
pub const MIN_VOLUME: f64 = 1e-9;

pub fn sub(a: V, b: V) -> V {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}
pub fn add(a: V, b: V) -> V {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
pub fn scale(a: V, k: f64) -> V {
    [a[0] * k, a[1] * k, a[2] * k]
}
pub fn dot(a: V, b: V) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V, b: V) -> V {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

/// The Newell normal of a ring (not unit): outward for a ring wound
/// counter-clockwise seen from outside.
pub fn newell(ring: &[V]) -> V {
    let mut n = [0.0; 3];
    for i in 0..ring.len() {
        let (a, b) = (ring[i], ring[(i + 1) % ring.len()]);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

fn unit(a: V) -> Option<V> {
    let l = dot(a, a).sqrt();
    (l > 1e-12).then(|| scale(a, 1.0 / l))
}

/// Where a brush stands: its lowest corner, and the turn about the middle
/// of its plan.
#[derive(Clone, Copy, Debug)]
pub struct Placement {
    pub at: V,
    /// The middle of the bounds' plan, before the turn.
    pub centre: [f64; 2],
    cos: f64,
    sin: f64,
}

impl Placement {
    /// A brush of `size` world units with its corner at `at`, turned
    /// `yaw` degrees. A quarter turn is exact.
    pub fn new(at: [f32; 3], size: [f32; 3], yaw: f32) -> Placement {
        let at = at.map(f64::from);
        let turn = f64::from(yaw).rem_euclid(360.0);
        let (cos, sin) = if turn == 0.0 {
            (1.0, 0.0)
        } else if turn == 90.0 {
            (0.0, 1.0)
        } else if turn == 180.0 {
            (-1.0, 0.0)
        } else if turn == 270.0 {
            (0.0, -1.0)
        } else {
            let r = turn.to_radians();
            (r.cos(), r.sin())
        };
        Placement {
            at,
            centre: [at[0] + f64::from(size[0]) / 2.0, at[1] + f64::from(size[1]) / 2.0],
            cos,
            sin,
        }
    }

    /// A point of the piece's own space (the origin at its lowest corner)
    /// in the world.
    pub fn point(&self, p: [f32; 3]) -> V {
        let w = [
            self.at[0] + f64::from(p[0]),
            self.at[1] + f64::from(p[1]),
            self.at[2] + f64::from(p[2]),
        ];
        let (dx, dy) = (w[0] - self.centre[0], w[1] - self.centre[1]);
        [
            self.centre[0] + dx * self.cos - dy * self.sin,
            self.centre[1] + dx * self.sin + dy * self.cos,
            w[2],
        ]
    }
}

/// One face of a solid: its ring, wound counter-clockwise seen from
/// outside, and the brush whose material it takes.
#[derive(Clone, Debug, PartialEq)]
pub struct Face {
    pub ring: Vec<V>,
    pub owner: usize,
}

impl Face {
    /// The unit outward normal, if the ring has an area.
    pub fn normal(&self) -> Option<V> {
        unit(newell(&self.ring))
    }
}

/// A closed convex solid.
#[derive(Clone, Debug, PartialEq)]
pub struct Convex {
    pub faces: Vec<Face>,
}

impl Convex {
    /// A hull of brush `owner` placed in the world.
    pub fn from_hull(hull: &Hull, owner: usize, place: &Placement) -> Convex {
        let faces = (0..hull.faces.len())
            .map(|i| Face {
                ring: hull.ring(i).into_iter().map(|p| place.point(p)).collect(),
                owner,
            })
            .collect();
        Convex { faces }
    }

    /// Each face's unit outward normal and offset (`n . p = d` on it).
    pub fn planes(&self) -> Vec<(V, f64)> {
        self.faces
            .iter()
            .filter_map(|f| {
                let n = f.normal()?;
                Some((n, dot(n, f.ring[0])))
            })
            .collect()
    }

    /// Whether `p` is within `tol` of the inside of every plane.
    pub fn contains(&self, p: V, tol: f64) -> bool {
        self.planes().iter().all(|(n, d)| dot(*n, p) - d <= tol)
    }

    /// The volume, cubic world units.
    pub fn volume(&self) -> f64 {
        let mut v = 0.0;
        for f in &self.faces {
            for k in 1..f.ring.len().saturating_sub(1) {
                v += dot(f.ring[0], cross(f.ring[k], f.ring[k + 1]));
            }
        }
        v / 6.0
    }

    /// The part on one side of the plane `n . p = d`: the front (`n . p
    /// >= d`) when `front`, else the back. The new face on the plane
    /// belongs to `cap_owner`. `None` when nothing of volume is left.
    pub fn clip(&self, n: V, d: f64, front: bool, cap_owner: usize) -> Option<Convex> {
        let s = if front { 1.0 } else { -1.0 };
        let dist = |p: V| s * (dot(n, p) - d);
        let outward = scale(n, -s);
        let mut faces: Vec<Face> = Vec::new();
        let mut on_plane: Vec<V> = Vec::new();
        let mut cap_exists = false;
        for f in &self.faces {
            let ds: Vec<f64> = f.ring.iter().map(|p| dist(*p)).collect();
            if ds.iter().all(|x| *x >= -EPS) && ds.iter().all(|x| x.abs() <= EPS) {
                // The face lies on the plane: it is the cap when it faces
                // out of the kept part, and the whole solid is cut away
                // when it faces into it.
                if f.normal().is_some_and(|fnorm| dot(fnorm, outward) > 0.0) {
                    cap_exists = true;
                    faces.push(f.clone());
                } else {
                    return None;
                }
                continue;
            }
            let mut ring: Vec<V> = Vec::new();
            for i in 0..f.ring.len() {
                let (a, b) = (f.ring[i], f.ring[(i + 1) % f.ring.len()]);
                let (da, db) = (ds[i], ds[(i + 1) % f.ring.len()]);
                if da >= -EPS {
                    ring.push(a);
                    if da <= EPS {
                        on_plane.push(a);
                    }
                }
                if (da > EPS && db < -EPS) || (da < -EPS && db > EPS) {
                    let t = da / (da - db);
                    let p = add(a, scale(sub(b, a), t));
                    ring.push(p);
                    on_plane.push(p);
                }
            }
            if ring.len() >= 3 {
                faces.push(Face {
                    ring,
                    owner: f.owner,
                });
            }
        }
        if !cap_exists
            && let Some(cap) = cap_ring(&on_plane, outward)
        {
            faces.push(Face {
                ring: cap,
                owner: cap_owner,
            });
        }
        if faces.len() < 4 {
            return None;
        }
        let out = Convex { faces };
        (out.volume() > MIN_VOLUME).then_some(out)
    }

    /// This solid without `cutter`: the pieces outside each of the
    /// cutter's planes in turn. The cutter's brush owns the new faces.
    pub fn subtract(&self, cutter: &Convex, cutter_owner: usize) -> Vec<Convex> {
        let mut rest = self.clone();
        let mut out = Vec::new();
        for (n, d) in cutter.planes() {
            if let Some(outside) = rest.clip(n, d, true, cutter_owner) {
                out.push(outside);
            }
            match rest.clip(n, d, false, cutter_owner) {
                Some(inside) => rest = inside,
                // Nothing of the solid is inside the cutter: it takes nothing,
                // and the solid stays whole rather than in the pieces the
                // earlier planes split off.
                None => return vec![self.clone()],
            }
        }
        out
    }
}

/// The distinct points of `points` (within [`EPS`]), in order.
fn distinct(points: &[V]) -> Vec<V> {
    let mut out: Vec<V> = Vec::new();
    for p in points {
        let d = |q: &V| {
            let e = sub(*p, *q);
            dot(e, e).sqrt()
        };
        if !out.iter().any(|q| d(q) <= 1e-7) {
            out.push(*p);
        }
    }
    out
}

/// The convex ring through `points` (all on one plane), wound
/// counter-clockwise seen from the side `outward` points to.
fn cap_ring(points: &[V], outward: V) -> Option<Vec<V>> {
    let pts = distinct(points);
    if pts.len() < 3 {
        return None;
    }
    let n = pts.len() as f64;
    let c = scale(pts.iter().fold([0.0; 3], |a, p| add(a, *p)), 1.0 / n);
    // A basis of the plane: u from the first point's offset, v across.
    let u = unit(sub(pts[0], c)).or_else(|| unit(sub(pts[1], c)))?;
    let v = cross(outward, u);
    let mut keyed: Vec<(f64, V)> = pts
        .iter()
        .map(|p| {
            let e = sub(*p, c);
            (dot(e, v).atan2(dot(e, u)), *p)
        })
        .collect();
    keyed.sort_by(|a, b| a.0.total_cmp(&b.0));
    let ring: Vec<V> = keyed.into_iter().map(|(_, p)| p).collect();
    // `v = outward x u`, so increasing angle runs counter-clockwise seen
    // from `outward`; the check keeps it so whatever the points did.
    if dot(newell(&ring), outward) < 0.0 {
        return Some(ring.into_iter().rev().collect());
    }
    Some(ring)
}
