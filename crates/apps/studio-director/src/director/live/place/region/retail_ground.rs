//! Regions from retail ground: a 64 wu window of a Halo 2 level's walkable
//! ground (`h2 playspace terrain`), varied so it is no copy (two windows
//! blended, turned, mirrored, warped, relief rescaled within the retail
//! range), a walkable route found across it, painted by slope and ground,
//! and dressed with real scenery placed by the retail placement statistics
//! (`content/incursion/terrain/placement-stats.json`). Scored with the
//! same play-space metrics as the procedural regions.
//! Design: docs/apps/studio-director/retail-ground.md.

use std::collections::BinaryHeap;

use forge_shapes::noise::{Stream, fbm};
use pathfind::terrain::{self as rt, CLASSES, HEIGHT_EDGES, N, Placement, SLOPE_EDGES, Window};
use serde_json::Value;

use super::{GRID, Heights, MID, PATCHES, Region, S, STEP, WIDTH, press_route, settle, smooth};
use crate::director::templates;
use crate::director::terrain::{CELLS, Patch, SAMPLES, Z_UNITS};

const _: () = assert!(N == S, "a retail window has a region's samples");

/// The look a region takes: which retail family its ground and scenery
/// statistics come from, and which roles paint it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Style {
    /// Delta Halo's moss, granite and cliffs (05a, 05b).
    Delta,
    /// The beaches and shores of Coagulation, Zanzibar and Outskirts.
    Beach,
    /// Ascension's rock spires. Its windows hold no natural scenery, so
    /// its boulders are placed by the beach family's boulder and rock
    /// statistics.
    Ascension,
}

impl Style {
    pub const ALL: [Style; 3] = [Style::Delta, Style::Beach, Style::Ascension];

    pub fn name(self) -> &'static str {
        match self {
            Style::Delta => "delta",
            Style::Beach => "beach",
            Style::Ascension => "ascension",
        }
    }

    /// The family whose scenery statistics place its objects.
    pub fn scenery_family(self) -> &'static str {
        match self {
            Style::Ascension => "beach",
            s => s.name(),
        }
    }

    /// Paint roles: ground, rock, cliff, and a fourth for the patch's
    /// last layer.
    fn roles(self) -> [&'static str; 4] {
        match self {
            Style::Delta => ["role:delta.grass", "role:delta.rock", "role:delta.cliff", "role:ground.rock"],
            Style::Beach | Style::Ascension => ["role:ground.grass", "role:ground.rock", "role:cliff.rock", "role:delta.rock"],
        }
    }

    /// Slope, degrees, where ground gives way to rock.
    fn grass_slope(self) -> f32 {
        match self {
            Style::Delta => 32.,
            Style::Beach => 28.,
            Style::Ascension => 18.,
        }
    }
}

/// One retail window with its scenery, as `h2 playspace terrain` wrote it.
#[derive(Clone, Debug)]
pub struct Source {
    pub map: String,
    pub family: String,
    pub window: Window,
    pub placements: Vec<Placement>,
}

/// The windows of a `h2 playspace terrain --out` file.
pub fn read_sources(text: &str) -> Result<Vec<Source>, String> {
    text.lines()
        .filter(|l| !l.trim().is_empty())
        .enumerate()
        .map(|(i, line)| {
            let v: Value = serde_json::from_str(line).map_err(|e| format!("line {}: {e}", i + 1))?;
            let window = rt::window_from_json(&v).ok_or_else(|| format!("line {}: no window", i + 1))?;
            let placements = v["scenery"].as_array().map(|a| a.iter().filter_map(rt::placement_from_json).collect()).unwrap_or_default();
            Ok(Source { map: v["map"].as_str().unwrap_or("?").to_owned(), family: v["family"].as_str().unwrap_or("?").to_owned(), window, placements })
        })
        .collect()
}

/// One class's placement statistics, read back from the model file.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ClassModel {
    pub class: usize,
    pub windows_with: f32,
    /// Placements per 1000 wu² of floor in the windows holding the class.
    pub local_density: f32,
    /// The same per window holding it: 10th, 50th, 90th percentile.
    pub window_density: [f32; 3],
    pub nearest: [f32; 3],
    pub clustering: f32,
    pub slope_preference: [f32; 4],
    pub height_preference: [f32; 4],
    pub dz: [f32; 3],
    /// Tag (or `instance:<name>`) and share.
    pub tags: Vec<(String, f32)>,
}

/// A family's statistics (`pathfind::terrain::family_json`).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Model {
    pub family: String,
    /// Window relief: lowest, 10th, 50th, 90th percentile, highest.
    pub relief: [f32; 5],
    pub classes: Vec<ClassModel>,
}

fn arr<const K: usize>(v: &Value) -> [f32; K] {
    std::array::from_fn(|k| v[k].as_f64().unwrap_or(0.) as f32)
}

/// The families of a placement statistics file.
pub fn read_models(text: &str) -> Result<Vec<Model>, String> {
    let v: Value = serde_json::from_str(text).map_err(|e| e.to_string())?;
    let families = v["families"].as_array().ok_or("no families")?;
    Ok(families
        .iter()
        .map(|f| Model {
            family: f["family"].as_str().unwrap_or("?").to_owned(),
            relief: arr(&f["relief"]),
            classes: f["classes"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|c| {
                    let class = CLASSES.iter().position(|n| Some(*n) == c["class"].as_str())?;
                    Some(ClassModel {
                        class,
                        windows_with: c["windows_with"].as_f64().unwrap_or(0.) as f32,
                        local_density: c["local_density"].as_f64().unwrap_or(0.) as f32,
                        window_density: arr(&c["window_density"]),
                        nearest: arr(&c["nearest"]),
                        clustering: c["clustering"].as_f64().unwrap_or(1.) as f32,
                        slope_preference: arr(&c["slope_preference"]),
                        height_preference: arr(&c["height_preference"]),
                        dz: arr(&c["dz"]),
                        tags: c["tags"]
                            .as_array()
                            .into_iter()
                            .flatten()
                            .filter_map(|t| Some((t["tag"].as_str()?.to_owned(), t["share"].as_f64()? as f32)))
                            .collect(),
                    })
                })
                .collect(),
        })
        .collect())
}

/// One placed scenery object, region-local.
#[derive(Clone, Debug, PartialEq)]
pub struct Object {
    /// `scen:` tag path, as `sim.spawn` takes it.
    pub tag: String,
    pub class: usize,
    pub pos: [f32; 3],
    pub yaw: f32,
}

/// A built retail-ground region.
#[derive(Clone, Debug, PartialEq)]
pub struct Built {
    pub region: Region,
    pub objects: Vec<Object>,
    /// The two windows drawn on: level, window origin, D4 turn (0..8).
    pub sources: Vec<(String, [f32; 2], u8)>,
    /// Floor relief after the variation, before the route, wu.
    pub relief: f32,
}

/// Sample `(c, r)` of the window's grid that output sample `(c, r)` reads
/// under turn `t`: a quarter turn `t % 4` times, mirrored when `t >= 4`.
fn turn(c: usize, r: usize, t: u8) -> (usize, usize) {
    let m = N - 1;
    let (c, r) = if t >= 4 { (m - c, r) } else { (c, r) };
    match t % 4 {
        0 => (c, r),
        1 => (r, m - c),
        2 => (m - c, m - r),
        _ => (m - r, c),
    }
}

/// Steepest grade a filled hole keeps, rise over run: steeper retail walls
/// (a cliff's top seen beside its foot) would stretch the cliff texture.
const HOLE_GRADE: f32 = 1.5;
/// How far either side of a sheer step between floor tiers is softened, wu.
const SOFT: f32 = 3.;

/// A window's heights with its holes filled: relaxed between the floors
/// around them, pulled halfway toward the top visible surface where one
/// lies within reach of the floor range, then held to [`HOLE_GRADE`],
/// with floor beside sheer steps too. Other floor samples are kept. Also
/// returns the mask of filled and softened samples.
pub fn fill(w: &Window) -> (Vec<f32>, Vec<bool>) {
    let hole: Vec<bool> = w.heights.iter().map(|z| z.is_nan()).collect();
    let (lo, hi) = w.heights.iter().filter(|z| !z.is_nan()).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &z| (a.min(z), b.max(z)));
    if !lo.is_finite() {
        return (vec![0.; N * N], hole);
    }
    let top: Vec<f32> = w.tops.iter().map(|&t| if !t.is_nan() && t >= lo - 4. && t <= hi + 6. { t } else { f32::NAN }).collect();
    let mean = w.heights.iter().filter(|z| !z.is_nan()).sum::<f32>() / hole.iter().filter(|o| !**o).count().max(1) as f32;
    let mut h: Vec<f32> = w.heights.iter().zip(&top).map(|(&z, &t)| if !z.is_nan() { z } else if !t.is_nan() { t } else { mean }).collect();
    let around = |h: &[f32], c: usize, r: usize| {
        let mut v = [f32::NAN; 4];
        for (k, (dc, dr)) in [(-1i32, 0i32), (1, 0), (0, -1), (0, 1)].into_iter().enumerate() {
            let (cc, rr) = (c as i32 + dc, r as i32 + dr);
            if cc >= 0 && rr >= 0 && (cc as usize) < N && (rr as usize) < N {
                v[k] = h[rr as usize * N + cc as usize];
            }
        }
        v
    };
    for _ in 0..400 {
        let prev = h.clone();
        for r in 0..N {
            for c in 0..N {
                let k = r * N + c;
                if !hole[k] {
                    continue;
                }
                let v = around(&prev, c, r);
                let n = v.iter().filter(|x| !x.is_nan()).count() as f32;
                let avg = v.iter().filter(|x| !x.is_nan()).sum::<f32>() / n;
                h[k] = if top[k].is_nan() { avg } else { 0.5 * (avg + top[k]) };
            }
        }
    }
    let step = HOLE_GRADE * STEP;
    // Floor beside a sheer step between tiers (a terrace wall, a ledge) is
    // softened too, up to [`SOFT`] wu from the step, so the wall becomes a
    // slope; those samples count as holes from here on.
    let sheer: Vec<bool> = (0..N * N)
        .map(|k| {
            let (c, r) = (k % N, k / N);
            !hole[k] && around(&h, c, r).iter().any(|x| !x.is_nan() && (x - h[k]).abs() > 2. * step)
        })
        .collect();
    let reach = (SOFT / STEP) as i64;
    let mut hole = hole;
    for k in (0..N * N).filter(|&k| sheer[k]) {
        let (c, r) = ((k % N) as i64, (k / N) as i64);
        for dr in -reach..=reach {
            for dc in -reach..=reach {
                let (cc, rr) = (c + dc, r + dr);
                if cc >= 0 && rr >= 0 && cc < N as i64 && rr < N as i64 && dc * dc + dr * dr <= reach * reach {
                    hole[rr as usize * N + cc as usize] = true;
                }
            }
        }
    }
    for _ in 0..200 {
        let mut moved = false;
        for r in 0..N {
            for c in 0..N {
                let k = r * N + c;
                if !hole[k] {
                    continue;
                }
                let v = around(&h, c, r);
                let (mn, mx) = v.iter().filter(|x| !x.is_nan()).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), &x| (a.min(x), b.max(x)));
                let (a, b) = (mx - step, mn + step);
                let z = if a > b { 0.5 * (a + b) } else { h[k].clamp(a, b) };
                if (z - h[k]).abs() > 1e-4 {
                    h[k] = z;
                    moved = true;
                }
            }
        }
        if !moved {
            break;
        }
    }
    (h, hole)
}

fn median(mut v: Vec<f32>) -> f32 {
    if v.is_empty() {
        return 0.;
    }
    v.sort_by(f32::total_cmp);
    v[v.len() / 2]
}

/// The varied ground: heights at the region's samples, the ground label and
/// whether each sample was a retail hole, and the floor relief.
#[derive(Clone, Debug, PartialEq)]
pub struct Varied {
    pub heights: Vec<f32>,
    pub ground: Vec<u8>,
    pub hole: Vec<bool>,
    pub relief: f32,
}

/// Floor relief (holes left out) of a grid.
fn floor_relief(h: &[f32], hole: &[bool]) -> (f32, f32, f32) {
    let (lo, hi) = h.iter().zip(hole).filter(|(_, o)| !**o).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), (&z, _)| (a.min(z), b.max(z)));
    if lo.is_finite() { (hi - lo, lo, hi) } else { (0., 0., 0.) }
}

/// `a` varied with `b`: each turned by `turns`, levelled to its median
/// floor, blended under a low-frequency mask that leaves `a` the larger
/// share, warped by up to 2.5 wu, and its relief rescaled to a value drawn
/// within both the family's retail range `range` and 0.8 to 1.2 times the
/// sources' own reliefs. Deterministic in `seed`.
pub fn vary(a: &Window, b: &Window, turns: [u8; 2], range: [f32; 2], seed: u32) -> Varied {
    let (fa, fb) = (fill(a), fill(b));
    vary_filled([(a, (&fa.0, &fa.1)), (b, (&fb.0, &fb.1))], turns, range, seed)
}

/// [`vary`] over windows whose holes are already filled ([`fill`]).
pub fn vary_filled([(a, fa), (b, fb)]: [(&Window, (&[f32], &[bool])); 2], turns: [u8; 2], range: [f32; 2], seed: u32) -> Varied {
    let mut rng = Stream::new(seed ^ 0x7e11_a1d5);
    let prep = |w: &Window, (h, hole): (&[f32], &[bool]), t: u8| {
        let floor = median(h.iter().zip(hole.iter()).filter(|(_, o)| !**o).map(|(z, _)| *z).collect());
        let mut out = vec![0.; N * N];
        let mut holes = vec![false; N * N];
        let mut ground = vec![0u8; N * N];
        for r in 0..N {
            for c in 0..N {
                let (sc, sr) = turn(c, r, t);
                let k = sr * N + sc;
                out[r * N + c] = h[k] - floor;
                holes[r * N + c] = hole[k];
                ground[r * N + c] = w.ground[k];
            }
        }
        (out, holes, ground)
    };
    let (ha, oa, ga) = prep(a, fa, turns[0]);
    let (hb, ob, gb) = prep(b, fb, turns[1]);
    let s = seed.wrapping_mul(2_654_435_761);
    let mut blend = vec![0.; N * N];
    let mut hole = vec![false; N * N];
    let mut ground = vec![0u8; N * N];
    for r in 0..N {
        for c in 0..N {
            let (x, y) = (c as f32 * STEP, r as f32 * STEP);
            let w = smooth((fbm(s, [x / 28., y / 28., 0.], 2) + 0.15) / 0.7);
            let k = r * N + c;
            blend[k] = ha[k] + (hb[k] - ha[k]) * w;
            let pick_b = w > 0.5;
            hole[k] = if pick_b { ob[k] } else { oa[k] };
            ground[k] = if pick_b { gb[k] } else { ga[k] };
        }
    }
    // Warp: read the blend at a point pushed by smooth noise.
    let grid = Heights(blend);
    let amp = 2.5;
    let mut warped = vec![0.; N * N];
    for r in 0..N {
        for c in 0..N {
            let (x, y) = (c as f32 * STEP, r as f32 * STEP);
            let dx = fbm(s.wrapping_add(11), [x / 20., y / 20., 0.], 2) * amp;
            let dy = fbm(s.wrapping_add(23), [x / 20., y / 20., 0.], 2) * amp;
            warped[r * N + c] = grid.sample(x + dx, y + dy);
        }
    }
    // Relief within the retail range.
    let (now, lo, _) = floor_relief(&warped, &hole);
    let (ra, rb) = (a.relief(), b.relief());
    let want_lo = range[0].max(0.8 * ra.min(rb));
    let want_hi = range[1].min(1.2 * ra.max(rb));
    let target = if want_lo <= want_hi { rng.range(want_lo, want_hi) } else { now.clamp(range[0], range[1]) };
    let k = if now > 1e-3 { target / now } else { 1. };
    let heights: Vec<f32> = warped.iter().map(|z| lo + (z - lo) * k).collect();
    let relief = floor_relief(&heights, &hole).0;
    Varied { heights, ground, hole, relief }
}

/// A route plan across the ground: the cheapest walk between 1 wu cells
/// from `(0, MID)` to `(WIDTH, MID)`, steep steps and holes costly,
/// smoothed and spaced 0.5 wu.
fn route_plan(h: &Heights, hole: &[bool]) -> Vec<[f32; 2]> {
    let z = |i: usize, j: usize| (h.at(i * 2, j * 2) + h.at(i * 2 + 2, j * 2) + h.at(i * 2, j * 2 + 2) + h.at(i * 2 + 2, j * 2 + 2)) / 4.;
    let centre: Vec<f32> = (0..GRID * GRID).map(|c| z(c % GRID, c / GRID)).collect();
    let holed: Vec<bool> = (0..GRID * GRID).map(|c| hole[(2 * (c / GRID) + 1) * S + 2 * (c % GRID) + 1]).collect();
    let start = (MID as usize).min(GRID - 1) * GRID;
    let goal = (MID as usize).min(GRID - 1) * GRID + GRID - 1;
    let mut dist = vec![f32::INFINITY; GRID * GRID];
    let mut from = vec![usize::MAX; GRID * GRID];
    #[derive(PartialEq)]
    struct Q(f32, usize);
    impl Eq for Q {}
    impl PartialOrd for Q {
        fn partial_cmp(&self, o: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(o))
        }
    }
    impl Ord for Q {
        fn cmp(&self, o: &Self) -> std::cmp::Ordering {
            o.0.total_cmp(&self.0)
        }
    }
    let mut heap = BinaryHeap::new();
    dist[start] = 0.;
    heap.push(Q(0., start));
    while let Some(Q(d, c)) = heap.pop() {
        if c == goal {
            break;
        }
        if d > dist[c] {
            continue;
        }
        let (i, j) = ((c % GRID) as i64, (c / GRID) as i64);
        for (di, dj) in [(-1i64, 0i64), (1, 0), (0, -1), (0, 1), (-1, -1), (1, -1), (-1, 1), (1, 1)] {
            let (a, b) = (i + di, j + dj);
            if a < 0 || b < 0 || a >= GRID as i64 || b >= GRID as i64 {
                continue;
            }
            let n = b as usize * GRID + a as usize;
            let len = if di != 0 && dj != 0 { std::f32::consts::SQRT_2 } else { 1. };
            let grade = (centre[n] - centre[c]).abs() / len;
            let mut cost = len * (1. + 6. * (grade - 0.3).max(0.));
            if grade > 1. {
                cost += 200.;
            }
            if holed[n] {
                cost += 20.;
            }
            if d + cost < dist[n] {
                dist[n] = d + cost;
                from[n] = c;
                heap.push(Q(d + cost, n));
            }
        }
    }
    let mut cells = vec![goal];
    let mut c = goal;
    while from[c] != usize::MAX {
        c = from[c];
        cells.push(c);
    }
    cells.reverse();
    let mut pts: Vec<[f32; 2]> = vec![[0., MID]];
    pts.extend(cells.iter().map(|&c| [(c % GRID) as f32 + 0.5, (c / GRID) as f32 + 0.5]));
    pts.push([WIDTH, MID]);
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
    let mut carry = 0f32;
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        let l = (b[0] - a[0]).hypot(b[1] - a[1]);
        let mut t = 0.5 - carry;
        while t <= l {
            out.push([a[0] + (b[0] - a[0]) * t / l, a[1] + (b[1] - a[1]) * t / l]);
            t += 0.5;
        }
        carry = l - (t - 0.5);
    }
    if out.last() != pts.last() {
        out.push(*pts.last().unwrap());
    }
    out
}

/// The patches, painted per cell: ground below the style's slope, rock up
/// to 40 degrees, cliff past it, rock leaning in over retail holes and
/// rock-labelled ground; edges broken by noise.
fn paint(h: &Heights, hole: &[bool], ground: &[u8], style: Style, seed: u64) -> Vec<Patch> {
    let roles = templates::roles_for("incursion");
    let mats: Vec<String> = style.roles().iter().map(|r| roles.resolve(r).unwrap_or_else(|_| "dev".to_owned())).collect();
    let s = (seed ^ (seed >> 32)) as u32;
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
            let heights = (0..SAMPLES * SAMPLES).map(|k| ((at(k % SAMPLES, k / SAMPLES) * Z_UNITS).round() as i32 - z0).clamp(0, u16::MAX as i32) as u16).collect();
            let mut weights = Vec::with_capacity(CELLS * CELLS * 4);
            for r in 0..CELLS {
                for c in 0..CELLS {
                    let dz = (at(c + 1, r + 1) - at(c, r)).abs().max((at(c + 1, r) - at(c, r + 1)).abs());
                    let slope = (dz / (STEP * std::f32::consts::SQRT_2)).atan().to_degrees();
                    let (gc, gr) = (pi * CELLS + c, pj * CELLS + r);
                    let corners = [(gc, gr), (gc + 1, gr), (gc, gr + 1), (gc + 1, gr + 1)];
                    let holes = corners.iter().filter(|(c, r)| hole[r * S + c]).count() as f32 / 4.;
                    let rocky = corners.iter().filter(|(c, r)| ground[r * S + c] == 3).count() as f32 / 4.;
                    let (x, y) = (gc as f32 * STEP, gr as f32 * STEP);
                    let n = fbm(s.wrapping_add(5), [x / 6., y / 6., 0.], 3);
                    let g0 = style.grass_slope();
                    let grass = (1. - smooth((slope - g0 + 6. * n) / 12.)) * (1. - 0.5 * holes) * (1. - 0.25 * rocky);
                    let cliff = smooth((slope - 46. + 6. * n) / 8.);
                    let rock = (1. - grass - cliff).max(0.) + 0.3 * holes;
                    let total = (grass + rock + cliff).max(1e-3);
                    let g = (grass / total * 255.).round() as i32;
                    let cl = (cliff / total * 255.).round() as i32;
                    let ro = (255 - g - cl).max(0);
                    weights.extend([g.clamp(0, 255) as u8, ro as u8, cl.clamp(0, 255) as u8, 0]);
                }
            }
            out.push(Patch {
                id: format!("retail.{seed}.ground.{pi}.{pj}"),
                at: [pi as i32, pj as i32],
                z0,
                heights,
                holes: vec![0; CELLS * CELLS / 8],
                materials: mats.clone(),
                weights,
            });
        }
    }
    out
}

/// The scenery tags a running Incursion map can spawn, by style and
/// class: the Delta pieces and Ascension granite `content/new-map/incursion.yaml`
/// imports, and Coagulation's own trees (its base).
fn spawnable(style: Style, class: usize) -> &'static [&'static str] {
    const DELTA_TREES: [&str; 6] = [
        r"scenarios\objects\nature\trees\tree_ancient\tree_ancient_medium\tree_ancient_medium",
        r"scenarios\objects\nature\trees\tree_ancient\tree_ancient_large\tree_ancient_large",
        r"scenarios\objects\nature\trees\tree_ancient\tree_ancient_giant\tree_ancient_giant",
        r"scenarios\objects\nature\trees\tree_ancient\tree_ancient_angkor\tree_ancient_angkor",
        r"scenarios\objects\nature\trees\tree_leafy\tree_leafy_large\tree_leafy_large",
        r"scenarios\objects\nature\trees\tree_leafy\tree_leafy_small\tree_leafy_small",
    ];
    const COAG_TREES: [&str; 3] = [
        r"scenarios\objects\nature\trees\tree_redcedar\redcedar_m\redcedar_m",
        r"scenarios\objects\nature\trees\tree_redalder\redalder_s\redalder_s",
        r"scenarios\objects\nature\trees\tree_redalder\redalder_saplingm\redalder_saplingm",
    ];
    // No giant granite: it draws with a broken shader on the Incursion map.
    const GRANITE: [&str; 3] = [
        r"scenarios\objects\nature\boulders\granite\large\boulder_granite_large",
        r"scenarios\objects\nature\boulders\granite\medium\boulder_granite_medium",
        r"scenarios\objects\nature\boulders\granite\small\boulder_granite_small",
    ];
    const SMALL_GRANITE: [&str; 2] = [GRANITE[1], GRANITE[2]];
    const BUSHES: [&str; 2] = [r"scenarios\objects\nature\trees\tree_ancient\tree_bush\tree_bush", r"scenarios\objects\nature\bush\bush_beach_a\bush_beach_a"];
    const SHARD: [&str; 1] = [r"scenarios\objects\solo\deltatemple\statue_shard_large\statue_shard_large"];
    match (style, CLASSES[class]) {
        (Style::Delta, "tree") => &DELTA_TREES,
        (_, "tree") => &COAG_TREES,
        (_, "boulder") => &GRANITE,
        (_, "rock") => &SMALL_GRANITE,
        (_, "bush") => &BUSHES,
        (Style::Delta, "shard") => &SHARD,
        _ => &[],
    }
}

/// The class's retail tags mapped onto what can spawn, with weights: a
/// spawnable tag keeps its share; an instanced boulder or rock goes to the
/// granite of its size word; anything else spreads over the class's list.
fn tag_weights(style: Style, m: &ClassModel) -> Vec<(&'static str, f32)> {
    let list = spawnable(style, m.class);
    if list.is_empty() {
        return Vec::new();
    }
    let mut w: Vec<(&'static str, f32)> = list.iter().map(|t| (*t, 0.)).collect();
    for (tag, share) in &m.tags {
        let leaf = tag.rsplit(['\\', ':']).next().unwrap_or(tag).to_ascii_lowercase();
        if let Some(k) = list.iter().position(|t| t.eq_ignore_ascii_case(tag)) {
            w[k].1 += share;
            continue;
        }
        let size = ["giant", "large", "medium", "small"].iter().position(|s| leaf.contains(s)).or_else(|| {
            if leaf.contains("tall") {
                Some(1)
            } else if leaf.contains("narrow") || leaf.contains("upper") || leaf.contains("lower") {
                Some(2)
            } else if leaf.contains("lil") || leaf.contains("flat") || leaf.contains("_sm") {
                Some(3)
            } else {
                None
            }
        });
        match (CLASSES[m.class], size) {
            ("boulder", Some(s)) => w[s.saturating_sub(1).min(list.len() - 1)].1 += share,
            ("rock", Some(s)) => w[s.saturating_sub(2).min(list.len() - 1)].1 += share,
            // Hanging branches and ferns on walls have no free-standing
            // equivalent: they don't vote.
            _ if leaf.contains("branch") || leaf.contains("hang") => {}
            _ => w.iter_mut().for_each(|e| e.1 += share / list.len() as f32),
        }
    }
    if w.iter().all(|e| e.1 <= 0.) {
        w.iter_mut().for_each(|e| e.1 = 1.);
    }
    w.retain(|e| e.1 > 0.);
    w
}

fn pick<'a, T>(items: &'a [(T, f32)], rng: &mut Stream) -> Option<&'a T> {
    let total: f32 = items.iter().map(|i| i.1).sum();
    if total <= 0. {
        return None;
    }
    let mut x = rng.unit() * total;
    for (t, w) in items {
        if x < *w {
            return Some(t);
        }
        x -= w;
    }
    items.last().map(|i| &i.0)
}

fn bin(edges: &[f32], v: f32) -> usize {
    edges.iter().position(|&e| v < e).unwrap_or(edges.len())
}

/// Keep-out from the route for each class, wu.
fn clearance(class: usize) -> f32 {
    match CLASSES[class] {
        "bush" => 2.5,
        "rock" => 3.,
        _ => 3.75,
    }
}

/// Ground to dress, on 1 wu cells: `open` cells may take scenery, `clear`
/// is each cell's distance to the route, `z` the height at a point,
/// `origin` the world XY of cell `(0, 0)`'s corner. `groves`, when not empty,
/// multiplies each cell's weight for trees: where a caller wants groves
/// seen.
pub struct Area<'a> {
    pub cols: usize,
    pub rows: usize,
    pub origin: [f32; 2],
    pub open: Vec<bool>,
    pub clear: Vec<f32>,
    pub groves: Vec<f32>,
    pub z: &'a dyn Fn(f32, f32) -> f32,
}

/// Places scenery on the reached ground by the model.
fn place(style: Style, model: &Model, h: &Heights, reached: &[bool], plan: &[[f32; 2]], seed: u64) -> Vec<Object> {
    let clear: Vec<f32> = (0..GRID * GRID)
        .map(|c| {
            let p = [(c % GRID) as f32 + 0.5, (c / GRID) as f32 + 0.5];
            plan.iter().step_by(2).map(|q| (q[0] - p[0]).hypot(q[1] - p[1])).fold(f32::INFINITY, f32::min)
        })
        .collect();
    let z = |x: f32, y: f32| h.sample(x, y);
    let area = Area { cols: GRID, rows: GRID, origin: [0., 0.], open: reached.to_vec(), clear, groves: Vec::new(), z: &z };
    place_in(style, model, &area, seed, 60)
}

/// Places scenery on `area` by the model: each class at its retail local
/// density (at most `cap` of a class), cells drawn by its slope and height
/// preferences, in clumps when retail clusters it (Clark-Evans under 0.8: a
/// few parents, children scattered at its median neighbour distance), else
/// spread with its 10th-percentile neighbour distance as the least gap.
/// Positions are world.
/// How much likelier bushes, boulders and rocks stand near a tree...
const UNDERSTORY: f32 = 4.;
/// ...within about this many wu of its trunk.
const GROVE: f32 = 6.;

pub fn place_in(style: Style, model: &Model, area: &Area, seed: u64, cap: usize) -> Vec<Object> {
    let mut rng = Stream::new((seed ^ (seed >> 32)) as u32 ^ 0x5ce4_e2f1);
    let (cols, rows, [ox, oy]) = (area.cols, area.rows, area.origin);
    let h = |x: f32, y: f32| (area.z)(ox + x, oy + y);
    let (lo, hi) = (0..cols * rows).filter(|&c| area.open[c]).map(|c| h((c % cols) as f32 + 0.5, (c / cols) as f32 + 0.5)).fold((f32::INFINITY, f32::NEG_INFINITY), |(a, b), z| (a.min(z), b.max(z)));
    let slope_at = |x: f32, y: f32| {
        let gx = (h(x + 0.5, y) - h(x - 0.5, y)) / 1.;
        let gy = (h(x, y + 0.5) - h(x, y - 0.5)) / 1.;
        gx.hypot(gy).atan().to_degrees()
    };
    let surface = area.open.iter().filter(|r| **r).count() as f32;
    let mut out: Vec<Object> = Vec::new();
    // Big things first, so small ones fill around them.
    let order = ["tree", "boulder", "shard", "rock", "bush"];
    for name in order {
        if style == Style::Ascension && !matches!(name, "boulder" | "rock") {
            continue;
        }
        let Some(m) = model.classes.iter().find(|c| CLASSES[c.class] == name) else { continue };
        let tags = tag_weights(style, m);
        if tags.is_empty() {
            continue;
        }
        // As densely as a dressed retail window: between the median and the
        // 90th percentile of the windows holding the class.
        let density = if m.window_density[2] > 0. { rng.range(m.window_density[1], m.window_density[2]) } else { m.local_density * rng.range(0.7, 1.3) };
        let want = ((density / 1000. * surface).round() as usize).min(cap);
        if want == 0 {
            continue;
        }
        let keep = clearance(m.class);
        let weight = |c: usize| -> f32 {
            if !area.open[c] || area.clear[c] < keep {
                return 0.;
            }
            let (x, y) = ((c % cols) as f32 + 0.5, (c / cols) as f32 + 0.5);
            let s = bin(&SLOPE_EDGES, slope_at(x, y));
            let hs = if hi > lo { (h(x, y) - lo) / (hi - lo) } else { 0.5 };
            let k = bin(&HEIGHT_EDGES, hs);
            let favour = if name == "tree" { area.groves.get(c).copied().unwrap_or(1.) } else { 1. };
            m.slope_preference[s].max(0.05) * m.height_preference[k].max(0.05) * favour
        };
        let weights: Vec<(usize, f32)> = (0..cols * rows).map(|c| (c, weight(c))).filter(|(_, w)| *w > 0.).collect();
        // Groves, not a scatter: the understory gathers under the trees
        // already placed, up to 1 + [`UNDERSTORY`] times as likely within
        // a crown or two of a trunk.
        let trees: Vec<[f32; 2]> = out.iter().filter(|o| CLASSES[o.class] == "tree").map(|o| [o.pos[0] - ox, o.pos[1] - oy]).collect();
        let weights: Vec<(usize, f32)> = if name == "tree" || trees.is_empty() {
            weights
        } else {
            weights
                .into_iter()
                .map(|(c, w)| {
                    let (x, y) = ((c % cols) as f32 + 0.5, (c / cols) as f32 + 0.5);
                    let d2 = trees.iter().map(|t| (t[0] - x).powi(2) + (t[1] - y).powi(2)).fold(f32::INFINITY, f32::min);
                    (c, w * (1. + UNDERSTORY * (-d2 / (2. * GROVE * GROVE)).exp()))
                })
                .collect()
        };
        if weights.is_empty() {
            continue;
        }
        let gap = m.nearest[0].max(1.);
        let free = |p: [f32; 2], out: &[Object]| {
            out.iter().all(|o| {
                let d = (o.pos[0] - ox - p[0]).hypot(o.pos[1] - oy - p[1]);
                let need = if o.class == m.class { gap } else if CLASSES[o.class] == "tree" || name == "tree" { 2.5 } else { 1.5 };
                d >= need
            })
        };
        let cell_ok = |p: [f32; 2]| {
            if p[0] < 0.5 || p[1] < 0.5 || p[0] > cols as f32 - 0.5 || p[1] > rows as f32 - 0.5 {
                return false;
            }
            let c = (p[1] as usize).min(rows - 1) * cols + (p[0] as usize).min(cols - 1);
            area.open[c] && area.clear[c] >= keep
        };
        let mut points: Vec<[f32; 2]> = Vec::new();
        let jitter = |c: usize, rng: &mut Stream| [(c % cols) as f32 + rng.unit(), (c / cols) as f32 + rng.unit()];
        let mut placed_here: Vec<Object> = Vec::new();
        let try_add = |p: [f32; 2], points: &mut Vec<[f32; 2]>, placed_here: &mut Vec<Object>, out: &[Object], rng: &mut Stream| -> bool {
            if !cell_ok(p) || !free(p, out) || !free(p, placed_here) {
                return false;
            }
            let Some(tag) = pick(&tags, rng) else { return false };
            let dz = m.dz[1].clamp(-0.6, 0.);
            placed_here.push(Object { tag: format!("scen:{tag}"), class: m.class, pos: [ox + p[0], oy + p[1], h(p[0], p[1]) + dz], yaw: rng.range(0., std::f32::consts::TAU) });
            points.push(p);
            true
        };
        if m.clustering < 0.8 {
            let per = (1. / m.clustering.max(0.17)).round().clamp(1., 6.) as usize;
            let parents = want.div_ceil(per);
            // Children spread by the median nearest-neighbour distance, so a
            // clump's spacing matches retail's (trees: 8.6 wu).
            let sigma = m.nearest[1].clamp(1., 12.);
            for _ in 0..parents {
                let Some(&c) = pick(&weights, &mut rng) else { break };
                let centre = jitter(c, &mut rng);
                let mut got = usize::from(try_add(centre, &mut points, &mut placed_here, &out, &mut rng));
                let mut tries = 0;
                while got < per && tries < per * 10 && points.len() < want {
                    tries += 1;
                    let (a, r) = (rng.range(0., std::f32::consts::TAU), sigma * (-2. * (1. - rng.unit()).max(1e-6).ln()).sqrt());
                    if try_add([centre[0] + a.cos() * r, centre[1] + a.sin() * r], &mut points, &mut placed_here, &out, &mut rng) {
                        got += 1;
                    }
                }
            }
        } else {
            let mut tries = 0;
            while points.len() < want && tries < want * 30 {
                tries += 1;
                let Some(&c) = pick(&weights, &mut rng) else { break };
                let p = jitter(c, &mut rng);
                try_add(p, &mut points, &mut placed_here, &out, &mut rng);
            }
        }
        out.extend(placed_here);
    }
    out
}

/// Window pairs and turns drawn before giving up on a walkable crossing.
const DRAWS: u32 = 8;

/// Builds a region of `style` from `sources` (the family's windows) and
/// `models`: two windows drawn from the playable half of the family (at
/// least 55% floor, relief up to the family median), varied, routed,
/// painted and dressed: the first of up to [`DRAWS`] draws whose route
/// crosses walkably, else the one reaching most. The same arguments always
/// build the same region.
pub fn build(style: Style, sources: &[Source], models: &[Model], seed: u64) -> Option<Built> {
    let ground_model = models.iter().find(|m| m.family == style.name())?;
    let scenery_model = models.iter().find(|m| m.family == style.scenery_family())?;
    let family: Vec<&Source> = sources.iter().filter(|s| s.family == style.name()).collect();
    let median = ground_model.relief[2];
    let mut pool: Vec<&Source> = family.iter().copied().filter(|s| s.window.fill >= 0.55 && s.window.relief() <= median).collect();
    if pool.len() < 2 {
        pool = family.clone();
    }
    if pool.is_empty() {
        return None;
    }
    let s32 = (seed ^ (seed >> 32)) as u32;
    let mut rng = Stream::new(s32 ^ 0xa11d_0e5e);
    // Draws until one crosses walkably; else the one reaching most.
    let mut best: Option<(Region, &Source, &Source, [u8; 2], f32)> = None;
    for attempt in 0..DRAWS {
        let ia = rng.next_u32() as usize % pool.len();
        let a = pool[ia];
        // Another window, from another level when the family has one.
        let mut ib = ia;
        for k in 0..16 {
            let j = rng.next_u32() as usize % pool.len();
            if j != ia && (pool[j].map != a.map || k >= 8) {
                ib = j;
                break;
            }
        }
        let b = pool[ib];
        let turns = [(rng.next_u32() % 8) as u8, (rng.next_u32() % 8) as u8];
        let varied = vary(&a.window, &b.window, turns, [ground_model.relief[0], ground_model.relief[4]], s32.wrapping_add(attempt));
        let region = finish(style, &varied, seed);
        let better = best.as_ref().is_none_or(|(r, ..)| (region.route_ok, region.reach) > (r.route_ok, r.reach));
        let done = region.route_ok;
        if better {
            best = Some((region, a, b, turns, varied.relief));
        }
        if done {
            break;
        }
    }
    let (region, a, b, turns, relief) = best?;
    let plan = region_plan(&region);
    let objects = place(style, scenery_model, &Heights(region.heights.clone()), &region.reached, &plan, seed);
    Some(Built { region, objects, sources: vec![(a.map.clone(), a.window.origin, turns[0]), (b.map.clone(), b.window.origin, turns[1])], relief })
}

/// The route's points back at 0.5 wu, from the region's 2 wu route.
fn region_plan(r: &Region) -> Vec<[f32; 2]> {
    let mut out = Vec::new();
    for w in r.route.windows(2) {
        for k in 0..4 {
            let t = k as f32 / 4.;
            out.push([w[0][0] + (w[1][0] - w[0][0]) * t, w[0][1] + (w[1][1] - w[0][1]) * t]);
        }
    }
    if let Some(l) = r.route.last() {
        out.push([l[0], l[1]]);
    }
    out
}

/// The region of ground already varied: routed, pressed, reached, ramped
/// and painted. The ground label for the metrics is the commonest label of
/// the floor samples.
pub fn finish(style: Style, v: &Varied, seed: u64) -> Region {
    let mut h = Heights(v.heights.clone());
    let plan = route_plan(&h, &v.hole);
    let (_, bed_mask) = press_route(&mut h, &plan);
    let (reach, route, route_ok) = settle(&mut h, &plan, &[], &bed_mask);
    let mut counts = [0usize; 8];
    v.ground.iter().zip(&v.hole).filter(|(_, o)| !**o).for_each(|(g, _)| counts[usize::from(*g).min(7)] += 1);
    let ground = (0..8).max_by_key(|&g| counts[g]).unwrap_or(0) as u8;
    Region {
        patches: paint(&h, &v.hole, &v.ground, style, seed),
        instances: Vec::new(),
        route,
        ground,
        reach: reach.share(),
        route_ok,
        heights: h.0,
        reached: reach.reached,
    }
}

/// A source window as a region with no variation: holes filled, routed and
/// pressed the same way, for the retail side of the score.
pub fn source_region(style: Style, w: &Window, seed: u64) -> Region {
    let (heights, hole) = fill(w);
    let relief = floor_relief(&heights, &hole).0;
    finish(style, &Varied { heights, ground: w.ground.clone(), hole, relief }, seed)
}

#[cfg(test)]
#[path = "retail_ground_tests.rs"]
mod tests;
