//! The `shade` layer (docs/rewrites/native-render/lighting/lighting-tiers.md,
//! "Retail: the shade layer"): per sun, the sun's edge on a page as a
//! signed distance and a penumbra width, at the page's shade density over
//! its crop, so the arm rebuilds the edge at the screen's resolution.
//!
//! For each covered shade texel, in order ("The bake's steps"):
//!
//! 1. **Hard rays**: one ray from the texel's centre on its triangle,
//!    lifted along the triangle's normal by [`SunParams::lift`], to the
//!    disc's centre: lit, or blocked with the blocker's distance `t`. A
//!    first hit that is a back face nearer than one page texel (at most
//!    [`MAX_VOID_DISTANCE`]) is void, and the texel takes its chart
//!    neighbours' answer, as [`crate::sun::fill_void`] does for `V`. A back
//!    face farther off means the ray started inside a solid, which is
//!    contact: `t` is 0.
//! 2. **Bisect**: where two neighbours of a chart differ, [`BISECT_RAYS`]
//!    rays halve the segment between their centres, so the edge is known
//!    to 1/32 of a shade texel; the edge point keeps the blocked side's `t`.
//! 3. **Distance**: the exact distance to the nearest edge point of the
//!    texel's chart, clamped at [`SPREAD`], signed by the texel's answer.
//! 4. **Penumbra**: `p = t tan(radius) / max(dot(n, sun), COS_FLOOR)` at
//!    that edge point, in shade texels.
//! 5. **Soft texels**: where `p` passes `SPREAD`, `p` is `SPREAD` and `d`
//!    the one the arm turns into `V` (bilinear over the page's texels of
//!    the chart).
//! 6. **Thin casters**: a page texel whose rebuilt shade, averaged over its
//!    16 footprint points, parts from its `V` by over [`THIN_BAR`], and from
//!    a stratified trace ([`recheck`]) too, makes each shade texel in it
//!    soft, at its `V`.
//!
//! Uncovered texels of the crop take their neighbours' within the gutter.
//! A soft texel stores `p` as 255 and no other does, so a layer the density
//! picker halves ([`halve`]) knows its soft texels.
//!
//! The density a page takes ("Density per page") is [`wanted_density`],
//! one texel where `V` is one value; [`pick`] drops pages a step at a time
//! until the BSP's bundle fits its byte limit.
use crate::finish::{GUTTER, MIP_FLOOR};
use crate::flat::{self, Ray, Record};
use crate::gpu::BATCH;
use crate::receivers::{self, Mesh, MeshTri, NONE, Page};
use crate::sun::{MAX_VOID_DISTANCE, SunParams};
use crate::{V3, add, dot, scale, unit};
use content::lightmap_bundle::irradiance::{shade_of, soft_texel, unorm_pack, unorm_pair};
use content::lightmap_bundle::{self as lm, Shade};

/// Shade texels on each side of an edge the distance spans.
pub const SPREAD: f32 = lm::SHADE_SPREAD;
/// Rays a bisected edge traces: the segment between two texel centres
/// halved five times.
pub const BISECT_RAYS: u32 = 5;
/// The least `dot(n, sun)` the penumbra divides by.
pub const COS_FLOOR: f32 = 0.2;
/// A page takes the least density that brings a shade texel under this
/// many world units.
pub const TEXEL_TARGET: f32 = 0.02;
/// How far a page texel's rebuilt shade may part from its `V` before the
/// texel is soft.
pub const THIN_BAR: f32 = 0.1;
/// The bundle bytes a BSP may hold on the Mac (lighting-tiers.md,
/// "Budget").
pub const BYTE_LIMIT: u64 = 192 << 20;
/// The largest `p` a texel that is not soft stores, so 255 marks a soft
/// texel.
const HARD_P: f32 = 254.0 / 255.0;

/// What a batch of rays hit, in order (`gpu::Tracer::trace`).
pub type Trace<'a> = &'a dyn Fn(&[Ray]) -> Vec<Record>;

/// Where a page's shade layer lies: the crop, `[x, y, width, height]` in
/// page texels, and the shade texels a page texel on each axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    pub crop: [u32; 4],
    pub density: u32,
}

impl Frame {
    /// The layer's size in shade texels.
    pub fn size(&self) -> [u32; 2] {
        [self.crop[2] * self.density, self.crop[3] * self.density]
    }

    /// The page coordinates (`[0, 1]` over the page) of shade-space point
    /// `s`, whose texel `i` has its centre at `i + 0.5`.
    pub fn uv(&self, page: [u32; 2], s: [f32; 2]) -> [f32; 2] {
        let d = self.density as f32;
        [
            (self.crop[0] as f32 + s[0] / d) / page[0] as f32,
            (self.crop[1] as f32 + s[1] / d) / page[1] as f32,
        ]
    }
}

/// The bounding rectangle of `page`'s covered texels and [`GUTTER`] texels
/// around it, clamped to the page; `None` for a page with none covered.
pub fn crop(page: &Page) -> Option<[u32; 4]> {
    let [w, h] = page.size;
    let (mut x0, mut y0, mut x1, mut y1) = (u32::MAX, u32::MAX, 0, 0);
    for (i, t) in page.texels.iter().enumerate() {
        if t.covered() {
            let (x, y) = (i as u32 % w, i as u32 / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
    }
    if x0 == u32::MAX {
        return None;
    }
    let g = GUTTER as u32;
    let (x0, y0) = (x0.saturating_sub(g), y0.saturating_sub(g));
    let (x1, y1) = ((x1 + g).min(w - 1), (y1 + g).min(h - 1));
    Some([x0, y0, x1 - x0 + 1, y1 - y0 + 1])
}

/// The median world size of `page`'s covered texels
/// ([`receivers::texel_world_size`]); `None` for a page with none.
pub fn texel_world(mesh: &Mesh, page: &Page) -> Option<f32> {
    let mut sizes: Vec<f32> = page
        .texels
        .iter()
        .filter(|t| t.covered())
        .filter_map(|t| receivers::texel_world_size(&mesh.tris[t.tri as usize], page.size))
        .filter(|s| s.is_finite())
        .collect();
    if sizes.is_empty() {
        return None;
    }
    let mid = sizes.len() / 2;
    sizes.select_nth_unstable_by(mid, f32::total_cmp);
    Some(sizes[mid])
}

/// "Density per page", rule 2: the least of [`lm::SHADE_DENSITIES`] that
/// brings a page texel of `texel_world` units under [`TEXEL_TARGET`], at
/// most `cap` and the density that keeps the crop's longer edge within
/// [`lm::MAX_EDGE`] (at least 1).
pub fn wanted_density(texel_world: f32, cap: u32, crop: [u32; 4]) -> u32 {
    let mut best = 1;
    for d in lm::SHADE_DENSITIES {
        if d > cap.max(1) || crop[2].max(crop[3]) * d > lm::MAX_EDGE {
            break;
        }
        best = d;
        if texel_world / (d as f32) < TEXEL_TARGET {
            break;
        }
    }
    best
}

/// One page's shade layers as baked, mip 0 only ([`with_mips`] adds the
/// rest once [`pick`] has settled the density).
#[derive(Clone, Debug, PartialEq)]
pub struct Baked {
    pub shade: Shade,
    /// Shade texels a page texel; 0 for a one-texel layer.
    pub density: u32,
    /// The suns' edges, in page texels: the bisected pairs over the density.
    pub edge: f32,
}

/// `page`'s shade layers, one a sun of `suns` with its `V` in
/// `visibility` (row-major over the page, as `sun::visibility_pages`
/// gives it), at the density [`wanted_density`] picks under `cap`; one
/// texel a sun where every sun's `V` is one value over the page. `None`
/// for a page with nothing covered or no sun.
pub fn bake_page(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    cap: u32,
) -> Option<Baked> {
    if suns.is_empty() {
        return None;
    }
    let crop = crop(page)?;
    let first = page.texels.iter().position(|t| t.covered())?;
    let uniform = visibility.iter().all(|v| {
        page.texels
            .iter()
            .zip(v.iter())
            .all(|(t, &x)| !t.covered() || x == v[first])
    });
    if uniform {
        let layers = visibility.iter().map(|v| vec![unorm_pack(soft_texel(v[first]))]).collect();
        return Some(Baked {
            shade: Shade {
                crop,
                width: 1,
                height: 1,
                mips: vec![layers],
            },
            density: 0,
            edge: 0.0,
        });
    }
    let density = texel_world(mesh, page).map_or(1, |s| wanted_density(s, cap, crop));
    Some(bake_at(trace, mesh, page, visibility, suns, Frame { crop, density }))
}

/// [`bake_page`] at a given frame, whatever `V` holds.
pub fn bake_at(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    visibility: &[&[f32]],
    suns: &[SunParams],
    frame: Frame,
) -> Baked {
    let cells = rasterise(mesh, page, &frame);
    let mut edges = 0usize;
    let layers = suns
        .iter()
        .zip(visibility)
        .map(|(sun, v)| {
            let (layer, n) = sun_layer(trace, mesh, page, &frame, &cells, v, sun);
            edges += n;
            layer
        })
        .collect();
    let [width, height] = frame.size();
    Baked {
        shade: Shade {
            crop: frame.crop,
            width,
            height,
            mips: vec![layers],
        },
        density: frame.density,
        edge: edges as f32 / frame.density as f32,
    }
}

/// A shade texel's receiver: a triangle and the barycentrics of its
/// centre, or no triangle.
#[derive(Clone, Copy)]
struct Cell {
    tri: u32,
    w: [f32; 3],
}

const EMPTY: Cell = Cell {
    tri: NONE,
    w: [0.0; 3],
};

/// A point on a triangle a ray leaves from.
struct Point {
    position: V3,
    flat: V3,
    normal: V3,
}

fn point(t: &MeshTri, w: [f32; 3]) -> Option<Point> {
    let flat = t.flat_normal()?;
    let p = t.v.map(|v| v.position);
    let position = add(add(scale(p[0], w[0]), scale(p[1], w[1])), scale(p[2], w[2]));
    Some(Point {
        position,
        flat,
        normal: receivers::smooth_normal(t, flat, w),
    })
}

/// The receivers at the shade texels' centres: of the page's triangles
/// whose UVs hold a centre, the last.
fn rasterise(mesh: &Mesh, page: &Page, f: &Frame) -> Vec<Cell> {
    let [w, h] = f.size();
    let mut cells = vec![EMPTY; w as usize * h as usize];
    let d = f.density as f32;
    for (i, t) in mesh.tris.iter().enumerate() {
        if t.page != page.index || t.flat_normal().is_none() || receivers::bary(t, [0.0; 2]).is_none() {
            continue;
        }
        let s = t.v.map(|v| {
            [
                (v.uv[0] * page.size[0] as f32 - f.crop[0] as f32) * d,
                (v.uv[1] * page.size[1] as f32 - f.crop[1] as f32) * d,
            ]
        });
        let span = |k: usize, n: u32| {
            let lo = s.iter().map(|q| q[k]).fold(f32::INFINITY, f32::min);
            let hi = s.iter().map(|q| q[k]).fold(f32::NEG_INFINITY, f32::max);
            let (a, b) = ((lo - 0.5).ceil().max(0.0), (hi - 0.5).floor().min(n as f32 - 1.0));
            (a <= b).then_some((a as u32, b as u32))
        };
        let (Some((x0, x1)), Some((y0, y1))) = (span(0, w), span(1, h)) else {
            continue;
        };
        for y in y0..=y1 {
            for x in x0..=x1 {
                let q = f.uv(page.size, [x as f32 + 0.5, y as f32 + 0.5]);
                if let Some(b) = receivers::bary(t, q)
                    && b.iter().all(|&v| v >= -1e-6)
                {
                    cells[(y * w + x) as usize] = Cell { tri: i as u32, w: b };
                }
            }
        }
    }
    cells
}

/// A hard ray's answer.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Hard {
    Empty,
    Lit,
    /// Blocked, the blocker this far along the ray.
    Blocked(f32),
    Void,
}

impl Hard {
    fn lit(self) -> bool {
        self == Hard::Lit
    }
}

/// The hit's answer: a back face nearer than `near` is void, a farther
/// one contact.
fn outcome(rec: &Record, near: f32) -> Hard {
    match rec.hit() {
        None => Hard::Lit,
        Some(h) if !h.front && h.t < near => Hard::Void,
        Some(h) if !h.front => Hard::Blocked(0.0),
        Some(h) => Hard::Blocked(h.t),
    }
}

/// The ray from `p` to the sun, or its answer without one: facing away by
/// the smooth normal is blocked, facing the sun by it but not by the
/// triangle's plane void (as `sun::texel_rays`).
fn ray(p: &Point, d: V3, lift: f32) -> Result<Ray, Hard> {
    if dot(d, p.normal) <= 0.0 {
        return Err(Hard::Blocked(0.0));
    }
    if dot(d, p.flat) <= 0.0 {
        return Err(Hard::Void);
    }
    Ok(Ray::new(add(p.position, scale(p.flat, lift)), d, flat::FAR))
}

/// The distance under which a back face makes a ray from triangle `t`
/// void: one page texel, at most [`MAX_VOID_DISTANCE`].
fn near_of(t: &MeshTri, page: &Page) -> f32 {
    receivers::texel_world_size(t, page.size)
        .unwrap_or(0.0)
        .min(MAX_VOID_DISTANCE)
}

/// A pair of neighbours that differ, bisected: shade-space points on the
/// lit and blocked sides, the blocked side's `t`, and the two triangles.
struct Edge {
    lit: [f32; 2],
    dark: [f32; 2],
    t: f32,
    tris: [u32; 2],
    chart: u32,
}

/// The point at UV `q` on whichever of `tris` holds it best.
fn point_at(mesh: &Mesh, tris: [u32; 2], q: [f32; 2]) -> Option<(Point, u32)> {
    let mut best: Option<(f32, u32, [f32; 3])> = None;
    for k in tris {
        if let Some(b) = receivers::bary(&mesh.tris[k as usize], q) {
            let m = b[0].min(b[1]).min(b[2]);
            if best.is_none_or(|(bm, _, _)| m > bm) {
                best = Some((m, k, b));
            }
        }
    }
    let (_, k, b) = best?;
    Some((point(&mesh.tris[k as usize], b)?, k))
}

/// One sun's layer over the frame, and how many neighbour pairs it
/// bisected.
fn sun_layer(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    f: &Frame,
    cells: &[Cell],
    v: &[f32],
    sun: &SunParams,
) -> (Vec<[u8; 2]>, usize) {
    let [w, h] = f.size().map(|s| s as usize);
    let n = w * h;
    let d = unit(sun.direction).expect("a sun direction");
    let tan = sun.radius_degrees.to_radians().tan();
    let chart = |i: usize| mesh.tris[cells[i].tri as usize].chart;
    let covered = |i: usize| cells[i].tri != NONE;

    // 1. Hard rays, a batch at a time.
    let mut hard = vec![Hard::Empty; n];
    let mut start = 0;
    while start < n {
        let end = (start + BATCH).min(n);
        let (mut rays, mut who) = (Vec::new(), Vec::new());
        for i in start..end {
            let c = cells[i];
            if c.tri == NONE {
                continue;
            }
            match point(&mesh.tris[c.tri as usize], c.w)
                .ok_or(Hard::Void)
                .and_then(|p| ray(&p, d, sun.lift))
            {
                Ok(r) => {
                    rays.push(r);
                    who.push(i);
                }
                Err(answer) => hard[i] = answer,
            }
        }
        if !rays.is_empty() {
            for (i, rec) in who.into_iter().zip(trace(&rays)) {
                hard[i] = outcome(&rec, near_of(&mesh.tris[cells[i].tri as usize], page));
            }
        }
        start = end;
    }
    fill_void(&mut hard, cells, mesh, [w, h]);

    // 2. Bisect each pair of neighbours of a chart that differ.
    let centre = |i: usize| [(i % w) as f32 + 0.5, (i / w) as f32 + 0.5];
    let mut edges: Vec<Edge> = Vec::new();
    for i in 0..n {
        if !covered(i) {
            continue;
        }
        let (x, y) = (i % w, i / w);
        for j in [(x + 1 < w).then_some(i + 1), (y + 1 < h).then_some(i + w)].into_iter().flatten() {
            if !covered(j) || chart(j) != chart(i) || hard[i].lit() == hard[j].lit() {
                continue;
            }
            let (l, k) = if hard[i].lit() { (i, j) } else { (j, i) };
            let t = match hard[k] {
                Hard::Blocked(t) => t,
                _ => 0.0,
            };
            edges.push(Edge {
                lit: centre(l),
                dark: centre(k),
                t,
                tris: [cells[l].tri, cells[k].tri],
                chart: chart(i),
            });
        }
    }
    for _ in 0..BISECT_RAYS {
        for block in edges.chunks_mut(BATCH) {
            let mut answers = vec![Hard::Empty; block.len()];
            let (mut rays, mut who) = (Vec::new(), Vec::new());
            for (k, e) in block.iter().enumerate() {
                let m = [0.5 * (e.lit[0] + e.dark[0]), 0.5 * (e.lit[1] + e.dark[1])];
                match point_at(mesh, e.tris, f.uv(page.size, m)) {
                    None => answers[k] = Hard::Void,
                    Some((p, tri)) => match ray(&p, d, sun.lift) {
                        Ok(r) => {
                            rays.push(r);
                            who.push((k, tri));
                        }
                        Err(answer) => answers[k] = answer,
                    },
                }
            }
            if !rays.is_empty() {
                for ((k, tri), rec) in who.into_iter().zip(trace(&rays)) {
                    answers[k] = outcome(&rec, near_of(&mesh.tris[tri as usize], page));
                }
            }
            for (e, a) in block.iter_mut().zip(answers) {
                let m = [0.5 * (e.lit[0] + e.dark[0]), 0.5 * (e.lit[1] + e.dark[1])];
                match a {
                    Hard::Lit => e.lit = m,
                    // Void inside a bisect is a point inside a solid: shade
                    // at contact.
                    Hard::Blocked(t) => (e.dark, e.t) = (m, t),
                    Hard::Void | Hard::Empty => (e.dark, e.t) = (m, 0.0),
                }
            }
        }
    }
    let seeds: Vec<([f32; 2], f32, u32)> = edges
        .iter()
        .map(|e| ([0.5 * (e.lit[0] + e.dark[0]), 0.5 * (e.lit[1] + e.dark[1])], e.t, e.chart))
        .collect();
    let edge_count = edges.len();
    drop(edges);

    // 3 to 5. Distance, penumbra and soft texels.
    let buckets = Buckets::new(&seeds, [w, h]);
    let reach = SPREAD.ceil() as i64 + 1;
    let shade_size = [page.size[0] * f.density, page.size[1] * f.density];
    let mut rg = vec![[0.0f32; 2]; n];
    for i in 0..n {
        if !covered(i) {
            continue;
        }
        let c = centre(i);
        let mut best: Option<(f32, f32)> = None;
        let (cx, cy) = (c[0].floor() as i64, c[1].floor() as i64);
        for by in (cy - reach).max(0)..=(cy + reach).min(h as i64 - 1) {
            for bx in (cx - reach).max(0)..=(cx + reach).min(w as i64 - 1) {
                for &s in buckets.at(bx as usize, by as usize) {
                    let (at, t, ch) = seeds[s as usize];
                    if ch != chart(i) {
                        continue;
                    }
                    let d2 = (at[0] - c[0]).powi(2) + (at[1] - c[1]).powi(2);
                    if best.is_none_or(|(b, _)| d2 < b) {
                        best = Some((d2, t));
                    }
                }
            }
        }
        let tri = &mesh.tris[cells[i].tri as usize];
        let (dist, p) = match best {
            Some((d2, t)) if d2.sqrt() < SPREAD => {
                let normal = point(tri, cells[i].w).map_or([0.0, 0.0, 1.0], |p| p.normal);
                let texel = receivers::texel_world_size(tri, shade_size).unwrap_or(0.0);
                let p = if texel > 0.0 {
                    t * tan / dot(normal, d).max(COS_FLOOR) / texel
                } else {
                    0.0
                };
                (d2.sqrt(), p)
            }
            _ => (SPREAD, 0.0),
        };
        if p > SPREAD {
            let base = base_coords(f, c);
            let vv = v_at(page, v, tri.chart, base);
            rg[i] = soft_texel(vv);
        } else {
            let sd = if hard[i].lit() { dist } else { -dist };
            rg[i] = [0.5 + sd / (2.0 * SPREAD), (p / SPREAD).min(HARD_P)];
        }
    }

    // 6. Thin casters: decided on the layer as it stands, then applied.
    let have: Vec<bool> = (0..n).map(covered).collect();
    let mut thin: Vec<(usize, f32)> = Vec::new();
    let px = page.size[0];
    for by in f.crop[1]..f.crop[1] + f.crop[3] {
        for bx in f.crop[0]..f.crop[0] + f.crop[2] {
            let b = (by * px + bx) as usize;
            if !page.texels[b].covered() {
                continue;
            }
            let (mut sum, mut count) = (0.0f32, 0u32);
            for k in 0..receivers::FOOTPRINT {
                let at = [
                    bx as f32 + ((k % 4) as f32 + 0.5) / 4.0,
                    by as f32 + ((k / 4) as f32 + 0.5) / 4.0,
                ];
                let s = [
                    (at[0] - f.crop[0] as f32) * f.density as f32,
                    (at[1] - f.crop[1] as f32) * f.density as f32,
                ];
                if let Some(x) = sample(&rg, &have, [w, h], s) {
                    sum += shade_of(x, 1.0, 0.0);
                    count += 1;
                }
            }
            if count > 0 && (sum / count as f32 - v[b]).abs() > THIN_BAR {
                thin.push((b, sum / count as f32));
            }
        }
    }
    // `V`'s 64 rays put each footprint point's four in one quarter of the
    // disc, so at an edge the layer resolves `V` errs by up to 0.2: a
    // candidate stands only if a stratified trace agrees.
    let checked = recheck(trace, mesh, page, &thin, d, sun);
    let thin: Vec<(usize, f32)> = thin
        .iter()
        .zip(checked)
        .filter(|&(&(_, mean), at)| at.is_some_and(|at| (mean - at).abs() > THIN_BAR))
        .map(|(&(b, _), _)| (b, v[b]))
        .collect();
    let dd = f.density as usize;
    for (b, vb) in thin {
        let (bx, by) = (b % px as usize - f.crop[0] as usize, b / px as usize - f.crop[1] as usize);
        for sy in by * dd..(by + 1) * dd {
            for sx in bx * dd..(bx + 1) * dd {
                let j = sy * w + sx;
                if have[j] {
                    rg[j] = soft_texel(vb);
                }
            }
        }
    }

    // The gutter, then the bytes.
    fill_gutter(&mut rg, have, [w, h], GUTTER * dd + 1);
    (rg.iter().map(|&x| unorm_pack(x)).collect(), edge_count)
}

/// Disc samples each footprint point traces in [`recheck`].
pub const RECHECK_DISC: usize = 16;

/// The visibility of each page texel of `candidates` (its index first) by
/// a stratified trace: [`RECHECK_DISC`] rays over the disc from each of
/// its 16 footprint points, on a Fibonacci spiral turned a sixteenth of a
/// turn a point, lifted and answered as `sun::visibility` answers (below
/// the smooth normal's plane blocked, below the triangle's void, a back
/// face nearer than one texel void). `None` where every ray is void.
fn recheck(
    trace: Trace<'_>,
    mesh: &Mesh,
    page: &Page,
    candidates: &[(usize, f32)],
    d: V3,
    sun: &SunParams,
) -> Vec<Option<f32>> {
    let (e1, e2) = crate::sun::frame(d);
    let tan = sun.radius_degrees.to_radians().tan();
    let golden = std::f32::consts::PI * (3.0 - 5f32.sqrt());
    let per = receivers::FOOTPRINT * RECHECK_DISC;
    // Per candidate: rays seen open and rays counted.
    let mut counts = vec![(0u32, 0u32); candidates.len()];
    let near: Vec<f32> = candidates
        .iter()
        .map(|&(b, _)| near_of(&mesh.tris[page.texels[b].tri as usize], page))
        .collect();
    let group = (BATCH / per).max(1);
    for (g, block) in candidates.chunks(group).enumerate() {
        let (mut rays, mut who) = (Vec::new(), Vec::new());
        for (j, &(b, _)) in block.iter().enumerate() {
            let c = g * group + j;
            let texel = &page.texels[b];
            let (x, y) = (b as u32 % page.size[0], b as u32 / page.size[0]);
            for k in 0..receivers::FOOTPRINT {
                let p = receivers::footprint_at(mesh, page, x, y, k);
                let turn = std::f32::consts::TAU * k as f32 / receivers::FOOTPRINT as f32;
                for s in 0..RECHECK_DISC {
                    let r = tan * ((s as f32 + 0.5) / RECHECK_DISC as f32).sqrt();
                    let a = turn + golden * s as f32;
                    let Some(dir) = unit(add(d, add(scale(e1, r * a.cos()), scale(e2, r * a.sin())))) else {
                        continue;
                    };
                    if dot(dir, texel.normal) <= 0.0 {
                        counts[c].1 += 1;
                        continue;
                    }
                    if dot(dir, texel.flat) <= 0.0 {
                        continue;
                    }
                    rays.push(Ray::new(add(p, scale(texel.flat, sun.lift)), dir, flat::FAR));
                    who.push(c);
                }
            }
        }
        if rays.is_empty() {
            continue;
        }
        for (c, rec) in who.into_iter().zip(trace(&rays)) {
            match rec.hit() {
                None => counts[c] = (counts[c].0 + 1, counts[c].1 + 1),
                Some(h) if !h.front && h.t < near[c] => {}
                Some(_) => counts[c].1 += 1,
            }
        }
    }
    counts
        .into_iter()
        .map(|(open, all)| (all > 0).then(|| open as f32 / all as f32))
        .collect()
}

/// Shade-space point `s`'s page texel coordinates (texel `k` spans
/// `k..k + 1`).
fn base_coords(f: &Frame, s: [f32; 2]) -> [f32; 2] {
    let d = f.density as f32;
    [f.crop[0] as f32 + s[0] / d, f.crop[1] as f32 + s[1] / d]
}

/// `V` at page texel coordinates `b`, bilinear over the covered texels of
/// `chart`; the texel `b` is in where none of the four is.
fn v_at(page: &Page, v: &[f32], chart: u32, b: [f32; 2]) -> f32 {
    let [w, h] = page.size;
    let fx = (b[0] - 0.5).clamp(0.0, (w - 1) as f32);
    let fy = (b[1] - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (fx.floor() as u32, fy.floor() as u32);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
    let (mut sum, mut total) = (0.0f32, 0.0f32);
    for (x, y, k) in [
        (x0, y0, (1.0 - ax) * (1.0 - ay)),
        (x1, y0, ax * (1.0 - ay)),
        (x0, y1, (1.0 - ax) * ay),
        (x1, y1, ax * ay),
    ] {
        let i = (y * w + x) as usize;
        let t = &page.texels[i];
        if k > 0.0 && t.covered() && t.chart == chart {
            sum += k * v[i];
            total += k;
        }
    }
    if total > 0.0 {
        return sum / total;
    }
    let (x, y) = ((b[0].max(0.0) as u32).min(w - 1), (b[1].max(0.0) as u32).min(h - 1));
    v[(y * w + x) as usize]
}

/// `[d, p]` at shade-space point `s`, bilinear over the texels that hold
/// data; `None` where none of the four does.
fn sample(rg: &[[f32; 2]], have: &[bool], size: [usize; 2], s: [f32; 2]) -> Option<[f32; 2]> {
    let [w, h] = size;
    let fx = (s[0] - 0.5).clamp(0.0, (w - 1) as f32);
    let fy = (s[1] - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (fx.floor() as usize, fy.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (ax, ay) = (fx - x0 as f32, fy - y0 as f32);
    let (mut sum, mut total) = ([0.0f32; 2], 0.0f32);
    for (x, y, k) in [
        (x0, y0, (1.0 - ax) * (1.0 - ay)),
        (x1, y0, ax * (1.0 - ay)),
        (x0, y1, (1.0 - ax) * ay),
        (x1, y1, ax * ay),
    ] {
        let i = y * w + x;
        if k > 0.0 && have[i] {
            sum = [sum[0] + k * rg[i][0], sum[1] + k * rg[i][1]];
            total += k;
        }
    }
    (total > 0.0).then(|| [sum[0] / total, sum[1] / total])
}

/// Gives each void texel the answer most of its chart neighbours give
/// (blocked on a tie, at their mean `t`), spreading inwards until none is
/// left; a chart with no answer at all is blocked at contact.
fn fill_void(hard: &mut [Hard], cells: &[Cell], mesh: &Mesh, size: [usize; 2]) {
    let [w, h] = size;
    let chart = |i: usize| mesh.tris[cells[i].tri as usize].chart;
    loop {
        let mut write = Vec::new();
        for i in 0..w * h {
            if hard[i] != Hard::Void {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let (mut lit, mut blocked, mut t) = (0u32, 0u32, 0.0f32);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = yy * w + xx;
                    if cells[j].tri == NONE || chart(j) != chart(i) {
                        continue;
                    }
                    match hard[j] {
                        Hard::Lit => lit += 1,
                        Hard::Blocked(b) => {
                            blocked += 1;
                            t += b;
                        }
                        _ => {}
                    }
                }
            }
            if lit + blocked > 0 {
                let answer = if lit > blocked {
                    Hard::Lit
                } else {
                    Hard::Blocked(t / blocked as f32)
                };
                write.push((i, answer));
            }
        }
        if write.is_empty() {
            break;
        }
        for (i, a) in write {
            hard[i] = a;
        }
    }
    for x in hard.iter_mut().filter(|x| **x == Hard::Void) {
        *x = Hard::Blocked(0.0);
    }
}

/// Spreads `[d, p]` from the texels that have it into the rest, `passes`
/// rings deep; what is left is lit.
fn fill_gutter(rg: &mut [[f32; 2]], mut have: Vec<bool>, size: [usize; 2], passes: usize) {
    let [w, h] = size;
    for _ in 0..passes {
        let mut write = Vec::new();
        for i in 0..w * h {
            if have[i] {
                continue;
            }
            let (x, y) = (i % w, i / w);
            let (mut sum, mut count) = ([0.0f32; 2], 0u32);
            for yy in y.saturating_sub(1)..=(y + 1).min(h - 1) {
                for xx in x.saturating_sub(1)..=(x + 1).min(w - 1) {
                    let j = yy * w + xx;
                    if have[j] {
                        sum = [sum[0] + rg[j][0], sum[1] + rg[j][1]];
                        count += 1;
                    }
                }
            }
            if count > 0 {
                write.push((i, [sum[0] / count as f32, sum[1] / count as f32]));
            }
        }
        if write.is_empty() {
            break;
        }
        for (i, x) in write {
            rg[i] = x;
            have[i] = true;
        }
    }
    for (x, _) in rg.iter_mut().zip(&have).filter(|(_, h)| !**h) {
        *x = [1.0, 0.0];
    }
}

/// The edge points under each shade texel, for the distance's search.
struct Buckets {
    width: usize,
    start: Vec<u32>,
    items: Vec<u32>,
}

impl Buckets {
    fn new(seeds: &[([f32; 2], f32, u32)], size: [usize; 2]) -> Self {
        let [w, h] = size;
        let cell = |at: [f32; 2]| {
            let x = (at[0].max(0.0) as usize).min(w - 1);
            let y = (at[1].max(0.0) as usize).min(h - 1);
            y * w + x
        };
        let mut start = vec![0u32; w * h + 1];
        for s in seeds {
            start[cell(s.0) + 1] += 1;
        }
        for j in 0..w * h {
            start[j + 1] += start[j];
        }
        let mut next = start.clone();
        let mut items = vec![0u32; seeds.len()];
        for (k, s) in seeds.iter().enumerate() {
            let c = cell(s.0);
            items[next[c] as usize] = k as u32;
            next[c] += 1;
        }
        Self { width: w, start, items }
    }

    fn at(&self, x: usize, y: usize) -> &[u32] {
        let j = y * self.width + x;
        &self.items[self.start[j] as usize..self.start[j + 1] as usize]
    }
}

/// The texels a mip chain of a `w` by `h` layer holds, down to the level
/// whose shorter edge is [`MIP_FLOOR`] (as `finish` stops the base
/// layers).
fn chain_texels(mut w: u64, mut h: u64) -> u64 {
    let mut n = w * h;
    while (w.min(h) >> 1) >= MIP_FLOOR as u64 {
        (w, h) = (w >> 1, h >> 1);
        n += w * h;
    }
    n
}

/// The bytes a page's shade layers hold over `crop` at `density` (0: one
/// texel) for `suns` suns, every mip.
pub fn layer_bytes(crop: [u32; 4], density: u32, suns: usize) -> u64 {
    let (w, h) = if density == 0 {
        (1, 1)
    } else {
        (u64::from(crop[2] * density), u64::from(crop[3] * density))
    };
    chain_texels(w, h) * lm::SHADE_TEXEL_BYTES * suns as u64
}

/// A page's shade as the picker weighs it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Want {
    pub crop: [u32; 4],
    /// The density it was baked at; 0 for one texel.
    pub density: u32,
    /// Its edges in page texels ([`Baked::edge`]).
    pub edge: f32,
}

/// "Density per page", rule 3: while the layers of `wants` for `suns` suns
/// pass `budget` bytes, the page with the least edge length a byte (the
/// first in page order of equals) drops one step; a page at density 1 or
/// one texel drops no further. Returns each page's density.
pub fn pick(wants: &[Want], suns: usize, budget: u64) -> Vec<u32> {
    let mut d: Vec<u32> = wants.iter().map(|w| w.density).collect();
    loop {
        let total: u64 = wants.iter().zip(&d).map(|(w, &d)| layer_bytes(w.crop, d, suns)).sum();
        if total <= budget {
            break;
        }
        let drop = wants
            .iter()
            .zip(&d)
            .enumerate()
            .filter(|(_, (_, d))| **d > 1)
            .map(|(i, (w, &d))| (i, w.edge / layer_bytes(w.crop, d, suns).max(1) as f32))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((i, _)) = drop else { break };
        d[i] /= 2;
    }
    d
}

/// `s` (mip 0 only) at half its density: each texel from the four under
/// it. Where one of them is soft the four's drawn shade is averaged into a
/// soft texel; else their distance and width are averaged and halved into
/// the new texels. One texel or density 1 is left as it is.
pub fn halve(s: &mut Shade) {
    let density = s.width / s.crop[2].max(1);
    if density <= 1 || (s.width, s.height) == (1, 1) {
        return;
    }
    let (sw, w, h) = (s.width as usize, (s.width / 2) as usize, (s.height / 2) as usize);
    let Some(level) = s.mips.first_mut() else { return };
    for layer in level.iter_mut() {
        let mut out = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let four = [(0, 0), (1, 0), (0, 1), (1, 1)].map(|(i, j)| layer[(2 * y + j) * sw + 2 * x + i]);
                out.push(combine(four));
            }
        }
        *layer = out;
    }
    s.mips.truncate(1);
    (s.width, s.height) = (w as u32, h as u32);
}

fn combine(four: [[u8; 2]; 4]) -> [u8; 2] {
    if four.iter().any(|t| t[1] == 255) {
        let v = four.iter().map(|&t| shade_of(unorm_pair(t), 1.0, 0.0)).sum::<f32>() / 4.0;
        return unorm_pack(soft_texel(v));
    }
    let (mut sd, mut p) = (0.0f32, 0.0f32);
    for t in four {
        let [r, g] = unorm_pair(t);
        sd += (r - 0.5) * 2.0 * SPREAD;
        p += g * SPREAD;
    }
    let (sd, p) = (sd / 8.0, p / 8.0);
    unorm_pack([0.5 + sd / (2.0 * SPREAD), (p / SPREAD).min(HARD_P)])
}

/// Adds `s`'s mips below mip 0: box means of `[d, p]`, down to the level
/// whose shorter edge is [`MIP_FLOOR`]. A distance in a mip stays in mip
/// 0's shade texels, which the arm measures in.
pub fn with_mips(s: &mut Shade) {
    s.mips.truncate(1);
    let (mut w, mut h) = (s.width as usize, s.height as usize);
    while (w.min(h) >> 1) >= MIP_FLOOR {
        let (dw, dh) = (w >> 1, h >> 1);
        let last = s.mips.last().expect("mip 0");
        let next: Vec<Vec<[u8; 2]>> = last
            .iter()
            .map(|layer| {
                let mut out = Vec::with_capacity(dw * dh);
                for y in 0..dh {
                    for x in 0..dw {
                        let (x0, x1) = (x * w / dw, ((x + 1) * w).div_ceil(dw).min(w));
                        let (y0, y1) = (y * h / dh, ((y + 1) * h).div_ceil(dh).min(h));
                        let (mut sum, mut n) = ([0.0f32; 2], 0.0f32);
                        for yy in y0..y1 {
                            for xx in x0..x1 {
                                let [r, g] = unorm_pair(layer[yy * w + xx]);
                                sum = [sum[0] + r, sum[1] + g];
                                n += 1.0;
                            }
                        }
                        out.push(unorm_pack([sum[0] / n, sum[1] / n]));
                    }
                }
                out
            })
            .collect();
        s.mips.push(next);
        (w, h) = (dw, dh);
    }
}
