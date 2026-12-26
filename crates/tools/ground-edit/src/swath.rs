//! The ground a path sweeps with a round brush, scanned row by row.
//!
//! A sample's place in a stroke is its distance to the path, not to the
//! nearest dab, so a stroke does not depend on how often the mouse was read.

/// A path and how far it reaches either side.
pub(crate) struct Swath {
    points: Vec<[f64; 2]>,
    reach: f64,
}

/// The point of a path nearest to a place.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Near {
    pub distance: f64,
    /// Distance from the line through the nearest segment, above 0 to the
    /// left of the way it runs. 0 for a path of one point.
    pub left: f64,
    pub segment: usize,
    /// How far along that segment, 0 to 1.
    pub along: f64,
}

/// Two distances closer than this are the same distance.
const SAME: f64 = 1e-9;

impl Swath {
    /// `points` holds at least one point.
    pub fn new(points: Vec<[f64; 2]>, reach: f64) -> Swath {
        Swath { points, reach }
    }

    /// A path of one point is one segment of no length.
    pub fn segments(&self) -> usize {
        (self.points.len() - 1).max(1)
    }

    fn segment(&self, i: usize) -> ([f64; 2], [f64; 2]) {
        (self.points[i], self.points[(i + 1).min(self.points.len() - 1)])
    }

    pub fn near(&self, p: [f64; 2]) -> Near {
        let mut best = Near { distance: f64::INFINITY, left: 0.0, segment: 0, along: 0.0 };
        for i in 0..self.segments() {
            let (a, b) = self.segment(i);
            let (ab, ap) = ([b[0] - a[0], b[1] - a[1]], [p[0] - a[0], p[1] - a[1]]);
            let len2 = ab[0] * ab[0] + ab[1] * ab[1];
            let along = if len2 > 0.0 { ((ap[0] * ab[0] + ap[1] * ab[1]) / len2).max(0.0).min(1.0) } else { 0.0 };
            let d = [ap[0] - ab[0] * along, ap[1] - ab[1] * along];
            let distance = (d[0] * d[0] + d[1] * d[1]).sqrt();
            let left = if len2 > 0.0 { (ab[0] * ap[1] - ab[1] * ap[0]) / len2.sqrt() } else { 0.0 };
            // Outside a bend two segments share the nearest point. The one
            // the place is squarest to says which side it is on.
            let closer = distance < best.distance - SAME;
            let squarer = distance <= best.distance + SAME && left.abs() > best.left.abs();
            if closer || squarer {
                best = Near { distance, left, segment: i, along };
            }
        }
        best
    }

    /// Calls `visit(c, r, place)` once for each point of a grid the segments
    /// from `first` on can reach, and for few that they cannot. Point `(c, r)`
    /// of the grid is at `origin + (c, r) * step`.
    pub fn scan(&self, first: usize, origin: [f64; 2], step: f64, size: [usize; 2], mut visit: impl FnMut(usize, usize, [f64; 2])) {
        // A hair wider, so rounding never drops a point the brush just reaches:
        // a stroke and a drag scan the same place from different segments.
        let reach = self.reach + 1e-6;
        let segments: Vec<_> = (first..self.segments()).map(|i| self.segment(i)).collect();
        let lo = segments.iter().map(|(a, b)| a[1].min(b[1])).fold(f64::INFINITY, f64::min) - reach;
        let hi = segments.iter().map(|(a, b)| a[1].max(b[1])).fold(f64::NEG_INFINITY, f64::max) + reach;
        let Some((r0, r1)) = steps(lo, hi, origin[1], step, size[1]) else { return };
        let mut spans: Vec<(usize, usize)> = Vec::new();
        for r in r0..=r1 {
            let y = origin[1] + r as f64 * step;
            spans.clear();
            for &(a, b) in &segments {
                // The part of the segment within reach of this row, and what
                // it can reach either side.
                let dy = b[1] - a[1];
                let (mut t0, mut t1) = (0.0f64, 1.0f64);
                if dy != 0.0 {
                    let (u, v) = ((y - reach - a[1]) / dy, (y + reach - a[1]) / dy);
                    t0 = t0.max(u.min(v));
                    t1 = t1.min(u.max(v));
                } else if (a[1] - y).abs() > reach {
                    continue;
                }
                if t0 > t1 {
                    continue;
                }
                let (x0, x1) = (a[0] + (b[0] - a[0]) * t0, a[0] + (b[0] - a[0]) * t1);
                spans.extend(steps(x0.min(x1) - reach, x0.max(x1) + reach, origin[0], step, size[0]));
            }
            spans.sort_unstable();
            let mut next = 0;
            for &(c0, c1) in &spans {
                for c in c0.max(next)..=c1 {
                    visit(c, r, [origin[0] + c as f64 * step, y]);
                }
                next = next.max(c1 + 1);
            }
        }
    }
}

/// The first and last of `n` points at `origin + k * step` in `lo..=hi`.
pub(crate) fn steps(lo: f64, hi: f64, origin: f64, step: f64, n: usize) -> Option<(usize, usize)> {
    let first = ((lo - origin) / step).ceil().max(0.0);
    let last = ((hi - origin) / step).floor().min(n as f64 - 1.0);
    (first <= last).then_some((first as usize, last as usize))
}
