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
use std::sync::{Arc, Mutex};

use level_packs::lightmap_bundle::{ATLAS_UNIT, Bundle, STREAM_ATLAS_WIDTH, ShLevel, StreamData, StreamShape, f16_unpack, stream_atlas};

use super::world::{H3Look, mean_texel};
use native_render::world::{Owner, World};

/// A probe: four SH layers, as a bundle texel's.
pub type Probe = [[f32; 4]; 4];

/// The chart of a triangle lit at each vertex's own texel of the stream
/// atlas; any other is the page of that place in the bundle.
const PER_VERTEX: u32 = u32::MAX;

/// A corner of the charted triangles.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Corner {
    p: [f32; 3],
    uv: [f32; 2],
}

/// A triangle by its corners, and its chart.
#[derive(Clone, Copy, Debug)]
struct Tri {
    corners: [u32; 3],
    chart: u32,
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
/// the bundle they read. A triangle that stands on edge is under no point
/// and is left out.
pub struct Probes {
    corners: Vec<Corner>,
    tris: Vec<Tri>,
    origin: [f32; 2],
    cell: f32,
    size: [usize; 2],
    /// The triangles whose x, y box touches each cell, cell after cell.
    held: Vec<u32>,
    /// Where each cell's triangles start in `held`, and where the last end.
    starts: Vec<u32>,
    bundle: Option<Arc<Bundle>>,
    /// Where each vertex stream of the bundle starts in the stream atlas,
    /// and the atlas's height.
    atlas: Option<(Vec<u32>, u32)>,
    mean: Probe,
    cache: Mutex<HashMap<[i32; 4], Probe>>,
}

/// White light from every side: `L00` alone (`world::mean_texel` with no
/// lit texel).
pub fn white() -> Probe {
    mean_texel(&[])
}

/// `probe` as a film lights its object (default.xex `0x8257f0c8`): a share of
/// it, and each lamp as a directional light whose third-order SH shows its
/// colour on a white surface that faces it (`0x823008e8`, `0x821624a0`).
/// Retail sums nine coefficients. A probe holds four and the light along its
/// own direction, so each light's part of the third band is taken along there.
pub fn lit_by_a_film(probe: &Probe, lit: &native_render::film_lights::Lit) -> Probe {
    /// 16 pi / 17, the scale of a directional light of three bands.
    const WHOLE: f32 = 16.0 * std::f32::consts::PI / 17.0;
    const BANDS: [f32; 2] = [0.282_094_8, 0.488_602_5];
    let mut out = probe.map(|row| row.map(|v| v * lit.keep));
    for lamp in &lit.lamps {
        let [x, y, z] = lamp.toward;
        for c in 0..3 {
            let light = lamp.color[c] * WHOLE;
            for (row, v) in [BANDS[0], -BANDS[1] * y, BANDS[1] * z, -BANDS[1] * x].into_iter().enumerate() {
                out[row][c] += light * v;
            }
        }
    }
    let Some(along) = dominant(&out) else { return out };
    let share = |toward: [f32; 3]| {
        let c: f32 = (0..3).map(|i| toward[i] * along[i]).sum();
        0.5 * (3.0 * c * c - 1.0)
    };
    let own = dominant(probe).map_or(0.0, share);
    for c in 0..3 {
        let lamps: f32 = lit.lamps.iter().map(|l| l.color[c] * WHOLE * share(l.toward)).sum();
        out[c][3] = (out[c][3] * own + lamps).max(0.0);
    }
    out
}

/// The direction most of a probe's light comes from.
fn dominant(probe: &Probe) -> Option<[f32; 3]> {
    let lum = |k: usize| (0..3).map(|c| probe[k][c] * crate::reference::LUMINANCE[c]).sum::<f32>();
    let raw = [-lum(3), -lum(1), lum(2)];
    let len = raw.iter().map(|v| v * v).sum::<f32>().sqrt();
    (len > 0.0).then(|| raw.map(|v| v / len))
}

impl Probes {
    /// The probes of `world`'s cluster and instance parts that `looks`
    /// draw with a chart in `bundle`. With no bundle every probe is
    /// [`white`].
    pub fn new(world: &World, looks: &HashMap<u16, H3Look>, bundle: Option<&Arc<Bundle>>) -> Self {
        let page_index: HashMap<u32, u32> = bundle
            .map(|b| b.sh_pages.iter().enumerate().filter(|(_, p)| !p.mips.is_empty()).map(|(i, p)| (p.index, i as u32)).collect())
            .unwrap_or_default();
        let has_atlas = bundle.is_some_and(|b| atlas_of(b).is_some());
        let mut corners = Vec::new();
        let mut tris = Vec::new();
        // Where each vertex of the world went, for the draws of one section
        // share theirs.
        let mut placed = vec![u32::MAX; if bundle.is_some() { world.vertices.len() } else { 0 }];
        for d in world.draws.iter().take(if bundle.is_some() { usize::MAX } else { 0 }) {
            if !matches!(d.owner, Owner::Cluster(_) | Owner::Instance(_)) {
                continue;
            }
            let Some(look) = looks.get(&d.material) else { continue };
            let chart = if look.shader.per_vertex {
                if !has_atlas {
                    continue;
                }
                PER_VERTEX
            } else {
                match look.shader.page.and_then(|p| page_index.get(&p)) {
                    Some(&i) => i,
                    None => continue,
                }
            };
            let range = d.first_index as usize..(d.first_index + d.index_count) as usize;
            let Some(indices) = world.indices.get(range) else { continue };
            for t in indices.chunks_exact(3) {
                let v = |k: usize| world.vertices.get(t[k] as usize);
                let (Some(a), Some(b), Some(c)) = (v(0), v(1), v(2)) else { continue };
                if on_edge(turn([a.position, b.position, c.position])) {
                    continue;
                }
                let corner = |k: usize| {
                    let at = &mut placed[t[k] as usize];
                    if *at == u32::MAX {
                        *at = corners.len() as u32;
                        let v = &world.vertices[t[k] as usize];
                        corners.push(Corner { p: v.position, uv: v.lightmap_uv });
                    }
                    *at
                };
                tris.push(Tri { corners: [0, 1, 2].map(corner), chart });
            }
        }
        Self::of_triangles(corners, tris, bundle.cloned())
    }

    fn of_triangles(mut corners: Vec<Corner>, mut tris: Vec<Tri>, bundle: Option<Arc<Bundle>>) -> Self {
        // They stand as long as the level is open, and were made by doubling.
        corners.shrink_to_fit();
        tris.shrink_to_fit();
        let mean = match &bundle {
            Some(b) => mean_texel(&b.sh_pages.iter().filter_map(|p| p.mips.first()).collect::<Vec<_>>()),
            None => white(),
        };
        let atlas = bundle.as_deref().and_then(atlas_of);
        let (mut lo, mut hi) = ([f32::MAX; 2], [f32::MIN; 2]);
        for c in &corners {
            for i in 0..2 {
                lo[i] = lo[i].min(c.p[i]);
                hi[i] = hi[i].max(c.p[i]);
            }
        }
        let extent = if tris.is_empty() { 0.0 } else { (hi[0] - lo[0]).max(hi[1] - lo[1]) };
        let cell = (extent / GRID as f32).max(MIN_CELL);
        let size = if tris.is_empty() {
            [0, 0]
        } else {
            [0, 1].map(|i| (((hi[i] - lo[i]) / cell).floor() as usize + 1).min(GRID + 1))
        };
        let origin = if tris.is_empty() { [0.0; 2] } else { lo };
        let at = |v: f32, i: usize| (((v - origin[i]) / cell).floor().max(0.0) as usize).min(size[i].saturating_sub(1));
        let touched = |t: &Tri| {
            let p = t.corners.map(|c| corners[c as usize].p);
            let span = |i: usize| at(p[0][i].min(p[1][i]).min(p[2][i]), i)..=at(p[0][i].max(p[1][i]).max(p[2][i]), i);
            let across = span(0);
            span(1).flat_map(move |y| across.clone().map(move |x| y * size[0] + x))
        };
        // Counted, then filled: `starts[c + 1]` runs along cell `c` while it fills.
        let mut starts = vec![0u32; size[0] * size[1] + 2];
        for c in tris.iter().flat_map(&touched) {
            starts[c + 2] += 1;
        }
        for c in 1..starts.len() {
            starts[c] += starts[c - 1];
        }
        let mut held = vec![0u32; starts[starts.len() - 1] as usize];
        for (n, t) in tris.iter().enumerate() {
            for c in touched(t) {
                held[starts[c + 1] as usize] = n as u32;
                starts[c + 1] += 1;
            }
        }
        starts.pop();
        Self { corners, tris, origin, cell, size, held, starts, bundle, atlas, mean, cache: Mutex::new(HashMap::new()) }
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
        let cell = c[1] as usize * self.size[0] + c[0] as usize;
        let cell = &self.held[self.starts[cell] as usize..self.starts[cell + 1] as usize];
        let mut best: Option<(f32, u32, [f32; 3])> = None;
        for &n in cell {
            let corners = self.tris[n as usize].corners.map(|c| self.corners[c as usize].p);
            let Some((z, w)) = drop_onto(corners, point) else { continue };
            if z > point[2] || z < point[2] - length {
                continue;
            }
            if best.is_none_or(|(bz, _, _)| z > bz) {
                best = Some((z, n, w));
            }
        }
        let (_, n, w) = best?;
        let t = &self.tris[n as usize];
        let uv = t.corners.map(|c| self.corners[c as usize].uv);
        let bundle = self.bundle.as_deref()?;
        if t.chart != PER_VERTEX {
            let page = &bundle.sh_pages[t.chart as usize];
            let at = [0, 1].map(|i| w[0] * uv[0][i] + w[1] * uv[1][i] + w[2] * uv[2][i]);
            return Some(bilinear(page.mips.first()?, page.width, page.height, at));
        }
        let (firsts, height) = self.atlas.as_ref()?;
        let mut out = [[0.0f32; 4]; 4];
        for k in 0..3 {
            let [x, y] = uv[k].map(|v| (v * ATLAS_UNIT).round() as i64);
            let texel = stream_texel(bundle, firsts, wrapped(STREAM_ATLAS_WIDTH, *height, x, y));
            for (o, l) in out.iter_mut().zip(texel) {
                for (a, b) in o.iter_mut().zip(l) {
                    *a += w[k] * b;
                }
            }
        }
        Some(out)
    }
}

/// Where each vertex stream of `bundle` starts in the stream atlas and the
/// atlas's height, as `world::atlas_texels` lays it out; `None` when they
/// are not all Halo 3's.
fn atlas_of(bundle: &Bundle) -> Option<(Vec<u32>, u32)> {
    let shape = |s: &level_packs::lightmap_bundle::Stream| match &s.data {
        StreamData::Halo3(l) => Some(StreamShape { index: s.index, vertices: l.sh[0].len() as u32 }),
        StreamData::Halo2(_) => None,
    };
    let shapes = bundle.streams.iter().map(shape).collect::<Option<Vec<_>>>().filter(|s| !s.is_empty())?;
    let (_, height, firsts) = stream_atlas(&shapes);
    Some((firsts, height))
}

/// Texel `at` of the stream atlas, read from the stream it is of; none past
/// the last.
fn stream_texel(bundle: &Bundle, firsts: &[u32], at: usize) -> Probe {
    let stream = firsts.partition_point(|&first| first as usize <= at).checked_sub(1);
    let found = stream.and_then(|s| Some((&bundle.streams.get(s)?.data, at - firsts[s] as usize)));
    match found {
        Some((StreamData::Halo3(level), i)) => texel_at(level, i),
        _ => [[0.0; 4]; 4],
    }
}

/// Twice the area of a triangle seen from above, turning.
fn turn([a, b, c]: [[f32; 3]; 3]) -> f32 {
    (b[1] - c[1]) * (a[0] - c[0]) + (c[0] - b[0]) * (a[1] - c[1])
}

/// Whether a triangle of that [`turn`] stands on edge: no line straight
/// down meets it.
fn on_edge(turn: f32) -> bool {
    turn.abs() < 1e-12
}

/// Where a vertical line through `point` meets the triangle `a`, `b`, `c`: the height
/// and the barycentric weights, `None` when it misses or the triangle
/// stands on edge.
fn drop_onto([a, b, c]: [[f32; 3]; 3], point: [f32; 3]) -> Option<(f32, [f32; 3])> {
    let d = turn([a, b, c]);
    if on_edge(d) {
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
    texel_at(level, wrapped(width, height, x, y))
}

/// Where texel (`x`, `y`) of a level `width` by `height` is, wrapped.
fn wrapped(width: u32, height: u32, x: i64, y: i64) -> usize {
    let (w, h) = (i64::from(width.max(1)), i64::from(height.max(1)));
    (y.rem_euclid(h) * w + x.rem_euclid(w)) as usize
}

fn texel_at(level: &ShLevel, i: usize) -> Probe {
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

/// A bundle of 1 x 1 pages of these texels and streams of these: an invented
/// level's light for tests.
#[cfg(test)]
fn lit_by(pages: &[ShLevel], streams: &[ShLevel]) -> Arc<Bundle> {
    use level_packs::lightmap_bundle::{Manifest, ShPage, Stream};
    let manifest = Manifest::new("guardian", 0, 0, 0, content_hash::Sha256::of(b"probes"), "standard", 1, Vec::new());
    let page = |(i, level): (usize, &ShLevel)| ShPage { index: i as u32, width: 1, height: 1, mips: vec![level.clone()] };
    let stream = |(i, level): (usize, &ShLevel)| Stream { index: i as u32, data: StreamData::Halo3(level.clone()) };
    Arc::new(Bundle {
        manifest,
        pages: Vec::new(),
        sh_pages: pages.iter().enumerate().map(page).collect(),
        streams: streams.iter().enumerate().map(stream).collect(),
    })
}

/// Floors over `[-1, 1]` at these heights, each on the page of its place.
#[cfg(test)]
fn floors(heights: &[f32], pages: &[ShLevel]) -> Probes {
    let quad = [[-1.0, -1.0], [1.0, -1.0], [1.0, 1.0], [-1.0, 1.0]];
    let corner = |z: f32, [x, y]: [f32; 2]| Corner { p: [x, y, z], uv: [(x + 1.0) / 2.0, (y + 1.0) / 2.0] };
    let corners = heights.iter().flat_map(|&z| quad.map(|at| corner(z, at))).collect();
    let halves = |i: u32| [[0, 1, 2], [0, 2, 3]].map(|t| Tri { corners: t.map(|c| c + 4 * i), chart: i });
    Probes::of_triangles(corners, (0..heights.len() as u32).flat_map(halves).collect(), Some(lit_by(pages, &[])))
}

/// A floor over `[-1, 1]` at height 0 on one 1 x 1 page lit `L00 = v`,
/// over a mean of none: an invented level's probes for tests.
#[cfg(test)]
pub(crate) fn lit_floor(v: f32) -> Probes {
    use level_packs::lightmap_bundle::f16_pack;
    let texel: Probe = [[v, v, v, 0.0], [0.0; 4], [0.0; 4], [0.0; 4]];
    let level = ShLevel { sh: std::array::from_fn(|k| vec![texel[k].map(f16_pack)]) };
    Probes { mean: [[0.0; 4]; 4], ..floors(&[0.0], &[level]) }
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
        let mut probes = floors(&[0.0, 2.0], &[level(&[lit(1.0)]), level(&[lit(3.0)])]);
        probes.mean = lit(0.5);
        probes
    }

    /// A wall is under no point, so it is not kept; a floor of the same
    /// vertices is, each corner once.
    #[test]
    fn only_what_a_point_can_stand_over_is_kept() {
        assert!(on_edge(turn([[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 0.0, 1.0]])));
        assert!(!on_edge(turn([[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [1.0, 1.0, 1.0]])));
        let p = two_floors();
        assert_eq!((p.triangles(), p.corners.len()), (4, 8));
        assert_eq!(p.starts.len(), p.size[0] * p.size[1] + 1);
        assert_eq!(p.starts.last().copied(), Some(p.held.len() as u32));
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
        // The atlas lays one stream after another.
        let streams = [level(&[lit(0.0), lit(3.0)]), level(&[lit(6.0)])];
        let unit = 1.0 / ATLAS_UNIT;
        let corners = [[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]].into_iter().enumerate();
        let corners = corners.map(|(i, p)| Corner { p, uv: [i as f32 * unit, 0.0] }).collect();
        let p = Probes::of_triangles(corners, vec![Tri { corners: [0, 1, 2], chart: PER_VERTEX }], Some(lit_by(&[], &streams)));
        // Weights 0.5, 0.25, 0.25.
        assert!((p.at([0.25, 0.25, 1.0])[0][0] - 2.25).abs() < 1e-3);
    }
}
