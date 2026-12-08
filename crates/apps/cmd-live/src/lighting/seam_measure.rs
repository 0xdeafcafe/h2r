//! The lightmap seam measure behind `h2 lighting seams`
//! (docs/engine/native-render/lighting/gpu-lightmaps.md, "Seams measured"):
//! for each world edge two retail triangles share, how far the baked
//! bundle's `ambient` luminance and first-sun `V` step across it, against
//! the retail page's own step. The mesh carries retail coordinates; each
//! side's coordinate is mapped onto the bundle page as the arm does
//! (`level_packs::lightmap_bundle::packed::page_uv`).
use level_packs::lightmap_bundle::{Bundle, ChartRemap, Page, Shade, Transfer, packed, rgb9e5_unpack, snorm8_unpack};
use light_bake::receivers::{Mesh, MeshTri, SEAM_NORMAL, SEAM_WELD, Vertex, settle_normal};
use light_bake::{V3, dot};
use std::collections::{BTreeMap, HashMap};

/// Points taken along each edge.
pub const POINTS: usize = 4;
/// How far into each triangle a point is read, in retail texels.
pub const STEP: f32 = 0.25;

/// A retail page's luminance, 0 to 255, row-major, rows top first.
#[derive(Clone, Debug, PartialEq)]
pub struct RetailPage {
    pub size: [u32; 2],
    pub luma: Vec<f32>,
}

impl RetailPage {
    /// From `width` by `height` RGBA bytes (the page through its palette).
    pub fn from_rgba(width: u32, height: u32, rgba: &[u8]) -> Self {
        let luma = rgba
            .chunks_exact(4)
            .map(|p| luminance([f32::from(p[0]), f32::from(p[1]), f32::from(p[2])]))
            .collect();
        Self { size: [width, height], luma }
    }
}

fn luminance(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

/// How an edge's two triangles are placed against each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Link {
    SameChart,
    CrossChart,
    CrossPage,
}

impl Link {
    pub fn name(self) -> &'static str {
        match self {
            Self::SameChart => "same chart",
            Self::CrossChart => "chart to chart, one page",
            Self::CrossPage => "page to page",
        }
    }
}

/// One shared world edge.
#[derive(Clone, Debug)]
pub struct Edge {
    /// The edge's midpoint.
    pub pos: V3,
    pub pages: [u32; 2],
    /// Retail chart numbers (`MeshTri::chart`).
    pub charts: [u32; 2],
    /// Bundle texels a retail texel, each side's chart.
    pub scales: [f32; 2],
    pub link: Link,
    /// Either page has repacked charts in the manifest.
    pub repacked: bool,
    /// Both sides draw the edge at the same retail coordinates.
    pub continuous: bool,
    /// Mean over the points of |difference|: the bundle's ambient
    /// luminance in the page's encoded units (0 to 255), the first sun's drawn shade (its shade layer, else
    /// its baked `V`; 0 to 255), and the retail page's luminance (0 to 255). NaN
    /// where no point could be read.
    pub ambient: f32,
    pub sun: f32,
    pub retail: f32,
    /// Each side's mean: the bundle's ambient luminance `[a, b]`, the
    /// retail page's `[a, b]`, the drawn sun shade `[a, b]` and the baked
    /// sun `V` `[a, b]`, in the same units.
    pub sides: [f32; 8],
}

impl Edge {
    /// The table row this edge counts in.
    pub fn class(&self) -> String {
        format!("{} / {}", self.link.name(), if self.repacked { "repacked" } else { "kept" })
    }
}

struct Sampler<'a> {
    bundle: &'a Bundle,
    retail: &'a BTreeMap<u32, RetailPage>,
}

type Values = (f32, f32, f32, f32);

impl Sampler<'_> {
    fn scale(&self) -> u32 {
        u32::from(self.bundle.manifest.scale.max(1))
    }

    fn retail_size(&self, page: u32) -> Option<[u32; 2]> {
        if let Some(r) = self.retail.get(&page) {
            return Some(r.size);
        }
        let p = self.bundle.pages.iter().find(|p| p.index == page)?;
        Some([(p.width / self.scale()).max(1), (p.height / self.scale()).max(1)])
    }

    fn charts(&self, page: u32) -> Vec<ChartRemap> {
        self.bundle.manifest.packed.iter().filter(|c| c.page == page).copied().collect()
    }

    /// Bundle texels a retail texel where `uv` lies on `page`.
    fn chart_scale(&self, page: u32, uv: [f32; 2]) -> f32 {
        let size = self.retail_size(page).unwrap_or([1, 1]);
        packed::chart_at(&self.charts(page), packed::retail_texel(uv, size)).map_or(self.scale() as f32, |c| c.scale)
    }

    /// Ambient luminance, sun V and retail luminance, each 0 to 255, at
    /// retail coordinate `uv` of `page`; NaN for a layer that is absent.
    fn read(&self, page: u32, uv: [f32; 2]) -> Values {
        let nan = f32::NAN;
        let (Some(p), Some(retail_size)) = (self.bundle.pages.iter().find(|p| p.index == page), self.retail_size(page)) else {
            return (nan, nan, nan, nan);
        };
        let bundle_size = [p.width, p.height];
        let buv = packed::page_uv(&self.bundle.manifest.packed, page, uv, retail_size, bundle_size);
        let texels = (p.width * p.height) as usize;
        let baked_v = match p.mips.first().and_then(|l| l.suns.first()) {
            Some(v) if v.len() == texels => bilinear(bundle_size, buv, &|i| snorm8_unpack(v[i][3])) * 255.0,
            _ => nan,
        };
        let (ambient, sun) = match p.mips.first() {
            Some(level) => {
                let transfer = self.bundle.manifest.transfer.unwrap_or(Transfer::Linear);
                let a = if level.ambient.len() == texels {
                    let l = bilinear(bundle_size, buv, &|i| luminance(rgb9e5_unpack(level.ambient[i])));
                    transfer.encode([l; 3])[0] * 255.0
                } else {
                    nan
                };
                // The sun's shade as the arm draws it: the page's shade
                // layer where it has one (`xps_lm_shade_of`, edge 1, half
                // a shade texel's floor), else the baked `V`.
                let layer = p.shade.as_ref().and_then(|sh| {
                    let v = sh.mips.first()?.first()?;
                    let size = [sh.width, sh.height];
                    if v.len() != (sh.width * sh.height) as usize {
                        return None;
                    }
                    let cuv = shade_cuv(p, sh, buv);
                    let d = bilinear(size, cuv, &|i| f32::from(v[i][0]) / 255.0);
                    let q = bilinear(size, cuv, &|i| f32::from(v[i][1]) / 255.0);
                    Some(level_packs::lightmap_bundle::irradiance::shade_of([d, q], 1.0, 0.5) * 255.0)
                });
                let s = match (layer, level.suns.first()) {
                    (Some(s), _) => s,
                    (None, Some(v)) if v.len() == texels => bilinear(bundle_size, buv, &|i| snorm8_unpack(v[i][3])) * 255.0,
                    _ => nan,
                };
                (a, s)
            }
            None => (nan, nan),
        };
        let retail = match self.retail.get(&page) {
            Some(r) if r.luma.len() == (r.size[0] * r.size[1]) as usize => bilinear(r.size, uv, &|i| r.luma[i]),
            _ => nan,
        };
        (ambient, sun, retail, baked_v)
    }
}

/// `buv` on the bundle page, in the shade layer's own coordinates: the
/// crop's origin and size are page texels.
fn shade_cuv(p: &Page, sh: &Shade, buv: [f32; 2]) -> [f32; 2] {
    let [x, y, w, h] = sh.crop.map(|c| c.max(0) as f32);
    let (w, h) = (w.max(1.0), h.max(1.0));
    [buv[0] * p.width as f32 / w - x / w, buv[1] * p.height as f32 / h - y / h]
}

/// The four texels [`bilinear`] reads at `uv`, `(x, y)`: `00, 10, 01, 11`.
fn taps(size: [u32; 2], uv: [f32; 2]) -> [[usize; 2]; 4] {
    let (w, h) = (size[0].max(1) as usize, size[1].max(1) as usize);
    let (x0, y0) = ((uv[0] * w as f32 - 0.5).floor(), (uv[1] * h as f32 - 0.5).floor());
    let cl = |v: f32, n: usize| (v.max(0.0) as usize).min(n - 1);
    let (xa, xb, ya, yb) = (cl(x0, w), cl(x0 + 1.0, w), cl(y0, h), cl(y0 + 1.0, h));
    [[xa, ya], [xb, ya], [xa, yb], [xb, yb]]
}

/// The bilinear read of a `size` page at `uv`, texel centres at `+0.5`,
/// edges clamped.
fn bilinear(size: [u32; 2], uv: [f32; 2], at: &dyn Fn(usize) -> f32) -> f32 {
    let (w, h) = (size[0].max(1) as usize, size[1].max(1) as usize);
    let (x, y) = (uv[0] * w as f32 - 0.5, uv[1] * h as f32 - 0.5);
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let cl = |v: f32, n: usize| (v.max(0.0) as usize).min(n - 1);
    let (xa, xb, ya, yb) = (cl(x0, w), cl(x0 + 1.0, w), cl(y0, h), cl(y0 + 1.0, h));
    let top = at(ya * w + xa) * (1.0 - fx) + at(ya * w + xb) * fx;
    let bottom = at(yb * w + xa) * (1.0 - fx) + at(yb * w + xb) * fx;
    top * (1.0 - fy) + bottom * fy
}

fn lerp2(a: [f32; 2], b: [f32; 2], s: f32) -> [f32; 2] {
    [a[0] + s * (b[0] - a[0]), a[1] + s * (b[1] - a[1])]
}

/// The point at `s` along an edge of a triangle, stepped [`STEP`] retail
/// texels into the triangle, in coordinates of a page of `size`.
fn inward(e0: [f32; 2], e1: [f32; 2], c: [f32; 2], s: f32, size: [u32; 2]) -> [f32; 2] {
    let q = lerp2(e0, e1, s);
    let k = size.map(|v| v.max(1) as f32);
    let d = [(e1[0] - e0[0]) * k[0], (e1[1] - e0[1]) * k[1]];
    let len = (d[0] * d[0] + d[1] * d[1]).sqrt();
    if !(len > 0.0) {
        return q;
    }
    let mut n = [-d[1] / len, d[0] / len];
    let toward = [(c[0] - q[0]) * k[0], (c[1] - q[1]) * k[1]];
    if n[0] * toward[0] + n[1] * toward[1] < 0.0 {
        n = [-n[0], -n[1]];
    }
    [q[0] + n[0] * STEP / k[0], q[1] + n[1] * STEP / k[1]]
}

fn weld(p: V3) -> [i64; 3] {
    p.map(|c| (c / SEAM_WELD).round() as i64)
}

fn lerp3(a: V3, b: V3, s: f32) -> V3 {
    std::array::from_fn(|i| a[i] + s * (b[i] - a[i]))
}

/// The finite mean of one side of `pairs` (0: a, 1: b); NaN with none.
fn side(pairs: &[(f32, f32)], k: usize) -> f32 {
    let v: Vec<f32> = pairs.iter().map(|p| if k == 0 { p.0 } else { p.1 }).filter(|v| v.is_finite()).collect();
    if v.is_empty() { f32::NAN } else { v.iter().sum::<f32>() / v.len() as f32 }
}

fn mean_abs(pairs: &[(f32, f32)]) -> f32 {
    let d: Vec<f32> = pairs.iter().map(|(a, b)| (a - b).abs()).filter(|v| v.is_finite()).collect();
    if d.is_empty() { f32::NAN } else { d.iter().sum::<f32>() / d.len() as f32 }
}

/// Every world edge two triangles of `mesh` share (positions welded by
/// [`SEAM_WELD`], hard creases past [`SEAM_NORMAL`] left out), across all
/// pages, measured against `bundle`. `retail` holds each retail page's
/// luminance by page number; a page it lacks has no retail value.
pub fn measure(mesh: &Mesh, bundle: &Bundle, retail: &BTreeMap<u32, RetailPage>) -> Vec<Edge> {
    let sampler = Sampler { bundle, retail };
    let mut out = Vec::new();
    for (i, e, j, f) in edge_pairs(mesh) {
        if let Some(edge) = pair(&sampler, &mesh.tris[i], e, &mesh.tris[j], f) {
            out.push(edge);
        }
    }
    out
}

/// Every pair of triangles that share a world edge: `(tri, edge, tri, edge)`.
fn edge_pairs(mesh: &Mesh) -> Vec<(usize, usize, usize, usize)> {
    let mut edges: HashMap<([i64; 3], [i64; 3]), Vec<(usize, usize)>> = HashMap::new();
    for (i, t) in mesh.tris.iter().enumerate() {
        if t.flat_normal().is_none() {
            continue;
        }
        for e in 0..3 {
            let (a, b) = (weld(t.v[e].position), weld(t.v[(e + 1) % 3].position));
            if a != b {
                edges.entry(if a < b { (a, b) } else { (b, a) }).or_default().push((i, e));
            }
        }
    }
    let mut keys: Vec<_> = edges.keys().copied().collect();
    keys.sort_unstable();
    let mut out = Vec::new();
    for key in keys {
        let sides = &edges[&key];
        for (n, &(i, e)) in sides.iter().enumerate() {
            for &(j, f) in &sides[n + 1..] {
                if i != j {
                    out.push((i, e, j, f));
                }
            }
        }
    }
    out
}

/// A shared edge's two sides, oriented to run the same way.
struct Geo {
    a: [Vertex; 2],
    b: [Vertex; 2],
    /// Each triangle's third vertex's UV.
    third: [[f32; 2]; 2],
}

/// `None` for a hard crease or a degenerate triangle.
fn geometry(ta: &MeshTri, e: usize, tb: &MeshTri, f: usize) -> Option<Geo> {
    let (fa, fb) = (ta.flat_normal()?, tb.flat_normal()?);
    let a = [ta.v[e], ta.v[(e + 1) % 3]];
    let mut b = [tb.v[f], tb.v[(f + 1) % 3]];
    if weld(b[0].position) != weld(a[0].position) {
        b.swap(0, 1);
    }
    let same_normal = (0..2).all(|k| dot(settle_normal(a[k].normal, fa), settle_normal(b[k].normal, fb)) >= SEAM_NORMAL);
    same_normal.then(|| Geo { a, b, third: [ta.v[(e + 2) % 3].uv, tb.v[(f + 2) % 3].uv] })
}

fn pair(s: &Sampler, ta: &MeshTri, e: usize, tb: &MeshTri, f: usize) -> Option<Edge> {
    let Geo { a, b, third: [ca, cb] } = geometry(ta, e, tb, f)?;
    let sizes = [s.retail_size(ta.page).unwrap_or([1, 1]), s.retail_size(tb.page).unwrap_or([1, 1])];
    let (mut amb, mut sun, mut ret, mut bv) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for k in 0..POINTS {
        let t = (k as f32 + 0.5) / POINTS as f32;
        let va = s.read(ta.page, inward(a[0].uv, a[1].uv, ca, t, sizes[0]));
        let vb = s.read(tb.page, inward(b[0].uv, b[1].uv, cb, t, sizes[1]));
        amb.push((va.0, vb.0));
        sun.push((va.1, vb.1));
        ret.push((va.2, vb.2));
        bv.push((va.3, vb.3));
    }
    let centre = |t: &MeshTri| lerp2(lerp2(t.v[0].uv, t.v[1].uv, 0.5), t.v[2].uv, 1.0 / 3.0);
    let link = if ta.page != tb.page {
        Link::CrossPage
    } else if ta.chart != tb.chart {
        Link::CrossChart
    } else {
        Link::SameChart
    };
    let listed = |page: u32| s.bundle.manifest.packed.iter().any(|c| c.page == page);
    let apart = |p: [f32; 2], q: [f32; 2]| ((p[0] - q[0]) * sizes[0][0] as f32).abs().max(((p[1] - q[1]) * sizes[0][1] as f32).abs());
    Some(Edge {
        pos: lerp3(a[0].position, a[1].position, 0.5),
        pages: [ta.page, tb.page],
        charts: [ta.chart, tb.chart],
        scales: [s.chart_scale(ta.page, centre(ta)), s.chart_scale(tb.page, centre(tb))],
        link,
        repacked: listed(ta.page) || listed(tb.page),
        continuous: ta.page == tb.page && apart(a[0].uv, b[0].uv) < 0.01 && apart(a[1].uv, b[1].uv) < 0.01,
        ambient: mean_abs(&amb),
        sun: mean_abs(&sun),
        retail: mean_abs(&ret),
        sides: [side(&amb, 0), side(&amb, 1), side(&ret, 0), side(&ret, 1), side(&sun, 0), side(&sun, 1), side(&bv, 0), side(&bv, 1)],
    })
}

/// How near a shared edge must pass a probe point, in metres.
pub const PROBE_RADIUS: f32 = 0.05;

fn segment_distance(p: V3, a: V3, b: V3) -> f32 {
    let ab: V3 = std::array::from_fn(|i| b[i] - a[i]);
    let ap: V3 = std::array::from_fn(|i| p[i] - a[i]);
    let len2 = dot(ab, ab);
    let t = if len2 > 0.0 { (dot(ap, ab) / len2).clamp(0.0, 1.0) } else { 0.0 };
    let q = lerp3(a, b, t);
    let d: V3 = std::array::from_fn(|i| p[i] - q[i]);
    dot(d, d).sqrt()
}

fn in_tri(uv: [f32; 2], t: &MeshTri) -> bool {
    let [a, b, c] = [t.v[0].uv, t.v[1].uv, t.v[2].uv];
    let cross = |p: [f32; 2], q: [f32; 2]| (q[0] - p[0]) * (uv[1] - p[1]) - (q[1] - p[1]) * (uv[0] - p[0]);
    let (d0, d1, d2) = (cross(a, b), cross(b, c), cross(c, a));
    let eps = 1e-7;
    (d0 >= -eps && d1 >= -eps && d2 >= -eps) || (d0 <= eps && d1 <= eps && d2 <= eps)
}

/// What the bundle page's texel centre `centre` (page texels) belongs to,
/// for a side whose chart is `chart`: the retail UV it maps to (through the
/// page's repacked chart, if it lists any), and whether a triangle of that
/// chart, of another chart, or none draws there.
fn coverage(s: &Sampler, mesh: &Mesh, p: &Page, chart: u32, centre: [f32; 2]) -> String {
    let bsize = [p.width, p.height];
    let buv = [centre[0] / p.width.max(1) as f32, centre[1] / p.height.max(1) as f32];
    let charts = s.charts(p.index);
    let uv = if charts.is_empty() {
        buv
    } else {
        let t = [centre[0].floor().max(0.0) as u32, centre[1].floor().max(0.0) as u32];
        match charts.iter().find(|c| {
            let [x0, y0, x1, y1] = c.placed();
            t[0] >= x0 && t[0] < x1 && t[1] >= y0 && t[1] < y1
        }) {
            Some(c) => c.unmap_uv(buv, s.retail_size(p.index).unwrap_or(bsize), bsize),
            None => return "no placed chart (gutter)".into(),
        }
    };
    let mut own = false;
    let mut other = None;
    for t in mesh.tris.iter().filter(|t| t.page == p.index && in_tri(uv, t)) {
        if t.chart == chart {
            own = true;
        } else {
            other.get_or_insert(t.chart);
        }
    }
    match (own, other) {
        (true, _) => "covered by this chart".into(),
        (false, Some(c)) => format!("covered by chart {c} only"),
        (false, None) => "no triangle (gutter)".into(),
    }
}

fn probe_side(s: &Sampler, mesh: &Mesh, tri: &MeshTri, uv: [f32; 2]) -> String {
    let page = tri.page;
    let mut out = format!("    page {page} chart {} retail uv ({:.5}, {:.5})\n", tri.chart, uv[0], uv[1]);
    let (Some(p), Some(retail_size)) = (s.bundle.pages.iter().find(|p| p.index == page), s.retail_size(page)) else {
        return out + "    page not in the bundle\n";
    };
    let bsize = [p.width, p.height];
    let buv = packed::page_uv(&s.bundle.manifest.packed, page, uv, retail_size, bsize);
    let listed = s.charts(page);
    let chart = packed::chart_at(&listed, packed::retail_texel(uv, retail_size));
    out += &format!(
        "    bundle page {}x{} uv ({:.5}, {:.5}) = texel ({:.2}, {:.2}); remap {}\n",
        p.width,
        p.height,
        buv[0],
        buv[1],
        buv[0] * p.width as f32,
        buv[1] * p.height as f32,
        match chart {
            Some(c) => format!("chart rect {:?} at {:?} scale {}", c.rect, c.at, c.scale),
            None if listed.is_empty() => "none (page lists no charts)".into(),
            None => "NO CHART NEAR (uv kept)".into(),
        }
    );
    let texels = (p.width * p.height) as usize;
    match p.mips.first().and_then(|l| l.suns.first()) {
        Some(v) if v.len() == texels => {
            let t = taps(bsize, buv);
            let raw = t.map(|[x, y]| v[y * p.width as usize + x][3]);
            out += &format!(
                "    V raw (i8) texels {:?} {:?} / {:?} {:?} = [{} {}; {} {}] -> {:.1}\n",
                t[0],
                t[1],
                t[2],
                t[3],
                raw[0],
                raw[1],
                raw[2],
                raw[3],
                bilinear(bsize, buv, &|i| snorm8_unpack(v[i][3])) * 255.0
            );
        }
        _ => out += "    V: no baked sun layer\n",
    }
    let Some(sh) = p.shade.as_ref() else {
        return out + "    shade: the page has no shade layer (the arm draws V)\n";
    };
    let Some(layer) = sh.mips.first().and_then(|m| m.first()).filter(|l| l.len() == (sh.width * sh.height) as usize) else {
        return out + "    shade: layer missing or the wrong size\n";
    };
    let ssize = [sh.width, sh.height];
    let cuv = shade_cuv(p, sh, buv);
    let [cx, cy, cw, ch] = sh.crop;
    out += &format!(
        "    shade crop [{cx} {cy} {cw} {ch}] size {}x{} cuv ({:.5}, {:.5}) = texel ({:.2}, {:.2})\n",
        sh.width,
        sh.height,
        cuv[0],
        cuv[1],
        cuv[0] * sh.width as f32,
        cuv[1] * sh.height as f32
    );
    for [x, y] in taps(ssize, cuv) {
        let dp = layer[y * sh.width as usize + x];
        // The texel centre in page texels, as the layer maps onto the crop.
        let centre = [
            cx as f32 + (x as f32 + 0.5) * cw.max(1) as f32 / sh.width.max(1) as f32,
            cy as f32 + (y as f32 + 0.5) * ch.max(1) as f32 / sh.height.max(1) as f32,
        ];
        out += &format!(
            "      shade texel ({x}, {y}) [d {}, p {}] page texel ({:.1}, {:.1}): {}\n",
            dp[0],
            dp[1],
            centre[0],
            centre[1],
            coverage(s, mesh, p, tri.chart, centre)
        );
    }
    let d = bilinear(ssize, cuv, &|i| f32::from(layer[i][0]) / 255.0);
    let q = bilinear(ssize, cuv, &|i| f32::from(layer[i][1]) / 255.0);
    out + &format!(
        "    drawn shade {:.1} (d {:.3}, p {:.3})\n",
        level_packs::lightmap_bundle::irradiance::shade_of([d, q], 1.0, 0.5) * 255.0,
        d,
        q
    )
}

/// The shared edges within [`PROBE_RADIUS`] of retail point `at`: for each,
/// per measured point and side, the retail and bundle page UVs, the shade
/// layer's 2x2 texels with their raw `[d, p]` and whether that side's chart
/// covers them, `V`'s raw 2x2 and the drawn shade.
pub fn probe(mesh: &Mesh, bundle: &Bundle, retail: &BTreeMap<u32, RetailPage>, at: V3) -> String {
    let sampler = Sampler { bundle, retail };
    let mut out = String::new();
    let mut n = 0;
    for (i, e, j, f) in edge_pairs(mesh) {
        let (ta, tb) = (&mesh.tris[i], &mesh.tris[j]);
        let Some(g) = geometry(ta, e, tb, f) else { continue };
        let dist = segment_distance(at, g.a[0].position, g.a[1].position);
        if dist > PROBE_RADIUS {
            continue;
        }
        n += 1;
        let mid = lerp3(g.a[0].position, g.a[1].position, 0.5);
        out += &format!(
            "edge {n}: ({:.3}, {:.3}, {:.3}) {:.3} m from the point, pages {}/{} charts {}/{}\n",
            mid[0], mid[1], mid[2], dist, ta.page, tb.page, ta.chart, tb.chart
        );
        let sizes = [sampler.retail_size(ta.page).unwrap_or([1, 1]), sampler.retail_size(tb.page).unwrap_or([1, 1])];
        for k in 0..POINTS {
            let t = (k as f32 + 0.5) / POINTS as f32;
            let w = lerp3(g.a[0].position, g.a[1].position, t);
            out += &format!("  point {k} (s {t:.3}), world ({:.3}, {:.3}, {:.3})\n", w[0], w[1], w[2]);
            out += "   side a\n";
            out += &probe_side(&sampler, mesh, ta, inward(g.a[0].uv, g.a[1].uv, g.third[0], t, sizes[0]));
            out += "   side b\n";
            out += &probe_side(&sampler, mesh, tb, inward(g.b[0].uv, g.b[1].uv, g.third[1], t, sizes[1]));
        }
    }
    if n == 0 {
        out = format!("no shared edge within {PROBE_RADIUS} m of ({:.3}, {:.3}, {:.3})\n", at[0], at[1], at[2]);
    }
    out
}

/// Median, 95th percentile and maximum of the finite values, and how many.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stat {
    pub n: usize,
    pub median: f32,
    pub p95: f32,
    pub max: f32,
}

pub fn stat(values: impl Iterator<Item = f32>) -> Stat {
    let mut v: Vec<f32> = values.filter(|x| x.is_finite()).collect();
    v.sort_by(|a, b| a.total_cmp(b));
    if v.is_empty() {
        return Stat { n: 0, median: f32::NAN, p95: f32::NAN, max: f32::NAN };
    }
    let at = |q: f32| v[((v.len() - 1) as f32 * q).round() as usize];
    Stat { n: v.len(), median: at(0.5), p95: at(0.95), max: v[v.len() - 1] }
}

/// The per-class table: edge count, then median, p95 and max of each
/// measure.
pub fn table(edges: &[Edge]) -> String {
    let mut classes: BTreeMap<(Link, bool), Vec<&Edge>> = BTreeMap::new();
    for e in edges {
        classes.entry((e.link, e.repacked)).or_default().push(e);
    }
    let cell = |s: Stat| format!("{:>6.2} {:>6.2} {:>6.2}", s.median, s.p95, s.max);
    let mut out = format!(
        "{:<36} {:>7} | {:^20} | {:^20} | {:^20}\n{:<36} {:>7} | {:^20} | {:^20} | {:^20}\n",
        "class", "edges", "ambient |d|", "sun shade |d|", "retail |d|", "", "", "med    p95    max", "med    p95    max", "med    p95    max"
    );
    for list in classes.values() {
        out += &format!(
            "{:<36} {:>7} | {} | {} | {}\n",
            list[0].class(),
            list.len(),
            cell(stat(list.iter().map(|e| e.ambient))),
            cell(stat(list.iter().map(|e| e.sun))),
            cell(stat(list.iter().map(|e| e.retail))),
        );
    }
    out
}

/// The `n` edges with the largest ambient step, worst first.
pub fn worst(edges: &[Edge], n: usize) -> Vec<&Edge> {
    let mut v: Vec<&Edge> = edges.iter().filter(|e| e.ambient.is_finite()).collect();
    v.sort_by(|a, b| b.ambient.total_cmp(&a.ambient));
    v.truncate(n);
    v
}

pub fn worst_report(edges: &[Edge], n: usize) -> String {
    let mut out = format!("worst {n} edges by ambient step (position, pages, charts, scales, class -> ambient / sun / retail):\n");
    for e in worst(edges, n) {
        out += &format!(
            "  ({:.3}, {:.3}, {:.3}) pages {}/{} charts {}/{} scales {:.2}/{:.2} {} -> {:.2} / {:.2} / {:.2}\n",
            e.pos[0], e.pos[1], e.pos[2], e.pages[0], e.pages[1], e.charts[0], e.charts[1], e.scales[0], e.scales[1], e.class(), e.ambient, e.sun, e.retail
        );
    }
    out
}

pub const TSV_HEADER: &str = "x\ty\tz\tpage_a\tpage_b\tchart_a\tchart_b\tscale_a\tscale_b\tlink\trepacked\tcontinuous\tambient\tsun\tretail\tambient_a\tambient_b\tretail_a\tretail_b\tshade_a\tshade_b\tv_a\tv_b";

pub fn tsv(edges: &[Edge]) -> String {
    let mut out = String::from(TSV_HEADER);
    out.push('\n');
    for e in edges {
        out += &format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\t{}\n",
            e.pos[0], e.pos[1], e.pos[2], e.pages[0], e.pages[1], e.charts[0], e.charts[1], e.scales[0], e.scales[1],
            e.link.name(), e.repacked, e.continuous, e.ambient, e.sun, e.retail, e.sides[0], e.sides[1], e.sides[2], e.sides[3], e.sides[4], e.sides[5], e.sides[6], e.sides[7]
        );
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use content_hash::Sha256;
    use light_bake::receivers::Vertex;
    use level_packs::lightmap_bundle::{Level, Manifest, Page, Sun, rgb9e5_pack, snorm8_pack};

    const N: u32 = 16;

    fn vertex(position: V3, uv: [f32; 2]) -> Vertex {
        Vertex { position, normal: [0.0, 0.0, 1.0], tangent: [1.0, 0.0, 0.0, 1.0], uv }
    }

    /// Two triangles on one page sharing the world edge (0,0,0)-(1,0,0):
    /// chart 0 draws it along the page's left half, chart 1 along the right.
    fn mesh() -> Mesh {
        let a = MeshTri {
            v: [vertex([0.0, 0.0, 0.0], [0.0, 0.5]), vertex([1.0, 0.0, 0.0], [0.5, 0.5]), vertex([0.0, 1.0, 0.0], [0.0, 0.0])],
            page: 0,
            chart: 0,
        };
        let b = MeshTri {
            v: [vertex([0.0, 0.0, 0.0], [0.5, 0.5]), vertex([1.0, 0.0, 0.0], [1.0, 0.5]), vertex([0.0, -1.0, 0.0], [0.5, 1.0])],
            page: 0,
            chart: 1,
        };
        Mesh { tris: vec![a, b] }
    }

    fn left(i: usize) -> bool {
        (i % N as usize) < (N / 2) as usize
    }

    /// A bundle page whose left half holds `l` and right half `r`
    /// (ambient linear, sun V), no repacked charts.
    fn bundle(l: (f32, f32), r: (f32, f32)) -> Bundle {
        let mut manifest = Manifest::new(
            "m",
            0,
            0,
            0,
            Sha256::of(b""),
            "t",
            1,
            vec![Sun { sky: 0, light: 0, direction: [0.0, 0.0, 1.0], colour: [0.0; 3] }],
        );
        manifest.transfer = Some(Transfer::Linear);
        let n = (N * N) as usize;
        let at = |i: usize| if left(i) { l } else { r };
        let level = Level {
            ambient: (0..n).map(|i| rgb9e5_pack([at(i).0; 3])).collect(),
            sh: [vec![[0; 4]; n], vec![[0; 4]; n], vec![[0; 4]; n]],
            suns: vec![(0..n).map(|i| [0, 0, 0, snorm8_pack(at(i).1)]).collect()],
        };
        Bundle::halo2(manifest, vec![Page { index: 0, width: N, height: N, mips: vec![level], shade: None }])
    }

    fn retail(l: u8, r: u8) -> BTreeMap<u32, RetailPage> {
        let mut rgba = Vec::new();
        for i in 0..(N * N) as usize {
            let v = if left(i) { l } else { r };
            rgba.extend([v, v, v, 255]);
        }
        BTreeMap::from([(0, RetailPage::from_rgba(N, N, &rgba))])
    }

    #[test]
    fn a_planted_step_across_a_chart_edge_is_found() {
        let edges = measure(&mesh(), &bundle((0.4, 0.5), (0.6, 1.0)), &retail(100, 100));
        assert_eq!(edges.len(), 1);
        let e = &edges[0];
        assert_eq!(e.link, Link::CrossChart);
        assert!(!e.repacked && !e.continuous);
        assert!((e.ambient - 51.0).abs() < 1.0, "ambient {}", e.ambient);
        assert!((e.sun - 127.0).abs() < 2.0, "sun {}", e.sun);
        assert!(e.retail < 0.01, "retail {}", e.retail);
        assert_eq!(e.scales, [1.0, 1.0]);
        assert_eq!(worst(&edges, 5).len(), 1);
        assert!(table(&edges).contains("chart to chart, one page / kept"));
    }

    #[test]
    fn a_smooth_pair_reads_nearly_zero() {
        let edges = measure(&mesh(), &bundle((0.5, 0.5), (0.5, 0.5)), &retail(80, 80));
        assert_eq!(edges.len(), 1);
        assert!(edges[0].ambient < 0.5 && edges[0].sun < 0.5 && edges[0].retail < 0.01);
    }

    #[test]
    fn the_retail_step_is_read_from_the_retail_page() {
        let edges = measure(&mesh(), &bundle((0.5, 0.5), (0.5, 0.5)), &retail(40, 90));
        assert!((edges[0].retail - 50.0).abs() < 0.5, "retail {}", edges[0].retail);
    }

    #[test]
    fn a_hard_crease_is_not_a_seam() {
        let mut m = mesh();
        for v in &mut m.tris[1].v {
            v.normal = [1.0, 0.0, 0.0];
        }
        m.tris[1].v[2].position = [0.0, 0.0, -1.0];
        assert!(measure(&m, &bundle((0.5, 0.5), (0.5, 0.5)), &BTreeMap::new()).is_empty());
    }

    #[test]
    fn stats_take_the_median_and_the_tail() {
        let s = stat((0..=100).map(|v| v as f32));
        assert_eq!((s.n, s.median, s.p95, s.max), (101, 50.0, 95.0, 100.0));
    }
}
