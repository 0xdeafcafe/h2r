//! Play-space metrics over a polygon soup: the same measurements on a
//! retail structure BSP's collision and on a generated Incursion place, so
//! the generator can be tuned against Halo 2's own spaces. The soup is any
//! set of planar polygons in world units, Z up. Nothing here keeps
//! coordinates: a [`Profile`] holds only normalised histograms.
//! Design: docs/formats/pathfind/play-space-metrics.md.

use crate::geom::{V3, cross, dot, newell, sub};
use std::collections::HashMap;

/// Floors are surfaces whose normal is within this cosine of straight up
/// (45 degrees).
pub const FLOOR_COS: f32 = std::f32::consts::FRAC_1_SQRT_2;
/// Spacing of the floor sample lattice.
pub const SPACING: f32 = 1.5;
/// Eye height of the side rays above a sample.
pub const EYE: f32 = 0.6;
/// A sample needs this much headroom to count as standing room.
pub const HEADROOM: f32 = 0.7;
/// Side rays stop here.
pub const HORIZON: f32 = 32.;
/// Neighbourhood radius for local relief.
pub const RELIEF_RADIUS: f32 = 8.;
/// Floor heights closer than this belong to one tier.
pub const TIER_GAP: f32 = 1.;
/// Directions of the side rays.
const DIRECTIONS: usize = 8;
/// Ray grid cell size.
const CELL: f32 = 4.;

/// A sample is inside when its ceiling is within [`INSIDE_CEILING`] and at
/// least this many of its side rays hit within [`INSIDE_SIDE`].
const INSIDE_SIDES: usize = 5;
const INSIDE_CEILING: f32 = 16.;
const INSIDE_SIDE: f32 = 16.;

/// The per-sample measures, in the order each class repeats them.
const SAMPLE_MEASURES: usize = 7;

/// Histogram names and their bin edges. A value falls into the first bin
/// whose edge is above it; past the last edge is the final bin. The seven
/// per-sample measures come for every sample, then for inside samples
/// only, then for outside samples only; an empty class stays all zero.
pub const HISTOGRAMS: [(&str, &[f32]); 23] = [
    ("ceiling", CEILING),
    ("clearance", CLEARANCE),
    ("sightline", SIGHTLINE),
    ("slope", SLOPE),
    ("relief", RELIEF),
    ("span", SPAN),
    ("step", STEP),
    ("inside.ceiling", CEILING),
    ("inside.clearance", CLEARANCE),
    ("inside.sightline", SIGHTLINE),
    ("inside.slope", SLOPE),
    ("inside.relief", RELIEF),
    ("inside.span", SPAN),
    ("inside.step", STEP),
    ("outside.ceiling", CEILING),
    ("outside.clearance", CLEARANCE),
    ("outside.sightline", SIGHTLINE),
    ("outside.slope", SLOPE),
    ("outside.relief", RELIEF),
    ("outside.span", SPAN),
    ("outside.step", STEP),
    ("inside_share", &[0.05, 0.15, 0.3, 0.5]),
    ("wall", &[0.25, 0.5, 1., 2.]),
];
const CEILING: &[f32] = &[3., 8., 16.];
const CLEARANCE: &[f32] = &[2., 4., 8., 16.];
const SIGHTLINE: &[f32] = &[4., 8., 16., 32.];
const SLOPE: &[f32] = &[5., 15., 30.];
const RELIEF: &[f32] = &[0.5, 1.5, 3., 6.];
const SPAN: &[f32] = &[3., 6., 12., 24.];
const STEP: &[f32] = &[1.5, 3., 6., 12.];

/// What [`measure`] found.
#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    /// Standing samples measured.
    pub samples: usize,
    /// One normalised histogram per [`HISTOGRAMS`] entry, in that order.
    pub histograms: Vec<Vec<f32>>,
}

/// Options for [`measure`].
#[derive(Clone, Copy, Debug)]
pub struct Options {
    /// Only floors whose sample lies inside this XY box count.
    pub bounds: Option<([f32; 2], [f32; 2])>,
    /// At most this many samples, taken at an even stride.
    pub max_samples: usize,
}

impl Default for Options {
    fn default() -> Self {
        Self { bounds: None, max_samples: 4096 }
    }
}

#[derive(Clone, Copy)]
struct Tri {
    a: V3,
    e1: V3,
    e2: V3,
}

struct Grid {
    tris: Vec<Tri>,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

fn cell(v: f32) -> i32 {
    (v / CELL).floor() as i32
}

impl Grid {
    fn new(tris: Vec<Tri>) -> Self {
        let mut cells: HashMap<(i32, i32), Vec<u32>> = HashMap::new();
        for (i, t) in tris.iter().enumerate() {
            let b = add(t.a, t.e1);
            let c = add(t.a, t.e2);
            let (x0, x1) = (t.a[0].min(b[0]).min(c[0]), t.a[0].max(b[0]).max(c[0]));
            let (y0, y1) = (t.a[1].min(b[1]).min(c[1]), t.a[1].max(b[1]).max(c[1]));
            for cx in cell(x0)..=cell(x1) {
                for cy in cell(y0)..=cell(y1) {
                    cells.entry((cx, cy)).or_default().push(i as u32);
                }
            }
        }
        Self { tris, cells }
    }

    /// Distance to the nearest hit along a unit direction, up to `limit`.
    fn ray(&self, from: V3, dir: V3, limit: f32, stamp: &mut Vec<u32>, mark: u32) -> Option<f32> {
        let mut best: Option<f32> = None;
        let steps = (limit / (CELL * 0.25)).ceil() as usize;
        let mut last = None;
        for s in 0..=steps {
            let t = (s as f32 * CELL * 0.25).min(limit);
            if best.is_some_and(|b| t > b + CELL) {
                break;
            }
            let key = (cell(from[0] + dir[0] * t), cell(from[1] + dir[1] * t));
            if last == Some(key) {
                continue;
            }
            last = Some(key);
            let Some(list) = self.cells.get(&key) else { continue };
            for &i in list {
                if stamp[i as usize] == mark {
                    continue;
                }
                stamp[i as usize] = mark;
                if let Some(d) = hit(&self.tris[i as usize], from, dir)
                    && d <= limit
                    && best.is_none_or(|b| d < b)
                {
                    best = Some(d);
                }
            }
        }
        best
    }
}

fn add(a: V3, b: V3) -> V3 {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}

/// Two-sided Möller–Trumbore; distances under a millimetre are ignored.
fn hit(t: &Tri, from: V3, dir: V3) -> Option<f32> {
    let p = cross(dir, t.e2);
    let det = dot(t.e1, p);
    if det.abs() < 1e-9 {
        return None;
    }
    let inv = 1. / det;
    let s = sub(from, t.a);
    let u = dot(s, p) * inv;
    if !(0. ..=1.).contains(&u) {
        return None;
    }
    let q = cross(s, t.e1);
    let v = dot(dir, q) * inv;
    if v < 0. || u + v > 1. {
        return None;
    }
    let d = dot(t.e2, q) * inv;
    (d > 1e-3).then_some(d)
}

fn bin(edges: &[f32], v: f32) -> usize {
    edges.iter().position(|&e| v < e).unwrap_or(edges.len())
}

/// Measure a soup, sampling its floors. Polygons are fanned into
/// triangles; degenerate ones are skipped. Returns `None` when no floor has
/// standing room.
pub fn measure(polys: &[Vec<V3>], opts: &Options) -> Option<Profile> {
    measure_on(polys, None, opts)
}

/// Measure a soup, sampling only `regions`: polygons lying on its floors,
/// such as a retail BSP's pathfinding sectors, so out-of-bounds ground
/// does not count.
pub fn measure_in(polys: &[Vec<V3>], regions: &[Vec<V3>], opts: &Options) -> Option<Profile> {
    measure_on(polys, Some(regions), opts)
}

fn measure_on(polys: &[Vec<V3>], regions: Option<&[Vec<V3>]>, opts: &Options) -> Option<Profile> {
    let mut tris = Vec::new();
    let mut floors = Vec::new();
    let mut floor_area = 0f32;
    let mut wall_area = 0f32;
    for poly in polys {
        if poly.len() < 3 {
            continue;
        }
        let n = newell(poly);
        let len = dot(n, n).sqrt();
        if len < 1e-6 {
            continue;
        }
        let up = n[2] / len;
        let area = len * 0.5;
        if up.abs() < 0.3 {
            wall_area += area;
        }
        for k in 1..poly.len() - 1 {
            let t = Tri { a: poly[0], e1: sub(poly[k], poly[0]), e2: sub(poly[k + 1], poly[0]) };
            if up >= FLOOR_COS {
                floors.push((tris.len(), up));
            }
            tris.push(t);
        }
        if up >= FLOOR_COS {
            floor_area += area;
        }
    }
    // Floor lattice: points on an XY grid inside each floor triangle, plus
    // its centroid when the lattice misses it, deduplicated by grid cell.
    let mut seen: HashMap<(i32, i32, i32), ()> = HashMap::new();
    let mut points: Vec<(V3, f32)> = Vec::new();
    let inside = |p: V3| {
        opts.bounds
            .is_none_or(|(lo, hi)| p[0] >= lo[0] && p[0] <= hi[0] && p[1] >= lo[1] && p[1] <= hi[1])
    };
    let mut sample_tris: Vec<(Tri, f32)> = floors.iter().map(|&(i, up)| (tris[i], up)).collect();
    if let Some(regions) = regions {
        sample_tris.clear();
        for poly in regions.iter().filter(|p| p.len() >= 3) {
            let n = newell(poly);
            let len = dot(n, n).sqrt();
            if len < 1e-6 {
                continue;
            }
            for k in 1..poly.len() - 1 {
                let t = Tri { a: poly[0], e1: sub(poly[k], poly[0]), e2: sub(poly[k + 1], poly[0]) };
                sample_tris.push((t, (n[2] / len).abs()));
            }
        }
    }
    for &(t, up) in &sample_tris {
        let b = add(t.a, t.e1);
        let c = add(t.a, t.e2);
        let (x0, x1) = (t.a[0].min(b[0]).min(c[0]), t.a[0].max(b[0]).max(c[0]));
        let (y0, y1) = (t.a[1].min(b[1]).min(c[1]), t.a[1].max(b[1]).max(c[1]));
        let mut found = false;
        let mut gx = (x0 / SPACING).ceil() * SPACING;
        while gx <= x1 {
            let mut gy = (y0 / SPACING).ceil() * SPACING;
            while gy <= y1 {
                if let Some(d) = hit(&t, [gx, gy, 1e4], [0., 0., -1.]) {
                    let p = [gx, gy, 1e4 - d];
                    found = true;
                    let key = ((gx / SPACING).round() as i32, (gy / SPACING).round() as i32, (p[2] / 0.5).round() as i32);
                    if inside(p) && seen.insert(key, ()).is_none() {
                        points.push((p, up));
                    }
                }
                gy += SPACING;
            }
            gx += SPACING;
        }
        let area = dot(cross(t.e1, t.e2), cross(t.e1, t.e2)).sqrt() * 0.5;
        if !found && area >= 0.5 {
            let p = [(t.a[0] + b[0] + c[0]) / 3., (t.a[1] + b[1] + c[1]) / 3., (t.a[2] + b[2] + c[2]) / 3.];
            let key = ((p[0] / SPACING).round() as i32, (p[1] / SPACING).round() as i32, (p[2] / 0.5).round() as i32);
            if inside(p) && seen.insert(key, ()).is_none() {
                points.push((p, up));
            }
        }
    }
    let grid = Grid::new(tris);
    let mut stamp = vec![0u32; grid.tris.len()];
    let mut mark = 0u32;
    let mut cast = |from: V3, dir: V3, limit: f32| {
        mark += 1;
        grid.ray(from, dir, limit, &mut stamp, mark)
    };
    let stride = points.len().div_ceil(opts.max_samples.max(1)).max(1);
    struct Sample {
        p: V3,
        up: f32,
        ceiling: Option<f32>,
        /// Side hits in ray order (direction k at k × 45°).
        sides: [f32; DIRECTIONS],
    }
    let mut kept: Vec<Sample> = Vec::new();
    for &(p, up) in points.iter().step_by(stride) {
        let ceiling = cast([p[0], p[1], p[2] + 0.05], [0., 0., 1.], 1e3).map(|d| d + 0.05);
        if ceiling.is_some_and(|c| c < HEADROOM) {
            continue;
        }
        let eye = [p[0], p[1], p[2] + EYE];
        let sides: [f32; DIRECTIONS] = std::array::from_fn(|k| {
            let a = k as f32 * std::f32::consts::TAU / DIRECTIONS as f32;
            cast(eye, [a.cos(), a.sin(), 0.], HORIZON).unwrap_or(f32::INFINITY)
        });
        kept.push(Sample { p, up, ceiling, sides });
    }
    if kept.is_empty() {
        return None;
    }
    let mut hist: Vec<Vec<f32>> = HISTOGRAMS.iter().map(|(_, e)| vec![0.; e.len() + 1]).collect();
    let cell_of = |p: V3| ((p[0] / RELIEF_RADIUS).floor() as i32, (p[1] / RELIEF_RADIUS).floor() as i32);
    let mut by_cell: HashMap<(i32, i32), Vec<f32>> = HashMap::new();
    for s in &kept {
        by_cell.entry(cell_of(s.p)).or_default().push(s.p[2]);
    }
    let mut inside_n = 0usize;
    for s in &kept {
        let (cx, cy) = cell_of(s.p);
        let mut near: Vec<f32> = (-1..=1)
            .flat_map(|dx| (-1..=1).map(move |dy| (cx + dx, cy + dy)))
            .filter_map(|c| by_cell.get(&c))
            .flatten()
            .copied()
            .collect();
        near.sort_by(f32::total_cmp);
        let relief = near.last().unwrap() - near.first().unwrap();
        // Step: the rise or drop to the nearest other floor tier nearby,
        // tiers being runs of heights with no gap over TIER_GAP.
        let z = s.p[2];
        let mut step = f32::INFINITY;
        let (mut lo, mut hi) = (z, z);
        for &h in near.iter().rev().filter(|&&h| h < z) {
            if lo - h > TIER_GAP {
                step = step.min(z - h);
                break;
            }
            lo = h;
        }
        for &h in near.iter().filter(|&&h| h > z) {
            if h - hi > TIER_GAP {
                step = step.min(h - z);
                break;
            }
            hi = h;
        }
        let mut sorted = s.sides;
        sorted.sort_by(f32::total_cmp);
        let clearance = sorted[0];
        let sightline = (sorted[DIRECTIONS / 2 - 1] + sorted[DIRECTIONS / 2]) * 0.5;
        // Span: the narrowest wall-to-wall width through the sample.
        let span = (0..DIRECTIONS / 2).map(|k| s.sides[k] + s.sides[k + DIRECTIONS / 2]).fold(f32::INFINITY, f32::min);
        let ceiling = s.ceiling.unwrap_or(f32::INFINITY);
        let inside = ceiling < INSIDE_CEILING && s.sides.iter().filter(|&&d| d < INSIDE_SIDE).count() >= INSIDE_SIDES;
        inside_n += usize::from(inside);
        let values = [ceiling, clearance, sightline, s.up.clamp(-1., 1.).acos().to_degrees(), relief, span, step];
        let class = if inside { 1 } else { 2 };
        for (k, v) in values.into_iter().enumerate() {
            for base in [0, class * SAMPLE_MEASURES] {
                let i = base + k;
                hist[i][bin(HISTOGRAMS[i].1, v)] += 1.;
            }
        }
    }
    let share = 3 * SAMPLE_MEASURES;
    hist[share][bin(HISTOGRAMS[share].1, inside_n as f32 / kept.len() as f32)] += 1.;
    hist[share + 1][bin(HISTOGRAMS[share + 1].1, wall_area / floor_area.max(1e-3))] += 1.;
    for h in &mut hist {
        let sum: f32 = h.iter().sum();
        if sum > 0. {
            h.iter_mut().for_each(|v| *v /= sum);
        }
    }
    Some(Profile { samples: kept.len(), histograms: hist })
}

/// Mean earth mover's distance between two profiles' histograms, each in
/// units of whole bins scaled to 0..=1. Zero means identical.
pub fn distance(a: &Profile, b: &Profile) -> f32 {
    let per = per_histogram(a, b);
    per.iter().sum::<f32>() / per.len() as f32
}

/// The earth mover's distance of each histogram, in [`HISTOGRAMS`] order.
pub fn per_histogram(a: &Profile, b: &Profile) -> Vec<f32> {
    a.histograms
        .iter()
        .zip(&b.histograms)
        .map(|(x, y)| {
            // An empty class on one side only is as far apart as can be.
            match (x.iter().sum::<f32>() > 0., y.iter().sum::<f32>() > 0.) {
                (false, false) => return 0.,
                (true, false) | (false, true) => return 1.,
                _ => {}
            }
            let (mut cx, mut cy, mut d) = (0f32, 0f32, 0f32);
            for (u, v) in x.iter().zip(y) {
                cx += u;
                cy += v;
                d += (cx - cy).abs();
            }
            d / (x.len() - 1).max(1) as f32
        })
        .collect()
}

/// The mean of several profiles, each weighted equally; a histogram
/// empty in some profiles is the mean of the others.
pub fn mean(profiles: &[Profile]) -> Option<Profile> {
    let first = profiles.first()?;
    let mut histograms = first.histograms.clone();
    for p in &profiles[1..] {
        for (h, o) in histograms.iter_mut().zip(&p.histograms) {
            h.iter_mut().zip(o).for_each(|(a, b)| *a += b);
        }
    }
    for h in &mut histograms {
        let sum: f32 = h.iter().sum();
        if sum > 0. {
            h.iter_mut().for_each(|v| *v /= sum);
        }
    }
    Some(Profile { samples: profiles.iter().map(|p| p.samples).sum(), histograms })
}

#[cfg(test)]
#[path = "metrics_tests.rs"]
mod tests;
