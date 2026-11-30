//! Polygon triangulation by ear clipping.

use crate::math::{self, Vec3};

/// The sine of the turn below which a corner counts as on the line of its
/// neighbours.
const COLLINEAR: f32 = 1e-5;

/// Splits a polygon (its corners in winding order) into `n - 2` triangles
/// of corner indices, each wound like the polygon.
///
/// Ear clipping in the plane that drops the normal's largest axis, so
/// concave polygons come out right. A corner whose turn is under
/// [`COLLINEAR`] is not clipped, so a corner a split left on an edge
/// gives no flat triangle. A polygon with no ear left (degenerate, or
/// self-intersecting) has its remainder fanned.
pub fn triangulate(points: &[Vec3]) -> Vec<[usize; 3]> {
    let n = points.len();
    if n < 3 {
        return Vec::new();
    }
    if n == 3 {
        return vec![[0, 1, 2]];
    }
    let normal = math::newell(points);
    let axis = (0..3)
        .max_by(|&a, &b| normal[a].abs().total_cmp(&normal[b].abs()))
        .unwrap_or(2);
    let (u, v) = match axis {
        0 => (1, 2),
        1 => (2, 0),
        _ => (0, 1),
    };
    let flat: Vec<[f32; 2]> = points.iter().map(|p| [p[u], p[v]]).collect();
    // The projection keeps a counter-clockwise polygon counter-clockwise
    // when the dropped axis's normal component is positive.
    let sign = if normal[axis] >= 0.0 { 1.0 } else { -1.0 };
    let cross = |a: usize, b: usize, c: usize| -> f32 {
        let (pa, pb, pc) = (flat[a], flat[b], flat[c]);
        ((pb[0] - pa[0]) * (pc[1] - pa[1]) - (pb[1] - pa[1]) * (pc[0] - pa[0])) * sign
    };

    let len = |a: usize, b: usize| (flat[b][0] - flat[a][0]).hypot(flat[b][1] - flat[a][1]);

    let mut idx: Vec<usize> = (0..n).collect();
    let mut out = Vec::with_capacity(n - 2);
    while idx.len() > 3 {
        let m = idx.len();
        let mut clipped = false;
        for i in 0..m {
            let (a, b, c) = (idx[(i + m - 1) % m], idx[i], idx[(i + 1) % m]);
            // A corner on the line of its neighbours, to rounding (a split
            // edge's midpoint), is no ear: clipping it would leave a
            // triangle flat in the projection, edge-on to the polygon.
            if cross(a, b, c) <= COLLINEAR * len(a, b) * len(b, c) {
                continue;
            }
            // A corner inside the ear or on its edges, to the same
            // rounding, blocks it: clipping past a corner on the ear's
            // closing edge would leave that corner and its neighbours flat.
            let inside = |x: usize, y: usize, p: usize| cross(x, y, p) >= -COLLINEAR * len(x, y) * len(y, p);
            let blocked = idx
                .iter()
                .any(|&p| p != a && p != b && p != c && inside(a, b, p) && inside(b, c, p) && inside(c, a, p));
            if blocked {
                continue;
            }
            out.push([a, b, c]);
            idx.remove(i);
            clipped = true;
            break;
        }
        if !clipped {
            for k in 1..idx.len() - 1 {
                out.push([idx[0], idx[k], idx[k + 1]]);
            }
            return out;
        }
    }
    out.push([idx[0], idx[1], idx[2]]);
    out
}

#[cfg(test)]
mod tests {
    use super::triangulate;

    fn area(points: &[[f32; 3]], t: [usize; 3]) -> f32 {
        let (a, b, c) = (points[t[0]], points[t[1]], points[t[2]]);
        ((b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])) * 0.5
    }

    #[test]
    fn concave_l_shape_has_only_positive_triangles() {
        let l = [
            [0.0, 0.0, 0.0],
            [2.0, 0.0, 0.0],
            [2.0, 1.0, 0.0],
            [1.0, 1.0, 0.0],
            [1.0, 2.0, 0.0],
            [0.0, 2.0, 0.0],
        ];
        let tris = triangulate(&l);
        assert_eq!(tris.len(), 4);
        let total: f32 = tris.iter().map(|&t| area(&l, t)).sum();
        assert!((total - 3.0).abs() < 1e-5, "area {total}");
        for &t in &tris {
            assert!(area(&l, t) > 0.0, "{t:?} is wound backwards or flat");
        }
    }

    #[test]
    fn clockwise_polygon_keeps_its_winding() {
        let square = [[0.0, 0.0, 0.0], [0.0, 1.0, 0.0], [1.0, 1.0, 0.0], [1.0, 0.0, 0.0]];
        for t in triangulate(&square) {
            assert!(area(&square, t) < 0.0);
        }
    }

    #[test]
    fn collinear_corners_still_give_n_minus_two() {
        // A quad with a vertex inserted on two sides, as a loop cut leaves it.
        let hex = [
            [0.0, 0.0, 0.0],
            [0.5, 0.0, 0.0],
            [1.0, 0.0, 0.0],
            [1.0, 1.0, 0.0],
            [0.5, 1.0, 0.0],
            [0.0, 1.0, 0.0],
        ];
        assert_eq!(triangulate(&hex).len(), 4);
    }

    #[test]
    fn a_corner_left_on_an_edge_gives_no_flat_triangle() {
        // A quad-fan piece whose middle corner a split left on the line of
        // its neighbours, then lifted off it by a sculpt (as
        // `level_rebuild`'s bump makes them): rounding puts it a hair to
        // either side, and neither the tip nor the closing edge may make a
        // triangle flat in the plan.
        let (p, q) = ([1.6666667f32, 1.6666667], [2.309524f32, 1.3095239]);
        for t in [0.5f32, 0.25, 0.75] {
            let m = [p[0] + (q[0] - p[0]) * t, p[1] + (q[1] - p[1]) * t];
            let quad = [[2.1190479, 1.6190476, 0.41], [p[0], p[1], 0.38], [m[0], m[1], 0.36], [q[0], q[1], 0.25]];
            let tris = triangulate(&quad);
            assert_eq!(tris.len(), 2);
            for t in tris {
                assert!(area(&quad, t).abs() > 1e-4, "{t:?} is flat in the plan");
            }
        }
    }
}
