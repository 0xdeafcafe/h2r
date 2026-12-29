//! The light probe a Halo 3 object is lit by (docs/games/h3/materials.md,
//! "Object lighting"). Retail lights an object's parts with an SH probe of
//! the object (`static_sh`, ten constants); the import does not carry
//! retail's probe, so the probe is the level's SH lightmap where retail's
//! first ray meets it ([`Probes::at_sphere`]): a segment straight down
//! (`-z`) from the object's sphere, as `0x8215cee8` casts it, onto the
//! BSP's Halo 3 parts that have a chart (a bundle page, or the stream
//! atlas of an instance lit per vertex), the bundle's texel there,
//! bilinear on a page and barycentric over a triangle's vertex texels.
//! Where the segment meets nothing, the mean of the bundle's lit texels
//! (`world::mean_texel`). With no bundle, white light from every side.
//!
//! A probe is the bundle texel's four layers as the family's evaluator
//! takes them (`xps_lightmap_halo3`): `L00`, `L1-1`, `L10`, `L11` in `rgb`,
//! the dominant light's intensity in `w` of the first three.

use std::collections::HashMap;
use std::sync::Mutex;

use level_packs::lightmap_bundle::{Bundle, ShLevel, f16_unpack};

use super::world::{H3Look, atlas_texels, mean_texel};
use native_render::world::{Owner, World};

/// A probe: four SH layers, as a bundle texel's.
pub type Probe = [[f32; 4]; 4];

/// Where a triangle's lighting is read.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Chart {
    /// A bundle page, at the vertices' lightmap coordinates.
    Page(usize),
    /// The stream atlas, at each vertex's own texel.
    Vertex,
}

#[derive(Clone, Copy, Debug)]
struct Tri {
    p: [[f32; 3]; 3],
    uv: [[f32; 2]; 3],
    chart: Chart,
}

/// The cells of the grid over the triangles' extent in x and y, at most
/// this many a side.
const GRID: usize = 256;
/// The smallest cell, world units.
const MIN_CELL: f32 = 0.5;
/// The least height over the sphere's centre retail's first ray starts at
/// (`max(R, 0.05)`, the constant at default.xex 0x82022838): a point
/// with no radius still reads the floor it stands on.
const ABOVE: f32 = 0.05;
/// The least radius the ray's length is made of (`max(R, 0.4)`, 0x82022db8).
const REACH_RADIUS: f32 = 0.4;
/// The ray's length over that radius (10.0, 0x82022850): the segment runs
/// from `centre + max(R, 0.05) z` to `10 max(R, 0.4)` below that.
const REACH: f32 = 10.0;
/// The probes kept by point before the cache starts again.
const CACHE: usize = 8192;
/// The cache's grid: points this close share a probe.
const QUANTUM: f32 = 0.125;

/// A level's probe stand-in: its Halo 3 parts' triangles by grid cell, and
/// the bundle they read.
pub struct Probes {
    tris: Vec<Tri>,
    origin: [f32; 2],
    cell: f32,
    size: [usize; 2],
    /// Per cell, the triangles whose x, y box touches it.
    cells: Vec<Vec<u32>>,
    /// Each page's first mip: index, width, height.
    pages: Vec<(u32, u32, ShLevel)>,
    /// The stream atlas: width, height, texels.
    atlas: Option<(u32, u32, ShLevel)>,
    mean: Probe,
    cache: Mutex<HashMap<[i32; 4], Probe>>,
}

/// White light from every side: `L00` alone (`world::mean_texel` with no
/// lit texel).
pub fn white() -> Probe {
    mean_texel(&[])
}

impl Probes {
    /// The probes of `world`'s cluster and instance parts that `looks`
    /// draw with a chart in `bundle`. With no bundle every probe is
    /// [`white`].
    pub fn new(world: &World, looks: &HashMap<u16, H3Look>, bundle: Option<&Bundle>) -> Self {
        let pages: Vec<(u32, u32, ShLevel)> = bundle
            .map(|b| b.sh_pages.iter().filter_map(|p| Some((p.width, p.height, p.mips.first()?.clone()))).collect())
            .unwrap_or_default();
        let page_index: HashMap<u32, usize> = bundle
            .map(|b| b.sh_pages.iter().filter(|p| !p.mips.is_empty()).enumerate().map(|(i, p)| (p.index, i)).collect())
            .unwrap_or_default();
        let atlas = bundle.and_then(atlas_texels);
        let mean = match bundle {
            Some(b) => mean_texel(&b.sh_pages.iter().filter_map(|p| p.mips.first()).collect::<Vec<_>>()),
            None => white(),
        };
        let mut tris = Vec::new();
        if bundle.is_some() {
            // A large level has millions: no more room than they can take.
            tris.reserve_exact(world.draws.iter().map(|d| d.index_count as usize / 3).sum());
            for d in &world.draws {
                if !matches!(d.owner, Owner::Cluster(_) | Owner::Instance(_)) {
                    continue;
                }
                let Some(look) = looks.get(&d.material) else { continue };
                let chart = if look.shader.per_vertex {
                    if atlas.is_none() {
                        continue;
                    }
                    Chart::Vertex
                } else {
                    match look.shader.page.and_then(|p| page_index.get(&p)) {
                        Some(&i) => Chart::Page(i),
                        None => continue,
                    }
                };
                let range = d.first_index as usize..(d.first_index + d.index_count) as usize;
                let Some(indices) = world.indices.get(range) else { continue };
                for t in indices.chunks_exact(3) {
                    let v = |k: usize| world.vertices.get(t[k] as usize);
                    let (Some(a), Some(b), Some(c)) = (v(0), v(1), v(2)) else { continue };
                    tris.push(Tri { p: [a.position, b.position, c.position], uv: [a.lightmap_uv, b.lightmap_uv, c.lightmap_uv], chart });
                }
            }
        }
        Self::of_triangles(tris, pages, atlas, mean)
    }

    fn of_triangles(tris: Vec<Tri>, pages: Vec<(u32, u32, ShLevel)>, atlas: Option<(u32, u32, ShLevel)>, mean: Probe) -> Self {
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for t in &tris {
            for p in &t.p {
                for i in 0..2 {
                    lo[i] = lo[i].min(p[i]);
                    hi[i] = hi[i].max(p[i]);
                }
            }
        }
        let extent = if tris.is_empty() { 0.0 } else { (hi[0] - lo[0]).max(hi[1] - lo[1]) };
        let cell = (extent / GRID as f32).max(MIN_CELL);
        let size = if tris.is_empty() {
            [0, 0]
        } else {
            [0, 1].map(|i| (((hi[i] - lo[i]) / cell).floor() as usize + 1).min(GRID + 1))
        };
        let mut cells = vec![Vec::new(); size[0] * size[1]];
        let origin = if tris.is_empty() { [0.0; 2] } else { lo };
        let at = |v: f32, i: usize| (((v - origin[i]) / cell).floor().max(0.0) as usize).min(size[i].saturating_sub(1));
        for (n, t) in tris.iter().enumerate() {
            let x0 = at(t.p.iter().map(|p| p[0]).fold(f32::MAX, f32::min), 0);
            let x1 = at(t.p.iter().map(|p| p[0]).fold(f32::MIN, f32::max), 0);
            let y0 = at(t.p.iter().map(|p| p[1]).fold(f32::MAX, f32::min), 1);
            let y1 = at(t.p.iter().map(|p| p[1]).fold(f32::MIN, f32::max), 1);
            for y in y0..=y1 {
                for x in x0..=x1 {
                    cells[y * size[0] + x].push(n as u32);
                }
            }
        }
        Self {
            tris,
            origin,
            cell,
            size,
            cells,
            pages,
            atlas,
            mean,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// How many triangles the probes read.
    pub fn triangles(&self) -> usize {
        self.tris.len()
    }

    /// The probe at `point`, an object with no radius ([`Probes::at_sphere`]).
    pub fn at(&self, point: [f32; 3]) -> Probe {
        self.at_sphere(point, 0.0)
    }

    /// The probe of an object whose sphere is `centre`, `radius`: retail's
    /// first ray (default.xex 0x8215cee8, every object type's): from
    /// `max(R, 0.05)` over the centre ([`ABOVE`]) straight down
    /// `10 max(R, 0.4)` ([`REACH`]), the lighting where it first meets a
    /// chart, else the bundle's mean. Retail's further rays (along a
    /// biped's or scenery's own down), its rays onto objects and its
    /// blend over time are not taken
    /// (docs/games/h3/dynamic-lighting.md, "Object probes").
    pub fn at_sphere(&self, centre: [f32; 3], radius: f32) -> Probe {
        if !centre.iter().all(|v| v.is_finite()) {
            return self.mean;
        }
        let radius = if radius.is_finite() { radius.max(0.0) } else { 0.0 };
        let mut key = [0; 4];
        for (k, v) in key.iter_mut().zip(centre.iter().chain([&radius])) {
            *k = (v / QUANTUM).round() as i32;
        }
        let mut cache = self.cache.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(p) = cache.get(&key) {
            return *p;
        }
        let top = radius.max(ABOVE);
        let length = REACH * radius.max(REACH_RADIUS);
        let probe = self.under([centre[0], centre[1], centre[2] + top], length).unwrap_or(self.mean);
        if cache.len() >= CACHE {
            cache.clear();
        }
        cache.insert(key, probe);
        probe
    }

    /// The lighting of the highest surface at most `length` under `point`,
    /// `None` for none.
    fn under(&self, point: [f32; 3], length: f32) -> Option<Probe> {
        if self.size[0] == 0 {
            return None;
        }
        let c = [0, 1].map(|i| ((point[i] - self.origin[i]) / self.cell).floor());
        if c.iter().zip(self.size).any(|(&v, n)| v < 0.0 || v >= n as f32) {
            return None;
        }
        let cell = &self.cells[c[1] as usize * self.size[0] + c[0] as usize];
        let mut best: Option<(f32, u32, [f32; 3])> = None;
        for &n in cell {
            let t = &self.tris[n as usize];
            let Some((z, w)) = drop_onto(t, point) else { continue };
            if z > point[2] || z < point[2] - length {
                continue;
            }
            if best.is_none_or(|(bz, _, _)| z > bz) {
                best = Some((z, n, w));
            }
        }
        let (_, n, w) = best?;
        let t = &self.tris[n as usize];
        Some(match t.chart {
            Chart::Page(p) => {
                let (pw, ph, level) = &self.pages[p];
                let uv = [0, 1].map(|i| w[0] * t.uv[0][i] + w[1] * t.uv[1][i] + w[2] * t.uv[2][i]);
                bilinear(level, *pw, *ph, uv)
            }
            Chart::Vertex => {
                let (aw, ah, level) = self.atlas.as_ref()?;
                let mut out = [[0.0f32; 4]; 4];
                for k in 0..3 {
                    let x = (t.uv[k][0] * level_packs::lightmap_bundle::ATLAS_UNIT).round();
                    let y = (t.uv[k][1] * level_packs::lightmap_bundle::ATLAS_UNIT).round();
                    let texel = texel(level, *aw, *ah, x as i64, y as i64);
                    for (o, l) in out.iter_mut().zip(texel) {
                        for (a, b) in o.iter_mut().zip(l) {
                            *a += w[k] * b;
                        }
                    }
                }
                out
            }
        })
    }
}

/// Where a vertical line through `point` meets triangle `t`: the height
/// and the barycentric weights, `None` when it misses or the triangle
/// stands on edge.
fn drop_onto(t: &Tri, point: [f32; 3]) -> Option<(f32, [f32; 3])> {
    let [a, b, c] = t.p;
    let d = (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1]);
    if d.abs() < 1e-12 {
        return None;
    }
    let w0 = ((b[1] - c[1]) * (point[0] - c[0]) + (c[0] - b[0]) * (point[1] - c[1])) / d;
    let w1 = ((c[1] - a[1]) * (point[0] - c[0]) + (a[0] - c[0]) * (point[1] - c[1])) / d;
    let w2 = 1.0 - w0 - w1;
    const EDGE: f32 = -1e-4;
    if w0 < EDGE || w1 < EDGE || w2 < EDGE {
        return None;
    }
    Some((w0 * a[2] + w1 * b[2] + w2 * c[2], [w0, w1, w2]))
}

/// Texel (`x`, `y`) of `level` (`width` by `height`), wrapped, decoded.
fn texel(level: &ShLevel, width: u32, height: u32, x: i64, y: i64) -> Probe {
    let (w, h) = (i64::from(width.max(1)), i64::from(height.max(1)));
    let i = (y.rem_euclid(h) * w + x.rem_euclid(w)) as usize;
    std::array::from_fn(|k| level.sh[k].get(i).map_or([0.0; 4], |t| t.map(f16_unpack)))
}

/// `level` at page coordinates `uv`, filtered as the family's SH sampler
/// reads a page (linear, texel centres at half texels).
fn bilinear(level: &ShLevel, width: u32, height: u32, uv: [f32; 2]) -> Probe {
    let x = uv[0] * width as f32 - 0.5;
    let y = uv[1] * height as f32 - 0.5;
    let (x0, y0) = (x.floor(), y.floor());
    let (fx, fy) = (x - x0, y - y0);
    let mut out = [[0.0f32; 4]; 4];
    for (dx, dy, w) in [(0, 0, (1.0 - fx) * (1.0 - fy)), (1, 0, fx * (1.0 - fy)), (0, 1, (1.0 - fx) * fy), (1, 1, fx * fy)] {
        let t = texel(level, width, height, x0 as i64 + dx, y0 as i64 + dy);
        for (o, l) in out.iter_mut().zip(t) {
            for (a, b) in o.iter_mut().zip(l) {
                *a += w * b;
            }
        }
    }
    out
}

/// A floor over `[-1, 1]` at height 0 on one 1 x 1 page lit `L00 = v`,
/// over a mean of none: an invented level's probes for tests.
#[cfg(test)]
pub(crate) fn lit_floor(v: f32) -> Probes {
    use level_packs::lightmap_bundle::f16_pack;
    let quad = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    let p = |i: usize| [quad[i][0], quad[i][1], 0.0];
    let uv = |i: usize| [(quad[i][0] + 1.0) / 2.0, (quad[i][1] + 1.0) / 2.0];
    let tris = vec![
        Tri { p: [p(0), p(1), p(2)], uv: [uv(0), uv(1), uv(2)], chart: Chart::Page(0) },
        Tri { p: [p(0), p(2), p(3)], uv: [uv(0), uv(2), uv(3)], chart: Chart::Page(0) },
    ];
    let texel: Probe = [[v, v, v, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
    let level = ShLevel { sh: std::array::from_fn(|k| vec![texel[k].map(f16_pack)]) };
    Probes::of_triangles(tris, vec![(1, 1, level)], None, [[0.0; 4]; 4])
}

#[cfg(test)]
mod tests {
    use level_packs::lightmap_bundle::f16_pack;

    use super::*;

    fn level(texels: &[Probe]) -> ShLevel {
        ShLevel { sh: std::array::from_fn(|k| texels.iter().map(|t| t[k].map(f16_pack)).collect()) }
    }

    fn lit(v: f32) -> Probe {
        [[v, v, v, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]]
    }

    /// Two floors over the same square, one page each: a point between
    /// them takes the lower's light, one above both the upper's.
    fn two_floors() -> Probes {
        let floor = |z: f32, page: usize| {
            let quad = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
            let p = |i: usize| [quad[i][0], quad[i][1], z];
            let uv = |i: usize| [(quad[i][0] + 1.0) / 2.0, (quad[i][1] + 1.0) / 2.0];
            [Tri { p: [p(0), p(1), p(2)], uv: [uv(0), uv(1), uv(2)], chart: Chart::Page(page) }, Tri { p: [p(0), p(2), p(3)], uv: [uv(0), uv(2), uv(3)], chart: Chart::Page(page) }]
        };
        let mut tris = floor(0.0, 0).to_vec();
        tris.extend(floor(2.0, 1));
        let pages = vec![(1, 1, level(&[lit(1.0)])), (1, 1, level(&[lit(3.0)]))];
        Probes::of_triangles(tris, pages, None, lit(0.5))
    }

    #[test]
    fn a_probe_takes_the_highest_surface_under_its_point() {
        let p = two_floors();
        let near = |z: f32, want: f32| {
            let got = p.at([0.2, 0.3, z])[0][0];
            assert!((got - want).abs() < 1e-5, "at z {z}: {got}, want {want}");
        };
        near(1.0, 1.0);
        near(2.5, 3.0);
        // Standing on the upper floor counts as over it.
        near(2.0 - ABOVE / 2.0, 3.0);
    }

    /// Retail's first ray (default.xex 0x8215cee8): from `max(R, 0.05)`
    /// over the centre, `10 max(R, 0.4)` long.
    #[test]
    fn a_probe_reads_along_retails_segment() {
        let p = two_floors();
        let at = |z: f32, r: f32| p.at_sphere([0.2, 0.3, z], r)[0][0];
        // No radius: 4 units long from 0.05 over the centre.
        assert!((at(5.0, 0.0) - 3.0).abs() < 1e-5);
        assert_eq!(at(7.0, 0.0), 0.5, "the upper floor is past the segment's end");
        // A radius of 0.6 starts 0.6 up and reaches 6 down.
        assert!((at(7.0, 0.6) - 3.0).abs() < 1e-5);
        // A wide object's segment starts over the floor its centre is under.
        assert!((at(1.5, 0.0) - 1.0).abs() < 1e-5);
        assert!((at(1.5, 0.6) - 3.0).abs() < 1e-5);
    }

    #[test]
    fn a_probe_with_nothing_under_it_takes_the_mean() {
        let p = two_floors();
        assert_eq!(p.at([0.0, 0.0, -1.0])[0][0], 0.5);
        assert_eq!(p.at([5.0, 0.0, 1.0])[0][0], 0.5);
        assert_eq!(p.at([f32::NAN, 0.0, 1.0])[0][0], 0.5);
    }

    #[test]
    fn a_page_reads_bilinear_between_texel_centres() {
        let l = level(&[lit(0.0), lit(2.0)]);
        // Halfway between the two texel centres of a 2 x 1 page.
        assert!((bilinear(&l, 2, 1, [0.5, 0.5])[0][0] - 1.0).abs() < 1e-3);
        // On the first texel's centre.
        assert!(bilinear(&l, 2, 1, [0.25, 0.5])[0][0].abs() < 1e-3);
    }

    #[test]
    fn a_vertex_chart_weighs_its_vertices_texels() {
        let atlas = level(&[lit(0.0), lit(3.0), lit(6.0)]);
        let unit = 1.0 / level_packs::lightmap_bundle::ATLAS_UNIT;
        let t = Tri { p: [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]], uv: [[0.0, 0.0], [unit, 0.0], [2.0 * unit, 0.0]], chart: Chart::Vertex };
        let p = Probes::of_triangles(vec![t], Vec::new(), Some((3, 1, atlas)), lit(0.5));
        // Weights 0.5, 0.25, 0.25.
        assert!((p.at([0.25, 0.25, 1.0])[0][0] - 2.25).abs() < 1e-3);
    }
}
