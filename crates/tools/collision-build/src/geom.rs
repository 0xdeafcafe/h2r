//! `f64` vector helpers and convex polygon clipping.

pub(crate) type V3 = [f64; 3];

/// Distance within which a point is on a plane (world units).
pub(crate) const PLANE_EPS: f64 = 1e-4;
/// Smallest fragment area kept, and smallest overlap that makes a leaf
/// border a surface (square world units).
pub(crate) const AREA_EPS: f64 = 1e-8;
/// Distance within which two consecutive corners of a clipped polygon are
/// one (world units).
const POINT_EPS: f64 = 1e-9;

pub(crate) fn wide(p: [f32; 3]) -> V3 {
    p.map(f64::from)
}

pub(crate) fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

pub(crate) fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

pub(crate) fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

pub(crate) fn len(a: V3) -> f64 {
    dot(a, a).sqrt()
}

/// Newell's normal: twice the polygon's vector area, pointing along the
/// right-hand winding.
pub(crate) fn newell(points: &[V3]) -> V3 {
    let mut n = [0.0; 3];
    for i in 0..points.len() {
        let (a, b) = (points[i], points[(i + 1) % points.len()]);
        n[0] += (a[1] - b[1]) * (a[2] + b[2]);
        n[1] += (a[2] - b[2]) * (a[0] + b[0]);
        n[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    n
}

pub(crate) fn area(points: &[V3]) -> f64 {
    if points.len() < 3 {
        return 0.0;
    }
    len(newell(points)) / 2.0
}

pub(crate) fn centroid(points: &[V3]) -> V3 {
    let k = points.len().max(1) as f64;
    std::array::from_fn(|a| points.iter().map(|p| p[a]).sum::<f64>() / k)
}

/// Whether `a` and `b` are one corner: `len(a - b) <= POINT_EPS`. A
/// coordinate apart by more than twice that is never within it, so the
/// square root runs only for near pairs.
#[inline]
fn near(a: V3, b: V3) -> bool {
    let s = sub(a, b);
    if s[0].abs() > 2.0 * POINT_EPS || s[1].abs() > 2.0 * POINT_EPS || s[2].abs() > 2.0 * POINT_EPS {
        return false;
    }
    len(s) <= POINT_EPS
}

/// Appends `p` unless it is one corner with the last one kept.
#[inline]
fn push(v: &mut Vec<V3>, p: V3) {
    if let Some(&last) = v.last()
        && near(p, last)
    {
        return;
    }
    v.push(p);
}

/// Drops a last corner that is one with the first, then the whole
/// polygon when under three corners are left.
#[inline]
fn finish(v: &mut Vec<V3>) {
    if v.len() > 1 && near(v[0], v[v.len() - 1]) {
        v.pop();
    }
    if v.len() < 3 {
        v.clear();
    }
}

/// One pass of the cut: the front part into `front` when `F`, the back
/// part into `back` when `B`. Consecutive corners within `POINT_EPS` are
/// merged as they are pushed.
#[inline]
fn cut<const F: bool, const B: bool>(poly: &[V3], n: V3, d: f64, front: &mut Vec<V3>, back: &mut Vec<V3>) {
    front.clear();
    back.clear();
    let count = poly.len();
    if count == 0 {
        return;
    }
    let first = dot(n, poly[0]) - d;
    let mut da = first;
    for i in 0..count {
        let a = poly[i];
        let (b, db) = if i + 1 < count {
            let b = poly[i + 1];
            (b, dot(n, b) - d)
        } else {
            (poly[0], first)
        };
        if F && da >= -PLANE_EPS {
            push(front, a);
        }
        if B && da <= PLANE_EPS {
            push(back, a);
        }
        if (da > PLANE_EPS && db < -PLANE_EPS) || (da < -PLANE_EPS && db > PLANE_EPS) {
            let t = da / (da - db);
            let p = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
            if F {
                push(front, p);
            }
            if B {
                push(back, p);
            }
        }
        da = db;
    }
    if F {
        finish(front);
    }
    if B {
        finish(back);
    }
}

/// The parts of a convex polygon on the front (`n . p - d >= -eps`) and
/// the back (`<= eps`) of a plane. Points on the plane go to both.
pub(crate) fn split(poly: &[V3], n: V3, d: f64) -> (Vec<V3>, Vec<V3>) {
    let mut front = Vec::with_capacity(poly.len() + 2);
    let mut back = Vec::with_capacity(poly.len() + 2);
    cut::<true, true>(poly, n, d, &mut front, &mut back);
    (front, back)
}

/// The part of a convex polygon on one side of a plane: that half of
/// [`split`].
pub(crate) fn clip(poly: &[V3], n: V3, d: f64, front: bool) -> Vec<V3> {
    let mut out = Vec::with_capacity(poly.len() + 2);
    clip_into(poly, n, d, front, &mut out);
    out
}

/// [`clip`] into `out`, reusing its storage.
pub(crate) fn clip_into(poly: &[V3], n: V3, d: f64, front: bool, out: &mut Vec<V3>) {
    let mut none = Vec::new();
    if front {
        cut::<true, false>(poly, n, d, out, &mut none);
    } else {
        cut::<false, true>(poly, n, d, &mut none, out);
    }
}

/// Signed distances of `points` to `n . p - d`: (least, greatest).
pub(crate) fn extent(points: &[V3], n: V3, d: f64) -> (f64, f64) {
    points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| {
        let v = dot(n, *p) - d;
        (lo.min(v), hi.max(v))
    })
}

/// Where a polygon lies against a plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Class {
    /// Every corner within `PLANE_EPS` of it.
    On,
    /// Every corner at `-PLANE_EPS` or more, one past `PLANE_EPS`.
    Front,
    /// Every corner at `PLANE_EPS` or less, one past `-PLANE_EPS`.
    Back,
    /// Corners past `PLANE_EPS` on both sides.
    Split,
}

/// Where `points` lie against `n . p = d`, by [`extent`].
pub(crate) fn class(points: &[V3], n: V3, d: f64) -> Class {
    let (lo, hi) = extent(points, n, d);
    if lo >= -PLANE_EPS && hi <= PLANE_EPS {
        Class::On
    } else if lo >= -PLANE_EPS {
        Class::Front
    } else if hi <= PLANE_EPS {
        Class::Back
    } else {
        Class::Split
    }
}

/// Whether [`clip`] to either side, with every corner past `PLANE_EPS` on
/// that side, gives the polygon back unchanged: three corners or more and
/// no two neighbours (the last and the first included) within
/// `POINT_EPS`. Every corner is pushed then, none is merged and none is
/// dropped.
pub(crate) fn settled(poly: &[V3]) -> bool {
    poly.len() >= 3 && (0..poly.len()).all(|i| !near(poly[i], poly[(i + 1) % poly.len()]))
}

/// Whether a polygon [`clip`] or [`split`] gave is [`settled`]: those
/// merge neighbours as they push, so only the last and the first are left
/// to test.
pub(crate) fn settled_cut(poly: &[V3]) -> bool {
    poly.len() >= 3 && !near(poly[0], poly[poly.len() - 1])
}

/// A box about a polygon's corners, to tell the side of a plane it is on
/// without visiting them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bounds {
    /// The box's centre.
    c: V3,
    /// Its half sizes.
    h: V3,
    /// Per axis `|c| + h`: the largest coordinate in the box, to scale
    /// the rounding margin.
    m: V3,
}

/// The rounding margin's scale: the distance a point's computed
/// `n . p - d` and the box's bound can be off by is under ten roundings
/// (about `2.2e-15`) of `sum |n_k| (|c_k| + h_k) + |d|`; this is over
/// four hundred times that.
const BOUNDS_ROUNDING: f64 = 1e-12;

impl Bounds {
    pub(crate) fn of(points: &[V3]) -> Self {
        let mut lo = [f64::INFINITY; 3];
        let mut hi = [f64::NEG_INFINITY; 3];
        let mut nan = false;
        for p in points {
            for k in 0..3 {
                lo[k] = lo[k].min(p[k]);
                hi[k] = hi[k].max(p[k]);
                nan |= p[k].is_nan();
            }
        }
        // A box that would leave out a corner (NaN) decides nothing:
        // a NaN centre fails every test in `side`.
        let c: V3 = std::array::from_fn(|k| if nan { f64::NAN } else { (lo[k] + hi[k]) * 0.5 });
        let h: V3 = std::array::from_fn(|k| (hi[k] - lo[k]) * 0.5);
        Self {
            c,
            h,
            m: std::array::from_fn(|k| c[k].abs() + h[k]),
        }
    }

    /// The least and the greatest coordinate on `axis`.
    pub(crate) fn span(&self, axis: usize) -> [f64; 2] {
        [self.c[axis] - self.h[axis], self.c[axis] + self.h[axis]]
    }

    /// The side of `n . p - d` every corner is on by more than
    /// `PLANE_EPS`, as [`extent`] computes it: `Some(true)` when every
    /// distance is over `PLANE_EPS`, `Some(false)` when every one is under
    /// `-PLANE_EPS`, `None` when the box cannot tell (the caller then asks
    /// [`extent`]).
    ///
    /// Every point `p` of the box is within `sum |n_k| h_k` of the
    /// centre's distance in exact arithmetic; the margin covers the
    /// rounding of both distances and of the box itself.
    #[inline]
    pub(crate) fn side(&self, n: V3, d: f64) -> Option<bool> {
        let s = dot(n, self.c) - d;
        let reach = n[0].abs() * self.h[0] + n[1].abs() * self.h[1] + n[2].abs() * self.h[2];
        let scale = n[0].abs() * self.m[0] + n[1].abs() * self.m[1] + n[2].abs() * self.m[2] + d.abs();
        let reach = reach + BOUNDS_ROUNDING * scale;
        if s - reach > PLANE_EPS {
            Some(true)
        } else if s + reach < -PLANE_EPS {
            Some(false)
        } else {
            None
        }
    }

    /// [`class`] of `points`, the polygon this box was made from: from
    /// the box when it is clear of the plane (every corner past
    /// `PLANE_EPS` on one side is `Front` or `Back`), else from the
    /// corners.
    #[inline]
    pub(crate) fn class(&self, points: &[V3], n: V3, d: f64) -> Class {
        match self.side(n, d) {
            Some(true) => Class::Front,
            Some(false) => Class::Back,
            None => class(points, n, d),
        }
    }
}

/// The split and clip this module had before they merged corners while
/// pushing: the reference the tests hold the current ones to.
#[cfg(test)]
pub(crate) mod reference {
    use super::{PLANE_EPS, V3, dot, len, sub};

    pub(crate) fn split(poly: &[V3], n: V3, d: f64) -> (Vec<V3>, Vec<V3>) {
        let (mut front, mut back) = (Vec::new(), Vec::new());
        for i in 0..poly.len() {
            let (a, b) = (poly[i], poly[(i + 1) % poly.len()]);
            let (da, db) = (dot(n, a) - d, dot(n, b) - d);
            if da >= -PLANE_EPS {
                front.push(a);
            }
            if da <= PLANE_EPS {
                back.push(a);
            }
            if (da > PLANE_EPS && db < -PLANE_EPS) || (da < -PLANE_EPS && db > PLANE_EPS) {
                let t = da / (da - db);
                let p = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
                front.push(p);
                back.push(p);
            }
        }
        let tidy = |mut v: Vec<V3>| {
            v.dedup_by(|a, b| len(sub(*a, *b)) <= 1e-9);
            if v.len() > 1 && len(sub(v[0], v[v.len() - 1])) <= 1e-9 {
                v.pop();
            }
            if v.len() < 3 { Vec::new() } else { v }
        };
        (tidy(front), tidy(back))
    }

    pub(crate) fn clip(poly: &[V3], n: V3, d: f64, front: bool) -> Vec<V3> {
        let (f, b) = split(poly, n, d);
        if front { f } else { b }
    }
}
