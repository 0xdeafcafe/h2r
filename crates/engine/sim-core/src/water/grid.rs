//! Candidate triangles for repeated queries on a loaded, immutable sheet.
//! Only the broad phase lives here. Wave displacements, the nearest height
//! and each of the four normal taps use the same query as the full walk.

use super::{Corner, WaveSurface};

const INNER: usize = 8;
const SIDE: usize = INNER + 2; // one more bin on each side for points beyond the sheet
type Axis = [f32; SIDE + 1];
type Triangle = [u32; 3];

pub(super) const EDGE: f32 = -1e-5;

pub(super) fn barycentric(c: [&Corner; 3], x: f32, y: f32) -> Option<[f32; 2]> {
    let (a, b, d) = (c[0].position, c[1].position, c[2].position);
    let det = (b[1] - d[1]) * (a[0] - d[0]) + (d[0] - b[0]) * (a[1] - d[1]);
    if det.abs() < 1e-12 {
        return None;
    }
    let l0 = ((b[1] - d[1]) * (x - d[0]) + (d[0] - b[0]) * (y - d[1])) / det;
    let l1 = ((d[1] - a[1]) * (x - d[0]) + (a[0] - d[0]) * (y - d[1])) / det;
    Some([l0, l1])
}

// A vertex bounding box is too tight. The narrow phase accepts weights
// slightly below zero. Each of l0 and l1 is monotonic in each coordinate
// (the denominator is constant), so their extrema lie at cell corners.
// The two minima need not coincide, but give a safe upper bound for l2.
// Any non-finite arithmetic leaves the original test in charge.
fn overlaps(c: [&Corner; 3], xs: &[f32], ys: &[f32]) -> bool {
    let mut lo = [f32::INFINITY; 2];
    let mut hi = [f32::NEG_INFINITY; 2];
    for &x in xs {
        for &y in ys {
            let Some(w) = barycentric(c, x, y) else { return false };
            for i in 0..2 {
                if !w[i].is_finite() {
                    return true;
                }
                lo[i] = lo[i].min(w[i]);
                hi[i] = hi[i].max(w[i]);
            }
        }
    }
    hi[0] >= EDGE && hi[1] >= EDGE && 1.0 - lo[0] - lo[1] >= EDGE
}

fn axis(s: &WaveSurface, dim: usize) -> Option<Axis> {
    let extent = f32::MAX.sqrt();
    let mut lo = extent;
    let mut hi = -extent;
    for c in &s.corners {
        let v = c.position[dim];
        if !(-extent..=extent).contains(&v) {
            return None;
        }
        lo = lo.min(v);
        hi = hi.max(v);
    }
    if lo >= hi {
        return None;
    }
    let mut cuts = [0.0; SIDE + 1];
    cuts[0] = -extent;
    for i in 0..=INNER {
        cuts[i + 1] = (lo + (hi - lo) * (i as f32 / INNER as f32)).clamp(lo, hi);
    }
    cuts[SIDE] = extent;
    Some(cuts)
}

pub(super) struct Grid {
    x: Axis,
    y: Axis,
    cells: Vec<Vec<Triangle>>,
}

impl Grid {
    pub(super) fn new(s: &WaveSurface) -> Option<Self> {
        // A tiny look or a stack of overlapping sheets is cheaper to walk.
        if s.triangles.len() < INNER * INNER {
            return None;
        }
        let x = axis(s, 0)?;
        let y = axis(s, 1)?;
        let mut cells = Vec::with_capacity(SIDE * SIDE);
        let mut budget = s.triangles.len().saturating_mul(SIDE * 2);
        for ys in y.windows(2) {
            for xs in x.windows(2) {
                let mut cell = Vec::new();
                for &t in &s.triangles {
                    if overlaps(t.map(|k| &s.corners[k as usize]), xs, ys) {
                        budget = budget.checked_sub(1)?;
                        cell.push(t); // source order breaks ties at a shared edge
                    }
                }
                cells.push(cell);
            }
        }
        Some(Self { x, y, cells })
    }

    pub(super) fn candidates(&self, x: f32, y: f32) -> Option<&[Triangle]> {
        fn bin(a: &Axis, v: f32) -> Option<usize> {
            (a[0]..=a[SIDE]).contains(&v).then(|| a[1..SIDE].partition_point(|&cut| cut < v))
        }
        Some(&self.cells[bin(&self.y, y)? * SIDE + bin(&self.x, x)?])
    }
}
