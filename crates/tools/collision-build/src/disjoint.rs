//! **Disjoint**: polygons that overlap on one plane cut apart, so a 2D
//! tree can hold them (`tree2d.rs`). Art drawn in layers (an overlay on a
//! wall) gives such pairs, which [`crate::build`] refuses as
//! [`crate::Error::Overlap`].
//!
//! Two polygons conflict when their normals agree (either way when one is
//! [`TWO_SIDED`]), every vertex of one lies within `PLANAR` of the
//! other's plane, and no edge line of either separates them in the plane
//! by the 2D tree's own rule (`tree2d::separable`). A small face on a large
//! one is enough: its own plane, drawn on across the large one, may well
//! leave it.
//!
//! Inputs are visited largest area first, ties by index. Each is cut by
//! every polygon already kept that it conflicts with: for each edge of the
//! kept polygon in turn, the part of the remainder outside that edge line,
//! when it reaches past the line's slack, becomes a convex piece, and the
//! remainder goes on inside. What is left lies under the kept polygon and
//! is dropped. Pieces go on to the polygons kept after it; pieces of one
//! input never test each other. A piece keeps its input's material, flags
//! and breakable surface; a piece of no area is dropped. A degenerate or
//! non-finite input passes through untouched.
//!
//! The output is in input order, an input's pieces in cut order, so it
//! depends only on the input. Every point covered before is covered after
//! (bar the line slack), and no two outputs conflict.

use std::collections::BTreeSet;

use crate::geom::{self, V3};
use crate::near::Near;
use crate::prep::Welder;
use crate::tree2d::{self, LINE_EPS, P2};
use crate::{Polygon, TWO_SIDED, WELDED};

/// Least dot product of two normals that agree.
const NORMAL_DOT: f64 = 1.0 - 1e-5;
/// Farthest a vertex may lie off the other polygon's plane (world units).
const PLANAR: f64 = 2e-3;

/// Polygons cut so that none overlaps another on one plane.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Disjoint {
    pub polygons: Vec<Polygon>,
    /// Per output, the input it is or is a piece of.
    pub source: Vec<usize>,
    /// Inputs cut to pieces.
    pub cut: Vec<usize>,
    /// Inputs wholly under others, left out.
    pub covered: Vec<usize>,
}

/// A polygon on its plane, in `f64`.
#[derive(Clone)]
pub(crate) struct Shape {
    pub(crate) points: Vec<V3>,
    /// Unit normal along the winding.
    pub(crate) n: V3,
    pub(crate) d: f64,
    pub(crate) two_sided: bool,
}

impl Shape {
    /// `None` for a polygon with a non-finite coordinate, under three
    /// corners or no area.
    pub(crate) fn of(p: &Polygon) -> Option<Self> {
        if p.points.len() < 3 || p.points.iter().flatten().any(|c| !c.is_finite()) {
            return None;
        }
        let points: Vec<V3> = p.points.iter().map(|&q| geom::wide(q)).collect();
        Self::on(points, p.flags & TWO_SIDED != 0)
    }

    fn on(points: Vec<V3>, two_sided: bool) -> Option<Self> {
        let raw = geom::newell(&points);
        let len = geom::len(raw);
        if !len.is_finite() || len / 2.0 <= geom::AREA_EPS {
            return None;
        }
        let n = raw.map(|c| c / len);
        let d = geom::dot(n, geom::centroid(&points));
        Some(Self {
            points,
            n,
            d,
            two_sided,
        })
    }

    fn area(&self) -> f64 {
        geom::area(&self.points)
    }

    /// How far it reaches along the longest side of the box round it.
    fn span(&self) -> f64 {
        (0..3).fold(0.0, |most: f64, axis| {
            let (lo, hi) = self.points.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), p| (lo.min(p[axis]), hi.max(p[axis])));
            most.max(hi - lo)
        })
    }

    /// The axes of this shape's projection: the two other than its
    /// normal's dominant one, and that one.
    fn axes(&self) -> [usize; 3] {
        let a = self.n.map(f64::abs);
        let w = if a[0] >= a[1] && a[0] >= a[2] {
            0
        } else if a[1] >= a[2] {
            1
        } else {
            2
        };
        [(w + 1) % 3, (w + 2) % 3, w]
    }

    fn project(&self, [u, v, _]: [usize; 3]) -> Vec<P2> {
        self.points.iter().map(|p| [p[u], p[v]]).collect()
    }
}

/// Whether the normals of `a` and `b` agree: either way when one is
/// two-sided.
fn facing(a: &Shape, b: &Shape) -> bool {
    let dot = geom::dot(a.n, b.n);
    let dot = if a.two_sided || b.two_sided {
        dot.abs()
    } else {
        dot
    };
    dot >= NORMAL_DOT
}

/// Whether `a` and `b` overlap on one plane, seen in `b`'s projection.
pub(crate) fn conflict(a: &Shape, b: &Shape) -> bool {
    if !facing(a, b) {
        return false;
    }
    let off = |s: &Shape, t: &Shape| {
        s.points
            .iter()
            .any(|&p| (geom::dot(t.n, p) - t.d).abs() > PLANAR)
    };
    if off(a, b) && off(b, a) {
        return false;
    }
    let axes = b.axes();
    let polys = [(0u32, a.project(axes)), (1u32, b.project(axes))];
    !tree2d::separable(&polys, &[0, 1])
}

/// The pieces of `p` outside `k`, in cut order.
pub(crate) fn cut(p: &[V3], k: &Shape) -> Vec<Vec<V3>> {
    let axes = k.axes();
    let [u, v, _] = axes;
    let polys = [(0u32, k.project(axes))];
    let mut pieces = Vec::new();
    let mut rest = p.to_vec();
    for line in tree2d::candidates(&polys, &[0]) {
        if rest.is_empty() {
            break;
        }
        // The line as a plane along the projection's axis: a point's
        // distance to it is its projection's distance to the line.
        let mut m = [0.0; 3];
        m[u] = line.n[0];
        m[v] = line.n[1];
        let (_, hi) = geom::extent(&rest, m, line.d);
        if hi <= LINE_EPS {
            continue;
        }
        let (outside, inside) = geom::split(&rest, m, line.d);
        if geom::area(&outside) > geom::AREA_EPS {
            pieces.push(outside);
        }
        rest = inside;
    }
    pieces
}

/// Rounds of [`disjoint_welded`]: after the first, what is left is as wide as
/// a rounded corner.
const ROUNDS: usize = 6;

/// [`disjoint`] of `polygons` with their corners within `weld` made one,
/// which moves a face over its neighbour by as much. It is for a build whose
/// own weld is [`WELDED`]: a wider one moves the pieces' corners back over
/// what they were cut by, however often they are cut.
pub fn disjoint_welded(polygons: &[Polygon], weld: f32) -> Disjoint {
    let mut out = Disjoint { polygons: polygons.to_vec(), source: (0..polygons.len()).collect(), ..Disjoint::default() };
    let mut cut = BTreeSet::new();
    for round in 0..ROUNDS {
        let mut welder = Welder::new(if round == 0 { weld } else { WELDED });
        for p in out.polygons.iter_mut().flat_map(|p| &mut p.points).filter(|p| p.iter().all(|c| c.is_finite())) {
            let at = welder.add(*p);
            *p = welder.points[at as usize];
        }
        let next = disjoint(&out.polygons);
        let is_done = next.cut.is_empty() && next.covered.is_empty();
        cut.extend(next.cut.iter().map(|&i| out.source[i]));
        out.source = next.source.iter().map(|&i| out.source[i]).collect();
        out.polygons = next.polygons;
        if is_done {
            break;
        }
    }
    let left: BTreeSet<usize> = out.source.iter().copied().collect();
    out.covered = (0..polygons.len()).filter(|i| !left.contains(i)).collect();
    out.cut = cut.into_iter().filter(|i| left.contains(i)).collect();
    out
}

/// `polygons` with every overlap on one plane cut apart.
pub fn disjoint(polygons: &[Polygon]) -> Disjoint {
    disjoint_of(polygons, false)
}

/// The same, with every kept polygon asked about every other when `all`,
/// which the test holds the short way to.
pub(crate) fn disjoint_of(polygons: &[Polygon], all: bool) -> Disjoint {
    let shapes: Vec<Option<Shape>> = polygons.iter().map(Shape::of).collect();
    let mut order: Vec<usize> = (0..polygons.len())
        .filter(|&i| shapes[i].is_some())
        .collect();
    let area: Vec<f64> = shapes
        .iter()
        .map(|s| s.as_ref().map_or(0.0, Shape::area))
        .collect();
    order.sort_by(|&a, &b| area[b].total_cmp(&area[a]).then(a.cmp(&b)));

    // Per input: `None` untouched, else its surviving pieces.
    let mut pieces: Vec<Option<Vec<Vec<V3>>>> = vec![None; polygons.len()];
    let mut kept: Vec<Shape> = Vec::new();
    let mut near = Near::new(shapes.iter().flatten().map(Shape::span));
    for i in order {
        let Some(shape) = &shapes[i] else { continue };
        let mut frags = vec![shape.points.clone()];
        let mut touched = false;
        let by = if all { (0..kept.len() as u32).collect() } else { near.of(&shape.points) };
        for k in by.iter().map(|&k| &kept[k as usize]) {
            // Most kept polygons lie on another plane: no piece of this
            // input conflicts with one its first corner is off the plane of.
            if !facing(shape, k) || (geom::dot(k.n, shape.points[0]) - k.d).abs() > PLANAR {
                continue;
            }
            let mut next = Vec::new();
            for f in frags {
                let s = Shape {
                    points: f,
                    n: shape.n,
                    d: shape.d,
                    two_sided: shape.two_sided,
                };
                if conflict(&s, k) {
                    touched = true;
                    next.extend(cut(&s.points, k));
                } else {
                    next.push(s.points);
                }
            }
            frags = next;
            if frags.is_empty() {
                break;
            }
        }
        for f in &frags {
            near.add(f);
            kept.push(Shape {
                points: f.clone(),
                ..shape.clone()
            });
        }
        if touched {
            pieces[i] = Some(frags);
        }
    }

    let mut out = Disjoint::default();
    for (i, p) in polygons.iter().enumerate() {
        match &pieces[i] {
            None => {
                out.polygons.push(p.clone());
                out.source.push(i);
            }
            Some(frags) if frags.is_empty() => out.covered.push(i),
            Some(frags) => {
                out.cut.push(i);
                for f in frags {
                    out.polygons.push(Polygon {
                        points: f.iter().map(|q| q.map(|c| c as f32)).collect(),
                        ..p.clone()
                    });
                    out.source.push(i);
                }
            }
        }
    }
    out
}
