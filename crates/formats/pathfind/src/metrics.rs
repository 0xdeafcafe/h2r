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
    /// Instead of [`Self::max_samples`], at most this many samples in each
    /// [`TILE`] by [`TILE_RISE`] tile, taken at an even stride within it,
    /// so every space of a large map keeps enough to be measured.
    pub per_tile: Option<usize>,
}

impl Default for Options {
    fn default() -> Self {
        Self { bounds: None, max_samples: 4096, per_tile: None }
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
    /// The input polygon of each triangle.
    poly: Vec<u32>,
    cells: HashMap<(i32, i32), Vec<u32>>,
}

fn cell(v: f32) -> i32 {
    (v / CELL).floor() as i32
}

impl Grid {
    fn new(tris: Vec<Tri>, poly: Vec<u32>) -> Self {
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
        Self { tris, poly, cells }
    }

    /// Distance to the nearest hit along a unit direction, up to `limit`,
    /// and the input polygon hit.
    fn ray(&self, from: V3, dir: V3, limit: f32, stamp: &mut [u32], mark: u32) -> Option<(f32, u32)> {
        let mut best: Option<(f32, u32)> = None;
        let steps = (limit / (CELL * 0.25)).ceil() as usize;
        let mut last = None;
        for s in 0..=steps {
            let t = (s as f32 * CELL * 0.25).min(limit);
            if best.is_some_and(|b| t > b.0 + CELL) {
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
                    && best.is_none_or(|b| d < b.0)
                {
                    best = Some((d, self.poly[i as usize]));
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

/// Ground types a polygon can carry, by [`ground_of`] its material name.
pub const GROUNDS: [&str; 6] = ["unknown", "sand", "earth", "rock", "snow", "built"];

/// The ground type of a material or shader name, by keyword: index into
/// [`GROUNDS`].
pub fn ground_of(name: &str) -> u8 {
    let n = name.to_ascii_lowercase();
    let has = |words: &[&str]| words.iter().any(|w| n.contains(w));
    if has(&["sandstone"]) {
        3
    } else if has(&["sand", "beach", "dune"]) {
        1
    } else if has(&["snow", "ice", "frost"]) {
        4
    } else if has(&["grass", "moss", "dirt", "mud", "soil", "earth", "ground", "plant", "leaf", "organic", "bark", "tree", "root"]) {
        2
    } else if has(&["rock", "stone", "granite", "cliff", "boulder", "gravel", "cave", "sandstone"]) {
        3
    } else if has(&["metal", "steel", "concrete", "floor", "wall", "panel", "forerunner", "covenant", "human", "glass", "tile", "plate", "brick", "trim", "pipe", "grate", "wood"]) {
        5
    } else {
        0
    }
}

/// Measure a soup, sampling its floors. Polygons are fanned into
/// triangles; degenerate ones are skipped. Returns `None` when no floor has
/// standing room.
pub fn measure(polys: &[Vec<V3>], opts: &Options) -> Option<Profile> {
    let s = sample(polys, None, None, opts)?;
    Some(s.profile(&s.samples))
}

/// Measure a soup, sampling only `regions`: polygons lying on its floors,
/// such as a retail BSP's pathfinding sectors, so out-of-bounds ground
/// does not count.
pub fn measure_in(polys: &[Vec<V3>], regions: &[Vec<V3>], opts: &Options) -> Option<Profile> {
    let s = sample(polys, None, Some(regions), opts)?;
    Some(s.profile(&s.samples))
}

/// Tiles of this size across, and [`TILE_RISE`] tall, are the spaces
/// [`tiles`] measures one by one.
pub const TILE: f32 = 32.;
pub const TILE_RISE: f32 = 12.;
/// A tile needs this many samples to count as a space.
pub const TILE_SAMPLES: usize = 40;

/// The features of one space, each about 0..1, in this order. `ground.*`
/// are the shares of the samples on each of [`GROUNDS`].
pub const FEATURES: [&str; 16] = [
    "inside", "ceiling", "clearance", "sightline", "span", "flat", "drop", "step", "slope", "symmetry",
    "ground.unknown", "ground.sand", "ground.earth", "ground.rock", "ground.snow", "ground.built",
];

/// One space: a tile's own profile and its features.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    pub profile: Profile,
    pub features: Vec<f32>,
}

/// The spaces of a soup: its samples split into tiles [`TILE`] across and
/// [`TILE_RISE`] tall, each with [`TILE_SAMPLES`] or more measured on its
/// own. `labels` gives each polygon's ground type ([`GROUNDS`]); `regions`
/// bounds the samples as in [`measure_in`].
pub fn tiles(polys: &[Vec<V3>], labels: Option<&[u8]>, regions: Option<&[Vec<V3>]>, opts: &Options) -> Vec<Tile> {
    let Some(s) = sample(polys, labels, regions, opts) else { return Vec::new() };
    let mut groups: HashMap<(i32, i32, i32), Vec<Sample>> = HashMap::new();
    for x in &s.samples {
        let key = ((x.p[0] / TILE).floor() as i32, (x.p[1] / TILE).floor() as i32, (x.p[2] / TILE_RISE).floor() as i32);
        groups.entry(key).or_default().push(*x);
    }
    let mut keys: Vec<_> = groups.keys().copied().collect();
    keys.sort();
    keys.into_iter()
        .filter_map(|k| {
            let g = &groups[&k];
            (g.len() >= TILE_SAMPLES).then(|| Tile { profile: s.profile(g), features: features(g) })
        })
        .collect()
}

fn median(mut v: Vec<f32>) -> f32 {
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

fn features(g: &[Sample]) -> Vec<f32> {
    let n = g.len() as f32;
    let share = |f: &dyn Fn(&Sample) -> bool| g.iter().filter(|s| f(s)).count() as f32 / n;
    let mut out = vec![
        share(&|s| s.inside),
        g.iter().map(|s| s.ceiling.min(16.) / 16.).sum::<f32>() / n,
        median(g.iter().map(|s| s.clearance.min(32.) / 32.).collect()),
        median(g.iter().map(|s| s.sightline.min(32.) / 32.).collect()),
        median(g.iter().map(|s| s.span.min(48.) / 48.).collect()),
        share(&|s| s.relief < 0.5),
        share(&|s| s.relief > 6.),
        share(&|s| s.step < 6.),
        g.iter().map(|s| s.slope.min(45.) / 45.).sum::<f32>() / n,
        symmetry(g),
    ];
    out.extend((0..GROUNDS.len()).map(|k| share(&|s| usize::from(s.ground) == k)));
    out
}

/// How closely a space mirrors itself: the best, over a mirror across X,
/// a mirror across Y and a half turn about the samples' bounding box
/// centre, of the share of 2 wu floor cells whose image is floor within
/// 1 wu of the same height.
fn symmetry(g: &[Sample]) -> f32 {
    let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
    for s in g {
        for a in 0..2 {
            lo[a] = lo[a].min(s.p[a]);
            hi[a] = hi[a].max(s.p[a]);
        }
    }
    let size = |a: usize| (((hi[a] - lo[a]) / 2.).floor() as i32).max(0);
    let (w, h) = (size(0), size(1));
    let mut cells: HashMap<(i32, i32), f32> = HashMap::new();
    for s in g {
        let key = (((s.p[0] - lo[0]) / 2.).floor() as i32, ((s.p[1] - lo[1]) / 2.).floor() as i32);
        let z = cells.entry(key).or_insert(f32::NEG_INFINITY);
        *z = z.max(s.p[2]);
    }
    let score = |map: &dyn Fn(i32, i32) -> (i32, i32)| {
        let hits = cells
            .iter()
            .filter(|&(&(x, y), &z)| cells.get(&map(x, y)).is_some_and(|&m| (m - z).abs() <= 1.))
            .count();
        hits as f32 / cells.len().max(1) as f32
    };
    score(&|x, y| (w - x, y)).max(score(&|x, y| (x, h - y))).max(score(&|x, y| (w - x, h - y)))
}

/// One standing sample and its measures.
#[derive(Clone, Copy)]
struct Sample {
    p: V3,
    ceiling: f32,
    clearance: f32,
    sightline: f32,
    slope: f32,
    relief: f32,
    span: f32,
    step: f32,
    inside: bool,
    ground: u8,
}

struct Sampled {
    samples: Vec<Sample>,
    wall_area: f32,
    floor_area: f32,
}

impl Sampled {
    /// The histograms of `samples`, a subset of [`Self::samples`].
    fn profile(&self, samples: &[Sample]) -> Profile {
        let mut hist: Vec<Vec<f32>> = HISTOGRAMS.iter().map(|(_, e)| vec![0.; e.len() + 1]).collect();
        for s in samples {
            let values = [s.ceiling, s.clearance, s.sightline, s.slope, s.relief, s.span, s.step];
            let class = if s.inside { 1 } else { 2 };
            for (k, v) in values.into_iter().enumerate() {
                for base in [0, class * SAMPLE_MEASURES] {
                    let i = base + k;
                    hist[i][bin(HISTOGRAMS[i].1, v)] += 1.;
                }
            }
        }
        let inside = samples.iter().filter(|s| s.inside).count();
        let share = 3 * SAMPLE_MEASURES;
        hist[share][bin(HISTOGRAMS[share].1, inside as f32 / samples.len().max(1) as f32)] += 1.;
        hist[share + 1][bin(HISTOGRAMS[share + 1].1, self.wall_area / self.floor_area.max(1e-3))] += 1.;
        for h in &mut hist {
            let sum: f32 = h.iter().sum();
            if sum > 0. {
                h.iter_mut().for_each(|v| *v /= sum);
            }
        }
        Profile { samples: samples.len(), histograms: hist }
    }
}

fn sample(polys: &[Vec<V3>], labels: Option<&[u8]>, regions: Option<&[Vec<V3>]>, opts: &Options) -> Option<Sampled> {
    let mut tris = Vec::new();
    let mut source = Vec::new();
    let mut floors = Vec::new();
    let mut floor_area = 0f32;
    let mut wall_area = 0f32;
    for (pi, poly) in polys.iter().enumerate() {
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
            source.push(pi as u32);
        }
        if up >= FLOOR_COS {
            floor_area += area;
        }
    }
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
    // Floor lattice: points on an XY grid inside each sampled triangle,
    // plus its centroid when the lattice misses it, deduplicated by cell.
    let mut seen: HashMap<(i32, i32, i32), ()> = HashMap::new();
    let mut points: Vec<(V3, f32)> = Vec::new();
    let inside_bounds = |p: V3| {
        opts.bounds
            .is_none_or(|(lo, hi)| p[0] >= lo[0] && p[0] <= hi[0] && p[1] >= lo[1] && p[1] <= hi[1])
    };
    let key_of = |p: V3| ((p[0] / SPACING).round() as i32, (p[1] / SPACING).round() as i32, (p[2] / 0.5).round() as i32);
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
                    if inside_bounds(p) && seen.insert(key_of(p), ()).is_none() {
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
            if inside_bounds(p) && seen.insert(key_of(p), ()).is_none() {
                points.push((p, up));
            }
        }
    }
    let grid = Grid::new(tris, source);
    let mut stamp = vec![0u32; grid.tris.len()];
    let mut mark = 0u32;
    let mut cast = |from: V3, dir: V3, limit: f32| {
        mark += 1;
        grid.ray(from, dir, limit, &mut stamp, mark)
    };
    let points: Vec<(V3, f32)> = match opts.per_tile {
        Some(cap) => {
            let mut by_tile: HashMap<(i32, i32, i32), Vec<(V3, f32)>> = HashMap::new();
            for &(p, up) in &points {
                let key = ((p[0] / TILE).floor() as i32, (p[1] / TILE).floor() as i32, (p[2] / TILE_RISE).floor() as i32);
                by_tile.entry(key).or_default().push((p, up));
            }
            let mut keys: Vec<_> = by_tile.keys().copied().collect();
            keys.sort();
            keys.into_iter()
                .flat_map(|k| {
                    let v = &by_tile[&k];
                    let stride = v.len().div_ceil(cap.max(1)).max(1);
                    v.iter().step_by(stride).copied().collect::<Vec<_>>()
                })
                .collect()
        }
        None => points,
    };
    let stride = if opts.per_tile.is_some() { 1 } else { points.len().div_ceil(opts.max_samples.max(1)).max(1) };
    // (point, slope, ceiling, side hits, ground)
    let mut raw: Vec<(V3, f32, f32, [f32; DIRECTIONS], u8)> = Vec::new();
    for &(p, up) in points.iter().step_by(stride) {
        // The floor under the sample: a region sample with no collision floor
        // within reach stands in the void and does not count.
        let under = cast([p[0], p[1], p[2] + 0.3], [0., 0., -1.], 1.);
        if regions.is_some() && under.is_none() {
            continue;
        }
        let ceiling = cast([p[0], p[1], p[2] + 0.05], [0., 0., 1.], 1e3).map(|(d, _)| d + 0.05);
        if ceiling.is_some_and(|c| c < HEADROOM) {
            continue;
        }
        let eye = [p[0], p[1], p[2] + EYE];
        let sides: [f32; DIRECTIONS] = std::array::from_fn(|k| {
            let a = k as f32 * std::f32::consts::TAU / DIRECTIONS as f32;
            cast(eye, [a.cos(), a.sin(), 0.], HORIZON).map_or(f32::INFINITY, |(d, _)| d)
        });
        let ground = labels.zip(under).and_then(|(l, (_, poly))| l.get(poly as usize).copied()).unwrap_or(0);
        let slope = up.clamp(-1., 1.).acos().to_degrees();
        raw.push((p, slope, ceiling.unwrap_or(f32::INFINITY), sides, ground));
    }
    if raw.is_empty() {
        return None;
    }
    let cell_of = |p: V3| ((p[0] / RELIEF_RADIUS).floor() as i32, (p[1] / RELIEF_RADIUS).floor() as i32);
    let mut by_cell: HashMap<(i32, i32), Vec<f32>> = HashMap::new();
    for r in &raw {
        by_cell.entry(cell_of(r.0)).or_default().push(r.0[2]);
    }
    let samples = raw
        .iter()
        .map(|&(p, slope, ceiling, sides, ground)| {
            let (cx, cy) = cell_of(p);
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
            let z = p[2];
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
            let mut sorted = sides;
            sorted.sort_by(f32::total_cmp);
            // Span: the narrowest wall-to-wall width through the sample.
            let span = (0..DIRECTIONS / 2).map(|k| sides[k] + sides[k + DIRECTIONS / 2]).fold(f32::INFINITY, f32::min);
            Sample {
                p,
                ceiling,
                clearance: sorted[0],
                sightline: (sorted[DIRECTIONS / 2 - 1] + sorted[DIRECTIONS / 2]) * 0.5,
                slope,
                relief,
                span,
                step,
                inside: ceiling < INSIDE_CEILING && sides.iter().filter(|&&d| d < INSIDE_SIDE).count() >= INSIDE_SIDES,
                ground,
            }
        })
        .collect();
    Some(Sampled { samples, wall_area, floor_area })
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


/// Group feature vectors into `k` archetypes by k-means (k-means++ seeding
/// from `seed`, 50 rounds at most). Returns the centroids and each
/// vector's group. Deterministic for a given input and seed.
pub fn cluster(features: &[Vec<f32>], k: usize, seed: u64) -> (Vec<Vec<f32>>, Vec<usize>) {
    let n = features.len();
    if n == 0 || k == 0 {
        return (Vec::new(), Vec::new());
    }
    let k = k.min(n);
    let mut rng = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
    let mut next = || {
        rng = rng.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        (rng >> 33) as f64 / (1u64 << 31) as f64
    };
    let d2 = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(x, y)| (x - y) * (x - y)).sum::<f32>();
    let mut centroids = vec![features[(next() * n as f64) as usize % n].clone()];
    while centroids.len() < k {
        let weights: Vec<f32> = features.iter().map(|f| centroids.iter().map(|c| d2(f, c)).fold(f32::INFINITY, f32::min)).collect();
        let total: f32 = weights.iter().sum();
        let mut pick = next() as f32 * total;
        let mut chosen = n - 1;
        for (i, w) in weights.iter().enumerate() {
            if pick <= *w {
                chosen = i;
                break;
            }
            pick -= w;
        }
        centroids.push(features[chosen].clone());
    }
    let mut group = vec![0; n];
    for _ in 0..50 {
        let mut moved = false;
        for (i, f) in features.iter().enumerate() {
            let best = (0..k).min_by(|&a, &b| d2(f, &centroids[a]).total_cmp(&d2(f, &centroids[b]))).unwrap();
            moved |= best != group[i];
            group[i] = best;
        }
        for (c, centroid) in centroids.iter_mut().enumerate() {
            let members: Vec<&Vec<f32>> = features.iter().zip(&group).filter(|(_, g)| **g == c).map(|(f, _)| f).collect();
            if members.is_empty() {
                continue;
            }
            for (d, v) in centroid.iter_mut().enumerate() {
                *v = members.iter().map(|m| m[d]).sum::<f32>() / members.len() as f32;
            }
        }
        if !moved {
            break;
        }
    }
    (centroids, group)
}

#[cfg(test)]
#[path = "metrics_tests.rs"]
mod tests;
