//! Our bake of a converted Halo 3 level (docs/games/h3/lighting.md, "Our
//! bake"): Halo 3's side of the light bake's level seam
//! (`light_bake::level`).
//!
//! A converted level's structure carries no lightmap page (its `ltmp` has
//! every cluster unlit); its lighting is the import's [`Basis::Halo3`]
//! bundle. The bake claims a BSP whose materials include a stored Halo 3
//! shader (`h3_tags::shader::GROUP`), and this source answers from the
//! import and the stored shaders:
//!
//! | The bake asks | Answered from |
//! |---|---|
//! | the receivers | each part's chart: a part on page `t` draws on the import's page `t` at its lightmap coordinates; a part lit per vertex puts each vertex on its texel of the stream atlas as a quad a texel wide about the vertex, square to its normal (the atlas page, numbered after the import's pages); an unlit part receives nothing |
//! | the targets | the import's texel under the point, evaluated at the receiver's normal ([`Sample::irradiance`]) |
//! | the sun | the import's `sky_sun`, the sky's sun its lightmaps were made with |
//! | the materials | the stored shader's first layer's base map, its mean from the texture pack (linear), times `albedo_color`; the self-illumination's colour times intensity times its map's mean as a glow |
//! | the state | the import's state hash |
//! | the bundle | a [`Basis::Halo3`] bundle of the import's charts and streams, pages at our density, exposure and sky sun copied: the same family draws it ([`Open::write`]) |
use std::path::Path;
use std::sync::Arc;

use content_hash::Sha256;
use level_packs::lightmap_bundle::{
    self as lm, Basis, Bundle, Sample, ShLevel, ShPage, Stream, StreamData, StreamShape, Texel, WorldSh, f16_pack,
};
use level_packs::texture_pack::{self as tp, Curve, Pack};
use light_bake::level::{DrawnTri, LevelKey, LevelReceivers, LevelSource, LevelSun, MaterialTag, OpenLevel, WorldPage};
use light_bake::receivers::{Mesh, MeshTri, Vertex};
use light_bake::{Material, PageSpec, V3};

/// Half a per-vertex quad's side, world units: a quad stands for its
/// vertex alone, and is far smaller than any texel of a page.
pub const QUAD_HALF: f32 = 0.005;
/// A bounce colour's luminance is held in this range, as the Halo 2
/// bake's (live-gi.md, "Albedo and normals").
const ALBEDO_LUMINANCE: (f32, f32) = (0.05, 0.85);

/// The source the app registers ([`register`]).
pub struct Halo3Level;

/// Registers Halo 3's side of the bake's level seam. The app calls it at
/// startup; a second call registers nothing more.
pub fn register() {
    light_bake::level::register(Arc::new(Halo3Level));
}

fn is_halo3(m: &MaterialTag) -> bool {
    m.group == h3_tags::shader::GROUP.0
}

impl LevelSource for Halo3Level {
    fn name(&self) -> &'static str {
        "h3-convert: a converted Halo 3 level"
    }

    fn claims(&self, materials: &[MaterialTag]) -> bool {
        materials.iter().any(is_halo3)
    }

    fn open(&self, key: &LevelKey, _: &[MaterialTag]) -> Result<Box<dyn OpenLevel>, String> {
        let found = lm::of_structure(key.data_root, key.bsp, key.structure_checksum, Basis::Halo3);
        let (path, _) = found.into_iter().find(|(_, m)| m.is_import()).ok_or_else(|| {
            format!(
                "no Halo 3 import of BSP {} (structure {:#010x}) under {}: import the level first (`h2 import halo3`)",
                key.bsp,
                key.structure_checksum,
                key.data_root.join(lm::DIRECTORY).display()
            )
        })?;
        let import = Bundle::read(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        let pack = texture_pack(key.data_root, key.bsp, key.structure_checksum);
        Ok(Box::new(Open::new(import, pack)))
    }
}

/// The texture pack of the BSP whose structure checksum is `checksum`, as
/// the game finds it (`<data>/materials/*-bsp<N>/textures.h2tp`).
fn texture_pack(root: &Path, bsp: u16, checksum: u32) -> Option<Pack> {
    let suffix = format!("-bsp{bsp}");
    let mut found: Vec<_> = std::fs::read_dir(root.join(tp::DIRECTORY))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|d| d.file_name().to_string_lossy().ends_with(&suffix))
        .map(|d| d.path().join(tp::FILE))
        .filter(|p| p.is_file())
        .collect();
    found.sort();
    found.into_iter().filter_map(|p| Pack::read(&p).ok()).find(|p| p.structure_checksum == checksum)
}

/// One BSP's import, open for a bake.
pub struct Open {
    import: Bundle,
    pack: Option<Pack>,
    /// The stream atlas's width, height and each stream's first texel, in
    /// the import's stream order.
    atlas: (u32, u32, Vec<u32>),
    /// The atlas page's number: one past the import's pages.
    atlas_page: u32,
}

impl Open {
    pub fn new(import: Bundle, pack: Option<Pack>) -> Self {
        let shapes: Vec<StreamShape> = import.streams.iter().map(|s| StreamShape { index: s.index, vertices: stream_len(s) }).collect();
        let atlas = lm::stream_atlas(&shapes);
        let atlas_page = import.sh_pages.iter().map(|p| p.index + 1).max().unwrap_or(0);
        Self { import, pack, atlas, atlas_page }
    }

    /// The atlas page's number.
    pub fn atlas_page(&self) -> u32 {
        self.atlas_page
    }

    /// The import's stream and vertex at atlas texel `t`.
    fn stream_at(&self, t: u32) -> Option<(usize, usize)> {
        let firsts = &self.atlas.2;
        let s = firsts.iter().rposition(|&f| f <= t)?;
        let v = (t - firsts[s]) as usize;
        (v < stream_len(&self.import.streams[s]) as usize).then_some((s, v))
    }

    /// A stored Halo 3 shader's chart: its page, or the atlas.
    fn chart(tag: &MaterialTag) -> Option<Chart> {
        if !is_halo3(tag) {
            return None;
        }
        let s = h3_tags::shader::Halo3Shader::parse(&tag.bytes)?;
        match (s.page, s.per_vertex) {
            (Some(p), _) => Some(Chart::Page(p)),
            (None, true) => Some(Chart::Vertex),
            (None, false) => None,
        }
    }

    /// The mean of map `key` of the pack, linear; `None` with no such map.
    fn mean(&self, key: u64) -> Option<[f32; 3]> {
        let t = self.pack.as_ref()?.get(key)?;
        let levels = t.rgba_levels();
        let last = levels.last()?;
        let n = (last.len() / 4).max(1) as f32;
        let mut sum = [0.0f32; 3];
        for px in last.chunks_exact(4) {
            for c in 0..3 {
                let v = f32::from(px[c]) / 255.0;
                sum[c] += match t.curve {
                    Curve::Linear => v,
                    Curve::Gamma2 => v * v,
                    Curve::Srgb => if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) },
                };
            }
        }
        Some(sum.map(|s| s / n))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Chart {
    Page(u32),
    Vertex,
}

fn stream_len(s: &Stream) -> u32 {
    match &s.data {
        StreamData::Halo3(l) => l.sh[0].len() as u32,
        StreamData::Halo2(l) => l.ambient.len() as u32,
    }
}

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn cross(a: V3, b: V3) -> V3 {
    [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn unit(v: V3) -> Option<V3> {
    let l = dot(v, v).sqrt();
    (l > 1e-12 && l.is_finite()).then(|| v.map(|c| c / l))
}

/// The world direction of increasing `u` over a triangle, square to
/// `normal`, with the bitangent's sign (`cross(normal, tangent) * w` along
/// increasing `v`); `None` for no UV area.
fn tangent_of(p: [V3; 3], uv: [[f32; 2]; 3], normal: V3) -> Option<[f32; 4]> {
    let (e1, e2) = (sub(p[1], p[0]), sub(p[2], p[0]));
    let (a, b) = ([uv[1][0] - uv[0][0], uv[1][1] - uv[0][1]], [uv[2][0] - uv[0][0], uv[2][1] - uv[0][1]]);
    let det = a[0] * b[1] - a[1] * b[0];
    if !(det.abs() > 1e-20 && det.is_finite()) {
        return None;
    }
    let along = |c: [f32; 2]| {
        let w1 = (c[0] * b[1] - c[1] * b[0]) / det;
        let w2 = (a[0] * c[1] - a[1] * c[0]) / det;
        std::array::from_fn(|k| e1[k] * w1 + e2[k] * w2)
    };
    let (du, dv): (V3, V3) = (along([1.0, 0.0]), along([0.0, 1.0]));
    let t = unit(sub(du, normal.map(|n| n * dot(du, normal))))?;
    let w = if dot(cross(normal, t), dv) < 0.0 { -1.0 } else { 1.0 };
    Some([t[0], t[1], t[2], w])
}

/// The page triangle of drawn triangle `t` on `page`: each vertex its
/// structure normal where they face the winding's side, else the winding
/// normal; `None` for no world or UV area.
fn page_tri(t: &DrawnTri, page: u32, chart: u32) -> Option<MeshTri> {
    let n = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])))?;
    let face = tangent_of(t.p, t.lightmap_uv, n)?;
    let smooth = t.normal.filter(|vn| vn.iter().all(|&v| dot(v, n) > 0.0));
    let v = |i: usize| {
        let normal = smooth.map_or(n, |vn| vn[i]);
        Vertex { position: t.p[i], normal, tangent: tangent_of(t.p, t.lightmap_uv, normal).unwrap_or(face), uv: t.lightmap_uv[i] }
    };
    Some(MeshTri { v: [v(0), v(1), v(2)], page, chart })
}

/// The two triangles of the quad standing for a vertex at `position` with
/// unit `normal` on atlas texel `(column, row)` of an atlas `size`.
fn vertex_quad(position: V3, normal: V3, texel: [u32; 2], size: [u32; 2], page: u32, chart: u32) -> [MeshTri; 2] {
    let up = if normal[2].abs() < 0.9 { [0.0, 0.0, 1.0] } else { [1.0, 0.0, 0.0] };
    let t = unit(cross(up, normal)).unwrap_or([1.0, 0.0, 0.0]);
    let b = cross(normal, t);
    let corner = |su: f32, sv: f32| {
        let p = std::array::from_fn(|k| position[k] + QUAD_HALF * (su * t[k] + sv * b[k]));
        let u = (texel[0] as f32 + 0.5 * (1.0 + su)) / size[0] as f32;
        let v = (texel[1] as f32 + 0.5 * (1.0 + sv)) / size[1] as f32;
        Vertex { position: p, normal, tangent: [t[0], t[1], t[2], 1.0], uv: [u, v] }
    };
    let (a, bb, c, d) = (corner(-1.0, -1.0), corner(1.0, -1.0), corner(1.0, 1.0), corner(-1.0, 1.0));
    [MeshTri { v: [a, bb, c], page, chart }, MeshTri { v: [a, c, d], page, chart }]
}

impl OpenLevel for Open {
    fn state(&self) -> Sha256 {
        self.import.manifest.state_hash
    }

    fn materials(&self, tags: &[MaterialTag]) -> Vec<Material> {
        let mut glows = 0u32;
        tags.iter()
            .map(|tag| {
                let mut m = Material { albedo: [0.5; 3], emission: [0.0; 3], glow: None };
                let Some(s) = is_halo3(tag).then(|| h3_tags::shader::Halo3Shader::parse(&tag.bytes)).flatten() else {
                    return m;
                };
                let base = s.layers.first().and_then(|l| l.maps[h3_tags::shader::Map::Base as usize]);
                let mean = base.and_then(|k| self.mean(k)).unwrap_or([0.5; 3]);
                let tint = [s.albedo_color[0], s.albedo_color[1], s.albedo_color[2]];
                m.albedo = held(std::array::from_fn(|c| mean[c] * tint[c]));
                if let Some(si) = &s.self_illum {
                    let map = si.maps[0].and_then(|k| self.mean(k)).unwrap_or([1.0; 3]);
                    let e: V3 = std::array::from_fn(|c| si.color[c] * si.intensity * map[c]);
                    if e.iter().any(|&c| c > 0.0) {
                        m.emission = e;
                        m.glow = Some(glows);
                        glows += 1;
                    }
                }
                m
            })
            .collect()
    }

    fn receivers(&self, tris: &[DrawnTri], materials: &[MaterialTag]) -> LevelReceivers {
        let charts: Vec<Option<Chart>> = materials.iter().map(Self::chart).collect();
        let page_size = |p: u32| self.import.sh_pages.iter().find(|s| s.index == p).map(|s| [s.width, s.height]);
        let (aw, ah) = (self.atlas.0, self.atlas.1);
        let mut out = LevelReceivers::default();
        let mut used = std::collections::BTreeSet::new();
        let mut vertices: std::collections::BTreeMap<[u32; 2], (V3, V3)> = std::collections::BTreeMap::new();
        let (mut no_page, mut degenerate, mut unlit) = (0usize, 0usize, 0usize);
        for (i, t) in tris.iter().enumerate() {
            match charts.get(t.material as usize).copied().flatten() {
                Some(Chart::Page(p)) => {
                    if page_size(p).is_none() {
                        no_page += 1;
                        continue;
                    }
                    match page_tri(t, p, i as u32) {
                        Some(m) => {
                            used.insert(p);
                            out.mesh.tris.push(m);
                        }
                        None => degenerate += 1,
                    }
                }
                Some(Chart::Vertex) => {
                    let flat = unit(cross(sub(t.p[1], t.p[0]), sub(t.p[2], t.p[0])));
                    for k in 0..3 {
                        let n = t.normal.and_then(|n| unit(n[k])).or(flat);
                        let Some(n) = n else { continue };
                        let texel = lm::atlas_texel_of(t.lightmap_uv[k]);
                        if texel[0] < aw && texel[1] < ah {
                            vertices.entry(texel).or_insert((t.p[k], n));
                        }
                    }
                }
                None => unlit += 1,
            }
        }
        // Charts: page triangles by their index; quads after them.
        let first_quad = tris.len() as u32;
        for (k, (&texel, &(p, n))) in vertices.iter().enumerate() {
            out.mesh.tris.extend(vertex_quad(p, n, texel, [aw, ah], self.atlas_page, first_quad + k as u32));
        }
        out.pages = used.iter().filter_map(|&p| page_size(p).map(|size| PageSpec { index: p, size })).collect();
        if !vertices.is_empty() {
            out.pages.push(PageSpec { index: self.atlas_page, size: [aw, ah] });
        }
        if no_page > 0 {
            out.notes.push(format!("{no_page} triangles name a page the import has not; left out"));
        }
        if degenerate > 0 {
            out.notes.push(format!("{degenerate} triangles have no area in the world or on the page; left out"));
        }
        if unlit > 0 {
            out.notes.push(format!("{unlit} triangles are unlit (no chart); they receive nothing"));
        }
        out.notes.push(format!("{} vertices lit per vertex, as quads on the atlas page {}", vertices.len(), self.atlas_page));
        out
    }

    /// The level's sky's sun; with none stored, the sun the import's own
    /// lightmaps fit (`h3_render::lights::fit_sun`, docs/games/h3/lighting.md,
    /// "Our bake"), so a level with no sky sun still has a live bounce. Its
    /// colour is fitted by the bake.
    fn suns(&self) -> Vec<LevelSun> {
        let own: Vec<LevelSun> = self
            .import
            .manifest
            .sky_sun
            .iter()
            .filter_map(|s| Some(LevelSun { direction: unit(s.direction)?, colour: s.colour }))
            .collect();
        if !own.is_empty() {
            return own;
        }
        h3_render::lights::fit_sun(&self.import)
            .and_then(unit)
            .map(|direction| LevelSun { direction, colour: [1.0; 3] })
            .into_iter()
            .collect()
    }

    fn target(&self, page: u32, uv: [f32; 2], normal: V3) -> Option<V3> {
        let at = |n: u32, u: f32| ((u * n as f32).floor().max(0.0) as u32).min(n.saturating_sub(1));
        if page == self.atlas_page {
            let (w, h, _) = &self.atlas;
            let t = at(*h, uv[1]) * w + at(*w, uv[0]);
            let (s, v) = self.stream_at(t)?;
            let StreamData::Halo3(l) = &self.import.streams[s].data else { return None };
            return Some(sample_at(l, v).irradiance(normal, &[]));
        }
        let p = self.import.sh_pages.iter().find(|p| p.index == page)?;
        let texel = Texel { page, mip: 0, x: at(p.width, uv[0]), y: at(p.height, uv[1]) };
        Some(self.import.sample(texel)?.irradiance(normal, &[]))
    }

    fn write(&self, pages: &[WorldPage], key: &LevelKey, state_hash: Sha256, tier: &str) -> Result<Bundle, String> {
        let pack = |texels: &[WorldSh]| {
            let mut l = ShLevel::default();
            for t in texels {
                let layers = t.layers();
                for k in 0..4 {
                    l.sh[k].push(layers[k].map(f16_pack));
                }
            }
            l
        };
        let mut sh_pages = Vec::new();
        let mut streams = Vec::new();
        for p in pages {
            if p.index != self.atlas_page {
                sh_pages.push(ShPage { index: p.index, width: p.width, height: p.height, mips: vec![pack(&p.texels)] });
                continue;
            }
            // The atlas page back into the import's streams: each vertex's
            // texel at our density's scale, its block's first texel.
            let firsts = &self.atlas.2;
            for (s, stream) in self.import.streams.iter().enumerate() {
                let mut texels = Vec::with_capacity(stream_len(stream) as usize);
                for v in 0..stream_len(stream) {
                    let [x, y] = lm::atlas_texel(firsts[s] + v);
                    let i = (y * p.scale) as usize * p.width as usize + (x * p.scale) as usize;
                    texels.push(p.texels.get(i).copied().ok_or_else(|| format!("atlas texel {x}, {y} outside our page"))?);
                }
                streams.push(Stream { index: stream.index, data: StreamData::Halo3(pack(&texels)) });
            }
        }
        // A page of the import no part of ours drew on keeps the import's
        // light, so every chart the manifest names has its page.
        for p in &self.import.sh_pages {
            if !sh_pages.iter().any(|q: &ShPage| q.index == p.index) {
                sh_pages.push(p.clone());
            }
        }
        if !pages.iter().any(|p| p.index == self.atlas_page) {
            streams = self.import.streams.clone();
        }
        sh_pages.sort_by_key(|p| p.index);
        let im = &self.import.manifest;
        let scale = pages.iter().map(|p| p.scale).max().unwrap_or(1);
        let mut manifest = lm::Manifest::new(key.map, key.map_checksum, key.structure_checksum, key.bsp, state_hash, tier, scale as u8, Vec::new());
        manifest.basis = Basis::Halo3;
        manifest.charts = im.charts.clone();
        manifest.exposure = im.exposure;
        manifest.exposure_weights = im.exposure_weights.clone();
        manifest.sky_sun = im.sky_sun;
        Ok(Bundle { manifest, pages: Vec::new(), sh_pages, streams })
    }
}

fn sample_at(l: &ShLevel, i: usize) -> Sample {
    let t: [[f32; 4]; 4] = std::array::from_fn(|k| l.sh[k].get(i).copied().unwrap_or([0; 4]).map(lm::f16_unpack));
    Sample::Halo3 { sh: t.map(|v| [v[0], v[1], v[2]]), dominant: [t[0][3], t[1][3], t[2][3]] }
}

/// `c` with its luminance held in [`ALBEDO_LUMINANCE`].
fn held(c: V3) -> V3 {
    let l = 0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2];
    if !(l > 0.0 && l.is_finite()) {
        return [ALBEDO_LUMINANCE.0; 3];
    }
    let k = l.clamp(ALBEDO_LUMINANCE.0, ALBEDO_LUMINANCE.1) / l;
    c.map(|v| v * k)
}

#[cfg(test)]
#[path = "bake_tests.rs"]
mod tests;
