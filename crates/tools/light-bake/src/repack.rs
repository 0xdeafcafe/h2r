//! Repacking retail's charts (docs/engine/native-render/lighting/gpu-lightmaps.md,
//! "Repacked charts"): the same page bytes hold more texels where the
//! retail atlas left them empty.
//!
//! Retail's charts stay whole: no chart is unwrapped again. On each retail
//! page, a chart is an island of triangles whose texel rectangles
//! ([`tri_rect`]) share a texel, grown until no two islands' rectangles
//! share one ([`islands`]); so a retail coordinate's texel names one chart
//! alone, which is what the arm's remap reads
//! (`level_packs::lightmap_bundle::packed`). Each chart is drawn at
//! `target / its retail texels per metre` bundle texels a retail texel,
//! clamped to [`SCALE_RANGE`], and the page's charts are packed by a
//! skyline ([`pack`]) into the bundle page of the same number and size,
//! [`GUTTER`] texels apart. A page whose charts do not fit is drawn at a
//! smaller target for that page; a page whose packed charts hold fewer
//! texels than retail's layout scaled whole keeps that layout ([`Packed::kept`]).
//!
//! The target is the recipe's `texels_per_metre`, or the one whose charts'
//! boxes fill [`FILL`] of the pages' texels ([`fill_target`]).
use crate::bsp::PageSpec;
use crate::receivers::Mesh;
use level_packs::lightmap_bundle::ChartRemap;

/// Metres a world unit (ten feet).
pub const METRES_PER_UNIT: f64 = 3.048;
/// The least and most bundle texels a retail texel a chart takes.
pub const SCALE_RANGE: [f32; 2] = [0.5, 4.0];
/// Bundle texels between two charts and between a chart and the page's
/// edge.
pub const GUTTER: u32 = 2;
/// The share of the pages' texels the default target's chart boxes take
/// (gutters in): the rest is the packer's slack.
pub const FILL: f64 = 0.7;
/// A page with more charts keeps retail's layout: the arm's remap table
/// is one texture row per four charts.
pub const MAX_CHARTS: usize = 4096;

const NONE: u32 = u32::MAX;

/// One chart: an island of a retail page's triangles.
#[derive(Clone, Debug, PartialEq)]
pub struct Island {
    pub page: u32,
    /// Its retail texels, `[x0, y0, x1, y1)`: no other island's share one.
    pub rect: [u32; 4],
    /// Its triangles, indexes into [`Mesh::tris`], ascending.
    pub tris: Vec<usize>,
    /// Square metres of world surface.
    pub world_area: f64,
    /// Retail texels its triangles' UVs cover.
    pub texel_area: f64,
}

impl Island {
    /// Retail texels a metre along the surface; `None` for an island of no
    /// area in the world or on the page.
    pub fn texels_per_metre(&self) -> Option<f64> {
        (self.world_area > 0.0 && self.texel_area > 0.0).then(|| (self.texel_area / self.world_area).sqrt())
    }
}

/// The texels of a page of `size` a triangle's UVs reach, `[x0, y0, x1,
/// y1)`: from the texel of the least coordinate to the texel of the
/// greatest, so two triangles that share a vertex share a texel. `None`
/// for a coordinate that is not finite.
pub fn tri_rect(uv: [[f32; 2]; 3], size: [u32; 2]) -> Option<[u32; 4]> {
    let mut r = [0u32; 4];
    for k in 0..2 {
        let n = size[k].max(1);
        let v = uv.map(|p| p[k] * n as f32);
        if !v.iter().all(|x| x.is_finite()) {
            return None;
        }
        let lo = v.iter().copied().fold(f32::INFINITY, f32::min);
        let hi = v.iter().copied().fold(f32::NEG_INFINITY, f32::max);
        let lo = (lo.floor().max(0.0) as u32).min(n - 1);
        let hi = (hi.floor().max(0.0) as u32).saturating_add(1).min(n).max(lo + 1);
        r[k] = lo;
        r[k + 2] = hi;
    }
    Some(r)
}

fn find(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}

/// Joins the sets of `a` and `b` under the lower root; whether they were
/// apart.
fn union(parent: &mut [usize], a: usize, b: usize) -> bool {
    let (a, b) = (find(parent, a), find(parent, b));
    if a == b {
        return false;
    }
    parent[a.max(b)] = a.min(b);
    true
}

fn world_area(t: &crate::receivers::MeshTri) -> f64 {
    let p = t.v.map(|v| v.position.map(f64::from));
    let e1 = [p[1][0] - p[0][0], p[1][1] - p[0][1], p[1][2] - p[0][2]];
    let e2 = [p[2][0] - p[0][0], p[2][1] - p[0][1], p[2][2] - p[0][2]];
    let c = [e1[1] * e2[2] - e1[2] * e2[1], e1[2] * e2[0] - e1[0] * e2[2], e1[0] * e2[1] - e1[1] * e2[0]];
    let a = 0.5 * (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    if a.is_finite() { a } else { 0.0 }
}

fn texel_area(t: &crate::receivers::MeshTri, size: [u32; 2]) -> f64 {
    let [p, q, r] = t.v.map(|v| v.uv.map(f64::from));
    let a = 0.5 * ((q[0] - p[0]) * (r[1] - p[1]) - (q[1] - p[1]) * (r[0] - p[0])).abs() * f64::from(size[0]) * f64::from(size[1]);
    if a.is_finite() { a } else { 0.0 }
}

/// The charts of retail page `page` (`size` texels) in `mesh`, in the
/// order of their first triangle.
pub fn islands(mesh: &Mesh, page: u32, size: [u32; 2]) -> Vec<Island> {
    let [w, h] = size.map(|v| v.max(1));
    let mut groups: Vec<([u32; 4], Vec<usize>)> = mesh
        .tris
        .iter()
        .enumerate()
        .filter(|(_, t)| t.page == page)
        .filter_map(|(i, t)| Some((tri_rect(t.v.map(|v| v.uv), [w, h])?, vec![i])))
        .collect();
    let mut owner = vec![NONE; (w as usize) * (h as usize)];
    // Stamp every group's rectangle; groups that meet on a texel join.
    // Joined rectangles may meet others, so again until none do.
    loop {
        owner.fill(NONE);
        let mut parent: Vec<usize> = (0..groups.len()).collect();
        let mut joined = false;
        for (g, (r, _)) in groups.iter().enumerate() {
            for y in r[1]..r[3] {
                for x in r[0]..r[2] {
                    let o = &mut owner[y as usize * w as usize + x as usize];
                    if *o == NONE {
                        *o = g as u32;
                    } else {
                        joined |= union(&mut parent, *o as usize, g);
                    }
                }
            }
        }
        if !joined {
            break;
        }
        let before = std::mem::take(&mut groups);
        let mut slot = vec![usize::MAX; before.len()];
        for (g, (r, tris)) in before.into_iter().enumerate() {
            // A root is its set's lowest index, so it comes first.
            let root = find(&mut parent, g);
            if root == g {
                slot[g] = groups.len();
                groups.push((r, tris));
            } else {
                let (rr, tt) = &mut groups[slot[root]];
                *rr = [rr[0].min(r[0]), rr[1].min(r[1]), rr[2].max(r[2]), rr[3].max(r[3])];
                tt.extend(tris);
            }
        }
    }
    let m2 = METRES_PER_UNIT * METRES_PER_UNIT;
    groups
        .into_iter()
        .map(|(rect, mut tris)| {
            tris.sort_unstable();
            let world: f64 = tris.iter().map(|&i| world_area(&mesh.tris[i])).sum();
            let texel: f64 = tris.iter().map(|&i| texel_area(&mesh.tris[i], [w, h])).sum();
            Island { page, rect, tris, world_area: world * m2, texel_area: texel }
        })
        .collect()
}

/// Bundle texels a retail texel for a chart of `tpm` retail texels a
/// metre at `target` bundle texels a metre, times `f`; a chart of no area
/// takes the page's `density` times `f`. Clamped to [`SCALE_RANGE`].
pub fn scale_of(target: f64, tpm: Option<f64>, density: u32, f: f64) -> f32 {
    let s = match tpm {
        Some(t) => f * target / t,
        None => f * f64::from(density),
    };
    let s = if s.is_finite() { s } else { f64::from(SCALE_RANGE[0]) };
    s.clamp(f64::from(SCALE_RANGE[0]), f64::from(SCALE_RANGE[1])) as f32
}

/// A chart's size in bundle texels at scale `s`, as [`ChartRemap::size`].
fn sized(rect: [u32; 4], s: f32) -> [u32; 2] {
    ChartRemap { page: 0, rect, at: [0, 0], scale: s }.size()
}

/// Places boxes of `sizes` in a bin of `bin` texels by the skyline's
/// bottom-left rule, tallest first (then widest, then first listed), with
/// [`GUTTER`] texels between any two boxes and between a box and the bin's
/// edges. Each box's corner, or `None` when one does not fit.
pub fn pack(sizes: &[[u32; 2]], bin: [u32; 2]) -> Option<Vec<[u32; 2]>> {
    // Each box takes a gutter on its right and below; the bin's left and
    // top gutter is the offset.
    let inner = [bin[0].checked_sub(GUTTER)?, bin[1].checked_sub(GUTTER)?];
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by(|&a, &b| sizes[b][1].cmp(&sizes[a][1]).then(sizes[b][0].cmp(&sizes[a][0])).then(a.cmp(&b)));
    // The skyline: (x, y, width) left to right over 0..inner[0].
    let mut sky: Vec<(u32, u32, u32)> = vec![(0, 0, inner[0])];
    let mut out = vec![[0u32; 2]; sizes.len()];
    for i in order {
        let (w, h) = (sizes[i][0].checked_add(GUTTER)?, sizes[i][1].checked_add(GUTTER)?);
        if w > inner[0] || h > inner[1] {
            return None;
        }
        // (top, x): the lowest top, then the leftmost.
        let mut best: Option<(u32, u32)> = None;
        for s in 0..sky.len() {
            let x = sky[s].0;
            if x + w > inner[0] {
                break;
            }
            let mut y = 0;
            let mut j = s;
            while j < sky.len() && sky[j].0 < x + w {
                y = y.max(sky[j].1);
                j += 1;
            }
            if y + h > inner[1] {
                continue;
            }
            if best.is_none_or(|b| (y + h, x) < b) {
                best = Some((y + h, x));
            }
        }
        let (top, x) = best?;
        out[i] = [x + GUTTER, top - h + GUTTER];
        let mut next: Vec<(u32, u32, u32)> = Vec::with_capacity(sky.len() + 2);
        for &(sx, sy, sw) in &sky {
            let end = sx + sw;
            if end <= x || sx >= x + w {
                next.push((sx, sy, sw));
                continue;
            }
            if sx < x {
                next.push((sx, sy, x - sx));
            }
            if end > x + w {
                next.push((x + w, sy, end - (x + w)));
            }
        }
        next.push((x, top, w));
        next.sort_by_key(|s| s.0);
        let mut joined: Vec<(u32, u32, u32)> = Vec::with_capacity(next.len());
        for s in next {
            let level = joined.last().is_some_and(|l| l.1 == s.1 && l.0 + l.2 == s.0);
            match joined.last_mut() {
                Some(last) if level => last.2 += s.2,
                _ => {}
            }
            if !level {
                joined.push(s);
            }
        }
        sky = joined;
    }
    Some(out)
}

/// The target, bundle texels a metre, whose charts' boxes (each chart at
/// [`scale_of`], gutters in) fill [`FILL`] of the pages' texels at
/// `density`; the most [`SCALE_RANGE`] allows where even that does not.
/// 0 when no chart has an area.
pub fn fill_target(found: &[(PageSpec, Vec<Island>)], density: u32) -> f64 {
    let budget: f64 = found
        .iter()
        .map(|(p, _)| f64::from(p.size[0] * density) * f64::from(p.size[1] * density))
        .sum::<f64>()
        * FILL;
    let all: Vec<&Island> = found.iter().flat_map(|(_, i)| i).collect();
    let tpms: Vec<f64> = all.iter().filter_map(|i| i.texels_per_metre()).collect();
    if tpms.is_empty() {
        return 0.0;
    }
    let lo = tpms.iter().copied().fold(f64::INFINITY, f64::min) * f64::from(SCALE_RANGE[0]);
    let hi = tpms.iter().copied().fold(0.0, f64::max) * f64::from(SCALE_RANGE[1]);
    let boxes = |t: f64| -> f64 {
        all.iter()
            .map(|i| {
                let [w, h] = sized(i.rect, scale_of(t, i.texels_per_metre(), density, 1.0));
                f64::from(w + GUTTER) * f64::from(h + GUTTER)
            })
            .sum()
    };
    if boxes(hi) <= budget {
        return hi;
    }
    if boxes(lo) > budget {
        return lo;
    }
    let (mut a, mut b) = (lo, hi);
    for _ in 0..48 {
        let m = (a * b).sqrt();
        if boxes(m) <= budget {
            a = m;
        } else {
            b = m;
        }
    }
    a
}

/// `islands`' places on the bundle page of `spec` at `density`, at
/// `target` or the largest share of it they fit at; `None` where they do
/// not fit at [`SCALE_RANGE`]'s least, are over [`MAX_CHARTS`], or hold
/// fewer texels than retail's layout scaled whole.
fn place_page(islands: &[Island], spec: &PageSpec, density: u32, target: f64) -> Option<Vec<ChartRemap>> {
    if islands.is_empty() || islands.len() > MAX_CHARTS {
        return None;
    }
    let bin = spec.size.map(|v| v * density);
    let tpm: Vec<Option<f64>> = islands.iter().map(Island::texels_per_metre).collect();
    let at = |f: f64| -> Option<Vec<ChartRemap>> {
        let scales: Vec<f32> = tpm.iter().map(|&t| scale_of(target, t, density, f)).collect();
        let sizes: Vec<[u32; 2]> = islands.iter().zip(&scales).map(|(i, &s)| sized(i.rect, s)).collect();
        let places = pack(&sizes, bin)?;
        Some(
            islands
                .iter()
                .zip(scales)
                .zip(places)
                .map(|((i, scale), corner)| ChartRemap { page: spec.index, rect: i.rect, at: corner, scale })
                .collect(),
        )
    };
    let placed = match at(1.0) {
        Some(p) => p,
        None => {
            let mut best = at(0.0)?;
            let (mut lo, mut hi) = (0.0, 1.0);
            for _ in 0..16 {
                let mid = 0.5 * (lo + hi);
                match at(mid) {
                    Some(p) => {
                        best = p;
                        lo = mid;
                    }
                    None => hi = mid,
                }
            }
            best
        }
    };
    let area = |r: [u32; 4]| u64::from(r[2] - r[0]) * u64::from(r[3] - r[1]);
    let packed: u64 = placed.iter().map(|c| area(c.placed())).sum();
    let whole: u64 = islands.iter().map(|i| area(i.rect)).sum::<u64>() * u64::from(density * density);
    (packed >= whole).then_some(placed)
}

/// What [`repack`] made.
#[derive(Clone, Debug)]
pub struct Packed {
    /// The mesh on the bundle's pages: each repacked chart's triangles at
    /// their new coordinates, every other triangle as it was.
    pub mesh: Mesh,
    /// Every repacked chart, page by page in `pages`' order: the bundle's
    /// `packed` list.
    pub charts: Vec<ChartRemap>,
    /// The target the charts were drawn at, bundle texels a metre.
    pub target: f64,
    /// The pages that keep retail's layout, scaled whole.
    pub kept: Vec<u32>,
}

/// Repacks `mesh`'s charts on `pages` (retail sizes) for bundle pages
/// `density` times their size, at `target` bundle texels a metre, or
/// [`fill_target`]'s with `None`. The same inputs give the same output.
pub fn repack(mesh: &Mesh, pages: &[PageSpec], density: u32, target: Option<f32>) -> Packed {
    let density = density.max(1);
    let found: Vec<(PageSpec, Vec<Island>)> = pages.iter().map(|p| (*p, islands(mesh, p.index, p.size))).collect();
    let target = match target {
        Some(t) => f64::from(t),
        None => fill_target(&found, density),
    };
    let mut out = mesh.clone();
    let mut charts = Vec::new();
    let mut kept = Vec::new();
    for (spec, isl) in &found {
        let Some(placed) = place_page(isl, spec, density, target) else {
            kept.push(spec.index);
            continue;
        };
        let bundle = spec.size.map(|v| v * density);
        for (island, c) in isl.iter().zip(&placed) {
            for &i in &island.tris {
                for v in &mut out.tris[i].v {
                    v.uv = c.remap_uv(v.uv, spec.size, bundle);
                }
            }
        }
        charts.extend(placed);
    }
    Packed { mesh: out, charts, target, kept }
}

#[cfg(test)]
mod tests;
