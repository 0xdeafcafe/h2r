//! Procedural Incursion regions: a fixed vector of [`Controls`] in, a
//! 64 by 64 wu block of terrain and hulls with a walkable route across it
//! out, measured the same way as Halo 2's own spaces so the controls can be
//! fitted to each retail archetype (`fit`).
//! Design: docs/apps/studio-director/incursion-regions.md.

use std::sync::OnceLock;

use crate::director::site::{self, Hull, Instance};
use crate::director::templates;
use crate::director::terrain::{CELLS, Patch, SAMPLES, SIZE, Z_UNITS};
use forge_shapes::noise::{Stream, fbm};
use pathfind::metrics::{self, FLOOR_COS, Options, Tile};

pub mod fit;
pub mod mlp;
pub mod retail_disc;
pub mod retail_field;
pub mod retail_ground;
#[cfg(test)]
mod tests;

/// Patches a side.
pub const PATCHES: usize = 2;
/// The region's side in wu.
pub const WIDTH: f32 = SIZE * PATCHES as f32;
/// Height samples a side, 0.5 wu apart.
const S: usize = CELLS * PATCHES + 1;
const STEP: f32 = SIZE / CELLS as f32;
/// Reach cells a side, 1 wu each (two samples).
const GRID: usize = (S - 1) / 2;
/// The route enters at `(0, MID)` and leaves at `(WIDTH, MID)`.
pub const MID: f32 = WIDTH / 2.;
/// Steepest grade the route keeps, rise over run.
const ROUTE_GRADE: f32 = 0.6;
/// Half width of the flat route bed and the bank beyond it, wu.
const ROUTE_HALF: f32 = 1.75;
const BANK: f32 = 1.5;
/// A door's gap in a wall, wu.
const DOOR: f32 = 2.5;
/// Headroom a reach cell needs under a roof, wu.
const HEADROOM: f32 = 1.6;
/// Wall and roof thickness, wu.
const WALL: f32 = 0.4;
const ROOF: f32 = 0.5;
/// Grade and half width of a ramp cut to unreached ground.
const RAMP_GRADE: f32 = 0.6;
const RAMP_HALF: f32 = 1.3;

/// The controls, each in 0..1, in [`Controls`] order.
///
/// | Control | 0 | 1 |
/// |---|---|---|
/// | `tiers` | one tier | six tiers |
/// | `rise` | 0.5 wu a tier | 10 wu a tier |
/// | `plateau` | rolling ground up to 10 wu | flat tier tops |
/// | `sharpness` | 16 wu ramp between tiers | 0.3 wu cliff |
/// | `roughness` | smooth | 3 wu of 4 wu bumps |
/// | `enclosure` | no walled cells | every cell walled (doors kept) |
/// | `roof` | no roofs | every cell roofed |
/// | `span` | 4 wu cells (corridors) | one 64 wu cell (a field) |
/// | `symmetry` | free noise and route | noise mirrored within each 32 wu space |
/// | `cave` | no tunnel | 80% of the route tunnelled, walled cells of rock |
/// | `clutter` | no cover | about 110 cover blocks |
/// | `layout` | tiers step along the route | tiers step across it (valley or ridge) |
/// | `ceiling` | roofs 2.5 wu up | 12 wu up |
/// | `aspect` | square cells | cells 4 times longer along the route |
/// | `level` | walled cells keep the ground | walled cells of built wall have level floors |
/// | `bounds` | open sides | 24 wu walls along both sides the route runs between |
pub const CONTROLS: [&str; 16] = [
    "tiers", "rise", "plateau", "sharpness", "roughness", "enclosure", "roof", "span", "symmetry", "cave", "clutter",
    "layout", "ceiling", "aspect", "level", "bounds",
];
pub const TIERS: usize = 0;
pub const RISE: usize = 1;
pub const PLATEAU: usize = 2;
pub const SHARPNESS: usize = 3;
pub const ROUGHNESS: usize = 4;
pub const ENCLOSURE: usize = 5;
pub const ROOF_SHARE: usize = 6;
pub const SPAN: usize = 7;
pub const SYMMETRY: usize = 8;
pub const CAVE: usize = 9;
pub const CLUTTER: usize = 10;
pub const LAYOUT: usize = 11;
pub const CEILING: usize = 12;
pub const ASPECT: usize = 13;
pub const LEVEL: usize = 14;
pub const BOUNDS: usize = 15;

/// A region's controls, see [`CONTROLS`]. Values outside 0..1 are clamped.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Controls(pub [f32; CONTROLS.len()]);

impl Default for Controls {
    fn default() -> Self {
        Self([0.5; CONTROLS.len()])
    }
}

impl Controls {
    pub fn get(&self, k: usize) -> f32 {
        self.0[k].clamp(0., 1.)
    }

    pub fn with(mut self, k: usize, v: f32) -> Self {
        self.0[k] = v;
        self
    }
}

/// The controls in world terms.
struct Params {
    tiers: usize,
    rise: f32,
    rolling: f32,
    transition: f32,
    rough: f32,
    enclosure: f32,
    roof: f32,
    cells: [usize; 2],
    sym: f32,
    cave: f32,
    clutter: f32,
    layout: f32,
    ceiling: f32,
    level: f32,
    bounds: f32,
}

impl Params {
    fn of(c: &Controls) -> Self {
        let lerp = |a: f32, b: f32, t: f32| a + (b - a) * t;
        let size = 4. * 16f32.powf(c.get(SPAN));
        let ky = ((WIDTH / size).round() as usize).clamp(1, 16);
        let kx = ((ky as f32 / (1. + 3. * c.get(ASPECT))).round() as usize).max(1);
        Self {
            tiers: 1 + (c.get(TIERS) * 5.).round() as usize,
            rise: lerp(0.5, 10., c.get(RISE)),
            rolling: (1. - c.get(PLATEAU)) * 10.,
            transition: lerp(16., 0.3, c.get(SHARPNESS)),
            rough: c.get(ROUGHNESS) * 3.,
            enclosure: c.get(ENCLOSURE),
            roof: c.get(ROOF_SHARE),
            cells: [kx, ky],
            sym: c.get(SYMMETRY),
            cave: c.get(CAVE),
            clutter: c.get(CLUTTER),
            layout: c.get(LAYOUT),
            ceiling: lerp(2.5, 12., c.get(CEILING)),
            level: c.get(LEVEL),
            bounds: c.get(BOUNDS) * 24.,
        }
    }
}

/// A built region at the lattice origin: patches `[0, 0]` to
/// `[PATCHES - 1, PATCHES - 1]`.
#[derive(Clone, Debug, PartialEq)]
pub struct Region {
    pub patches: Vec<Patch>,
    pub instances: Vec<Instance>,
    /// The walk from `(0, MID)` to `(WIDTH, MID)`, points about 2 wu apart.
    pub route: Vec<[f32; 3]>,
    /// Index into `pathfind::metrics::GROUNDS`.
    pub ground: u8,
    /// Share of the standing 1 wu cells reached from the route.
    pub reach: f32,
    /// The route stands on walkable cells, end to end, under no hull.
    pub route_ok: bool,
    heights: Vec<f32>,
    reached: Vec<bool>,
}

/// A blocker for the reach grid: a box turned about z, its XY bounds and
/// Z range.
#[derive(Clone, Copy)]
struct Block {
    lo: [f32; 2],
    hi: [f32; 2],
    centre: [f32; 2],
    half: [f32; 2],
    axis: [f32; 2],
    z: [f32; 2],
}

impl Block {
    fn new(centre: [f32; 2], half: [f32; 2], yaw: f32, z: [f32; 2]) -> Self {
        let (s, c) = yaw.sin_cos();
        let ex = [half[0] * c.abs() + half[1] * s.abs(), half[0] * s.abs() + half[1] * c.abs()];
        Self {
            lo: [centre[0] - ex[0], centre[1] - ex[1]],
            hi: [centre[0] + ex[0], centre[1] + ex[1]],
            centre,
            half,
            axis: [c, s],
            z,
        }
    }

    /// `p` lies within the box grown by `grow`.
    fn inside(&self, p: [f32; 2], grow: f32) -> bool {
        let d = [p[0] - self.centre[0], p[1] - self.centre[1]];
        let u = d[0] * self.axis[0] + d[1] * self.axis[1];
        let v = -d[0] * self.axis[1] + d[1] * self.axis[0];
        u.abs() < self.half[0] + grow && v.abs() < self.half[1] + grow
    }
}

fn smooth(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Mirror within each 32 wu space: 0 at its edges, 16 at its middle.
fn fold(v: f32) -> f32 {
    let m = v.rem_euclid(SIZE);
    SIZE / 2. - (SIZE / 2. - m).abs()
}

fn mirror(v: f32) -> f32 {
    let base = (v / SIZE).floor() * SIZE;
    base + SIZE - (v - base)
}

fn seg_dist(p: [f32; 2], a: [f32; 2], b: [f32; 2]) -> f32 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 > 0. { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0., 1.) } else { 0. };
    (p[0] - a[0] - t * dx).hypot(p[1] - a[1] - t * dy)
}

/// Material names: ground grass, ground rock, cliff rock, sand, built floor,
/// built wall.
fn materials() -> &'static [String; 6] {
    static M: OnceLock<[String; 6]> = OnceLock::new();
    M.get_or_init(|| {
        let roles = templates::roles_for("incursion");
        let r = |n: &str| roles.resolve(n).unwrap_or_else(|_| "dev".to_owned());
        [
            r("role:ground.grass"),
            r("role:ground.rock"),
            r("role:cliff.rock"),
            r("role:ground.sand"),
            "starter/forerunner_floor".to_owned(),
            "starter/forerunner_wall".to_owned(),
        ]
    })
}

struct Heights(Vec<f32>);

impl Heights {
    fn at(&self, c: usize, r: usize) -> f32 {
        self.0[r * S + c]
    }

    /// Bilinear height at world `(x, y)`, clamped to the region.
    fn sample(&self, x: f32, y: f32) -> f32 {
        let fx = (x / STEP).clamp(0., (S - 1) as f32);
        let fy = (y / STEP).clamp(0., (S - 1) as f32);
        let (c0, r0) = ((fx as usize).min(S - 2), (fy as usize).min(S - 2));
        let (tx, ty) = (fx - c0 as f32, fy - r0 as f32);
        let a = self.at(c0, r0) + (self.at(c0 + 1, r0) - self.at(c0, r0)) * tx;
        let b = self.at(c0, r0 + 1) + (self.at(c0 + 1, r0 + 1) - self.at(c0, r0 + 1)) * tx;
        a + (b - a) * ty
    }

    /// Lowest and highest sample within the XY box.
    fn range(&self, lo: [f32; 2], hi: [f32; 2]) -> (f32, f32) {
        let idx = |v: f32| ((v / STEP).round().max(0.) as usize).min(S - 1);
        let (mut a, mut b) = (f32::INFINITY, f32::NEG_INFINITY);
        for r in idx(lo[1])..=idx(hi[1]) {
            for c in idx(lo[0])..=idx(hi[0]) {
                let z = self.at(c, r);
                a = a.min(z);
                b = b.max(z);
            }
        }
        (a, b)
    }
}

/// The route's plan: from `(0, MID)` to `(WIDTH, MID)` through three bends,
/// smoothed, points 0.5 wu apart.
fn route_plan(p: &Params, rng: &mut Stream) -> Vec<[f32; 2]> {
    let swing = (1. - p.sym) * 12.;
    let mut pts: Vec<[f32; 2]> =
        (0..=4).map(|k| [k as f32 * WIDTH / 4., if k == 0 || k == 4 { MID } else { MID + rng.signed() * swing }]).collect();
    for _ in 0..3 {
        let mut next = vec![pts[0]];
        for w in pts.windows(2) {
            let (a, b) = (w[0], w[1]);
            next.push([a[0] * 0.75 + b[0] * 0.25, a[1] * 0.75 + b[1] * 0.25]);
            next.push([a[0] * 0.25 + b[0] * 0.75, a[1] * 0.25 + b[1] * 0.75]);
        }
        next.push(*pts.last().unwrap());
        pts = next;
    }
    let mut out = vec![pts[0]];
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let n = ((b[0] - a[0]).hypot(b[1] - a[1]) / 0.5).ceil().max(1.) as usize;
        out.extend((1..=n).map(|k| {
            let t = k as f32 / n as f32;
            [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]
        }));
    }
    out
}

/// The terrain before cells, tunnel and route: tiers, rolling ground and
/// roughness.
fn base(p: &Params, seed: u32, ridge: bool, x: f32, y: f32) -> f32 {
    let noise = |k: u32, f: f32, oct: u32| {
        let a = fbm(seed.wrapping_add(k * 101), [x / f, y / f, 0.], oct);
        let b = fbm(seed.wrapping_add(k * 101), [x / f, fold(y) / f, 0.], oct);
        a + (b - a) * p.sym
    };
    let across = (y - MID).abs() / MID;
    let across = if ridge { 1. - across } else { across };
    let g = (x / WIDTH) + (across - x / WIDTH) * p.layout + noise(1, 16., 2) * (1. - p.sym) * 0.12;
    let n = p.tiers as f32;
    let t = g.clamp(0., 0.9999) * n;
    let level = t.floor().min(n - 1.);
    let f = t - level;
    let span = WIDTH / n * (1. - 0.5 * p.layout);
    let wt = (p.transition / span).min(1.);
    let ramp = if level + 1. < n { smooth((f - (1. - wt)) / wt) } else { 0. };
    p.rise * (level + ramp) + noise(2, 24., 3) * p.rolling + noise(3, 4., 2) * p.rough
}

/// The cell layout: `cells[j * kx + i]` is `(enclosed, roofed, rock)`.
struct Layout {
    k: [usize; 2],
    size: [f32; 2],
    cells: Vec<(bool, bool, bool)>,
}

/// One wall line on a cell edge, with its door gaps along it.
struct Edge {
    a: [f32; 2],
    b: [f32; 2],
    rock: bool,
    gaps: Vec<[f32; 2]>,
}

impl Layout {
    fn new(p: &Params, rng: &mut Stream) -> Self {
        let k = p.cells;
        let size = [WIDTH / k[0] as f32, WIDTH / k[1] as f32];
        let mirrored = rng.unit() < p.sym;
        let mut cells = vec![(false, false, false); k[0] * k[1]];
        for j in 0..k[1] {
            for i in 0..k[0] {
                let draw = (rng.unit() < p.enclosure, rng.unit() < p.roof, rng.unit() < p.cave);
                let (enclosed, roofed, rock) = draw;
                cells[j * k[0] + i] = (enclosed, roofed || (enclosed && rock), enclosed && rock);
            }
        }
        if mirrored {
            for j in 0..k[1] / 2 {
                for i in 0..k[0] {
                    cells[(k[1] - 1 - j) * k[0] + i] = cells[j * k[0] + i];
                }
            }
        }
        Self { k, size, cells }
    }

    fn cell(&self, i: i64, j: i64) -> Option<(bool, bool, bool)> {
        (i >= 0 && j >= 0 && (i as usize) < self.k[0] && (j as usize) < self.k[1])
            .then(|| self.cells[j as usize * self.k[0] + i as usize])
    }

    /// The walled edges, door gaps placed, every enclosed cell with a door
    /// or the route through it.
    fn edges(&self, rng: &mut Stream, route: &[[f32; 2]]) -> Vec<Edge> {
        let [kx, ky] = self.k.map(|v| v as i64);
        let [wx, wy] = self.size;
        // (edge, cells on either side)
        let mut out: Vec<(Edge, [Option<(i64, i64)>; 2])> = Vec::new();
        let mut push = |a: [f32; 2], b: [f32; 2], sides: [(i64, i64); 2]| {
            let cells = sides.map(|(i, j)| self.cell(i, j).map(|c| (c, (i, j))));
            let walled = cells.iter().flatten().filter(|(c, _)| c.0).collect::<Vec<_>>();
            if walled.is_empty() {
                return;
            }
            let rock = walled.iter().all(|(c, _)| c.2);
            let len = (b[0] - a[0]).hypot(b[1] - a[1]);
            let mut gaps = Vec::new();
            let inner = cells.iter().all(Option::is_some);
            if inner && len >= DOOR + 1. && rng.unit() < 0.55 {
                let t = rng.range(DOOR / 2. + 0.5, len - DOOR / 2. - 0.5);
                gaps.push([t - DOOR / 2., t + DOOR / 2.]);
            }
            out.push((Edge { a, b, rock, gaps }, cells.map(|c| c.map(|(_, at)| at))));
        };
        for j in 0..ky {
            for i in 0..=kx {
                let x = i as f32 * wx;
                push([x, j as f32 * wy], [x, (j + 1) as f32 * wy], [(i - 1, j), (i, j)]);
            }
        }
        for j in 0..=ky {
            for i in 0..kx {
                let y = j as f32 * wy;
                push([i as f32 * wx, y], [(i + 1) as f32 * wx, y], [(i, j - 1), (i, j)]);
            }
        }
        // Gaps wherever the route passes within its bed of the edge.
        for (e, _) in &mut out {
            let l = len(e);
            let n = (l / 0.25).ceil() as usize;
            let mut open: Option<f32> = None;
            for k in 0..=n {
                let t = l * k as f32 / n as f32;
                let q = [e.a[0] + (e.b[0] - e.a[0]) * t / l, e.a[1] + (e.b[1] - e.a[1]) * t / l];
                let near = route.iter().step_by(2).any(|r| (r[0] - q[0]).hypot(r[1] - q[1]) < ROUTE_HALF + 0.75);
                match (near, open) {
                    (true, None) => open = Some(t),
                    (false, Some(s)) => {
                        e.gaps.push([s - 0.5, t + 0.5]);
                        open = None;
                    }
                    _ => {}
                }
            }
            if let Some(s) = open {
                e.gaps.push([s - 0.5, l + 0.5]);
            }
        }
        // Doors until every cell joins the cells the route runs through:
        // each pass opens the first walled, doorless edge between a joined
        // cell and one not joined yet.
        let at = |q: [f32; 2]| {
            let c = |v: f32, w: f32, k: i64| ((v / w) as i64).clamp(0, k - 1);
            (c(q[0], wx, kx), c(q[1], wy, ky))
        };
        let start: Vec<(i64, i64)> = route.iter().map(|&q| at(q)).collect();
        loop {
            let mut joined = vec![false; (kx * ky) as usize];
            let mut queue: Vec<(i64, i64)> = start.clone();
            for &(i, j) in &queue {
                joined[(j * kx + i) as usize] = true;
            }
            let shut = |a: (i64, i64), b: (i64, i64)| {
                out.iter().any(|(e, s)| s.contains(&Some(a)) && s.contains(&Some(b)) && e.gaps.is_empty())
            };
            while let Some((i, j)) = queue.pop() {
                for n in [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)] {
                    if n.0 >= 0 && n.1 >= 0 && n.0 < kx && n.1 < ky && !joined[(n.1 * kx + n.0) as usize] && !shut((i, j), n) {
                        joined[(n.1 * kx + n.0) as usize] = true;
                        queue.push(n);
                    }
                }
            }
            let is = |c: Option<(i64, i64)>| c.is_some_and(|(i, j)| joined[(j * kx + i) as usize]);
            let Some(k) = out.iter().position(|(_, s)| s.iter().all(Option::is_some) && is(s[0]) != is(s[1])) else {
                break;
            };
            let l = len(&out[k].0);
            let d = DOOR.min(l - 1.) / 2.;
            out[k].0.gaps.push([l / 2. - d, l / 2. + d]);
        }
        out.into_iter().map(|(e, _)| e).collect()
    }
}

fn len(e: &Edge) -> f32 {
    (e.b[0] - e.a[0]).hypot(e.b[1] - e.a[1])
}

/// The solid stretches of an edge between its gaps, each at most `max`
/// long, as `(from, to)` points.
fn solids(e: &Edge, max: f32) -> Vec<([f32; 2], [f32; 2])> {
    let l = len(e);
    let mut gaps = e.gaps.clone();
    gaps.sort_by(|a, b| a[0].total_cmp(&b[0]));
    let mut spans = Vec::new();
    let mut at = 0.;
    for g in gaps {
        if g[0] > at {
            spans.push([at, g[0].min(l)]);
        }
        at = f32::max(at, g[1]);
    }
    if at < l {
        spans.push([at, l]);
    }
    let point = |t: f32| [e.a[0] + (e.b[0] - e.a[0]) * t / l, e.a[1] + (e.b[1] - e.a[1]) * t / l];
    let mut out = Vec::new();
    for [s, t] in spans {
        if t - s < 0.3 {
            continue;
        }
        let n = ((t - s) / max).ceil() as usize;
        for k in 0..n {
            let (u, v) = (s + (t - s) * k as f32 / n as f32, s + (t - s) * (k + 1) as f32 / n as f32);
            out.push((point(u), point(v)));
        }
    }
    out
}

/// Builds the region for `controls` on `ground` (index into
/// `pathfind::metrics::GROUNDS`). The same arguments always give the same
/// region.
pub fn build(controls: &Controls, ground: u8, seed: u64) -> Region {
    let p = Params::of(controls);
    let seed32 = (seed ^ (seed >> 32)) as u32;
    let mut rng = Stream::new(seed32 ^ 0x5eed_4e91);
    let plan = route_plan(&p, &mut rng);
    let ridge = rng.unit() < 0.5;
    let mut h = Heights(
        (0..S * S).map(|k| base(&p, seed32, ridge, (k % S) as f32 * STEP, (k / S) as f32 * STEP)).collect(),
    );
    let layout = Layout::new(&p, &mut rng);
    // Walled cells of built wall: their floors levelled toward their mean.
    if p.level > 0. {
        let [wx, wy] = layout.size;
        for j in 0..layout.k[1] {
            for i in 0..layout.k[0] {
                let (enclosed, _, is_rock) = layout.cells[j * layout.k[0] + i];
                if !enclosed || is_rock {
                    continue;
                }
                let idx = |v: f32| ((v / STEP).round() as usize).min(S - 1);
                let (c0, c1, r0, r1) = (idx(i as f32 * wx), idx((i + 1) as f32 * wx), idx(j as f32 * wy), idx((j + 1) as f32 * wy));
                let mut sum = 0.;
                for r in r0..=r1 {
                    for c in c0..=c1 {
                        sum += h.at(c, r);
                    }
                }
                let mean = sum / ((r1 - r0 + 1) * (c1 - c0 + 1)) as f32;
                for r in r0..=r1 {
                    for c in c0..=c1 {
                        let z = &mut h.0[r * S + c];
                        *z += (mean - *z) * p.level;
                    }
                }
            }
        }
    }
    let edges = layout.edges(&mut rng, &plan);

    // Rock cell walls and the tunnel's sides: raised ground.
    let rim = p.ceiling + 1.;
    let mut raise = vec![0f32; S * S];
    let mut lift = |a: [f32; 2], b: [f32; 2], inner: f32, outer: f32| {
        let idx = |v: f32| ((v / STEP).max(0.) as usize).min(S - 1);
        let (lo, hi) = ([a[0].min(b[0]) - outer, a[1].min(b[1]) - outer], [a[0].max(b[0]) + outer, a[1].max(b[1]) + outer]);
        for r in idx(lo[1])..=idx(hi[1]).min(S - 1) {
            for c in idx(lo[0])..=idx(hi[0]).min(S - 1) {
                let d = seg_dist([c as f32 * STEP, r as f32 * STEP], a, b);
                let v = rim * smooth((outer - d) / (outer - inner).max(0.1));
                raise[r * S + c] = raise[r * S + c].max(v);
            }
        }
    };
    // Rims grow past their line, so their gaps are cut wider by as much.
    let outer = (layout.size[0].min(layout.size[1]) / 5.).clamp(0.6, 1.5);
    for e in edges.iter().filter(|e| e.rock) {
        let wide = Edge { a: e.a, b: e.b, rock: true, gaps: e.gaps.iter().map(|g| [g[0] - outer, g[1] + outer]).collect() };
        for (a, b) in solids(&wide, 64.) {
            lift(a, b, 0.3, outer);
        }
    }
    // The tunnel: a stretch of the route `cave` long, centred at random.
    let tunnel_half = (layout.size[1] / 2.).clamp(2.5, 6.);
    let total = (plan.len() - 1) as f32 * 0.5;
    let length = p.cave * 0.8 * total;
    let start = rng.range(0., (total - length).max(0.));
    let tunnel = |k: usize| p.cave > 0.02 && (start..=start + length).contains(&(k as f32 * 0.5));
    let mut cave_sides = Vec::new();
    for (k, w) in plan.windows(2).enumerate().step_by(2) {
        if tunnel(k) {
            let (a, b) = (w[0], w[1]);
            let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
            let l = dx.hypot(dy).max(1e-6);
            let n = [-dy / l, dx / l];
            for s in [-1., 1.] {
                let off = |p: [f32; 2]| [p[0] + n[0] * s * (tunnel_half + 1.5), p[1] + n[1] * s * (tunnel_half + 1.5)];
                cave_sides.push((off(a), off(b)));
            }
        }
    }
    for (a, b) in cave_sides {
        lift(a, b, 0.5, 2.);
    }
    for (z, r) in h.0.iter_mut().zip(&raise) {
        *z += r;
    }

    let (bed, bed_mask) = press_route(&mut h, &plan);

    // Hulls: walls, roofs, tunnel roof, cover.
    let mats = materials();
    let (built, rock) = (mats[5].as_str(), mats[2].as_str());
    let mut walls: Vec<Hull> = Vec::new();
    let mut roofs: Vec<Hull> = Vec::new();
    let mut cover: Vec<Hull> = Vec::new();
    let mut blocks: Vec<Block> = Vec::new();
    let boxed = |out: &mut Vec<Hull>, blocks: &mut Vec<Block>, lo: [f32; 3], hi: [f32; 3], mat: &str| {
        let c = [(lo[0] + hi[0]) / 2., (lo[1] + hi[1]) / 2., (lo[2] + hi[2]) / 2.];
        let half = [(hi[0] - lo[0]) / 2., (hi[1] - lo[1]) / 2., (hi[2] - lo[2]) / 2.];
        if let Ok(hull) = site::cuboid(c, 0., half, mat) {
            out.push(hull);
            blocks.push(Block::new([c[0], c[1]], [half[0], half[1]], 0., [lo[2], hi[2]]));
        }
    };
    // The side walls the route runs between, 8 wu pieces following the ground.
    if p.bounds >= 0.5 {
        for y in [0., WIDTH] {
            for k in 0..8 {
                let (x0, x1) = (k as f32 * 8., (k + 1) as f32 * 8.);
                let lo = [x0, y - 0.25];
                let hi = [x1, y + 0.25];
                let (zl, zh) = h.range(lo, hi);
                boxed(&mut walls, &mut blocks, [lo[0], lo[1], zl - 1.], [hi[0], hi[1], zh + p.bounds], built);
            }
        }
    }
    for e in edges.iter().filter(|e| !e.rock) {
        for (a, b) in solids(e, 6.) {
            let t = WALL / 2.;
            let lo = [a[0].min(b[0]) - t, a[1].min(b[1]) - t];
            let hi = [a[0].max(b[0]) + t, a[1].max(b[1]) + t];
            let (zl, zh) = h.range(lo, hi);
            boxed(&mut walls, &mut blocks, [lo[0], lo[1], zl - 1.], [hi[0], hi[1], zh + p.ceiling], built);
        }
    }
    let [wx, wy] = layout.size;
    for j in 0..layout.k[1] {
        for i in 0..layout.k[0] {
            let (enclosed, roofed, is_rock) = layout.cells[j * layout.k[0] + i];
            if !roofed {
                continue;
            }
            let lo = [i as f32 * wx, j as f32 * wy];
            let hi = [lo[0] + wx, lo[1] + wy];
            let (_, top) = h.range(lo, hi);
            let z = top + p.ceiling;
            let mat = if is_rock { rock } else { built };
            boxed(&mut roofs, &mut blocks, [lo[0] - 0.1, lo[1] - 0.1, z], [hi[0] + 0.1, hi[1] + 0.1, z + ROOF], mat);
            if !enclosed {
                for (x, y) in [(lo[0], lo[1]), (hi[0], lo[1]), (lo[0], hi[1]), (hi[0], hi[1])] {
                    let (x, y) = (x.clamp(0.6, WIDTH - 0.6), y.clamp(0.6, WIDTH - 0.6));
                    if plan.iter().any(|q| (q[0] - x).hypot(q[1] - y) < ROUTE_HALF + 1.) {
                        continue;
                    }
                    let (zl, _) = h.range([x - 0.3, y - 0.3], [x + 0.3, y + 0.3]);
                    boxed(&mut walls, &mut blocks, [x - 0.3, y - 0.3, zl - 1.], [x + 0.3, y + 0.3, z], built);
                }
            }
        }
    }
    let mut tunnel_roof = Vec::new();
    for (k, w) in plan.windows(8).enumerate().step_by(8) {
        if !tunnel(k + 4) {
            continue;
        }
        let (a, b) = (w[0], w[7]);
        let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
        let c = [(a[0] + b[0]) / 2., (a[1] + b[1]) / 2.];
        let z = bed[k..k + 8].iter().copied().fold(f32::NEG_INFINITY, f32::max) + p.ceiling;
        let half = [dx.hypot(dy) / 2. + 0.6, tunnel_half + 2.5, ROOF / 2.];
        if let Ok(hull) = site::cuboid([c[0], c[1], z + ROOF / 2.], dy.atan2(dx), half, rock) {
            tunnel_roof.push(hull);
            blocks.push(Block::new(c, [half[0], half[1]], dy.atan2(dx), [z, z + ROOF]));
        }
    }
    let count = (p.clutter * 110.).round() as usize;
    let near_wall = |x: f32, y: f32, r: f32| {
        edges.iter().any(|e| solids(e, 64.).iter().any(|&(a, b)| seg_dist([x, y], a, b) < r))
    };
    let mut placed = 0;
    let mut tries = 0;
    while placed < count && tries < count * 6 {
        tries += 1;
        let (x, y) = (rng.range(1.5, WIDTH - 1.5), rng.range(1.5, WIDTH - 1.5));
        let half = [rng.range(0.5, 1.5), rng.range(0.5, 1.5)];
        let tall = rng.range(0.8, 2.2);
        let pair = rng.unit() < p.sym;
        let spots: Vec<[f32; 2]> = if pair { vec![[x, y], [x, mirror(y)]] } else { vec![[x, y]] };
        let r = half[0].max(half[1]);
        if spots.iter().any(|q| {
            plan.iter().step_by(2).any(|t| (t[0] - q[0]).hypot(t[1] - q[1]) < ROUTE_HALF + BANK + r + 0.5)
                || near_wall(q[0], q[1], r + 1.5)
        }) {
            continue;
        }
        for q in spots {
            let lo = [q[0] - half[0], q[1] - half[1]];
            let hi = [q[0] + half[0], q[1] + half[1]];
            let (zl, zh) = h.range(lo, hi);
            boxed(&mut cover, &mut blocks, [lo[0], lo[1], zl - 0.5], [hi[0], hi[1], zh + tall], built);
            placed += 1;
        }
    }

    let (reach, route, route_ok) = settle(&mut h, &plan, &blocks, &bed_mask);
    let mut instances = Vec::new();
    for (kind, hulls) in [("wall", walls), ("roof", roofs), ("tunnel", tunnel_roof), ("cover", cover)] {
        for (k, chunk) in hulls.chunks(site::MAX_HULLS).enumerate() {
            instances.push(Instance { id: format!("region.{seed}.{kind}:{k}"), hulls: chunk.to_vec() });
        }
    }
    let shares = reach.share();
    Region {
        patches: patches(&h, ground, seed),
        instances,
        route,
        ground,
        reach: shares,
        route_ok,
        heights: h.0,
        reached: reach.reached,
    }
}

/// The route bed: the ground along the route, smoothed, held to the
/// grade, then pressed into the ground. Returns the bed height at each
/// plan point and the samples under the flat bed.
fn press_route(h: &mut Heights, plan: &[[f32; 2]]) -> (Vec<f32>, Vec<bool>) {
    let along: Vec<f32> = plan.iter().map(|q| h.sample(q[0], q[1])).collect();
    let mut bed: Vec<f32> = (0..along.len())
        .map(|i| {
            let (a, b) = (i.saturating_sub(8), (i + 8).min(along.len() - 1));
            along[a..=b].iter().sum::<f32>() / (b - a + 1) as f32
        })
        .collect();
    for i in 1..bed.len() {
        let step = ROUTE_GRADE * (plan[i][0] - plan[i - 1][0]).hypot(plan[i][1] - plan[i - 1][1]);
        bed[i] = bed[i].clamp(bed[i - 1] - step, bed[i - 1] + step);
    }
    let mut bed_mask = vec![false; S * S];
    for r in 0..S {
        for c in 0..S {
            let q = [c as f32 * STEP, r as f32 * STEP];
            let (mut best, mut at) = (f32::INFINITY, 0);
            for (k, pt) in plan.iter().enumerate().step_by(2) {
                let d = (q[0] - pt[0]).hypot(q[1] - pt[1]);
                if d < best {
                    (best, at) = (d, k);
                }
            }
            if best > ROUTE_HALF + BANK + 1. {
                continue;
            }
            let lo = at.saturating_sub(2);
            let hi = (at + 2).min(plan.len() - 1);
            for k in lo..=hi {
                let d = (q[0] - plan[k][0]).hypot(q[1] - plan[k][1]);
                if d < best {
                    (best, at) = (d, k);
                }
            }
            // The bed height at the foot of the perpendicular on the nearer
            // neighbouring segment, so the bed rises smoothly between points.
            let mut target = bed[at];
            let mut near = f32::INFINITY;
            for k in [at.saturating_sub(1), at] {
                if k + 1 >= plan.len() {
                    continue;
                }
                let (a, b) = (plan[k], plan[k + 1]);
                let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
                let l2 = (dx * dx + dy * dy).max(1e-9);
                let t = (((q[0] - a[0]) * dx + (q[1] - a[1]) * dy) / l2).clamp(0., 1.);
                let d = (q[0] - a[0] - t * dx).hypot(q[1] - a[1] - t * dy);
                if d < near {
                    near = d;
                    target = bed[k] + (bed[k + 1] - bed[k]) * t;
                }
            }
            let best = best.min(near);
            let w = 1. - smooth((best - ROUTE_HALF) / BANK);
            if best <= ROUTE_HALF - 0.25 {
                bed_mask[r * S + c] = true;
            }
            let z = &mut h.0[r * S + c];
            *z += (target - *z) * w;
        }
    }
    (bed, bed_mask)
}

/// Reach from the route, then ramps cut to whatever ground stays out of
/// it; the route at 2 wu and whether it is walkable end to end.
fn settle(h: &mut Heights, plan: &[[f32; 2]], blocks: &[Block], bed_mask: &[bool]) -> (Reach, Vec<[f32; 3]>, bool) {
    let route_cells: Vec<usize> = plan.iter().map(|q| cell_of(q[0], q[1])).collect();
    let mut tried = vec![false; GRID * GRID];
    let mut reach = Reach::of(h, blocks, &route_cells);
    for _ in 0..32 {
        let Some(comp) = reach.largest_unreached(&tried) else { break };
        for &c in &comp {
            tried[c] = true;
        }
        let ok = reach.ramp(h, &comp, bed_mask);
        if !ok {
            continue;
        }
        reach = Reach::of(h, blocks, &route_cells);
    }
    let route: Vec<[f32; 3]> = plan.iter().step_by(4).chain(plan.last()).map(|q| [q[0], q[1], h.sample(q[0], q[1])]).collect();
    let route_ok = reach.route_ok(&route_cells)
        && route.windows(2).all(|w| (w[1][2] - w[0][2]).abs() <= (w[1][0] - w[0][0]).hypot(w[1][1] - w[0][1]) + 1e-3);
    (reach, route, route_ok)
}

fn cell_of(x: f32, y: f32) -> usize {
    let c = |v: f32| ((v.max(0.)) as usize).min(GRID - 1);
    c(y) * GRID + c(x)
}

/// The two triangles of reach cell `(i, j)`, as in `playspace::ground`.
fn cell_tris(h: &Heights, i: usize, j: usize) -> [[[f32; 3]; 3]; 2] {
    let corner = |c: usize, r: usize| [c as f32 * STEP, r as f32 * STEP, h.at(c, r)];
    let (c, r) = (i * 2, j * 2);
    let (a, b, d, e) = (corner(c, r), corner(c + 2, r), corner(c + 2, r + 2), corner(c, r + 2));
    [[a, b, d], [a, d, e]]
}

fn up(t: &[[f32; 3]; 3]) -> f32 {
    let u = [t[1][0] - t[0][0], t[1][1] - t[0][1], t[1][2] - t[0][2]];
    let v = [t[2][0] - t[0][0], t[2][1] - t[0][1], t[2][2] - t[0][2]];
    let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
    n[2] / (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt().max(1e-9)
}

/// Which 1 wu cells a player standing on the route can walk to. A step
/// from a cell to its neighbour is barred by any hull across the line
/// between their centres that leaves no headroom.
struct Reach {
    /// Walkable (both triangles within 45 degrees) and under no hull.
    open: Vec<bool>,
    /// The cell's centre lies under a hull with no headroom.
    hull: Vec<bool>,
    reached: Vec<bool>,
    centre: Vec<f32>,
    blocks: Vec<Block>,
    /// The blocks over each cell, grown by a player's radius.
    bins: Vec<Vec<u32>>,
}

/// A player's radius, wu.
const RADIUS: f32 = 0.2;

impl Reach {
    fn of(h: &Heights, blocks: &[Block], route: &[usize]) -> Self {
        let mut open = vec![false; GRID * GRID];
        let mut hull = vec![false; GRID * GRID];
        let mut centre = vec![0.; GRID * GRID];
        for j in 0..GRID {
            for i in 0..GRID {
                let tris = cell_tris(h, i, j);
                let z = (h.at(i * 2, j * 2) + h.at(i * 2 + 2, j * 2) + h.at(i * 2, j * 2 + 2) + h.at(i * 2 + 2, j * 2 + 2)) / 4.;
                centre[j * GRID + i] = z;
                open[j * GRID + i] = tris.iter().all(|t| up(t) >= FLOOR_COS);
            }
        }
        let mut bins: Vec<Vec<u32>> = vec![Vec::new(); GRID * GRID];
        let idx = |v: f32| ((v.max(0.)) as usize).min(GRID - 1);
        for (k, b) in blocks.iter().enumerate() {
            for j in idx(b.lo[1] - RADIUS)..=idx(b.hi[1] + RADIUS) {
                for i in idx(b.lo[0] - RADIUS)..=idx(b.hi[0] + RADIUS) {
                    let c = j * GRID + i;
                    bins[c].push(k as u32);
                    let (x, y) = (i as f32 + 0.5, j as f32 + 0.5);
                    let z = centre[c];
                    if b.inside([x, y], 0.) && b.z[0] < z + HEADROOM && b.z[1] > z + 0.2 {
                        open[c] = false;
                        hull[c] = true;
                    }
                }
            }
        }
        let mut me = Self { open, hull, reached: vec![false; GRID * GRID], centre, blocks: blocks.to_vec(), bins };
        let mut queue: Vec<usize> = route.iter().copied().filter(|&c| me.open[c]).collect();
        for &c in &queue {
            me.reached[c] = true;
        }
        while let Some(c) = queue.pop() {
            for n in neighbours(c) {
                if me.open[n] && !me.reached[n] && me.passable(c, n) {
                    me.reached[n] = true;
                    queue.push(n);
                }
            }
        }
        me
    }

    /// No hull bars the step between neighbouring cells `a` and `b`.
    fn passable(&self, a: usize, b: usize) -> bool {
        let p = |c: usize| [(c % GRID) as f32 + 0.5, (c / GRID) as f32 + 0.5];
        let (pa, pb) = (p(a), p(b));
        let z = self.centre[a].max(self.centre[b]);
        let zl = self.centre[a].min(self.centre[b]);
        self.bins[a].iter().chain(&self.bins[b]).all(|&k| {
            let bl = &self.blocks[k as usize];
            let across = (0..=4).any(|k| {
                let t = k as f32 / 4.;
                bl.inside([pa[0] + (pb[0] - pa[0]) * t, pa[1] + (pb[1] - pa[1]) * t], RADIUS)
            });
            !(across && bl.z[0] < z + HEADROOM && bl.z[1] > zl + 0.2)
        })
    }

    fn share(&self) -> f32 {
        let open = self.open.iter().filter(|&&o| o).count();
        self.reached.iter().filter(|&&r| r).count() as f32 / open.max(1) as f32
    }

    fn route_ok(&self, route: &[usize]) -> bool {
        route.iter().all(|&c| self.reached[c])
    }

    /// The biggest open component not reached, of at least 12 cells, that
    /// was not tried before.
    fn largest_unreached(&self, tried: &[bool]) -> Option<Vec<usize>> {
        let mut seen = vec![false; GRID * GRID];
        let mut best: Option<Vec<usize>> = None;
        for s in 0..GRID * GRID {
            if !self.open[s] || self.reached[s] || seen[s] || tried[s] {
                continue;
            }
            let mut comp = vec![s];
            seen[s] = true;
            let mut k = 0;
            while k < comp.len() {
                for n in neighbours(comp[k]) {
                    if self.open[n] && !self.reached[n] && !seen[n] {
                        seen[n] = true;
                        comp.push(n);
                    }
                }
                k += 1;
            }
            if comp.len() >= 12 && best.as_ref().is_none_or(|b| comp.len() > b.len()) {
                best = Some(comp);
            }
        }
        best
    }

    /// Cuts a ramp from the reached ground to `comp` over cells no hull
    /// blocks: to the nearest reached cell far enough away to climb to it at
    /// [`RAMP_GRADE`], else to the farthest one. False when none is reachable.
    fn ramp(&self, h: &mut Heights, comp: &[usize], bed_mask: &[bool]) -> bool {
        let mut from = vec![usize::MAX; GRID * GRID];
        let mut dist = vec![0usize; GRID * GRID];
        let mut queue = std::collections::VecDeque::new();
        for &c in comp {
            from[c] = c;
            queue.push_back(c);
        }
        let mut origin = self.centre.clone();
        // (cell, distance short of a walkable climb, distance)
        let mut best: Option<(usize, f32, usize)> = None;
        while let Some(c) = queue.pop_front() {
            if self.reached[c] {
                let short = ((self.centre[c] - origin[c]).abs() / RAMP_GRADE - dist[c] as f32).max(0.);
                if best.is_none_or(|b| short < b.1 || (short == b.1 && dist[c] < b.2)) {
                    best = Some((c, short, dist[c]));
                }
                if short == 0. {
                    break;
                }
                let (i, j) = (c % GRID, c / GRID);
                if bed_mask[(2 * j + 1) * S + 2 * i + 1] {
                    continue;
                }
            }
            for n in neighbours(c) {
                if from[n] == usize::MAX && !self.hull[n] && self.passable(c, n) {
                    from[n] = c;
                    dist[n] = dist[c] + 1;
                    origin[n] = origin[c];
                    queue.push_back(n);
                }
            }
        }
        let Some((mut c, short, _)) = best else { return false };
        if short > 0. {
            return false;
        }
        let mut path = vec![c];
        while from[c] != c {
            c = from[c];
            path.push(c);
        }
        // From the reached cell to the component, densified to 0.25 wu.
        let (z0, z1) = (self.centre[path[0]], self.centre[*path.last().unwrap()]);
        let n = path.len().max(2) - 1;
        let rise = (z1 - z0).clamp(-RAMP_GRADE * n as f32, RAMP_GRADE * n as f32);
        let centre = |cell: usize| [(cell % GRID) as f32 + 0.5, (cell / GRID) as f32 + 0.5];
        let mut points: Vec<[f32; 3]> = Vec::new();
        for (k, w) in path.windows(2).enumerate() {
            let (a, b) = (centre(w[0]), centre(w[1]));
            for q in 0..4 {
                let t = q as f32 / 4.;
                let s = (k as f32 + t) / n as f32;
                points.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, z0 + rise * s]);
            }
        }
        let last = centre(*path.last().unwrap());
        points.push([last[0], last[1], z0 + rise]);
        let (mut lo, mut hi) = ([f32::INFINITY; 2], [f32::NEG_INFINITY; 2]);
        for p in &points {
            for a in 0..2 {
                lo[a] = lo[a].min(p[a] - RAMP_HALF);
                hi[a] = hi[a].max(p[a] + RAMP_HALF);
            }
        }
        let idx = |v: f32| ((v / STEP).max(0.) as usize).min(S - 1);
        for r in idx(lo[1])..=idx(hi[1]) {
            for c in idx(lo[0])..=idx(hi[0]) {
                let (x, y) = (c as f32 * STEP, r as f32 * STEP);
                // Weighted by nearness, so the inside of a turn blends its two
                // legs instead of jumping between them.
                let (mut wz, mut w) = (0f32, 0f32);
                for p in &points {
                    let d = (p[0] - x).hypot(p[1] - y);
                    if d < RAMP_HALF {
                        let k = (RAMP_HALF - d) * (RAMP_HALF - d);
                        wz += k * p[2];
                        w += k;
                    }
                }
                if w > 0. && !bed_mask[r * S + c] {
                    h.0[r * S + c] = wz / w;
                }
            }
        }
        true
    }
}

fn neighbours(c: usize) -> impl Iterator<Item = usize> {
    let (i, j) = ((c % GRID) as i64, (c / GRID) as i64);
    [(i - 1, j), (i + 1, j), (i, j - 1), (i, j + 1)]
        .into_iter()
        .filter(|&(a, b)| a >= 0 && b >= 0 && (a as usize) < GRID && (b as usize) < GRID)
        .map(|(a, b)| b as usize * GRID + a as usize)
}

/// The height grid cut into patches, painted by ground: layer 0 grass, 1
/// rock, 2 cliff (steeper than 45 degrees), 3 sand or built floor.
fn patches(h: &Heights, ground: u8, seed: u64) -> Vec<Patch> {
    let m = materials();
    let fourth = if ground == 1 { m[3].clone() } else { m[4].clone() };
    let layer = match ground {
        3 | 4 => 1,
        1 | 5 => 3,
        _ => 0,
    };
    let mut out = Vec::new();
    for pj in 0..PATCHES {
        for pi in 0..PATCHES {
            let at = |c: usize, r: usize| h.at(pi * CELLS + c, pj * CELLS + r);
            let mut lo = f32::INFINITY;
            for r in 0..SAMPLES {
                for c in 0..SAMPLES {
                    lo = lo.min(at(c, r));
                }
            }
            let z0 = (lo * Z_UNITS).floor() as i32 - 512;
            let heights = (0..SAMPLES * SAMPLES)
                .map(|k| ((at(k % SAMPLES, k / SAMPLES) * Z_UNITS).round() as i32 - z0).clamp(0, u16::MAX as i32) as u16)
                .collect();
            let mut weights = Vec::with_capacity(CELLS * CELLS * 4);
            for r in 0..CELLS {
                for c in 0..CELLS {
                    let dz = (at(c + 1, r + 1) - at(c, r)).abs().max((at(c + 1, r) - at(c, r + 1)).abs());
                    let mut w = [0u8; 4];
                    w[if dz > STEP * std::f32::consts::SQRT_2 { 2 } else { layer }] = 255;
                    weights.extend(w);
                }
            }
            out.push(Patch {
                id: format!("region.{seed}.ground.{pi}.{pj}"),
                at: [pi as i32, pj as i32],
                z0,
                heights,
                holes: vec![0; CELLS * CELLS / 8],
                materials: vec![m[0].clone(), m[1].clone(), m[2].clone(), fourth.clone()],
                weights,
            });
        }
    }
    out
}

/// The label hulls carry for `metrics::tiles`: built.
const BUILT: u8 = 5;
/// Width of the ground ring around a measured region, wu: a side ray stops
/// at `metrics::HORIZON`.
const RING: usize = 32;

impl Region {
    /// The region's ground and hull faces as a soup, with each polygon's
    /// ground label, and the floors reached from the route (the sampled
    /// regions). A ring of [`RING`] wu of ground continues each edge at its
    /// own height, so side rays at the edges see ground going on rather
    /// than a void.
    pub fn soup(&self) -> (Vec<Vec<[f32; 3]>>, Vec<u8>, Vec<Vec<[f32; 3]>>) {
        let h = Heights(self.heights.clone());
        let mut polys = Vec::new();
        let mut labels = Vec::new();
        let mut regions = Vec::new();
        for j in 0..GRID {
            for i in 0..GRID {
                for t in cell_tris(&h, i, j) {
                    if self.reached[j * GRID + i] {
                        regions.push(t.to_vec());
                    }
                    polys.push(t.to_vec());
                    labels.push(self.ground);
                }
            }
        }
        let ring = RING as i32;
        let corner = |x: i32, y: i32| {
            let (x, y) = (x as f32, y as f32);
            [x, y, h.sample(x.clamp(0., WIDTH), y.clamp(0., WIDTH))]
        };
        let n = GRID as i32;
        for j in -ring..n + ring {
            for i in -ring..n + ring {
                if (0..n).contains(&i) && (0..n).contains(&j) {
                    continue;
                }
                let (a, b, d, e) = (corner(i, j), corner(i + 1, j), corner(i + 1, j + 1), corner(i, j + 1));
                polys.push(vec![a, b, d]);
                polys.push(vec![a, d, e]);
                labels.extend([self.ground; 2]);
            }
        }
        for inst in &self.instances {
            for hull in &inst.hulls {
                for f in &hull.faces {
                    polys.push(f.ring.clone());
                    labels.push(BUILT);
                }
            }
        }
        (polys, labels, regions)
    }

    /// The region's spaces, measured as `h2 playspace --tiles` measures a
    /// retail level's.
    pub fn tiles(&self) -> Vec<Tile> {
        let (polys, labels, regions) = self.soup();
        metrics::tiles(&polys, Some(&labels), Some(&regions), &Options { per_tile: Some(160), ..Options::default() })
    }
}
