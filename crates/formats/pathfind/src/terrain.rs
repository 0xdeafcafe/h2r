//! Retail ground as heightfields, and the statistics of the scenery placed
//! on it: `h2 playspace terrain` samples a level's walkable natural ground
//! in 64 wu windows at 0.5 wu, and Incursion's retail-ground places are
//! built from those windows and placed by these statistics
//! (docs/apps/studio-director/retail-ground.md). Nothing here reads a map:
//! the caller hands in polygons.

use crate::geom::{V3, contains_xy, newell};
use std::collections::HashMap;

/// A window's side, wu.
pub const WINDOW: f32 = 64.;
/// Sample spacing, wu.
pub const STEP: f32 = 0.5;
/// Samples a side: `WINDOW / STEP + 1`.
pub const N: usize = 129;
/// A surface counts as floor when its normal is at least this close to up.
pub const FLOOR_NZ: f32 = crate::metrics::FLOOR_COS;
/// A floor sample is covered when a visible surface lies above it between
/// these heights.
pub const COVER: [f32; 2] = [0.7, 16.];
/// Binning cell for the polygon lookup, wu.
const BIN: f32 = 4.;

/// A planar polygon with its plane and XY bounds.
struct Poly {
    ring: Vec<V3>,
    /// `n . p = d`, n normalised.
    n: V3,
    d: f32,
    lo: [f32; 2],
    hi: [f32; 2],
    label: u8,
}

impl Poly {
    fn new(ring: &[V3], label: u8) -> Option<Self> {
        let n = newell(ring);
        let len = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        if len < 1e-6 || ring.len() < 3 {
            return None;
        }
        let n = [n[0] / len, n[1] / len, n[2] / len];
        let d = n[0] * ring[0][0] + n[1] * ring[0][1] + n[2] * ring[0][2];
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for p in ring {
            for a in 0..2 {
                lo[a] = lo[a].min(p[a]);
                hi[a] = hi[a].max(p[a]);
            }
        }
        Some(Self { ring: ring.to_vec(), n, d, lo, hi, label })
    }

    /// The plane's height over `(x, y)` when the polygon covers it.
    fn z_at(&self, x: f32, y: f32) -> Option<f32> {
        if self.n[2].abs() < 1e-3 || x < self.lo[0] || x > self.hi[0] || y < self.lo[1] || y > self.hi[1] {
            return None;
        }
        contains_xy(&self.ring, x, y).then(|| (self.d - self.n[0] * x - self.n[1] * y) / self.n[2])
    }
}

/// Polygons binned by XY.
struct Bins {
    polys: Vec<Poly>,
    origin: [f32; 2],
    size: [usize; 2],
    cells: Vec<Vec<u32>>,
}

impl Bins {
    fn new(polys: Vec<Poly>) -> Self {
        let mut lo = [f32::INFINITY; 2];
        let mut hi = [f32::NEG_INFINITY; 2];
        for p in &polys {
            for a in 0..2 {
                lo[a] = lo[a].min(p.lo[a]);
                hi[a] = hi[a].max(p.hi[a]);
            }
        }
        if polys.is_empty() {
            lo = [0.; 2];
            hi = [0.; 2];
        }
        let size = [((hi[0] - lo[0]) / BIN) as usize + 1, ((hi[1] - lo[1]) / BIN) as usize + 1];
        let mut cells = vec![Vec::new(); size[0] * size[1]];
        for (k, p) in polys.iter().enumerate() {
            let (i0, j0) = (((p.lo[0] - lo[0]) / BIN) as usize, ((p.lo[1] - lo[1]) / BIN) as usize);
            let (i1, j1) = (((p.hi[0] - lo[0]) / BIN) as usize, ((p.hi[1] - lo[1]) / BIN) as usize);
            for j in j0..=j1.min(size[1] - 1) {
                for i in i0..=i1.min(size[0] - 1) {
                    cells[j * size[0] + i].push(k as u32);
                }
            }
        }
        Self { polys, origin: lo, size, cells }
    }

    fn at(&self, x: f32, y: f32) -> impl Iterator<Item = &Poly> {
        let (fx, fy) = ((x - self.origin[0]) / BIN, (y - self.origin[1]) / BIN);
        let inside = fx >= 0. && fy >= 0. && (fx as usize) < self.size[0] && (fy as usize) < self.size[1];
        let list: &[u32] = if inside { &self.cells[fy as usize * self.size[0] + fx as usize] } else { &[] };
        list.iter().map(|&k| &self.polys[k as usize])
    }
}

/// Samples a level's ground: its floors (the surfaces anyone stands on,
/// each with a ground label, an index into `metrics::GROUNDS`) and its
/// visible solids (everything seen, for cliff tops and for cover).
pub struct Sampler {
    floors: Bins,
    solids: Bins,
}

/// One window of sampled ground, `N` by `N` samples, row-major from the
/// window's south-west corner.
#[derive(Clone, Debug, PartialEq)]
pub struct Window {
    /// World XY of sample `(0, 0)`.
    pub origin: [f32; 2],
    /// The top floor's height at each sample; NaN where no floor is found.
    pub heights: Vec<f32>,
    /// The top visible surface facing up at each sample, floor or not
    /// (cliff tops, rock faces); NaN where nothing is found.
    pub tops: Vec<f32>,
    /// The top floor's ground label, 0 at holes.
    pub ground: Vec<u8>,
    /// Share of samples with a floor.
    pub fill: f32,
    /// Share of floor samples covered from above.
    pub inside: f32,
}

impl Sampler {
    /// `floors` with their labels, and every visible surface.
    pub fn new(floors: &[(Vec<V3>, u8)], solids: &[Vec<V3>]) -> Self {
        let f: Vec<Poly> = floors.iter().filter_map(|(r, l)| Poly::new(r, *l)).filter(|p| p.n[2] >= FLOOR_NZ).collect();
        let s: Vec<Poly> = solids.iter().filter_map(|r| Poly::new(r, 0)).filter(|p| p.n[2].abs() > 0.05).collect();
        Self { floors: Bins::new(f), solids: Bins::new(s) }
    }

    /// The highest floor over `(x, y)` and its label.
    pub fn floor_at(&self, x: f32, y: f32) -> Option<(f32, u8)> {
        self.floors.at(x, y).filter_map(|p| p.z_at(x, y).map(|z| (z, p.label))).max_by(|a, b| a.0.total_cmp(&b.0))
    }

    /// The highest up-facing visible surface over `(x, y)`.
    pub fn top_at(&self, x: f32, y: f32) -> Option<f32> {
        self.solids.at(x, y).filter(|p| p.n[2] > 0.05).filter_map(|p| p.z_at(x, y)).max_by(f32::total_cmp)
    }

    /// A visible surface lies over `(x, y, z)` within [`COVER`].
    pub fn covered(&self, x: f32, y: f32, z: f32) -> bool {
        self.solids.at(x, y).filter_map(|p| p.z_at(x, y)).any(|h| h > z + COVER[0] && h < z + COVER[1])
    }

    /// The XY bounds of the floors.
    pub fn bounds(&self) -> ([f32; 2], [f32; 2]) {
        let b = &self.floors;
        (b.origin, [b.origin[0] + b.size[0] as f32 * BIN, b.origin[1] + b.size[1] as f32 * BIN])
    }

    /// The window whose south-west sample is at `origin`.
    pub fn window(&self, origin: [f32; 2]) -> Window {
        let mut heights = vec![f32::NAN; N * N];
        let mut tops = vec![f32::NAN; N * N];
        let mut ground = vec![0u8; N * N];
        let (mut filled, mut covered) = (0usize, 0usize);
        for r in 0..N {
            for c in 0..N {
                let (x, y) = (origin[0] + c as f32 * STEP, origin[1] + r as f32 * STEP);
                let k = r * N + c;
                if let Some((z, label)) = self.floor_at(x, y) {
                    heights[k] = z;
                    ground[k] = label;
                    filled += 1;
                    // Cover is checked on a 1 wu lattice: it only feeds a share.
                    if r % 2 == 0 && c % 2 == 0 && self.covered(x, y, z) {
                        covered += 1;
                    }
                }
                tops[k] = self.top_at(x, y).unwrap_or(f32::NAN);
            }
        }
        let lattice = (0..N).step_by(2).flat_map(|r| (0..N).step_by(2).map(move |c| r * N + c)).filter(|&k| !heights[k].is_nan()).count();
        Window {
            origin,
            heights,
            tops,
            ground,
            fill: filled as f32 / (N * N) as f32,
            inside: covered as f32 / lattice.max(1) as f32,
        }
    }

    /// Every window on a `stride` lattice over the floors with at least
    /// `min_fill` of its samples on floor and at most `max_inside` of them
    /// covered. A 4 wu probe skips the empty ones first.
    pub fn windows(&self, stride: f32, min_fill: f32, max_inside: f32) -> Vec<Window> {
        let (lo, hi) = self.bounds();
        let snap = |v: f32| (v / stride).floor() * stride;
        let mut out = Vec::new();
        let mut oy = snap(lo[1]);
        while oy < hi[1] {
            let mut ox = snap(lo[0]);
            while ox < hi[0] {
                let probe = (0..16).flat_map(|j| (0..16).map(move |i| (i, j))).filter(|&(i, j)| self.floor_at(ox + i as f32 * 4. + 2., oy + j as f32 * 4. + 2.).is_some()).count();
                if probe as f32 / 256. >= min_fill * 0.75 {
                    let w = self.window([ox, oy]);
                    if w.fill >= min_fill && w.inside <= max_inside {
                        out.push(w);
                    }
                }
                ox += stride;
            }
            oy += stride;
        }
        out
    }
}

impl Window {
    /// Height at sample `(c, r)`, NaN at holes.
    pub fn at(&self, c: usize, r: usize) -> f32 {
        self.heights[r * N + c]
    }

    /// Bilinear floor height at window-local `(x, y)`, from the samples
    /// that have one; `None` when none of the four does.
    pub fn sample(&self, x: f32, y: f32) -> Option<f32> {
        let fx = (x / STEP).clamp(0., (N - 1) as f32);
        let fy = (y / STEP).clamp(0., (N - 1) as f32);
        let (c0, r0) = ((fx as usize).min(N - 2), (fy as usize).min(N - 2));
        let (tx, ty) = (fx - c0 as f32, fy - r0 as f32);
        let (mut s, mut w) = (0., 0.);
        for (c, r, k) in [(c0, r0, (1. - tx) * (1. - ty)), (c0 + 1, r0, tx * (1. - ty)), (c0, r0 + 1, (1. - tx) * ty), (c0 + 1, r0 + 1, tx * ty)] {
            let z = self.at(c, r);
            if !z.is_nan() {
                s += z * k;
                w += k;
            }
        }
        (w > 1e-6).then(|| s / w)
    }

    /// Floor angle from level at window-local `(x, y)`, degrees, from the
    /// samples one step either side.
    pub fn slope(&self, x: f32, y: f32) -> Option<f32> {
        let (a, b) = (self.sample(x - STEP, y)?, self.sample(x + STEP, y)?);
        let (c, d) = (self.sample(x, y - STEP)?, self.sample(x, y + STEP)?);
        let (gx, gy) = ((b - a) / (2. * STEP), (d - c) / (2. * STEP));
        Some(gx.hypot(gy).atan().to_degrees())
    }

    /// Distance of every sample to the nearest hole (positive, on floor) or
    /// to the nearest floor (negative, in a hole), wu, by a two-pass
    /// chamfer. Edges of the window don't count as holes.
    pub fn edge_distance(&self) -> Vec<f32> {
        let far = WINDOW * 2.;
        let solid: Vec<bool> = self.heights.iter().map(|z| !z.is_nan()).collect();
        let pass = |target: bool| {
            let mut d: Vec<f32> = solid.iter().map(|&s| if s == target { far } else { 0. }).collect();
            let diag = STEP * std::f32::consts::SQRT_2;
            for r in 0..N {
                for c in 0..N {
                    let k = r * N + c;
                    let mut v = d[k];
                    if c > 0 {
                        v = v.min(d[k - 1] + STEP);
                    }
                    if r > 0 {
                        v = v.min(d[k - N] + STEP);
                        if c > 0 {
                            v = v.min(d[k - N - 1] + diag);
                        }
                        if c + 1 < N {
                            v = v.min(d[k - N + 1] + diag);
                        }
                    }
                    d[k] = v;
                }
            }
            for r in (0..N).rev() {
                for c in (0..N).rev() {
                    let k = r * N + c;
                    let mut v = d[k];
                    if c + 1 < N {
                        v = v.min(d[k + 1] + STEP);
                    }
                    if r + 1 < N {
                        v = v.min(d[k + N] + STEP);
                        if c + 1 < N {
                            v = v.min(d[k + N + 1] + diag);
                        }
                        if c > 0 {
                            v = v.min(d[k + N - 1] + diag);
                        }
                    }
                    d[k] = v;
                }
            }
            d
        };
        let to_hole = pass(true);
        let to_floor = pass(false);
        solid.iter().enumerate().map(|(k, &s)| if s { to_hole[k] } else { -to_floor[k] }).collect()
    }

    /// Highest minus lowest floor sample, wu; 0 for an empty window.
    pub fn relief(&self) -> f32 {
        let (lo, hi) = self.heights.iter().filter(|z| !z.is_nan()).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &z| (a.min(z), b.max(z)));
        if lo.is_finite() { hi - lo } else { 0. }
    }
}

/// Scenery classes, by tag name.
pub const CLASSES: [&str; 6] = ["tree", "boulder", "rock", "shard", "bush", "other"];

/// The class of a scenery tag, an index into [`CLASSES`]. Trees, boulders,
/// rocks and bushes come only from `objects\nature\` and from instanced
/// geometry (`instance:<name>`); a shard is a statue
/// shard anywhere; the rest (props, cinematics, markers) is other.
pub fn class_of(tag: &str) -> usize {
    let t = tag.to_ascii_lowercase().replace('/', "\\");
    let leaf = t.rsplit('\\').next().unwrap_or(&t);
    let words: Vec<&str> = leaf.split(['_', ' ', '-', ':']).collect();
    let word = |list: &[&str]| words.iter().any(|w| list.iter().any(|l| w.trim_end_matches(char::is_numeric) == *l));
    let folder = |list: &[&str]| list.iter().any(|f| t.contains(&format!("\\{f}\\")));
    if word(&["shard", "statue", "monolith"]) {
        return 3;
    }
    if !t.contains("\\nature\\") && !t.starts_with("instance:") {
        return 5;
    }
    if word(&["bush", "shrub", "fern", "swordfern", "plant", "plants", "grass", "flower", "flowers"]) || folder(&["bush", "plants"]) {
        4
    } else if folder(&["trees"]) || word(&["tree", "redcedar", "redalder", "palm", "palmtree", "cedar", "alder", "pine", "trunk", "stump", "log"]) {
        0
    } else if word(&["boulder", "boulders"]) || folder(&["boulders"]) {
        1
    } else if word(&["rock", "rocks", "pebble", "pebbles", "cliff", "outcrop", "seastack"]) || folder(&["rocks"]) {
        2
    } else {
        5
    }
}

/// One scenery placement on a window, as `h2 playspace terrain` records it.
#[derive(Clone, Debug, PartialEq)]
pub struct Placement {
    pub tag: String,
    pub class: usize,
    /// Window-local XY.
    pub at: [f32; 2],
    /// World position, for deduplicating across overlapping windows.
    pub world: [f32; 3],
    /// Height over the floor under it; `None` over a hole.
    pub dz: Option<f32>,
    pub yaw: f32,
    pub scale: f32,
    /// Floor angle under it, degrees.
    pub slope: Option<f32>,
    /// [`Window::edge_distance`] at its sample.
    pub edge: f32,
    /// Floor height under it as a share of the window's floor range, 0 at
    /// the lowest sample, 1 at the highest.
    pub height: Option<f32>,
}

/// The placements of a window: those within it, measured on it.
/// `scenery` is `(tag, world position, yaw, scale)`.
pub fn placements(w: &Window, scenery: &[(String, V3, f32, f32)]) -> Vec<Placement> {
    let edge = w.edge_distance();
    let (lo, hi) = w.heights.iter().filter(|z| !z.is_nan()).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &z| (a.min(z), b.max(z)));
    scenery
        .iter()
        .filter_map(|(tag, p, yaw, scale)| {
            let at = [p[0] - w.origin[0], p[1] - w.origin[1]];
            if at[0] < 0. || at[1] < 0. || at[0] > WINDOW || at[1] > WINDOW {
                return None;
            }
            let floor = w.sample(at[0], at[1]);
            let k = ((at[1] / STEP).round() as usize).min(N - 1) * N + ((at[0] / STEP).round() as usize).min(N - 1);
            Some(Placement {
                tag: tag.clone(),
                class: class_of(tag),
                at,
                world: *p,
                dz: floor.map(|f| p[2] - f),
                yaw: *yaw,
                scale: if *scale > 0. { *scale } else { 1. },
                slope: w.slope(at[0], at[1]),
                edge: edge[k],
                height: floor.map(|f| if hi > lo { (f - lo) / (hi - lo) } else { 0.5 }),
            })
        })
        .collect()
}

/// The name a tag counts under: an instanced geometry placement's name
/// less its trailing number (`instance:boulder_giant_b_03` counts as
/// `instance:boulder_giant_b`); a scenery tag as it is.
pub fn tag_key(tag: &str) -> String {
    match tag.strip_prefix("instance:") {
        Some(n) => format!("instance:{}", n.trim_end_matches(|c: char| c.is_ascii_digit() || c == '_')),
        None => tag.to_owned(),
    }
}

/// Slope bins, degrees: the preference histograms' edges.
pub const SLOPE_EDGES: [f32; 3] = [5., 15., 30.];
/// Height bins, share of a window's floor range.
pub const HEIGHT_EDGES: [f32; 3] = [0.25, 0.5, 0.75];

fn bin(edges: &[f32], v: f32) -> usize {
    edges.iter().position(|&e| v < e).unwrap_or(edges.len())
}

fn quantiles(mut v: Vec<f32>) -> [f32; 3] {
    if v.is_empty() {
        return [0.; 3];
    }
    v.sort_by(f32::total_cmp);
    let q = |p: f32| v[((v.len() - 1) as f32 * p).round() as usize];
    [q(0.1), q(0.5), q(0.9)]
}

/// One class's placement statistics within a style family.
#[derive(Clone, Debug, PartialEq)]
pub struct ClassStats {
    pub class: usize,
    pub count: usize,
    /// Placements per 1000 wu² of floor.
    pub density: f32,
    /// Share of the family's windows holding at least one.
    pub windows_with: f32,
    /// Placements per 1000 wu² of floor within those windows.
    pub local_density: f32,
    /// Placements per 1000 wu² of floor of each window holding the class:
    /// 10th, 50th, 90th percentile. Retail scenery bunches into few windows,
    /// so a place dressed like a dressed retail window draws from these.
    pub window_density: [f32; 3],
    /// Nearest neighbour of the same class, wu: 10th, 50th, 90th percentile.
    pub nearest: [f32; 3],
    /// Clark-Evans ratio: mean nearest-neighbour distance over what a
    /// random scatter at the same density gives. Under 1 clusters, over 1
    /// spreads out.
    pub clustering: f32,
    /// Share of placements in each slope bin over the share of floor in it.
    pub slope_preference: [f32; 4],
    /// The same over the height bins.
    pub height_preference: [f32; 4],
    /// [`Window::edge_distance`]: percentiles. Negative is off the floor.
    pub edge: [f32; 3],
    /// Share standing on floor (positive edge distance).
    pub on_floor: f32,
    /// Height over the floor: percentiles.
    pub dz: [f32; 3],
    pub scale: [f32; 3],
    /// The tags drawn on, most first, with their share and the levels
    /// they come from.
    pub tags: Vec<(String, f32, Vec<String>)>,
}

/// A style family's ground and scenery statistics.
#[derive(Clone, Debug, PartialEq)]
pub struct FamilyStats {
    pub family: String,
    pub maps: Vec<String>,
    pub windows: usize,
    /// Distinct floor area, wu².
    pub floor_area: f32,
    /// Window relief (`Window::relief`): lowest, percentiles, highest.
    pub relief: [f32; 5],
    /// Share of floor in each slope bin.
    pub slope_share: [f32; 4],
    pub classes: Vec<ClassStats>,
}

/// The statistics of one family from its levels' windows and placements:
/// `(map, window, placements)`. Overlapping windows count each floor sample
/// and each placement once.
pub fn family_stats(family: &str, windows: &[(String, Window, Vec<Placement>)]) -> FamilyStats {
    let mut maps: Vec<String> = Vec::new();
    let mut floor: HashMap<(usize, i64, i64), (usize, usize)> = HashMap::new();
    let map_index = |m: &str, maps: &mut Vec<String>| match maps.iter().position(|x| x == m) {
        Some(i) => i,
        None => {
            maps.push(m.to_owned());
            maps.len() - 1
        }
    };
    let mut reliefs = Vec::new();
    for (m, w, _) in windows {
        let mi = map_index(m, &mut maps);
        reliefs.push(w.relief());
        let (lo, hi) = w.heights.iter().filter(|z| !z.is_nan()).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &z| (a.min(z), b.max(z)));
        for r in 0..N {
            for c in 0..N {
                let z = w.at(c, r);
                if z.is_nan() {
                    continue;
                }
                let (x, y) = (w.origin[0] + c as f32 * STEP, w.origin[1] + r as f32 * STEP);
                let key = (mi, (x / STEP).round() as i64, (y / STEP).round() as i64);
                floor.entry(key).or_insert_with(|| {
                    let s = w.slope(c as f32 * STEP, r as f32 * STEP).unwrap_or(0.);
                    let h = if hi > lo { (z - lo) / (hi - lo) } else { 0.5 };
                    (bin(&SLOPE_EDGES, s), bin(&HEIGHT_EDGES, h))
                });
            }
        }
    }
    let cell = STEP * STEP;
    let floor_area = floor.len() as f32 * cell;
    let mut slope_share = [0f32; 4];
    let mut height_share = [0f32; 4];
    for (s, h) in floor.values() {
        slope_share[*s] += 1.;
        height_share[*h] += 1.;
    }
    let total = floor.len().max(1) as f32;
    slope_share.iter_mut().chain(height_share.iter_mut()).for_each(|v| *v /= total);

    // Placements, once each.
    let mut seen: HashMap<(usize, String, [i64; 3]), Placement> = HashMap::new();
    let mut by_map: Vec<(usize, Placement)> = Vec::new();
    for (m, _, ps) in windows {
        let mi = maps.iter().position(|x| x == m).unwrap_or(0);
        for p in ps {
            let key = (mi, p.tag.clone(), p.world.map(|v| (v * 10.).round() as i64));
            if seen.contains_key(&key) {
                continue;
            }
            seen.insert(key, p.clone());
            by_map.push((mi, p.clone()));
        }
    }
    let mut classes = Vec::new();
    for class in 0..CLASSES.len() {
        let own: Vec<&(usize, Placement)> = by_map.iter().filter(|(_, p)| p.class == class).collect();
        if own.is_empty() {
            continue;
        }
        let density = own.len() as f32 / floor_area.max(1.) * 1000.;
        let (mut with, mut with_count, mut with_floor) = (0usize, 0usize, 0usize);
        let mut per_window = Vec::new();
        for (_, w, ps) in windows {
            let n = ps.iter().filter(|p| p.class == class).count();
            if n > 0 {
                with += 1;
                with_count += n;
                let floor = w.heights.iter().filter(|z| !z.is_nan()).count();
                with_floor += floor;
                per_window.push(n as f32 / (floor as f32 * cell).max(1.) * 1000.);
            }
        }
        let mut nn = Vec::new();
        for (a, (mi, p)) in own.iter().enumerate() {
            let d = own
                .iter()
                .enumerate()
                .filter(|(b, (mj, _))| *b != a && mj == mi)
                .map(|(_, (_, q))| (q.world[0] - p.world[0]).hypot(q.world[1] - p.world[1]))
                .filter(|d| *d > 1e-3)
                .fold(f32::INFINITY, f32::min);
            if d.is_finite() {
                nn.push(d);
            }
        }
        let mean_nn = if nn.is_empty() { 0. } else { nn.iter().sum::<f32>() / nn.len() as f32 };
        // A random scatter's mean nearest neighbour: 0.5 / sqrt(per wu²).
        let random = 0.5 / (density / 1000.).max(1e-9).sqrt();
        let mut slope_pref = [0f32; 4];
        let mut height_pref = [0f32; 4];
        let (mut sn, mut hn) = (0f32, 0f32);
        for (_, p) in &own {
            if let Some(s) = p.slope {
                slope_pref[bin(&SLOPE_EDGES, s)] += 1.;
                sn += 1.;
            }
            if let Some(h) = p.height {
                height_pref[bin(&HEIGHT_EDGES, h)] += 1.;
                hn += 1.;
            }
        }
        for b in 0..4 {
            slope_pref[b] = if slope_share[b] > 0. && sn > 0. { slope_pref[b] / sn / slope_share[b] } else { 0. };
            height_pref[b] = if height_share[b] > 0. && hn > 0. { height_pref[b] / hn / height_share[b] } else { 0. };
        }
        let mut tags: Vec<(String, f32, Vec<String>)> = Vec::new();
        for (mi, p) in &own {
            let key = tag_key(&p.tag);
            match tags.iter_mut().find(|t| t.0 == key) {
                Some(t) => {
                    t.1 += 1.;
                    if !t.2.contains(&maps[*mi]) {
                        t.2.push(maps[*mi].clone());
                    }
                }
                None => tags.push((key, 1., vec![maps[*mi].clone()])),
            }
        }
        tags.iter_mut().for_each(|t| t.1 /= own.len() as f32);
        tags.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
        classes.push(ClassStats {
            class,
            count: own.len(),
            density,
            windows_with: with as f32 / windows.len().max(1) as f32,
            local_density: with_count as f32 / (with_floor as f32 * cell).max(1.) * 1000.,
            window_density: quantiles(per_window),
            nearest: quantiles(nn),
            clustering: if random > 0. { mean_nn / random } else { 0. },
            slope_preference: slope_pref,
            height_preference: height_pref,
            edge: quantiles(own.iter().map(|(_, p)| p.edge).collect()),
            on_floor: own.iter().filter(|(_, p)| p.edge > 0.).count() as f32 / own.len() as f32,
            dz: quantiles(own.iter().filter_map(|(_, p)| p.dz).collect()),
            scale: quantiles(own.iter().map(|(_, p)| p.scale).collect()),
            tags,
        });
    }
    let q = quantiles(reliefs.clone());
    let lo = reliefs.iter().copied().fold(f32::INFINITY, f32::min);
    let hi = reliefs.iter().copied().fold(f32::NEG_INFINITY, f32::max);
    FamilyStats {
        family: family.to_owned(),
        maps,
        windows: windows.len(),
        floor_area,
        relief: if reliefs.is_empty() { [0.; 5] } else { [lo, q[0], q[1], q[2], hi] },
        slope_share,
        classes,
    }
}

/// Rounds to three decimals for the JSON files.
fn r3(v: f32) -> serde_json::Value {
    serde_json::json!(((v as f64) * 1000.).round() / 1000.)
}

/// Tags kept per class in the JSON, most used first.
pub const TOP_TAGS: usize = 12;

/// A family's statistics as JSON: plain numbers and tag names, no
/// coordinates.
pub fn family_json(s: &FamilyStats) -> serde_json::Value {
    use serde_json::json;
    let arr = |v: &[f32]| v.iter().map(|x| r3(*x)).collect::<Vec<_>>();
    json!({
        "family": s.family,
        "maps": s.maps,
        "windows": s.windows,
        "floor_area": r3(s.floor_area),
        "relief": arr(&s.relief),
        "slope_edges": SLOPE_EDGES,
        "height_edges": HEIGHT_EDGES,
        "slope_share": arr(&s.slope_share),
        "classes": s.classes.iter().map(|c| json!({
            "class": CLASSES[c.class],
            "count": c.count,
            "density": r3(c.density),
            "windows_with": r3(c.windows_with),
            "local_density": r3(c.local_density),
            "window_density": arr(&c.window_density),
            "nearest": arr(&c.nearest),
            "clustering": r3(c.clustering),
            "slope_preference": arr(&c.slope_preference),
            "height_preference": arr(&c.height_preference),
            "edge": arr(&c.edge),
            "on_floor": r3(c.on_floor),
            "dz": arr(&c.dz),
            "scale": arr(&c.scale),
            "tags": c.tags.iter().take(TOP_TAGS).map(|(t, s, m)| json!({"tag": t, "share": r3(*s), "maps": m})).collect::<Vec<_>>(),
        })).collect::<Vec<_>>(),
    })
}

/// A window as one JSON line's fields: heights and tops to 0.01 wu, holes
/// as null.
pub fn window_json(w: &Window) -> serde_json::Value {
    use serde_json::json;
    let cm = |v: &[f32]| v.iter().map(|z| if z.is_nan() { serde_json::Value::Null } else { json!(((*z as f64) * 100.).round() / 100.) }).collect::<Vec<_>>();
    json!({
        "origin": w.origin,
        "size": WINDOW,
        "step": STEP,
        "n": N,
        "fill": r3(w.fill),
        "inside": r3(w.inside),
        "relief": r3(w.relief()),
        "heights": cm(&w.heights),
        "tops": cm(&w.tops),
        "ground": w.ground,
    })
}

/// A placement as JSON.
pub fn placement_json(p: &Placement) -> serde_json::Value {
    use serde_json::json;
    let opt = |v: Option<f32>| v.map_or(serde_json::Value::Null, r3);
    json!({
        "tag": p.tag,
        "class": CLASSES[p.class],
        "at": [r3(p.at[0]), r3(p.at[1])],
        "world": p.world.map(r3),
        "dz": opt(p.dz),
        "yaw": r3(p.yaw),
        "scale": r3(p.scale),
        "slope": opt(p.slope),
        "edge": r3(p.edge),
        "height": opt(p.height),
    })
}

/// A window back from [`window_json`].
pub fn window_from_json(v: &serde_json::Value) -> Option<Window> {
    let read = |k: &str| -> Option<Vec<f32>> { v[k].as_array().map(|a| a.iter().map(|x| x.as_f64().map_or(f32::NAN, |f| f as f32)).collect()) };
    let heights = read("heights")?;
    let tops = read("tops")?;
    let ground: Vec<u8> = v["ground"].as_array()?.iter().map(|x| x.as_u64().unwrap_or(0) as u8).collect();
    if heights.len() != N * N || tops.len() != N * N || ground.len() != N * N {
        return None;
    }
    let o = v["origin"].as_array()?;
    Some(Window {
        origin: [o.first()?.as_f64()? as f32, o.get(1)?.as_f64()? as f32],
        heights,
        tops,
        ground,
        fill: v["fill"].as_f64().unwrap_or(0.) as f32,
        inside: v["inside"].as_f64().unwrap_or(0.) as f32,
    })
}

/// A placement back from [`placement_json`].
pub fn placement_from_json(v: &serde_json::Value) -> Option<Placement> {
    let f = |x: &serde_json::Value| x.as_f64().map(|v| v as f32);
    let tag = v["tag"].as_str()?.to_owned();
    Some(Placement {
        class: class_of(&tag),
        tag,
        at: [f(&v["at"][0])?, f(&v["at"][1])?],
        world: [f(&v["world"][0])?, f(&v["world"][1])?, f(&v["world"][2])?],
        dz: f(&v["dz"]),
        yaw: f(&v["yaw"]).unwrap_or(0.),
        scale: f(&v["scale"]).unwrap_or(1.),
        slope: f(&v["slope"]),
        edge: f(&v["edge"]).unwrap_or(0.),
        height: f(&v["height"]),
    })
}

#[cfg(test)]
#[path = "terrain_tests.rs"]
mod tests;
