//! Closed outlines seen from above: the shape of a join, a raised area or a
//! copied one.

use crate::{Result, bad};

/// The most corners an outline may have.
pub const MAX_CORNERS: usize = 512;

type Vec2 = [f64; 2];

pub(crate) fn sub(a: Vec2, b: Vec2) -> Vec2 {
    [a[0] - b[0], a[1] - b[1]]
}

pub(crate) fn cross(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[1] - a[1] * b[0]
}

fn dot(a: Vec2, b: Vec2) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}

/// Where a place is nearest to an outline.
#[derive(Clone, Copy, Debug)]
pub(crate) struct NearEdge {
    pub distance: f64,
    /// The edge from corner `edge` to the next, and how far along it.
    pub edge: usize,
    pub along: f64,
}

/// A checked outline: three corners or more, no edge meets another but at
/// the corner they share.
#[derive(Clone, Debug)]
pub(crate) struct Outline(pub Vec<Vec2>);

impl Outline {
    pub fn new(what: &'static str, points: Vec<Vec2>) -> Result<Outline> {
        let n = points.len();
        if !(3..=MAX_CORNERS).contains(&n) {
            return Err(bad(what, format!("an outline of {n} corners; it takes 3 to {MAX_CORNERS}")));
        }
        if !points.iter().flatten().all(|v| v.abs() <= 200_000.0) {
            return Err(bad(what, "a corner is not on any map"));
        }
        let o = Outline(points);
        for i in 0..n {
            let (a, b) = o.edge(i);
            if a == b {
                return Err(bad(what, format!("corners {i} and {} are in one place", (i + 1) % n)));
            }
            let (_, c) = o.edge((i + 1) % n);
            let (u, v) = (sub(b, a), sub(c, b));
            if cross(u, v) == 0.0 && dot(u, v) < 0.0 {
                return Err(bad(what, format!("the outline doubles back at corner {}", (i + 1) % n)));
            }
            for j in i + 2..n {
                if (j + 1) % n != i {
                    let (c, d) = o.edge(j);
                    if meet(a, b, c, d) {
                        return Err(bad(what, format!("the outline crosses itself between corners {i} and {j}")));
                    }
                }
            }
        }
        if o.area().abs() < 1e-3 {
            return Err(bad(what, "the outline holds no ground"));
        }
        Ok(o)
    }

    pub fn edge(&self, i: usize) -> (Vec2, Vec2) {
        (self.0[i], self.0[(i + 1) % self.0.len()])
    }

    /// The area, above 0 when the corners go counter-clockwise seen from
    /// above.
    pub fn area(&self) -> f64 {
        area(&self.0)
    }

    /// The south-west and north-east corners of its box.
    pub fn bounds(&self) -> (Vec2, Vec2) {
        let over = |a: usize, start: f64, f: fn(f64, f64) -> f64| self.0.iter().map(|p| p[a]).fold(start, f);
        (
            [over(0, f64::INFINITY, f64::min), over(1, f64::INFINITY, f64::min)],
            [over(0, f64::NEG_INFINITY, f64::max), over(1, f64::NEG_INFINITY, f64::max)],
        )
    }

    pub fn inside(&self, p: Vec2) -> bool {
        let mut odd = false;
        for i in 0..self.0.len() {
            let (a, b) = self.edge(i);
            if (a[1] > p[1]) != (b[1] > p[1]) && p[0] < a[0] + (p[1] - a[1]) / (b[1] - a[1]) * (b[0] - a[0]) {
                odd = !odd;
            }
        }
        odd
    }

    pub fn nearest(&self, p: Vec2) -> NearEdge {
        let mut best = NearEdge { distance: f64::INFINITY, edge: 0, along: 0.0 };
        for edge in 0..self.0.len() {
            let (a, b) = self.edge(edge);
            let (ab, ap) = (sub(b, a), sub(p, a));
            let along = (dot(ap, ab) / dot(ab, ab)).max(0.0).min(1.0);
            let d = [ap[0] - ab[0] * along, ap[1] - ab[1] * along];
            let distance = dot(d, d).sqrt();
            if distance < best.distance {
                best = NearEdge { distance, edge, along };
            }
        }
        best
    }

    /// Distance to the outline, above 0 inside it.
    pub fn depth(&self, p: Vec2) -> f64 {
        let d = self.nearest(p).distance;
        if self.inside(p) { d } else { -d }
    }
}

/// A ring's area, above 0 when it goes counter-clockwise.
pub(crate) fn area(ring: &[Vec2]) -> f64 {
    let n = ring.len();
    (0..n).map(|i| cross(ring[i], ring[(i + 1) % n])).sum::<f64>() / 2.0
}

/// Whether segments `ab` and `cd` share a point.
pub(crate) fn meet(a: Vec2, b: Vec2, c: Vec2, d: Vec2) -> bool {
    let side = |a: Vec2, b: Vec2, p: Vec2| cross(sub(b, a), sub(p, a));
    let (c1, d1) = (side(a, b, c), side(a, b, d));
    let (a1, b1) = (side(c, d, a), side(c, d, b));
    if ((c1 > 0.0 && d1 < 0.0) || (c1 < 0.0 && d1 > 0.0)) && ((a1 > 0.0 && b1 < 0.0) || (a1 < 0.0 && b1 > 0.0)) {
        return true;
    }
    // An end on the other segment.
    let on = |s: f64, a: Vec2, b: Vec2, p: Vec2| s == 0.0 && dot(sub(p, a), sub(p, b)) <= 0.0;
    on(c1, a, b, c) || on(d1, a, b, d) || on(a1, c, d, a) || on(b1, c, d, b)
}
